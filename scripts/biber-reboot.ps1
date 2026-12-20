#Requires -Version 7.2
#Requires -RunAsAdministrator
<#
.SYNOPSIS
Exercise a one-off LocalService task, or stage a real boot test on a disposable
Windows host. This script never initiates a restart or changes task history settings.
Prepare and Check require Task Scheduler history. Exercise can verify a manual
launch with -CheckHistory. Prepare -Soak30Minutes schedules 13 polls 150 seconds
apart. Start Check promptly after boot to observe every waiting period.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Exercise','Prepare','Check','Cleanup')][string]$Mode,
    [string]$Exe,
    [ValidatePattern('\A[0-9a-f]{32}\z')][string]$TestId,
    [string[]]$ToolPath,
    [string]$TectonicCache,
    [switch]$AllowNetwork,
    [switch]$AllowEngine,
    [switch]$CheckHistory,
    [switch]$PassThru,
    [switch]$Soak30Minutes,
    [ValidateRange(10,3600)][int]$TimeoutSeconds = 600
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Requires Windows and the native Task Scheduler.' }
if ($Soak30Minutes -and $Mode -ne 'Prepare') { throw 'Use -Soak30Minutes only with Prepare.' }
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

$historyLog = 'Microsoft-Windows-TaskScheduler/Operational'
$needHistory = $Mode -in 'Prepare','Check' -or ($Mode -eq 'Exercise' -and $CheckHistory)
if ($needHistory -and -not (Get-WinEvent -ListLog $historyLog).IsEnabled) {
    throw "Enable $historyLog on the disposable host before staging. This script leaves the log configuration unchanged."
}

