# Synthetic input and window helpers for the gravesnip test harness.
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class H {
  [StructLayout(LayoutKind.Sequential)] public struct MOUSEINPUT { public int dx, dy; public uint data, flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Sequential)] public struct KEYBDINPUT { public ushort vk, scan; public uint flags, time; public IntPtr extra; }
  [StructLayout(LayoutKind.Explicit, Size=40)] public struct INPUT { [FieldOffset(0)] public uint type; [FieldOffset(8)] public MOUSEINPUT mi; [FieldOffset(8)] public KEYBDINPUT ki; }
  [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] i, int cb);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  static void Send(INPUT[] a) { SendInput((uint)a.Length, a, Marshal.SizeOf(typeof(INPUT))); }
  static INPUT M(int x, int y, uint f) { var vx=GetSystemMetrics(76); var vy=GetSystemMetrics(77); var vw=GetSystemMetrics(78); var vh=GetSystemMetrics(79);
    var i = new INPUT(); i.type=0; i.mi.dx = (int)Math.Round((x - vx) * 65535.0 / (vw - 1)); i.mi.dy = (int)Math.Round((y - vy) * 65535.0 / (vh - 1)); i.mi.flags = f | 0x8000 | 0x4000 | 0x1; return i; }
  public static void Move(int x, int y) { Send(new[]{ M(x,y,0) }); }
  public static void Down(int x, int y) { Send(new[]{ M(x,y,0), M(x,y,0x2) }); }
  public static void Up(int x, int y) { Send(new[]{ M(x,y,0x4) }); }
  public static void Key(ushort vk, bool ext) { var a = new INPUT[2]; a[0].type=1; a[0].ki.vk=vk; a[0].ki.flags = ext?1u:0u; a[1]=a[0]; a[1].ki.flags |= 2; Send(a); }
  public static void Chord(ushort[] vks) { var l = new List<INPUT>(); foreach (var v in vks) { var i=new INPUT(); i.type=1; i.ki.vk=v; if (v==0x5B) i.ki.flags=1; l.Add(i);} for (int k=vks.Length-1;k>=0;k--) { var i=new INPUT(); i.type=1; i.ki.vk=vks[k]; i.ki.flags = 2 | (vks[k]==0x5B?1u:0u); l.Add(i);} Send(l.ToArray()); }
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  public struct RECT { public int L, T, R, B; }
  public static int CountFullscreenWindowsOf(int pid) { int c = 0; int sw = GetSystemMetrics(0), sh = GetSystemMetrics(1); EnumWindows((h,l) => { int p; GetWindowThreadProcessId(h, out p); RECT r; if (p == pid && IsWindowVisible(h) && GetWindowRect(h, out r) && r.R - r.L >= sw && r.B - r.T >= sh) c++; return true; }, IntPtr.Zero); return c; }
  [DllImport("user32.dll")] static extern uint GetClipboardSequenceNumber();
  [DllImport("user32.dll")] static extern bool IsClipboardFormatAvailable(uint f);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern uint RegisterClipboardFormat(string s);
  public static uint ClipSeq() { return GetClipboardSequenceNumber(); }
  // Milliseconds until the clipboard sequence moves past `seq` and an image format is present; -1 on timeout.
  public static double WaitClipImage(uint seq, System.Diagnostics.Stopwatch sw, int timeoutMs) {
    uint png = RegisterClipboardFormat("PNG");
    while (sw.ElapsedMilliseconds < timeoutMs) {
      if (GetClipboardSequenceNumber() != seq && (IsClipboardFormatAvailable(8) || IsClipboardFormatAvailable(17) || IsClipboardFormatAvailable(png) || IsClipboardFormatAvailable(2))) return sw.Elapsed.TotalMilliseconds;
      System.Threading.Thread.SpinWait(200);
    }
    return -1;
  }
  // Milliseconds until a visible window of class `cls` (or a fullscreen window of process `pid` when cls is empty) exists.
  public static double WaitWindow(string cls, int pid, System.Diagnostics.Stopwatch sw, int timeoutMs) {
    while (sw.ElapsedMilliseconds < timeoutMs) {
      if ((cls.Length > 0 && CountWindows(cls) > 0) || (cls.Length == 0 && CountFullscreenWindowsOf(pid) > 0)) return sw.Elapsed.TotalMilliseconds;
      System.Threading.Thread.Sleep(1);
    }
    return -1;
  }
  public static void UpNow(int x, int y) { Up(x, y); }
  public static int CountWindows(string cls) { int c = 0; EnumWindows((h,l) => { var sb = new StringBuilder(256); GetClassName(h, sb, 256); if (sb.ToString()==cls && IsWindowVisible(h)) c++; return true; }, IntPtr.Zero); return c; }
}
'@
function Get-ClipImage { Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Clipboard]::GetImage() }
function Get-ClipFormats { Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.Clipboard]::GetDataObject().GetFormats() }

# Activates ms-screenclip through Windows.System.Launcher, the same broker
# path for both apps. -Pfn targets one package (the original:
# Microsoft.ScreenSketch_8wekyb3d8bbwe); without it Windows picks the
# default handler. Returns at once; the launch completes asynchronously.
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.System.Launcher, Windows.System, ContentType = WindowsRuntime]
$null = [Windows.System.LauncherOptions, Windows.System, ContentType = WindowsRuntime]
$script:LaunchOps = New-Object System.Collections.ArrayList
function Start-ScreenClip([string]$Pfn = '', [string]$Uri = 'ms-screenclip:///?source=HotKey') {
  $opt = New-Object Windows.System.LauncherOptions
  if ($Pfn) { $opt.TargetApplicationPackageFamilyName = $Pfn }
  [void]$script:LaunchOps.Add([Windows.System.Launcher]::LaunchUriAsync([Uri]$Uri, $opt))
}
