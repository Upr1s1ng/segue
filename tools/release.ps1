# Builds and packs a release: dist\segue.exe, dist\Segue-<version>-Setup.exe and dist\SHA256SUMS.txt
#   powershell -File tools\release.ps1 -Thumbprint <code signing certificate in Cert:\CurrentUser\My>
#   powershell -File tools\release.ps1 -Unsigned
# The thumbprint can also come from WINDOWS_CERT_THUMBPRINT. Needs NSIS 3 (makensis.exe).
param([string]$Thumbprint = $env:WINDOWS_CERT_THUMBPRINT, [switch]$Unsigned, [string]$MakeNsis)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if ($Unsigned) { $Thumbprint = '' } elseif (-not $Thumbprint) { throw 'no certificate: pass -Thumbprint, set WINDOWS_CERT_THUMBPRINT, or use -Unsigned' }
$env:WINDOWS_CERT_THUMBPRINT = $Thumbprint
if (-not $MakeNsis) {
  $found = Get-Command makensis -ErrorAction SilentlyContinue
  $places = @(if ($found) { $found.Source }) + "${env:ProgramFiles(x86)}\NSIS\makensis.exe" + (Get-ChildItem "$env:LOCALAPPDATA\tauri\NSIS*\makensis.exe" -ErrorAction SilentlyContinue | ForEach-Object FullName)
  $MakeNsis = $places | Where-Object { Test-Path $_ } | Select-Object -First 1
  if (-not $MakeNsis) { throw 'NSIS 3 not found: install it from nsis.sourceforge.io or pass -MakeNsis' }
}
$version = ([regex]'(?m)^version = "([\d.]+)"').Match([IO.File]::ReadAllText("$root\Cargo.toml")).Groups[1].Value
$before = $env:CARGO_ENCODED_RUSTFLAGS
Push-Location $root
try {
  # Crash messages name source files. Without this they would carry the builder's home folder and user name.
  $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
  $flags = @("--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$root=segue")
  if ((rustc -vV) -match '^host: .*-msvc$') { $flags += '-Ctarget-feature=+crt-static' } # as in .cargo\config.toml, which this replaces
  $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
  cargo build --release; if ($LASTEXITCODE) { throw 'build failed' }
  New-Item -ItemType Directory -Force dist | Out-Null
  Copy-Item target\release\segue.exe dist\segue.exe -Force
  $text = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$root\dist\segue.exe"))
  if ($text.Contains($env:USERPROFILE)) { throw 'the home folder of this PC is inside segue.exe' }
  $out = "$root\dist\Segue-$version-Setup.exe"
  $nsis = @('/V2', "/DVERSION=$version", "/DEXE=$root\dist\segue.exe", "/DOUT=$out")
  if (-not $Unsigned) {
    & "$PSScriptRoot\sign.ps1" "$root\dist\segue.exe"
    $nsis += "/DSIGN=powershell -NoProfile -ExecutionPolicy Bypass -File $PSScriptRoot\sign.ps1"
  }
  & $MakeNsis @nsis installer\segue.nsi
  if ($LASTEXITCODE) { throw 'installer failed' }
  Get-Item $out, dist\segue.exe | ForEach-Object {
    if ($Unsigned) { return '{0}  {1:N0} bytes  not signed' -f $_.Name, $_.Length }
    $s = Get-AuthenticodeSignature $_.FullName
    if (-not $s.SignerCertificate -or $s.Status -in 'HashMismatch', 'NotSigned') { throw "$($_.Name): $($s.Status)" }
    '{0}  {1:N0} bytes  signature: {2}, {3}, time stamp: {4}' -f $_.Name, $_.Length, $s.Status, $s.SignerCertificate.Subject, [bool]$s.TimeStamperCertificate
  }
  $sums = Get-Item $out, dist\segue.exe | ForEach-Object { '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name }
  [IO.File]::WriteAllText("$root\dist\SHA256SUMS.txt", ($sums -join "`n") + "`n")
} finally { $env:CARGO_ENCODED_RUSTFLAGS = $before; Pop-Location }
