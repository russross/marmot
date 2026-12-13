"""Fall 2027 identities shared by the import and the Argos comparison sheet."""

import re
import runpy
from pathlib import Path
from typing import Any

COURSELEAF = Path(__file__).resolve().parent / "courseleaf"
EXCLUDED_SUFFIX_LETTERS = frozenset("DFIJKQSVXZ")


def catalog_capture() -> tuple[dict[str, Any], list[Any], dict[str, str]]:
    extractor = runpy.run_path(str(COURSELEAF / "extract"))
    captured = [extractor["read_course"](path) for path in sorted(COURSELEAF.glob("*/*.xml"))]
    if not captured:
        raise ValueError("CourseLeaf capture is empty")
    return extractor, captured, extractor["renumberings"](captured)


def course_number(subject: str, number: str, renumberings: dict[str, str]) -> str:
    # Spreadsheet exports can strip the leading zero from Math course numbers.
    if subject == "MATH" and number in {"900", "980"}:
        number = number.zfill(4)
    code = f"{subject} {number}"
    return renumberings.get(code, code).split(" ", 1)[1]


def excluded_section(number: str) -> bool:
    suffix = re.search(r"[A-Z]+$", number)
    return bool(suffix and EXCLUDED_SUFFIX_LETTERS.intersection(suffix.group()))
