"""Boundary cases shared by the term planner and snapshot audit."""

import unittest

from bell import band_for, pattern_for, read_bell


class BellTests(unittest.TestCase):
    def test_band_boundaries(self) -> None:
        for days, start, duration, expected in [
            ("MW", 539, 75, "early"),
            ("TR", 540, 75, "core"),
            ("R", 900, 90, "core"),
            ("R", 900, 100, "late"),
            ("M", 1079, 50, "late"),
            ("M", 1080, 50, "evening"),
            ("MWF", 670, 50, "core"),
            ("MWF", 670, 51, "outside"),
            ("F", 480, 250, "outside"),
            ("F", 1080, 50, "outside"),
            ("S", 480, 50, "outside"),
            ("MU", 540, 50, "outside"),
            ("U", 1080, 50, "outside"),
        ]:
            with self.subTest(days=days, start=start, duration=duration):
                self.assertEqual(band_for(days, start, duration), expected)

    def test_missing_and_explicit_contact_hours(self) -> None:
        rules = read_bell()["rules"]
        for kind, hours, minutes in [("si", None, 50), ("si", 0, 0), ("si", 2, 100), ("lecture", None, None)]:
            with self.subTest(kind=kind, hours=hours):
                pattern = pattern_for(rules, "", kind, hours, None, None)
                self.assertEqual(pattern["minutes"], minutes)
                self.assertEqual(bool(pattern["tags"]), hours is None and kind == "si")
