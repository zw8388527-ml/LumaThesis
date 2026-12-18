#Requires -Version 7.2
# Build and exercise the Windows x64 ZIP in a throwaway directory. No Codex account is used.
[CmdletBinding()]
param(
    [string]$Exe,
    # Non-Windows builders can check the cross-compiled PE and exercise the native service.
    [string]$WindowsExe
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Invoke-QuillTraceJson([string]$Program, [string[]]$Arguments) {
    $lines = & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program $Arguments exited with $LASTEXITCODE" }
    ($lines -join [Environment]::NewLine) | ConvertFrom-Json
}

function Test-QtScheduledUpdate([string]$Program, [string]$Build, [hashtable]$EngineOptions) {
    $expected = (Get-FileHash -LiteralPath $Program -Algorithm SHA256).Hash
    $result = & (Join-Path $PSScriptRoot 'biber-reboot.ps1') -Mode Exercise -CheckHistory -Exe $Program -AllowNetwork -TimeoutSeconds 480 @EngineOptions
    $report = $result | ConvertFrom-Json
    if ($report.exe_sha256 -ne $expected -or $report.account -ne 'S-1-5-19' -or
        $report.task_trigger -ne 'manual' -or $report.trigger_event_id -ne 110 -or
        $report.result -ne 0 -or $report.status -ne 'updated' -or $report.last_status -ne 'unchanged' -or
        $report.cycles -ne 2 -or -not $report.rebuilt -or -not $report.generated -or -not $report.reused -or
        $report.before_year -ne 2025 -or $report.after_year -ne 2026 -or $report.biber_version -ne '2.17' -or
        $report.baseline_pdf_sha256 -eq $report.pdf_sha256 -or $report.baseline_docx_sha256 -eq $report.docx_sha256) {
        throw "Invalid LocalService document report for $Build"
    }
    Write-Host $result
    Write-Host "$Build task registered, ran, verified and removed."
    if ($env:GITHUB_STEP_SUMMARY) {
        $lines = @(
            "### $Build on LocalService ($($report.account))"
            ""
            "Task Scheduler logged an on-demand launch (110), instance $($report.task_instance_id). No system restart."
            "Biber $($report.biber_version) processed the new bibliography. PDF and DOCX were generated and read back with the 2026 citation."
            "After $($report.poll_interval_seconds) s the bibliography was unchanged. Both documents and their receipt were reused. Exit 0. Test task removed."
            ""
            "| File | 2025 baseline SHA-256 | 2026 generated and reused SHA-256 |"
            "| --- | --- | --- |"
            "| PDF | $($report.baseline_pdf_sha256) | $($report.pdf_sha256) |"
            "| DOCX | $($report.baseline_docx_sha256) | $($report.docx_sha256) |"
            ""
        )
        Add-Content -LiteralPath $env:GITHUB_STEP_SUMMARY -Value $lines -Encoding utf8
    }
    return $report.revision
}

function Start-QuillTraceChild([string]$Program, [string[]]$Arguments) {
    $start = [Diagnostics.ProcessStartInfo]::new($Program)
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    $start.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    foreach ($part in $Arguments) { $start.ArgumentList.Add($part) }
    [Diagnostics.Process]::Start($start)
}

function Test-QuillTraceMcp($Server, [string]$ExpectedUrl) {
    $child = Start-QuillTraceChild $Server.command $Server.args
    try {
        $output = $child.StandardOutput.ReadToEndAsync()
        $frames = @(
            '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"quilltrace-smoke","version":"1"}}}'
            '{"jsonrpc":"2.0","method":"notifications/initialized"}'
            '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}'
            '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"paperspine5_health","arguments":{}}}'
            '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"paperspine5_workspace_status","arguments":{}}}'
        )
        foreach ($frame in $frames) { $child.StandardInput.WriteLine($frame) }
        $child.StandardInput.Close()
        if (-not $child.WaitForExit(30000) -or $child.ExitCode -ne 0) { throw 'MCP process failed' }
        $responses = @{}
        foreach ($line in ($output.GetAwaiter().GetResult().Trim() -split '\r?\n')) {
            $reply = ConvertFrom-Json -AsHashtable -InputObject $line
            if ($reply['error'] -or $reply.jsonrpc -ne '2.0') { throw "MCP error in $line" }
            $responses[[int]$reply.id] = $reply.result
        }
        if ($responses.Count -ne 4 -or -not $responses[1].protocolVersion -or
            'paperspine5_health' -notin $responses[2].tools.name -or
            $responses[3].isError -or $responses[3].structuredContent.status -ne 'PASS' -or
            $responses[4].isError -or $responses[4].structuredContent.url -ne $ExpectedUrl) {
            throw 'Failed MCP handshake, tool listing, health or shared Web profile check'
        }
    } finally {
        if (-not $child.HasExited) { $child.Kill($true) }
        $child.Dispose()
    }
}

if (-not $Exe) {
    Push-Location (Split-Path $PSScriptRoot -Parent)
    try {
        $artifacts = cargo build --release --locked --message-format=json
        if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
        foreach ($line in $artifacts) {
            $item = ConvertFrom-Json -InputObject $line
            if ($item.reason -eq 'compiler-artifact' -and $item.target.name -eq 'quilltrace' -and $item.executable) {
                $Exe = $item.executable
            }
        }
    } finally { Pop-Location }
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$testScheduler = $IsWindows -and $env:GITHUB_ACTIONS -eq 'true' -and
    $env:GITHUB_REPOSITORY -eq 'zw8388527-ml/QuillTrace' -and
    $env:GITHUB_WORKFLOW -eq 'Windows x64'
if ($IsWindows) {
    $WindowsExe = $Exe
} elseif (-not $WindowsExe) {
    throw 'On other platforms, specify -WindowsExe with the cross-compiled x64 PE.'
}
$WindowsExe = (Resolve-Path -LiteralPath $WindowsExe).Path
$dir = Join-Path ([IO.Path]::GetTempPath()) ("QuillTrace Smoke " + [Guid]::NewGuid())
$null = New-Item -Path $dir -ItemType Directory
$web = $null
$toolRoot = $null
$restoreHistory = $false
try {
    if ($testScheduler) {
        & (Join-Path $PSScriptRoot '../tests/biber_boot_events.ps1')
        $historyLog = 'Microsoft-Windows-TaskScheduler/Operational'
        if (-not (Get-WinEvent -ListLog $historyLog).IsEnabled) {
            wevtutil.exe sl $historyLog /e:true
            if ($LASTEXITCODE -ne 0) { throw 'Cannot enable Task Scheduler history on the runner' }
            $restoreHistory = $true
        }
        $path = Join-Path $env:ProgramFiles ("QuillTrace-Tools-" + [guid]::NewGuid().ToString('N'))
        $toolRoot = (New-Item -ItemType Directory -Path $path).FullName
        $engineOptions = & (Join-Path $PSScriptRoot 'windows-biber-tools.ps1') -Root $toolRoot
        $buildRevision = Test-QtScheduledUpdate $Exe 'CI build' $engineOptions
    }
    # Check the exact published kit as well as the local build. Only execute the
    # shipped program on a trusted Windows CI checkout, after manifest validation.
    $channel = Join-Path (Split-Path $PSScriptRoot -Parent) 'distribution/channel.json'
    if ($testScheduler -and -not (Test-Path -LiteralPath $channel -PathType Leaf)) {
        throw 'No signed release to exercise'
    }
    if (Test-Path -LiteralPath $channel) {
        $pin = (Get-FileHash -LiteralPath $channel -Algorithm SHA256).Hash.ToLowerInvariant()
        $check = Invoke-QuillTraceJson $Exe @('plugin','verify-update','--channel',$channel,'--sha256',$pin)
        if ($check.status -ne 'verified') { throw 'Unverified distribution' }
        if ($check.signature.verified -ne $true -or $check.signature.algorithm -ne 'Ed25519') { throw 'Missing release signature' }
        if ($check.authenticode.verified -ne $true -or $check.authenticode.timestamp_attribute_present -ne $true) { throw 'Missing EXE signature or timestamp' }
        $version = $check.release.version
        $shipped = Join-Path (Split-Path $channel -Parent) "QuillTrace-$version-windows-x64.zip"
        if ((Get-FileHash -LiteralPath $shipped -Algorithm SHA256).Hash -ne $check.release.sha256) { throw 'Wrong distribution hash' }
        if ($IsWindows -and $env:GITHUB_ACTIONS -eq 'true') {
            $releaseDir = Join-Path $dir 'channel'
            Expand-Archive -LiteralPath $shipped -DestinationPath $releaseDir
            $releaseExe = Join-Path $releaseDir 'quilltrace.exe'
            if ((Get-FileHash -LiteralPath $releaseExe -Algorithm SHA256).Hash -ne $check.release.executable_sha256) { throw 'Wrong executable' }
            # Check the embedded identity with Windows as well. This never installs a root certificate.
            $nativeSignature = Get-AuthenticodeSignature -LiteralPath $releaseExe
            if (-not $nativeSignature.SignerCertificate -or $nativeSignature.Status -in @('HashMismatch','NotSigned','NotSupportedFileFormat')) { throw "Windows rejected the embedded signature: $($nativeSignature.Status)" }
            $signer = $nativeSignature.SignerCertificate.GetCertHashString([Security.Cryptography.HashAlgorithmName]::SHA256)
            if ($signer -ne $check.authenticode.certificate_sha256) { throw 'Windows identified a different Authenticode signer' }
            if (-not $check.authenticode.self_issued -and $nativeSignature.Status -ne 'Valid') { throw 'Untrusted CA signer' }
            Write-Host "Windows signature status $($nativeSignature.Status). $($nativeSignature.StatusMessage) Pinned leaf $signer."
            $receipt = Invoke-QuillTraceJson $releaseExe @('plugin','check',(Join-Path $releaseDir 'edition.json'))
            if ($receipt.version -ne $version) { throw 'Wrong shipped version' }
            $tools = Invoke-QuillTraceJson $releaseExe @('host','--profile-root',(Join-Path $dir 'ChannelProfile'),'tools')
            if (@($tools.tools.name | Where-Object { $_ -like 'paperspine5_*' }).Count -lt 34) { throw 'Missing legacy tool' }
            Write-Host "Channel release $version launched and validated."
            if ($testScheduler) {
                $releaseRevision = Test-QtScheduledUpdate $releaseExe "signed release $version" $engineOptions
                if ($releaseRevision -ne $buildRevision) { throw 'Release and CI build selected different bibliographies' }
            }
        }
    }
    $archive = Join-Path $dir 'QuillTrace-windows-x64.zip'
    $kit = Join-Path $dir 'kit'
    $dest = Join-Path $dir 'Plugin'
    $taskHome = Join-Path $dir 'Profile'
    $manifest = Join-Path $kit 'edition.json'
    $pack = Invoke-QuillTraceJson $Exe @('plugin','pack','--exe',$WindowsExe,'--output',$archive)
    if ($pack.sha256 -ne (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash) { throw 'Wrong archive hash' }
    Expand-Archive -LiteralPath $archive -DestinationPath $kit
    $bundleArgs = @()
    if ($IsWindows) {
        $Exe = Join-Path $kit 'quilltrace.exe'
        $bundleArgs = @('--manifest',$manifest)
    }
    $null = Invoke-QuillTraceJson $Exe @('plugin','check',$manifest)
    $base = @('plugin','--dest',$dest)
    $install = Invoke-QuillTraceJson $Exe ($base + @('install','--profile-root',$taskHome,'--no-auto-update') + $bundleArgs)
    $doctor = Invoke-QuillTraceJson $Exe ($base + 'doctor')
    if (-not $doctor.installed -or $doctor.registered) { throw 'Expected local installation without activation' }
    $marker = Join-Path $taskHome 'keep.txt'
    Set-Content -LiteralPath $marker -Value 'preserve' -NoNewline
    $config = Get-Content -LiteralPath (Join-Path $doctor.marketplace 'plugins/quilltrace/.mcp.json') -Raw | ConvertFrom-Json
    $server = $config.mcpServers.quilltrace
    if ($server.command -ne $doctor.executable -or $server.args[2] -ne $doctor.profile_root) {
        throw 'MCP and Web profile binding is inconsistent'
    }
    $web = Start-QuillTraceChild $Exe ($base + @('launch','--no-open'))
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    do {
        if ($web.HasExited -or [DateTime]::UtcNow -ge $deadline) { throw 'Web launch failed' }
        Start-Sleep -Milliseconds 250
        $state = Invoke-QuillTraceJson $Exe ($base + 'web-status')
    } until ($state.running)
    if ($state.url -notmatch '^http://127\.0\.0\.1:\d+/$') { throw 'Expected loopback Web URL' }
    $page = Invoke-WebRequest -Uri $state.url -TimeoutSec 10 -NoProxy
    if ($page.StatusCode -ne 200) { throw 'Failed to fetch the workbench' }
    Test-QuillTraceMcp $server $state.url
    $null = Invoke-QuillTraceJson $Exe ($base + 'stop')
    if (-not $web.WaitForExit(10000) -or $web.ExitCode -ne 0) { throw 'Web shutdown failed' }
    $update = Invoke-QuillTraceJson $Exe ($base + 'update' + $bundleArgs)
    if ($update.executable -eq $install.executable) { throw 'Version switch failed' }
    $rollback = Invoke-QuillTraceJson $Exe ($base + 'rollback')
    if ($rollback.executable -ne $install.executable) { throw 'Rollback failed' }
    $removed = Invoke-QuillTraceJson $Exe ($base + 'uninstall')
    if ($removed.installed -or (Get-Content -LiteralPath $marker -Raw) -ne 'preserve' -or
        -not (Test-Path -LiteralPath (Join-Path $taskHome 'quilltrace.sqlite3'))) {
        throw 'Expected an uninstalled plugin and a retained profile'
    }
    if ($IsWindows) { Write-Host 'Windows x64 kit, Web, MCP and plugin lifecycle passed.' }
    else { Write-Host 'Cross-compiled Windows ZIP verified. Web, MCP and lifecycle passed on the native host only.' }
} finally {
    if ($restoreHistory) {
        wevtutil.exe sl $historyLog /e:false
        if ($LASTEXITCODE -ne 0) { Write-Warning 'Could not restore Task Scheduler logging on the disposable runner.' }
    }
    if ($null -ne $web) {
        if (-not $web.HasExited) { $web.Kill($true) }
        $web.Dispose()
    }
    if ($toolRoot) { Remove-Item -LiteralPath $toolRoot -Recurse -Force }
    Remove-Item -LiteralPath $dir -Recurse -Force
}
