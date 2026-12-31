#!/usr/bin/env python3
"""Check the identity of the two signed APKs for the one-time migration."""

import argparse
from dataclasses import dataclass
from pathlib import Path
import re
import subprocess


OLD_PACKAGE = "org.hitode.launcher"
TABLET_PACKAGE = "org.hitode.launcher.tablet"


@dataclass(frozen=True)
class ApkIdentity:
    package: str
    version: int
    signers: frozenset[str]


def identity(badging: str, certificates: str) -> ApkIdentity:
    package_lines = [line for line in badging.splitlines() if line.startswith("package: ")]
    if len(package_lines) != 1:
        raise ValueError("Expected exactly one package record from aapt")
    fields = dict(re.findall(r"(\w+)='([^']*)'", package_lines[0]))
    version = fields.get("versionCode", "")
    major = fields.get("versionCodeMajor", "0")
    if not fields.get("name") or not re.fullmatch(r"[0-9]+", version) or not re.fullmatch(r"[0-9]+", major):
        raise ValueError("Missing package name or invalid version code")
    low, high = int(version), int(major)
    if not 0 < low <= 0xFFFFFFFF or not 0 <= high <= 0x7FFFFFFF:
        raise ValueError("Version code out of range")
    digests = re.findall(
        r"^Signer #[0-9]+ certificate SHA-256 digest: ([0-9a-fA-F]{64})\s*$",
        certificates,
        re.MULTILINE,
    )
    if not digests:
        raise ValueError("No verified signer certificate reported by apksigner")
    return ApkIdentity(fields["name"], (high << 32) | low, frozenset(x.lower() for x in digests))


def verify(installed: ApkIdentity, exporter: ApkIdentity, importer: ApkIdentity,
           installed_tablet: ApkIdentity | None = None) -> None:
    def upgrade(reference: ApkIdentity, candidate: ApkIdentity, package: str) -> None:
        if reference.package != package or candidate.package != package:
            raise ValueError(f"Reference and update must both use {package}")
        if not reference.signers or reference.signers != candidate.signers:
            raise ValueError(f"Signing certificates differ for {package}; do not uninstall to proceed")
        if candidate.version <= reference.version:
            raise ValueError(f"Migration update must have a higher version code for {package}")

    upgrade(installed, exporter, OLD_PACKAGE)
    if importer.package != TABLET_PACKAGE or not importer.signers:
        raise ValueError(f"Importer must be a signed {TABLET_PACKAGE} APK")
    if installed_tablet is not None:
        upgrade(installed_tablet, importer, TABLET_PACKAGE)


def read_apk(apk: Path, tools: Path) -> ApkIdentity:
    if not apk.is_file():
        raise ValueError(f"APK not found: {apk}")
    def run(program: str, *args: str) -> str:
        return subprocess.run(
            [str(tools.resolve() / program), *args, str(apk.resolve())],
            check=True, capture_output=True, text=True,
        ).stdout

    certificates = run("apksigner", "verify", "--print-certs")
    return identity(run("aapt", "dump", "badging"), certificates)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-tools", type=Path, required=True)
    parser.add_argument("--installed-old", type=Path, required=True, help="APK matching the installed old app")
    parser.add_argument("--exporter", type=Path, required=True)
    parser.add_argument("--importer", type=Path, required=True)
    parser.add_argument("--installed-tablet", type=Path, help="Required when updating an existing tablet app")
    args = parser.parse_args()
    try:
        installed = read_apk(args.installed_old, args.build_tools)
        exporter = read_apk(args.exporter, args.build_tools)
        importer = read_apk(args.importer, args.build_tools)
        tablet = read_apk(args.installed_tablet, args.build_tools) if args.installed_tablet else None
        verify(installed, exporter, importer, tablet)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Migration APK check failed: {error}\n")
    print(f"Old package: version code {installed.version} -> {exporter.version}; signer matches")
    if tablet is None:
        print(f"Tablet package: signed, version code {importer.version}; fresh install only checked")
    else:
        print(f"Tablet package: version code {tablet.version} -> {importer.version}; signer matches")


if __name__ == "__main__":
    main()
