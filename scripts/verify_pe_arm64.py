"""Verify Windows PE architecture (ARM64 0xAA64 / x64 0x8664) and desktop stack reserve."""
from __future__ import annotations

import argparse
import pathlib
import struct
import sys

IMAGE_FILE_MACHINE_AMD64 = 0x8664
IMAGE_FILE_MACHINE_ARM64 = 0xAA64
PE32_MAGIC = 0x10B
PE32PLUS_MAGIC = 0x20B
DEFAULT_DESKTOP_MIN_STACK_RESERVE = 8 * 1024 * 1024  # 8 MB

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


def read_pe_headers(path: pathlib.Path) -> tuple[int, int]:
    data = path.read_bytes()
    if len(data) < 0x40 or data[:2] != b"MZ":
        raise ValueError(f"{path}: not a valid MZ/PE binary")
    pe_offset = struct.unpack_from("<I", data, 0x3C)[0]
    if len(data) < pe_offset + 26 or data[pe_offset : pe_offset + 4] != b"PE\x00\x00":
        raise ValueError(f"{path}: missing PE signature at 0x{pe_offset:x}")
    machine = struct.unpack_from("<H", data, pe_offset + 4)[0]
    opt_offset = pe_offset + 24
    magic = struct.unpack_from("<H", data, opt_offset)[0]
    if magic == PE32PLUS_MAGIC:
        if len(data) < opt_offset + 80:
            raise ValueError(f"{path}: truncated PE32+ optional header")
        stack_reserve = struct.unpack_from("<Q", data, opt_offset + 72)[0]
    elif magic == PE32_MAGIC:
        if len(data) < opt_offset + 76:
            raise ValueError(f"{path}: truncated PE32 optional header")
        stack_reserve = struct.unpack_from("<I", data, opt_offset + 72)[0]
    else:
        raise ValueError(f"{path}: unsupported PE optional header magic 0x{magic:04X}")
    return machine, stack_reserve


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--arch",
        default="arm64",
        choices=sorted(ARCH_TARGETS.keys()),
        help="Expected PE target architecture (default: arm64)",
    )
    parser.add_argument(
        "--desktop-min-stack-reserve",
        type=int,
        default=DEFAULT_DESKTOP_MIN_STACK_RESERVE,
        help="Minimum SizeOfStackReserve (bytes) enforced for rustyfox.exe (default: 8388608)",
    )
    parser.add_argument(
        "--min-stack-reserve",
        type=int,
        default=0,
        help="Optional minimum SizeOfStackReserve (bytes) enforced for all verified files",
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
        machine, stack_reserve = read_pe_headers(p)
        name = MACHINE_NAMES.get(machine, f"0x{machine:04X}")
        min_stack = args.min_stack_reserve
        if p.name.lower() == "rustyfox.exe":
            min_stack = max(min_stack, args.desktop_min_stack_reserve)
        if machine != expected_machine:
            print(
                f"[FAIL] {p}: expected {expected_label} (0x{expected_machine:04X}), "
                f"got {name} (0x{machine:04X})",
                file=sys.stderr,
            )
            failed = True
            continue
        if min_stack > 0 and stack_reserve < min_stack:
            print(
                f"[FAIL] {p}: SizeOfStackReserve={stack_reserve} B "
                f"({stack_reserve // 1024} KB) < required {min_stack} B ({min_stack // 1024} KB)",
                file=sys.stderr,
            )
            failed = True
            continue
        print(
            f"[PASS] {p}: {name} (0x{machine:04X}), "
            f"SizeOfStackReserve={stack_reserve} B ({stack_reserve // 1024} KB)"
        )
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
