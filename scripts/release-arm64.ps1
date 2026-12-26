#Requires -Version 5.1
<#
.SYNOPSIS
    Standardized Windows 11 ARM64 local release pipeline for RustyFox.
    NEVER prints, logs, or commits the updater private key; signs strictly by file path.
    NEVER executes `git push` or `gh release create` — stages verified artifacts in dist-release/v<Version>.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$Version,

    [string]$Notes = '',
    [string]$NotesFile = '',
    [switch]$BumpVersion,
    [string]$KeyPath = (Join-Path $env:USERPROFILE '.tauri\rustyfox-updater.key'),
    [string]$OutDir = '',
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
$changelogPath = Join-Path $repoRoot 'CHANGELOG.md'

function Read-ManifestVersions {
    $rootCargo = Get-Content -Raw -Encoding UTF8 $rootCargoPath
    $pkgJson = Get-Content -Raw -Encoding UTF8 $pkgJsonPath | ConvertFrom-Json
    $tauriCargo = Get-Content -Raw -Encoding UTF8 $tauriCargoPath
    $tauriConf = Get-Content -Raw -Encoding UTF8 $tauriConfPath | ConvertFrom-Json

    $rootMatch = [regex]::Match($rootCargo, '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"')
    $tauriMatch = [regex]::Match($tauriCargo, '(?ms)\[package\].*?^version\s*=\s*"([^"]+)"')

    return [ordered]@{
        'Cargo.toml' = $(if ($rootMatch.Success) { $rootMatch.Groups[1].Value } else { '<missing>' })
        'package.json' = [string]$pkgJson.version
        'src-tauri/Cargo.toml' = $(if ($tauriMatch.Success) { $tauriMatch.Groups[1].Value } else { '<missing>' })
        'tauri.conf.json' = [string]$tauriConf.version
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
    # 1. Pre-flight checks (git clean, signing key path, versions, changelog)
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

    $versionsBefore = Read-ManifestVersions
    if ($BumpVersion -and -not $DryRun) {
        Write-Host "Bumping 4 version manifests to $Version..." -ForegroundColor Yellow
        Set-ManifestVersions -TargetVersion $Version
        $versionsBefore = Read-ManifestVersions
    }

    if (-not $BumpVersion) {
        foreach ($entry in $versionsBefore.GetEnumerator()) {
            if ($entry.Value -ne $Version) {
                throw "Version mismatch in $($entry.Key): found '$($entry.Value)', expected '$Version' (pass -BumpVersion to update all 4 files)."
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
        $Notes = "RustyFox v$Version release for Windows 11 ARM64"
    }

    $cliTargetExe = Join-Path $repoRoot 'target\aarch64-pc-windows-msvc\release\rustyfox-cli.exe'
    $mcpTargetExe = Join-Path $repoRoot 'target\aarch64-pc-windows-msvc\release\rustyfox-mcp.exe'
    $desktopExe = Join-Path $repoRoot 'apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\rustyfox.exe'
    $installerName = "RustyFox_${Version}_arm64-setup.exe"
    $installerPath = Join-Path $repoRoot "apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\bundle\nsis\$installerName"
    $sigPath = "$installerPath.sig"

    if ($DryRun) {
        Write-Host "`n[DRY-RUN] RustyFox ARM64 Release Plan (no files modified, no build executed):" -ForegroundColor Green
        Write-Host "  Target Version  : $Version"
        Write-Host "  Repo            : $Repo"
        Write-Host "  Signing KeyPath : $resolvedKeyPath (existence verified via Test-Path; contents never read)"
        Write-Host "  OutDir          : $OutDir"
        Write-Host "  Manifest Versions:"
        foreach ($kv in $versionsBefore.GetEnumerator()) {
            Write-Host "    - $($kv.Key): $($kv.Value)"
        }
        Write-Host "  Planned Commands:"
        if (-not $SkipChecks) {
            Write-Host "    1. powershell -File scripts/check-all.ps1"
            Write-Host "    2. cargo audit (Cargo.lock + apps/rustyfox-desktop/src-tauri/Cargo.lock)"
            Write-Host "    3. uv run python scripts/generate_updater_manifest.py --self-test"
        }
        Write-Host "    4. .\scripts\cargo-arm64.ps1 build --release --target aarch64-pc-windows-msvc --bin rustyfox-cli --bin rustyfox-mcp"
        Write-Host "    5. Stage sidecars (src-tauri/binaries/*-aarch64-pc-windows-msvc.exe) & cargo tauri build --config src-tauri/tauri.release.conf.json"
        Write-Host "    6. Verify PE 0xAA64 + installer.nsi sidecar/PATH hook inclusion"
        Write-Host "    7. git diff --exit-code apps/rustyfox-desktop/src/bindings.ts"
        Write-Host "    8. rust-anything app replay specs/app-gates/mail-send & specs/app-gates/mcp-policy"
        Write-Host "    9. Generate unified latest.json & SHA256SUMS.txt (3 entries) into $OutDir"
        return
    }

    # 2. Verification & audit gates
    if (-not $SkipChecks) {
        Run-Checked 'Full local verification gate (scripts/check-all.ps1)' {
            & $checkAll
        }
        Run-Checked 'cargo audit (root Cargo.lock)' {
            & $cargoArm64 audit
        }
        Run-Checked 'cargo audit (apps/rustyfox-desktop/src-tauri/Cargo.lock)' {
            & $cargoArm64 audit --file apps/rustyfox-desktop/src-tauri/Cargo.lock
        }
        Run-Checked 'Updater manifest script self-test' {
            uv run python $genManifest --self-test
        }
    }

    # 3. Release builds & signing
    Run-Checked 'Build ARM64 release CLI & MCP binaries' {
        & $cargoArm64 build --release --target aarch64-pc-windows-msvc --bin rustyfox-cli --bin rustyfox-mcp
    }

    $prevKeyEnv = $env:TAURI_SIGNING_PRIVATE_KEY
    $prevKeyPassEnv = $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD
    $prevPath = $env:PATH
    $sidecarDir = Join-Path $repoRoot 'apps\rustyfox-desktop\src-tauri\binaries'
    try {
        if (Test-Path -LiteralPath $sidecarDir) {
            Remove-Item -LiteralPath $sidecarDir -Recurse -Force
        }
        New-Item -ItemType Directory -Path $sidecarDir -Force | Out-Null
        Copy-Item -LiteralPath $cliTargetExe -Destination (Join-Path $sidecarDir 'rustyfox-cli-aarch64-pc-windows-msvc.exe') -Force
        Copy-Item -LiteralPath $mcpTargetExe -Destination (Join-Path $sidecarDir 'rustyfox-mcp-aarch64-pc-windows-msvc.exe') -Force

        $cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
        $vsArm64Llvm = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin'
        $env:PATH = "$cargoBin;$vsArm64Llvm;$prevPath"
        $env:TAURI_SIGNING_PRIVATE_KEY = $resolvedKeyPath
        if (-not (Test-Path env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD)) {
            $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ''
        }

        Run-Checked 'Build unified ARM64 NSIS installer (with CLI/MCP sidecars) via cargo tauri build' {
            Push-Location (Join-Path $repoRoot 'apps\rustyfox-desktop')
            try {
                cargo tauri build --target aarch64-pc-windows-msvc --bundles nsis --config src-tauri/tauri.release.conf.json
            } finally {
                Pop-Location
            }
        }

        if (-not (Test-Path -LiteralPath $installerPath)) {
            throw "Expected NSIS installer missing: $installerPath"
        }

        $renderedNsi = Join-Path $repoRoot 'apps\rustyfox-desktop\src-tauri\target\aarch64-pc-windows-msvc\release\nsis\arm64\installer.nsi'
        if (-not (Test-Path -LiteralPath $renderedNsi)) {
            throw "Expected rendered NSIS script missing: $renderedNsi"
        }
        $nsiText = Get-Content -Raw -Encoding UTF8 $renderedNsi
        foreach ($needle in @('oname=rustyfox-cli.exe', 'oname=rustyfox-mcp.exe', 'NSIS_HOOK_POSTINSTALL')) {
            if ($nsiText -notmatch [regex]::Escape($needle)) {
                throw "Rendered installer.nsi missing required sidecar/hook directive '$needle'"
            }
        }

        if (-not (Test-Path -LiteralPath $sigPath)) {
            Run-Checked 'Sign NSIS installer via cargo tauri signer sign -f' {
                Push-Location (Join-Path $repoRoot 'apps\rustyfox-desktop')
                try {
                    cargo tauri signer sign -f $resolvedKeyPath --app-version $Version $installerPath
                } finally {
                    Pop-Location
                }
            }
        }
    } finally {
        if (Test-Path -LiteralPath $sidecarDir) {
            Remove-Item -LiteralPath $sidecarDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        $env:PATH = $prevPath
        if ($null -eq $prevKeyEnv) { Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY -ErrorAction SilentlyContinue } else { $env:TAURI_SIGNING_PRIVATE_KEY = $prevKeyEnv }
        if ($null -eq $prevKeyPassEnv) { Remove-Item Env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD -ErrorAction SilentlyContinue } else { $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = $prevKeyPassEnv }
    }

    if (-not (Test-Path -LiteralPath $sigPath)) {
        throw "Updater signature file missing after build/sign: $sigPath"
    }

    # 4. Post-build ARM64 PE header check, bindings drift check, and rust-anything app gates
    Run-Checked 'Verify PE 0xAA64 on all 3 release binaries' {
        uv run python $verifyPe $cliTargetExe $mcpTargetExe $desktopExe
    }

    Run-Checked 'Verify bindings.ts zero drift' {
        git diff --exit-code apps/rustyfox-desktop/src/bindings.ts
    }

    $cargoBinDir = Join-Path $env:USERPROFILE '.cargo\bin'
    $savedPath = $env:PATH
    if ((Test-Path $cargoBinDir) -and ($env:PATH -notlike "*$cargoBinDir*")) {
        $env:PATH = "$cargoBinDir;$env:PATH"
    }
    try {
        Run-Checked 'rust-anything app replay (mail-send)' {
            rust-anything app replay specs/app-gates/mail-send --build $cliTargetExe
        }
        Run-Checked 'rust-anything app replay (mcp-policy)' {
            rust-anything app replay specs/app-gates/mcp-policy --build $mcpTargetExe
        }
    } finally {
        $env:PATH = $savedPath
    }

    # 5. Stage unified release assets + generate latest.json & SHA256SUMS.txt
    if (Test-Path -LiteralPath $OutDir) {
        Remove-Item -LiteralPath $OutDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null

    $stagedInstaller = Join-Path $OutDir $installerName
    $stagedSig = Join-Path $OutDir "$installerName.sig"

    Copy-Item -LiteralPath $installerPath -Destination $stagedInstaller -Force
    Copy-Item -LiteralPath $sigPath -Destination $stagedSig -Force

    Run-Checked 'Generate latest.json updater manifest & SHA256SUMS.txt' {
        $tmpNotes = [System.IO.Path]::GetTempFileName()
        try {
            $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
            [System.IO.File]::WriteAllText($tmpNotes, $Notes, $utf8NoBom)
            uv run python $genManifest `
                --version $Version `
                --notes-file $tmpNotes `
                --repo $Repo `
                --installer $stagedInstaller `
                --sig $stagedSig `
                --out-dir $OutDir
        } finally {
            Remove-Item -LiteralPath $tmpNotes -Force -ErrorAction SilentlyContinue
        }
    }

    # Verify latest.json & SHA256SUMS.txt integrity
    Run-Checked 'Validate staged latest.json and SHA256SUMS.txt' {
        @'
import hashlib, json, pathlib, sys

out_dir = pathlib.Path(sys.argv[1])
version = sys.argv[2]
installer_name = sys.argv[3]
manifest = json.loads((out_dir / "latest.json").read_text(encoding="utf-8"))
assert manifest["version"] == version, f"version mismatch: {manifest['version']}"
for key in ("windows-aarch64", "windows-aarch64-nsis"):
    plat = manifest["platforms"][key]
    assert plat["url"].endswith(f"/v{version}/{installer_name}"), f"bad url for {key}: {plat['url']}"
    assert plat["signature"].strip(), f"empty sig for {key}"

sums = (out_dir / "SHA256SUMS.txt").read_text(encoding="utf-8").strip().splitlines()
assert len(sums) == 3, f"expected 3 lines in SHA256SUMS.txt, got {len(sums)}"
for line in sums:
    digest, fname = line.split("  ", 1)
    actual = hashlib.sha256((out_dir / fname).read_bytes()).hexdigest()
    assert actual == digest, f"sha256 mismatch for {fname}"
print("[PASS] Staged release manifests and checksums verified")
'@ | uv run python - $OutDir $Version $installerName
    }

    Write-Host "`nRelease artifacts staged and verified in: $OutDir" -ForegroundColor Green
    Get-Content (Join-Path $OutDir 'SHA256SUMS.txt')
    Write-Host "`nNext manual steps (after reviewing diff & staged files):" -ForegroundColor Yellow
    Write-Host "  git push origin main"
    Write-Host "  git tag v$Version && git push origin v$Version"
    Write-Host "  gh release create v$Version `"$OutDir\*`" --title `"RustyFox v$Version`" --notes `"$Notes`""
} finally {
    Pop-Location
}
