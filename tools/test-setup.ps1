# Checks what the installer and the uninstaller do for the buttons in Segue's settings: updating, a failed update,
# uninstalling with and without the settings, and stopping when the wallpapers cannot be given back.
#   powershell -File tools\test-setup.ps1
# Safe to run while Segue is installed: it installs a stand-in under the name SegueTest and works on a hidden desktop,
# so no window shows and nothing takes the focus. About half a minute. test-install.ps1 is the one with the real program.
# Deletes no folders itself: out\setup-test and an empty %LOCALAPPDATA%\SegueTest stay.
param([string]$MakeNsis)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $MakeNsis) {
  $MakeNsis = @("${env:ProgramFiles(x86)}\NSIS\makensis.exe") + (Get-ChildItem "$env:LOCALAPPDATA\tauri\NSIS*\makensis.exe" -ErrorAction SilentlyContinue | ForEach-Object FullName) | Where-Object { Test-Path $_ } | Select-Object -First 1
}
$tmp = "$root\out\setup-test"; New-Item -ItemType Directory -Force $tmp | Out-Null
$dir = "$env:LOCALAPPDATA\Programs\SegueTest"; $data = "$env:LOCALAPPDATA\SegueTest"; $log = "$tmp\calls.txt"
$arp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SegueTest'
$link = "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\SegueTest.lnk"
$bad = 0; $clock = [Diagnostics.Stopwatch]::StartNew()
function Check($what, $ok) { if ($ok) { 'ok   {0,5:N1} s  {1}' -f $clock.Elapsed.TotalSeconds, $what } else { $script:bad++; "FAIL  $what" } }
function Until([scriptblock]$f, $seconds = 15) { $e = (Get-Date).AddSeconds($seconds); while (-not (& $f)) { if ((Get-Date) -gt $e) { return $false }; Start-Sleep -Milliseconds 100 }; $true }
function Calls { (Get-Content $log -ErrorAction SilentlyContinue) -join ' | ' }
function Fresh { [IO.File]::WriteAllText($log, '') }
function Files { @(Get-ChildItem $data -File -Recurse -ErrorAction SilentlyContinue | ForEach-Object Name | Sort-Object) -join ' ' }

