"""Show aggregate RustSec results only. Report individual advisories privately."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile

CLEAN = "Scan complete. No findings."


def scan(binary: str) -> tuple[int, int]:
    # Keep project-local cargo-audit configuration out of the scan.
    with tempfile.TemporaryDirectory() as directory:
        result = subprocess.run(
            [binary, "audit", "--json", "--no-yanked", "--file", Path("Cargo.lock").absolute()],
            cwd=directory, capture_output=True, text=True, timeout=180,
        )
    data = json.loads(result.stdout)
    vulnerabilities = data["vulnerabilities"]
    count = len(vulnerabilities["list"])
    warnings = data["warnings"]
    if (result.stderr.strip() or result.returncode != int(count > 0)
            or data["database"]["advisory-count"] <= 0 or data["lockfile"]["dependency-count"] <= 0
            or vulnerabilities["found"] != (count > 0) or vulnerabilities["count"] != count
            or not isinstance(warnings, dict)):
        raise ValueError("Incomplete cargo-audit report")
    return count, sum(len(items) for items in warnings.values())


def report(binary: str) -> str:
    try:
        count, warnings = scan(binary)
    except (OSError, subprocess.TimeoutExpired, ValueError, KeyError, TypeError):
        return "Scan incomplete. Check cargo-audit installation, RustSec availability and Cargo.lock."
    if count or warnings:
        return f"Scan complete. Vulnerabilities {count}, warnings {warnings}. Follow SECURITY.md."
    return CLEAN


if __name__ == "__main__":
    message = report(sys.argv[1])
    if message != CLEAN:
        print(f"::warning title=Dependency audit::{message}", file=sys.stderr)
    print("## Dependency audit (advisory)\n")
    print(message)
    print("\nReproduce privately with `cargo audit --no-yanked --file Cargo.lock`.")
