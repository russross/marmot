#!/usr/bin/env -S uv run -q --script
# /// script
# dependencies = ["protobuf"]
# ///
"""Exercise the frozen Fall 2027 import and reports against a private term."""

import json
import os
from pathlib import Path
import socket
import subprocess
from tempfile import TemporaryDirectory
from threading import Thread
import unittest
from xml.etree import ElementTree
from zipfile import ZipFile

from snapshot import active_positions, read_snapshot


ROOT = Path(__file__).resolve().parents[1]
DATA = ROOT / "data"
SERVER = ROOT / "target/debug/marmot-server"


class ReportTests(unittest.TestCase):
    def test_fall_2027_publication(self) -> None:
        with TemporaryDirectory() as directory:
            work = Path(directory)
            password = work / "password"
            password.write_text("local test account")
            db = work / "term.db"
            subprocess.run([SERVER, "bootstrap", db, "Fall 2027", "2027-08-23", "2027-12-10", "Admin"],
                           input=password.read_bytes(), check=True)
            with socket.socket() as reservation:
                reservation.bind(("127.0.0.1", 0))
                address = f"127.0.0.1:{reservation.getsockname()[1]}"
            endpoint = "http://" + address
            with subprocess.Popen([SERVER, db, address], stderr=subprocess.PIPE, text=True) as server:
                try:
                    assert server.stderr is not None
                    for line in server.stderr:
                        if line.strip() == f"listening on {address}":
                            break
                    else:
                        self.fail("test server exited during startup")
                    # Keep draining the server log during the import, including verbose builds.
                    log = Thread(target=server.stderr.read)
                    log.start()
                    self.addCleanup(log.join)
                    env = dict(os.environ, MARMOT_ACCOUNT="Admin", MARMOT_PASSWORD_FILE=str(password))
                    result = subprocess.check_output([DATA / "seed-server", "--apply", endpoint], env=env, timeout=120)
                    root = json.loads(result)["root"]
                    self.assertRegex(root, r"^[0-9a-f]{64}$")
                    self.check_seed(endpoint, root)
                    self.check_reports(work, endpoint, root)
                finally:
                    server.terminate()

    def check_seed(self, endpoint: str, root: str) -> None:
        plan = json.loads(subprocess.check_output([DATA / "seed-server", "--dry-run"], timeout=60))
        _, inputs, prepared = read_snapshot(endpoint, root)
        listings = inputs["section"]
        self.assertEqual(len(listings), 585)
        self.assertTrue(all(s.enrollment_term == "Fall 2026" and s.HasField("historical_enrollment") for s in listings))
        self.assertTrue(any(s.historical_enrollment == 0 for s in listings))
        self.assertTrue(any(s.historical_enrollment > 0 for s in listings))
        faculty = inputs["faculty"]
        self.assertEqual(len(faculty), 159)
        self.assertEqual(sum(f.minimum_workload_credits == 12 for f in faculty), 65)
        self.assertEqual(sum(f.minimum_workload_credits == 15 for f in faculty), 21)
        self.assertEqual(sum(f.HasField("minimum_workload_credits") for f in faculty), 86)
        self.assertFalse(any(f.HasField("maximum_workload_credits") for f in faculty))
        self.assertEqual(sum(bool(f.first_name and f.last_name and f.position) for f in faculty), 155)
        positions = active_positions(inputs, prepared)
        self.assertEqual(len(positions), 453)
        self.assertEqual(positions, {a["section"]: (a["slot"], a["room"]) for a in plan["assignments"]})
        domains = {s.code: s for s in prepared["prepared_meeting"]}
        self.assertEqual(len(domains), 475)
        authored = [s for s in inputs["meeting"] if s.code in domains]
        self.assertEqual(sum(bool(s.slot_tags) and not s.slots for s in authored), 382)
        self.assertEqual(sum(not s.slot_tags and len(s.slots) == 1 for s in authored), 93)
        self.assertEqual(set(domains), {p["section"] for p in plan["patterns"]})
        for pattern in plan["patterns"]:
            section = domains[pattern["section"]]
            self.assertIn(pattern["slot"], section.slots, section.code)
            if pattern["room"] is not None:
                self.assertIn(pattern["room"], section.rooms, section.code)
        self.assertEqual(set(prepared["placement_score"][0].unplaced), set(domains) - positions.keys())

    def check_reports(self, work: Path, endpoint: str, root: str) -> None:
        common = ["--endpoint", endpoint, "--all-departments"]
        audit = [str(DATA / "audit"), *common, "--minimum-time-options", "2"]
        output = work / "schedule.xlsx"
        workbook = [str(ROOT / "sheet/format-schedule.py"), *common,
                    "--previous", str(DATA / "fall2027-seed.csv"), "--output", str(output)]
        for command in [audit, workbook]:
            stale = subprocess.run([*command, "--root", "0" * 64], capture_output=True, text=True, timeout=60)
            self.assertNotEqual(stale.returncode, 0)
            self.assertIn(f"server published {root}", stale.stderr)
        self.assertFalse(output.exists())

        report = subprocess.check_output([*audit, "--root", root], text=True, timeout=60)
        self.assertIn(f"Snapshot {root}", report)
        narrow = report.split("Sections below the time-option threshold\n")[1].split("\n\n")[0]
        self.assertIn("GEO 1010-04H.1:", narrow)
        self.assertNotIn("BIOL 2320-01.1:", narrow)
        self.assertIn("BIOL 3230R-01:", report)

        viewer = subprocess.check_output([ROOT / "ui/make_placement.py", "--endpoint", endpoint], text=True, timeout=30)
        self.assertTrue(viewer.startswith("window.placement = "))
        rows = json.loads(viewer.removeprefix("window.placement = ").strip().removesuffix(";"))
        grid = {row["names"][0]: row for row in rows}
        self.assertEqual(len(grid), 453 - 9)  # Roomless placements have no grid cell.
        self.assertNotIn("BIOL 1610-01.1", grid)
        self.assertIn("BIOL 2320-06", grid["BIOL 2320-01.1"]["names"])
        self.assertEqual(grid["BIOL 2320-01.2"]["time_slot"], "R1330+50")
        self.assertTrue(any(row["problems"] for row in rows))

        subprocess.run([*workbook, "--root", root], check=True, timeout=60)
        with ZipFile(output) as book:
            properties = ElementTree.fromstring(book.read("docProps/custom.xml"))
            self.assertEqual(properties.findtext("./*[@name='Marmot snapshot root']/*"), root)
            strings = [item.findtext("{*}t", "") for item in ElementTree.fromstring(book.read("xl/sharedStrings.xml"))]
            sheet = ElementTree.fromstring(book.read("xl/worksheets/sheet1.xml"))
        registrations = []
        for row in sheet.findall(".//{*}row"):
            fields: dict[str, str] = {}
            for cell in row.findall("{*}c"):
                value = cell.findtext("{*}v", "")
                fields[cell.attrib["r"].rstrip("0123456789")] = strings[int(value)] if cell.get("t") == "s" else value
            if (fields.get("G"), fields.get("H"), fields.get("I")) == ("BIOL", "2320", "01"):
                registrations.append((fields["A"], fields["T"], fields["AA"], fields["AB"]))
        self.assertCountEqual(registrations, [("43714", "MW", "SET", "106"), ("43714", "R", "UHB", "242")])
        self.assertTrue(any("UNPLACED BIOL 1610-01" in value for value in strings))


if __name__ == "__main__":
    unittest.main()
