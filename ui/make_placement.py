#!/usr/bin/env python3
"""Export the active scheduling snapshot for the browser viewer."""

import argparse
import os
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--endpoint", default="http://127.0.0.1:50051")
    args = parser.parse_args()
    checkout = Path(__file__).resolve().parents[1]
    report = os.environ.get("MARMOT_REPORT", str(checkout / "target/debug/marmot-report"))
    os.execvp(report, [report, args.endpoint, "viewer"])


if __name__ == "__main__":
    try:
        main()
    except OSError as error:
        raise SystemExit(f"make_placement: {error}") from None
