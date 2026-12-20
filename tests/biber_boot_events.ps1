#Requires -Version 7.2
# Offline event fixtures. These tests neither register tasks nor restart Windows.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Load only the validators from the administrative script.
$file = Join-Path $PSScriptRoot '../scripts/biber-reboot.ps1'
# Detect a mismatched remote source before provisioning a guest.
$examples = Join-Path $PSScriptRoot '../examples'
$pins = Get-Content -LiteralPath (Join-Path $examples 'remote-biber/pins.json') -Raw | ConvertFrom-Json -AsHashtable
$bib = [IO.File]::ReadAllText((Join-Path $examples 'journal/refs.bib')).Replace("`r`n", "`n")
$hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData([Text.Encoding]::UTF8.GetBytes($bib))).ToLowerInvariant()
if ($pins.Count -ne 1 -or $hash -cne '1cbc26ff5153cc33fbd0f5c38a077b55489073445451c7618c0e605a45d093bc') {
    throw 'The boot fixture must pin the checked-in bibliography.'
}
$sourceUrl = @($pins.Keys)[0]
if ($pins[$sourceUrl] -cne $hash) { throw 'Unexpected bibliography pin.' }
foreach ($sample in 'runtime.tex','remote.tex') {
    $tex = [IO.File]::ReadAllText((Join-Path $examples "remote-biber/$sample"))
    if (-not $tex.Contains("\addbibresource[location=remote]{$sourceUrl}")) { throw "Unexpected source in $sample" }
}
foreach ($scriptFile in $file,(Join-Path $PSScriptRoot '../.github/boot/guest.ps1')) {
    if (-not [IO.File]::ReadAllText($scriptFile).Contains("`$url = '$sourceUrl'")) {
        throw "Boot test uses a different bibliography URL in $scriptFile"
    }
}
Write-Host 'Verified the pinned bibliography, remote examples and boot scripts.'
$tokens = $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($file,[ref]$tokens,[ref]$errors)
if ($errors) { throw ($errors | Out-String) }
$ast.FindAll({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
        $node.Name -in 'Assert-QtNewBoot','Wait-QtTaskEvents','Test-QtTaskHistory','Test-QtFollowUp','Assert-QtReuse','Assert-QtProgress'
}, $true) | ForEach-Object { . ([scriptblock]::Create($_.Extent.Text)) }

$boot = [datetime]::new(2026,1,2,0,0,0,[DateTimeKind]::Utc)
$meta = @{ prepared=$true; bootTicks=$boot.AddHours(-2).Ticks; createdTicks=$boot.AddHours(-1).Ticks }
$state = @{ started_at=$boot.AddSeconds(31); finished_at=$boot.AddSeconds(75) }
$instance = [guid]::NewGuid()
$name = '\org.lumathesis.biber.boot.fixture'
$exe = 'C:\Program Files\LumaThesis-Test\lumathesis.exe'

function New-QtTestRecords([int]$Trigger) {
    # Get-WinEvent returns newest first. Task and action events use distinct
    # field names for the same instance, with optional braces around the GUID.
    foreach ($id in 102,201,200,100,$Trigger) {
        $time = if ($id -in 102,201) { $boot.AddSeconds(76) } else { $boot.AddSeconds(30) }
        $data = if ($id -in 200,201) {
            '<Data Name="TaskInstanceId">' + $instance + '</Data><Data Name="ActionName">' + $exe + '</Data>'
        } else {
            '<Data Name="InstanceId">{' + $instance + '}</Data>'
        }
        if ($id -eq 201) { $data += '<Data Name="ResultCode">0</Data>' }
        $xml = '<Event xmlns="http://schemas.microsoft.com/win/2004/08/events/event"><EventData>' +
            '<Data Name="TaskName">' + $name + '</Data>' + $data + '</EventData></Event>'
        $row = [pscustomobject]@{
            ProviderName='Microsoft-Windows-TaskScheduler'; TimeCreated=$time; Id=$id; Xml=$xml; RecordId=1000+$id
        }
        $row | Add-Member -MemberType ScriptMethod -Name ToXml -Value { $this.Xml }
        $row
    }
}

