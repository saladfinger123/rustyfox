#Requires -Version 5.1
<#
.SYNOPSIS
    Invoke cargo on Windows 11 ARM64 with ~/.cargo/bin and VS 2022 ARM64 LLVM (clang.exe) on PATH.
    Prevents ring/rustls cc-rs failures in fresh PowerShell sessions.
#>
$ErrorActionPreference = 'Stop'

$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if ((Test-Path $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
    $env:PATH = "$cargoBin;$env:PATH"
}

$vsArm64Llvm = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\Llvm\ARM64\bin'
if ((Test-Path $vsArm64Llvm) -and ($env:PATH -notlike "*$vsArm64Llvm*")) {
    $env:PATH = "$vsArm64Llvm;$env:PATH"
}

& cargo @args
exit $LASTEXITCODE
