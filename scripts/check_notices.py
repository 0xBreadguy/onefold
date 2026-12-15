#!/usr/bin/env python3
"""Verify or generate THIRD_PARTY_NOTICES.md and full release license bundles from Cargo.lock.

Usage:
    python3 scripts/check_notices.py                              # verify parity (exits non-zero on drift)
    python3 scripts/check_notices.py --generate                   # regenerate THIRD_PARTY_NOTICES.md
    python3 scripts/check_notices.py --licenses-out FILE          # write full license texts for binary releases
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
NOTICES_PATH = ROOT / "THIRD_PARTY_NOTICES.md"
LICENSE_PREFIXES = ("LICENSE", "LICENCE", "COPYING", "NOTICE")


def load_cargo_metadata() -> dict:
    proc = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--locked"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(proc.stdout)


def collect_third_party_packages() -> list[dict]:
    meta = load_cargo_metadata()
    workspace_ids = set(meta.get("workspace_members", []))
    by_key: dict[tuple[str, str], dict] = {}
    for pkg in meta.get("packages", []):
        if pkg.get("id") in workspace_ids:
            continue
        key = (pkg["name"], pkg["version"])
        by_key[key] = pkg
    return [by_key[key] for key in sorted(by_key)]


def collect_third_party_crates() -> list[tuple[str, str, str]]:
    out: list[tuple[str, str, str]] = []
    for pkg in collect_third_party_packages():
        lic = pkg.get("license") or pkg.get("license_file") or "UNKNOWN"
        out.append((pkg["name"], pkg["version"], lic))
    return out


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


def find_license_files(crate_dir: Path, explicit_license_file: str | None) -> list[Path]:
    found: list[Path] = []
    if explicit_license_file:
        candidate = (crate_dir / explicit_license_file).resolve()
        if candidate.is_file():
            found.append(candidate)
    if crate_dir.is_dir():
        for entry in sorted(crate_dir.iterdir()):
            if not entry.is_file():
                continue
            upper = entry.name.upper()
            if any(upper == prefix or upper.startswith(prefix + "-") or upper.startswith(prefix + ".") or upper.startswith(prefix + "_") for prefix in LICENSE_PREFIXES):
                resolved = entry.resolve()
                if resolved not in found:
                    found.append(resolved)
    return found


def render_license_bundle(packages: list[dict]) -> str:
    sections: list[str] = [
        "onefold — Third-Party License Texts",
        "===================================",
        "",
        "This bundle contains the license and notice texts for third-party crates",
        "statically linked into prebuilt onefold release binaries.",
        "",
    ]

    missing_texts: list[str] = []
    for pkg in packages:
        name = pkg["name"]
        version = pkg["version"]
        lic = pkg.get("license") or pkg.get("license_file") or "UNKNOWN"
        repo = pkg.get("repository") or ""
        manifest_path = Path(pkg["manifest_path"])
        crate_dir = manifest_path.parent
        files = find_license_files(crate_dir, pkg.get("license_file"))

        header = f"--- {name} {version} ({lic}) ---"
        sections.append("=" * len(header))
        sections.append(header)
        if repo:
            sections.append(f"Repository: {repo}")
        sections.append("=" * len(header))
        sections.append("")

        if not files:
            missing_texts.append(f"{name} {version}")
            sections.append(
                f"(No LICENSE/NOTICE file was distributed in the crate source archive; declared SPDX expression: {lic})"
            )
            sections.append("")
            continue

        for lf in files:
            sections.append(f"## {lf.name}")
            sections.append("")
            text = lf.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            sections.append(text)
            sections.append("")

    if missing_texts:
        sys.stderr.write(
            f"Note: {len(missing_texts)} crate(s) had no local LICENSE file in cargo cache: {', '.join(missing_texts)}\n"
        )
    return "\n".join(sections)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--generate", action="store_true")
    parser.add_argument(
        "--licenses-out",
        type=Path,
        default=None,
        help="Write full third-party license texts for binary release archives to this path.",
    )
    args = parser.parse_args()

    packages = collect_third_party_packages()
    crates = [
        (pkg["name"], pkg["version"], pkg.get("license") or pkg.get("license_file") or "UNKNOWN")
        for pkg in packages
    ]
    expected = render_notices(crates)

    if args.licenses_out is not None:
        bundle = render_license_bundle(packages)
        args.licenses_out.parent.mkdir(parents=True, exist_ok=True)
        args.licenses_out.write_text(bundle, encoding="utf-8")
        print(f"Wrote {args.licenses_out} ({len(packages)} crates)")
        if not args.generate:
            return 0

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
