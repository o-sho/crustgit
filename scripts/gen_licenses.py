#!/usr/bin/env python3
"""Generate THIRD_PARTY_LICENSES.txt from cargo metadata for Windows target."""

import json
import pathlib
import subprocess
import sys


LICENSE_PATTERNS = ("license", "copying", "notice")


def find_license_files(crate_dir: pathlib.Path) -> list[pathlib.Path]:
    files = []
    if not crate_dir.is_dir():
        return files
    for entry in sorted(crate_dir.iterdir()):
        if entry.is_file():
            lower = entry.name.lower()
            if any(lower.startswith(pat) for pat in LICENSE_PATTERNS):
                files.append(entry)
    return files


def main() -> int:
    if len(sys.argv) != 2:
        print(f"Usage: {sys.argv[0]} <output_path>", file=sys.stderr)
        return 1

    out_path = pathlib.Path(sys.argv[1])
    cmd = [
        "cargo",
        "metadata",
        "--format-version",
        "1",
        "--filter-platform",
        "x86_64-pc-windows-msvc",
    ]
    raw = subprocess.check_output(cmd, text=True)
    data = json.loads(raw)

    pkgs = [p for p in data["packages"] if p.get("source") is not None]
    pkgs.sort(key=lambda p: (p["name"].lower(), p["version"]))

    lines: list[str] = [
        "THIRD-PARTY SOFTWARE NOTICES AND INFORMATION",
        "=" * 72,
        "",
        "This package incorporates components from the third-party Rust crates",
        "listed below.",
        "",
        f"Total third-party crates: {len(pkgs)}",
        "",
        "-" * 72,
        "SUMMARY",
        "-" * 72,
    ]

    for p in pkgs:
        lic = p.get("license") or "See license file"
        lines.append(f"- {p['name']} v{p['version']} ({lic})")

    lines.extend(["", "=" * 72, "DETAILED LICENSES", "=" * 72, ""])

    for p in pkgs:
        name = p["name"]
        version = p["version"]
        lic = p.get("license") or "Unknown"
        repo = p.get("repository") or ""
        manifest_dir = pathlib.Path(p["manifest_path"]).parent

        lines.append("-" * 72)
        lines.append(f"Crate:   {name} v{version}")
        lines.append(f"License: {lic}")
        if repo:
            lines.append(f"Repo:    {repo}")
        lines.append("-" * 72)

        lic_files = find_license_files(manifest_dir)
        if not lic_files:
            lines.append("(No separate license file found in crate archive)")
            lines.append("")
        else:
            for lf in lic_files:
                lines.append(f"--- {lf.name} ---")
                try:
                    content = lf.read_text(encoding="utf-8", errors="replace").strip()
                except OSError as exc:
                    content = f"(Failed to read {lf.name}: {exc})"
                lines.append(content)
                lines.append("")

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"Generated {out_path} ({len(pkgs)} crates)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
