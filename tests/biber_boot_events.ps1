#Requires -Version 7.2
# Offline event fixtures. These tests neither register tasks nor restart Windows.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Load only the validators from the administrative script.
$file = Join-Path $PSScriptRoot '../scripts/biber-reboot.ps1'
$tokens = $errors = $null
$ast = [System.Management.Automation.Language.Parser]::ParseFile($file,[ref]$tokens,[ref]$errors)
if ($errors) { throw ($errors | Out-String) }
$ast.FindAll({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
        $node.Name -in 'Assert-QtNewBoot','Test-QtTaskHistory'
}, $true) | ForEach-Object { . ([scriptblock]::Create($_.Extent.Text)) }

$boot = [datetime]::new(2026,1,2,0,0,0,[DateTimeKind]::Utc)
$meta = @{ prepared=$true; bootTicks=$boot.AddHours(-2).Ticks; createdTicks=$boot.AddHours(-1).Ticks }
$state = @{ started_at=$boot.AddSeconds(31); finished_at=$boot.AddSeconds(75) }
$instance = [guid]::NewGuid()
$name = '\org.quilltrace.biber.boot.fixture'
$exe = 'C:\Program Files\QuillTrace-Test\quilltrace.exe'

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
