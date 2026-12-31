#Requires -Version 5.1
<#
.SYNOPSIS
    Dual-architecture Windows 10/11 (x64 & ARM64) local release pipeline for RustyFox.
    Supports cross-compiling x86_64-pc-windows-msvc from Windows 11 ARM64 (or native builds).
    NEVER prints, logs, or commits the updater private key; signs strictly by file path.
    NEVER executes `git push` or `gh release create` — stages verified artifacts in dist-release/v<Version>.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [ValidateSet('arm64', 'x64', 'all')]
    [string]$Arch = 'all',

    [string]$Notes = '',
    [string]$NotesFile = '',
    [switch]$BumpVersion,
    [string]$KeyPath = (Join-Path $env:USERPROFILE '.tauri\rustyfox-updater.key'),
    [string]$OutDir = '',
    [string]$ReuseExistingArm64Dir = '',
    [string]$Repo = 'saladfinger123/rustyfox',
    [switch]$DryRun,
    [switch]$SkipChecks,
    [switch]$AllowDirty,
    [switch]$SkipChangelogCheck
)

$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$') {
    throw "Invalid SemVer version: '$Version'"
}

$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $repoRoot (Join-Path 'dist-release' "v$Version")
} elseif (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = Join-Path $repoRoot $OutDir
}

$cargoArm64 = Join-Path $PSScriptRoot 'cargo-arm64.ps1'
$checkAll = Join-Path $PSScriptRoot 'check-all.ps1'
$verifyPe = Join-Path $PSScriptRoot 'verify_pe_arm64.py'
$genManifest = Join-Path $PSScriptRoot 'generate_updater_manifest.py'

$rootCargoPath = Join-Path $repoRoot 'Cargo.toml'
$pkgJsonPath = Join-Path $repoRoot 'apps\rustyfox-desktop\package.json'
$tauriCargoPath = Join-Path $repoRoot 'apps\rustyfox-desktop\src-tauri\Cargo.toml'
$tauriConfPath = Join-Path $repoRoot 'apps\rustyfox-desktop\src-tauri\tauri.conf.json'
$skillMdPath = Join-Path $repoRoot 'skills\rustyfox\SKILL.md'
$changelogPath = Join-Path $repoRoot 'CHANGELOG.md'

$archSpecs = [ordered]@{
    arm64 = @{
        Triple = 'aarch64-pc-windows-msvc'
        NsisArch = 'arm64'
        LlvmBin = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin'
        PeArch = 'arm64'
    }
    x64 = @{
        Triple = 'x86_64-pc-windows-msvc'
        NsisArch = 'x64'
        LlvmBin = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\x64\bin'
        PeArch = 'x64'
    }
}

$selectedArches = if ($Arch -eq 'all') { @('arm64', 'x64') } else { @($Arch) }

function Read-ManifestVersions {
    $rootCargo = Get-Content -Raw -Encoding UTF8 $rootCargoPath
    $pkgJson = Get-Content -Raw -Encoding UTF8 $pkgJsonPath | ConvertFrom-Json
    $tauriCargo = Get-Content -Raw -Encoding UTF8 $tauriCargoPath
    $tauriConf = Get-Content -Raw -Encoding UTF8 $tauriConfPath | ConvertFrom-Json
    $skillMd = Get-Content -Raw -Encoding UTF8 $skillMdPath

    $rootMatch = [regex]::Match($rootCargo, '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"')
    $tauriMatch = [regex]::Match($tauriCargo, '(?ms)\[package\].*?^version\s*=\s*"([^"]+)"')
    $skillMatch = [regex]::Match($skillMd, '(?ms)\A---\r?\n.*?^version:\s*"?([^"\r\n]+)"?\r?$.*?^---')

    return [ordered]@{
        'Cargo.toml' = $(if ($rootMatch.Success) { $rootMatch.Groups[1].Value } else { '<missing>' })
        'package.json' = [string]$pkgJson.version
        'src-tauri/Cargo.toml' = $(if ($tauriMatch.Success) { $tauriMatch.Groups[1].Value } else { '<missing>' })
        'tauri.conf.json' = [string]$tauriConf.version
        'skills/rustyfox/SKILL.md' = $(if ($skillMatch.Success) { $skillMatch.Groups[1].Value.Trim() } else { '<missing>' })
    }
}

