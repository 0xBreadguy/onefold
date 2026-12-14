#!/usr/bin/env python3
"""Verify or generate THIRD_PARTY_NOTICES.md from Cargo.lock via cargo metadata.

Usage:
    python3 scripts/check_notices.py            # verify parity (exits non-zero on drift)
    python3 scripts/check_notices.py --generate # regenerate THIRD_PARTY_NOTICES.md
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
NOTICES_PATH = ROOT / "THIRD_PARTY_NOTICES.md"


def collect_third_party_crates() -> list[tuple[str, str, str]]:
    proc = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    meta = json.loads(proc.stdout)
    workspace_ids = set(meta.get("workspace_members", []))
    crates: dict[tuple[str, str], str] = {}
    for pkg in meta.get("packages", []):
        if pkg.get("id") in workspace_ids:
            continue
        name = pkg["name"]
        version = pkg["version"]
        lic = pkg.get("license") or pkg.get("license_file") or "UNKNOWN"
        crates[(name, version)] = lic
    return [(name, ver, lic) for (name, ver), lic in sorted(crates.items())]


def render_notices(crates: list[tuple[str, str, str]]) -> str:
    lines = [
        "# Third-Party Notices",
        "",
        "This file is generated from `Cargo.lock` (`python3 scripts/check_notices.py --generate`).",
        "CI verifies exact parity against `Cargo.lock`.",
        "",
        "| Crate | Version | License |",
        "| --- | --- | --- |",
    ]
    for name, ver, lic in crates:
        lines.append(f"| `{name}` | `{ver}` | {lic} |")
    lines.append("")
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate", action="store_true")
    args = parser.parse_args()

    crates = collect_third_party_crates()
    expected = render_notices(crates)

    if args.generate:
        NOTICES_PATH.write_text(expected, encoding="utf-8")
        print(f"Wrote {NOTICES_PATH} ({len(crates)} crates)")
        return 0

    if not NOTICES_PATH.is_file():
        sys.stderr.write(
            f"Missing {NOTICES_PATH}; run `python3 scripts/check_notices.py --generate`\n"
        )
        return 1

    actual = NOTICES_PATH.read_text(encoding="utf-8")
    if actual != expected:
        sys.stderr.write(
            "THIRD_PARTY_NOTICES.md is out of sync with Cargo.lock.\n"
            "Run `python3 scripts/check_notices.py --generate` and commit the result.\n"
        )
        return 1

    print(f"THIRD_PARTY_NOTICES.md matches Cargo.lock ({len(crates)} crates)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
