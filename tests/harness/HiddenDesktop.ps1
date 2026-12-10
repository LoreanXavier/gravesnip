# Runs a program on a separate, invisible Win32 desktop and captures its
# windows with PrintWindow, so visual checks never touch the user's screen.
# Limits: there is no keyboard/mouse input on a desktop that is not the
# input desktop (SendInput is ignored), and screen-wide capture APIs see
# nothing; drive the app with its CLI / window messages instead.
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Text;
using System.Drawing;
using System.Drawing.Imaging;
using System.Threading;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class HD {
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr CreateDesktopW(string name, IntPtr dev, IntPtr mode, uint flags, uint access, IntPtr sa);
  [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr OpenDesktopW(string name, uint flags, bool inherit, uint access);
  [DllImport("user32.dll")] static extern bool SetThreadDesktop(IntPtr d);
  [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr d);
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] static extern bool EnumDesktopWindows(IntPtr d, EnumProc p, IntPtr l);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
  [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int n);
  [DllImport("user32.dll")] public static extern IntPtr PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)] struct SI { public int cb; public string r; public string desk; public string title; public int x,y,w,h,cx,cy,fill,flags; public short show, r2; public IntPtr r3, i, o, e; }
  [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr hp, ht; public int pid, tid; }
  [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern bool CreateProcessW(string app, StringBuilder cmd, IntPtr pa, IntPtr ta, bool inh, uint flags, IntPtr env, string cwd, ref SI si, out PI pi);
  const uint ALL = 0x01FF;
  public static IntPtr Open(string name) {
    IntPtr d = OpenDesktopW(name, 0, false, ALL);
    if (d == IntPtr.Zero) d = CreateDesktopW(name, IntPtr.Zero, IntPtr.Zero, 0, ALL, IntPtr.Zero);
    return d;
  }
  public static int Start(string desk, string exe, string args, string cwd) {
    var si = new SI(); si.cb = Marshal.SizeOf(typeof(SI)); si.desk = desk;
    PI pi; var cmd = new StringBuilder("\"" + exe + "\" " + args);
    if (!CreateProcessW(null, cmd, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, cwd, ref si, out pi)) return -Marshal.GetLastWin32Error();
    return pi.pid;
  }
  static T OnDesktop<T>(string desk, Func<IntPtr, T> f) {
    T r = default(T);
    var t = new Thread(() => { IntPtr d = Open(desk); SetThreadDesktop(d); r = f(d); });
    t.Start(); t.Join(); return r;
  }
  [DllImport("user32.dll", SetLastError=true, EntryPoint="PostMessageW")] static extern bool PostW(IntPtr h, uint m, IntPtr w, IntPtr l);
  // Posts and reports the result: "ok" or "failed <GetLastError>".
  public static string PostChecked(IntPtr h, uint m) { return PostW(h, m, IntPtr.Zero, IntPtr.Zero) ? "ok" : "failed " + Marshal.GetLastWin32Error(); }
  public static int[] WinRect(IntPtr h) { RECT r; GetWindowRect(h, out r); return new int[] { r.L, r.T, r.R, r.B }; }
  public static string[] List(string desk) {
    return OnDesktop(desk, d => {
      var l = new List<string>();
      EnumDesktopWindows(d, (h, x) => {
        if (!IsWindowVisible(h)) return true;
        int pid; GetWindowThreadProcessId(h, out pid);
        var c = new StringBuilder(256); GetClassName(h, c, 256); var t = new StringBuilder(256); GetWindowText(h, t, 256);
        l.Add(h.ToInt64() + "\t" + pid + "\t" + c + "\t" + t); return true; }, IntPtr.Zero);
      return l.ToArray(); });
  }
  // Finds the first visible window of the class, sizes it, prints it to a PNG.
  public static string Capture(string desk, string cls, int w, int h, string path) {
    return OnDesktop(desk, d => {
      IntPtr found = IntPtr.Zero;
      EnumDesktopWindows(d, (hw, x) => { var c = new StringBuilder(256); GetClassName(hw, c, 256); if (IsWindowVisible(hw) && c.ToString() == cls) { found = hw; return false; } return true; }, IntPtr.Zero);
      if (found == IntPtr.Zero) return "not found";
      if (w > 0) { SetWindowPos(found, IntPtr.Zero, 0, 0, w, h, 0x0002 | 0x0004 | 0x0010); Thread.Sleep(800); }
      RECT r; GetWindowRect(found, out r);
      using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb)) {
        using (var g = Graphics.FromImage(b)) { IntPtr hdc = g.GetHdc(); PrintWindow(found, hdc, 2); g.ReleaseHdc(hdc); }
        b.Save(path, ImageFormat.Png);
      }
      return "ok " + (r.R - r.L) + "x" + (r.B - r.T);
    });
  }
  // Like Capture, but sizes the window so its visible frame (DWM extended
  // frame bounds, without the invisible resize borders) is w x h and saves
  // only that frame: the same framing as a screenshot of the window.
  public static string CaptureFrame(string desk, string cls, int w, int h, string path) {
    return OnDesktop(desk, d => {
      IntPtr found = IntPtr.Zero;
      EnumDesktopWindows(d, (hw, x) => { var c = new StringBuilder(256); GetClassName(hw, c, 256); if (IsWindowVisible(hw) && c.ToString() == cls) { found = hw; return false; } return true; }, IntPtr.Zero);
      if (found == IntPtr.Zero) return "not found";
      RECT r, f;
      for (int i = 0; i < 2; i++) {
        GetWindowRect(found, out r);
        if (DwmGetWindowAttribute(found, 9, out f, 16) != 0) f = r;
        int ew = (r.R - r.L) - (f.R - f.L), eh = (r.B - r.T) - (f.B - f.T);
        SetWindowPos(found, IntPtr.Zero, 0, 0, w + ew, h + eh, 0x0002 | 0x0004 | 0x0010);
        Thread.Sleep(600);
      }
      GetWindowRect(found, out r);
      if (DwmGetWindowAttribute(found, 9, out f, 16) != 0) f = r;
      using (var b = new Bitmap(r.R - r.L, r.B - r.T, PixelFormat.Format32bppArgb)) {
        using (var g = Graphics.FromImage(b)) { IntPtr hdc = g.GetHdc(); PrintWindow(found, hdc, 2); g.ReleaseHdc(hdc); }
        using (var c = b.Clone(new Rectangle(f.L - r.L, f.T - r.T, f.R - f.L, f.B - f.T), PixelFormat.Format32bppArgb)) c.Save(path, ImageFormat.Png);
      }
      return "ok " + (f.R - f.L) + "x" + (f.B - f.T) + " borders " + (f.L - r.L) + "," + (f.T - r.T) + "," + (r.R - f.R) + "," + (r.B - f.B);
    });
  }
}
"@
