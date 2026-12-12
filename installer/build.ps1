# Test, build the exe and make the setup file:
#   powershell -ExecutionPolicy Bypass -File installer\build.ps1
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot)

# Keep this PC's user folder out of the file paths built into the exe.
# (This replaces the flags in .cargo\config.toml, so crt-static is repeated.)
$flags = "-C", "target-feature=+crt-static", "--remap-path-prefix=$env:USERPROFILE=~"
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f

cargo test --release
if ($LASTEXITCODE) { throw "tests failed" }
cargo build --release
if ($LASTEXITCODE) { throw "build failed" }

$iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 is not installed" }
& $iscc /Q installer\installer.iss
if ($LASTEXITCODE) { throw "setup build failed" }
Get-ChildItem installer\Output
