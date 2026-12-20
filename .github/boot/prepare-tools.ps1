#Requires -Version 7.2
#Requires -RunAsAdministrator
# Run on the Windows Actions host. Copy only this new directory to the same
# absolute path in the disposable guest, never the runner profile or checkout.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Root)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:GITHUB_REPOSITORY -ne 'zw8388527-ml/LumaThesis' -or
    $Root -ne 'C:\Program Files\QTBootTools' -or (Test-Path -LiteralPath $Root)) {
    throw 'Use a new QTBootTools directory on the LumaThesis Windows runner.'
}
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).ProviderPath
$package = Join-Path $repo 'distribution/LumaThesis-0.12.0-windows-x64.zip'
if ((Get-FileHash -LiteralPath $package).Hash -ne '73f700797bd931bffe77e747c04a9114795692d6e9ebc6287bc94c5f8bd1346c') {
    throw 'Unexpected LumaThesis 0.12.0 package.'
}
$null = New-Item -ItemType Directory -Path $Root
$exe = Join-Path $Root 'lumathesis.exe'
$archive = [IO.Compression.ZipFile]::OpenRead($package)
try {
    [IO.Compression.ZipFileExtensions]::ExtractToFile($archive.GetEntry('lumathesis.exe'), $exe)
} finally {
    $archive.Dispose()
}
if ((Get-FileHash -LiteralPath $exe).Hash -ne 'df528825f54686d0e37c8b2fc8327a532252d7b25a9740ce58ad1709bb9a10ff') {
    throw 'Unexpected LumaThesis 0.12.0 executable.'
}
$options = & (Join-Path $repo 'scripts/windows-biber-tools.ps1') -Root $Root
if ($options.ToolPath.Count -ne 4 -or -not $options.AllowEngine) { throw 'Missing tools.' }
$options | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Root 'options.json') -Encoding utf8

# The test creates new, separate Biber extraction directories for both accounts.
foreach ($name in 'probe','par') {
    Remove-Item -LiteralPath (Join-Path $Root $name) -Recurse -Force
}
Get-ChildItem -LiteralPath $Root -File -Filter '*.zip' | Remove-Item -Force
foreach ($name in 'scripts/biber-reboot.ps1','examples/remote-biber/runtime.tex','examples/journal/refs.bib') {
    $dest = Join-Path $Root $name
    $null = [IO.Directory]::CreateDirectory((Split-Path -Parent $dest))
    Copy-Item -LiteralPath (Join-Path $repo $name) -Destination $dest
}
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'guest.ps1') -Destination $Root

# Use the self-contained Windows distribution, independent of the runner's
# PowerShell installation and any shared .NET runtime on the host.
$zip = Join-Path $Root 'pwsh.zip'
$url = 'https://github.com/PowerShell/PowerShell/releases/download/v7.4.22/PowerShell-7.4.22-win-x64.zip'
& "$env:SystemRoot\System32\curl.exe" --fail --silent --show-error --location --proto '=https' --retry 2 --max-time 120 --output $zip $url
if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $zip).Hash -ne '5f89f51860a1a3b07937945663afd7cbd44387361ff9985f5758939cb9bd6359') {
    throw 'PowerShell archive verification failed.'
}
[IO.Compression.ZipFile]::ExtractToDirectory($zip, (Join-Path $Root 'pwsh'))
Remove-Item -LiteralPath $zip -Force
& "$Root\pwsh\pwsh.exe" -NoProfile -NonInteractive -Version
if ($LASTEXITCODE -ne 0) { throw 'Portable PowerShell failed on the host.' }
Write-Host 'Staged the pinned LumaThesis 0.12.0 executable, tools, TeX cache and PowerShell.'
