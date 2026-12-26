"""Generate Tauri v2 `latest.json` updater manifest (ARM64 and/or x64) and `SHA256SUMS.txt`."""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import pathlib
import shutil
import tempfile


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        while chunk := f.read(1024 * 1024):
            h.update(chunk)
    return h.hexdigest()


def _platform_entry(*, version: str, repo: str, installer_name: str, signature_text: str) -> dict[str, str]:
    clean_sig = signature_text.strip()
    if not clean_sig:
        raise ValueError(f"Updater signature file for {installer_name} is empty")
    download_url = f"https://github.com/{repo}/releases/download/v{version}/{installer_name}"
    return {"signature": clean_sig, "url": download_url}


def build_manifest(
    *,
    version: str,
    notes: str,
    repo: str,
    installer_name: str | None = None,
    signature_text: str | None = None,
    arm64_installer_name: str | None = None,
    arm64_signature_text: str | None = None,
    x64_installer_name: str | None = None,
    x64_signature_text: str | None = None,
    pub_date: str | None = None,
) -> dict:
    ts = pub_date or datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    platforms: dict[str, dict[str, str]] = {}

    eff_arm64_name = arm64_installer_name or installer_name
    eff_arm64_sig = arm64_signature_text if arm64_signature_text is not None else signature_text
    if eff_arm64_name is not None and eff_arm64_sig is not None:
        entry = _platform_entry(
            version=version,
            repo=repo,
            installer_name=eff_arm64_name,
            signature_text=eff_arm64_sig,
        )
        platforms["windows-aarch64"] = dict(entry)
        platforms["windows-aarch64-nsis"] = dict(entry)

    if x64_installer_name is not None and x64_signature_text is not None:
        entry = _platform_entry(
            version=version,
            repo=repo,
            installer_name=x64_installer_name,
            signature_text=x64_signature_text,
        )
        platforms["windows-x86_64"] = dict(entry)
        platforms["windows-x86_64-nsis"] = dict(entry)

    if not platforms:
        raise ValueError("At least one architecture (arm64 or x64) installer and signature must be provided")

    return {
        "version": version,
        "notes": notes,
        "pub_date": ts,
        "platforms": platforms,
    }


def write_release_manifests(
    *,
    version: str,
    notes: str,
    repo: str,
    out_dir: pathlib.Path,
    installer: pathlib.Path | None = None,
    sig: pathlib.Path | None = None,
    arm64_installer: pathlib.Path | None = None,
    arm64_sig: pathlib.Path | None = None,
    x64_installer: pathlib.Path | None = None,
    x64_sig: pathlib.Path | None = None,
    extra_assets: list[pathlib.Path] | None = None,
) -> tuple[pathlib.Path, pathlib.Path]:
    eff_arm64_inst = arm64_installer or installer
    eff_arm64_sig = arm64_sig or sig

    if (eff_arm64_inst is None) != (eff_arm64_sig is None):
        raise ValueError("ARM64 installer and signature must be provided together")
    if (x64_installer is None) != (x64_sig is None):
        raise ValueError("x64 installer and signature must be provided together")
    if eff_arm64_inst is None and x64_installer is None:
        raise ValueError("At least one architecture installer + signature pair is required")

    arm64_sig_text = None
    if eff_arm64_inst is not None and eff_arm64_sig is not None:
        if not eff_arm64_inst.is_file():
            raise FileNotFoundError(f"ARM64 installer not found: {eff_arm64_inst}")
        if not eff_arm64_sig.is_file():
            raise FileNotFoundError(f"ARM64 signature file not found: {eff_arm64_sig}")
        arm64_sig_text = eff_arm64_sig.read_text(encoding="utf-8")

    x64_sig_text = None
    if x64_installer is not None and x64_sig is not None:
        if not x64_installer.is_file():
            raise FileNotFoundError(f"x64 installer not found: {x64_installer}")
        if not x64_sig.is_file():
            raise FileNotFoundError(f"x64 signature file not found: {x64_sig}")
        x64_sig_text = x64_sig.read_text(encoding="utf-8")

    out_dir.mkdir(parents=True, exist_ok=True)
    manifest = build_manifest(
        version=version,
        notes=notes,
        repo=repo,
        arm64_installer_name=eff_arm64_inst.name if eff_arm64_inst else None,
        arm64_signature_text=arm64_sig_text,
        x64_installer_name=x64_installer.name if x64_installer else None,
        x64_signature_text=x64_sig_text,
    )
    latest_path = out_dir / "latest.json"
    latest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    assets_for_sums: list[pathlib.Path] = []
    if eff_arm64_inst is not None and eff_arm64_sig is not None:
        assets_for_sums.extend([eff_arm64_inst, eff_arm64_sig])
    if x64_installer is not None and x64_sig is not None:
        assets_for_sums.extend([x64_installer, x64_sig])
    assets_for_sums.append(latest_path)
    if extra_assets:
        assets_for_sums.extend(extra_assets)

    seen_names: set[str] = set()
    lines: list[str] = []
    for asset in assets_for_sums:
        if not asset.is_file():
            raise FileNotFoundError(f"Extra asset not found: {asset}")
        if asset.name in seen_names:
            continue
        seen_names.add(asset.name)
        lines.append(f"{sha256_file(asset)}  {asset.name}")

    sums_path = out_dir / "SHA256SUMS.txt"
    sums_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return latest_path, sums_path


