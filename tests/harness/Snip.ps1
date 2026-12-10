# Shared probes for the visible-desktop latency tests (clipboard-latency.ps1,
# repeat-activation.ps1). Both targets are observed the same way:
#   overlay  = a visible, uncloaked window covering the primary screen whose
#              process image path starts with the target's prefix (the time
#              it was first visible while still cloaked is kept as well)
#   clipboard = sequence number moved and an image format announced, then the
#              image bits actually read back (CF_DIB/CF_DIBV5/PNG), which
#              forces any delayed rendering
# Polling spins (no Sleep), so the timer resolution of the harness process
# does not quantise the results. Needs Windows PowerShell 5 (STA).
. "$PSScriptRoot\Input.ps1"
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic; using System.Diagnostics; using System.Threading;
public static class Probe {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out int v, int cb);
  [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint a, bool i, int pid);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr h, int f, StringBuilder s, ref int n);
  [DllImport("winmm.dll")] public static extern uint timeBeginPeriod(uint p);
  [DllImport("user32.dll")] static extern bool OpenClipboard(IntPtr h);
  [DllImport("user32.dll")] static extern bool CloseClipboard();
  [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint f);
  [DllImport("user32.dll")] static extern bool IsClipboardFormatAvailable(uint f);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern uint RegisterClipboardFormat(string s);
  [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr h);
  [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr h);
  public struct RECT { public int L, T, R, B; }

  static Dictionary<int, string> paths = new Dictionary<int, string>();
  public static void Forget() { paths.Clear(); }
  public static string PathOf(int pid) {
    string p; if (paths.TryGetValue(pid, out p)) return p;
    p = ""; var h = OpenProcess(0x1000, false, pid);
    if (h != IntPtr.Zero) { var sb = new StringBuilder(1024); int n = 1024; if (QueryFullProcessImageName(h, 0, sb, ref n)) p = sb.ToString(); CloseHandle(h); }
    paths[pid] = p; return p;
  }
  public static bool IsTarget(int pid, string prefix) { return PathOf(pid).StartsWith(prefix, StringComparison.OrdinalIgnoreCase); }

  // Visible, uncloaked, screen-covering windows of the target. lastCls/lastPid describe one of them.
  // lastCloaked: screen-covering target windows that are visible but DWM-cloaked (not on screen yet).
  public static string lastCls = ""; public static int lastPid = 0; public static int lastCloaked = 0;
  public static int CountOverlays(string prefix) {
    int c = 0, cl = 0; int sw = GetSystemMetrics(0), sh = GetSystemMetrics(1); string cls = ""; int wp = 0;
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      RECT r; if (!GetWindowRect(h, out r) || r.L > 0 || r.T > 0 || r.R - r.L < sw || r.B - r.T < sh) return true;
      int p; GetWindowThreadProcessId(h, out p);
      if (!IsTarget(p, prefix)) return true;
      int cloaked; if (DwmGetWindowAttribute(h, 14, out cloaked, 4) == 0 && cloaked != 0) { cl++; return true; }
      var sb = new StringBuilder(256); GetClassName(h, sb, 256); cls = sb.ToString(); wp = p; c++;
      return true; }, IntPtr.Zero);
    lastCls = cls; lastPid = wp; lastCloaked = cl; return c;
  }
  // ms until an uncloaked overlay is on screen; lastAnyMs = ms until the
  // window was visible at all, cloaked or not (the earlier harness's event).
  public static double lastAnyMs = -1;
  public static double WaitOverlay(string prefix, Stopwatch sw, int timeoutMs) {
    lastAnyMs = -1;
    while (sw.ElapsedMilliseconds < timeoutMs) {
      int c = CountOverlays(prefix); double t = sw.Elapsed.TotalMilliseconds;
      if (lastAnyMs < 0 && (c > 0 || lastCloaked > 0)) lastAnyMs = t;
      if (c > 0) return t;
      Thread.SpinWait(2000);
    }
    return -1;
  }
  public static double WaitNoOverlay(string prefix, Stopwatch sw, int timeoutMs) {
    while (sw.ElapsedMilliseconds < timeoutMs) { if (CountOverlays(prefix) == 0) return sw.Elapsed.TotalMilliseconds; Thread.SpinWait(2000); }
    return -1;
  }
  public static bool ForegroundIsTarget(string prefix) { int p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return IsTarget(p, prefix); }
  public static string ForegroundPath() { int p; GetWindowThreadProcessId(GetForegroundWindow(), out p); return PathOf(p); }

  // Reads the clipboard image bits; ms from sw when they were obtained, -1 on timeout.
  public static int lastW = -1, lastH = -1; public static string lastFmt = "";
  public static double ReadClip(Stopwatch sw, int timeoutMs) {
    lastW = -1; lastH = -1; lastFmt = "";
    uint png = RegisterClipboardFormat("PNG");
    while (sw.ElapsedMilliseconds < timeoutMs) {
      if (OpenClipboard(IntPtr.Zero)) {
        try {
          foreach (var f in new uint[] { 8, 17, png }) {
            if (!IsClipboardFormatAvailable(f)) continue;
            int w, h; if (Dims(f, png, out w, out h)) { lastW = w; lastH = h; lastFmt = Name(f, png); return sw.Elapsed.TotalMilliseconds; }
          }
        } finally { CloseClipboard(); }
      }
      Thread.SpinWait(200);
    }
    return -1;
  }
  static string Name(uint f, uint png) { return f == 8 ? "CF_DIB" : f == 17 ? "CF_DIBV5" : f == png ? "PNG" : f.ToString(); }
  static bool Dims(uint f, uint png, out int w, out int h) {
    w = -1; h = -1; var hd = GetClipboardData(f); if (hd == IntPtr.Zero) return false;
    var p = GlobalLock(hd); if (p == IntPtr.Zero) return false;
    try {
      if (f == png) { var b = new byte[24]; Marshal.Copy(p, b, 0, 24); w = (b[16] << 24) | (b[17] << 16) | (b[18] << 8) | b[19]; h = (b[20] << 24) | (b[21] << 16) | (b[22] << 8) | b[23]; }
      else { w = Marshal.ReadInt32(p, 4); h = Math.Abs(Marshal.ReadInt32(p, 8)); }
      return true;
    } finally { GlobalUnlock(hd); }
  }
  // Dimensions of every image format on the clipboard, e.g. "CF_DIB=600x400;PNG=600x400". Not timed.
  public static string AllDims() {
    uint png = RegisterClipboardFormat("PNG"); var parts = new List<string>();
    for (int i = 0; i < 50 && !OpenClipboard(IntPtr.Zero); i++) Thread.Sleep(10);
    try { foreach (var f in new uint[] { 8, 17, png }) { if (!IsClipboardFormatAvailable(f)) continue; int w, h; if (Dims(f, png, out w, out h)) parts.Add(Name(f, png) + "=" + w + "x" + h); } }
    finally { CloseClipboard(); }
    return string.Join(";", parts.ToArray());
  }
}
'@
[void][Probe]::timeBeginPeriod(1)

