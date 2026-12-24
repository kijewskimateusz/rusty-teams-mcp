"""Report every result, including skipped and cancelled suites."""

import json
import sys

jobs = json.load(sys.stdin)
print("## Portable checks on Ubuntu\n")
print("| Job | Result |\n|---|---|")
for name, job in jobs.items():
    print(f"| {name} | {job['result']} |")
print("\nSwift, macOS integration and the DMG require local verification on Apple Silicon.")
if len(jobs) != 7 or any(job["result"] != "success" for job in jobs.values()):
    sys.exit(1)