function Assert-Rejected([scriptblock]$Test) {
    try { $null = & $Test } catch { return }
    throw "Unexpected acceptance of $Test"
}

Assert-QtNewBoot $meta $boot
Assert-Rejected { Assert-QtNewBoot $meta $boot.AddHours(-2) }
Assert-Rejected { Assert-QtNewBoot $meta $boot.AddHours(-1) }
Assert-Rejected { Assert-QtNewBoot (@{ prepared=$false; bootTicks=1; createdTicks=2 }) $boot }

$auto = New-QtTestRecords 118
$manual = New-QtTestRecords 110
$reads = @{ count=0 }
$late = @(Wait-QtTaskEvents {
    $reads.count++
    if ($reads.count -eq 1) { return }
    if ($reads.count -eq 2) { return $manual[2..4] }
    $manual
} 3 0)
if ($reads.count -ne 3 -or $late.Count -ne 5) { throw 'Incomplete history did not settle' }
$null = Test-QtTaskHistory $late $name $exe $boot $state $false $instance
$partial = @(Wait-QtTaskEvents { $auto[1..4] } 2 0)
Assert-Rejected { Test-QtTaskHistory $partial $name $exe $boot $state $true ([guid]::Empty) }
$extra = @(Wait-QtTaskEvents { $auto + $auto[0] } 2 0)
Assert-Rejected { Test-QtTaskHistory $extra $name $exe $boot $state $true ([guid]::Empty) }
Assert-Rejected { Wait-QtTaskEvents { throw 'Access denied' } 2 0 }
$evidence = Test-QtTaskHistory $auto $name $exe $boot $state $true ([guid]::Empty)
if ($evidence.task_trigger -ne 'boot' -or $evidence.trigger_event_id -ne 118 -or
    $evidence.task_instance_id -ne $instance.ToString() -or $evidence.trigger_record_id -ne 1118 -or
    $evidence.completion_record_id -ne 1102) { throw 'Missing boot proof' }
$check = Test-QtTaskHistory $manual $name $exe $boot $state $false $instance
if ($check.task_trigger -ne 'manual' -or $check.trigger_event_id -ne 110) { throw 'Expected a manual run' }
Assert-Rejected { Test-QtTaskHistory $manual $name $exe $boot $state $false ([guid]::NewGuid()) }
Assert-Rejected { Test-QtTaskHistory $manual $name $exe $boot $state $true ([guid]::Empty) }
Assert-Rejected { Test-QtTaskHistory ($auto + $manual[-1]) $name $exe $boot $state $true ([guid]::Empty) }
Assert-Rejected { Test-QtTaskHistory $auto[1..4] $name $exe $boot $state $true ([guid]::Empty) }
foreach ($corrupt in @(
    { $rows[1].Xml = $rows[1].Xml.Replace($instance.ToString(),[guid]::NewGuid().ToString()) },
    { $rows[1].Xml = $rows[1].Xml.Replace('>0</Data>', '>1</Data>') },
    { $rows[2].Xml = $rows[2].Xml.Replace($exe,'other.exe') },
    { $rows[3].Xml = $rows[3].Xml.Replace($name,'\another-task') },
    { $rows[4].ProviderName = 'OtherProvider' },
    { $rows[4].Id = 119 },
    { $rows[4].TimeCreated = $boot.AddSeconds(-1) },
    { $rows[2].TimeCreated = $boot.AddSeconds(45) },
    { $rows[0].TimeCreated = $boot.AddSeconds(55) }
)) {
    $rows = New-QtTestRecords 118
    & $corrupt
    Assert-Rejected { Test-QtTaskHistory $rows $name $exe $boot $state $true ([guid]::Empty) }
}
Write-Host 'Task Scheduler fixtures passed for boot, manual launch, stale runs and invalid histories.'