# Writes down how it was called. What --give-back answers comes from outside.
Add-Type -OutputAssembly "$tmp\stub.exe" -OutputType WindowsApplication -TypeDefinition @'
using System; using System.IO;
static class P { static int Main(string[] a) {
  for (int i = 0; i < 50; i++) try { File.AppendAllText(Environment.GetEnvironmentVariable("STUB_LOG"), "[" + string.Join(" ", a) + "]\n"); break; } catch (IOException) { System.Threading.Thread.Sleep(20); }
  return a.Length > 0 && a[0] == "--give-back" ? int.Parse(Environment.GetEnvironmentVariable("STUB_GIVE") ?? "0") : 0;
} }
'@
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Threading;
public static class Hidden {
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct SI { public int cb; public string r, desktop, title; public int x, y, w, h, cx, cy, fill, flags; public short show, n; public IntPtr r2, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr p, t; public int pid, tid; }
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct WC { public uint style; public Proc proc; public int a, b; public IntPtr inst, icon, cur, back; public string menu, name; }
  delegate IntPtr Proc(IntPtr h, uint m, IntPtr w, IntPtr l);
  delegate bool Each(IntPtr h, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr CreateDesktopW(string n, IntPtr d, IntPtr m, int f, uint a, IntPtr s);
  [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr d);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d, Each f, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern ushort RegisterClassW(ref WC c);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr CreateWindowExW(int e, string c, string t, int s, int x, int y, int w, int h, IntPtr p, IntPtr m, IntPtr i, IntPtr l);
  [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
  [DllImport("user32.dll")] static extern IntPtr DefWindowProcW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] static extern int PeekMessageW(IntPtr msg, IntPtr h, uint a, uint b, uint r);
  [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(IntPtr msg);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool CreateProcessW(string a, StringBuilder c, IntPtr p, IntPtr t, bool i, int f, IntPtr e, string d, ref SI s, out PI o);
  [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr h, uint ms);
  [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr h, out int c);
  static readonly string name = "SegueSetupTest" + System.Diagnostics.Process.GetCurrentProcess().Id;
  static readonly IntPtr desk = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
  static readonly Proc proc = DefWindowProcW;
  static volatile bool running;
  /// Starts a program there. With wait > 0 its exit code comes back, -1 if it is still running then.
  public static int Run(string cmd, string dir, int wait) {
    var s = new SI { desktop = name }; s.cb = Marshal.SizeOf(typeof(SI)); PI p;
    if (desk == IntPtr.Zero || !CreateProcessW(null, new StringBuilder(cmd), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, dir, ref s, out p)) throw new System.ComponentModel.Win32Exception();
    int c = -1; if (WaitForSingleObject(p.p, (uint)wait) == 0) GetExitCodeProcess(p.p, out c); return c;
  }
  /// Presses this button of the message box with this text in it. False if there is none.
  public static bool Press(string text, int id) {
    bool hit = false;
    EnumDesktopWindows(desk, (h, l) => {
      var c = new StringBuilder(99); GetClassNameW(h, c, 99);
      if (c.ToString() != "#32770" || !IsWindowVisible(h)) return true;
      var t = new StringBuilder(999); GetWindowTextW(GetDlgItem(h, 0xFFFF), t, 999);
      if (t.ToString().Contains(text)) { hit = true; PostMessageW(h, 0x111, (IntPtr)id, IntPtr.Zero); }
      return true;
    }, IntPtr.Zero);
    return hit;
  }
  /// A window like the one of the tray program, until Stop.
  public static void Tray() {
    running = true; var up = new ManualResetEvent(false);
    new Thread(() => {
      SetThreadDesktop(desk);
      var c = new WC { proc = proc, name = "SegueTestMain" }; RegisterClassW(ref c);
      var h = CreateWindowExW(0, "SegueTestMain", "", 0, 0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
      up.Set(); var m = Marshal.AllocHGlobal(64);
      while (running) { while (PeekMessageW(m, IntPtr.Zero, 0, 0, 1) != 0) DispatchMessageW(m); Thread.Sleep(10); }
      DestroyWindow(h);
    }) { IsBackground = true }.Start();
    up.WaitOne();
  }
  public static void Stop() { running = false; Thread.Sleep(100); }
}
'@
function Fill { New-Item -ItemType Directory -Force $data | Out-Null; 'settings.txt', 'presets.txt', 'segue.log', 'update.txt', 'Segue-9.9.9-Setup.exe' | ForEach-Object { Set-Content "$data\$_" 'x' } }
function Remove-InApp($how) { [void][Hidden]::Run("`"$dir\uninstall.exe`" /INAPP $how", $env:TEMP, 0) }

if ((Test-Path $dir) -or (Files) -or (Test-Path $arp)) { throw "something called SegueTest is already here: look at $dir and $data" }
$env:STUB_LOG = $log; $env:STUB_GIVE = '0'; Fresh
& $MakeNsis /V2 /DVERSION=9.9.9 /DAPP=SegueTest "/DEXE=$tmp\stub.exe" "/DOUT=$tmp\setup.exe" "$root\installer\segue.nsi"
if ($LASTEXITCODE) { throw 'makensis failed' }
$setup = "`"$tmp\setup.exe`" /S"
$tray = '*[[]]*'; $about = '*[[]--settings about]*'

Check 'installs' (([Hidden]::Run($setup, $tmp, 20000)) -eq 0 -and (Test-Path "$dir\segue.exe") -and (Test-Path $arp))
Check 'with the model and its license' (((Get-FileHash "$dir\u2netp.onnx").Hash -eq (Get-FileHash "$root\assets\model\u2netp.onnx").Hash) -and (Test-Path "$dir\u2netp-license.txt"))
Start-Sleep -Milliseconds 300
Check "an ordinary silent install starts nothing: $(Calls)" ((Calls) -eq '[--stop]')

Fresh; [Hidden]::Tray()
Check 'updates' (([Hidden]::Run("$setup /UPDATE", $tmp, 20000)) -eq 0)
Check 'then Segue and its settings come back' (Until { (Calls) -like $tray -and (Calls) -like $about })
Check "after closing the old one: $(Calls)" ((Calls) -like '[[]--stop]*')

Fresh; $lock = [IO.File]::Open("$dir\segue.exe", 'Open', 'Read', 'Read')
try { $code = [Hidden]::Run("$setup /UPDATE", $tmp, 30000) } finally { $lock.Close() }
Check "a program that cannot be replaced is an error: $code" ($code -eq 3)
Check "and the old one comes back: $(Calls)" (Until { (Calls) -like $tray -and (Calls) -like $about })
[Hidden]::Stop(); Fresh
[void][Hidden]::Run("$setup /UPDATE", $tmp, 20000)
Check 'what was not running stays that way' ((Until { (Calls) -like $about }) -and (Calls) -notlike $tray)

Fill; Fresh; $env:STUB_GIVE = '1'; Remove-InApp '/PURGE'
Check 'wallpapers that cannot be given back stop it' (Until { [Hidden]::Press('could not be put back', 7) })
Check 'and Segue comes back' (Until { (Calls) -like $about })
Start-Sleep -Milliseconds 500
Check 'with everything still there' ((Test-Path "$dir\segue.exe") -and (Test-Path $arp) -and (Test-Path "$data\settings.txt"))

Fresh; $env:STUB_GIVE = '0'; Remove-InApp '/KEEP'
Check 'uninstalls without asking again' (Until { [Hidden]::Press('Segue is uninstalled', 1) })
Check "gives the wallpapers back: $(Calls)" ((Calls) -like '*[[]--give-back]*')
Check 'program, entry and shortcut are gone' ((Until { -not (Test-Path $dir) }) -and -not (Test-Path $arp) -and -not (Test-Path $link))
Check "settings stay, the rest is gone: $(Files)" ((Files) -eq 'presets.txt settings.txt')

[void][Hidden]::Run($setup, $tmp, 20000); Fill; Remove-InApp '/PURGE'
Check 'uninstalls with the settings' (Until { [Hidden]::Press('Segue is uninstalled', 1) })
Check 'nothing is left' ((Until { -not (Test-Path $dir) }) -and -not (Files) -and -not (Test-Path $arp))
if ($bad) { "$bad FAILED" } else { 'ALL PASSED' }
exit $bad
