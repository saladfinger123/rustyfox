"""Verify that Windows PE executables target native ARM64 (IMAGE_FILE_MACHINE_ARM64 = 0xAA64)."""
from __future__ import annotations

import pathlib
import struct
import sys

IMAGE_FILE_MACHINE_ARM64 = 0xAA64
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
    if not argv:
        print("Usage: verify_pe_arm64.py <exe-or-dll> [...]", file=sys.stderr)
        return 2
    failed = False
    for raw in argv:
        p = pathlib.Path(raw)
        if not p.is_file():
            print(f"[FAIL] {p}: file not found", file=sys.stderr)
            failed = True
            continue
        machine = read_pe_machine(p)
        name = MACHINE_NAMES.get(machine, f"0x{machine:04X}")
        if machine == IMAGE_FILE_MACHINE_ARM64:
            print(f"[PASS] {p}: {name} (0x{machine:04X})")
        else:
            print(f"[FAIL] {p}: expected ARM64 (0xAA64), got {name} (0x{machine:04X})", file=sys.stderr)
            failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