$script:OrigPfn = 'Microsoft.ScreenSketch_8wekyb3d8bbwe'
$script:OrigPrefix = 'C:\Program Files\WindowsApps\Microsoft.ScreenSketch_'

# Path prefix that identifies the target's processes. Ours: the exe of the
# running resident (or -Exe); the original: its package install folder.
function Get-TargetPrefix([string]$Target, [string]$Exe) {
  if ($Target -eq 'original') { return $script:OrigPrefix }
  if ($Exe) { return $Exe }
  $p = Get-CimInstance Win32_Process -Filter "Name='gravesnip.exe'" | Where-Object { $_.CommandLine -match '--background' } | Select-Object -First 1
  if (-not $p) { throw 'no gravesnip resident (--background) is running' }
  return $p.ExecutablePath
}
function Get-TargetProcs([string]$Prefix) {
  @(Get-Process | Where-Object { $_.Path -and $_.Path.StartsWith($Prefix, [StringComparison]::OrdinalIgnoreCase) })
}
function Start-Target([string]$Target) {
  if ($Target -eq 'ours') { Start-ScreenClip } else { Start-ScreenClip $script:OrigPfn }
}
# Esc only when the target owns the foreground window, so a stray key never
# lands in an unrelated app. Same rule for both targets.
function Send-EscToTarget([string]$Prefix) {
  [Probe]::Forget()
  if ([Probe]::ForegroundIsTarget($Prefix)) { [H]::Key(0x1B, $false); return $true }
  return $false
}
# Warms WinRT and the probes once per process without activating anything,
# so the first timed launch does not pay the harness start-up.
function Initialize-Probes([string]$Prefix) {
  $null = [Windows.System.LaunchQuerySupportType, Windows.System, ContentType = WindowsRuntime]
  $null = [Windows.System.Launcher]::QueryUriSupportAsync([Uri]'ms-screenclip:', [Windows.System.LaunchQuerySupportType]::Uri)
  $sw = [Diagnostics.Stopwatch]::StartNew()
  $null = [Probe]::CountOverlays($Prefix); $null = [Probe]::WaitOverlay($Prefix, $sw, 0); $null = [H]::ClipSeq()
  Start-Sleep -Milliseconds 300
}

