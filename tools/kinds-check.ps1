# Plays every kind of wallpaper behind the icons of one display and looks for flashes, pauses that do
# not hold, and processes that stay. Unlike live-check.ps1 it touches no windows and no keys: it looks at
# the desktop through a small window of its own, so the PC can be in use. Needs a debug build, a release
# build ignores NAPTOP_SEE_ALL.
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\debug\naptop.exe'),
    [string[]]$Only = @()
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path -LiteralPath $Exe).Path

Add-Type -ReferencedAssemblies System.Drawing, System.Windows.Forms -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

// A window that shows what Windows draws behind all other windows, and a thread that watches it.
public class Eye : Form {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] struct PROPS {
        public int flags; public RECT dst, src; public byte opacity;
        [MarshalAs(UnmanagedType.Bool)] public bool visible;
        [MarshalAs(UnmanagedType.Bool)] public bool clientOnly;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string n);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterWindowMessage(string n);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
    [DllImport("dwmapi.dll")] static extern int DwmRegisterThumbnail(IntPtr dest, IntPtr src, out IntPtr t);
    [DllImport("dwmapi.dll")] static extern int DwmUpdateThumbnailProperties(IntPtr t, ref PROPS p);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    const int W = 640;
    static int H;
    static Eye eye;
    static Thread ui, watch;
    static volatile bool stop;
    static readonly object gate = new object();
    static readonly Stopwatch clock = Stopwatch.StartNew();
    static double worst, moved, seen;
    static int moves, looks;
    static string color = "";
    static double[] first = new double[4];
    static byte[] last;
    static Bitmap bad;
    static Rectangle display;

    Eye() {
        H = W * display.Height / display.Width;
        FormBorderStyle = FormBorderStyle.None;
        StartPosition = FormStartPosition.Manual;
        Bounds = new Rectangle(display.Right - W - 40, display.Bottom - H - 120, W, H);
        ShowInTaskbar = false;
        TopMost = true;
    }
    protected override bool ShowWithoutActivation { get { return true; } }
    protected override CreateParams CreateParams {
        get { var c = base.CreateParams; c.ExStyle |= 0x08000088; return c; }
    }
    protected override void OnShown(EventArgs e) {
        base.OnShown(e);
        Look();
    }
    // Explorer may have made its window anew.
    void Look() {
        IntPtr t, desk = FindWindow("Progman", null);
        RECT r;
        GetWindowRect(desk, out r);
        if (DwmRegisterThumbnail(Handle, desk, out t) != 0) return;
        int x = display.Left - r.L, y = display.Top - r.T;
        var p = new PROPS {
            flags = 1 | 2 | 8, visible = true,
            dst = new RECT { R = W, B = H },
            src = new RECT { L = x, T = y, R = x + display.Width, B = y + display.Height }
        };
        DwmUpdateThumbnailProperties(t, ref p);
    }

    public static void Open(int left, int top, int width, int height) {
        display = new Rectangle(left, top, width, height);
        ui = new Thread(() => { eye = new Eye(); Application.Run(eye); });
        ui.SetApartmentState(ApartmentState.STA);
        ui.IsBackground = true;
        ui.Start();
        Thread.Sleep(700);
        watch = new Thread(Watch);
        watch.IsBackground = true;
        watch.Start();
    }
    public static void Shut() {
        stop = true;
        watch.Join(2000);
        eye.BeginInvoke(new Action(() => eye.Close()));
        ui.Join(2000);
    }

    // The last rows of the display lie behind the taskbar, where no icon can be. The test wallpapers have
    // three fields there: always green, a colour of their own, and something that moves.
    static void Watch() {
        int h = Math.Max(4, H / 40), y = H - h - 1;
        using (var bmp = new Bitmap(W, h, PixelFormat.Format32bppRgb))
        using (var g = Graphics.FromImage(bmp)) {
            while (!stop) {
                DwmFlush();
                g.CopyFromScreen(display.Right - W - 40, display.Bottom - H - 120 + y, 0, 0, bmp.Size);
                double now = clock.Elapsed.TotalMilliseconds;
                var data = bmp.LockBits(new Rectangle(0, 0, W, h), ImageLockMode.ReadOnly, bmp.PixelFormat);
                var px = new byte[data.Stride * h];
                Marshal.Copy(data.Scan0, px, 0, px.Length);
                bmp.UnlockBits(data);
                int green = 0, all = 0, change = 0;
                for (int row = 0; row < h; row++) {
                    int at = row * data.Stride;
                    for (int x = 8; x < W / 4 - 8; x++, all++) {
                        int i = at + x * 4;
                        if (px[i + 1] > 140 && px[i] < 70 && px[i + 2] < 70) green++;
                    }
                    for (int x = W / 2 + 8; last != null && x < W; x++) {
                        int i = at + x * 4;
                        if (Math.Abs(px[i + 1] - last[i + 1]) > 24) change++;
                    }
                }
                int m = (h / 2) * data.Stride + (W * 3 / 8) * 4;
                string c = Called(px[m + 2], px[m + 1], px[m]);
                lock (gate) {
                    last = px;
                    looks++;
                    double part = (double)green / all;
                    if (part < worst) {
                        worst = part;
                        if (part < 0.98) { if (bad != null) bad.Dispose(); bad = Shot(); }
                    }
                    if (change > 4) { moves++; if (moved < 0) moved = now; }
                    if (c != color) { color = c; seen = now; }
                }
            }
        }
    }
    static string Called(int r, int g, int b) {
        bool R = r > 140, G = g > 140, B = b > 140;
        if (R && G && B) return "white";
        if (R && G) return "yellow";
        if (R && B) return "pink";
        if (G && B) return "cyan";
        return R ? "red" : G ? "green" : B ? "blue" : "none";
    }
    static Bitmap Shot() {
        var all = new Bitmap(W, H, PixelFormat.Format32bppRgb);
        using (var g = Graphics.FromImage(all))
            g.CopyFromScreen(display.Right - W - 40, display.Bottom - H - 120, 0, 0, all.Size);
        return all;
    }
    public static void Save(string file) { using (var b = Shot()) b.Save(file, ImageFormat.Png); }
    public static bool SaveBad(string file) {
        lock (gate) { if (bad == null) return false; bad.Save(file, ImageFormat.Png); return true; }
    }

    static double mark;
    // Everything below counts from here.
    public static void Mark() {
        lock (gate) { mark = clock.Elapsed.TotalMilliseconds; worst = 1; moved = -1; moves = 0; looks = 0; }
    }
    // The smallest part of the green field that was green.
    public static double Green { get { lock (gate) return worst; } }
    public static int Moves { get { lock (gate) return moves; } }
    public static int Looks { get { lock (gate) return looks; } }
    static int Wait(int most, Func<double> when) {
        while (true) {
            lock (gate) {
                double t = when();
                if (t >= 0) return (int)Math.Max(0, t - mark);
                if (clock.Elapsed.TotalMilliseconds - mark > most) return -1;
            }
            Thread.Sleep(5);
        }
    }
    public static int WaitMove(int most) { return Wait(most, () => moved); }
    public static int WaitColor(string name, int most) { return Wait(most, () => color == name ? seen : -1); }
    public static string Color { get { lock (gate) return color; } }

    static IntPtr Background { get { return FindWindow("NaptopBackground", null); } }
    public static bool Runs { get { return Background != IntPtr.Zero; } }
    public static void Post(uint message, int value) { PostMessage(Background, message, (IntPtr)value, IntPtr.Zero); }
    public static void PostNamed(string name) { PostMessage(Background, RegisterWindowMessage(name), IntPtr.Zero, IntPtr.Zero); }
    public static string Status(int display) {
        IntPtr r;
        if (SendMessageTimeout(Background, 0x8004, (IntPtr)display, IntPtr.Zero, 2, 1000, out r) == IntPtr.Zero) return "silent";
        string[] names = { "none", "Off", "Playing", "Resting", "Paused", "Missing", "Failed", "Unsupported" };
        return names[(int)(r.ToInt64() & 7)];
    }
}
"@
[void][Eye]::SetProcessDpiAwarenessContext([IntPtr]-4)
Add-Type -AssemblyName System.Windows.Forms

