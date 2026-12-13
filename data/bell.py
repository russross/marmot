"""Resolve expected weekly meeting minutes and time tags for seed and snapshot review."""

import json
from pathlib import Path
from typing import NotRequired, TypedDict


class Pattern(TypedDict):
    minutes: float | None
    course: NotRequired[str]
    tags: dict[str, list[str]]


class Rule(Pattern):
    schedule_type: str
    contact_hours: float
    classification: NotRequired[str]
    credits: NotRequired[float]
    default_core: NotRequired[str]


class Bell(TypedDict):
    rules: list[Rule]
    tags: dict[str, list[str]]
    exact: list[str]
    room_defaults: dict[str, str]


def read_bell() -> Bell:
    return json.loads(Path(__file__).with_suffix(".json").read_text())


def band_for(days: str, start: int, duration: int) -> str:
    end = start + duration
    if "S" in days or "U" in days or ("F" in days and end > 720):
        return "outside"
    if start < 540:
        return "early"
    if start >= 1080:
        return "evening"
    return "late" if end > 990 else "core"


def pattern_for(rules: list[Rule], course: str, kind: str, hours: float | None, credits: float | None,
                classification: str | None) -> Pattern:
    if kind == "si" and hours is None:
        hours = 1
    if kind == "lab_no_credit" and hours != 1:
        kind = "lab_with_credit"
    for rule in rules:
        if (rule["schedule_type"] == kind and rule["contact_hours"] == hours
                and rule.get("course", course) == course and rule.get("credits", credits) == credits
                and rule.get("classification", classification) == classification):
            return rule
    return {"minutes": None if hours is None else hours * 50, "tags": {}}
