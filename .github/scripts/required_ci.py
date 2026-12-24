"""Report every result, including skipped and cancelled suites."""

import json
import sys

REQUIRED = ("rust", "security", "integration", "formatting", "clippy",
            "actionlint", "release", "javascript", "pr-gate")

jobs = json.load(sys.stdin)
passed = set(jobs) == set(REQUIRED)
print("## Portable checks on Ubuntu\n")
print("| Job | Result |\n|---|---|")
for name in REQUIRED:
    result = jobs.get(name, {}).get("result", "missing")
    print(f"| {name} | {result} |")
    if result != "success":
        passed = False
print("\nSwift, macOS integration and the DMG require local verification on Apple Silicon.")
if not passed:
    print("\nCheck failed jobs in Actions and compare the required jobs with the workflow's `needs` list.")
    sys.exit(1)
