<#
.SYNOPSIS
    Build and validate SCEX Essentials (`scex_essentials.hmod`) for Horizon (MC 26.3 in Rust).
.DESCRIPTION
    Supports both standalone SDK mode (`cargo horizon-mod build --wasm` with `.horizon/sdk/`)
    and local Horizon workspace checkout (`game_tree` mode) when `-HorizonCheckout` is present.
#>
param(
    [string]$HorizonCheckout = $(if ($env:HORIZON_CHECKOUT) { $env:HORIZON_CHECKOUT } else { "D:\SCEX-Work\04-Media-Tools\Shared-Runtime\horizon-sdk-src" }),
    [string]$RuntimeRoot = "D:\SCEX-Work\04-Media-Tools\Shared-Runtime"
)

$ErrorActionPreference = "Stop"
$projectRoot = Split-Path -Parent $PSScriptRoot

if (Test-Path "$RuntimeRoot\rust\cargo\bin\cargo-horizon-mod.exe") {
    $env:RUSTUP_HOME = "$RuntimeRoot\rust\rustup"
    $env:CARGO_HOME = "$RuntimeRoot\rust\cargo"
    $shimDir = "$RuntimeRoot\rust\shim"
    $scBin = "$env:RUSTUP_HOME\toolchains\1.99.1-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained"
    $tcBin = "$env:RUSTUP_HOME\toolchains\1.99.1-x86_64-pc-windows-gnu\bin"
    $env:PATH = "$tcBin;$env:CARGO_HOME\bin;$shimDir;$scBin;$env:PATH"
    if (Test-Path "$RuntimeRoot\llvm-mingw\bin\x86_64-w64-mingw32-clang.exe") {
        $env:CC_x86_64_pc_windows_gnu = "$RuntimeRoot\llvm-mingw\bin\x86_64-w64-mingw32-clang.exe"
        $env:AR_x86_64_pc_windows_gnu = "$RuntimeRoot\llvm-mingw\bin\llvm-ar.exe"
    }
}

$outDir = Join-Path $projectRoot "target\horizon-mod"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$finalHmod = Join-Path $outDir "scex_essentials.hmod"

if ($HorizonCheckout -and (Test-Path (Join-Path $HorizonCheckout "crates\horizon-mod-api\Cargo.toml"))) {
    $stageDir = Join-Path $HorizonCheckout "mods\scex-essentials"
    if (Test-Path $stageDir) {
        Remove-Item -Recurse -Force $stageDir
    }
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "assets") | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "data") | Out-Null

    try {
        Copy-Item -Recurse -Force (Join-Path $projectRoot "src") (Join-Path $stageDir "src")
        Copy-Item -Force (Join-Path $projectRoot "horizon-mod.toml") (Join-Path $stageDir "horizon-mod.toml")
        if (Test-Path (Join-Path $projectRoot "LICENSE")) {
            Copy-Item -Force (Join-Path $projectRoot "LICENSE") (Join-Path $stageDir "LICENSE")
        }
        if (Test-Path (Join-Path $projectRoot "Cargo.lock")) {
            Copy-Item -Force (Join-Path $projectRoot "Cargo.lock") (Join-Path $stageDir "Cargo.lock")
        }

        $cargoToml = Get-Content -Raw (Join-Path $projectRoot "Cargo.toml")
        $cargoToml = $cargoToml.Replace(
            'path = ".horizon/sdk/api/crates/horizon-mod-api"',
            'path = "../../crates/horizon-mod-api"'
        )
        if ($cargoToml -notmatch "(?m)^\[workspace\]") {
            $cargoToml += "`n[workspace]`n"
        }
        [System.IO.File]::WriteAllText((Join-Path $stageDir "Cargo.toml"), $cargoToml)

        Push-Location $stageDir
        try {
            cargo horizon-mod build --wasm
            if ($LASTEXITCODE -ne 0) {
                throw "cargo horizon-mod build --wasm failed with exit code $LASTEXITCODE"
            }
        } finally {
            Pop-Location
        }

        $builtHmod = Join-Path $stageDir "target\horizon-mod\scex_essentials.hmod"
        Copy-Item -Force $builtHmod $finalHmod
    } finally {
        if (Test-Path $stageDir) {
            Remove-Item -Recurse -Force $stageDir
        }
    }
} else {
    Push-Location $projectRoot
    try {
        cargo horizon-mod build --wasm
        if ($LASTEXITCODE -ne 0) {
            throw "cargo horizon-mod build --wasm failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

Write-Host "`nValidating package: $finalHmod"
cargo horizon-mod check $finalHmod
if ($LASTEXITCODE -ne 0) {
    throw "cargo horizon-mod check failed with exit code $LASTEXITCODE"
}

$sizeKiB = [Math]::Round((Get-Item $finalHmod).Length / 1KB, 1)
Write-Host "Successfully built & verified: $finalHmod ($sizeKiB KiB)"
