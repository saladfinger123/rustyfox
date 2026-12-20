#Requires -Version 5.1
<#
.SYNOPSIS
    Phase 0 Windows 11 ARM64 toolchain bootstrap for RustyFox.
    All Rust compilation, rust-anything verification, and Tauri 2 ARM64 builds run natively on Windows ARM64.
#>
[CmdletBinding()]
param(
    [switch]$SkipInstall
)

$ErrorActionPreference = 'Stop'

# Ensure user Cargo bin and VS 2022 ARM64 LLVM (clang.exe for ring/rustls) are on PATH
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}
$vsArm64Llvm = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin'
if ((Test-Path $vsArm64Llvm) -and ($env:PATH -notlike "*$vsArm64Llvm*")) {
    $env:PATH = "$vsArm64Llvm;$env:PATH"
}

Write-Host '=== RustyFox Phase 0: Windows ARM64 Toolchain Check ===' -ForegroundColor Cyan

$osArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture
Write-Host "OS Architecture : $osArch"
if ($osArch -ne 'Arm64') {
    Write-Warning "Expected Windows Arm64 host, got $osArch"
}

$rustcInfo = & rustc -Vv
if ($LASTEXITCODE -ne 0) { throw 'rustc not available' }
$rustcInfo | ForEach-Object { Write-Host "  $_" }

$targets = & rustup target list --installed
if ($targets -notcontains 'aarch64-pc-windows-msvc') {
    Write-Host 'Adding Rust target aarch64-pc-windows-msvc...'
    & rustup target add aarch64-pc-windows-msvc
    if ($LASTEXITCODE -ne 0) { throw 'Failed to add aarch64-pc-windows-msvc target' }
}

$components = & rustup component list --installed
foreach ($comp in @('rustfmt', 'clippy')) {
    if (-not ($components | Where-Object { $_ -like "$comp*" })) {
        Write-Host "Adding Rust component $comp..."
        & rustup component add $comp
        if ($LASTEXITCODE -ne 0) { throw "Failed to add $comp component" }
    }
}

$clangCmd = Get-Command clang -ErrorAction SilentlyContinue
if ($clangCmd) {
    Write-Host "ARM64 clang     : $($clangCmd.Source)"
} else {
    Write-Warning 'clang not found on PATH (required by ring/rustls on aarch64-pc-windows-msvc)'
}

# Verify MSVC ARM64 linker/tools presence
$msvcRoot = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC'
if (Test-Path $msvcRoot) {
    $arm64Bins = @(Get-ChildItem $msvcRoot | ForEach-Object {
        Join-Path $_.FullName 'bin\Hostarm64\arm64\cl.exe'
    } | Where-Object { Test-Path $_ })
    if ($arm64Bins) {
        Write-Host "MSVC ARM64 cl.exe: $($arm64Bins[-1])"
    } else {
        Write-Warning 'MSVC ARM64 cl.exe not found under VS 2022 BuildTools'
    }
}

# Verify WebView2 Runtime
$wv2 = Get-ItemProperty `
    'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
    'HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}' `
    -ErrorAction SilentlyContinue | Select-Object -First 1
if ($wv2) {
    Write-Host "Edge WebView2   : $($wv2.pv)"
} else {
    Write-Warning 'Microsoft Edge WebView2 Runtime not detected in registry'
}

if (-not $SkipInstall) {
    if (-not (Get-Command rust-anything -ErrorAction SilentlyContinue)) {
        Write-Host 'Installing rust-anything (native Windows ARM64)...' -ForegroundColor Yellow
        & cargo install rust-anything --locked
        if ($LASTEXITCODE -ne 0) { throw 'cargo install rust-anything failed' }
    } else {
        Write-Host "rust-anything   : $(& rust-anything --version)"
    }

    if (-not (Get-Command cargo-tauri -ErrorAction SilentlyContinue)) {
        Write-Host 'Installing tauri-cli v2 (native Windows ARM64)...' -ForegroundColor Yellow
        & cargo install tauri-cli --version '^2' --locked
        if ($LASTEXITCODE -ne 0) { throw 'cargo install tauri-cli failed' }
    } else {
        Write-Host "cargo-tauri     : $(& cargo tauri --version)"
    }
}

Write-Host '--- Running rust-anything doctor ---' -ForegroundColor Cyan
if (Get-Command rust-anything -ErrorAction SilentlyContinue) {
    & rust-anything doctor
}
