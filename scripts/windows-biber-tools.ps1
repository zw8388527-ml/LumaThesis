#Requires -Version 7.2
# Isolated tools for the hosted Windows test only. No machine-wide installation.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Root)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:GITHUB_REPOSITORY -ne 'zw8388527-ml/QuillTrace') { throw 'Requires the QuillTrace Windows workflow.' }

function Expand-QtTool([string]$Name, [string[]]$Urls, [string]$Digest, [string]$Executable) {
    $zip = Join-Path $Root "$Name.zip"
    $dest = Join-Path $Root $Name
    foreach ($url in $Urls) {
        try {
            Write-Host "Fetching $Name from $url"
            Invoke-WebRequest -Uri $url -OutFile $zip -TimeoutSec 100 -MaximumRetryCount 1 -RetryIntervalSec 2
        } catch {
            if ($url -eq $Urls[-1]) { throw }
            Write-Warning "Failed to fetch $Name. Trying another release mirror."
            continue
        }
        if ((Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $Digest) {
            throw "Wrong SHA-256 for $Name"
        }
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, $dest)
        $file = Join-Path $dest $Executable
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $Executable" }
        & (Join-Path ([Environment]::SystemDirectory) 'icacls.exe') $dest /grant '*S-1-5-19:(OI)(CI)RX' | Out-Null
        if ($LASTEXITCODE -ne 0) { throw "Cannot grant LocalService read/execute access to $Name" }
        return $file
    }
}

function Invoke-QtWarmTex([string[]]$Params) {
    for ($attempt=1; $attempt -le 3; $attempt++) {
        & $tectonic --untrusted --keep-logs @Params probe.tex | Out-Host
        if ($LASTEXITCODE -eq 0) { return }
        if ($attempt -eq 3) { throw 'Tectonic could not populate the cache' }
        Start-Sleep -Seconds 3
    }
}

$ProgressPreference = 'SilentlyContinue'
$tectonic = Expand-QtTool 'tectonic' 'https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%400.17.0/tectonic-0.17.0-x86_64-pc-windows-msvc.zip' 'f61ce51f0b0ade1015b7de7ef368541c5424e9756ecbd0d7af97d6d48030845f' 'tectonic.exe'
# The v33 bundle contains biblatex 3.17 (BCF 3.8), paired with Biber 2.17.
$mirrors = @('downloads','pilotfiber.dl','netix.dl') | ForEach-Object {
    "https://$_.sourceforge.net/project/biblatex-biber/biblatex-biber/2.17/binaries/Windows/biber-MSWIN64.zip"
}
$biber = Expand-QtTool 'biber' $mirrors 'c103bffc5ae0a7f513e7c26b6d394e9be6cf41952959c5d604ee2e6581b5dea2' 'biber.exe'
$pandoc = Expand-QtTool 'pandoc' 'https://github.com/jgm/pandoc/releases/download/3.9/pandoc-3.9-windows-x86_64.zip' 'edccdaa95b5a33b3320187f0e291d58a232e21318a8081750bd31f847e598d18' 'pandoc-3.9/pandoc.exe'
$poppler = Expand-QtTool 'poppler' 'https://github.com/oschwartz10612/poppler-windows/releases/download/v26.09.0-0/Release-26.09.0-0.zip' '7a6f256a0ddf7536182246a5733331bf4677cbcc34f4663774947ad34556c8d0' 'poppler-26.09.0/Library/bin/pdftotext.exe'

# Only this throwaway local probe fetches TeX resources. QuillTrace always
# compiles with --only-cached and invokes Biber separately on its checked BCF.
$probe = (New-Item -ItemType Directory -Path (Join-Path $Root 'probe')).FullName
$cache = (New-Item -ItemType Directory -Path (Join-Path $Root 'cache')).FullName
$par = (New-Item -ItemType Directory -Path (Join-Path $Root 'par')).FullName
$examples = Join-Path (Split-Path $PSScriptRoot -Parent) 'examples'
$tex = [IO.File]::ReadAllText((Join-Path $examples 'remote-biber/runtime.tex'))
$tex = $tex -replace '\\addbibresource\[location=remote\]\{[^}]+\}', '\addbibresource{refs.bib}'
$tex = $tex.Replace('\begin{document}', '\renewcommand*{\logrequest}[2][]{}' + [char]10 + '\begin{document}')
if ($tex.Contains('https:') -or -not $tex.Contains('\addbibresource{refs.bib}')) { throw 'Unexpected probe source' }
[IO.File]::WriteAllText((Join-Path $probe 'probe.tex'), $tex)
Copy-Item -LiteralPath (Join-Path $examples 'journal/refs.bib') -Destination (Join-Path $probe 'refs.bib')
$oldCache, $oldPar = $env:TECTONIC_CACHE_DIR, $env:PAR_GLOBAL_TMPDIR
Push-Location $probe
try {
    $env:TECTONIC_CACHE_DIR = $cache
    $env:PAR_GLOBAL_TMPDIR = $par
    Invoke-QtWarmTex @('--keep-intermediates','--pass','tex')
    & $biber --noconf probe | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Biber probe failed' }
    Invoke-QtWarmTex @()
    if (-not (Test-Path -LiteralPath 'probe.pdf' -PathType Leaf)) { throw 'Probe PDF missing' }
} finally {
    Pop-Location
    $env:TECTONIC_CACHE_DIR, $env:PAR_GLOBAL_TMPDIR = $oldCache, $oldPar
}

@{
    ToolPath = @($tectonic,$biber,$pandoc,$poppler | ForEach-Object { Split-Path $_ -Parent })
    TectonicCache = $cache
    AllowEngine = $true
}
