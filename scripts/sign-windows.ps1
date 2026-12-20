#Requires -Version 7.2
# Maintainer path for a CA-issued RSA code-signing certificate in CurrentUser\My.
# The private key may reside on a hardware token exposed by its Windows provider.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$InputExe,
    [Parameter(Mandatory)][string]$OutputExe,
    [Parameter(Mandatory)][ValidatePattern('^[a-fA-F0-9]{40}$')][string]$Thumbprint,
    [Parameter(Mandatory)][string]$SignTool,
    [Parameter(Mandatory)][string]$Verifier,
    [string]$TimestampUrl = 'http://timestamp.digicert.com'
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Use this signing path on Windows.' }
$certificate = Get-Item -LiteralPath "Cert:\CurrentUser\My\$Thumbprint"
if (-not $certificate.HasPrivateKey -or $certificate.Issuer -eq $certificate.Subject) {
    throw 'Select a CA-issued certificate with access to its signing key.'
}
if ($certificate.NotAfter -lt (Get-Date) -or $certificate.NotBefore -gt (Get-Date)) {
    throw 'The selected certificate is outside its validity period.'
}
$source = (Resolve-Path -LiteralPath $InputExe).Path
$tool = (Resolve-Path -LiteralPath $SignTool).Path
$check = (Resolve-Path -LiteralPath $Verifier).Path
$dest = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputExe)
$intermediate = Join-Path (Split-Path -Parent $dest) ("lumathesis-" + [guid]::NewGuid() + ".exe")
if (Test-Path -LiteralPath $dest) { throw 'Choose a new output path.' }
[IO.File]::Copy($source, $intermediate, $false)
try {
    & $tool sign /s My /sha1 $Thumbprint /fd SHA256 /tr $TimestampUrl /td SHA256 /d LumaThesis $intermediate
    if ($LASTEXITCODE -ne 0) { throw 'SignTool sign failed' }
    & $tool verify /pa /all /tw /v $intermediate
    if ($LASTEXITCODE -ne 0) { throw 'SignTool verification or timestamp check failed' }
    $actual = Get-AuthenticodeSignature -LiteralPath $intermediate
    if ($actual.Status -ne 'Valid' -or $actual.SignerCertificate.Thumbprint -ne $Thumbprint -or -not $actual.TimeStamperCertificate) {
        throw 'Windows failed the publisher or timestamp check.'
    }
    & $check plugin verify-authenticode $intermediate
    if ($LASTEXITCODE -ne 0) { throw 'Embed the approved public certificate in LumaThesis before release.' }
    [IO.File]::Move($intermediate, $dest, $false)
} finally {
    if ([IO.File]::Exists($intermediate)) { [IO.File]::Delete($intermediate) }
}
