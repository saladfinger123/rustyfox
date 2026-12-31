#Requires -Version 5.1
<#
.SYNOPSIS
    Run RustyFox's full local verification gate on Windows 11 ARM64.
    Chains dual-workspace clippy, cargo-deny, cargo-machete, cargo-nextest,
    frontend TypeScript/Vite build + Vitest, and anti-AI-slop UI hygiene lint.
#>
param(
    [switch]$SkipTauri,
    [switch]$SkipFrontend
)

$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
$cargoArm64 = Join-Path $PSScriptRoot 'cargo-arm64.ps1'
$sw = [System.Diagnostics.Stopwatch]::StartNew()

function Invoke-Step {
    param(
        [string]$Label,
        [scriptblock]$Action
    )
    Write-Host "`n==> $Label" -ForegroundColor Cyan
    & $Action
    if ($LASTEXITCODE -ne 0) {
        Write-Host "FAILED: $Label (exit $LASTEXITCODE)" -ForegroundColor Red
        exit $LASTEXITCODE
    }
}

Push-Location $repoRoot
try {
    Invoke-Step 'Clippy (root workspace)' {
        & $cargoArm64 clippy --workspace --all-targets --target aarch64-pc-windows-msvc '--' -D warnings
    }

    if (-not $SkipTauri) {
        Invoke-Step 'Clippy (apps/rustyfox-desktop/src-tauri)' {
            & $cargoArm64 clippy --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml --all-targets --target aarch64-pc-windows-msvc '--' -D warnings
        }
    }

    Invoke-Step 'cargo-deny (advisories, bans, licenses, sources)' {
        & $cargoArm64 deny check
        if ($LASTEXITCODE -ne 0) { return }
        if (-not $SkipTauri) {
            & $cargoArm64 deny --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml check
        }
    }

    Invoke-Step 'cargo-machete (unused dependencies)' {
        & $cargoArm64 machete
        if ($LASTEXITCODE -ne 0) { return }
        if (-not $SkipTauri) {
            & $cargoArm64 machete apps/rustyfox-desktop/src-tauri
        }
    }

    Invoke-Step 'cargo-nextest (root workspace, incl. SKILL.md <-> MCP consistency gate)' {
        & $cargoArm64 nextest run --workspace --target aarch64-pc-windows-msvc
    }

    Invoke-Step 'MCP & SKILL.md release consistency check' {
        & $cargoArm64 nextest run -p rustyfox-mcp-core --target aarch64-pc-windows-msvc -E 'test(c6_skill_md_matches_code) | test(c3_server_instructions) | test(c4_sep2640)'
    }

    if (-not $SkipTauri) {
        Invoke-Step 'cargo-nextest (apps/rustyfox-desktop/src-tauri)' {
            & $cargoArm64 nextest run --manifest-path apps/rustyfox-desktop/src-tauri/Cargo.toml --target aarch64-pc-windows-msvc
        }
    }

    if (-not $SkipFrontend) {
        Invoke-Step 'Frontend build + Vitest (apps/rustyfox-desktop)' {
            Push-Location (Join-Path $repoRoot 'apps\rustyfox-desktop')
            try {
                npm run build
                if ($LASTEXITCODE -ne 0) { return }
                npm test
            } finally {
                Pop-Location
            }
        }

        Invoke-Step 'UI anti-AI-slop hygiene lint' {
            uv run python scripts/check_ui_hygiene.py
        }
    }

    $sw.Stop()
    Write-Host ("`nALL CHECKS PASSED in {0:N1}s" -f $sw.Elapsed.TotalSeconds) -ForegroundColor Green
} finally {
    Pop-Location
}
