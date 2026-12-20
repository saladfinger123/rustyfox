# RustyFox Phase 0 Toolchain Audit

Verified on **2026-12-20** with strict host separation:
- **Windows 11 ARM64 (Host)**: Phase 2 (`rust-anything`) and Phases 3–5 (RustyFox Rust build, Tauri 2 ARM64 build/packaging, tests, MCP).
- **WSL2 `Ubuntu-24.04` (Linux arm64)**: Phase 1 (`morluto/rea`) offline reverse engineering **only**, operating on native ext4 (`~/work/foxmail-sample`) to avoid 9P cross-filesystem I/O. No Rust toolchain installed in WSL2.

## 1. Windows 11 ARM64 Host (Verified Live)

| Component | Status | Verified Version / Path |
| :--- | :--- | :--- |
| OS Architecture | PASS | Windows 11 `Arm64` (`aarch64-pc-windows-msvc`) |
| `rustc` / `cargo` | PASS | `rustc 1.98.0 (88d9e12ae 2026-08-18)` / `cargo 1.98.0` (`%USERPROFILE%\.cargo\bin`) |
| `rustfmt` / `clippy` | PASS | `rustfmt 1.9.0-stable` / `clippy 0.1.98` (installed for `rust-anything gate`) |
| MSVC ARM64 C/C++ | PASS | `VS 2022 BuildTools` `MSVC 14.44.35207\bin\Hostarm64\arm64\cl.exe` + Windows 10 SDK |
| ARM64 `clang` | PASS | `clang 19.1.5` (`Target: aarch64-pc-windows-msvc`, bundled in VS 2022 `VC\Tools\Llvm\ARM64\bin`) |
| Edge WebView2 Runtime | PASS | `159.0.4402.55` |
| `rust-anything` | PASS | `6.3.0` (`%USERPROFILE%\.cargo\bin\rust-anything.exe`, PE Machine `0xAA64` ARM64 verified) |
| `tauri-cli` | PASS | `2.13.1` (`%USERPROFILE%\.cargo\bin\cargo-tauri.exe`, PE Machine `0xAA64` ARM64 verified) |
| Node.js / Python / `uv` | PASS | `node v26.15.0` (`win32 arm64`), `Python 3.12.10` (`arm64`), `uv` |

### Key Windows ARM64 Build Finding
- `ring v0.17.14` (used by `rustls` and `tauri-cli`) requires `clang.exe` on `PATH` when targeting `aarch64-pc-windows-msvc`.
- VS 2022 BuildTools already provides native ARM64 `clang 19.1.5` at:
  `C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin`
- `scripts/bootstrap-env.ps1` prepends both `%USERPROFILE%\.cargo\bin` and VS 2022 ARM64 LLVM to `PATH`. Verified end-to-end by compiling `tauri-cli v2.13.1` (including `ring v0.17.14`) from source in 1m 44s.

### `rust-anything doctor` Summary (Windows ARM64)
- Required core checks passing: `cargo`, `node`, `python3`, `dotnet 8.0.428`, `rustfmt`, `clippy`, `mcp server` (38 tools), `test environment`.
- Unconfigured items are optional external language runtimes (`go`, `ruby`, `java`, `php`, `swiftc`, Android SDK) and external IDE registrations (`Codex`/`Cursor`/`Gemini CLI`), which are not needed for running `rust-anything` CLI directly on TypeScript/Python oracles and RustyFox binaries.

## 2. WSL2 `Ubuntu-24.04` (Phase 1 REA Only — Verified Live)

| Component | Status | Verified Version / Location |
| :--- | :--- | :--- |
| Kernel / Arch | PASS | `Linux 6.18.58.1-microsoft-standard-WSL2 aarch64` (`953 GB` free on ext4 `/`) |
| Node.js (Linux arm64) | PASS | `v24.24.0` (`/home/yulin/.local/bin/node`, prioritized ahead of Windows interop) |
| `rea-agents` (`morluto/rea`) | PASS | `7.2.0` (`/home/yulin/.local/bin/rea`, 231 CLI commands, 288 MCP tools) |
| Unpacking & Inspection | PASS | `7zip 23.01`, `innoextract`, `cabextract 1.11`, `unzip`, `binutils 2.42` (`objdump`/`strings`/`readelf`), `sqlite3`, `radare2 5.5.0`, `openjdk-21-jdk-headless` |
| Native ext4 Staging Dir | PASS | `/home/yulin/work/` created for Phase 1 sample staging |

### Optional Deep Decompiler Note
- `rea-agents doctor` reports `node` (`24.24.0`) and `host` (`ubuntu 24.04`) healthy.
- Built-in desktop-app/resource/config/SQLite inspection plus `objdump`/`radare2` are ready immediately without further downloads.
- If Phase 1 inspection reveals opaque PE binary logic that requires full C pseudocode decompilation, REA expects **Ghidra >= 12.2** with **64-bit JDK 25+** and `GHIDRA_INSTALL_DIR` set (deferred on-demand to avoid unnecessary install weight).

## 3. Repository Scaffolding Created
- `.gitignore` — excludes `/samples/`, `*.evidence.json`, binaries, databases, secrets, and build artifacts.
- `scripts/bootstrap-env.ps1` — repeatable Windows ARM64 environment check & tool bootstrap.
- `scripts/setup-rea-wsl.sh` — repeatable WSL2 `Ubuntu-24.04` REA bootstrap.
- `scripts/verify_pe_arm64.py` — automated PE COFF `0xAA64` ARM64 binary verifier.
- `scripts/check_ui_hygiene.py` — automated anti-AI-slop static UI linter.
