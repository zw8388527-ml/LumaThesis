#Requires -Version 7.2
#Requires -RunAsAdministrator
# Invoked via PowerShell Direct inside the disposable guest only. This script
# does not initiate a restart or manually start the scheduled task.
[CmdletBinding()]
param([Parameter(Mandatory)][ValidateSet('Prepare','Check')][string]$Mode)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -eq 'true' -or $PSScriptRoot -ne 'C:\Program Files\QTBootTools') {
    throw 'Expected a staged Windows test guest.'
}
Write-Host "Windows guest PowerShell $($PSVersionTable.PSVersion), phase $Mode"
$script = Join-Path $PSScriptRoot 'scripts/biber-reboot.ps1'
$exe = Join-Path $PSScriptRoot 'quilltrace.exe'
$idFile = Join-Path $PSScriptRoot 'id.txt'
$reportFile = Join-Path $PSScriptRoot 'report.json'
$digest = '7c791c12d3bc6b9596e3b061761a07b6d02d435f558614bcd25059d4ff0a74f9'
if ((Get-FileHash -LiteralPath $exe).Hash -ne $digest -or (Test-Path -LiteralPath $reportFile)) {
    throw 'Unexpected executable or previous report.'
}
$client = $env:QT_BOOT_TARGET -in 'Windows10','Windows11'
$cycles = if ($client) { 13 } else { 2 }
function Assert-UnattendedBoot {
    if ((Get-CimInstance Win32_ComputerSystem).UserName -or (Get-Process explorer -ErrorAction SilentlyContinue)) {
        throw 'Unexpected desktop during the measured reboot'
    }
    $log = 'Microsoft-Windows-TerminalServices-LocalSessionManager/Operational'
    if (-not (Get-WinEvent -ListLog $log).IsEnabled) { throw 'Desktop session log disabled' }
    $boot = (Get-CimInstance Win32_OperatingSystem).LastBootUpTime
    $filter = @{ LogName=$log; Id=22; StartTime=$boot }
    try {
        if (Get-WinEvent -FilterHashtable $filter -MaxEvents 1 -ErrorAction Stop) {
            throw 'A desktop shell was started after reboot'
        }
    } catch {
        if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }
    }
}
if ($Mode -eq 'Prepare') {
    if (Test-Path -LiteralPath $idFile) { throw 'A test was already staged.' }
    $sys = [Environment]::SystemDirectory
    & (Join-Path $sys 'icacls.exe') $PSScriptRoot /grant '*S-1-5-19:(OI)(CI)RX' | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Cannot grant LocalService read and execute access.' }
    & (Join-Path $sys 'wevtutil.exe') sl Microsoft-Windows-TaskScheduler/Operational /e:true /ms:67108864
    if ($LASTEXITCODE -ne 0) { throw 'Cannot enable task history.' }

    # Exercise the guest's own DNS, IPv4 routing and TLS trust before staging.
    # Discard these bytes so the service must fetch the update after boot.
    $url = 'https://raw.githubusercontent.com/zw8388527-ml/QuillTrace/b3769ed0407bb1d91c44ec6fdfb4a7b90067d71b/examples/journal/refs.bib'
    $probe = [IO.Path]::GetTempFileName()
    try {
        $curl = Join-Path $sys 'curl.exe'
        for ($attempt = 1; $attempt -le 4; $attempt++) {
            & $curl -q --fail --silent --show-error --proto '=https' --ipv4 --noproxy '*' --connect-timeout 8 --max-time 30 --output $probe -- $url
            if ($LASTEXITCODE -eq 0) { break }
            if ($attempt -lt 4) { Start-Sleep -Seconds 6 }
        }
        if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $probe).Hash -ne '1cbc26ff5153cc33fbd0f5c38a077b55489073445451c7618c0e605a45d093bc') {
            throw "Guest bibliography HTTPS preflight failed ($LASTEXITCODE)."
        }
    } finally {
        Remove-Item -LiteralPath $probe -Force
    }
    Write-Host 'Guest DNS, HTTPS and bibliography digest verified.'
    $options = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'options.json') -Raw | ConvertFrom-Json -AsHashtable
    $id = & $script -Mode Prepare -Exe $exe -AllowNetwork -PassThru -Soak30Minutes:$client @options
    if ($id -isnot [string] -or $id -cnotmatch '\A[0-9a-f]{32}\z') { throw 'Invalid preparation ID.' }
    [IO.File]::WriteAllText($idFile, $id)
} else {
    $id = [IO.File]::ReadAllText($idFile)
    if ($client) { Assert-UnattendedBoot }
    $timeout = if ($client) { 3300 } else { 600 }
    $json = & $script -Mode Check -TestId $id -TimeoutSeconds $timeout
    $report = $json | ConvertFrom-Json
    if ($report.test -cne $id -or $report.exe_sha256 -ne $digest -or $report.mode -ne 'Check' -or
        $report.account -ne 'S-1-5-19' -or $report.task_trigger -ne 'boot' -or $report.trigger_event_id -ne 118 -or
        $report.result -ne 0 -or $report.cycles -ne $cycles -or $report.status -ne 'updated' -or
        $report.last_status -ne 'unchanged' -or -not $report.rebuilt -or -not $report.generated -or
        -not $report.reused -or $report.before_year -ne 2025 -or $report.after_year -ne 2026 -or
        $report.biber_version -ne '2.17') {
        throw 'Invalid boot or document result.'
    }
    if ($client) {
        Assert-UnattendedBoot
        $report | Add-Member -NotePropertyName unattended_boot -NotePropertyValue $true
        $os = Get-CimInstance Win32_OperatingSystem
        $report | Add-Member -NotePropertyName os_build -NotePropertyValue ([int]$os.BuildNumber)
        $report | Add-Member -NotePropertyName os_caption -NotePropertyValue $os.Caption
        $json = $report | ConvertTo-Json -Depth 6
    }
    & $script -Mode Cleanup -TestId $id
    [IO.File]::WriteAllText($reportFile, $json)
    Write-Host 'Validated the LocalService boot trigger, updated documents and reuse. Removed task.'
}
