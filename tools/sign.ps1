# Signs one file with the certificate named by WINDOWS_CERT_THUMBPRINT.
param([Parameter(Mandatory)][string]$File)
$ErrorActionPreference = 'Stop'
$cert = Get-Item "Cert:\CurrentUser\My\$env:WINDOWS_CERT_THUMBPRINT"
$s = $null
foreach ($server in 'http://timestamp.digicert.com', 'http://timestamp.sectigo.com', $null) {
  $a = @{ FilePath = $File; Certificate = $cert; HashAlgorithm = 'SHA256' }
  if ($server) { $a.TimestampServer = $server }
  try { $s = Set-AuthenticodeSignature @a } catch { continue }
  if ($s.SignerCertificate) { break }
}
if (-not $s -or -not $s.SignerCertificate) { throw "cannot sign $File" }
if (-not $s.TimeStamperCertificate) { Write-Warning "$File has no time stamp: the signature ends with the certificate" }
