param(
    [string]$Exe = '',
    [string]$Video1 = '',
    [string]$Video2 = ''
)

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Drawing

$repoRoot = Split-Path -Parent $PSScriptRoot
if ([string]::IsNullOrWhiteSpace($Exe)) {
    $releaseExe = Join-Path $repoRoot 'target\release\naptop.exe'
    $debugExe = Join-Path $repoRoot 'target\debug\naptop.exe'
    if (Test-Path -LiteralPath $releaseExe) {
        $Exe = $releaseExe
    } elseif (Test-Path -LiteralPath $debugExe) {
        $Exe = $debugExe
    } else {
        throw 'naptop.exe not found in target\release or target\debug. Build it first.'
    }
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path

if ([string]::IsNullOrWhiteSpace($Video1)) {
    $name1 = "C$([char]0x1EA3)nh bi$([char]0x1EC3)n #1 100%.mp4"
    $Video1 = Join-Path $repoRoot ("target\samples\" + $name1)
}
if ([string]::IsNullOrWhiteSpace($Video2)) {
    $name2 = "d$([char]0x1ECD)c.mp4"
    $Video2 = Join-Path $repoRoot ("target\samples\" + $name2)
}
if (-not (Test-Path -LiteralPath $Video1) -or -not (Test-Path -LiteralPath $Video2)) {
    throw "Sample videos not found ($Video1, $Video2). Run tools/samples.ps1 first."
}
$Video1 = (Resolve-Path -LiteralPath $Video1).Path
$Video2 = (Resolve-Path -LiteralPath $Video2).Path

if (-not ('NaptopUiHelper' -as [type])) {
    Add-Type -Language CSharp -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Threading;

public static class NaptopUiHelper {
    public const uint WM_APP = 0x8000;
    public const uint WM_STATUS = WM_APP + 4;
    public const uint WM_CLOSE = 0x0010;
    private const uint SMTO_ABORTIFHUNG = 0x0002;
    private const uint MONITORINFOF_PRIMARY = 1;
    private const uint EDD_GET_DEVICE_INTERFACE_NAME = 1;
    private const uint PW_RENDERFULLCONTENT = 2;
    private const uint INPUT_KEYBOARD = 1;
    private const uint KEYEVENTF_KEYUP = 0x0002;
    private const uint KEYEVENTF_EXTENDEDKEY = 0x0001;

    public const int SW_MINIMIZE = 6;
    public const int SW_RESTORE = 9;

    public const ushort VK_TAB = 0x09;
    public const ushort VK_RETURN = 0x0D;
    public const ushort VK_LEFT = 0x25;
    public const ushort VK_RIGHT = 0x27;
    public const ushort VK_DELETE = 0x2E;

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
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
        public bool Primary;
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

    private delegate bool EnumMonitorsProc(IntPtr hMonitor, IntPtr hdcMonitor, ref RECT lprcMonitor, IntPtr dwData);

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
    public static IntPtr FindWindowByClass(string className) {
        return FindWindow(className, null);
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string className, string title);
    [DllImport("user32.dll")]
    private static extern IntPtr GetWindow(IntPtr hWnd, uint relation);
    [DllImport("user32.dll")]
    private static extern IntPtr GetDlgItem(IntPtr dialog, int id);
    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, string text);
    // Types into the "File name" box of the file dialog which this window opened, and presses its Open button.
    public static bool AnswerFileDialog(IntPtr owner, string names) {
        IntPtr dialog = IntPtr.Zero;
        do {
            dialog = FindWindowEx(IntPtr.Zero, dialog, "#32770", null);
        } while (dialog != IntPtr.Zero && GetWindow(dialog, 4) != owner);
        if (dialog == IntPtr.Zero) return false;
        IntPtr list = FindWindowEx(GetDlgItem(dialog, 1148), IntPtr.Zero, "ComboBox", null);
        IntPtr edit = list == IntPtr.Zero ? list : FindWindowEx(list, IntPtr.Zero, "Edit", null);
        if (edit == IntPtr.Zero || !IsWindowVisible(edit)) return false;
        SendMessage(edit, 0x000C, IntPtr.Zero, names);
        return PostMessage(dialog, 0x0111, (IntPtr)1, GetDlgItem(dialog, 1));
    }
    [DllImport("user32.dll")]
    public static extern bool IsWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    private static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);
    [DllImport("user32.dll")]
    private static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);
    [DllImport("kernel32.dll")]
    private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);
    [DllImport("user32.dll")]
    private static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")]
    private static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam, uint fuFlags, uint uTimeout, out IntPtr lpdwResult);
    [DllImport("user32.dll")]
    private static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

    public static void EnablePerMonitorV2Dpi() {
        try { SetProcessDpiAwarenessContext(new IntPtr(-4)); } catch {}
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

    public static void FocusWindow(IntPtr hwnd) {
        IntPtr prevFg = GetForegroundWindow();
        uint dummy;
        uint fgTid = prevFg != IntPtr.Zero ? GetWindowThreadProcessId(prevFg, out dummy) : 0;
        uint myTid = GetCurrentThreadId();
        bool attached = (fgTid != 0 && fgTid != myTid) && AttachThreadInput(myTid, fgTid, true);
        try {
            if (IsIconic(hwnd)) ShowWindow(hwnd, SW_RESTORE);
            BringWindowToTop(hwnd);
            SetForegroundWindow(hwnd);
        } finally {
            if (attached) AttachThreadInput(myTid, fgTid, false);
        }
    }

    public static void SendKey(ushort vk) {
        // Keys go to whatever is in front, and that must not be a game or a document of whoever uses this PC.
        if (GetForegroundWindow() != FindWindow("NaptopSettings", null))
            throw new InvalidOperationException("Another window is in front. Run this again when nobody uses the PC.");
        uint ext = (vk == VK_LEFT || vk == VK_RIGHT || vk == VK_DELETE) ? KEYEVENTF_EXTENDEDKEY : 0;
        var inputs = new INPUT[] {
            new INPUT { type = INPUT_KEYBOARD, u = new InputUnion { ki = new KEYBDINPUT { wVk = vk, dwFlags = ext } } },
            new INPUT { type = INPUT_KEYBOARD, u = new InputUnion { ki = new KEYBDINPUT { wVk = vk, dwFlags = ext | KEYEVENTF_KEYUP } } }
        };
        SendInput((uint)inputs.Length, inputs, Marshal.SizeOf(typeof(INPUT)));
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

    public static Point GetWindowPosition(IntPtr hwnd) {
        RECT r;
        GetWindowRect(hwnd, out r);
        return new Point(r.Left, r.Top);
    }

    public static bool CaptureWindowPng(IntPtr hwnd, string path) {
        RECT r;
        if (!GetWindowRect(hwnd, out r)) return false;
        int w = r.Right - r.Left;
        int h = r.Bottom - r.Top;
        if (w <= 0 || h <= 0) return false;
        using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                IntPtr hdc = g.GetHdc();
                bool ok = false;
                try {
                    ok = PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT);
                } finally {
                    g.ReleaseHdc(hdc);
                }
                if (!ok) {
                    g.CopyFromScreen(r.Left, r.Top, 0, 0, new Size(w, h));
                }
            }
            bmp.Save(path, ImageFormat.Png);
            return true;
        }
    }
}
"@
}