# One capture: activation -> overlay, then a 600x400 drag, mouse-up ->
# clipboard. $R picks the drag origin (200 + 10*R, 200), so both targets can
# be given the same sequence.
function Invoke-SnipSample([string]$Target, [string]$Prefix, [int]$R, [string]$Kind = 'warm') {
  [Probe]::Forget()
  $rec = [ordered]@{ target = $Target; kind = $Kind; r = $R; at = (Get-Date).ToString('o'); status = '' }
  $pre = [Probe]::CountOverlays($Prefix)
  if ($pre -gt 0) { $null = Send-EscToTarget $Prefix; Start-Sleep -Milliseconds 500; [Probe]::Forget(); $pre = [Probe]::CountOverlays($Prefix) }
  $rec.overlays_before = $pre; $rec.cloaked_before = [Probe]::lastCloaked
  if ($pre -gt 0) { $rec.status = 'stale_overlay'; return $rec }
  $sw = [Diagnostics.Stopwatch]::StartNew()
  Start-Target $Target
  $rec.launch_call_ms = $sw.Elapsed.TotalMilliseconds
  $t = [Probe]::WaitOverlay($Prefix, $sw, 5000)
  $rec.overlay_visible_ms = $t
  $rec.overlay_window_visible_any_ms = [Probe]::lastAnyMs
  $rec.overlay_class = [Probe]::lastCls; $rec.overlay_pid = [Probe]::lastPid; $rec.overlay_exe = [IO.Path]::GetFileName([Probe]::PathOf([Probe]::lastPid))
  if ($t -lt 0) { $rec.status = 'no_overlay'; return $rec }
  Start-Sleep -Milliseconds 700   # let the overlay settle and take input
  $x0 = 200 + 10 * $R; $y0 = 200
  [H]::Down($x0, $y0); Start-Sleep -Milliseconds 40; [H]::Move($x0 + 300, $y0 + 200); Start-Sleep -Milliseconds 40
  [H]::Move($x0 + 600, $y0 + 400); Start-Sleep -Milliseconds 40
  $seq = [H]::ClipSeq()
  $sw2 = [Diagnostics.Stopwatch]::StartNew()
  [H]::UpNow($x0 + 600, $y0 + 400)
  $c = [H]::WaitClipImage($seq, $sw2, 5000)
  $rec.mouseup_to_clipboard_ms = $c
  if ($c -ge 0) {
    $rec.mouseup_to_image_read_ms = [Probe]::ReadClip($sw2, 5000)
    $rec.image_read_format = [Probe]::lastFmt; $rec.image_w = [Probe]::lastW; $rec.image_h = [Probe]::lastH
  } else { $rec.mouseup_to_image_read_ms = -1 }
  Start-Sleep -Milliseconds 1500
  if ($c -ge 0) { $rec.clipboard_dims = [Probe]::AllDims() }
  # Close whatever opened after the snip (toast stays, editor windows do not).
  $rec.esc_sent = Send-EscToTarget $Prefix; Start-Sleep -Milliseconds 300
  [Probe]::Forget(); $rec.overlays_after = [Probe]::CountOverlays($Prefix)
  $rec.status = if ($c -ge 0) { 'ok' } else { 'no_clipboard' }
  return $rec
}
