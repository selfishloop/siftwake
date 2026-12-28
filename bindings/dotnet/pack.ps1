# Builds the native library for Windows x64 and the NuGet package in out/.
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot/../.."
$before = $env:RUSTFLAGS
$env:RUSTFLAGS = '-C target-feature=+crt-static'
try {
    cargo build --locked --release --target x86_64-pc-windows-msvc -p siftwake-capi --manifest-path "$root/Cargo.toml"
    if ($LASTEXITCODE) { throw 'cargo build failed' }
} finally { $env:RUSTFLAGS = $before }
dotnet pack "$PSScriptRoot/Siftwake/Siftwake.csproj" -c Release -o "$PSScriptRoot/out" --nologo
if ($LASTEXITCODE) { throw 'dotnet pack failed' }
