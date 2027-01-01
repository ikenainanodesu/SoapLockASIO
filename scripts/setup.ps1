#Requires -RunAsAdministrator
[CmdletBinding(SupportsShouldProcess)]
param([switch]$Uninstall)
$ErrorActionPreference = 'Stop'
if (![Environment]::Is64BitProcess) { throw 'Use x64 PowerShell.' }
$id = '{7BAA6B5D-F973-4673-B354-943FBF18D3D1}'
$name = 'Soap Lock ASIO'
$dir = Join-Path $env:ProgramFiles 'Soap Lock ASIO'
$file = Join-Path $dir 'soap_lock_asio.dll'
$asio = "HKLM:\SOFTWARE\ASIO\$name"
$cls = "HKLM:\SOFTWARE\Classes\CLSID\$id"
$server = "$cls\InprocServer32"
if ((Test-Path -LiteralPath $asio) -and ((Get-Item -LiteralPath $asio).GetValue('CLSID') -ne $id)) {
    throw 'ASIO name already belongs to another driver.'
}
if ((Test-Path -LiteralPath $cls) -and ((Get-Item -LiteralPath $cls).GetValue('') -ne $name)) {
    throw 'CLSID already belongs to another driver.'
}
if ((Test-Path -LiteralPath $server) -and ((Get-Item -LiteralPath $server).GetValue('') -ne $file)) {
    throw 'Unexpected COM server path.'
}
if ($Uninstall) {
    if (!$PSCmdlet.ShouldProcess($file,'Unregister and remove Soap Lock ASIO')) { return }
    if (Test-Path -LiteralPath $file) { Remove-Item -LiteralPath $file }
    foreach ($key in @($server,$cls,$asio)) {
        if (Test-Path -LiteralPath $key) {
            if ((Get-Item -LiteralPath $key).SubKeyCount -gt 0) { throw "Unexpected subkey at $key" }
            Remove-Item -LiteralPath $key
        }
    }
    Write-Host 'Removed driver. User NTP settings retained.'
    return
}
$source = Join-Path $PSScriptRoot 'soap_lock_asio.dll'
if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw 'Run the copy of setup.ps1 in dist after building.' }
if (!$PSCmdlet.ShouldProcess($file,'Install and register Soap Lock ASIO')) { return }
New-Item -Path $dir -ItemType Directory -Force | Out-Null
Copy-Item -LiteralPath $source -Destination $file -Force
foreach ($key in @('HKLM:\SOFTWARE\ASIO',$cls,$server,$asio)) {
    if (!(Test-Path -LiteralPath $key)) { New-Item -Path $key | Out-Null }
}
Set-Item -LiteralPath $cls -Value $name
Set-Item -LiteralPath $server -Value $file
Set-ItemProperty -LiteralPath $server -Name ThreadingModel -Value 'Both'
Set-ItemProperty -LiteralPath $asio -Name CLSID -Value $id
Set-ItemProperty -LiteralPath $asio -Name Description -Value $name
Write-Host 'Installed. Restart the ASIO host.'
