#Requires -Version 7.2
#Requires -RunAsAdministrator
<#
.SYNOPSIS
Exercise a one-off LocalService task, or stage a real boot test on a disposable
Windows host. This script never initiates a restart. See STARTUP.md.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Exercise','Prepare','Check','Cleanup')][string]$Mode,
    [string]$Exe,
    [ValidatePattern('^[0-9a-f]{32}$')][string]$TestId,
    [string[]]$ToolPath,
    [string]$TectonicCache,
    [switch]$AllowNetwork,
    [switch]$AllowEngine,
    [ValidateRange(10,1800)][int]$TimeoutSeconds = 600
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Requires Windows and the native Task Scheduler.' }
$stage = $Mode -in 'Prepare','Exercise'
if ($stage) {
    if (-not $Exe -or $TestId) { throw 'Provide -Exe and omit -TestId when staging a test.' }
    if ($Mode -eq 'Prepare' -and (-not $AllowNetwork -or -not $AllowEngine)) {
        throw 'The reboot test requires -AllowNetwork and -AllowEngine.'
    }
    if ($AllowEngine -and (-not $AllowNetwork -or -not $ToolPath -or -not $TectonicCache)) {
        throw 'Provide -AllowNetwork, trusted -ToolPath directories and a populated -TectonicCache.'
    }
    $Exe = (Resolve-Path -LiteralPath $Exe).ProviderPath
    $TestId = [Guid]::NewGuid().ToString('N')
} elseif (-not $TestId) { throw 'Use -TestId from Prepare.' }

