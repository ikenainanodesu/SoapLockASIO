[CmdletBinding()]
param([switch]$Panel)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $root
try {
    $cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if (!$cargo) {
        $cargo = Get-Command "$HOME\.cargo\bin\cargo.exe" -ErrorAction SilentlyContinue
    }
    if (!$cargo) { throw 'Rust MSVC toolchain missing. See https://rust-lang.org/install' }
    $target = 'x86_64-pc-windows-msvc'
    & $cargo.Source test --offline --target $target --target-dir target
    if ($LASTEXITCODE) { throw 'Rust tests failed' }
    & $cargo.Source build --offline --release --target $target --target-dir target
    if ($LASTEXITCODE) { throw 'Release build failed' }
    $dll = Join-Path $root "target\$target\release\soap_lock_asio.dll"
    $options = @()
    if ($Panel) { $options += '--panel' }
    python.exe tests\host.py $dll @options
    if ($LASTEXITCODE) { throw 'ASIO host test failed' }
    New-Item -Path dist -ItemType Directory -Force | Out-Null
    Copy-Item -LiteralPath $dll, 'scripts\setup.ps1', 'README.md' -Destination dist -Force
    # 保留随包说明中的相对路径，便于直接阅读字体许可。
    New-Item -Path dist\assets\maple-mono -ItemType Directory -Force | Out-Null
    Copy-Item -LiteralPath 'assets\maple-mono\LICENSE.txt' -Destination dist\assets\maple-mono -Force
    python.exe scripts\package_msi.py
    if ($LASTEXITCODE) { throw 'MSI packaging failed' }
    python.exe tests\installer.py
    if ($LASTEXITCODE) { throw 'MSI preflight or payload check failed' }
    Write-Host 'Verified DLL and MSI in dist'
} finally {
    Pop-Location
}
