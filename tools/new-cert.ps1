# Makes the self-signed "Segue" code signing certificate and trusts it for this user only.
# Windows asks before it adds a trusted root; that question is for the person at the PC to answer.
# The private key cannot be exported. Writes the public part to installer\segue.cer.
$ErrorActionPreference = 'Stop'
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Subject -eq 'CN=Segue' -and $_.NotAfter -gt (Get-Date).AddMonths(1) } | Select-Object -First 1
if (-not $cert) {
  $cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=Segue' -FriendlyName 'Segue code signing' -CertStoreLocation Cert:\CurrentUser\My `
    -KeyAlgorithm RSA -KeyLength 3072 -HashAlgorithm SHA256 -KeyExportPolicy NonExportable -NotAfter (Get-Date).AddYears(5)
}
"certificate: $($cert.Thumbprint), until $($cert.NotAfter)"
$file = "$PSScriptRoot\..\installer\segue.cer"
Export-Certificate -Cert $cert -FilePath $file | Out-Null
foreach ($store in 'Root', 'TrustedPublisher') {
  if (-not (Test-Path "Cert:\CurrentUser\$store\$($cert.Thumbprint)")) { Import-Certificate -FilePath $file -CertStoreLocation "Cert:\CurrentUser\$store" | Out-Null }
  "trusted in ${store}: $(Test-Path "Cert:\CurrentUser\$store\$($cert.Thumbprint)")"
}
'CERT DONE'