[NaptopUiHelper]::EnablePerMonitorV2Dpi()

$script:Failures = 0
function Report-Check {
    param(
        [string]$Name,
        [bool]$Ok,
        [string]$Expected,
        [string]$Actual
    )
    if ($Ok) {
        Write-Output "PASS $Name`: expected=[$Expected] actual=[$Actual]"
    } else {
        $script:Failures++
        Write-Output "FAIL $Name`: expected=[$Expected] actual=[$Actual]"
    }
}

function Backup-RegValue {
    param([string]$SubKey, [string]$ValueName)
    $entry = @{ Exists = $false; Kind = $null; Value = $null }
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($SubKey)
    if ($k) {
        try {
            if ($k.GetValueNames() -contains $ValueName) {
                $entry.Exists = $true
                $entry.Kind = $k.GetValueKind($ValueName)
                $entry.Value = $k.GetValue($ValueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            }
        } finally { $k.Dispose() }
    }
    return $entry
}

function Restore-RegValue {
    param([string]$SubKey, [string]$ValueName, $Backup)
    if (-not $Backup) { return }
    if ($Backup.Exists) {
        $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($SubKey)
        try {
            $k.SetValue($ValueName, $Backup.Value, $Backup.Kind)
        } finally { $k.Dispose() }
    } else {
        $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($SubKey, $true)
        if ($k) {
            try {
                if ($k.GetValueNames() -contains $ValueName) {
                    $k.DeleteValue($ValueName, $false)
                }
            } finally { $k.Dispose() }
        }
    }
}

function Backup-NaptopRegistry {
    $backup = @{
        RootExists = Test-Path -LiteralPath 'HKCU:\Software\Naptop'
        MonExists = Test-Path -LiteralPath 'HKCU:\Software\Naptop\Monitors'
        RootValues = @{}
        MonValues = @{}
        RunNaptop = Backup-RegValue -SubKey 'Software\Microsoft\Windows\CurrentVersion\Run' -ValueName 'Naptop'
        ApprovedNaptop = Backup-RegValue -SubKey 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' -ValueName 'Naptop'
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
    if (Test-Path -LiteralPath 'HKCU:\Software\Naptop') {
        Remove-Item -LiteralPath 'HKCU:\Software\Naptop' -Recurse -Force -ErrorAction SilentlyContinue
    }
    if ($Backup.RootExists) {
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
    Restore-RegValue -SubKey 'Software\Microsoft\Windows\CurrentVersion\Run' -ValueName 'Naptop' -Backup $Backup.RunNaptop
    Restore-RegValue -SubKey 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' -ValueName 'Naptop' -Backup $Backup.ApprovedNaptop
}

function Get-RegMonitorVideo {
    param([string]$MonId)
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Naptop\Monitors')
    if (-not $k) { return $null }
    try { return $k.GetValue($MonId, $null) } finally { $k.Dispose() }
}

function Get-RegLibrary {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Naptop')
    if (-not $k) { return @() }
    try {
        return @($k.GetValue('Library', @()))
    } finally { $k.Dispose() }
}

function Get-RegRunNaptop {
    $k = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    if (-not $k) { return $null }
    try { return $k.GetValue('Naptop', $null) } finally { $k.Dispose() }
}

function Wait-Until {
    param([scriptblock]$Cond, [int]$TimeoutMs = 2500, [int]$StepMs = 60)
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if (& $Cond) { return $true }
        Start-Sleep -Milliseconds $StepMs
    }
    return (& $Cond)
}

function Find-UiaByName {
    param($Root, [string]$Name)
    $cond = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name
    )
    return $Root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
}

function Invoke-UiaElement {
    param($Element)
    if ($null -eq $Element) { return $false }
    $pat = $null
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) {
        $pat.Toggle()
        return $true
    }
    if ($Element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) {
        $pat.Invoke()
        return $true
    }
    return $false
}

