"""Verify that Windows PE executables match the expected architecture (ARM64 0xAA64 or x64 0x8664)."""
from __future__ import annotations

import argparse
import pathlib
import struct
import sys

IMAGE_FILE_MACHINE_AMD64 = 0x8664
IMAGE_FILE_MACHINE_ARM64 = 0xAA64

ARCH_TARGETS = {
    "arm64": (IMAGE_FILE_MACHINE_ARM64, "ARM64"),
    "aarch64": (IMAGE_FILE_MACHINE_ARM64, "ARM64"),
    "x64": (IMAGE_FILE_MACHINE_AMD64, "x64 (AMD64)"),
    "x86_64": (IMAGE_FILE_MACHINE_AMD64, "x64 (AMD64)"),
}

MACHINE_NAMES = {
    0x014C: "x86 (I386)",
    0x8664: "x64 (AMD64)",
    0xAA64: "ARM64",
    0xA641: "ARM64EC",
}


def read_pe_machine(path: pathlib.Path) -> int:
    data = path.read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError(f"{path}: not a valid MZ/PE binary")
    pe_offset = struct.unpack_from("<I", data, 0x3C)[0]
    if len(data) < pe_offset + 6 or data[pe_offset : pe_offset + 4] != b"PE\x00\x00":
        raise ValueError(f"{path}: missing PE signature at 0x{pe_offset:x}")
    return struct.unpack_from("<H", data, pe_offset + 4)[0]


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--arch",
        default="arm64",
        choices=sorted(ARCH_TARGETS.keys()),
        help="Expected PE target architecture (default: arm64)",
    )
    parser.add_argument("files", nargs="+", help="Executable or DLL paths to verify")
    args = parser.parse_args(argv)

    expected_machine, expected_label = ARCH_TARGETS[args.arch]
    failed = False
    for raw in args.files:
        p = pathlib.Path(raw)
        if not p.is_file():
            print(f"[FAIL] {p}: file not found", file=sys.stderr)
            failed = True
            continue
        machine = read_pe_machine(p)
        name = MACHINE_NAMES.get(machine, f"0x{machine:04X}")
        if machine == expected_machine:
            print(f"[PASS] {p}: {name} (0x{machine:04X})")
        else:
            print(
                f"[FAIL] {p}: expected {expected_label} (0x{expected_machine:04X}), "
                f"got {name} (0x{machine:04X})",
                file=sys.stderr,
            )
            failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
