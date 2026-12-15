"""Read verified service snapshots through the native protocol client."""

from collections import defaultdict
from importlib.util import module_from_spec, spec_from_file_location
from os import environ
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_ENDPOINT = "http://127.0.0.1:50051"


def read_snapshot(endpoint: str, expected_root: str | None = None):
    report = environ.get("MARMOT_REPORT", str(ROOT / "target/debug/marmot-report"))
    # The protocol client verifies the Merkle root. The Python consumers
    # decode the same snapshot contract without reading any server storage.
    try:
        result = subprocess.run([report, endpoint, "snapshot"], capture_output=True, timeout=30)
    except subprocess.TimeoutExpired as error:
        raise ValueError("snapshot request timed out") from error
    if result.returncode:
        raise ValueError(result.stderr.decode(errors="replace").strip() or "snapshot export failed")
    with TemporaryDirectory() as temp:
        generated = subprocess.run(
            ["protoc", f"--proto_path={ROOT / 'proto'}", f"--python_out={temp}", "sync.proto"],
            capture_output=True,
        )
        if generated.returncode:
            raise ValueError(generated.stderr.decode(errors="replace").strip() or "protobuf generation failed")
        spec = spec_from_file_location("marmot_sync_pb2", Path(temp) / "sync_pb2.py")
        if spec is None or spec.loader is None:
            raise ValueError("could not load the snapshot protobuf schema")
        protocol = module_from_spec(spec)
        spec.loader.exec_module(protocol)
    snapshot = getattr(protocol, "Snapshot").FromString(result.stdout)
    root = snapshot.root.hash.hex()
    if expected_root is not None and root != expected_root.lower():
        raise ValueError(f"expected snapshot {expected_root}, server published {root}")
    record_type = getattr(protocol, "Record")
    inputs = defaultdict(list)
    prepared = defaultdict(list)
    for leaf in snapshot.leaves:
        record = record_type.FromString(leaf.value)
        kind = record.WhichOneof("value")
        if kind is None:
            raise ValueError("snapshot contains an unknown record")
        group = prepared if leaf.path.keys[0].startswith(b"prepared_") else inputs
        group[kind].append(getattr(record, kind))
    return root, inputs, prepared


def active_positions(inputs, prepared):
    if not inputs["placement"]:
        raise ValueError("no placement yet")
    scores = prepared["placement_score"]
    if len(scores) != 1:
        raise ValueError("active placement has no unique score")
    activities = {section.code for section in prepared["prepared_meeting"]}
    placed = activities.difference(scores[0].unplaced)
    return {
        assignment.section: (assignment.slot, assignment.room if assignment.HasField("room") else None)
        for assignment in inputs["assignment"]
        if assignment.section in placed
    }


def meeting_pattern(slot) -> str:
    days = "".join(day for bit, day in enumerate("MTWRFSU") if slot.days & (1 << bit))
    return f"{days}{slot.start // 60:02d}{slot.start % 60:02d}+{slot.duration}"