$root = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) "QuillTrace-Test-$TestId"
$app = Join-Path $root 'quilltrace.exe'
$paper = Join-Path $root 'paper'
$output = Join-Path $paper 'local.tex'
$record = Join-Path $root 'test.json'
$taskArgs = @('--scope','boot','--output',$output)
$api = New-Object -ComObject Schedule.Service
$api.Connect()
$folder = $api.GetFolder('\')
function Invoke-Qt([string[]]$Arguments) {
    $json = & $app @Arguments
    if ($LASTEXITCODE -ne 0) { throw "QuillTrace $($Arguments[0]) exited with $LASTEXITCODE" }
    ($json -join [Environment]::NewLine) | ConvertFrom-Json
}
function Get-BootTime {
    (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime()
}
function Set-TestAccess([string]$Directory,[string]$Rights) {
    $icacls = Join-Path ([Environment]::SystemDirectory) 'icacls.exe'
    & $icacls $Directory /grant "*S-1-5-19:(OI)(CI)$Rights" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Cannot set the LocalService test ACL.' }
}
function Get-QtTask {
    Invoke-Qt (@('biber-watch','startup','status') + $taskArgs)
}
function Get-QtWatch {
    Invoke-Qt @('biber-watch','status','--output',$output)
}
function Test-QtFollowUp($State) {
    if ($State.mode -ne 'follow' -or $State.running -or $State.state -ne 'completed' -or
        $State.cycle -ne 2 -or $State.cycles -ne 2 -or $State.history.Count -ne 2) {
        throw 'Expected two polls in a single completed follow-up run'
    }
    $update, $poll = $State.history
    if ($update.status -ne 'updated' -or $update.previous_revision -eq $update.revision -or
        $poll.status -ne 'unchanged' -or $poll.previous_revision -ne $update.revision -or
        $poll.revision -ne $update.revision -or $State.last.revision -ne $poll.revision -or
        $State.last.status -ne $poll.status) { throw 'Second poll did not retain the new revision' }
    $interval = ([datetimeoffset]$poll.watch.finished_at - [datetimeoffset]$update.watch.finished_at).TotalSeconds
    # Allow one second for wall-clock adjustments. The watcher waits on a monotonic clock.
    if ($State.watch_seconds -ne 30 -or $update.watch.cycle -ne 1 -or $poll.watch.cycle -ne 2 -or
        $update.watch.next_in_seconds -ne 30 -or $null -ne $poll.watch.next_in_seconds -or
        $interval -lt 29) { throw 'Invalid polling schedule' }
    return [math]::Round($interval, 2)
}
function Remove-QtTest {
    $task = Get-QtTask
    if ($task.registered) {
        $native = $folder.GetTask($task.label)
        if ((Get-QtWatch).running) {
            $null = Invoke-Qt @('biber-watch','stop','--output',$output,'--wait-seconds','120')
        }
        $until = [datetime]::UtcNow.AddSeconds(20)
        while ($native.State -in 2,4) {
            if ([datetime]::UtcNow -ge $until) { throw 'Task still active. Wait and retry cleanup.' }
            Start-Sleep -Milliseconds 400
            $native = $folder.GetTask($task.label)
        }
        $removed = Invoke-Qt (@('biber-watch','startup','uninstall') + $taskArgs)
        if (-not $removed.removed -or (Get-QtTask).registered) { throw 'Task cleanup failed.' }
    }
    Remove-Item -LiteralPath $root -Recurse -Force
}

function Test-QtExports($Build) {
    if ($Build.directory -cnotmatch '^qt-build-[a-f0-9]{64}$') { throw 'Unexpected output directory' }
    $dir = Join-Path $paper $Build.directory
    foreach ($part in 'pdf','docx','receipt') {
        $name = if ($part -eq 'receipt') { 'runtime.json' } else { "local.$part" }
        $f = Join-Path $dir $name
        $key = $part + '_sha256'
        if ($Build.$part -cne "$($Build.directory)/$name" -or
            (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash -ne $Build.$key) {
            throw "Incorrect $part path or hash"
        }
    }
    $receipt = Get-Content -Raw -LiteralPath (Join-Path $dir 'runtime.json') | ConvertFrom-Json
    if ($receipt.status -ne 'verified' -or $receipt.original_pdf_sha256 -ne $Build.pdf_sha256 -or
        $receipt.pdf_sha256 -ne $Build.pdf_sha256 -or $receipt.docx_sha256 -ne $Build.docx_sha256) {
        throw 'Runtime receipt mismatch'
    }
    $pdf = & (Join-Path $metadata.poppler 'pdftotext.exe') (Join-Path $dir 'local.pdf') '-'
    if ($LASTEXITCODE -ne 0 -or ($pdf -join ' ') -notmatch '\b2026\b') { throw 'PDF lacks updated citation' }
    $word = & (Join-Path $metadata.pandoc 'pandoc.exe') -t plain (Join-Path $dir 'local.docx')
    if ($LASTEXITCODE -ne 0 -or ($word -join ' ') -notmatch '\b2026\b') { throw 'DOCX lacks updated citation' }
    Write-Host "PDF and Word read back successfully in $dir"
}
function Find-QtTool([string]$File) {
    foreach ($d in $ToolPath) {
        if (Test-Path -LiteralPath (Join-Path $d $File) -PathType Leaf) { return $d }
    }
    throw "Missing $File"
}

if ($stage) {
    $null = New-Item -ItemType Directory -Path $root -ErrorAction Stop
    Write-Host "QuillTrace test ID $TestId"
    $created = $false
    try {
        Set-TestAccess $root RX
        Copy-Item -LiteralPath $Exe -Destination $app
        $null = New-Item -ItemType Directory -Path $paper
        Set-TestAccess $paper M
        $url = 'https://raw.githubusercontent.com/zw8388527-ml/QuillTrace/b3769ed0407bb1d91c44ec6fdfb4a7b90067d71b/examples/journal/refs.bib'
        $examples = Join-Path (Split-Path $PSScriptRoot -Parent) 'examples'
        $text = [IO.File]::ReadAllText((Join-Path $examples 'remote-biber/runtime.tex')).Replace([Environment]::NewLine,([string][char]10))
        $bib = [IO.File]::ReadAllText((Join-Path $examples 'journal/refs.bib')).Replace([Environment]::NewLine,([string][char]10))
        $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($bib))).ToLowerInvariant()
        if ($hash -ne '1cbc26ff5153cc33fbd0f5c38a077b55489073445451c7618c0e605a45d093bc' -or -not $text.Contains($url)) {
            throw 'Unexpected fixture. Use the matching repository version.'
        }
        $prior = $bib.Replace('2026','2025')
        $sha = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($prior))).ToLowerInvariant()
        [IO.File]::WriteAllText((Join-Path $paper "qt-bib-$sha.bib"),$prior)
        $pins = Join-Path $paper 'pins.json'
        [IO.File]::WriteAllText($pins,(@{ $url=$sha } | ConvertTo-Json -Compress))
        $source = Join-Path $paper 'runtime.tex'
        [IO.File]::WriteAllText($source,$text)
        $import = Invoke-Qt @('biber-import',$source,'--output',$output,'--pins',$pins)
        $options = @($source,'--pins',$pins,'--user','LocalService','--watch-seconds','30') + $taskArgs
        $options += if ($AllowNetwork) { @('--cycles','2') } else { @('--cycles','1') }
        if ($AllowNetwork) { $options += @('--allow-network','--follow-updates') }
        $metadata = @{
            id=$TestId; bootTicks=(Get-BootTime).Ticks; createdTicks=[datetime]::UtcNow.Ticks
            exeHash=(Get-FileHash -LiteralPath $app).Hash; initial=$import.output_sha256
            network=[bool]$AllowNetwork; rebuild=[bool]$AllowEngine; updated=$hash
        }
        if ($AllowEngine) {
            $ToolPath = @($ToolPath | ForEach-Object { (Resolve-Path -LiteralPath $_).ProviderPath })
            foreach ($t in 'tectonic.exe','biber.exe','pandoc.exe','pdftotext.exe') { $null = Find-QtTool $t }
            $metadata.pandoc = Find-QtTool 'pandoc.exe'
            $metadata.poppler = Find-QtTool 'pdftotext.exe'
            $cache = Join-Path $paper 'cache'
            Copy-Item -LiteralPath (Resolve-Path -LiteralPath $TectonicCache).ProviderPath -Destination $cache -Recurse
            $options += @('--rebuild','--allow-engine','--tectonic-cache',$cache)
            foreach ($d in $ToolPath) { $options += @('--tool-path',$d) }
        }
        $plan = Invoke-Qt (@('biber-watch','startup','plan') + $options)
        $metadata.label = $plan.label
        $metadata | ConvertTo-Json | Set-Content -LiteralPath $record -Encoding utf8
        $installed = Invoke-Qt (@('biber-watch','startup','install') + $options)
        $created = $true
        $registered = Get-QtTask
        if (-not $registered.configured -or $registered.label -ne $plan.label -or
            $installed.account -ne 'S-1-5-19' -or (Get-QtWatch).state -ne 'inactive') {
            throw 'Task was not armed correctly'
        }
    } catch {
        $cause = $_
        try {
            if ($created) { Remove-QtTest } else { Remove-Item -LiteralPath $root -Recurse -Force }
        } catch { Write-Warning "Could not clean up test $TestId. Review the task before retrying. $_" }
        throw $cause
    }
    if ($Mode -eq 'Prepare') {
        Write-Host "Ready. Restart the test host manually. Then run with -Mode Check -TestId $TestId"
        return
    }
} else {
    if ((Get-Item -LiteralPath $root).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Unexpected test path' }
    $metadata = Get-Content -Raw -LiteralPath $record | ConvertFrom-Json
    if ($metadata.id -cne $TestId -or $metadata.exeHash -ne (Get-FileHash -LiteralPath $app).Hash) {
        throw 'Test identity or executable changed'
    }
    if ($Mode -eq 'Cleanup') { Remove-QtTest; return }
}
$failed = $false
try {
    $task = Get-QtTask
    if (-not $task.configured -or $task.label -cne $metadata.label) { throw 'Wrong task' }
    $native = $folder.GetTask($task.label)
    $boot = Get-BootTime
    if ($Mode -eq 'Exercise') {
        $null = $native.Run($null)
        $earliest = $metadata.createdTicks
    } else {
        if ($boot.Ticks -le $metadata.bootTicks -or $boot.Ticks -le $metadata.createdTicks) {
            throw 'No new Windows boot after preparation. Check never starts the task.'
        }
        $earliest = $boot.Ticks
    }
    $deadline = [datetime]::UtcNow.AddSeconds($TimeoutSeconds)
    do {
        Start-Sleep -Seconds 2
        $state = Get-QtWatch
        $native = $folder.GetTask($task.label)
        if ($native.State -notin 2,4 -and $native.LastRunTime.ToUniversalTime().Ticks -ge ($earliest - 20000000)) {
            if ($native.LastTaskResult -ne 0) { throw "Scheduler exit $($native.LastTaskResult), watch $($state | ConvertTo-Json -Depth 6 -Compress)" }
            if (-not $state.running -and $state.state -eq 'completed') { break }
        }
        if ([datetime]::UtcNow -ge $deadline) { throw "Timed out. Task state $($native.State), result $($native.LastTaskResult)." }
    } while ($true)
    if ($state.startup.scope -ne 'boot' -or $state.startup.label -cne $task.label -or
        $state.startup.account -ne 'S-1-5-19' -or ([datetimeoffset]$state.started_at).UtcTicks -lt $earliest) {
        throw 'Missing a fresh LocalService run'
    }
    $first = $state.history[0]
    $expected = if ($metadata.network) { 'updated' } else { 'verified' }
    if ($first.status -ne $expected -or $first.previous_revision -ne $metadata.initial -or
        $first.revision -ne (Get-FileHash -LiteralPath $output).Hash) { throw 'Unexpected bibliography transition' }
    $interval = $null
    if ($metadata.network) {
        $interval = Test-QtFollowUp $state
        $bibPath = Join-Path $paper "qt-bib-$($metadata.updated).bib"
        if ((Get-FileHash -LiteralPath $bibPath).Hash -ne $metadata.updated -or
            -not (Get-Content -LiteralPath $output -Raw).Contains("qt-bib-$($metadata.updated).bib")) {
            throw 'Updated bibliography is not active'
        }
    }
    if ($metadata.rebuild) {
        if ($first.build.status -ne 'generated' -or $first.build.revision -ne $first.revision) { throw 'No fresh build' }
        Test-QtExports $first.build
        if ($state.last.build.status -ne 'reused' -or $state.last.build.directory -ne $first.build.directory -or
            $state.last.build.pdf_sha256 -ne $first.build.pdf_sha256 -or
            $state.last.build.docx_sha256 -ne $first.build.docx_sha256) {
            throw 'Second cycle failed to reuse both documents'
        }
    }
    [pscustomobject]@{ test=$TestId; mode=$Mode; boot=$boot; task=$task.label; result=$native.LastTaskResult;
        status=$first.status; rebuilt=$metadata.rebuild; started=$state.started_at
        account=$state.startup.account; exe_sha256=$metadata.exeHash; cycles=$state.cycle
        last_status=$state.last.status; poll_interval_seconds=$interval; revision=$first.revision } | ConvertTo-Json
} catch {
    $failed = $true
    throw
} finally {
    if ($Mode -eq 'Exercise') {
        try { Remove-QtTest } catch {
            if (-not $failed) { throw }
            Write-Warning "Could not clean up test $TestId. Review the task before retrying. $_"
        }
    }
}