# Vietnamese UI labels encoded in pure ASCII for Windows PowerShell 5.1 safety.
$viWindows = "H$([char]0x00EC)nh n$([char]0x1EC1)n Windows"
$viAdd = "Th$([char]0x00EA)m video"
$viAutostart = "Kh$([char]0x1EDF)i $([char]0x0111)$([char]0x1ED9)ng c$([char]0x00F9)ng Windows"
$viPauseAll = "T$([char]0x1EA1)m d$([char]0x1EEB)ng t$([char]0x1EA5)t c$([char]0x1EA3)"
$viResumeAll = "Ch$([char]0x1EA1)y ti$([char]0x1EBF)p"
$enLangButton = "English"
$viLangButton = "Ti$([char]0x1EBF)ng Vi$([char]0x1EC7)t"
$stem1 = [System.IO.Path]::GetFileNameWithoutExtension($Video1)
$stem2 = [System.IO.Path]::GetFileNameWithoutExtension($Video2)

$monitors = [NaptopUiHelper]::GetMonitors()
if ($monitors.Count -eq 0) { throw 'No display monitors detected.' }
$mon0 = $monitors[0]

$preExistingPids = @(Get-Process -Name 'naptop' -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
$shell = New-Object -ComObject Shell.Application
$regBackup = $null
$minimized = $false
$settingsHwnd = [IntPtr]::Zero
$bgHwnd = [IntPtr]::Zero

try {
    $regBackup = Backup-NaptopRegistry

    if (Test-Path -LiteralPath 'HKCU:\Software\Naptop') {
        Remove-Item -LiteralPath 'HKCU:\Software\Naptop' -Recurse -Force -ErrorAction SilentlyContinue
    }
    $appKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop')
    try {
        $appKey.SetValue('Library', [string[]]@($Video1, $Video2), [Microsoft.Win32.RegistryValueKind]::MultiString)
        $appKey.SetValue('Language', 'vi', [Microsoft.Win32.RegistryValueKind]::String)
    } finally { $appKey.Dispose() }

    $monKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop\Monitors')
    try {
        $monKey.SetValue($mon0.Id, $Video1, [Microsoft.Win32.RegistryValueKind]::String)
    } finally { $monKey.Dispose() }

    Restore-RegValue -SubKey 'Software\Microsoft\Windows\CurrentVersion\Run' -ValueName 'Naptop' -Backup @{ Exists = $false }
    Restore-RegValue -SubKey 'Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run' -ValueName 'Naptop' -Backup @{ Exists = $false }

    $shell.MinimizeAll()
    $minimized = $true
    Start-Sleep -Milliseconds 500

    $settingsProc = Start-Process -FilePath $Exe -PassThru

    $foundBoth = Wait-Until -TimeoutMs 8000 -Cond {
        $script:settingsHwnd = [NaptopUiHelper]::FindWindowByClass('NaptopSettings')
        $script:bgHwnd = [NaptopUiHelper]::FindWindowByClass('NaptopBackground')
        ($script:settingsHwnd -ne [IntPtr]::Zero) -and ($script:bgHwnd -ne [IntPtr]::Zero)
    }
    Report-Check -Name '1.window_and_background' -Ok $foundBoth -Expected 'NaptopSettings and NaptopBackground found' -Actual ("settings=0x{0:X} bg=0x{1:X} exited={2}" -f $settingsHwnd.ToInt64(), $bgHwnd.ToInt64(), $settingsProc.HasExited)
    if (-not $foundBoth) { exit $script:Failures }

    # Wait for background to start playing and thumbnails to populate.
    $null = Wait-Until -TimeoutMs 4000 -Cond {
        [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0)) -eq 'Playing'
    }
    Start-Sleep -Milliseconds 900

    $root = [System.Windows.Automation.AutomationElement]::FromHandle($settingsHwnd)
    $null = Wait-Until -TimeoutMs 3500 -Cond {
        $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        $all.Count -ge 4
    }

    # Save live window picture to target/ui/live.png
    $outDir = Join-Path $repoRoot 'target\ui'
    if (-not (Test-Path -LiteralPath $outDir)) {
        New-Item -ItemType Directory -Path $outDir -Force | Out-Null
    }
    $livePng = Join-Path $outDir 'live.png'
    $captured = [NaptopUiHelper]::CaptureWindowPng($settingsHwnd, $livePng) -and (Test-Path -LiteralPath $livePng)
    Report-Check -Name '2.screenshot_saved' -Ok $captured -Expected 'target/ui/live.png created' -Actual ("captured=$captured")

    # 12. The main button has the accent colour chosen in Windows (its hue; Slint picks the brightness)
    $palette = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent' -ErrorAction SilentlyContinue).AccentPalette
    $addButton = Find-UiaByName -Root $root -Name $viAdd
    if ($null -eq $palette -or $palette.Length -lt 16 -or $null -eq $addButton) {
        Report-Check -Name '12.accent_color' -Ok ($null -ne $addButton) -Expected 'the button and AccentPalette' -Actual 'no accent colour set, skipped'
    } else {
        $accent = [System.Drawing.Color]::FromArgb($palette[12], $palette[13], $palette[14])
        $windowAt = [NaptopUiHelper]::GetWindowPosition($settingsHwnd)
        $box = $addButton.Current.BoundingRectangle
        $shot = New-Object System.Drawing.Bitmap($livePng)
        try { $shown = $shot.GetPixel([int]($box.Left + 6 - $windowAt.X), [int]($box.Top + $box.Height / 2 - $windowAt.Y)) } finally { $shot.Dispose() }
        $apart = [Math]::Abs($accent.GetHue() - $shown.GetHue())
        $apart = [Math]::Min($apart, 360 - $apart)
        $grey = $accent.GetSaturation() -lt 0.1
        Report-Check -Name '12.accent_color' -Ok ($grey -or $apart -le 20) -Expected ('hue of #{0:X6} within 20 degrees' -f ($accent.ToArgb() -band 0xFFFFFF)) `
            -Actual ('#{0:X6}, {1:F0} degrees apart, accent is grey: {2}' -f ($shown.ToArgb() -band 0xFFFFFF), $apart, $grey)
    }

    # 3. Every interactive / keyboard-focusable control has a non-empty Name
    $interactiveTypes = @(
        [System.Windows.Automation.ControlType]::Button,
        [System.Windows.Automation.ControlType]::ListItem,
        [System.Windows.Automation.ControlType]::CheckBox,
        [System.Windows.Automation.ControlType]::TabItem,
        [System.Windows.Automation.ControlType]::Hyperlink,
        [System.Windows.Automation.ControlType]::MenuItem,
        [System.Windows.Automation.ControlType]::RadioButton,
        [System.Windows.Automation.ControlType]::ComboBox,
        [System.Windows.Automation.ControlType]::Edit,
        [System.Windows.Automation.ControlType]::Slider
    )
    $allElems = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $checkedControls = 0
    $unnamed = @()
    foreach ($el in $allElems) {
        $ct = $el.Current.ControlType
        $isInteractive = $interactiveTypes -contains $ct
        $isFocusable = $el.Current.IsKeyboardFocusable -and ($ct -ne [System.Windows.Automation.ControlType]::Window) -and ($ct -ne [System.Windows.Automation.ControlType]::Pane)
        if ($el.Current.IsControlElement -and ($isInteractive -or $isFocusable)) {
            $checkedControls++
            if ([string]::IsNullOrWhiteSpace($el.Current.Name)) {
                $unnamed += "$($ct.ProgrammaticName)(id=$($el.Current.AutomationId))"
            }
        }
    }
    $namesOk = ($checkedControls -ge 6) -and ($unnamed.Count -eq 0)
    Report-Check -Name '3.every_control_has_name' -Ok $namesOk -Expected '>=6 named controls, 0 unnamed' -Actual ("checked=$checkedControls unnamed=[$($unnamed -join ', ')]")

    # 4. Tab and arrow keys reach every tile, Enter chooses tile 2 (Video2)
    [NaptopUiHelper]::FocusWindow($settingsHwnd)
    Start-Sleep -Milliseconds 250

    $reachedTile0 = $false
    for ($i = 0; $i -lt 15; $i++) {
        [NaptopUiHelper]::SendKey([NaptopUiHelper]::VK_TAB)
        Start-Sleep -Milliseconds 100
        $foc = [System.Windows.Automation.AutomationElement]::FocusedElement
        if ($foc -and $foc.Current.ControlType -eq [System.Windows.Automation.ControlType]::ListItem) {
            $reachedTile0 = $true
            break
        }
    }
    $visited = @()
    if ($reachedTile0) {
        $foc = [System.Windows.Automation.AutomationElement]::FocusedElement
        if ($foc) { $visited += $foc.Current.Name }

        # Right -> tile 1, Right -> tile 2, Left -> tile 1, Right -> tile 2
        foreach ($vk in @([NaptopUiHelper]::VK_RIGHT, [NaptopUiHelper]::VK_RIGHT, [NaptopUiHelper]::VK_LEFT, [NaptopUiHelper]::VK_RIGHT)) {
            [NaptopUiHelper]::SendKey($vk)
            Start-Sleep -Milliseconds 120
            $foc = [System.Windows.Automation.AutomationElement]::FocusedElement
            if ($foc -and $foc.Current.ControlType -eq [System.Windows.Automation.ControlType]::ListItem) {
                $visited += $foc.Current.Name
            }
        }
    }
    $sawWin = ($visited | Where-Object { $_ -like "*$viWindows*" }).Count -gt 0
    $sawV1 = ($visited | Where-Object { $_ -like "*$stem1*" }).Count -gt 0
    $sawV2 = ($visited | Where-Object { $_ -like "*$stem2*" }).Count -gt 0
    $navOk = $sawWin -and $sawV1 -and $sawV2
    Report-Check -Name '4.keyboard_reaches_every_tile' -Ok $navOk -Expected "visited [$viWindows, $stem1, $stem2]" -Actual ("visited=[$($visited -join ' | ')]")

    # Press Enter on tile 2 (Video2)
    [NaptopUiHelper]::SendKey([NaptopUiHelper]::VK_RETURN)
    $choseReg = Wait-Until -TimeoutMs 2500 -Cond {
        (Get-RegMonitorVideo -MonId $mon0.Id) -ieq $Video2
    }
    $choseStatus = Wait-Until -TimeoutMs 3500 -Cond {
        [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0)) -eq 'Playing'
    }
    $actualMonReg = Get-RegMonitorVideo -MonId $mon0.Id
    $actualBgSt = [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0))
    Report-Check -Name '5.enter_chooses_tile' -Ok ($choseReg -and $choseStatus) -Expected "reg=$Video2 status=Playing" -Actual "reg=$actualMonReg status=$actualBgSt"

    # 6. Pause and Resume
    $pauseBtn = Find-UiaByName -Root $root -Name $viPauseAll
    $pausedClick = Invoke-UiaElement -Element $pauseBtn
    $pausedOk = $pausedClick -and (Wait-Until -TimeoutMs 2500 -Cond {
        [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0)) -eq 'UserPaused+paused'
    })
    $stPaused = [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0))

    $resumeBtn = $null
    $null = Wait-Until -TimeoutMs 2000 -Cond {
        $script:resumeBtn = Find-UiaByName -Root $root -Name $viResumeAll
        $null -ne $script:resumeBtn
    }
    $resumedClick = Invoke-UiaElement -Element $resumeBtn
    $resumedOk = $resumedClick -and (Wait-Until -TimeoutMs 2500 -Cond {
        [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0)) -eq 'Playing'
    })
    $stResumed = [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0))
    Report-Check -Name '6.pause_and_resume' -Ok ($pausedOk -and $resumedOk) -Expected 'UserPaused+paused then Playing' -Actual "paused=$stPaused resumed=$stResumed"

    # 7. Removing a video (tile 2, currently assigned to mon0) updates registry and background status -> Off
    [NaptopUiHelper]::FocusWindow($settingsHwnd)
    Start-Sleep -Milliseconds 150
    $focusedV2 = $false
    for ($i = 0; $i -lt 20; $i++) {
        $foc = [System.Windows.Automation.AutomationElement]::FocusedElement
        if ($foc -and $foc.Current.ControlType -eq [System.Windows.Automation.ControlType]::ListItem -and $foc.Current.Name -like "*$stem2*") {
            $focusedV2 = $true
            break
        }
        [NaptopUiHelper]::SendKey([NaptopUiHelper]::VK_TAB)
        Start-Sleep -Milliseconds 80
    }
    if ($focusedV2) {
        [NaptopUiHelper]::SendKey([NaptopUiHelper]::VK_DELETE)
    }
    $removedReg = Wait-Until -TimeoutMs 2500 -Cond {
        $lib = @(Get-RegLibrary)
        $mv = Get-RegMonitorVideo -MonId $mon0.Id
        ($lib.Count -eq 1) -and ($lib[0] -ieq $Video1) -and ([string]::IsNullOrEmpty($mv))
    }
    $removedBg = Wait-Until -TimeoutMs 2500 -Cond {
        [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0)) -eq 'Off'
    }
    $libNow = (Get-RegLibrary) -join '; '
    $monNow = Get-RegMonitorVideo -MonId $mon0.Id
    $stNow = [NaptopUiHelper]::DecodeStatus([NaptopUiHelper]::QueryStatus($bgHwnd, 0))
    Report-Check -Name '7.remove_video' -Ok ($focusedV2 -and $removedReg -and $removedBg) -Expected "focusedV2=True lib=[$Video1] mon=empty status=Off" -Actual "focusedV2=$focusedV2 lib=[$libNow] mon=[$monNow] status=$stNow"

    # 8. Autostart on and off updates real Run value
    $expectedRun = "`"$Exe`" --background"
    $autoSwitch = Find-UiaByName -Root $root -Name $viAutostart
    $onClick = Invoke-UiaElement -Element $autoSwitch
    $onOk = $onClick -and (Wait-Until -TimeoutMs 2000 -Cond { (Get-RegRunNaptop) -eq $expectedRun })
    $runOnVal = Get-RegRunNaptop

    $offClick = Invoke-UiaElement -Element $autoSwitch
    $offOk = $offClick -and (Wait-Until -TimeoutMs 2000 -Cond { $null -eq (Get-RegRunNaptop) })
    $runOffVal = Get-RegRunNaptop
    Report-Check -Name '8.autostart_on_and_off' -Ok ($onOk -and $offOk) -Expected "on=[$expectedRun] off=[null]" -Actual "on=[$runOnVal] off=[$runOffVal]"

    # 9. Language switch changes control names
    $hasViBefore = ($null -ne (Find-UiaByName -Root $root -Name $viAdd))
    $langBtn = Find-UiaByName -Root $root -Name $enLangButton
    $langClick = Invoke-UiaElement -Element $langBtn
    $langSwitched = $langClick -and (Wait-Until -TimeoutMs 2500 -Cond {
        ($null -ne (Find-UiaByName -Root $root -Name 'Add video')) -and
        ($null -ne (Find-UiaByName -Root $root -Name 'Start with Windows')) -and
        ($null -ne (Find-UiaByName -Root $root -Name $viLangButton))
    })
    Report-Check -Name '9.language_switch' -Ok ($hasViBefore -and $langSwitched) -Expected "before=$viAdd after=[Add video, Start with Windows, $viLangButton]" -Actual "hasViBefore=$hasViBefore switched=$langSwitched"

    # 13. Three files at once: the good ones join the library and one is shown at once, the broken one is named
    $folder = Split-Path -Parent $Video1
    $good = @((Join-Path $folder '60.mp4'), (Join-Path $folder 'still.mp4'))
    $broken = "h$([char]0x1ECF)ng.mp4"
    [void](Invoke-UiaElement -Element (Find-UiaByName -Root $root -Name 'Add video'))
    $typed = (@($good + (Join-Path $folder $broken)) | ForEach-Object { "`"$_`"" }) -join ' '
    $answered = Wait-Until -TimeoutMs 8000 -Cond { [NaptopUiHelper]::AnswerFileDialog($settingsHwnd, $typed) }
    $banner = $null
    if ($answered) {
        $null = Wait-Until -TimeoutMs 8000 -Cond {
            $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
            $script:banner = $all | ForEach-Object { $_.Current.Name } | Where-Object { $_ -like "*$broken*" } | Select-Object -First 1
            $null -ne $script:banner
        }
    }
    $libNow = @(Get-RegLibrary)
    $monNow = Get-RegMonitorVideo -MonId $mon0.Id
    $joined = @($good | Where-Object { $libNow -contains $_ }).Count -eq 2 -and @($libNow -like "*$broken").Count -eq 0
    Report-Check -Name '13.add_three_files' -Ok ($joined -and ($good -contains $monNow) -and $null -ne $banner) -Expected "library has [$($good -join '; ')] and not $broken, shown=one of the new ones, message about $broken" -Actual "dialog=$answered library=[$($libNow -join '; ')] shown=$monNow message=$banner"

    # 10. Second start brings same window to front and leaves no extra process
    [void][NaptopUiHelper]::ShowWindow($settingsHwnd, [NaptopUiHelper]::SW_MINIMIZE)
    $null = Wait-Until -TimeoutMs 1500 -Cond { [NaptopUiHelper]::IsIconic($settingsHwnd) }
    $secondProc = Start-Process -FilePath $Exe -PassThru
    $secondExited = $secondProc.WaitForExit(4000)
    $broughtFront = Wait-Until -TimeoutMs 2500 -Cond {
        (-not [NaptopUiHelper]::IsIconic($settingsHwnd)) -and ([NaptopUiHelper]::GetForegroundWindow() -eq $settingsHwnd)
    }
    $ourProcsAfterSecond = @(Get-Process -Name 'naptop' -ErrorAction SilentlyContinue | Where-Object { $preExistingPids -notcontains $_.Id })
    $secondOk = $secondExited -and $broughtFront -and ($ourProcsAfterSecond.Count -eq 2)
    Report-Check -Name '10.single_instance_brings_to_front' -Ok $secondOk -Expected 'second exits, window foreground, 2 processes' -Actual ("exited=$secondExited iconic=$([NaptopUiHelper]::IsIconic($settingsHwnd)) fgMatch=$([NaptopUiHelper]::GetForegroundWindow() -eq $settingsHwnd) procs=$($ourProcsAfterSecond.Count)")

    # 11. Closing the settings window leaves only the background process
    [void][NaptopUiHelper]::PostMessage($settingsHwnd, [NaptopUiHelper]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    $settingsExited = $settingsProc.WaitForExit(4000)
    $bgStillAlive = [NaptopUiHelper]::IsWindow($bgHwnd)
    $ourProcsAfterClose = @(Get-Process -Name 'naptop' -ErrorAction SilentlyContinue | Where-Object { $preExistingPids -notcontains $_.Id })
    $closeOk = $settingsExited -and $bgStillAlive -and ($ourProcsAfterClose.Count -eq 1)
    Report-Check -Name '11.close_leaves_background_only' -Ok $closeOk -Expected 'settings exited, bg alive, 1 process' -Actual ("exited=$settingsExited bgAlive=$bgStillAlive procs=$($ourProcsAfterClose.Count)")
}
finally {
    # Cleanly close NaptopSettings and NaptopBackground that we started
    $sHwnd = [NaptopUiHelper]::FindWindowByClass('NaptopSettings')
    if ($sHwnd -ne [IntPtr]::Zero) {
        [void][NaptopUiHelper]::PostMessage($sHwnd, [NaptopUiHelper]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    }
    $bHwnd = [NaptopUiHelper]::FindWindowByClass('NaptopBackground')
    if ($bHwnd -ne [IntPtr]::Zero) {
        [void][NaptopUiHelper]::PostMessage($bHwnd, [NaptopUiHelper]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
    }
    $null = Wait-Until -TimeoutMs 3500 -Cond {
        @(Get-Process -Name 'naptop' -ErrorAction SilentlyContinue | Where-Object { $preExistingPids -notcontains $_.Id }).Count -eq 0
    }
    $leftover = @(Get-Process -Name 'naptop' -ErrorAction SilentlyContinue | Where-Object { $preExistingPids -notcontains $_.Id })
    foreach ($p in $leftover) {
        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
    }

    Restore-NaptopRegistry -Backup $regBackup
    if ($minimized) {
        $shell.UndoMinimizeALL()
    }
}

exit $script:Failures
