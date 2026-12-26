"""Anti-AI-Slop static hygiene check for RustyFox frontend source files."""
from __future__ import annotations

import pathlib
import re
import sys

BANNED_PATTERNS: list[tuple[str, re.Pattern[str]]] = [
    ("CSS gradient utility", re.compile(r"\bbg-gradient-to-[a-z]+\b")),
    ("Raw CSS gradient", re.compile(r"(?:linear|radial|conic)-gradient\s*\(", re.IGNORECASE)),
    ("Content backdrop blur", re.compile(r"\bbackdrop-blur(?:-[a-z0-9]+)?\b")),
    ("Raw CSS backdrop-filter", re.compile(r"\bbackdrop-filter\s*:", re.IGNORECASE)),
    ("AI cliché icon import", re.compile(r"\b(?:Sparkles|Wand2|Bot)\b")),
    ("SaaS heavy card shadow", re.compile(r"\bshadow-(?:xl|2xl)\b")),
    ("Oversized SaaS card radius", re.compile(r"\brounded-(?:2xl|3xl)\b")),
    ("Default purple/indigo AI palette", re.compile(r"\b(?:bg|text|border|ring|from|to)-(?:indigo|violet|purple)-\d{2,3}\b")),
    ("Forbidden brand text in UI", re.compile(r"\bFoxmail\b", re.IGNORECASE)),
    ("Broad transition: all", re.compile(r"\btransition\s*:\s*all\b|\btransition-all\b", re.IGNORECASE)),
    ("Decorative infinite animation", re.compile(r"\banimation(?:-iteration-count)?\s*:[^;]*\binfinite\b", re.IGNORECASE)),
]

EXTENSIONS = {".ts", ".tsx", ".css"}


def scan_dir(root: pathlib.Path) -> list[str]:
    findings: list[str] = []
    if not root.exists():
        return findings
    for path in sorted(root.rglob("*")):
        if not path.is_file() or path.suffix not in EXTENSIONS:
            continue
        for lineno, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
            if "ui-hygiene-allow" in line:
                continue
            for label, pattern in BANNED_PATTERNS:
                if pattern.search(line):
                    findings.append(f"{path}:{lineno}: [{label}] {line.strip()}")
    return findings


def main(argv: list[str]) -> int:
    target = pathlib.Path(argv[1]) if len(argv) > 1 else pathlib.Path("apps/rustyfox-desktop/src")
    findings = scan_dir(target)
    if findings:
        print(f"[FAIL] Found {len(findings)} anti-AI-slop UI violation(s) under {target}:", file=sys.stderr)
        for item in findings:
            print(f"  - {item}", file=sys.stderr)
        return 1
    print(f"[PASS] Anti-AI-slop UI hygiene check clean under {target}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