function Set-ManifestVersions {
    param([string]$TargetVersion)

    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)

    $rootCargo = Get-Content -Raw -Encoding UTF8 $rootCargoPath
    $rootNext = [regex]::Replace($rootCargo, '(?ms)(\[workspace\.package\].*?^version\s*=\s*")[^"]+(")', "`${1}$TargetVersion`${2}", 1)
    [System.IO.File]::WriteAllText($rootCargoPath, $rootNext, $utf8NoBom)

    $pkgJson = Get-Content -Raw -Encoding UTF8 $pkgJsonPath
    $pkgNext = [regex]::Replace($pkgJson, '(?m)^(\s*"version"\s*:\s*")[^"]+(")', "`${1}$TargetVersion`${2}", 1)
    [System.IO.File]::WriteAllText($pkgJsonPath, $pkgNext, $utf8NoBom)

    $tauriCargo = Get-Content -Raw -Encoding UTF8 $tauriCargoPath
    $tauriNext = [regex]::Replace($tauriCargo, '(?ms)(\[package\].*?^version\s*=\s*")[^"]+(")', "`${1}$TargetVersion`${2}", 1)
    [System.IO.File]::WriteAllText($tauriCargoPath, $tauriNext, $utf8NoBom)

    $tauriConf = Get-Content -Raw -Encoding UTF8 $tauriConfPath
    $confNext = [regex]::Replace($tauriConf, '(?m)^(\s*"version"\s*:\s*")[^"]+(")', "`${1}$TargetVersion`${2}", 1)
    [System.IO.File]::WriteAllText($tauriConfPath, $confNext, $utf8NoBom)

    $skillMd = Get-Content -Raw -Encoding UTF8 $skillMdPath
    $skillNext = [regex]::Replace($skillMd, '(?m)^(version:\s*")[^"]+(")', "`${1}$TargetVersion`${2}", 1)
    [System.IO.File]::WriteAllText($skillMdPath, $skillNext, $utf8NoBom)
}

function Run-Checked {
    param([string]$Label, [scriptblock]$Action)
    Write-Host "`n==> $Label" -ForegroundColor Cyan
    & $Action
    if ($LASTEXITCODE -ne 0) {
        throw "Step failed ($Label), exit code $LASTEXITCODE"
    }
}

