#Requires -Version 5.1
#Requires -RunAsAdministrator
<#
.SYNOPSIS
Prepare a fresh, disposable Gen2 boot disk for an evaluation VM.
.DESCRIPTION
Use the English Microsoft evaluation ISO only after accepting the terms.
The workflow pins its digest and supplies a fresh offline test payload.
Requires a disposable Windows x64 Hyper-V host with native Hyper-V, Storage and
DISM cmdlets, working nested virtualization, and adequate temporary disk space.
Use a new path below an existing local temporary directory. Pass a unique
high-entropy, policy-compliant SecureString used for this guest only. Keep the
same password for PowerShell Direct. Never upload the VHDX or setup logs.
This only builds an offline disk. The controller owns VM creation, networking,
boot, testing, shutdown, and deletion of the private guest directory on exit.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$IsoPath,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$IsoSha256,
    [Parameter(Mandatory)][string]$Root,
    [Parameter(Mandatory)][Security.SecureString]$AdministratorPassword,
    [Parameter(Mandatory)][switch]$AcceptEvaluationTerms,
    [ValidateSet('Server2022','Windows10','Windows11')][string]$Target = 'Server2022',
    [Parameter(Mandatory)][string]$Payload
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$client = $Target -ne 'Server2022'
$ImageIndex = if ($client) { 1 } else { 2 } # Server Standard with Desktop Experience
$username = if ($client) { 'QtTester' } else { 'Administrator' }
if (-not $AcceptEvaluationTerms) { throw 'Explicit authorization of the Microsoft evaluation terms is required.' }
if (-not [Environment]::Is64BitProcess -or $env:PROCESSOR_ARCHITECTURE -ne 'AMD64') {
    throw 'Requires native x64 Windows PowerShell or PowerShell 7.'
}
if ($AdministratorPassword.Length -lt 16 -or $AdministratorPassword.Length -gt 64) {
    throw 'Use a strong 16-64 character one-time local Administrator password.'
}
foreach ($name in 'Get-VMHost','New-VHD','Mount-VHD','Get-VHD','Dismount-VHD','Get-WindowsImage',
    'Get-Disk','Get-Partition','Initialize-Disk','New-Partition','Format-Volume','Add-PartitionAccessPath',
    'Get-DiskImage','Mount-DiskImage','Dismount-DiskImage','Get-Volume') {
    $null = Get-Command $name -ErrorAction Stop
}
$null = Get-VMHost
$sys = [Environment]::SystemDirectory
$dism = Join-Path $sys 'dism.exe'
$bcdboot = Join-Path $sys 'bcdboot.exe'
if (-not [IO.File]::Exists($dism) -or -not [IO.File]::Exists($bcdboot)) { throw 'Missing DISM or BCDBoot.' }
if ($Root -notmatch '^[a-zA-Z]:\\' -or $Root.Substring(2) -match '[:*?[\]]' -or
    $Root -match '(?:^|\\)\.{1,2}(?:\\|$)' -or $Root -match '[. \\]$') {
    throw 'Provide a new local directory with an absolute drive path.'
}
$Root = [IO.Path]::GetFullPath($Root)
$parent = Get-Item -LiteralPath (Split-Path -Parent $Root) -Force
if (-not $parent.PSIsContainer -or $null -eq $parent.Parent -or (Test-Path -LiteralPath $Root)) {
    throw 'The guest directory must be new and have an existing local temporary parent.'
}
for ($p=$parent; $null -ne $p; $p=$p.Parent) {
    if ($p.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Reparse point in guest directory path.' }
}
$volume = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($Root))
if ($volume.DriveType -ne [IO.DriveType]::Fixed -or $volume.AvailableFreeSpace -lt 20GB) {
    throw 'Choose a local fixed drive with room for the disposable guest.'
}
$iso = Get-Item -LiteralPath $IsoPath -Force
if ($iso.PSIsContainer -or $iso.Extension -ne '.iso' -or $iso.FullName -notmatch '^[a-zA-Z]:\\' -or
    ($iso.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
    (Get-FileHash -LiteralPath $iso.FullName -Algorithm SHA256).Hash -ne $IsoSha256) {
    throw 'Trusted local ISO and matching SHA-256 required.'
}
if ((Get-DiskImage -ImagePath $iso.FullName).Attached) { throw 'Use a separate, unmounted test ISO.' }

$Root = (New-Item -Path $Root -ItemType Directory).FullName
$vhdPath = Join-Path $Root 'guest.vhdx'
$guestName = 'QT-' + [guid]::NewGuid().ToString('N').Substring(0,10)
$size = if ($client) { 80GB } else { 48GB }
$mountedIso = $false
$mountedVhd = $false

# Bind every destructive operation to the exact new VHDX. Never choose a disk
# by ordering, RAW state alone, or a user-provided disk number.
function Get-QtGuestDisk {
    $attached = Get-VHD -Path $vhdPath
    if (-not $attached.Attached -or $attached.Path -ne $vhdPath -or $attached.Size -ne $size -or
        $attached.VhdType -ne 'Dynamic' -or $null -eq $attached.DiskNumber -or
        $attached.DiskNumber -le 0 -or $priorDisks -contains $attached.DiskNumber) {
        throw 'The VHDX does not map to an exclusive new disk.'
    }
    $disk = Get-Disk -Number $attached.DiskNumber
    if ($disk.IsSystem -or $disk.IsBoot -or $disk.IsReadOnly -or $disk.IsOffline -or
        $disk.Size -ne $size -or $disk.Number -ne $guestNumber -or $disk.Path -ne $guestDevicePath) {
        throw 'Unsafe or changed guest disk identity.'
    }
    return $disk
}
function New-QtGuestVolume([string]$Gpt, [string]$FileSystem, [string]$Label, [long]$Bytes) {
    $disk = Get-QtGuestDisk
    $argsForPartition = @{InputObject=$disk; GptType=$Gpt}
    if ($Bytes -gt 0) { $argsForPartition.Size = $Bytes } else { $argsForPartition.UseMaximumSize = $true }
    $part = New-Partition @argsForPartition
    if ($part.DiskNumber -ne $guestNumber -or [guid]$part.GptType -ne [guid]$Gpt) {
        throw 'Unexpected partition on the new VHDX.'
    }
    $null = Get-QtGuestDisk
    $null = Format-Volume -Partition $part -FileSystem $FileSystem -NewFileSystemLabel $Label -Confirm:$false -Force
    $live = Get-Partition -DiskNumber $guestNumber -PartitionNumber $part.PartitionNumber
    if ([int]$live.DriveLetter -eq 0) {
        $used = @([IO.DriveInfo]::GetDrives() | ForEach-Object { $_.Name.Substring(0,1) })
        $letter = 90..70 | ForEach-Object { [string][char]$_ } | Where-Object { $used -notcontains $_ } | Select-Object -First 1
        if (-not $letter) { throw 'No drive letter available for the guest volume.' }
        $null = Add-PartitionAccessPath -InputObject $live -AccessPath ($letter + ':\')
        $live = Get-Partition -DiskNumber $guestNumber -PartitionNumber $part.PartitionNumber
    }
    return $live
}
function Get-QtGuestVolumePath($Partition) {
    $null = Get-QtGuestDisk
    $letter = [string]$Partition.DriveLetter
    if ($letter -notmatch '^[D-Z]$') { throw 'Invalid temporary drive letter.' }
    $current = Get-Partition -DriveLetter $letter
    if ($current.DiskNumber -ne $guestNumber -or $current.PartitionNumber -ne $Partition.PartitionNumber -or
        $current.Guid -ne $Partition.Guid -or $current.IsBoot -or $current.IsSystem) {
        throw 'The guest volume mapping has changed.'
    }
    return ($letter + ':\')
}
function Write-QtAnswerFile([string]$WindowsDir) {
    # Windows SIM's hidden-value format is reversible. The only copy on disk
    # is inside this disposable guest, never in the source tree or a host file.
    $field = if ($client) { 'Password' } else { 'AdministratorPassword' }
    $suffix = [Text.Encoding]::Unicode.GetBytes($field)
    $count = 2 * $AdministratorPassword.Length
    $buffer = [byte[]]::new($count + $suffix.Length)
    $ptr = [Runtime.InteropServices.Marshal]::SecureStringToGlobalAllocUnicode($AdministratorPassword)
    try {
        [Runtime.InteropServices.Marshal]::Copy($ptr, $buffer, 0, $count)
        $suffix.CopyTo($buffer, $count)
        $encoded = [Convert]::ToBase64String($buffer)
    } finally {
        [Runtime.InteropServices.Marshal]::ZeroFreeGlobalAllocUnicode($ptr)
        [Array]::Clear($buffer, 0, $buffer.Length)
    }
    # Complete the first desktop initialization only on disposable clients.
    # LogonCount=1 alone can allow a second sign-in. Reset it at first logon
    # and independently disable automatic sign-in before arming the test.
    $desktopSetup = ''
    $account = "<AdministratorPassword><Value>$encoded</Value><PlainText>false</PlainText></AdministratorPassword>"
    $hideLocal = '<HideLocalAccountScreen>true</HideLocalAccountScreen>'
    if ($client) {
        $hideLocal = ''
        $desktopSetup = @"
      <AutoLogon>
        <Password><Value>$encoded</Value><PlainText>false</PlainText></Password>
        <Enabled>true</Enabled>
        <LogonCount>1</LogonCount>
        <Username>$username</Username>
      </AutoLogon>
      <FirstLogonCommands>
        <SynchronousCommand wcm:action="add">
          <Order>1</Order>
          <CommandLine>reg.exe add "HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon" /v AutoLogonCount /t REG_DWORD /d 0 /f</CommandLine>
        </SynchronousCommand>
      </FirstLogonCommands>
"@
        $account = @"
        <LocalAccounts>
          <LocalAccount wcm:action="add">
            <Name>$username</Name>
            <Group>Administrators</Group>
            <Password><Value>$encoded</Value><PlainText>false</PlainText></Password>
          </LocalAccount>
        </LocalAccounts>
"@
    }
    $answer = @"
<?xml version="1.0" encoding="utf-8"?>
<unattend xmlns="urn:schemas-microsoft-com:unattend" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State">
  <settings pass="specialize">
    <component name="Microsoft-Windows-Shell-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <ComputerName>$guestName</ComputerName>
      <TimeZone>UTC</TimeZone>
    </component>
  </settings>
  <settings pass="oobeSystem">
    <component name="Microsoft-Windows-International-Core" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <InputLocale>0409:00000409</InputLocale>
      <SystemLocale>en-US</SystemLocale>
      <UILanguage>en-US</UILanguage>
      <UserLocale>en-US</UserLocale>
    </component>
    <component name="Microsoft-Windows-Shell-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS">
      <OOBE>
        <HideEULAPage>true</HideEULAPage>
        $hideLocal
        <HideOnlineAccountScreens>true</HideOnlineAccountScreens>
        <HideWirelessSetupInOOBE>true</HideWirelessSetupInOOBE>
        <ProtectYourPC>3</ProtectYourPC>
      </OOBE>
      <UserAccounts>
        $account
      </UserAccounts>
      $desktopSetup
    </component>
  </settings>
</unattend>
"@
    $panther = Join-Path $WindowsDir 'Panther'
    $null = [IO.Directory]::CreateDirectory($panther)
    [IO.File]::WriteAllText((Join-Path $panther 'unattend.xml'), $answer, [Text.UTF8Encoding]::new($false))
}

try {
    $media = Mount-DiskImage -ImagePath $iso.FullName -StorageType ISO -Access ReadOnly -PassThru
    $mountedIso = $true
    $dvd = @($media | Get-Volume)
    if ($dvd.Count -ne 1 -or [string]$dvd[0].DriveLetter -notmatch '^[D-Z]$') { throw 'No unique setup DVD.' }
    $wim = [string]$dvd[0].DriveLetter + ':\sources\install.wim'
    $info = Get-WindowsImage -ImagePath $wim -Index $ImageIndex
    Write-Host "Image $($info.ImageName), $($info.EditionId), $($info.Version)"
    if ($client) {
        # WIMs can report the servicing baseline. Check the running build
        # independently before registration and after the restart.
        $family = if ($Target -eq 'Windows10') { 'Windows 10' } else { 'Windows 11' }
        if ($info.EditionId -ne 'EnterpriseEval' -or $info.ImageName -notlike "$family*") {
            throw "Expected $family Enterprise Evaluation"
        }
    } elseif ($info.EditionId -ne 'ServerStandardEval' -or $info.ImageName -notmatch '2022' -or
        [version]$info.Version -lt [version]'10.0.20348.0' -or ([version]$info.Version).Build -ne 20348) {
        throw 'Expected a Windows Server 2022 Standard Evaluation install.wim.'
    }
    Write-Host "Applying $($info.ImageName) to a disposable $($size / 1GB) GiB boot disk."
    $priorDisks = @(Get-Disk | ForEach-Object { $_.Number })
    $null = New-VHD -Path $vhdPath -SizeBytes $size -Dynamic
    $newVhd = Mount-VHD -Path $vhdPath -Passthru -NoDriveLetter
    $mountedVhd = $true
    $disk = $newVhd | Get-Disk
    if (@($disk).Count -ne 1 -or $disk.PartitionStyle -ne 'RAW' -or $disk.NumberOfPartitions -ne 0 -or
        -not $disk.Path) { throw 'Expected a single blank VHDX.' }
    $guestNumber = $disk.Number
    $guestDevicePath = $disk.Path
    Write-Host 'Partitioning the newly attached guest VHDX.'
    $null = Initialize-Disk -InputObject (Get-QtGuestDisk) -PartitionStyle GPT
    $efi = New-QtGuestVolume '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}' FAT32 'SYSTEM' 512MB
    $msrType = '{e3c9e316-0b5c-4db8-817d-f92df00215ae}'
    $msr = @(Get-Partition -DiskNumber $guestNumber | Where-Object { [guid]$_.GptType -eq [guid]$msrType })
    if (-not $msr.Count) {
        $null = New-Partition -InputObject (Get-QtGuestDisk) -GptType $msrType -Size 16MB
    }
    $windows = New-QtGuestVolume '{ebd0a0a2-b9e5-4433-87c0-68b6b72699c7}' NTFS 'Windows' 0
    $apply = Get-QtGuestVolumePath $windows
    $null = Get-QtGuestVolumePath $efi
    Write-Host 'Applying the verified evaluation image.'
    $options = @()
    if ($client -and $volume.AvailableFreeSpace -lt 40GB) { $options += '/Compact' }
    & $dism /English /Quiet /Apply-Image "/ImageFile:$wim" "/Index:$ImageIndex" "/ApplyDir:$apply" /CheckIntegrity @options | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "DISM image application failed ($LASTEXITCODE)." }
    $windowsDir = Join-Path (Get-QtGuestVolumePath $windows) 'Windows'
    $esp = Get-QtGuestVolumePath $efi
    # Newer host BCDBoot can select EFI_EX and report success even when
    # that directory is absent in the older evaluation media. Populate the
    # verified guest's EFI paths explicitly, including the UEFI fallback path.
    $bootDir = Join-Path $esp 'EFI\Microsoft\Boot'
    foreach ($path in 'EFI\Microsoft\Boot','EFI\Microsoft\Recovery','EFI\Boot') {
        $null = [IO.Directory]::CreateDirectory((Join-Path $esp $path))
    }
    foreach ($relative in 'System32\config\BCD-Template','Boot\EFI\bootmgfw.efi','System32\winload.efi') {
        if (-not [IO.File]::Exists((Join-Path $windowsDir $relative))) { throw "Incomplete guest image. Missing $relative" }
    }
    foreach ($sub in 'EFI','Fonts','Resources') {
        $src = Join-Path $windowsDir "Boot\$sub"
        $dest = if ($sub -eq 'EFI') { $bootDir } else { Join-Path $bootDir $sub }
        if (Test-Path -LiteralPath $src) {
            & (Join-Path $sys 'robocopy.exe') $src $dest /E /COPY:DAT /R:1 /W:1 /XJ /NP /NFL /NDL /NJH /NJS | Out-Host
            if ($LASTEXITCODE -ge 8) { throw "Guest boot file copy failed ($LASTEXITCODE)." }
        }
    }
    # Explicit /s keeps the runner's system partition and NVRAM untouched.
    Write-Host "Preparing the verified guest UEFI partition $esp for $windowsDir"
    & $bcdboot $windowsDir /s ($esp.Substring(0,2)) /f UEFI /c | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Creating the guest BCD failed ($LASTEXITCODE)" }
    $esp = Get-QtGuestVolumePath $efi
    $source = Join-Path $windowsDir 'Boot\EFI\bootmgfw.efi'
    # Accept the legacy and Windows UEFI CA 2023 boot managers only from
    # this verified image. BCDBoot may select the newer one on recent hosts.
    $digests = @((Get-FileHash -LiteralPath $source).Hash)
    $ex = Join-Path $windowsDir 'Boot\EFI_EX\bootmgfw_EX.efi'
    if ([IO.File]::Exists($ex)) { $digests += (Get-FileHash -LiteralPath $ex).Hash }
    foreach ($file in 'EFI\Microsoft\Boot\bootmgfw.efi','EFI\Boot\bootx64.efi') {
        $path = Join-Path $esp $file
        if (-not [IO.File]::Exists($path)) { [IO.File]::Copy($source, $path) }
        if ((Get-FileHash -LiteralPath $path).Hash -notin $digests) { throw "Unexpected guest boot file $file" }
        $source = $path
    }
    if (-not [IO.File]::Exists((Join-Path $bootDir 'BCD'))) { throw 'Missing guest UEFI store' }
    Write-Host 'Copying the isolated tools, cached TeX resources and signed test program.'
    $destination = Join-Path (Get-QtGuestVolumePath $windows) 'Program Files\QTBootTools'
    if ($Payload -ne 'C:\Program Files\QTBootTools' -or (Test-Path -LiteralPath $destination)) {
        throw 'Unexpected payload directory'
    }
    & (Join-Path $sys 'robocopy.exe') $Payload $destination /E /COPY:DAT /DCOPY:DAT /R:1 /W:1 /XJ /NP /NFL /NDL | Out-Host
    if ($LASTEXITCODE -ge 8) { throw "Copying the guest payload failed ($LASTEXITCODE)." }
    Write-QtAnswerFile (Join-Path (Get-QtGuestVolumePath $windows) 'Windows')
} finally {
    try {
        if ($mountedVhd) { Dismount-VHD -Path $vhdPath -ErrorAction Stop }
    } finally {
        if ($mountedIso) { Dismount-DiskImage -ImagePath $iso.FullName -ErrorAction Stop | Out-Null }
    }
}
[pscustomobject]@{
    VhdPath=$vhdPath; Root=$Root; ImageIndex=$ImageIndex; ComputerName=$guestName
    Username=$username
}
