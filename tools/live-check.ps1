param(
    [string]$Exe = '',
    [string]$Video = ''
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Exe)) {
    $releaseExe = Join-Path $repoRoot 'target\release\naptop.exe'
    $debugExe = Join-Path $repoRoot 'target\debug\naptop.exe'
    if (Test-Path -LiteralPath $releaseExe) {
        $Exe = $releaseExe
    } elseif (Test-Path -LiteralPath $debugExe) {
        $Exe = $debugExe
    } else {
        throw "naptop.exe not found in target\release or target\debug. Build it first."
    }
}
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "Executable not found: $Exe"
}

if ([string]::IsNullOrWhiteSpace($Video)) {
    $mainName = "C$([char]0x1EA3)nh bi$([char]0x1EC3)n #1 100%.mp4"
    $Video = Join-Path $repoRoot ("target\samples\" + $mainName)
}
if (-not (Test-Path -LiteralPath $Video)) {
    throw "Sample video not found: $Video (run tools/samples.ps1 first)"
}

if (-not ('NaptopLiveHelper' -as [type])) {
    Add-Type -Language CSharp -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class NaptopLiveHelper {
    public const uint WM_APP = 0x8000;
    public const uint WM_RELOAD = WM_APP + 2;
    public const uint WM_SET_PAUSED = WM_APP + 3;
    public const uint WM_STATUS = WM_APP + 4;
    public const uint WM_CLOSE = 0x0010;
    public const uint WM_DESTROY = 0x0002;
    public const uint WM_QUIT = 0x0012;
    public const uint WM_RUN_ACTION = WM_APP + 100;

    private const uint SMTO_ABORTIFHUNG = 0x0002;
    private const uint WS_POPUP = 0x80000000;
    private const uint WS_VISIBLE = 0x10000000;
    private const uint WS_EX_LAYERED = 0x00080000;
    private const uint WS_EX_TOPMOST = 0x00000008;
    private const uint LWA_ALPHA = 0x00000002;
    private const uint MONITORINFOF_PRIMARY = 1;
    private const uint EDD_GET_DEVICE_INTERFACE_NAME = 1;
    private const uint SWP_SHOWWINDOW = 0x0040;
    private const int SW_SHOW = 5;
    private const int SW_MAXIMIZE = 3;
    private const uint WS_OVERLAPPEDWINDOW = 0x00CF0000;
    public const uint WM_DISPLAYCHANGE = 0x007E;
    public const ushort VK_D = 0x44;

    private const uint INPUT_KEYBOARD = 1;
    private const uint KEYEVENTF_KEYUP = 0x0002;
    public const ushort VK_LWIN = 0x5B;
    public const ushort VK_TAB = 0x09;
    public const ushort VK_ESCAPE = 0x1B;

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
        public override string ToString() {
            return string.Format("({0},{1})-({2},{3}) [{4}x{5}]", Left, Top, Right, Bottom, Right - Left, Bottom - Top);
        }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct MONITORINFOEX {
        public int cbSize;
        public RECT rcMonitor;
        public RECT rcWork;
        public uint dwFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
        public string szDevice;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct DISPLAY_DEVICE {
        public int cb;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)]
        public string DeviceName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
        public string DeviceString;
        public uint StateFlags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
        public string DeviceID;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)]
        public string DeviceKey;
    }

    public class MonitorInfo {
        public string Id;
        public RECT Rect;
        public RECT Work;
        public bool Primary;
    }

    public class WinInfo {
        public IntPtr Hwnd;
        public string ClassName;
        public string ParentClass;
        public bool Visible;
        public RECT Rect;
        public override string ToString() {
            return string.Format("0x{0:X} class={1} parent={2} vis={3} rect={4}", Hwnd.ToInt64(), ClassName, ParentClass, Visible, Rect);
        }
    }

    private delegate bool EnumMonitorsProc(IntPtr hMonitor, IntPtr hdcMonitor, ref RECT lprcMonitor, IntPtr dwData);
    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    private delegate IntPtr WndProcDelegate(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct WNDCLASS {
        public uint style;
        public WndProcDelegate lpfnWndProc;
        public int cbClsExtra;
        public int cbWndExtra;
        public IntPtr hInstance;
        public IntPtr hIcon;
        public IntPtr hCursor;
        public IntPtr hbrBackground;
        public string lpszMenuName;
        public string lpszClassName;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MSG {
        public IntPtr hwnd;
        public uint message;
        public IntPtr wParam;
        public IntPtr lParam;
        public uint time;
        public int ptX;
        public int ptY;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct INPUT {
        public uint type;
        public InputUnion u;
    }

    [StructLayout(LayoutKind.Explicit)]
    private struct InputUnion {
        [FieldOffset(0)] public KEYBDINPUT ki;
        [FieldOffset(0)] public MOUSEINPUT mi;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct KEYBDINPUT {
        public ushort wVk;
        public ushort wScan;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct MOUSEINPUT {
        public int dx;
        public int dy;
        public uint mouseData;
        public uint dwFlags;
        public uint time;
        public IntPtr dwExtraInfo;
    }

    [DllImport("user32.dll")]
    private static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")]
    private static extern bool EnumDisplayMonitors(IntPtr hdc, IntPtr lprcClip, EnumMonitorsProc lpfnEnum, IntPtr dwData);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern bool GetMonitorInfo(IntPtr hMonitor, ref MONITORINFOEX lpmi);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern bool EnumDisplayDevices(string lpDevice, uint iDevNum, ref DISPLAY_DEVICE lpDisplayDevice, uint dwFlags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindow(string lpClassName, string lpWindowName);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr childAfter, string className, string windowTitle);
    [DllImport("user32.dll")]
    private static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll")]
    private static extern bool EnumChildWindows(IntPtr hWndParent, EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);
    [DllImport("user32.dll")]
    private static extern IntPtr GetParent(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")]
    private static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam, uint fuFlags, uint uTimeout, out IntPtr lpdwResult);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern ushort RegisterClass(ref WNDCLASS lpWndClass);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr CreateWindowEx(uint exStyle, string className, string windowName, uint style, int x, int y, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
    [DllImport("user32.dll")]
    private static extern bool DestroyWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern IntPtr DefWindowProc(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")]
    private static extern int GetMessage(out MSG lpMsg, IntPtr hWnd, uint wMsgFilterMin, uint wMsgFilterMax);
    [DllImport("user32.dll")]
    private static extern bool TranslateMessage(ref MSG lpMsg);
    [DllImport("user32.dll")]
    private static extern IntPtr DispatchMessage(ref MSG lpMsg);
    [DllImport("user32.dll")]
    private static extern void PostQuitMessage(int nExitCode);
    [DllImport("user32.dll")]
    private static extern bool SetLayeredWindowAttributes(IntPtr hwnd, uint crKey, byte bAlpha, uint dwFlags);
    [DllImport("user32.dll")]
    private static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
    [DllImport("user32.dll")]
    private static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
    [DllImport("user32.dll")]
    private static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")]
    private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")]
    private static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
    [DllImport("user32.dll")]
    private static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr GetModuleHandle(string lpModuleName);
    [DllImport("gdi32.dll")]
    private static extern IntPtr CreateSolidBrush(uint crColor);
    [DllImport("user32.dll")]
    private static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern bool GetWindowPlacement(IntPtr hWnd, ref WINDOWPLACEMENT lpwndpl);
    [DllImport("user32.dll")]
    private static extern bool SetWindowPlacement(IntPtr hWnd, ref WINDOWPLACEMENT lpwndpl);

    [StructLayout(LayoutKind.Sequential)]
    private struct WINDOWPLACEMENT {
        public int length, flags, showCmd;
        public int minX, minY, maxX, maxY;
        public RECT normal;
    }

    // Win+D makes Windows forget which windows MinimizeAll put away, so they are remembered here.
    private static readonly List<KeyValuePair<IntPtr, WINDOWPLACEMENT>> _open = new List<KeyValuePair<IntPtr, WINDOWPLACEMENT>>();

    public static void RememberOpenWindows() {
        _open.Clear();
        EnumWindows((IntPtr h, IntPtr lp) => {
            if (IsWindowVisible(h) && !IsIconic(h)) {
                var wp = new WINDOWPLACEMENT();
                wp.length = Marshal.SizeOf(typeof(WINDOWPLACEMENT));
                if (GetWindowPlacement(h, ref wp)) _open.Add(new KeyValuePair<IntPtr, WINDOWPLACEMENT>(h, wp));
            }
            return true;
        }, IntPtr.Zero);
        _open.Reverse(); // the lowest window first, so the order stays the same
    }

    public static int ReopenWindows() {
        int count = 0;
        foreach (var entry in _open) {
            if (!IsIconic(entry.Key)) continue;
            var wp = entry.Value;
            SetWindowPlacement(entry.Key, ref wp);
            count++;
        }
        return count;
    }

    // What the screen shows, as B, G, R, unused.
    public static byte[] Screenshot(int left, int top, int width, int height) {
        using (var bmp = new Bitmap(width, height, PixelFormat.Format32bppRgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                g.CopyFromScreen(left, top, 0, 0, bmp.Size);
            }
            var data = bmp.LockBits(new Rectangle(0, 0, width, height), ImageLockMode.ReadOnly, bmp.PixelFormat);
            var px = new byte[data.Stride * height];
            Marshal.Copy(data.Scan0, px, 0, px.Length);
            bmp.UnlockBits(data);
            return px;
        }
    }

    public static double MeanDifference(byte[] a, byte[] b) {
        long sum = 0;
        for (int i = 0; i < a.Length; i++) {
            if (i % 4 != 3) sum += Math.Abs(a[i] - b[i]);
        }
        return sum / (a.Length * 0.75);
    }

    public static void EnablePerMonitorV2Dpi() {
        try { SetProcessDpiAwarenessContext(new IntPtr(-4)); } catch {}
    }

    public static IntPtr FindBackgroundWindow() {
        return FindWindow("NaptopBackground", null);
    }

    public static List<MonitorInfo> GetMonitors() {
        var list = new List<MonitorInfo>();
        EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (IntPtr hMon, IntPtr hdc, ref RECT r, IntPtr data) => {
            var mi = new MONITORINFOEX();
            mi.cbSize = Marshal.SizeOf(typeof(MONITORINFOEX));
            if (GetMonitorInfo(hMon, ref mi)) {
                string id = mi.szDevice;
                var dd = new DISPLAY_DEVICE();
                dd.cb = Marshal.SizeOf(typeof(DISPLAY_DEVICE));
                if (EnumDisplayDevices(mi.szDevice, 0, ref dd, EDD_GET_DEVICE_INTERFACE_NAME) && !string.IsNullOrEmpty(dd.DeviceID)) {
                    id = dd.DeviceID;
                }
                list.Add(new MonitorInfo {
                    Id = id,
                    Rect = mi.rcMonitor,
                    Work = mi.rcWork,
                    Primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0
                });
            }
            return true;
        }, IntPtr.Zero);
        list.Sort((a, b) => {
            int p = (!a.Primary).CompareTo(!b.Primary);
            if (p != 0) return p;
            int l = a.Rect.Left.CompareTo(b.Rect.Left);
            if (l != 0) return l;
            return a.Rect.Top.CompareTo(b.Rect.Top);
        });
        return list;
    }

    public static long QueryStatus(IntPtr bgHwnd, int monitorIndex) {
        IntPtr result;
        IntPtr ret = SendMessageTimeout(bgHwnd, WM_STATUS, new IntPtr(monitorIndex), IntPtr.Zero, SMTO_ABORTIFHUNG, 200, out result);
        if (ret == IntPtr.Zero) return 0;
        return result.ToInt64();
    }

    public static string DecodeStatus(long raw) {
        if (raw == 0) return "NoReply";
        ulong bits = (ulong)raw;
        if ((bits & 0xFFFFFFF0UL) != 0) return string.Format("Invalid(0x{0:X16})", bits);
        ulong tag = bits & 0x7UL;
        bool paused = (bits & 0x8UL) != 0;
        int code = (int)(uint)(bits >> 32);
        string name;
        switch (tag) {
            case 1: name = "Off"; break;
            case 2: name = "Playing"; break;
            case 3: name = "Resting"; break;
            case 4: name = "UserPaused"; break;
            case 5: name = "Missing"; break;
            case 6: name = string.Format("Failed(0x{0:X8})", (uint)code); break;
            case 7: name = "Unsupported"; break;
            default: return string.Format("Invalid(0x{0:X16})", bits);
        }
        return paused ? name + "+paused" : name;
    }

    private static string GetClass(IntPtr hwnd) {
        if (hwnd == IntPtr.Zero) return "";
        var sb = new StringBuilder(256);
        int n = GetClassName(hwnd, sb, sb.Capacity);
        return n > 0 ? sb.ToString(0, n) : "";
    }

    public static List<WinInfo> FindNaptopWindows() {
        var found = new List<WinInfo>();
        var seen = new HashSet<long>();
        Action<IntPtr> inspect = (IntPtr h) => {
            if (!seen.Add(h.ToInt64())) return;
            string cls = GetClass(h);
            if (cls == "NaptopBackground" || cls == "NaptopWallpaper" || cls == "NaptopBackdrop" || cls == "NaptopSettings") {
                RECT r;
                GetWindowRect(h, out r);
                IntPtr parent = GetParent(h);
                found.Add(new WinInfo {
                    Hwnd = h,
                    ClassName = cls,
                    ParentClass = GetClass(parent),
                    Visible = IsWindowVisible(h),
                    Rect = r
                });
            }
        };
        EnumWindows((IntPtr h, IntPtr lp) => {
            inspect(h);
            string cls = GetClass(h);
            if (cls == "Progman" || cls == "WorkerW") {
                EnumChildWindows(h, (IntPtr ch, IntPtr clp) => {
                    inspect(ch);
                    return true;
                }, IntPtr.Zero);
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    public static void SendKeyChord(ushort[] keys) {
        foreach (var k in keys) {
            var down = new INPUT[] { new INPUT { type = INPUT_KEYBOARD, u = new InputUnion { ki = new KEYBDINPUT { wVk = k } } } };
            SendInput(1, down, Marshal.SizeOf(typeof(INPUT)));
            Thread.Sleep(25);
        }
        Thread.Sleep(50);
        for (int i = keys.Length - 1; i >= 0; i--) {
            var up = new INPUT[] { new INPUT { type = INPUT_KEYBOARD, u = new InputUnion { ki = new KEYBDINPUT { wVk = keys[i], dwFlags = KEYEVENTF_KEYUP } } } };
            SendInput(1, up, Marshal.SizeOf(typeof(INPUT)));
            Thread.Sleep(25);
        }
    }

    // Re-apply the exact current Windows wallpaper via IDesktopWallpaper.
    [ComImport, Guid("C2CF3110-460E-4fc1-B9D0-8A1C0C9CC4BD")]
    private class DesktopWallpaperCom {}

    [ComImport, Guid("B92B56A9-8B55-4E14-9A89-0199BBB6F93B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IDesktopWallpaper {
        void SetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string monitorID, [MarshalAs(UnmanagedType.LPWStr)] string wallpaper);
        [return: MarshalAs(UnmanagedType.LPWStr)]
        string GetWallpaper([MarshalAs(UnmanagedType.LPWStr)] string monitorID);
        [return: MarshalAs(UnmanagedType.LPWStr)]
        string GetMonitorDevicePathAt(uint monitorIndex);
        uint GetMonitorDevicePathCount();
        void GetMonitorRECT([MarshalAs(UnmanagedType.LPWStr)] string monitorID, out RECT displayRect);
        void SetBackgroundColor(uint color);
        uint GetBackgroundColor();
    }

    public static string ReapplyCurrentWallpaper() {
        var dw = (IDesktopWallpaper)new DesktopWallpaperCom();
        try {
            uint count = dw.GetMonitorDevicePathCount();
            int applied = 0;
            for (uint i = 0; i < count; i++) {
                string id = dw.GetMonitorDevicePathAt(i);
                RECT unusedRect;
                try { dw.GetMonitorRECT(id, out unusedRect); } catch { continue; }
                string path = null;
                try { path = dw.GetWallpaper(id); } catch {}
                if (!string.IsNullOrEmpty(path)) {
                    dw.SetWallpaper(id, path);
                    applied++;
                }
            }
            if (applied == 0) {
                uint color = dw.GetBackgroundColor();
                dw.SetBackgroundColor(color);
                return "reapplied solid background color";
            }
            return string.Format("reapplied wallpaper on {0} monitor(s)", applied);
        } finally {
            Marshal.ReleaseComObject(dw);
        }
    }

    public static string DescribeForeground() {
        IntPtr fg = GetForegroundWindow();
        if (fg == IntPtr.Zero) return "none";
        RECT r;
        GetWindowRect(fg, out r);
        return string.Format("0x{0:X} class={1} rect={2}", fg.ToInt64(), GetClass(fg), r);
    }

    // Dedicated STA window-host thread so test cover windows pump messages and never freeze.
    private static Thread _hostThread;
    private static IntPtr _ctrlHwnd = IntPtr.Zero;
    private static readonly ManualResetEventSlim _ready = new ManualResetEventSlim(false);
    private static readonly ConcurrentQueue<Action> _actions = new ConcurrentQueue<Action>();
    private static readonly List<IntPtr> _coverWindows = new List<IntPtr>();
    private static WndProcDelegate _wndProc;
    private static IntPtr _brush = IntPtr.Zero;

    private static IntPtr HostWndProc(IntPtr hwnd, uint msg, IntPtr wParam, IntPtr lParam) {
        if (msg == WM_RUN_ACTION) {
            Action act;
            while (_actions.TryDequeue(out act)) {
                try { act(); } catch {}
            }
            return IntPtr.Zero;
        }
        return DefWindowProc(hwnd, msg, wParam, lParam);
    }

    public static void StartHost() {
        if (_hostThread != null) return;
        _ready.Reset();
        _hostThread = new Thread(() => {
            IntPtr hInst = GetModuleHandle(null);
            _wndProc = HostWndProc;
            _brush = CreateSolidBrush(0x00302820);
            var wc = new WNDCLASS {
                lpfnWndProc = _wndProc,
                hInstance = hInst,
                hbrBackground = _brush,
                lpszClassName = "NaptopLiveCheckCover"
            };
            RegisterClass(ref wc);
            _ctrlHwnd = CreateWindowEx(0, "NaptopLiveCheckCover", "NaptopLiveCheckCtrl", 0, 0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, hInst, IntPtr.Zero);
            _ready.Set();
            MSG msg;
            while (GetMessage(out msg, IntPtr.Zero, 0, 0) > 0) {
                TranslateMessage(ref msg);
                DispatchMessage(ref msg);
            }
            foreach (var h in _coverWindows) DestroyWindow(h);
            _coverWindows.Clear();
            if (_ctrlHwnd != IntPtr.Zero) DestroyWindow(_ctrlHwnd);
            _ctrlHwnd = IntPtr.Zero;
        });
        _hostThread.SetApartmentState(ApartmentState.STA);
        _hostThread.IsBackground = true;
        _hostThread.Start();
        _ready.Wait(5000);
    }

    private static void RunOnHost(Action action) {
        var done = new ManualResetEventSlim(false);
        _actions.Enqueue(() => {
            try { action(); } finally { done.Set(); }
        });
        PostMessage(_ctrlHwnd, WM_RUN_ACTION, IntPtr.Zero, IntPtr.Zero);
        done.Wait(5000);
    }

    public static IntPtr ShowCoverWindow(int left, int top, int right, int bottom, byte alpha, bool topmostForeground) {
        IntPtr created = IntPtr.Zero;
        RunOnHost(() => {
            IntPtr hInst = GetModuleHandle(null);
            uint ex = 0;
            if (alpha < 255) ex |= WS_EX_LAYERED;
            if (topmostForeground) ex |= WS_EX_TOPMOST;
            IntPtr h = CreateWindowEx(
                ex,
                "NaptopLiveCheckCover",
                "NaptopLiveCheck",
                WS_POPUP,
                left, top, right - left, bottom - top,
                IntPtr.Zero, IntPtr.Zero, hInst, IntPtr.Zero
            );
            if (h != IntPtr.Zero) {
                if (alpha < 255) {
                    SetLayeredWindowAttributes(h, 0, alpha, LWA_ALPHA);
                }
                ShowWindow(h, SW_SHOW);
                SetWindowPos(h, topmostForeground ? new IntPtr(-1) : IntPtr.Zero, left, top, right - left, bottom - top, SWP_SHOWWINDOW);
                if (topmostForeground) {
                    IntPtr prevFg = GetForegroundWindow();
                    uint dummy;
                    uint fgTid = prevFg != IntPtr.Zero ? GetWindowThreadProcessId(prevFg, out dummy) : 0;
                    uint myTid = GetCurrentThreadId();
                    bool attached = (fgTid != 0 && fgTid != myTid) && AttachThreadInput(myTid, fgTid, true);
                    try {
                        BringWindowToTop(h);
                        SetForegroundWindow(h);
                    } finally {
                        if (attached) AttachThreadInput(myTid, fgTid, false);
                    }
                }
                _coverWindows.Add(h);
                created = h;
            }
        });
        return created;
    }

    public static void ShowMaximizedWindow(int left, int top) {
        RunOnHost(() => {
            IntPtr h = CreateWindowEx(0, "NaptopLiveCheckCover", "NaptopLiveCheck", WS_OVERLAPPEDWINDOW,
                left + 100, top + 100, 800, 600, IntPtr.Zero, IntPtr.Zero, GetModuleHandle(null), IntPtr.Zero);
            if (h == IntPtr.Zero) return;
            _coverWindows.Add(h);
            ShowWindow(h, SW_MAXIMIZE);
        });
    }

    public static void CloseAllCoverWindows() {
        if (_ctrlHwnd == IntPtr.Zero) return;
        RunOnHost(() => {
            foreach (var h in _coverWindows) DestroyWindow(h);
            _coverWindows.Clear();
        });
    }

    public static void StopHost() {
        if (_ctrlHwnd != IntPtr.Zero) {
            CloseAllCoverWindows();
            PostMessage(_ctrlHwnd, WM_QUIT, IntPtr.Zero, IntPtr.Zero);
            if (_hostThread != null) _hostThread.Join(3000);
        }
        _hostThread = null;
    }
}
"@
}

[NaptopLiveHelper]::EnablePerMonitorV2Dpi()

function Get-GpuDedicatedMb {
    param([int]$ProcessId)
    $total = 0.0
    try {
        $samples = (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples
        foreach ($s in $samples) {
            if ($s.InstanceName -match "^pid_${ProcessId}_") {
                $total += ([double]$s.CookedValue / 1MB)
            }
        }
    } catch {
        return -1.0
    }
    return $total
}

function Format-WindowsSummary {
    $wins = [NaptopLiveHelper]::FindNaptopWindows()
    if ($wins.Count -eq 0) { return 'none' }
    return ($wins | ForEach-Object { $_.ToString() }) -join '; '
}

function Get-Statuses {
    param([IntPtr]$BgHwnd, [int]$Count)
    $list = @()
    for ($i = 0; $i -lt $Count; $i++) {
        $raw = [NaptopLiveHelper]::QueryStatus($BgHwnd, $i)
        $list += [NaptopLiveHelper]::DecodeStatus($raw)
    }
    return ,$list
}

function Wait-Statuses {
    param(
        [IntPtr]$BgHwnd,
        [string[]]$Expected,
        [int]$TimeoutMs = 2000
    )
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $actual = @()
    while ($true) {
        $actual = Get-Statuses -BgHwnd $BgHwnd -Count $Expected.Count
        $matched = $true
        for ($i = 0; $i -lt $Expected.Count; $i++) {
            if ($actual[$i] -ne $Expected[$i]) {
                $matched = $false
                break
            }
        }
        if ($matched -or $sw.ElapsedMilliseconds -ge $TimeoutMs) {
            return @{
                Matched = $matched
                Actual = $actual
                ElapsedMs = [int]$sw.ElapsedMilliseconds
            }
        }
        Start-Sleep -Milliseconds 50
    }
}

# A band below the middle of monitor 1, where every frame of the sample differs from the one before.
# (Other parts of it stand still for more than a second.)
function Get-WallpaperPiece {
    param($Rect)
    $w = $Rect.Right - $Rect.Left
    $h = $Rect.Bottom - $Rect.Top
    return ,([NaptopLiveHelper]::Screenshot($Rect.Left + [int]($w / 4), $Rect.Top + [int]($h * 0.6), [int]($w / 2), [int]($h * 0.14)))
}

# Average difference per colour channel between two pictures 400 ms apart.
function Get-Movement {
    param($Rect)
    $a = Get-WallpaperPiece $Rect
    Start-Sleep -Milliseconds 400
    $b = Get-WallpaperPiece $Rect
    return [NaptopLiveHelper]::MeanDifference($a, $b)
}

# Waits until the picture changes. 'Playing' is reported before the first new frame is there.
function Wait-Movement {
    param($Rect, [int]$TimeoutMs)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $first = Get-WallpaperPiece $Rect
    do {
        Start-Sleep -Milliseconds 30
        $difference = [NaptopLiveHelper]::MeanDifference($first, (Get-WallpaperPiece $Rect))
    } while ($difference -le 0.2 -and $sw.ElapsedMilliseconds -lt $TimeoutMs)
    return @{ Moved = $difference -gt 0.2; ElapsedMs = [int]$sw.ElapsedMilliseconds }
}

$script:Failures = 0
function Report-Check {
    param(
        [string]$Name,
        [bool]$Ok,
        [string]$Expected,
        [string]$Actual,
        [string]$Extra = ''
    )
    $suffix = if ([string]::IsNullOrEmpty($Extra)) { '' } else { " ($Extra)" }
    if ($Ok) {
        Write-Output "PASS $Name`: expected=[$Expected] actual=[$Actual]$suffix"
    } else {
        $script:Failures++
        $wins = Format-WindowsSummary
        Write-Output "FAIL $Name`: expected=[$Expected] actual=[$Actual]$suffix | windows=[$wins]"
    }
}

function Backup-NaptopRegistry {
    $rootPath = 'HKCU:\Software\Naptop'
    $monPath = 'HKCU:\Software\Naptop\Monitors'
    $backup = @{
        RootExists = Test-Path -LiteralPath $rootPath
        MonExists = Test-Path -LiteralPath $monPath
        RootValues = @{}
        MonValues = @{}
    }
    if ($backup.RootExists) {
        $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Naptop')
        if ($k) {
            try {
                foreach ($name in $k.GetValueNames()) {
                    $backup.RootValues[$name] = @{
                        Kind = $k.GetValueKind($name)
                        Value = $k.GetValue($name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                    }
                }
            } finally { $k.Dispose() }
        }
    }
    if ($backup.MonExists) {
        $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Naptop\Monitors')
        if ($k) {
            try {
                foreach ($name in $k.GetValueNames()) {
                    $backup.MonValues[$name] = @{
                        Kind = $k.GetValueKind($name)
                        Value = $k.GetValue($name, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                    }
                }
            } finally { $k.Dispose() }
        }
    }
    return $backup
}

function Restore-NaptopRegistry {
    param($Backup)
    if (-not $Backup) { return }
    $rootPath = 'HKCU:\Software\Naptop'
    if (Test-Path -LiteralPath $rootPath) {
        Remove-Item -LiteralPath $rootPath -Recurse -Force -ErrorAction SilentlyContinue
    }
    if (-not $Backup.RootExists) { return }
    $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop')
    try {
        foreach ($entry in $Backup.RootValues.GetEnumerator()) {
            $k.SetValue($entry.Key, $entry.Value.Value, $entry.Value.Kind)
        }
    } finally { $k.Dispose() }
    if ($Backup.MonExists) {
        $mk = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop\Monitors')
        try {
            foreach ($entry in $Backup.MonValues.GetEnumerator()) {
                $mk.SetValue($entry.Key, $entry.Value.Value, $entry.Value.Kind)
            }
        } finally { $mk.Dispose() }
    }
}

$monitors = [NaptopLiveHelper]::GetMonitors()
if ($monitors.Count -eq 0) {
    throw 'No display monitors detected.'
}
Write-Output ("Detected {0} monitor(s):" -f $monitors.Count)
for ($i = 0; $i -lt $monitors.Count; $i++) {
    $m = $monitors[$i]
    Write-Output ("  monitor[{0}] primary={1} rect={2} work={3} id={4}" -f $i, $m.Primary, $m.Rect, $m.Work, $m.Id)
}

$checkCount = [Math]::Min(2, $monitors.Count)
$shell = New-Object -ComObject Shell.Application
$regBackup = $null
$proc = $null
$minimized = $false
$overlayOpen = $false

try {
    $regBackup = Backup-NaptopRegistry
    $mk = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop\Monitors')
    try {
        foreach ($m in $monitors) {
            $mk.SetValue($m.Id, $Video, [Microsoft.Win32.RegistryValueKind]::String)
        }
    } finally { $mk.Dispose() }

    [NaptopLiveHelper]::RememberOpenWindows()
    $shell.MinimizeAll()
    $minimized = $true
    Start-Sleep -Milliseconds 600

    [NaptopLiveHelper]::StartHost()
    $proc = Start-Process -FilePath $Exe -ArgumentList '--background' -PassThru

    $bgHwnd = [IntPtr]::Zero
    $waitBg = [System.Diagnostics.Stopwatch]::StartNew()
    while ($waitBg.ElapsedMilliseconds -lt 5000) {
        $bgHwnd = [NaptopLiveHelper]::FindBackgroundWindow()
        if ($bgHwnd -ne [IntPtr]::Zero) { break }
        if ($proc.HasExited) { break }
        Start-Sleep -Milliseconds 50
    }
    if ($bgHwnd -eq [IntPtr]::Zero) {
        Report-Check -Name 'startup' -Ok $false -Expected 'NaptopBackground window present' -Actual ("not found, exited=$($proc.HasExited)")
        exit $script:Failures
    }

    $mon1 = $monitors[0]
    $bothPlaying = if ($checkCount -eq 2) { @('Playing', 'Playing') } else { @('Playing') }
    $m1RestM2Play = if ($checkCount -eq 2) { @('Resting', 'Playing') } else { @('Resting') }
    $bothResting = if ($checkCount -eq 2) { @('Resting', 'Resting') } else { @('Resting') }
    $bothPaused = if ($checkCount -eq 2) { @('UserPaused+paused', 'UserPaused+paused') } else { @('UserPaused+paused') }
    $m1MissingM2Play = if ($checkCount -eq 2) { @('Missing', 'Playing') } else { @('Missing') }

    # 1. Uncovered desktop -> Playing
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 4000
    Report-Check -Name '1.uncovered' -Ok $r.Matched -Expected ($bothPlaying -join ', ') -Actual ($r.Actual -join ', ') -Extra "$($r.ElapsedMs)ms"

    # Let frames settle so GPU memory baseline is steady before bounds and rest tests.
    Start-Sleep -Milliseconds 400
    $moves = Get-Movement $mon1.Rect
    Report-Check -Name '14.picture_moves' -Ok ($moves -gt 0.2) -Expected 'difference > 0.2' -Actual ('{0:F2}' -f $moves)

    # 12 (checked while all monitors are actively playing): NaptopWallpaper bounds match monitors
    $wpWins = @([NaptopLiveHelper]::FindNaptopWindows() | Where-Object { $_.ClassName -eq 'NaptopWallpaper' })
    $boundsOk = ($wpWins.Count -eq $monitors.Count)
    $actualRects = @()
    $expectedRects = @()
    for ($i = 0; $i -lt $monitors.Count; $i++) {
        $mr = $monitors[$i].Rect
        $expectedRects += "m$i=$mr"
        $hit = $wpWins | Where-Object {
            $_.Rect.Left -eq $mr.Left -and $_.Rect.Top -eq $mr.Top -and $_.Rect.Right -eq $mr.Right -and $_.Rect.Bottom -eq $mr.Bottom
        } | Select-Object -First 1
        if (-not $hit) { $boundsOk = $false }
    }
    foreach ($w in $wpWins) { $actualRects += $w.Rect.ToString() }
    Report-Check -Name '12.wallpaper_bounds' -Ok $boundsOk -Expected ($expectedRects -join ', ') -Actual ($actualRects -join ', ')

    # 2. One window covering monitor 1 work area -> m1 Resting, m2 Playing
    [void][NaptopLiveHelper]::ShowCoverWindow($mon1.Work.Left, $mon1.Work.Top, $mon1.Work.Right, $mon1.Work.Bottom, 255, $false)
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $m1RestM2Play -TimeoutMs 1500
    Report-Check -Name '2.single_cover_m1' -Ok $r.Matched -Expected ($m1RestM2Play -join ', ') -Actual ($r.Actual -join ', ') -Extra "$($r.ElapsedMs)ms"
    [NaptopLiveHelper]::CloseAllCoverWindows()
    $null = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1500

    # 3. Two snapped halves covering monitor 1 work area -> m1 Resting, m2 Playing
    $midX = [int](($mon1.Work.Left + $mon1.Work.Right) / 2)
    [void][NaptopLiveHelper]::ShowCoverWindow($mon1.Work.Left, $mon1.Work.Top, $midX, $mon1.Work.Bottom, 255, $false)
    [void][NaptopLiveHelper]::ShowCoverWindow($midX, $mon1.Work.Top, $mon1.Work.Right, $mon1.Work.Bottom, 255, $false)
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $m1RestM2Play -TimeoutMs 1500
    Report-Check -Name '3.split_halves_m1' -Ok $r.Matched -Expected ($m1RestM2Play -join ', ') -Actual ($r.Actual -join ', ') -Extra "$($r.ElapsedMs)ms"
    [NaptopLiveHelper]::CloseAllCoverWindows()
    $null = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1500

    # 4. 90% opaque window (alpha 230) covering monitor 1 -> stays Playing
    [void][NaptopLiveHelper]::ShowCoverWindow($mon1.Work.Left, $mon1.Work.Top, $mon1.Work.Right, $mon1.Work.Bottom, 230, $false)
    Start-Sleep -Milliseconds 600
    $actual = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    $ok = ($actual -join ',') -eq ($bothPlaying -join ',')
    Report-Check -Name '4.translucent_90pct_m1' -Ok $ok -Expected ($bothPlaying -join ', ') -Actual ($actual -join ', ')
    [NaptopLiveHelper]::CloseAllCoverWindows()
    Start-Sleep -Milliseconds 300

    # 5. Borderless fullscreen over monitor 1 including taskbar -> all monitors Resting
    [void][NaptopLiveHelper]::ShowCoverWindow($mon1.Rect.Left, $mon1.Rect.Top, $mon1.Rect.Right, $mon1.Rect.Bottom, 255, $true)
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothResting -TimeoutMs 1500
    $fgDesc = [NaptopLiveHelper]::DescribeForeground()
    Report-Check -Name '5.fullscreen_m1' -Ok $r.Matched -Expected ($bothResting -join ', ') -Actual ($r.Actual -join ', ') -Extra "$($r.ElapsedMs)ms fg=$fgDesc"
    [NaptopLiveHelper]::CloseAllCoverWindows()
    $null = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1500

    # 6. Start menu for 2s, then Task View for 2s -> stays Playing throughout
    $overlayOpen = $true
    [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_LWIN))
    Start-Sleep -Milliseconds 1000
    $startA = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    Start-Sleep -Milliseconds 1000
    $startB = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_ESCAPE))
    $overlayOpen = $false
    Start-Sleep -Milliseconds 400
    $startOk = (($startA -join ',') -eq ($bothPlaying -join ',')) -and (($startB -join ',') -eq ($bothPlaying -join ','))
    Report-Check -Name '6a.start_menu' -Ok $startOk -Expected ($bothPlaying -join ', ') -Actual ("1s=[$($startA -join ', ')] 2s=[$($startB -join ', ')]")

    $overlayOpen = $true
    [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_LWIN, [NaptopLiveHelper]::VK_TAB))
    Start-Sleep -Milliseconds 1000
    $tvA = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    Start-Sleep -Milliseconds 1000
    $tvB = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_ESCAPE))
    $overlayOpen = $false
    Start-Sleep -Milliseconds 400
    $tvOk = (($tvA -join ',') -eq ($bothPlaying -join ',')) -and (($tvB -join ',') -eq ($bothPlaying -join ','))
    Report-Check -Name '6b.task_view' -Ok $tvOk -Expected ($bothPlaying -join ', ') -Actual ("1s=[$($tvA -join ', ')] 2s=[$($tvB -join ', ')]")

    # 7. Cover monitor 1 for 12 seconds -> m1 rests and GPU_MB drops; m2 keeps playing
    $gpuBefore = Get-GpuDedicatedMb -ProcessId $proc.Id
    [void][NaptopLiveHelper]::ShowCoverWindow($mon1.Work.Left, $mon1.Work.Top, $mon1.Work.Right, $mon1.Work.Bottom, 255, $false)
    Start-Sleep -Milliseconds 12500
    $actualRest = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    $gpuAfter = Get-GpuDedicatedMb -ProcessId $proc.Id
    $restStatusOk = ($actualRest -join ',') -eq ($m1RestM2Play -join ',')
    $gpuDropped = ($gpuBefore -gt 0.0) -and ($gpuAfter -ge 0.0) -and ($gpuAfter -lt $gpuBefore)
    Report-Check -Name '7.rest_12s_gpu_drop' -Ok ($restStatusOk -and $gpuDropped) `
        -Expected ("$($m1RestM2Play -join ', '), GPU_MB < {0:F1}" -f $gpuBefore) `
        -Actual ("$($actualRest -join ', '), GPU_MB={0:F1} (before={1:F1})" -f $gpuAfter, $gpuBefore)

    # 8. Uncover monitor 1 -> Playing within 1 second
    [NaptopLiveHelper]::CloseAllCoverWindows()
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1000
    Report-Check -Name '8.uncover_resume_1s' -Ok ($r.Matched -and $r.ElapsedMs -le 1000) -Expected ("$($bothPlaying -join ', ') <= 1000ms") -Actual ("$($r.Actual -join ', ') in $($r.ElapsedMs)ms")

    # 9. Re-apply current Windows wallpaper via IDesktopWallpaper -> still Playing and windows still present
    $reapplyNote = [NaptopLiveHelper]::ReapplyCurrentWallpaper()
    Start-Sleep -Milliseconds 1500
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 2500
    $wpAfter = @([NaptopLiveHelper]::FindNaptopWindows() | Where-Object { $_.ClassName -eq 'NaptopWallpaper' })
    $reapplyOk = $r.Matched -and ($wpAfter.Count -eq $monitors.Count)
    Report-Check -Name '9.reapply_windows_wallpaper' -Ok $reapplyOk `
        -Expected ("$($bothPlaying -join ', '), $($monitors.Count) NaptopWallpaper windows") `
        -Actual ("$($r.Actual -join ', '), $($wpAfter.Count) NaptopWallpaper windows") `
        -Extra $reapplyNote

    # 10. set_paused(1), the picture stands still and stays, then set_paused(0)
    [void][NaptopLiveHelper]::PostMessage($bgHwnd, [NaptopLiveHelper]::WM_SET_PAUSED, [IntPtr]1, [IntPtr]::Zero)
    $rPause = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPaused -TimeoutMs 1500
    Start-Sleep -Milliseconds 300
    $frozen = Get-WallpaperPiece $mon1.Rect
    $movesPaused = Get-Movement $mon1.Rect
    $sinceP = [System.Diagnostics.Stopwatch]::StartNew()
    do {
        Start-Sleep -Milliseconds 500
        $gpuPaused = Get-GpuDedicatedMb -ProcessId $proc.Id
    } while ($gpuPaused -ne 0.0 -and $sinceP.ElapsedMilliseconds -lt 14000)
    $afterRest = [NaptopLiveHelper]::MeanDifference($frozen, (Get-WallpaperPiece $mon1.Rect))
    Report-Check -Name '15.paused_picture_stays' -Ok ($movesPaused -eq 0.0 -and $gpuPaused -eq 0.0 -and $afterRest -lt 4.0) `
        -Expected 'no movement, GPU_MB 0, same picture (< 4)' `
        -Actual ('movement={0:F2} GPU_MB={1:F1} difference={2:F2}' -f $movesPaused, $gpuPaused, $afterRest)
    [void][NaptopLiveHelper]::PostMessage($bgHwnd, [NaptopLiveHelper]::WM_SET_PAUSED, [IntPtr]0, [IntPtr]::Zero)
    $moving = Wait-Movement $mon1.Rect -TimeoutMs 1000
    $rResume = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1000
    Report-Check -Name '16.picture_moves_after_resume' -Ok $moving.Moved -Expected 'moving <= 1000ms' -Actual "moving=$($moving.Moved) after $($moving.ElapsedMs)ms"
    Report-Check -Name '10.set_paused_and_resume' -Ok ($rPause.Matched -and $rResume.Matched) `
        -Expected ("pause=[$($bothPaused -join ', ')] resume=[$($bothPlaying -join ', ')]") `
        -Actual ("pause=[$($rPause.Actual -join ', ')] resume=[$($rResume.Actual -join ', ')]")

    # 17. Win+D over a maximised window shows the wallpaper, a second Win+D hides it again
    [NaptopLiveHelper]::ShowMaximizedWindow($mon1.Work.Left, $mon1.Work.Top)
    $rMax = Wait-Statuses -BgHwnd $bgHwnd -Expected $m1RestM2Play -TimeoutMs 1500
    [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_LWIN, [NaptopLiveHelper]::VK_D))
    $rShown = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1000
    Start-Sleep -Milliseconds 500
    [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_LWIN, [NaptopLiveHelper]::VK_D))
    $rHidden = Wait-Statuses -BgHwnd $bgHwnd -Expected $m1RestM2Play -TimeoutMs 1500
    [NaptopLiveHelper]::CloseAllCoverWindows()
    $null = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1500
    Report-Check -Name '17.show_desktop' -Ok ($rMax.Matched -and $rShown.Matched -and $rHidden.Matched) `
        -Expected ("max=[$($m1RestM2Play -join ', ')] Win+D=[$($bothPlaying -join ', ')] again=[$($m1RestM2Play -join ', ')]") `
        -Actual ("max=[$($rMax.Actual -join ', ')] Win+D=[$($rShown.Actual -join ', ')] in $($rShown.ElapsedMs)ms again=[$($rHidden.Actual -join ', ')]")

    # 18. A game that changes the resolution: nothing is opened behind it, and the video is back soon after
    [void][NaptopLiveHelper]::ShowCoverWindow($mon1.Rect.Left, $mon1.Rect.Top, $mon1.Rect.Right, $mon1.Rect.Bottom, 255, $true)
    $null = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothResting -TimeoutMs 1500
    $size = (($mon1.Rect.Bottom - $mon1.Rect.Top) -shl 16) -bor ($mon1.Rect.Right - $mon1.Rect.Left)
    [void][NaptopLiveHelper]::PostMessage($bgHwnd, [NaptopLiveHelper]::WM_DISPLAYCHANGE, [IntPtr]32, [IntPtr]$size)
    Start-Sleep -Milliseconds 1500
    $gpuBehind = Get-GpuDedicatedMb -ProcessId $proc.Id
    $behind = Get-Statuses -BgHwnd $bgHwnd -Count $checkCount
    [NaptopLiveHelper]::CloseAllCoverWindows()
    Start-Sleep -Milliseconds 100 # until the cover is off the screen too
    $moving = Wait-Movement $mon1.Rect -TimeoutMs 1400
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $bothPlaying -TimeoutMs 1000
    Report-Check -Name '18.display_change_behind_fullscreen' `
        -Ok (($behind -join ',') -eq ($bothResting -join ',') -and $gpuBehind -eq 0.0 -and $r.Matched -and $moving.Moved) `
        -Expected ("$($bothResting -join ', ') GPU_MB=0, then $($bothPlaying -join ', ') and moving <= 1500ms") `
        -Actual ("$($behind -join ', ') GPU_MB={0:F1}, then $($r.Actual -join ', ') moving=$($moving.Moved) after $($moving.ElapsedMs + 100)ms" -f $gpuBehind)

    # 11. Non-existent video path on monitor 1 + reload -> m1 Missing, m2 Playing
    $mk2 = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop\Monitors')
    try {
        $mk2.SetValue($mon1.Id, 'C:\naptop-does-not-exist-live-check.mp4', [Microsoft.Win32.RegistryValueKind]::String)
    } finally { $mk2.Dispose() }
    [void][NaptopLiveHelper]::PostMessage($bgHwnd, [NaptopLiveHelper]::WM_RELOAD, [IntPtr]::Zero, [IntPtr]::Zero)
    $r = Wait-Statuses -BgHwnd $bgHwnd -Expected $m1MissingM2Play -TimeoutMs 2500
    Report-Check -Name '11.missing_path_reload' -Ok $r.Matched -Expected ($m1MissingM2Play -join ', ') -Actual ($r.Actual -join ', ') -Extra "$($r.ElapsedMs)ms"

    # Bonus sanity check: out-of-range monitor index returns 0 (NoReply)
    $badRaw = [NaptopLiveHelper]::QueryStatus($bgHwnd, 999)
    Report-Check -Name '13.bad_monitor_index' -Ok ($badRaw -eq 0) -Expected '0 (NoReply)' -Actual ("$badRaw ($([NaptopLiveHelper]::DecodeStatus($badRaw)))")
} finally {
    if ($overlayOpen) {
        try { [NaptopLiveHelper]::SendKeyChord([uint16[]]@([NaptopLiveHelper]::VK_ESCAPE)) } catch {}
    }
    try { [NaptopLiveHelper]::StopHost() } catch {}
    if ($proc -and -not $proc.HasExited) {
        $bg = [NaptopLiveHelper]::FindBackgroundWindow()
        if ($bg -ne [IntPtr]::Zero) {
            [void][NaptopLiveHelper]::PostMessage($bg, [NaptopLiveHelper]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        }
        if (-not $proc.WaitForExit(5000)) {
            Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        }
    }
    try { Restore-NaptopRegistry -Backup $regBackup } catch {}
    if ($minimized) {
        try { $shell.UndoMinimizeALL() } catch {}
        Start-Sleep -Milliseconds 400
        try { [void][NaptopLiveHelper]::ReopenWindows() } catch {}
    }
}

Write-Output ("Summary: {0} failure(s)" -f $script:Failures)
exit $script:Failures
