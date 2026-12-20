"""Generate Tauri v2 `latest.json` updater manifest and `SHA256SUMS.txt` for RustyFox releases."""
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


def build_manifest(
    *,
    version: str,
    notes: str,
    repo: str,
    installer_name: str,
    signature_text: str,
    pub_date: str | None = None,
) -> dict:
    clean_sig = signature_text.strip()
    if not clean_sig:
        raise ValueError("Updater signature file is empty")
    ts = pub_date or datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    download_url = f"https://github.com/{repo}/releases/download/v{version}/{installer_name}"
    entry = {"signature": clean_sig, "url": download_url}
    return {
        "version": version,
        "notes": notes,
        "pub_date": ts,
        "platforms": {
            "windows-aarch64": dict(entry),
            "windows-aarch64-nsis": dict(entry),
        },
    }


def write_release_manifests(
    *,
    version: str,
    notes: str,
    repo: str,
    installer: pathlib.Path,
    sig: pathlib.Path,
    extra_assets: list[pathlib.Path],
    out_dir: pathlib.Path,
) -> tuple[pathlib.Path, pathlib.Path]:
    if not installer.is_file():
        raise FileNotFoundError(f"Installer not found: {installer}")
    if not sig.is_file():
        raise FileNotFoundError(f"Signature file not found: {sig}")
    sig_text = sig.read_text(encoding="utf-8")

    out_dir.mkdir(parents=True, exist_ok=True)
    manifest = build_manifest(
        version=version,
        notes=notes,
        repo=repo,
        installer_name=installer.name,
        signature_text=sig_text,
    )
    latest_path = out_dir / "latest.json"
    latest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    assets_for_sums = [installer, sig, latest_path, *extra_assets]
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
        inst = tmp / "RustyFox_0.0.2_arm64-setup.exe"
        sig = tmp / "RustyFox_0.0.2_arm64-setup.exe.sig"
        cli = tmp / "rustyfox-cli-0.0.2-windows-arm64.exe"
        inst.write_bytes(b"fake-nsis-payload")
        sig.write_text("untrusted comment: sig\nAAAA\n", encoding="utf-8")
        cli.write_bytes(b"fake-cli-payload")

        latest, sums = write_release_manifests(
            version="0.0.2",
            notes="Test release notes",
            repo="saladfinger123/rustyfox",
            installer=inst,
            sig=sig,
            extra_assets=[cli],
            out_dir=tmp,
        )
        parsed = json.loads(latest.read_text(encoding="utf-8"))
        assert parsed["version"] == "0.0.2"
        assert parsed["platforms"]["windows-aarch64"]["signature"] == "untrusted comment: sig\nAAAA"
        assert parsed["platforms"]["windows-aarch64-nsis"]["url"].endswith("RustyFox_0.0.2_arm64-setup.exe")
        sum_lines = sums.read_text(encoding="utf-8").strip().splitlines()
        assert len(sum_lines) == 4
        print("[PASS] generate_updater_manifest.py self-test OK")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--version", default="")
    parser.add_argument("--notes", default="")
    parser.add_argument("--repo", default="saladfinger123/rustyfox")
    parser.add_argument("--installer", type=pathlib.Path)
    parser.add_argument("--sig", type=pathlib.Path)
    parser.add_argument("--extra-assets", nargs="*", type=pathlib.Path, default=[])
    parser.add_argument("--out-dir", type=pathlib.Path)
    args = parser.parse_args()

    if args.self_test:
        run_self_test()
        return 0

    if not args.version or not args.installer or not args.sig or not args.out_dir:
        parser.error("--version, --installer, --sig, and --out-dir are required unless --self-test is passed")

    latest, sums = write_release_manifests(
        version=args.version,
        notes=args.notes,
        repo=args.repo,
        installer=args.installer,
        sig=args.sig,
        extra_assets=args.extra_assets,
        out_dir=args.out_dir,
    )
    print(f"Wrote {latest} and {sums}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
