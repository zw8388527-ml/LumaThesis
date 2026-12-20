#Requires -Version 5.1
#Requires -RunAsAdministrator
# Windows PowerShell on a disposable GitHub-hosted runner. Client setup signs
# in once before task registration. The measured boot must run unattended.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][switch]$AcceptEvaluationTerms,
    [ValidateSet('Server2022','Windows10','Windows11')][string]$Target = 'Server2022'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
if (-not $AcceptEvaluationTerms -or $env:GITHUB_REPOSITORY -ne 'zw8388527-ml/LumaThesis' -or
    $env:QT_RUNNER_KIND -ne 'github-hosted' -or $env:GITHUB_ACTIONS -ne 'true') {
    throw 'Requires the hosted LumaThesis evaluation job and explicit license acceptance.'
}
$payload = 'C:\Program Files\QTBootTools'
$tag = 'QT-' + [guid]::NewGuid().ToString('N').Substring(0,10)
$client = $Target -ne 'Server2022'
$parent = $env:ProgramData
if ($client) {
    $tempDrive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:RUNNER_TEMP))
    $systemDrive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($parent))
    if ($tempDrive.DriveType -eq 'Fixed' -and $tempDrive.AvailableFreeSpace -gt $systemDrive.AvailableFreeSpace) {
        $parent = $env:RUNNER_TEMP
    }
}
$dir = (New-Item -ItemType Directory -Path (Join-Path $parent $tag)).FullName
$iso = Join-Path $env:RUNNER_TEMP 'server-eval.iso'
$hash = '3e4fa6d8507b554856fc9ca6079cc402df11a8b79344871669f0251535255325'
if ($client) {
    $image = (Import-PowerShellDataFile "$PSScriptRoot\clients.psd1")[$Target]
    $hash = $image.Sha256
}
$vm = $network = $nat = $session = $null
$key = New-Object Security.SecureString
$stage = 'initializing'
function Show-Phase([string]$Title) {
    $script:stage = $Title
    Write-Host "[$([datetime]::UtcNow.ToString('u'))] $Title"
    "- $Title" | Out-File $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8
}
function Connect-Guest([long]$AfterTicks) {
    $until = [datetime]::UtcNow.AddMinutes(12)
    $attempt = 0
    $reason = 'Waiting for the guest'
    while ([datetime]::UtcNow -lt $until) {
        Start-Sleep -Seconds 10
        $machine = Get-VM -Id $vm.Id
        if ($machine.State -ne 'Running') { throw "Guest state $($machine.State)" }
        $s = $null
        try {
            $s = New-PSSession -VMId $vm.Id -Credential $credential -ErrorAction Stop
            $check = Invoke-Command -Session $s -ErrorAction Stop -ScriptBlock {
                $setup = Get-ItemProperty 'HKLM:\SYSTEM\Setup'
                $os = Get-CimInstance Win32_OperatingSystem
                [pscustomobject]@{
                    Name=$env:COMPUTERNAME; Boot=$os.LastBootUpTime.ToUniversalTime().Ticks
                    Busy=($setup.SystemSetupInProgress -or $setup.OOBEInProgress)
                    Caption=$os.Caption
                }
            }
            if ($s.VMId -ne $vm.Id -or $check.Name -ne $disk.ComputerName) { throw 'Guest identity mismatch' }
            if (-not $check.Busy -and $check.Boot -gt $AfterTicks) {
                Write-Host "PowerShell Direct connected to $($check.Caption) $($check.Name), boot ticks $($check.Boot)"
                return $s
            }
            $reason = 'Waiting for setup to finish or boot timestamp to advance'
        } catch { $reason = $_.Exception.Message }
        if ($s) { Remove-PSSession $s -ErrorAction SilentlyContinue }
        if ($attempt++ % 3 -eq 0) { Write-Host "Guest heartbeat $($machine.Heartbeat). $reason" }
    }
    throw "Timeout waiting for PowerShell Direct. $reason"
}
function Assert-GuestEdition {
    $build = Invoke-Command -Session $session -ErrorAction Stop -ScriptBlock {
        $os = Get-CimInstance Win32_OperatingSystem
        if ($os.ProductType -ne 1 -or $os.Caption -notmatch 'Enterprise') { throw 'Expected a Windows Enterprise client' }
        [int]$os.BuildNumber
    }
    if ($build -ne $image.Build) { throw "Expected $Target build $($image.Build), observed $build" }
}
function Complete-ClientSetup {
    Show-Phase 'Complete the first offline desktop sign-in and disable automatic sign-in before task registration'
    Invoke-Command -Session $session -ArgumentList $disk.ComputerName,$disk.Username -ErrorAction Stop -ScriptBlock {
        param($machine,$user)
        $ErrorActionPreference = 'Stop'
        if ($env:COMPUTERNAME -ne $machine -or $user -ne 'QtTester') { throw 'Unexpected desktop' }
        $winlogon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
        $until = [datetime]::UtcNow.AddMinutes(7)
        do {
            $console = (Get-CimInstance Win32_ComputerSystem).UserName
            $shell = @(Get-Process -Name explorer -ErrorAction SilentlyContinue | Where-Object SessionId -gt 0)
            if ($console -eq "$machine\$user" -and $shell.Count -gt 0) { break }
            if ([datetime]::UtcNow -ge $until) { throw 'The first client desktop did not initialize' }
            Write-Host 'Waiting for the initial local desktop'
            Start-Sleep -Seconds 15
        } while ($true)
        $null = New-ItemProperty -Path $winlogon -Name AutoAdminLogon -Value '0' -PropertyType String -Force
        $null = New-ItemProperty -Path $winlogon -Name AutoLogonCount -Value 0 -PropertyType DWord -Force
        if ((Get-Item $winlogon).GetValueNames() -contains 'DefaultPassword') {
            Remove-ItemProperty $winlogon -Name DefaultPassword
        }
        $policy = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System'
        $null = New-ItemProperty -Path $policy -Name DisableAutomaticRestartSignOn -Value 1 -PropertyType DWord -Force
        if ((Get-Item $winlogon).GetValueNames() -contains 'DefaultPassword' -or
            (Get-ItemPropertyValue $winlogon AutoAdminLogon) -ne '0' -or
            (Get-ItemPropertyValue $winlogon AutoLogonCount) -ne 0) { throw 'Automatic logon still configured' }
        Write-Host 'First desktop initialized. Automatic logon disabled for the measured boot.'
    }
}
function Invoke-GuestTest([string]$Mode) {
    Invoke-Command -Session $session -ArgumentList $Mode,$payload,$Target -ErrorAction Stop -ScriptBlock {
        param($phase,$root,$edition)
        $ErrorActionPreference = 'Stop'
        Set-Location -LiteralPath $root
        # Collect native stderr separately. Windows PowerShell remoting
        # otherwise terminates on the first stderr line and loses the cause.
        $psi = New-Object Diagnostics.ProcessStartInfo
        $psi.FileName = "$root\pwsh\pwsh.exe"
        $psi.WorkingDirectory = $root
        $psi.UseShellExecute = $false
        $psi.RedirectStandardError = $true
        $psi.RedirectStandardOutput = $true
        $psi.Arguments = "-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File ""$root\guest.ps1"" -Mode $phase"
        $psi.EnvironmentVariables['QT_BOOT_TARGET'] = $edition
        $psi.EnvironmentVariables['POWERSHELL_TELEMETRY_OPTOUT'] = '1'
        $proc = [Diagnostics.Process]::Start($psi)
        try {
            $stdout = $proc.StandardOutput.ReadToEndAsync()
            $stderr = $proc.StandardError.ReadToEndAsync()
            $elapsed = [Diagnostics.Stopwatch]::StartNew()
            $nextSample = 30
            while (-not $proc.WaitForExit(60000)) {
                $info = "$phase elapsed $([int]$elapsed.Elapsed.TotalSeconds) s"
                if ($phase -eq 'Check') {
                    $id = [IO.File]::ReadAllText((Join-Path $root 'id.txt')).Trim()
                    if ($id -cnotmatch '^[a-f0-9]{32}$') { throw 'Unexpected guest test id' }
                    $base = Join-Path (Split-Path -Parent $root) "LumaThesis-Test-$id"
                    $meta = [IO.File]::ReadAllText((Join-Path $base 'test.json')) | ConvertFrom-Json
                    $service = New-Object -ComObject Schedule.Service
                    $service.Connect()
                    $task = $service.GetFolder('\').GetTask($meta.label)
                    $info += " / scheduler $($task.State), result $($task.LastTaskResult), last run $($task.LastRunTime.ToUniversalTime().ToString('u'))"
                    $path = Join-Path $base 'paper\local.biber.watch.json'
                    if ([IO.File]::Exists($path)) {
                        try {
                            $v = [IO.File]::ReadAllText($path) | ConvertFrom-Json
                            $info += " / cycle $($v.cycle) / $($v.state) / pid $($v.pid)"
                        } catch { $info += ' / status being replaced' }
                    } else {
                        $info += ' / no status file'
                    }
                    if ($elapsed.Elapsed.TotalSeconds -ge $nextSample) {
                        $log = 'Microsoft-Windows-TaskScheduler/Operational'
                        $query = "*[EventData[Data[@Name='TaskName']='\$($meta.label)']]"
                        $events = @(Get-WinEvent -LogName $log -FilterXPath $query -MaxEvents 15 -ErrorAction SilentlyContinue)
                        $ids = @($events | ForEach-Object { $_.Id })
                        $info += " / recorded events $($ids -join ',')"
                        $nextSample += 150
                    }
                }
                Write-Host $info
                if ($phase -eq 'Check' -and $elapsed.Elapsed.TotalSeconds -ge 360 -and
                    -not [IO.File]::Exists($path)) { throw 'No watcher status within six minutes of reconnecting' }
            }
            Write-Host $stdout.Result
            if ($stderr.Result) { Write-Host $stderr.Result }
            if ($proc.ExitCode -ne 0) { throw "Guest $phase returned $($proc.ExitCode)" }
        } finally { $proc.Dispose() }
        $file = if ($phase -eq 'Prepare') { 'id.txt' } else { 'report.json' }
        [IO.File]::ReadAllText((Join-Path $root $file)).Trim()
    }
}
try {
    Show-Phase "Verify the Microsoft ISO and stage the temporary $Target disk"
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    $bytes = [byte[]]::new(32)
    try {
        $rng.GetBytes($bytes)
        foreach ($c in ('Q!8a' + [Convert]::ToBase64String($bytes)).ToCharArray()) { $key.AppendChar($c) }
        $key.MakeReadOnly()
    } finally { [array]::Clear($bytes,0,$bytes.Length); $rng.Dispose() }
    $disk = & "$PSScriptRoot\stage-guest.ps1" -Target $Target -IsoPath $iso -IsoSha256 $hash -AcceptEvaluationTerms -Root (Join-Path $dir 'os') -AdministratorPassword $key -Payload $payload
    Remove-Item -LiteralPath $iso -Force
    $credential = [pscredential]::new("$($disk.ComputerName)\$($disk.Username)", $key)
    Show-Phase 'Start an isolated Hyper-V guest on an internal switch'
    $network = New-VMSwitch -SwitchName $tag -SwitchType Internal
    $nic = Get-NetAdapter -Name "vEthernet ($tag)"
    $null = New-NetIPAddress -InterfaceIndex $nic.ifIndex -AddressFamily IPv4 -IPAddress 192.168.237.1 -PrefixLength 28
    $nat = New-NetNat -Name $tag -InternalIPInterfaceAddressPrefix '192.168.237.0/28'
    $memory = if ($Target -eq 'Windows11') { 6GB } else { 4GB }
    $vm = New-VM -Name $tag -Path $dir -VHDPath $disk.VhdPath -Generation 2 -SwitchName $tag -MemoryStartupBytes $memory
    Set-VM -VM $vm -ProcessorCount 2 -AutomaticCheckpointsEnabled $false -AutomaticStartAction Nothing -AutomaticStopAction TurnOff
    Set-VMFirmware -VM $vm -FirstBootDevice (Get-VMHardDiskDrive -VM $vm) -EnableSecureBoot On -SecureBootTemplate MicrosoftWindows
    if ($Target -eq 'Windows11') {
        Set-VMKeyProtector -VM $vm -NewLocalKeyProtector
        Enable-VMTPM -VM $vm
        if (-not (Get-VMSecurity -VM $vm).TpmEnabled) { throw 'The Windows 11 vTPM is not enabled' }
    }
    Start-VM -VM $vm
    Show-Phase 'Wait for unattended setup and PowerShell Direct'
    $session = Connect-Guest 0
    if ($client) { Complete-ClientSetup }
    $before = Invoke-Command -Session $session -ArgumentList $client -ErrorAction Stop -ScriptBlock {
        param($desktop)
        if ($desktop) {
            & "$env:SystemRoot\System32\powercfg.exe" /change standby-timeout-ac 0 | Out-Null
            if ($LASTEXITCODE -ne 0) { throw 'Cannot keep the disposable guest awake' }
        }
        $ErrorActionPreference = 'Stop'
        $nic = @(Get-NetAdapter | Where-Object Status -eq 'Up')
        if ($nic.Count -ne 1) { throw 'Expected a single active guest network adapter' }
        $null = New-NetIPAddress -InterfaceIndex $nic[0].ifIndex -AddressFamily IPv4 -IPAddress 192.168.237.2 -PrefixLength 28 -DefaultGateway 192.168.237.1
        Set-DnsClientServerAddress -InterfaceIndex $nic[0].ifIndex -ServerAddresses '168.63.129.16','1.1.1.1'
        Start-Sleep -Seconds 7
        (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime().Ticks
    }
    Show-Phase 'Prepare the original PDF and Word pair and register the LocalService boot task'
    $pollCount = if ($client) { 13 } else { 2 }
    if ($client) { Assert-GuestEdition }
    $test = Invoke-GuestTest Prepare
    if ($test -cnotmatch '^[a-f0-9]{32}$') { throw 'Invalid preparation id' }
    if ($session.VMId -ne $vm.Id -or $vm.Name -ne $tag) { throw 'Unexpected VM target' }
    Show-Phase 'Restart only the identified guest using PowerShell Direct'
    Invoke-Command -Session $session -ArgumentList $disk.ComputerName,$before -ErrorAction Stop -ScriptBlock {
        param($name,$start)
        $ErrorActionPreference = 'Stop'
        if ($env:COMPUTERNAME -ne $name -or (Get-CimInstance Win32_OperatingSystem).LastBootUpTime.ToUniversalTime().Ticks -ne $start) {
            throw 'Guest identity or initial boot has changed'
        }
        & "$env:SystemRoot\System32\shutdown.exe" /r /t 8 /d p:0:0 /c 'LumaThesis disposable guest startup test'
        if ($LASTEXITCODE -ne 0) { throw 'Guest restart failed' }
    }
    Remove-PSSession $session
    $session = $null
    Start-Sleep -Seconds 17
    $session = Connect-Guest $before
    Show-Phase 'Check boot event 118, LocalService, updated citations and document reuse without starting the task'
    if ($client) { Assert-GuestEdition }
    $raw = Invoke-GuestTest Check
    $r = $raw | ConvertFrom-Json
    if ($r.test -ne $test -or $r.mode -ne 'Check' -or $r.account -ne 'S-1-5-19' -or
        $r.task_trigger -ne 'boot' -or $r.trigger_event_id -ne 118 -or $r.result -ne 0 -or
        $r.status -ne 'updated' -or $r.last_status -ne 'unchanged' -or $r.cycles -ne $pollCount -or
        -not $r.generated -or -not $r.reused -or $r.before_year -ne 2025 -or $r.after_year -ne 2026 -or
        $r.biber_version -ne '2.17' -or $r.poll_interval_seconds -lt 29 -or
        $r.exe_sha256 -ne (Get-FileHash "$payload\lumathesis.exe").Hash) { throw 'Unexpected boot report' }
    if ($client -and (-not $r.unattended_boot -or $r.os_build -ne $image.Build -or $r.soak_seconds -lt 1800 -or
        $r.watch_seconds -ne 150 -or $r.reuses -ne 12)) { throw 'Unexpected stability report' }
    Write-Host $raw
    [IO.File]::WriteAllText((Join-Path $env:RUNNER_TEMP 'boot-report.json'),$raw)
    @('',"### Verified boot on $Target",'', '~~~json',$raw,'~~~') | Out-File $env:GITHUB_STEP_SUMMARY -Append -Encoding utf8
} catch {
    Write-Host "::error::Failed while attempting to $stage. See the PowerShell log, script line $($_.InvocationInfo.ScriptLineNumber)."
    throw
} finally {
    if ($session) { Remove-PSSession $session -ErrorAction Continue }
    if ($vm) {
        if ((Get-VM -Id $vm.Id).State -ne 'Off') { Stop-VM -VM $vm -TurnOff -Force }
        Remove-VM -VM $vm -Force
    }
    if ($nat) { Remove-NetNat -Name $tag -Confirm:$false }
    if ($network) { Remove-VMSwitch -VMSwitch $network -Force }
    $key.Dispose()
    Remove-Item -LiteralPath $dir -Recurse -Force
    if (Test-Path -LiteralPath $iso) { Remove-Item -LiteralPath $iso -Force }
    Write-Host 'Removed the evaluation guest and installation media.'
}