$root = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) "LumaThesis-Test-$TestId"
$app = Join-Path $root 'lumathesis.exe'
$paper = Join-Path $root 'paper'
$output = Join-Path $paper 'local.tex'
$record = Join-Path $root 'test.json'
$taskArgs = @('--scope','boot','--output',$output)
$api = New-Object -ComObject Schedule.Service
$api.Connect()
$folder = $api.GetFolder('\')
function Invoke-Qt([string[]]$Arguments) {
    $json = & $app @Arguments
    if ($LASTEXITCODE -ne 0) { throw "LumaThesis $($Arguments[0]) exited with $LASTEXITCODE" }
    ($json -join [Environment]::NewLine) | ConvertFrom-Json
}
function Get-BootTime {
    (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime()
}
function Assert-QtNewBoot($Metadata, [datetime]$Boot) {
    if (-not $Metadata.prepared -or $Boot.Ticks -le $Metadata.bootTicks -or $Boot.Ticks -le $Metadata.createdTicks) {
        throw 'No new Windows boot after preparation. Check never starts the task.'
    }
}
function Wait-QtTaskEvents([scriptblock]$ReadEvents, [int]$Attempts=31, [int]$DelayMs=1000) {
    # Scheduler completion can precede delivery to the Operational log.
    # Query the whole window again. Never splice records from separate reads.
    for ($i=1; $i -le $Attempts; $i++) {
        try { $rows = @(& $ReadEvents) }
        catch {
            if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound,*') { throw }
            $rows = @()
        }
        if ($rows.Count -ge 5 -or $i -eq $Attempts) { return $rows }
        if ($i -eq 1) { Write-Host "Waiting for Task Scheduler history ($($rows.Count) of 5 records visible)." }
        Start-Sleep -Milliseconds $DelayMs
    }
}
function Test-QtTaskHistory($Events, [string]$TaskPath, [string]$Program, [datetime]$Since,
    $State, [bool]$BootTrigger, [guid]$ManualInstance) {
    # A boot registration can also be started by hand. Match the provider's
    # trigger, task and action records by GUID, independent of the UI language.
    $trigger = if ($BootTrigger) { 118 } else { 110 }
    $expected = @($trigger,100,200,201,102)
    $records = @{}
    $instance = [guid]::Empty
    foreach ($event in $Events) {
        $id = [int]$event.Id
        $utc = $event.TimeCreated.ToUniversalTime()
        if ($id -notin $expected -or $records.ContainsKey($id) -or $utc -lt $Since -or
            $event.ProviderName -ne 'Microsoft-Windows-TaskScheduler') {
            throw "Unexpected or duplicate Task Scheduler event $id. Expected trigger $trigger."
        }
        $fields = @{}
        foreach ($item in ([xml]$event.ToXml()).Event.EventData.Data) { $fields[$item.Name] = $item.InnerText }
        if ($fields.TaskName -ne $TaskPath) { throw "Unrelated task in event $id" }
        if ($id -in 200,201) {
            if ($fields.ActionName -ne $Program) { throw 'Unexpected executable in task history' }
            if ($id -eq 201 -and $fields.ResultCode -notmatch '\A(?:0x)?0+\z') { throw 'Task action failed' }
            $guid = [guid]$fields.TaskInstanceId
        } else {
            $guid = [guid]$fields.InstanceId
        }
        if ($instance -eq [guid]::Empty) { $instance = $guid }
        if ($guid -eq [guid]::Empty -or $guid -ne $instance) { throw 'Mismatched task instances in history' }
        $records[$id] = $event
    }
    if ($records.Count -ne $expected.Count) {
        $missing = @($expected | Where-Object { -not $records.ContainsKey($_) })
        throw "Missing task events $($missing -join ', ') for trigger $trigger"
    }
    if (-not $BootTrigger -and $instance -ne $ManualInstance) {
        throw "Task history instance $instance differs from manual launch $ManualInstance"
    }

    # Allow timestamp rounding when comparing event times to the watcher.
    $started = ([datetimeoffset]$State.started_at).UtcDateTime
    $finished = ([datetimeoffset]$State.finished_at).UtcDateTime
    foreach ($id in $trigger,100,200) {
        if ($records[$id].TimeCreated.ToUniversalTime() -gt $started.AddSeconds(2)) { throw 'Watcher predates task launch' }
    }
    foreach ($id in 201,102) {
        if ($records[$id].TimeCreated.ToUniversalTime() -lt $finished.AddSeconds(-2)) { throw 'Watcher outlived the task' }
    }
    return @{
        task_trigger=if ($BootTrigger) { 'boot' } else { 'manual' }
        trigger_event_id=$trigger; task_instance_id=$instance.ToString()
        trigger_record_id=$records[$trigger].RecordId; completion_record_id=$records[102].RecordId
        trigger_time_utc=$records[$trigger].TimeCreated.ToUniversalTime()
        completion_time_utc=$records[102].TimeCreated.ToUniversalTime()
    }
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
function Assert-QtProgress($State, [hashtable]$Sample) {
    # The Rust worker publishes its PID, start time and a random ID per run.
    # Status additionally checks whether the corresponding lease is held.
    if ($State.state -eq 'inactive' -and $Sample.count_seen -eq 0) { return }
    if ($State.startup.account -ne 'S-1-5-19' -or $State.startup.scope -ne 'boot' -or
        [guid]$State.run_id -eq [guid]::Empty -or $State.pid -le 0) { throw 'Invalid worker identity' }
    if (-not $Sample.ContainsKey('run_id')) {
        $Sample.run_id = $State.run_id
        $Sample.pid = $State.pid
        $Sample.started = $State.started_at
    }
    if ($Sample.run_id -cne $State.run_id -or $Sample.pid -ne $State.pid -or
        $Sample.started -ne $State.started_at) { throw 'The watcher was replaced during the test' }
    if ($State.state -eq 'completed') {
        if ($Sample.count_seen -ne 12) { throw 'Did not observe all 12 live waiting periods' }
        return
    }
    if (-not $State.running -or $State.state -notin 'starting','checking','waiting') {
        throw 'The watcher stopped during the test'
    }
    if ($State.state -ne 'waiting') { return }
    if ($State.cycle -lt $Sample.count_seen -or $State.cycle -gt ($Sample.count_seen + 1) -or
        $State.last.watch.cycle -ne $State.cycle -or $State.last.watch.consecutive_failures -ne 0) {
        throw 'Missed, failed or out-of-order live poll'
    }
    $Sample.count_seen = $State.cycle
}
function Test-QtFollowUp($State, [bool]$Soak = $false) {
    # Keep all polls inside the worker's bounded 16-entry history.
    $cycles = if ($Soak) { 13 } else { 2 }
    $seconds = if ($Soak) { 150 } else { 30 }
    if ($State.mode -ne 'follow' -or $State.running -or $State.state -ne 'completed' -or
        $State.cycle -ne $cycles -or $State.cycles -ne $cycles -or $State.history.Count -ne $cycles -or
        $State.watch_seconds -ne $seconds) {
        throw "Expected $cycles polls in a single completed follow-up run"
    }
    $update = $State.history[0]
    if ($update.status -ne 'updated' -or $update.previous_revision -eq $update.revision -or
        $State.last.revision -ne $update.revision -or $State.last.status -ne 'unchanged' -or
        $State.last.watch.cycle -ne $cycles) { throw 'Unexpected initial or final revision' }
    $firstTime = [datetimeoffset]$update.watch.finished_at
    $previous = $firstTime
    $elapsed = foreach ($i in 1..$cycles) {
        $poll = $State.history[$i - 1]
        $time = [datetimeoffset]$poll.watch.finished_at
        if ($poll.watch.cycle -ne $i -or $poll.watch.consecutive_failures -ne 0 -or
            ($i -lt $cycles -and $poll.watch.next_in_seconds -ne $seconds) -or
            ($i -eq $cycles -and $null -ne $poll.watch.next_in_seconds)) { throw "Invalid schedule at poll $i" }
        if ($i -gt 1) {
            $gap = ($time - $previous).TotalSeconds
            if ($gap -lt ($seconds - 1) -or ($Soak -and $gap -gt ($seconds + 60))) { throw "Invalid interval at poll $i" }
            if ($poll.status -ne 'unchanged' -or $poll.previous_revision -ne $update.revision -or
                $poll.revision -ne $update.revision) { throw "Poll $i did not retain the new revision" }
        }
        $previous = $time
        [math]::Round(($time - $firstTime).TotalSeconds, 2)
    }
    if ($Soak -and ($previous - $firstTime).TotalSeconds -lt 1800) { throw 'Less than 30 minutes of polls' }
    return @{
        poll_interval_seconds=$elapsed[1]; watch_seconds=$seconds; poll_elapsed_seconds=$elapsed
        soak_seconds=$elapsed[-1]; run_id=$State.run_id; pid=$State.pid
    }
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

function Assert-QtPlainPath([string]$Path) {
    if ((Get-Item -LiteralPath $Path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "Unexpected link in test path $Path"
    }
}
function Test-QtCitation([string]$Text, [int]$Year, [string]$Format) {
    $other = if ($Year -eq 2025) { 2026 } else { 2025 }
    if ($Text -notmatch "\b$Year\b" -or $Text -match "\b$other\b" -or
        $Text -notmatch 'Synthetic\s+notebook') { throw "$Format lacks the expected $Year bibliography" }
}
function Test-QtExports($Build, [int]$Year, [string]$BibHash, [long]$FinishedTicks) {
    if ($Build.directory -cnotmatch '\Aqt-build-[a-f0-9]{64}\z') { throw 'Unexpected output directory' }
    $dir = Join-Path $paper $Build.directory
    Assert-QtPlainPath $dir
    foreach ($part in 'pdf','docx','receipt') {
        $name = if ($part -eq 'receipt') { 'runtime.json' } else { "local.$part" }
        $f = Join-Path $dir $name
        $key = $part + '_sha256'
        Assert-QtPlainPath $f
        if ($Build.$part -cne "$($Build.directory)/$name" -or
            (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash -ne $Build.$key) {
            throw "Incorrect $Year $part path or hash"
        }
        if ([IO.File]::GetLastWriteTimeUtc($f).Ticks -gt $FinishedTicks) {
            throw "$Year $name was rewritten after the generation cycle"
        }
    }
    $receipt = Get-Content -Raw -LiteralPath (Join-Path $dir 'runtime.json') | ConvertFrom-Json
    $bib = "qt-bib-$BibHash.bib"
    if ($receipt.contract -ne 'lumathesis.tex-runtime/1' -or $receipt.status -ne 'verified' -or
        -not $receipt.offline -or $receipt.engine -ne 'tectonic' -or $receipt.biber.engine -ne 'biber' -or
        -not $receipt.biber.version -or $receipt.biber.sources.Count -ne 1 -or
        $receipt.biber.sources[0].path -cne $bib -or $receipt.biber.sources[0].sha256 -ne $BibHash -or
        $receipt.input_sha256.$bib -ne $BibHash -or $receipt.input_sha256.'local.tex' -ne $Build.revision -or
        $receipt.original_pdf_sha256 -ne $Build.pdf_sha256 -or
        $receipt.pdf_sha256 -ne $Build.pdf_sha256 -or $receipt.docx_sha256 -ne $Build.docx_sha256) {
        throw "$Year runtime receipt mismatch"
    }
    foreach ($reader in 'pdftotext','pandoc') {
        $tool = $metadata.$reader
        Assert-QtPlainPath $tool.path
        if ((Get-FileHash -LiteralPath $tool.path).Hash -ne $tool.sha256) { throw "$reader changed" }
    }
    $pdf = & $metadata.pdftotext.path (Join-Path $dir 'local.pdf') '-'
    if ($LASTEXITCODE -ne 0) { throw "pdftotext failed for $Year" }
    Test-QtCitation ($pdf -join ' ') $Year 'PDF'
    $word = & $metadata.pandoc.path -t plain (Join-Path $dir 'local.docx')
    if ($LASTEXITCODE -ne 0) { throw "Pandoc failed for $Year" }
    Test-QtCitation ($word -join ' ') $Year 'DOCX'
    Write-Host "$Year PDF and Word read back successfully in $dir"
    return $receipt.biber.version
}
function Find-QtTool([string]$File) {
    foreach ($d in $ToolPath) {
        $path = Join-Path $d $File
        if (Test-Path -LiteralPath $path -PathType Leaf) {
            Assert-QtPlainPath $path
            return @{ path=$path; sha256=(Get-FileHash -LiteralPath $path).Hash }
        }
    }
    throw "Missing $File"
}
function New-QtBaseline {
    # The runner and LocalService never share an executable Biber extraction cache.
    $oldPath, $oldCache, $oldPar = $env:PATH, $env:TECTONIC_CACHE_DIR, $env:PAR_GLOBAL_TMPDIR
    try {
        $env:PATH = ($ToolPath + [Environment]::SystemDirectory) -join [IO.Path]::PathSeparator
        $env:TECTONIC_CACHE_DIR = $TectonicCache
        $env:PAR_GLOBAL_TMPDIR = (New-Item -ItemType Directory -Path (Join-Path $root 'runner-par')).FullName
        $base = Invoke-Qt @('biber-refresh',$source,'--output',$output,'--pins',$pins,'--rebuild','--allow-engine')
    } finally {
        $env:PATH, $env:TECTONIC_CACHE_DIR, $env:PAR_GLOBAL_TMPDIR = $oldPath, $oldCache, $oldPar
    }
    if ($base.status -ne 'verified' -or $base.build.status -ne 'generated' -or
        $base.build.revision -ne $metadata.initial -or $base.revision -ne $metadata.initial) {
        throw 'Expected an offline build of the original 2025 reference'
    }
    return $base.build
}

function Assert-QtReuse($State) {
    $build = $State.history[0].build
    foreach ($entry in ($State.history[1..($State.history.Count-1)] + @($State.last))) {
        if ($entry.build.status -ne 'reused') { throw 'A follow-up did not reuse the generated pair' }
        foreach ($key in 'revision','directory','pdf','docx','receipt','pdf_sha256','docx_sha256','receipt_sha256') {
            if ($entry.build.$key -cne $build.$key) { throw "Follow-up changed $key" }
        }
    }
}
function Test-QtRebuild($State) {
    $first = $State.history[0]
    $build = $first.build
    $base = $metadata.baseline
    if (-not $State.rebuild -or $build.status -ne 'generated' -or $build.revision -ne $first.revision -or
        $base.revision -ne $first.previous_revision -or $base.directory -eq $build.directory -or
        $base.pdf_sha256 -eq $build.pdf_sha256 -or $base.docx_sha256 -eq $build.docx_sha256) {
        throw 'Expected fresh PDF and Word documents for the new bibliography'
    }
    Assert-QtReuse $State
    $null = Test-QtExports $base 2025 $metadata.prior $metadata.baselineTicks
    $version = Test-QtExports $build 2026 $metadata.updated ([datetimeoffset]$first.watch.finished_at).UtcTicks
    return @{
        baseline_pdf_sha256=$base.pdf_sha256; baseline_docx_sha256=$base.docx_sha256
        pdf_sha256=$build.pdf_sha256; docx_sha256=$build.docx_sha256; receipt_sha256=$build.receipt_sha256
        biber_version=$version; generated=$true; reused=$true; reuses=($State.history.Count-1)
        before_year=2025; after_year=2026
    }
}

if ($stage) {
    $null = New-Item -ItemType Directory -Path $root -ErrorAction Stop
    Write-Host "LumaThesis test ID $TestId"
    $created = $false
    try {
        Set-TestAccess $root RX
        Copy-Item -LiteralPath $Exe -Destination $app
        $null = New-Item -ItemType Directory -Path $paper
        Set-TestAccess $paper M
        $url = 'https://raw.githubusercontent.com/zw8388527-ml/LumaThesis/b3769ed0407bb1d91c44ec6fdfb4a7b90067d71b/examples/journal/refs.bib'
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
        $seconds = if ($Soak30Minutes) { '150' } else { '30' }
        $cycles = if ($Soak30Minutes) { '13' } elseif ($AllowNetwork) { '2' } else { '1' }
        $options = @($source,'--pins',$pins,'--user','LocalService','--watch-seconds',$seconds,'--cycles',$cycles) + $taskArgs
        if ($AllowNetwork) { $options += @('--allow-network','--follow-updates') }
        $metadata = @{
            id=$TestId; bootTicks=(Get-BootTime).Ticks; createdTicks=[datetime]::UtcNow.Ticks
            prepared=($Mode -eq 'Prepare'); soak=[bool]$Soak30Minutes
            exeHash=(Get-FileHash -LiteralPath $app).Hash; initial=$import.output_sha256
            network=[bool]$AllowNetwork; rebuild=[bool]$AllowEngine; updated=$hash
        }
        if ($AllowEngine) {
            $ToolPath = @($ToolPath | ForEach-Object { (Resolve-Path -LiteralPath $_).ProviderPath })
            foreach ($d in $ToolPath) {
                Assert-QtPlainPath $d
                if ($d -notmatch '^[A-Za-z]:\\' -or $d.Contains(';')) { throw "Invalid tool directory $d" }
            }
            foreach ($t in 'tectonic.exe','biber.exe') { $null = Find-QtTool $t }
            $metadata.pandoc = Find-QtTool 'pandoc.exe'
            $metadata.pdftotext = Find-QtTool 'pdftotext.exe'
            $TectonicCache = (Resolve-Path -LiteralPath $TectonicCache).ProviderPath
            $metadata.prior = $sha
            $metadata.baseline = New-QtBaseline
            $metadata.baselineTicks = [datetime]::UtcNow.Ticks
            $null = Test-QtExports $metadata.baseline 2025 $sha $metadata.baselineTicks
            $cache = Join-Path $paper 'cache'
            Copy-Item -LiteralPath $TectonicCache -Destination $cache -Recurse -Force
            $par = Join-Path $paper 'service-par'
            $null = New-Item -ItemType Directory -Path $par
            $options += @('--rebuild','--allow-engine','--tectonic-cache',$cache,'--par-tmp',$par)
            foreach ($d in $ToolPath) { $options += @('--tool-path',$d) }
        }
        $plan = Invoke-Qt (@('biber-watch','startup','plan') + $options)
        $metadata.label = $plan.label
        $metadata | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $record -Encoding utf8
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
        Write-Host "Ready. Restart the test host manually. Then run promptly with -Mode Check -TestId $TestId"
        if ($PassThru) { $TestId }
        return
    }
} else {
    foreach ($path in $root,$record,$app,$paper) { Assert-QtPlainPath $path }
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
    $manualInstance = [guid]::Empty
    if ($Mode -eq 'Exercise') {
        $runningTask = $native.Run($null)
        if ($needHistory) { $manualInstance = [guid]$runningTask.InstanceGuid }
        $earliest = $metadata.createdTicks
    } else {
        Assert-QtNewBoot $metadata $boot
        $earliest = $boot.Ticks
    }
    $soak = $Mode -eq 'Check' -and $null -ne $metadata.PSObject.Properties['soak'] -and $metadata.soak
    if ($soak -and -not $PSBoundParameters.ContainsKey('TimeoutSeconds')) { $TimeoutSeconds = 3300 }
    $sample = @{ count_seen=0 }
    $deadline = [datetime]::UtcNow.AddSeconds($TimeoutSeconds)
    do {
        if ($soak) { Start-Sleep -Seconds 10 } else { Start-Sleep -Seconds 2 }
        $state = Get-QtWatch
        $native = $folder.GetTask($task.label)
        if ($soak) {
            $seen = $sample.count_seen
            Assert-QtProgress $state $sample
            if ($sample.count_seen -gt $seen) {
                $worker = Get-CimInstance Win32_Process -Filter "ProcessId = $($state.pid)"
                $owner = Invoke-CimMethod -InputObject $worker -MethodName GetOwnerSid
                if ($owner.ReturnValue -ne 0 -or $owner.Sid -ne 'S-1-5-19' -or $native.State -ne 4) {
                    throw 'Missing a running LocalService task'
                }
                Write-Host "Observed poll $($state.cycle) of 13 from LocalService PID $($state.pid)"
            }
        }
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
    if ($soak -and [math]::Abs(((Get-BootTime) - $boot).TotalSeconds) -gt 2) { throw 'Boot changed during test' }
    $timing = @{ poll_interval_seconds=$null }
    if ($metadata.network) {
        $timing = Test-QtFollowUp $state $soak
        $bibPath = Join-Path $paper "qt-bib-$($metadata.updated).bib"
        if ((Get-FileHash -LiteralPath $bibPath).Hash -ne $metadata.updated -or
            -not (Get-Content -LiteralPath $output -Raw).Contains("qt-bib-$($metadata.updated).bib")) {
            throw 'Updated bibliography is not active'
        }
    }
    $report = @{ test=$TestId; mode=$Mode; boot=$boot; task=$task.label; result=$native.LastTaskResult;
        status=$first.status; rebuilt=$metadata.rebuild; started=$state.started_at
        account=$state.startup.account; exe_sha256=$metadata.exeHash; cycles=$state.cycle
        last_status=$state.last.status; revision=$first.revision }
    $report += $timing
    if ($metadata.rebuild) { $report += Test-QtRebuild $state }
    if ($needHistory) {
        $since = [datetime]::new($earliest,[DateTimeKind]::Utc)
        $filter = @{
            LogName=$historyLog; ProviderName='Microsoft-Windows-TaskScheduler'; StartTime=$since
            Id=100,102,110,118,119,200,201; TaskName="\$($task.label)"
        }
        # A sixth matching record is enough to reject an extra launch.
        $events = @(Wait-QtTaskEvents { Get-WinEvent -FilterHashtable $filter -MaxEvents 6 -ErrorAction Stop })
        $report += Test-QtTaskHistory $events $filter.TaskName $app $since $state ($Mode -eq 'Check') $manualInstance
        if ($Mode -eq 'Check') { $report.previous_boot_utc = [datetime]::new($metadata.bootTicks,[DateTimeKind]::Utc) }
    }
    $report | ConvertTo-Json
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
