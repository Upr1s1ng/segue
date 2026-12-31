# Plays N previews with one exe and reports memory, CPU and frame times.
#   powershell -File tools\soak.ps1 -Exe target\release\segue.exe [-Cycles 50] [-Out file.json]
# Uses its own data folder; never touches the lock screen. Quit Segue first. Any input ends a preview early.
param([Parameter(Mandatory)][string]$Exe, [int]$Cycles = 50, [string]$Out)
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path $Exe).Path
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class U {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string t);
  [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetGuiResources(IntPtr p, uint f);
}
'@
if ([U]::FindWindowW('SegueMain', [NullString]::Value) -ne 0) { throw 'quit the running Segue first' }
$dir = Join-Path ([IO.Path]::GetTempPath()) ("segue-soak-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory $dir | Out-Null
"lock=false`nmusic=false" | Set-Content "$dir\settings.txt" -Encoding ascii
$env:SEGUE_LOG_DIR = $dir; $env:SEGUE_TEST = '1'
$log = "$dir\segue.log"
$p = Start-Process $Exe -PassThru
$null = $p.Handle
function Cmd([int]$c) { [void][U]::PostMessageW([U]::FindWindowW('SegueMain', [NullString]::Value), 0x8001, $c, 0) }
function Gone { @([IO.File]::Open($log, 'Open', 'Read', 'ReadWrite') | % { $r = New-Object IO.StreamReader $_; $r.ReadToEnd() -split "`n" | ? { $_ -match 'overlay gone' }; $r.Dispose() }) }
function Snap($name) {
  $p.Refresh()
  $g = 0; try { (Get-Counter "\GPU Process Memory(pid_$($p.Id)_*)\Total Committed").CounterSamples | % { $g += $_.CookedValue } } catch {}
  [pscustomobject]@{ At = $name; PrivateMB = [math]::Round($p.PrivateMemorySize64 / 1MB, 2); GpuMB = [math]::Round($g / 1MB, 2); Handles = $p.HandleCount; Threads = $p.Threads.Count; Gdi = [U]::GetGuiResources($p.Handle, 0); User = [U]::GetGuiResources($p.Handle, 1); CpuMs = [math]::Round($p.TotalProcessorTime.TotalMilliseconds) }
}
try {
  Start-Sleep -Milliseconds 6000
  $snaps = @(Snap 'start')
  $cpu0 = $p.TotalProcessorTime.TotalMilliseconds
  for ($i = 1; $i -le $Cycles; $i++) {
    Cmd 1
    $end = (Get-Date).AddSeconds(5)
    while ((Gone).Count -lt $i) { if ((Get-Date) -gt $end) { throw "cycle ${i}: no end; $(Get-Content $log -Tail 3)" }; Start-Sleep -Milliseconds 60 }
  }
  $p.Refresh(); $cpu1 = $p.TotalProcessorTime.TotalMilliseconds
  Start-Sleep -Milliseconds 6000
  $snaps += Snap 'end'
  $p.Refresh(); $a = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 5; $p.Refresh(); $idle = $p.TotalProcessorTime.TotalMilliseconds - $a
  $runs = Gone | % { if ($_ -match 'gone at \+(\d+) ms, (\d+) frames, (\d+) over 25 ms, worst ([\d.]+)') { [pscustomobject]@{ Ms = [double]$Matches[1]; Frames = [int]$Matches[2]; Slow = [int]$Matches[3]; Worst = [double]$Matches[4] } } }
  $full = @($runs | ? Ms -ge 2200)
  $r = [ordered]@{
    Exe = $Exe; Cycles = $Cycles; CutShort = $runs.Count - $full.Count; Snaps = $snaps
    CpuMsPerCycle = [math]::Round(($cpu1 - $cpu0) / $Cycles, 1); IdleCpuMsIn5s = $idle
    AvgFrameMs = [math]::Round(($full | measure Ms -Sum).Sum / ($full | measure Frames -Sum).Sum, 2)
    LateFrames = ($full | measure Slow -Sum).Sum; Frames = ($full | measure Frames -Sum).Sum
    WorstMs = ($full | measure Worst -Maximum).Maximum; MedianWorstMs = @($full.Worst | sort)[[int]($full.Count / 2)]
  }
  $j = $r | ConvertTo-Json -Depth 4; $j; if ($Out) { $j | Set-Content $Out -Encoding utf8 }
} finally {
  Cmd 3
  if (-not $p.WaitForExit(5000)) {
    Write-Warning 'did not quit in 5 s, ending it'
    # The watchdog first: it takes a killed Segue for a crash and would start a new one.
    Get-CimInstance Win32_Process -Filter "ParentProcessId=$($p.Id)" | ? Name -eq (Split-Path $Exe -Leaf) | % { Stop-Process -Id $_.ProcessId -Force }
    $p.Kill()
  }
  # A Segue that got at the lock screen after all keeps the user's picture in here. Never delete that.
  if (Test-Path "$dir\lock-original.img") { Write-Warning "the lock screen was changed; the user's picture is in $dir" } else { Remove-Item -Recurse -Force $dir }
}
