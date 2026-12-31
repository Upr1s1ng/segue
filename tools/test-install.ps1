# Installs, updates and uninstalls for real, and checks that the user's own pictures come back. About a minute.
#   powershell -File tools\test-install.ps1 -Setup dist\Segue-0.1.1-Setup.exe
# Changes the lock screen and the wallpaper for a few seconds. Run it from an ordinary terminal: inside a packaged
# app, Windows redirects AppData and the registry. Copies of both originals go to -Keep first.
param([Parameter(Mandatory)][string]$Setup, [string]$Keep, [string]$Report)
$ErrorActionPreference = 'Stop'
if (-not $Keep) { $Keep = "$PSScriptRoot\..\backup\install-test" } # empty while parameters are read
$Setup = (Resolve-Path $Setup).Path
if ($Report) { Start-Transcript $Report -Force | Out-Null }
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.System.UserProfile.LockScreen, Windows.System.UserProfile, ContentType = WindowsRuntime]
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class W {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern bool SystemParametersInfoW(uint a, uint n, StringBuilder s, uint f);
}
'@
$dir = "$env:LOCALAPPDATA\Programs\Segue"; $data = "$env:LOCALAPPDATA\Segue"; $exe = "$dir\segue.exe"
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; $arp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Segue'
$link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Segue.lnk"
$bad = 0
function Check($what, $ok) { if ($ok) { "ok    $what" } else { $script:bad++; "FAIL  $what" } }
function Until($what, $seconds, [scriptblock]$f) { $e = (Get-Date).AddSeconds($seconds); while (-not (& $f)) { if ((Get-Date) -gt $e) { return Check $what $false }; Start-Sleep -Milliseconds 150 }; Check $what $true }
function LockSource { [Windows.System.UserProfile.LockScreen]::OriginalImageFile.AbsoluteUri }
function LockBytes { $s = [System.IO.WindowsRuntimeStreamExtensions]::AsStreamForRead([Windows.System.UserProfile.LockScreen]::GetImageStream()); $m = New-Object IO.MemoryStream; $s.CopyTo($m); $s.Dispose(); , $m.ToArray() }
function LockHash { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash((LockBytes))) }
function Wall { $b = New-Object Text.StringBuilder 520; [void][W]::SystemParametersInfoW(0x73, 520, $b, 0); $b.ToString() }
function RunValue { (Get-ItemProperty $run -Name Segue -ErrorAction SilentlyContinue).Segue }
function Main { [W]::FindWindowW('SegueMain', [NullString]::Value) }
function Uninstall { Start-Process "$dir\uninstall.exe" '/S', '/PURGE'; Until 'uninstaller finished' 30 { -not (Test-Path $arp) -and -not (Test-Path $dir) } }
function Clean($name) {
  Check "${name}: lock screen source is the original" ((LockSource) -eq $lock0)
  Check "${name}: lock screen picture identical" ((LockHash) -eq $hash0)
  Check "${name}: wallpaper is the original" ((Wall) -eq $wall0)
  Check "${name}: nothing running" (-not (Get-Process segue -ErrorAction SilentlyContinue))
  Check "${name}: program, data, shortcut, autostart gone" (-not ((Test-Path $dir) -or (Test-Path $data) -or (Test-Path $link) -or (RunValue)))
}

if ((Test-Path $dir) -or (Test-Path "$data\settings.txt") -or (Main) -ne 0) { throw 'Segue is installed or running here; this test would remove it' }
$lock0 = LockSource; $hash0 = LockHash; $wall0 = Wall
if ("$lock0 $wall0" -match 'segue') { throw "not the user's own pictures: $lock0, $wall0" }
New-Item -ItemType Directory -Force $Keep | Out-Null
[IO.File]::WriteAllBytes("$Keep\lock.img", (LockBytes)); "$lock0`r`n$wall0" | Set-Content "$Keep\sources.txt"
$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole('Administrators')
"before: $lock0"; "        $wall0"; "elevated: $admin"

'--- round 1: install, use, quit, uninstall'
$p = Start-Process $Setup '/S' -PassThru -Wait
Check "installer exit code $($p.ExitCode)" ($p.ExitCode -eq 0)
Check 'program, model, uninstaller and shortcut there' ((Test-Path $exe) -and (Test-Path "$dir\u2netp.onnx") -and (Test-Path "$dir\uninstall.exe") -and (Test-Path $link))
Check 'both signed' (@(Get-AuthenticodeSignature $exe, "$dir\uninstall.exe" | ? { $_.SignerCertificate -and $_.Status -notin 'NotSigned', 'HashMismatch' }).Count -eq 2)
Check 'listed in Installed apps' ((Get-ItemProperty $arp).DisplayName -eq 'Segue')
Check 'no autostart unless asked for' (-not (RunValue))
Start-Process $exe
Until 'lock screen shows a Segue frame' 20 { (LockSource) -like '*segue-lock.png' }
Start-Sleep 2
$g = 0; (Get-Counter "\GPU Process Memory(pid_$((Get-Process segue | sort StartTime | select -First 1).Id)_*)\Total Committed").CounterSamples | % { $g += $_.CookedValue }
"      GPU memory after a real export: {0:N1} MB" -f ($g / 1MB)
Start-Process $exe '--quit' -Wait
Until 'quit' 10 { -not (Get-Process segue -ErrorAction SilentlyContinue) }
Uninstall
Clean 'round 1'

'--- round 2: update over a running Segue, still wallpaper up, uninstall while it runs'
Start-Process $Setup '/S' -Wait
$env:SEGUE_TEST = '1'; Start-Process $exe; Remove-Item env:SEGUE_TEST
Until 'started' 10 { (Main) -ne 0 }
$old = (Get-Process segue).Id
$p = Start-Process $Setup '/S', '/AUTOSTART' -PassThru -Wait
Check "update over a running Segue, exit code $($p.ExitCode)" ($p.ExitCode -eq 0 -and -not (Get-Process -Id $old -ErrorAction SilentlyContinue))
Check 'autostart entry' ((RunValue) -eq "`"$exe`"")
Start-Process $Setup '/S' -Wait
Check 'a later update keeps autostart' ((RunValue) -eq "`"$exe`"")
$env:SEGUE_TEST = '1'; Start-Process $exe; Remove-Item env:SEGUE_TEST
Until 'lock screen shows a Segue frame' 20 { (LockSource) -like '*segue-lock.png' }
[void][W]::PostMessageW((Main), 0x8002, 12, 0)
Until 'still wallpaper up' 15 { (Wall) -like '*segue-still-*' }
$env:SEGUE_TEST = '1'; Start-Process $exe '--settings'; Remove-Item env:SEGUE_TEST; Start-Sleep 2 # off-screen, without taking focus
Uninstall
Clean 'round 2'
if ($bad) { "$bad FAILED" } else { 'ALL PASSED' }
if ($Report) { Stop-Transcript | Out-Null }
exit $bad