function New-QtPollFixture([int]$Count, [int]$Seconds) {
    $history = foreach ($i in 1..$Count) {
        $build = @{
            revision='new'; directory='qt-build-test'; pdf='file.pdf'; docx='file.docx'; receipt='runtime.json'
            pdf_sha256='pdf-hash'; docx_sha256='word-hash'; receipt_sha256='report-hash'
            status=if ($i -eq 1) { 'generated' } else { 'reused' }
        }
        @{
            revision='new'; previous_revision=if ($i -eq 1) { 'old' } else { 'new' }
            status=if ($i -eq 1) { 'updated' } else { 'unchanged' }
            build=$build
            watch=@{
                cycle=$i; consecutive_failures=0; finished_at=$boot.AddSeconds($Seconds*($i-1)+90)
                next_in_seconds=if ($i -lt $Count) { $Seconds } else { $null }
            }
        }
    }
    $data = @{
        mode='follow'; running=$false; state='completed'; cycle=$Count; cycles=$Count
        run_id=[guid]::NewGuid(); pid=727; started_at=$boot.AddSeconds(32)
        startup=@{scope='boot';account='S-1-5-19'}
        history=$history; last=$history[-1]; watch_seconds=$Seconds
    }
    $data | ConvertTo-Json -Depth 6 | ConvertFrom-Json
}

$short = New-QtPollFixture 2 30
if ((Test-QtFollowUp $short).poll_interval_seconds -ne 30) { throw 'Invalid short interval' }
Assert-QtReuse $short
Assert-Rejected { Test-QtFollowUp $short $true }
$long = New-QtPollFixture 13 150
$timing = Test-QtFollowUp $long $true
if ($timing.soak_seconds -ne 1800 -or $timing.poll_elapsed_seconds.Count -ne 13 -or
    $timing.poll_interval_seconds -ne 150) { throw 'Missing soak timing' }
Assert-QtReuse $long
foreach ($bad in @(
    { $run.history[5].watch.cycle = 5 },
    { $run.history[2].watch.next_in_seconds = 60 },
    { $run.history[7].watch.consecutive_failures = 1 },
    { $run.history[-1].watch.next_in_seconds = 150 },
    { $run.history[-1].watch.finished_at = $boot.AddSeconds(1889.9) },
    { $run.history[-1].watch.finished_at = $boot.AddSeconds(1980) },
    { $run.history[5].revision = 'changed' },
    { $run.history[3].status = 'error' },
    { $run.history[8].build.status = 'generated' },
    { $run.history[4].build.docx_sha256 = 'changed' },
    { $run.last.build.receipt_sha256 = 'changed' },
    { $run.history = $run.history[1..12] }
)) {
    $run = New-QtPollFixture 13 150
    & $bad
    Assert-Rejected { Test-QtFollowUp $run $true; Assert-QtReuse $run }
}
$sample = @{count_seen=0}
Assert-QtProgress @{state='inactive'} $sample
$active = $long | ConvertTo-Json -Depth 6 | ConvertFrom-Json
$active.running = $true
$active.state = 'waiting'
foreach ($i in 1..12) {
    $active.cycle = $i
    $active.last = $active.history[$i-1]
    Assert-QtProgress $active $sample
    Assert-QtProgress $active $sample
    if ($i -eq 1) {
        Assert-Rejected { Assert-QtProgress $long $sample }
        foreach ($bad in @(
            { $run.pid++ }, { $run.run_id = [guid]::NewGuid() },
            { $run.running = $false }, { $run.startup.account = 'S-1-5-18' },
            { $run.cycle = 3; $run.last = $run.history[2] }
        )) {
            $run = $active | ConvertTo-Json -Depth 6 | ConvertFrom-Json
            & $bad
            Assert-Rejected { Assert-QtProgress $run $sample }
        }
    }
}
Assert-QtProgress $long $sample
Write-Host 'Watcher fixtures passed for two cycles, 30-minute continuity, changed workers and document reuse.'
