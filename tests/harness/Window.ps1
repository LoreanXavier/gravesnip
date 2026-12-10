# Window helpers for parity captures: find, place and capture top-level windows.
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Drawing;
using System.Drawing.Imaging;
using System.Diagnostics;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public static class Win {
  public delegate bool EnumProc(IntPtr h, IntPtr l);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc p, IntPtr l);
  [DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int a, out RECT r, int s);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  public static string Title(IntPtr h) { var s = new StringBuilder(512); GetWindowText(h, s, 512); return s.ToString(); }
  public static string Class(IntPtr h) { var s = new StringBuilder(256); GetClassName(h, s, 256); return s.ToString(); }
  public static List<IntPtr> Find(string process, string title) {
    var r = new List<IntPtr>();
    EnumWindows((h, l) => {
      if (!IsWindowVisible(h)) return true;
      int pid; GetWindowThreadProcessId(h, out pid);
      string pn = ""; try { pn = Process.GetProcessById(pid).ProcessName; } catch {}
      if (process.Length > 0 && !pn.Equals(process, StringComparison.OrdinalIgnoreCase)) return true;
      if (title.Length > 0 && Title(h).IndexOf(title, StringComparison.OrdinalIgnoreCase) < 0) return true;
      r.Add(h); return true; }, IntPtr.Zero);
    return r;
  }
  // Places the window so its visible frame (DWM extended bounds) is at x,y with the given size.
  public static void Place(IntPtr h, int x, int y, int w, int hh) {
    ShowWindow(h, 9);
    SetWindowPos(h, IntPtr.Zero, x, y, w, hh, 0x0004);
    RECT wr, fr; GetWindowRect(h, out wr); DwmGetWindowAttribute(h, 9, out fr, 16);
    int dl = fr.L - wr.L, dt = fr.T - wr.T, dr = wr.R - fr.R, db = wr.B - fr.B;
    SetWindowPos(h, IntPtr.Zero, x - dl, y - dt, w + dl + dr, hh + dt + db, 0x0004);
  }
  // Copies what is on screen inside the window's visible frame.
  public static void Capture(IntPtr h, string path) {
    // Topmost while capturing so no other window covers it.
    SetWindowPos(h, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010);
    System.Threading.Thread.Sleep(300);
    RECT fr; DwmGetWindowAttribute(h, 9, out fr, 16);
    using (var b = new Bitmap(fr.R - fr.L, fr.B - fr.T, PixelFormat.Format32bppArgb))
    using (var g = Graphics.FromImage(b)) {
      g.CopyFromScreen(fr.L, fr.T, 0, 0, b.Size);
      b.Save(path, ImageFormat.Png);
    }
    SetWindowPos(h, new IntPtr(-2), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010);
  }
}
"@ -ReferencedAssemblies System.Drawing, System.Drawing.Primitives, System.Collections, System.Diagnostics.Process, System.ComponentModel.Primitives, System.Runtime.InteropServices, System.Linq, System.Console 2>$null