def run_self_test() -> None:
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="rf_manifest_test_"))
    try:
        inst_arm64 = tmp / "RustyFox_0.2.0_arm64-setup.exe"
        sig_arm64 = tmp / "RustyFox_0.2.0_arm64-setup.exe.sig"
        inst_x64 = tmp / "RustyFox_0.2.0_x64-setup.exe"
        sig_x64 = tmp / "RustyFox_0.2.0_x64-setup.exe.sig"
        cli = tmp / "rustyfox-cli-0.2.0-windows-arm64.exe"
        inst_arm64.write_bytes(b"fake-nsis-arm64")
        sig_arm64.write_text("untrusted comment: arm64\nAAAA\n", encoding="utf-8")
        inst_x64.write_bytes(b"fake-nsis-x64")
        sig_x64.write_text("untrusted comment: x64\nBBBB\n", encoding="utf-8")
        cli.write_bytes(b"fake-cli-payload")

        # 1. Backward-compatible single-arch ARM64 call
        latest1, sums1 = write_release_manifests(
            version="0.2.0",
            notes="ARM64 release notes",
            repo="saladfinger123/rustyfox",
            installer=inst_arm64,
            sig=sig_arm64,
            extra_assets=[cli],
            out_dir=tmp / "arm64_only",
        )
        parsed1 = json.loads(latest1.read_text(encoding="utf-8"))
        assert parsed1["version"] == "0.2.0"
        assert parsed1["platforms"]["windows-aarch64"]["signature"] == "untrusted comment: arm64\nAAAA"
        assert "windows-x86_64" not in parsed1["platforms"]
        assert len(sums1.read_text(encoding="utf-8").strip().splitlines()) == 4

        # 2. Single-arch x64 call
        latest2, sums2 = write_release_manifests(
            version="0.2.0",
            notes="x64 release notes",
            repo="saladfinger123/rustyfox",
            x64_installer=inst_x64,
            x64_sig=sig_x64,
            out_dir=tmp / "x64_only",
        )
        parsed2 = json.loads(latest2.read_text(encoding="utf-8"))
        assert parsed2["platforms"]["windows-x86_64"]["url"].endswith("RustyFox_0.2.0_x64-setup.exe")
        assert parsed2["platforms"]["windows-x86_64-nsis"]["signature"] == "untrusted comment: x64\nBBBB"
        assert "windows-aarch64" not in parsed2["platforms"]
        assert len(sums2.read_text(encoding="utf-8").strip().splitlines()) == 3

        # 3. Dual-arch ARM64 + x64 call
        latest3, sums3 = write_release_manifests(
            version="0.2.0",
            notes='Dual-arch notes with "quotes" & unicode 中文',
            repo="saladfinger123/rustyfox",
            arm64_installer=inst_arm64,
            arm64_sig=sig_arm64,
            x64_installer=inst_x64,
            x64_sig=sig_x64,
            out_dir=tmp / "dual",
        )
        parsed3 = json.loads(latest3.read_text(encoding="utf-8"))
        for key in ("windows-aarch64", "windows-aarch64-nsis", "windows-x86_64", "windows-x86_64-nsis"):
            assert key in parsed3["platforms"], f"missing {key}"
        assert parsed3["platforms"]["windows-aarch64"]["url"].endswith("RustyFox_0.2.0_arm64-setup.exe")
        assert parsed3["platforms"]["windows-x86_64"]["url"].endswith("RustyFox_0.2.0_x64-setup.exe")
        assert len(sums3.read_text(encoding="utf-8").strip().splitlines()) == 5
        print("[PASS] generate_updater_manifest.py self-test OK (arm64, x64, dual-arch)")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--version", default="")
    parser.add_argument("--notes", default="")
    parser.add_argument("--notes-file", type=pathlib.Path, default=None)
    parser.add_argument("--repo", default="saladfinger123/rustyfox")
    parser.add_argument("--installer", type=pathlib.Path, default=None)
    parser.add_argument("--sig", type=pathlib.Path, default=None)
    parser.add_argument("--arm64-installer", type=pathlib.Path, default=None)
    parser.add_argument("--arm64-sig", type=pathlib.Path, default=None)
    parser.add_argument("--x64-installer", type=pathlib.Path, default=None)
    parser.add_argument("--x64-sig", type=pathlib.Path, default=None)
    parser.add_argument("--extra-assets", nargs="*", type=pathlib.Path, default=[])
    parser.add_argument("--out-dir", type=pathlib.Path, default=None)
    args = parser.parse_args()

    if args.self_test:
        run_self_test()
        return 0

    notes_text = args.notes
    if args.notes_file is not None:
        notes_text = args.notes_file.read_text(encoding="utf-8").strip()

    has_arm64 = bool(args.arm64_installer or args.installer) and bool(args.arm64_sig or args.sig)
    has_x64 = bool(args.x64_installer and args.x64_sig)
    if not args.version or not args.out_dir or not (has_arm64 or has_x64):
        parser.error(
            "--version, --out-dir, and at least one installer+sig pair (--installer/--sig, "
            "--arm64-installer/--arm64-sig, or --x64-installer/--x64-sig) are required"
        )

    latest, sums = write_release_manifests(
        version=args.version,
        notes=notes_text,
        repo=args.repo,
        installer=args.installer,
        sig=args.sig,
        arm64_installer=args.arm64_installer,
        arm64_sig=args.arm64_sig,
        x64_installer=args.x64_installer,
        x64_sig=args.x64_sig,
        extra_assets=args.extra_assets,
        out_dir=args.out_dir,
    )
    print(f"Wrote {latest} and {sums}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