$screen = [System.Windows.Forms.Screen]::AllScreens | Where-Object { -not $_.Primary } | Select-Object -First 1
if (-not $screen) { $screen = [System.Windows.Forms.Screen]::PrimaryScreen }
$at = $screen.Bounds
$width = $at.Width
$height = $at.Height

$failures = 0
function Check([string]$What, [bool]$Ok, [string]$Found) {
    if ($Ok) { "ok    $What  $Found" } else { $script:failures++; "WRONG $What  $Found" }
}

# --- the wallpapers -------------------------------------------------------------------------------

$work = Join-Path $repo 'target\test-files\kinds'
$home0 = Join-Path $env:LOCALAPPDATA 'Naptop'
$hadHome = Test-Path -LiteralPath $home0
$own = Join-Path $home0 'Wallpapers\kinds-check'
$utf8 = New-Object System.Text.UTF8Encoding $false
function Put([string]$File, [string]$Text) {
    [void](New-Item -ItemType Directory -Force (Split-Path -Parent $File))
    [IO.File]::WriteAllText($File, $Text, $utf8)
}

$videoFile = Join-Path $work 'video.mp4'
$backFile = Join-Path $work 'back.mp4'
[void](New-Item -ItemType Directory -Force $work)
# 4 % of the height at the bottom hold the three fields.
$band = [int]($height * 0.06)
$q = [int]($width / 4)
$box = {
    param($color)
    "drawbox=x=0:y=ih-${band}:w=${q}:h=${band}:color=0x00C000:t=fill,drawbox=x=${q}:y=ih-${band}:w=${q}:h=${band}:color=${color}:t=fill"
}
foreach ($v in @(@($videoFile, '0xFF0000'), @($backFile, '0xFFFFFF'))) {
    if (Test-Path -LiteralPath $v[0]) { continue }
    & ffmpeg -hide_banner -loglevel error -y -f lavfi -i "color=0x203040:s=${width}x${height}:r=30:d=4" `
        -f lavfi -i "color=white:s=120x${band}:r=30:d=4" -filter_complex `
        "[0]$(& $box $v[1])[a];[a][1]overlay=x='$($q * 2)+mod(t*600\,$($q * 2 - 120))':y=H-h" `
        -c:v libx264 -pix_fmt yuv420p -preset veryfast $v[0]
    if ($LASTEXITCODE) { throw 'ffmpeg failed' }
}

$scene = Join-Path $own 'scene\naptop.json'
$design = @'
{ "naptop": 1, "title": "Kinds check", "script": "script.js", "layers": [
  { "name": "back", "type": "color", "color": "#203040" },
  { "name": "green", "type": "color", "color": "#00C000", "x": 12.5, "y": 97, "width": 25, "size": 6 },
  { "name": "own", "type": "color", "color": "OWN", "x": 37.5, "y": 97, "width": 25, "size": 6 },
  { "name": "mark", "type": "color", "color": "#FFFFFF", "x": 60, "y": 97, "width": 6, "size": 6 } ] }
'@
$script = 'export function update() { layer("mark").x = 55 + (time.passed * 20) % 40; }'
Put $scene $design.Replace('OWN', '#0000FF')
Put (Join-Path $own 'scene\script.js') $script

$page = Join-Path $own 'page\index.html'
$html = @'
<!doctype html><meta charset="utf-8"><title>Kinds check</title><style>
html, body { margin: 0; height: 100%; overflow: hidden; BACK }
div { position: fixed; bottom: 0; height: 6%; }
@keyframes go { from { left: 50% } to { left: 94% } }
</style><div style="left:0;width:25%;background:#00C000"></div>
<div style="left:25%;width:25%;background:OWN"></div>
<div style="width:6%;background:#fff;animation:go 2s linear infinite"></div>
'@
Put $page $html.Replace('OWN', '#FFFF00').Replace('BACK', 'background:#203040')
# Lets the video behind it through, also at the green field.
$glass = Join-Path $own 'glass\index.html'
Put $glass ($html.Replace('OWN', '#FF00FF').Replace('BACK', '') -replace '<div style="left:0.*?</div>', '')
# The same once more, for layers on top that hide the second field. All the rest has to shine through.
$top = Join-Path $own 'top\naptop.json'
Put $top '{ "naptop": 1, "title": "On top", "layers": [ { "name": "own", "type": "color", "color": "#00FFFF", "x": 37.5, "y": 97, "width": 25, "size": 6 } ] }'
$scene2 = Join-Path $own 'scene 2\naptop.json'
Put $scene2 $design.Replace('OWN', '#0000FF')
Put (Join-Path $own 'scene 2\script.js') $script
$page2 = Join-Path $own 'page 2\index.html'
Put $page2 $html.Replace('OWN', '#FFFF00').Replace('BACK', 'background:#203040')

# --- the settings ---------------------------------------------------------------------------------

$key = 'HKCU:\Software\Naptop'
if (Test-Path $key) { throw 'Naptop is in use on this PC. This check would change its settings.' }
if ([Eye]::Runs) { throw 'Naptop is running.' }

Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class Displays {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct D {
        public int cb;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string Name;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Text;
        public uint Flags;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Id;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Key;
    }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern bool EnumDisplayDevices(string n, uint i, ref D d, uint f);
    public static string Id(string name) {
        var d = new D(); d.cb = Marshal.SizeOf(typeof(D));
        return EnumDisplayDevices(name, 0, ref d, 1) ? d.Id : name;
    }
}
"@
$id = [Displays]::Id($screen.DeviceName)
$hkcu = [Microsoft.Win32.Registry]::CurrentUser
function Set-Value([string]$Path, [string]$Name, $Value) {
    $k = $hkcu.CreateSubKey("Software\Naptop$Path")
    try { $k.SetValue($Name, $Value) } finally { $k.Dispose() }
}
function Get-Trouble([string]$File) {
    $k = $hkcu.OpenSubKey('Software\Naptop\Troubles')
    if ($k) { try { return $k.GetValue($File) } finally { $k.Dispose() } }
}
function Reload { [Eye]::Post(0x8002, 0) }
function Use-Wallpaper([string]$File) { Set-Value '\Monitors' $id $File; [Eye]::Mark(); Reload }
function Pause([bool]$On) { [Eye]::Mark(); [Eye]::Post(0x8003, [int]$On) }

# The program and everything it started, without the ones that are ending.
function Get-Family {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine
    $ids = @($proc.Id)
    $family = @()
    for ($i = 0; $i -lt $ids.Count; $i++) {
        foreach ($p in $all) {
            if ($p.ProcessId -eq $ids[$i]) { $family += $p }
            if ($p.ParentProcessId -eq $ids[$i] -and $p.ProcessId -notin $ids) { $ids += $p.ProcessId }
        }
    }
    return $family
}
function Get-Memory {
    $sum = 0
    foreach ($p in Get-Family) {
        $c = Get-CimInstance Win32_PerfRawData_PerfProc_Process -Filter "IDProcess=$($p.ProcessId)" -Property WorkingSetPrivate
        if ($c) { $sum += $c.WorkingSetPrivate }
    }
    return [int]($sum / 1MB)
}
function Get-Scene { Get-Family | Where-Object { $_.CommandLine -match '--scene' } }

$proc = $null
$index = @([System.Windows.Forms.Screen]::AllScreens | Sort-Object { -not $_.Primary }, { $_.Bounds.Left }, { $_.Bounds.Top }).IndexOf($screen)
try {
    [Eye]::Open($at.Left, $at.Top, $width, $height)
    Set-Value '\Monitors' $id $videoFile
    $env:NAPTOP_SEE_ALL = '1'
    $proc = Start-Process -FilePath $Exe -ArgumentList '--background' -PassThru
    [Eye]::Mark()
    $ms = [Eye]::WaitColor('red', 8000)
    Check 'the first video shows' ($ms -ge 0) "after $ms ms"
    "      $([Eye]::Status($index)), $(Get-Memory) MB"
    [Eye]::Mark()

    $kinds = @(
        @{ name = 'effects'; file = $scene; color = 'blue'; again = 1000 },
        @{ name = 'page'; file = $page; color = 'yellow'; again = 1500 },
        @{ name = 'page over a video'; file = $glass; color = 'pink'; again = 1500; back = $backFile },
        @{ name = 'video'; file = $videoFile; color = 'red'; again = 1000 },
        @{ name = 'layers on effects'; file = $scene2; color = 'cyan'; again = 1000; top = $top },
        @{ name = 'layers on a page'; file = $page2; color = 'cyan'; again = 1500; top = $top },
        @{ name = 'layers on a video'; file = $backFile; color = 'cyan'; again = 1000; top = $top }
    )
    Set-Value '\Wallpapers' $glass (@{ back = $backFile } | ConvertTo-Json -Compress)
    foreach ($k in $kinds) {
        if ($Only -and $k.name -notin $Only) { continue }
        $n = $k.name
        $last = $k.color
        if ($k.top) { Set-Value '\Wallpapers' $k.file (@{ top = $k.top } | ConvertTo-Json -Compress) }
        Use-Wallpaper $k.file
        $ms = [Eye]::WaitColor($k.color, 9000)
        Start-Sleep -Milliseconds 700
        Check "$n shows without a flash" ($ms -ge 0 -and [Eye]::Green -gt 0.98) "after $ms ms, green $([Eye]::Green.ToString('F2')), $([Eye]::Looks) looks"
        [Eye]::Mark(); Start-Sleep -Milliseconds 1000
        Check "$n moves" ([Eye]::Moves -gt 15) "$([Eye]::Moves) times in a second"
        "      $([Eye]::Status($index)), $(Get-Memory) MB"

        Pause $true; Start-Sleep -Milliseconds 600
        $green = [Eye]::Green
        [Eye]::Mark(); Start-Sleep -Milliseconds 1000
        Check "$n pauses" ([Eye]::Moves -eq 0 -and $green -gt 0.98 -and [Eye]::Color -eq $k.color) "$([Eye]::Moves) moves, green $($green.ToString('F2')), $([Eye]::Status($index))"
        Pause $false
        $ms = [Eye]::WaitMove(3000); Start-Sleep -Milliseconds 300
        Check "$n goes on" ($ms -ge 0 -and $ms -le $k.again -and [Eye]::Green -gt 0.98) "after $ms ms, green $([Eye]::Green.ToString('F2'))"

        Pause $true; Start-Sleep -Milliseconds 13000
        if ([Eye]::Green -le 0.98) { [void][Eye]::SaveBad((Join-Path $work "rest-$($n -replace ' ', '-').png")) }
        $left = @(Get-Family).Count - 1
        $memory = Get-Memory
        $before = $proc.TotalProcessorTime; $proc.Refresh()
        [Eye]::Moves | Out-Null
        Check "$n rests" ($left -eq 0 -and $memory -lt 50 -and [Eye]::Green -gt 0.98 -and [Eye]::Color -eq $k.color) "$left other processes, $memory MB, green $([Eye]::Green.ToString('F2'))"
        Pause $false
        $ms = [Eye]::WaitMove(5000); Start-Sleep -Milliseconds 300
        Check "$n plays again after a rest" ($ms -ge 0 -and $ms -le $k.again -and [Eye]::Green -gt 0.98) "after $ms ms, green $([Eye]::Green.ToString('F2'))"

        if ($n -eq 'video') { continue }
        foreach ($level in 3, 1) {
            Set-Value '' 'Graphics' $level
            [Eye]::Mark(); Reload; Start-Sleep -Milliseconds 1800
            $green = [Eye]::Green
            if ($green -le 0.98) { [void][Eye]::SaveBad((Join-Path $work "level-$level.png")) }
            [Eye]::Mark(); Start-Sleep -Milliseconds 1000
            Check "$n takes over level $level" ($green -gt 0.98 -and [Eye]::Green -gt 0.98 -and [Eye]::Moves -gt 15) "green $($green.ToString('F2')), $([Eye]::Moves) moves"
        }
        if ($k.back) {
            Move-Item -LiteralPath $backFile "$backFile.away"
            Use-Wallpaper $page; [void][Eye]::WaitColor('yellow', 6000)
            Use-Wallpaper $glass
            $ms = [Eye]::WaitColor('pink', 6000); Start-Sleep -Milliseconds 500
            Check "$n plays without its video" ($ms -ge 0 -and [Eye]::Status($index) -eq 'Playing') "after $ms ms"
            Move-Item -LiteralPath "$backFile.away" $backFile
            # Nothing was green without the video.
            Use-Wallpaper $page; [void][Eye]::WaitColor('yellow', 6000)
        }
        if ($n -eq 'effects') {
            [Eye]::Mark(); Put $scene $design.Replace('OWN', '#00FFFF')
            $ms = [Eye]::WaitColor('cyan', 4000)
            Check 'a saved change shows' ($ms -ge 0 -and $ms -lt 1000 -and [Eye]::Green -gt 0.98) "after $ms ms"
            Put $scene ($design.Replace('OWN', '#0000FF') -replace '"layers"', '"layers')
            Start-Sleep -Milliseconds 1200
            [Eye]::Mark(); Start-Sleep -Milliseconds 700
            Check 'a mistake changes nothing' ([Eye]::Color -eq 'cyan' -and [Eye]::Moves -gt 10) "$([Eye]::Color), says: $(Get-Trouble $scene)"
            Check 'the mistake is told' ((Get-Trouble $scene) -match 'naptop\.json') ''
            Put $scene $design.Replace('OWN', '#0000FF')
            [Eye]::Mark(); $ms = [Eye]::WaitColor('blue', 4000); Start-Sleep -Milliseconds 300
            Check 'it is put right' ($ms -ge 0 -and -not (Get-Trouble $scene)) "after $ms ms"
            Put (Join-Path $own 'scene\script.js') ($script -replace 'layer\(', 'lair(')
            Start-Sleep -Milliseconds 1500
            Check 'a wrong script is told with its line' ((Get-Trouble $scene) -match 'script\.js.*1') "$(Get-Trouble $scene)"
            Put (Join-Path $own 'scene\script.js') $script
            Start-Sleep -Milliseconds 1200

            for ($i = 1; $i -le 4; $i++) {
                $child = @(Get-Scene)
                if (-not $child) { break }
                [Eye]::Mark(); Stop-Process -Id $child[0].ProcessId -Force
                if ($i -le 3) {
                    $wait = 2500 + 4000 * [int]($i -eq 2) + 14000 * [int]($i -eq 3)
                    Start-Sleep -Milliseconds 400; [Eye]::Mark()
                    $ms = [Eye]::WaitMove($wait) + 400
                    Check "a killed process comes back, $i" ($ms -ge 400 -and [Eye]::Green -gt 0.98) "after $ms ms, green $([Eye]::Green.ToString('F2'))"
                    Start-Sleep -Milliseconds 300
                } else {
                    Start-Sleep -Milliseconds 1500
                    Check 'after the fourth time Windows shows its own' ([Eye]::Status($index) -eq 'Failed' -and [Eye]::Color -ne 'blue') "$([Eye]::Status($index)), $([Eye]::Color)"
                }
            }
            [Eye]::Mark(); Reload
            $ms = [Eye]::WaitColor('blue', 5000)
            Check 'it can be tried again' ($ms -ge 0) "after $ms ms"
        } elseif ($n -eq 'page') {
            [Eye]::Mark(); Put $page $html.Replace('OWN', '#00FFFF').Replace('BACK', 'background:#203040')
            $ms = [Eye]::WaitColor('cyan', 5000); Start-Sleep -Milliseconds 300
            Check 'a saved page shows' ($ms -ge 0 -and $ms -lt 2000 -and [Eye]::Green -gt 0.98) "after $ms ms, green $([Eye]::Green.ToString('F2'))"
            Put $page $html.Replace('OWN', '#FFFF00').Replace('BACK', 'background:#203040')
            Start-Sleep -Milliseconds 1200
        }
    }

    [Eye]::Mark(); [Eye]::PostNamed('TaskbarCreated')
    Start-Sleep -Milliseconds 300
    $ms = [Eye]::WaitMove(6000); Start-Sleep -Milliseconds 500
    [Eye]::Mark(); Start-Sleep -Milliseconds 800
    Check 'plays again after Explorer starts anew' ([Eye]::Moves -gt 10 -and [Eye]::Color -eq $last) "$ms ms, $([Eye]::Moves) moves, $([Eye]::Color)"
    [void][Eye]::SaveBad((Join-Path $work 'worst.png'))
    [Eye]::Save((Join-Path $work 'last.png'))
} finally {
    if ($proc -and -not $proc.HasExited) {
        $others = @(Get-Family | Where-Object { $_.ProcessId -ne $proc.Id })
        [Eye]::Post(0x10, 0)
        $done = $proc.WaitForExit(8000)
        Start-Sleep -Milliseconds 1500
        $stay = @($others | Where-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })
        Check 'ends, and leaves nothing running' ($done -and $stay.Count -eq 0) "$($stay.Count) left"
        if (-not $done) { Stop-Process -Id $proc.Id -Force }
    }
    [Eye]::Shut()
    if (Test-Path $key) { Remove-Item -LiteralPath $key -Recurse -Force }
    if (Test-Path -LiteralPath $own) { Remove-Item -LiteralPath $own -Recurse -Force }
    if (-not $hadHome -and (Test-Path -LiteralPath $home0)) { Remove-Item -LiteralPath $home0 -Recurse -Force }
    Remove-Item Env:NAPTOP_SEE_ALL -ErrorAction SilentlyContinue
}
"$failures wrong"
exit $failures
