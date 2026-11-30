#!/usr/bin/env python3
"""Validate Linux package artifacts created on Windows or macOS."""

from __future__ import annotations

import gzip
import hashlib
import io
import os
from pathlib import Path
import sys
import tarfile
import tomllib
import zlib

ROOT = Path.cwd()
OUTPUT = ROOT / "target" / "cross-platform-packages"
REPORT_DIR = ROOT / "package-probe-report"
REPORT = REPORT_DIR / "summary.md"


def ar_members(path: Path) -> dict[str, bytes]:
    data = path.read_bytes()
    if not data.startswith(b"!<arch>\n"):
        raise ValueError("missing Debian ar signature")
    members: dict[str, bytes] = {}
    offset = 8
    while offset < len(data):
        header = data[offset : offset + 60]
        if len(header) != 60 or header[58:60] != b"`\n":
            raise ValueError("invalid Debian ar member header")
        name = header[:16].decode("ascii").strip().rstrip("/")
        size = int(header[48:58].decode("ascii").strip())
        start = offset + 60
        members[name] = data[start : start + size]
        offset = start + size + (size % 2)
    return members


def gzip_members(data: bytes) -> list[bytes]:
    members: list[bytes] = []
    remaining = data
    while remaining:
        decoder = zlib.decompressobj(16 + zlib.MAX_WBITS)
        member = decoder.decompress(remaining) + decoder.flush()
        if not decoder.eof:
            raise ValueError("truncated APK gzip member")
        members.append(member)
        remaining = decoder.unused_data
    return members


def tar_entries(data: bytes) -> dict[str, tarfile.TarInfo]:
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as archive:
        return {
            (entry.name[2:] if entry.name.startswith("./") else entry.name): entry
            for entry in archive.getmembers()
        }


def one(pattern: str) -> Path:
    matches = sorted(OUTPUT.glob(pattern))
    if len(matches) != 1:
        raise ValueError(f"expected one {pattern}, found {len(matches)}")
    return matches[0]


def verify_binary(entries: dict[str, tarfile.TarInfo], label: str) -> None:
    binary = entries.get("usr/bin/evin")
    if binary is None:
        raise ValueError(f"{label}: missing usr/bin/evin")
    if binary.mode & 0o777 != 0o755:
        raise ValueError(f"{label}: usr/bin/evin mode is {binary.mode:o}, expected 755")
    if "usr/share/licenses/evin/LICENSE" not in entries:
        raise ValueError(f"{label}: missing packaged license")


def check_deb(path: Path) -> None:
    members = ar_members(path)
    if members.get("debian-binary") != b"2.0\n":
        raise ValueError("DEB: invalid debian-binary member")
    control = tar_entries(gzip.decompress(members["control.tar.gz"]))
    data = tar_entries(gzip.decompress(members["data.tar.gz"]))
    if "control" not in control:
        raise ValueError("DEB: missing control metadata")
    with tarfile.open(fileobj=io.BytesIO(gzip.decompress(members["control.tar.gz"])), mode="r:") as archive:
        control_text = archive.extractfile("control").read().decode("utf-8")
    if "Architecture: amd64\n" not in control_text:
        raise ValueError("DEB: architecture metadata is not amd64")
    if "Package: evin\n" not in control_text:
        raise ValueError("DEB: package identity is not evin")
    verify_binary(data, "DEB")


def check_apk(path: Path) -> None:
    members = gzip_members(path.read_bytes())
    if len(members) != 2:
        raise ValueError(f"APK: expected control and data gzip members, found {len(members)}")
    control = tar_entries(members[0])
    data = tar_entries(members[1])
    if ".PKGINFO" not in control:
        raise ValueError("APK: missing .PKGINFO metadata")
    with tarfile.open(fileobj=io.BytesIO(members[0]), mode="r:") as archive:
        pkginfo = archive.extractfile(".PKGINFO").read().decode("utf-8")
    if "arch = x86_64\n" not in pkginfo or "pkgname = evin\n" not in pkginfo:
        raise ValueError("APK: package identity or architecture metadata is incorrect")
    verify_binary(data, "APK")


def check_arch(path: Path) -> None:
    import zstandard

    with path.open("rb") as source:
        with zstandard.ZstdDecompressor().stream_reader(source) as reader:
            tar_data = reader.read()
    entries = tar_entries(tar_data)
    if ".PKGINFO" not in entries or ".MTREE" not in entries:
        raise ValueError("Arch: missing .PKGINFO or .MTREE metadata")
    with tarfile.open(fileobj=io.BytesIO(tar_data), mode="r:") as archive:
        pkginfo = archive.extractfile(".PKGINFO").read().decode("utf-8")
    if "arch = x86_64\n" not in pkginfo or "pkgname = evin\n" not in pkginfo:
        raise ValueError("Arch: package identity or architecture metadata is incorrect")
    verify_binary(entries, "Arch")


def check_rpm(path: Path) -> None:
    if path.read_bytes()[:4] != bytes.fromhex("edabeedb"):
        raise ValueError("RPM: missing RPM v4 lead magic")


def artifact_row(path: Path, check) -> str:
    check(path)
    data = path.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    return f"| `{path.name}` | PASS | {len(data)} | `{digest}` |"


def main() -> int:
    REPORT_DIR.mkdir(parents=True, exist_ok=True)
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    platform = os.environ.get("PROBE_PLATFORM", "unknown")
    package_outcome = os.environ.get("PACKAGE_OUTCOME", "unknown")
    rpm_test_outcome = os.environ.get("RPM_TEST_OUTCOME", "unknown")
    rows: list[str] = []
    failures: list[str] = []
    checks = [
        (f"evin_{version}-*_amd64.deb", check_deb),
        (f"evin-{version}-r*.apk", check_apk),
        (f"evin-{version}-*-x86_64.pkg.tar.zst", check_arch),
        (f"evin-{version}-*.x86_64.rpm", check_rpm),
    ]
    for pattern, check in checks:
        try:
            rows.append(artifact_row(one(pattern), check))
        except Exception as error:  # include format/parser failures in the artifact report
            rows.append(f"| `{pattern}` | FAIL | — | — |")
            failures.append(f"- `{pattern}`: {error}")

    result = (
        "PASS"
        if package_outcome == "success" and rpm_test_outcome == "success" and not failures
        else "FAIL"
    )
    lines = [
        "# Linux package host probe",
        "",
        f"- Result: **{result}**",
        f"- Host: {platform}",
        f"- Commit: `{os.environ.get('GITHUB_SHA', 'local')}`",
        f"- Run: `{os.environ.get('GITHUB_RUN_ID', 'local')}`",
        f"- Linux payload: `x86_64-unknown-linux-musl` Evin {version}",
        f"- Package task outcome: `{package_outcome}`",
        f"- RPM writer test outcome: `{rpm_test_outcome}`",
        "",
        "| Artifact | Result | Bytes | SHA-256 |",
        "| --- | --- | ---: | --- |",
        *rows,
    ]
    if failures:
        lines.extend(["", "## Failures", "", *failures])
    REPORT.write_text("\n".join(lines) + "\n")
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with open(summary_path, "a", encoding="utf-8") as summary:
            summary.write(REPORT.read_text())
    print(REPORT.read_text(), end="")
    return 0 if result == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