Push-Location $repoRoot
try {
    if (-not $AllowDirty) {
        $dirty = git status --porcelain
        if ($LASTEXITCODE -ne 0) { throw 'git status failed' }
        if ($dirty) {
            throw "Working tree is not clean. Commit/stash changes or pass -AllowDirty.`n$dirty"
        }
    }

    if (-not (Test-Path -LiteralPath $KeyPath)) {
        throw "Updater signing key file not found at '$KeyPath'"
    }
    $resolvedKeyPath = (Resolve-Path -LiteralPath $KeyPath).Path

    $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
    $savedPathForCheck = $env:PATH
    if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
        $env:PATH = "$cargoBin;$env:PATH"
    }
    try {
        $installedTargets = @(rustup target list --installed)
        if ($LASTEXITCODE -ne 0) { throw 'rustup target list failed' }
        foreach ($a in $selectedArches) {
            $triple = $archSpecs[$a].Triple
            if ($installedTargets -notcontains $triple) {
                throw "Rust target '$triple' is not installed. Run: rustup target add $triple"
            }
        }
    } finally {
        $env:PATH = $savedPathForCheck
    }

    $versionsBefore = Read-ManifestVersions
    if ($BumpVersion -and -not $DryRun) {
        Write-Host "Bumping 5 version manifests (incl. skills/rustyfox/SKILL.md) to $Version..." -ForegroundColor Yellow
        Set-ManifestVersions -TargetVersion $Version
        $versionsBefore = Read-ManifestVersions
    }

    if (-not $BumpVersion) {
        foreach ($entry in $versionsBefore.GetEnumerator()) {
            if ($entry.Value -ne $Version) {
                throw "Version mismatch in $($entry.Key): found '$($entry.Value)', expected '$Version' (pass -BumpVersion to update all 5 files)."
            }
        }
    }

    if (-not $SkipChangelogCheck) {
        $changelog = Get-Content -Raw -Encoding UTF8 $changelogPath
        $escapedVer = [regex]::Escape($Version)
        if ($changelog -notmatch "(?m)^## \[$escapedVer\]") {
            throw "CHANGELOG.md does not contain a '## [$Version]' heading (or pass -SkipChangelogCheck)."
        }
    }

    if (-not [string]::IsNullOrWhiteSpace($NotesFile)) {
        $Notes = (Get-Content -Raw -Encoding UTF8 $NotesFile).Trim()
    }
    if ([string]::IsNullOrWhiteSpace($Notes)) {
        $Notes = "RustyFox v$Version release for Windows (x64 & ARM64)"
    }

    if ($DryRun) {
        Write-Host "`n[DRY-RUN] RustyFox Windows Release Plan:" -ForegroundColor Green
        Write-Host "  Target Version  : $Version"
        Write-Host "  Architectures   : $($selectedArches -join ', ')"
        Write-Host "  Reuse ARM64 Dir : $(if ($ReuseExistingArm64Dir) { $ReuseExistingArm64Dir } else { '<none>' })"
        Write-Host "  Repo            : $Repo"
        Write-Host "  Signing KeyPath : $resolvedKeyPath (verified via Test-Path; contents never read)"
        Write-Host "  OutDir          : $OutDir"
        foreach ($kv in $versionsBefore.GetEnumerator()) {
            Write-Host "    - $($kv.Key): $($kv.Value)"
        }
        return
    }

    if (-not $SkipChecks) {
        Run-Checked 'Full local verification gate (scripts/check-all.ps1)' {
            & $checkAll
        }
        Run-Checked 'cargo audit (root Cargo.lock)' {
            & $cargoArm64 audit
        }
        Run-Checked 'cargo audit (apps/rustyfox-desktop/src-tauri/Cargo.lock)' {
            # RUSTSEC-2026-0724 affects Linux-only D-Bus crate `zbus` (unused on Windows targets;
            # Windows target advisories are still enforced strictly by `cargo-deny check`).
            & $cargoArm64 audit --file apps/rustyfox-desktop/src-tauri/Cargo.lock --ignore RUSTSEC-2026-0724
        }
        Run-Checked 'Updater manifest script self-test' {
            $env:PYTHONDONTWRITEBYTECODE = '1'
            uv run python $genManifest --self-test
        }
    }

    $stagedInstallers = @{}
    $stagedSigs = @{}

    # Preserve existing ARM64 installer+sig when merging x64 into an existing release
    $reusedArm64Tmp = $null
    if (-not [string]::IsNullOrWhiteSpace($ReuseExistingArm64Dir) -and ($selectedArches -notcontains 'arm64')) {
        $srcArm64Inst = Join-Path $ReuseExistingArm64Dir "RustyFox_${Version}_arm64-setup.exe"
        $srcArm64Sig = "$srcArm64Inst.sig"
        if (-not (Test-Path -LiteralPath $srcArm64Inst) -or -not (Test-Path -LiteralPath $srcArm64Sig)) {
            throw "ReuseExistingArm64Dir missing ARM64 installer or .sig: $srcArm64Inst"
        }
        $reusedArm64Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("rf_arm64_reuse_" + [Guid]::NewGuid().ToString('N'))
        New-Item -ItemType Directory -Path $reusedArm64Tmp -Force | Out-Null
        Copy-Item -LiteralPath $srcArm64Inst -Destination (Join-Path $reusedArm64Tmp "RustyFox_${Version}_arm64-setup.exe") -Force
        Copy-Item -LiteralPath $srcArm64Sig -Destination (Join-Path $reusedArm64Tmp "RustyFox_${Version}_arm64-setup.exe.sig") -Force
    }

    $builtArtifacts = @{}
    $sidecarDir = Join-Path $repoRoot 'apps\rustyfox-desktop\src-tauri\binaries'

    try {
        foreach ($a in $selectedArches) {
            $spec = $archSpecs[$a]
            $triple = $spec.Triple
            $nsisArch = $spec.NsisArch
            $llvmBin = $spec.LlvmBin
            $peArch = $spec.PeArch

            $cliTargetExe = Join-Path $repoRoot "target\$triple\release\rustyfox-cli.exe"
            $mcpTargetExe = Join-Path $repoRoot "target\$triple\release\rustyfox-mcp.exe"
            $desktopExe = Join-Path $repoRoot "apps\rustyfox-desktop\src-tauri\target\$triple\release\rustyfox.exe"
            $installerName = "RustyFox_${Version}_${nsisArch}-setup.exe"
            $installerPath = Join-Path $repoRoot "apps\rustyfox-desktop\src-tauri\target\$triple\release\bundle\nsis\$installerName"
            $sigPath = "$installerPath.sig"

            $prevKeyEnv = $env:TAURI_SIGNING_PRIVATE_KEY
            $prevKeyPassEnv = $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
            $prevPath = $env:PATH
            try {
                if (Test-Path $llvmBin) {
                    $env:PATH = "$cargoBin;$llvmBin;$prevPath"
                } else {
                    $env:PATH = "$cargoBin;$prevPath"
                }
                $env:TAURI_SIGNING_PRIVATE_KEY = $resolvedKeyPath
                if (-not (Test-Path env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD)) {
                    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ''
                }

                Run-Checked "Build $a ($triple) release CLI & MCP binaries" {
                    cargo build --release --target $triple --bin rustyfox-cli --bin rustyfox-mcp
                }

                if (Test-Path -LiteralPath $sidecarDir) {
                    Remove-Item -LiteralPath $sidecarDir -Recurse -Force
                }
                New-Item -ItemType Directory -Path $sidecarDir -Force | Out-Null
                Copy-Item -LiteralPath $cliTargetExe -Destination (Join-Path $sidecarDir "rustyfox-cli-$triple.exe") -Force
                Copy-Item -LiteralPath $mcpTargetExe -Destination (Join-Path $sidecarDir "rustyfox-mcp-$triple.exe") -Force

                Run-Checked "Build unified $a ($triple) NSIS installer (with CLI/MCP sidecars)" {
                    Push-Location (Join-Path $repoRoot 'apps\rustyfox-desktop')
                    try {
                        cargo tauri build --target $triple --bundles nsis --config src-tauri/tauri.release.conf.json
                    } finally {
                        Pop-Location
                    }
                }

                if (-not (Test-Path -LiteralPath $installerPath)) {
                    throw "Expected NSIS installer missing: $installerPath"
                }

                $renderedNsi = Join-Path $repoRoot "apps\rustyfox-desktop\src-tauri\target\$triple\release\nsis\$nsisArch\installer.nsi"
                if (-not (Test-Path -LiteralPath $renderedNsi)) {
                    throw "Expected rendered NSIS script missing: $renderedNsi"
                }
                $nsiText = Get-Content -Raw -Encoding UTF8 $renderedNsi
                foreach ($needle in @('oname=rustyfox-cli.exe', 'oname=rustyfox-mcp.exe', 'NSIS_HOOK_POSTINSTALL')) {
                    if ($nsiText -notmatch [regex]::Escape($needle)) {
                        throw "Rendered $a installer.nsi missing required sidecar/hook directive '$needle'"
                    }
                }

                if (-not (Test-Path -LiteralPath $sigPath)) {
                    Run-Checked "Sign $a NSIS installer via cargo tauri signer sign -f" {
                        Push-Location (Join-Path $repoRoot 'apps\rustyfox-desktop')
                        try {
                            cargo tauri signer sign -f $resolvedKeyPath --app-version $Version $installerPath
                        } finally {
                            Pop-Location
                        }
                    }
                }

                if (-not (Test-Path -LiteralPath $sigPath)) {
                    throw "Updater signature file missing after build/sign: $sigPath"
                }

                Run-Checked "Verify PE ($peArch) on all 3 $a release binaries" {
                    $env:PYTHONDONTWRITEBYTECODE = '1'
                    uv run python $verifyPe --arch $peArch $cliTargetExe $mcpTargetExe $desktopExe
                }

                Run-Checked "rust-anything app replay (mail-send, $a)" {
                    rust-anything app replay specs/app-gates/mail-send --build $cliTargetExe
                }
                Run-Checked "rust-anything app replay (mcp-policy, $a)" {
                    rust-anything app replay specs/app-gates/mcp-policy --build $mcpTargetExe
                }

                $builtArtifacts[$a] = @{
                    InstallerName = $installerName
                    InstallerPath = $installerPath
                    SigPath = $sigPath
                }
            } finally {
                if (Test-Path -LiteralPath $sidecarDir) {
                    Remove-Item -LiteralPath $sidecarDir -Recurse -Force -ErrorAction SilentlyContinue
                }
                $env:PATH = $prevPath
                if ($null -eq $prevKeyEnv) { Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY -ErrorAction SilentlyContinue } else { $env:TAURI_SIGNING_PRIVATE_KEY = $prevKeyEnv }
                if ($null -eq $prevKeyPassEnv) { Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue } else { $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $prevKeyPassEnv }
            }
        }

        Run-Checked 'Verify bindings.ts zero drift' {
            git diff --exit-code apps/rustyfox-desktop/src/bindings.ts
        }

        if (Test-Path -LiteralPath $OutDir) {
            Remove-Item -LiteralPath $OutDir -Recurse -Force
        }
        New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

        if ($reusedArm64Tmp) {
            $arm64Name = "RustyFox_${Version}_arm64-setup.exe"
            $dstInst = Join-Path $OutDir $arm64Name
            $dstSig = "$dstInst.sig"
            Copy-Item -LiteralPath (Join-Path $reusedArm64Tmp $arm64Name) -Destination $dstInst -Force
            Copy-Item -LiteralPath (Join-Path $reusedArm64Tmp "$arm64Name.sig") -Destination $dstSig -Force
            $stagedInstallers['arm64'] = $dstInst
            $stagedSigs['arm64'] = $dstSig
        }

        foreach ($a in $builtArtifacts.Keys) {
            $info = $builtArtifacts[$a]
            $dstInst = Join-Path $OutDir $info.InstallerName
            $dstSig = "$dstInst.sig"
            Copy-Item -LiteralPath $info.InstallerPath -Destination $dstInst -Force
            Copy-Item -LiteralPath $info.SigPath -Destination $dstSig -Force
            $stagedInstallers[$a] = $dstInst
            $stagedSigs[$a] = $dstSig
        }

        Run-Checked 'Generate latest.json updater manifest & SHA256SUMS.txt' {
            $tmpNotes = [System.IO.Path]::GetTempFileName()
            try {
                $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
                [System.IO.File]::WriteAllText($tmpNotes, $Notes, $utf8NoBom)
                $manifestArgs = @($genManifest, '--version', $Version, '--notes-file', $tmpNotes, '--repo', $Repo, '--out-dir', $OutDir)
                if ($stagedInstallers.ContainsKey('arm64')) {
                    $manifestArgs += @('--arm64-installer', $stagedInstallers['arm64'], '--arm64-sig', $stagedSigs['arm64'])
                }
                if ($stagedInstallers.ContainsKey('x64')) {
                    $manifestArgs += @('--x64-installer', $stagedInstallers['x64'], '--x64-sig', $stagedSigs['x64'])
                }
                $env:PYTHONDONTWRITEBYTECODE = '1'
                uv run python @manifestArgs
            } finally {
                Remove-Item -LiteralPath $tmpNotes -Force -ErrorAction SilentlyContinue
            }
        }

        $expectedPlatforms = @()
        if ($stagedInstallers.ContainsKey('arm64')) { $expectedPlatforms += @('windows-aarch64', 'windows-aarch64-nsis') }
        if ($stagedInstallers.ContainsKey('x64')) { $expectedPlatforms += @('windows-x86_64', 'windows-x86_64-nsis') }
        $expectedSumCount = ($stagedInstallers.Count * 2) + 1

        Run-Checked 'Validate staged latest.json and SHA256SUMS.txt' {
            $env:PYTHONDONTWRITEBYTECODE = '1'
            @'
import hashlib, json, pathlib, sys

out_dir = pathlib.Path(sys.argv[1])
version = sys.argv[2]
expected_count = int(sys.argv[3])
expected_keys = sys.argv[4:]

manifest = json.loads((out_dir / "latest.json").read_text(encoding="utf-8"))
assert manifest["version"] == version, f"version mismatch: {manifest['version']}"
for key in expected_keys:
    assert key in manifest["platforms"], f"missing platform key: {key}"
    plat = manifest["platforms"][key]
    assert f"/v{version}/" in plat["url"], f"bad url for {key}: {plat['url']}"
    assert plat["signature"].strip(), f"empty sig for {key}"

sums = (out_dir / "SHA256SUMS.txt").read_text(encoding="utf-8").strip().splitlines()
assert len(sums) == expected_count, f"expected {expected_count} lines in SHA256SUMS.txt, got {len(sums)}"
for line in sums:
    digest, fname = line.split("  ", 1)
    actual = hashlib.sha256((out_dir / fname).read_bytes()).hexdigest()
    assert actual == digest, f"sha256 mismatch for {fname}"
print(f"[PASS] Staged release manifests and checksums verified ({len(expected_keys)} platform keys, {len(sums)} checksums)")
'@ | uv run python - $OutDir $Version $expectedSumCount @expectedPlatforms
        }

        Write-Host "`nRelease artifacts staged and verified in: $OutDir" -ForegroundColor Green
        Get-Content (Join-Path $OutDir 'SHA256SUMS.txt')
    } finally {
        if ($reusedArm64Tmp -and (Test-Path -LiteralPath $reusedArm64Tmp)) {
            Remove-Item -LiteralPath $reusedArm64Tmp -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
} finally {
    Pop-Location
}
