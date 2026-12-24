# Uses the settings window the way a screen reader does, and checks what became of it in the registry and
# in the background program. It opens the window on the second display if there is one, and leaves the
# mouse and the window in front alone, so the PC can be in use. With -Keys it also types and opens the
# file dialogs instead: run that when nobody uses the PC. Needs tools/samples.ps1 first, and a PC without Naptop.
param(
    [string]$Exe = (Join-Path $PSScriptRoot '..\target\debug\naptop.exe'),
    [switch]$Keys
)

$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Exe = (Resolve-Path -LiteralPath $Exe).Path
$app = 'HKCU:\Software\Naptop'
if (Test-Path $app) { throw "Naptop is set up on this PC ($app). This check would change its settings." }
if (Get-Process naptop -ErrorAction SilentlyContinue) { throw 'Naptop is running. Close it first.' }
$data = Join-Path $env:LOCALAPPDATA 'Naptop'
if (Test-Path (Join-Path $data 'Wallpapers')) { throw "There are wallpapers in $data. This check would delete them." }

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;

public static class Win {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct STARTUP {
        public int cb; public string a, b, c; public int x, y, w, h, cx, cy, fill, flags; public short show, r2; public IntPtr r3, i, o, e;
    }
    [StructLayout(LayoutKind.Sequential)] struct PROCESS { public IntPtr p, t; public int pid, tid; }
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool CreateProcess(string a, StringBuilder c, IntPtr p, IntPtr t, bool i, uint f, IntPtr e, string d, ref STARTUP s, out PROCESS pi);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindow(string c, string n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string n);
    [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint what);
    [DllImport("user32.dll")] static extern IntPtr GetDlgItem(IntPtr h, int id);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    delegate bool Each(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr p, Each f, IntPtr l);
    [DllImport("user32.dll")] static extern int GetDlgCtrlID(IntPtr h);
    [DllImport("user32.dll")] static extern bool IsChild(IntPtr p, IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder c, int n);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint m, IntPtr w, IntPtr l, uint f, uint t, out IntPtr r);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int hh, uint f);
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr v);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr id);
    [DllImport("user32.dll")] static extern bool AttachThreadInput(uint a, uint b, bool on);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("kernel32.dll")] static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint f);

    // Without taking the keyboard, at this place.
    public static int Start(string exe, int x, int y) {
        var s = new STARTUP(); s.cb = Marshal.SizeOf(s); s.flags = 5; s.show = 4; s.x = x; s.y = y;
        PROCESS p;
        if (!CreateProcess(exe, null, IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, null, ref s, out p)) throw new Exception("cannot start " + exe);
        return p.pid;
    }
    public static IntPtr Find(string c) { return FindWindow(c, null); }
    public static void Front(IntPtr h) {
        uint me = GetCurrentThreadId(), other = GetWindowThreadProcessId(GetForegroundWindow(), IntPtr.Zero);
        AttachThreadInput(me, other, true); SetForegroundWindow(h); AttachThreadInput(me, other, false);
    }
    public static long Status(int slot) {
        IntPtr r;
        return SendMessageTimeout(Find("NaptopBackground"), 0x8004, (IntPtr)slot, IntPtr.Zero, 2, 500, out r) == IntPtr.Zero ? 0 : r.ToInt64();
    }
    // Types into the "File name" box of the dialog that this window opened, and presses Open or Save.
    public static bool Answer(IntPtr owner, string names) {
        IntPtr d = IntPtr.Zero;
        do d = FindWindowEx(IntPtr.Zero, d, "#32770", null); while (d != IntPtr.Zero && GetWindow(d, 4) != owner);
        if (d == IntPtr.Zero) return false;
        // The box is in the one with number 1148 when files are opened, and has 1001 when one is saved.
        IntPtr open = GetDlgItem(d, 1148), edit = IntPtr.Zero;
        EnumChildWindows(d, (h, l) => {
            var c = new StringBuilder(16);
            GetClassName(h, c, 16);
            if (c.ToString() == "Edit" && IsWindowVisible(h) && (IsChild(open, h) || GetDlgCtrlID(h) == 1001)) edit = h;
            return edit == IntPtr.Zero;
        }, IntPtr.Zero);
        if (edit == IntPtr.Zero) return false;
        SendMessage(edit, 0x000C, IntPtr.Zero, names);
        return PostMessage(d, 0x0111, (IntPtr)1, GetDlgItem(d, 1));
    }
    public static void Picture(IntPtr h, string file) {
        RECT r; GetWindowRect(h, out r);
        using (var b = new Bitmap(r.R - r.L, r.B - r.T)) {
            using (var g = Graphics.FromImage(b)) { IntPtr dc = g.GetHdc(); PrintWindow(h, dc, 2); g.ReleaseHdc(dc); }
            b.Save(file, System.Drawing.Imaging.ImageFormat.Png);
        }
    }
}
"@
[void][Win]::SetProcessDpiAwarenessContext([IntPtr]-4)

$script:wrong = 0
function Check([string]$What, [bool]$Ok, [string]$Found = '') {
    if (-not $Ok) { $script:wrong++ }
    '{0}  {1}  {2}' -f ('WRONG', 'ok   ')[$Ok], $What, $Found
}
function Wait([scriptblock]$Until, [int]$Ms = 4000) {
    $t = [Diagnostics.Stopwatch]::StartNew()
    do { if (& $Until) { return $true }; Start-Sleep -Milliseconds 40 } while ($t.ElapsedMilliseconds -lt $Ms)
    return $false
}
# Vietnamese in a file that Windows PowerShell can read.
function Vi([string]$Text) { [regex]::Unescape($Text) }

# --- the window ------------------------------------------------------------------------------------
$uia = [System.Windows.Automation.AutomationElement]
$every = [System.Windows.Automation.Condition]::TrueCondition
# What is there now. A control can go while we look at it, when the page changes.
function All {
    foreach ($one in $root.FindAll('Descendants', $every)) {
        # Each reading asks the window again.
        try { $now = $one.Current; $text = $now.Name; if ($null -ne $text) { [pscustomobject]@{
            Element = $one; Name = $text; Enabled = $now.IsEnabled; Type = $now.ControlType.ProgrammaticName -replace 'ControlType.', ''
        } } } catch [System.Windows.Automation.ElementNotAvailableException] {}
    }
}
# The control whose name begins like this.
function Get-Control([string]$Name, [string]$Type = '') {
    All | Where-Object { $_.Name.StartsWith($Name) -and (-not $Type -or $_.Type -eq $Type) } | Select-Object -First 1
}
function Get-Pattern($Control, $Pattern) {
    $found = $null
    if ($Control -and $Control.Element.TryGetCurrentPattern($Pattern::Pattern, [ref]$found)) { $found }
}
# Windows may bring the window to the front when a program starts it or presses a button in it.
function Step-Back {
    if ($Keys) { return }
    if (Wait { [Win]::GetForegroundWindow() -eq $window } 150) { [Win]::Front($script:front) }
    else { $script:front = [Win]::GetForegroundWindow() }
}
function Press([string]$Name, [string]$Type = '') {
    [void](Wait { $script:found = Get-Control $Name $Type; $script:found })
    $toggle = Get-Pattern $script:found ([System.Windows.Automation.TogglePattern])
    $invoke = Get-Pattern $script:found ([System.Windows.Automation.InvokePattern])
    $select = Get-Pattern $script:found ([System.Windows.Automation.SelectionItemPattern])
    if ($toggle) { $toggle.Toggle() } elseif ($invoke) { $invoke.Invoke() } elseif ($select) { $select.Select() }
    else { Shoot 'stuck'; throw "cannot press '$Name'" }
    Step-Back
}
function Set-Slider([string]$Name, [double]$Value) {
    [void](Wait { $script:found = Get-Control $Name 'Slider'; $script:found })
    (Get-Pattern $script:found ([System.Windows.Automation.RangeValuePattern])).SetValue($Value)
}
function Shoot([string]$Name) {
    Start-Sleep -Milliseconds 400
    [Win]::Picture($window, (Join-Path $pictures "live-$Name.png"))
}
# Everything a person can use needs a name for those who cannot see it.
function Check-Names([string]$Page) {
    $used = All | Where-Object { 'Button', 'ListItem', 'CheckBox', 'ComboBox', 'Edit', 'Slider' -contains $_.Type }
    $empty = @($used | Where-Object { -not $_.Name.Trim() })
    Check "$Page`: every control has a name" (@($used).Count -ge 3 -and $empty.Count -eq 0) "$(@($used).Count) controls, $($empty.Count) without"
}

# --- the settings ----------------------------------------------------------------------------------
function Get-Library { @((Get-ItemProperty $app).Library) }
function Get-Used { (Get-ItemProperty "$app\Monitors").PSObject.Properties | Where-Object { $_.Name -notlike 'PS*' } | ForEach-Object { $_.Value } }
function Get-Adjust([string]$File) {
    $text = (Get-Item "$app\Wallpapers").GetValue($File)
    if ($text) { $text | ConvertFrom-Json }
}
function Is-Used([string]$File) { @(Get-Used) -contains $File }
$state = @{ 1 = 'Off'; 2 = 'Playing'; 3 = 'Resting'; 4 = 'UserPaused'; 5 = 'Missing'; 6 = 'Failed'; 7 = 'Unsupported' }
function Get-States { 0..([System.Windows.Forms.Screen]::AllScreens.Count - 1) | ForEach-Object { $state[[int]([Win]::Status($_) -band 7)] } }

# The wallpaper that this check makes.
$wave = Vi 'S\u00f3ng nh\u1ea1c'
$own = Join-Path $data "Wallpapers\$wave\naptop.json"
function Get-Design([string]$File) { Get-Content -LiteralPath $File -Raw -Encoding UTF8 | ConvertFrom-Json }

$samples = Join-Path $repo 'target\samples'
$sea = Join-Path $samples (Vi 'C\u1ea3nh bi\u1ec3n #1 100%.mp4')
$other = Join-Path $samples (Vi 'd\u1ecdc.mp4')
$broken = Join-Path $samples (Vi 'h\u1ecfng.mp4')
foreach ($file in $sea, $other, $broken) { if (-not (Test-Path -LiteralPath $file)) { throw "$file is missing. Run tools/samples.ps1 first." } }

$pictures = Join-Path $repo 'target\ui'
$files = Join-Path $repo ('target\test-files\ui ' + (Vi '#1 100% \u0111\u1eb9p'))
[void](New-Item -ItemType Directory -Force $pictures, $files)
function Put([string]$Name, [string]$Text) { [IO.File]::WriteAllText((Join-Path $files $Name), $Text) }
Put 'LivelyInfo.json' '{"AppVersion":"1.0","Title":"Options","Type":1,"FileName":"index.html"}'
Put 'index.html' '<!doctype html><title>x</title><style>body{margin:0;background:#246}</style>'
Put 'LivelyProperties.json' @'
{"size":{"max":100,"min":0,"step":1,"text":"Size","type":"slider","value":40},
 "on":{"text":"Switch","type":"checkbox","value":true},
 "kind":{"items":["One","Two"],"text":"Kind","type":"dropdown","value":0},
 "tint":{"text":"Tint","type":"color","value":"#ff0000"},
 "words":{"text":"Words","type":"textbox","value":"hello"}}
'@
$page = Join-Path $files 'LivelyInfo.json'

$first = [Windows.Forms.Screen]::AllScreens | Where-Object { -not $_.Primary } | Select-Object -First 1
if (-not $first) { $first = [Windows.Forms.Screen]::PrimaryScreen }
$front = [Win]::GetForegroundWindow()

try {
    [void](New-Item $app)
    [void](New-ItemProperty $app Library -PropertyType MultiString -Value @($sea, $other, $page))
    [void](New-ItemProperty $app Language -Value 'vi')

    $started = [Win]::Start($Exe, $first.Bounds.X + 200, $first.Bounds.Y + 150)
    $up = Wait { ([Win]::Find('NaptopSettings') -ne [IntPtr]::Zero) -and ([Win]::Find('NaptopBackground') -ne [IntPtr]::Zero) } 8000
    Check 'the window and the background program start' $up
    if (-not $up) { return }
    $window = [Win]::Find('NaptopSettings')
    [void][Win]::SetWindowPos($window, [IntPtr]::Zero, $first.Bounds.X + 200, $first.Bounds.Y + 150, 0, 0, 0x15)
    Step-Back
    $root = $uia::FromHandle($window)

    if (-not $Keys) {
        # The library.
        $name = [IO.Path]::GetFileNameWithoutExtension($other)
        Check 'the library shows both videos' (Wait { (Get-Control $name 'ListItem') -and (Get-Control (Vi 'C\u1ea3nh bi\u1ec3n #1 100%') 'ListItem') })
        Check-Names 'library'
        Press $name
        Check 'a click on a video uses it' (Wait { Is-Used $other })
        Check 'the background program plays or rests it' (Wait { @(Get-States) -match 'Playing|Resting' } 6000) "$(Get-States)"
        Press (Vi 'T\u1ea1m d\u1eebng t\u1ea5t c\u1ea3')
        Check 'pauses' (Wait { @(Get-States) -contains 'UserPaused' }) "$(Get-States)"
        Press (Vi 'Ch\u1ea1y ti\u1ebfp')
        Check 'goes on' (Wait { @(Get-States) -match 'Playing|Resting' }) "$(Get-States)"
        Shoot 'library'

        # The panel of a video.
        Press (Vi 'Ch\u1ec9nh')
        Check 'the panel opens' (Wait { Get-Control (Vi 'Ki\u1ec3u ph\u1ee7') 'ComboBox' })
        Check 'a video has no other options' (-not (Get-Control (Vi 'M\u1ee9c \u0111\u1ed3 h\u1ecda') 'ComboBox'))

        # A clock on top of it.
        $before = (Get-Library).Count
        Press (Vi 'Th\u00eam l\u1edbp') 'Button'
        Press (Vi '\u0110\u1ed3ng h\u1ed3') 'Button'
        Check 'a clock on top of a video is stored with it' (Wait { $script:top = (Get-Adjust $other).top; $script:top -and (Get-Design $script:top).layers[0].type -eq 'clock' })
        Check-Names 'layers on top'
        Shoot 'on-top'
        Press (Vi 'Quay l\u1ea1i')
        Check 'the panel is back and offers to change the layers' (Wait { Get-Control (Vi 'S\u1eeda c\u00e1c l\u1edbp') 'Button' })
        Check 'they are no wallpaper of the library' ((Get-Library).Count -eq $before -and (Is-Used $other))
        Press (Vi '\u0110\u00f3ng')

        # Wallpapers of Wallpaper Engine, on a PC that has some.
        if (Test-Path 'HKCU:\Software\Valve\Steam') {
            Press (Vi 'Th\u00eam h\u00ecnh n\u1ec1n') 'Button'
            $found = Wait { (Get-Control (Vi 'Th\u00eam t\u1eeb Wallpaper Engine')) } 6000
            $tiles = @(All | Where-Object { $_.Type -eq 'CheckBox' })
            $ready = @($tiles | Where-Object { $_.Enabled })
            Check 'shows the wallpapers of Wallpaper Engine' ($found -and $tiles.Count -gt 0) "$($tiles.Count) on the screen, $($ready.Count) of them can play"
            Check-Names 'add page'
            Start-Sleep -Milliseconds 1500 # Their pictures.
            Shoot 'add'
            $ready | Select-Object -First 3 | ForEach-Object { Press $_.Name 'CheckBox' }
            $before = (Get-Library).Count
            Press (Vi 'Th\u00eam 3 n\u1ec1n')
            $t = [Diagnostics.Stopwatch]::StartNew()
            Check 'adds three of them' (Wait { (Get-Library).Count -eq $before + 3 } 40000) "after $($t.ElapsedMilliseconds) ms"
            Check 'uses the first one at once' (Is-Used (Get-Library)[$before])
            Check 'and it plays' (Wait { @(Get-States) -match 'Playing|Resting' } 8000) "$(Get-States)"
            Check 'and is on the screen' (Wait { Get-Control (Vi 'Ch\u1ec9nh') })
            Shoot 'added'
            [void](Wait { (Get-Control (Vi 'Th\u00eam h\u00ecnh n\u1ec1n') 'Button').Enabled })
        }

        # The panel of a page with options. What is scrolled out of sight cannot be found, so make room.
        [void][Win]::SetWindowPos($window, [IntPtr]::Zero, 0, 0, 1000, 950, 0x16)
        Press 'Options' 'ListItem'
        Check 'uses the page' (Wait { Is-Used $page })
        Press (Vi 'Ch\u1ec9nh')
        Check 'the panel shows the options of its author' (Wait { Get-Control 'Size' 'Slider' })
        Check-Names 'panel'
        Set-Slider 'Size' 73
        Check 'a slider is stored at once' (Wait { (Get-Adjust $page).set.size -eq 73 } 1000)
        Press 'Switch' 'Button'
        Check 'a switch too' (Wait { (Get-Adjust $page).set.on -eq $false } 1000)
        Press (Vi 'Cho n\u1ec1n n\u00e0y d\u00f9ng m\u1ea1ng') 'Button'
        Check 'and the internet' (Wait { (Get-Adjust $page).net } 1000)
        Shoot 'panel'
        Press (Vi 'V\u1ec1 m\u1eb7c \u0111\u1ecbnh')
        Check 'back to defaults leaves nothing' (Wait { -not (Get-Adjust $page) } 1000)
        Check 'and the controls follow' (Wait { (Get-Pattern (Get-Control 'Size' 'Slider') ([System.Windows.Automation.RangeValuePattern])).Current.Value -eq 40 })

        # The panel follows the wallpaper.
        Press $name 'ListItem'
        Check 'another wallpaper: the panel follows' (Wait { -not (Get-Control 'Size' 'Slider') -and (Get-Control (Vi 'Ki\u1ec3u ph\u1ee7') 'ComboBox') })
        Press (Vi 'H\u00ecnh n\u1ec1n Windows') 'ListItem'
        Check "Windows' own wallpaper: the panel closes" (Wait { -not (Get-Control (Vi 'Ki\u1ec3u ph\u1ee7') 'ComboBox') })
        Check 'and nothing is used any more' (Wait { @(Get-Used).Count -eq 0 })

        # The settings page.
        Press (Vi 'C\u00e0i \u0111\u1eb7t') 'Button'
        Check 'the settings page opens' (Wait { Get-Control (Vi 'Kh\u1edfi \u0111\u1ed9ng c\u00f9ng Windows') })
        Check-Names 'settings'
        Shoot 'settings'
        Press (Vi 'Quay l\u1ea1i')

        # A wallpaper of one's own.
        Press (Vi 'T\u1ef1 t\u1ea1o') 'Button'
        Check 'shows the templates' (Wait { Get-Control $wave 'Button' })
        Check-Names 'templates'
        Press $wave 'Button'
        Check 'a template opens with its layers' (Wait { @(All | Where-Object { $_.Type -eq 'ListItem' }).Count -eq 3 })
        Check-Names 'create page'
        Press (Vi 'Thanh nh\u1ea1c') 'ListItem'
        Set-Slider (Vi 'S\u1ed1 thanh') 64
        Check 'a change is stored by itself' (Wait { (Get-Design $own).layers[1].count -eq 64 })
        Press (Vi 'Th\u00eam l\u1edbp') 'Button'
        Press (Vi '\u0110\u1ed3ng h\u1ed3') 'Button'
        Check 'a new layer lies in front of the others' (Wait { (Get-Design $own).layers[3].type -eq 'clock' })
        Press (Vi 'D\u00f9ng l\u00e0m h\u00ecnh n\u1ec1n') 'Button'
        Check 'uses it' ((Wait { Is-Used $own }) -and (Get-Library) -contains $own)
        Check 'and it plays' (Wait { @(Get-States) -match 'Playing|Resting' } 8000) "$(Get-States)"
        Press (Vi 'Ho\u00e0n t\u00e1c') 'Button'
        Check 'takes the clock away again' (Wait { (Get-Design $own).layers.Count -eq 3 })
        [IO.File]::WriteAllText($own, (Get-Content -LiteralPath $own -Raw -Encoding UTF8).Replace($wave, 'Another title'))
        Check 'follows an editor within a second' (Wait { (Get-Pattern (Get-Control (Vi 'T\u00ean h\u00ecnh n\u1ec1n') 'Edit') ([System.Windows.Automation.ValuePattern])).Current.Value -eq 'Another title' } 1500)
        Shoot 'create'
        Press (Vi 'Quay l\u1ea1i')
        Check 'is in the library with a picture' ((Wait { Get-Control 'Another title' 'ListItem' }) -and (Test-Path -LiteralPath (Join-Path (Split-Path $own) 'preview.jpg')))
        Shoot 'made'

        Step-Back
        Check 'the window is in the background' ([Win]::GetForegroundWindow() -ne $window)
    }
    else {
        $shell = New-Object -ComObject WScript.Shell
        [void]$shell.AppActivate($started)
        [void](Wait { [Win]::GetForegroundWindow() -eq $window })
        # Keys go to whatever is in front, and that must not be a document of whoever uses this PC.
        function Send-Key([string]$Key) {
            if ([Win]::GetForegroundWindow() -ne $window) { throw 'Another window came to the front. Run this when nobody uses the PC.' }
            [System.Windows.Forms.SendKeys]::SendWait($Key); Start-Sleep -Milliseconds 120
        }
        foreach ($i in 1..20) { Send-Key '{TAB}'; if ($uia::FocusedElement.Current.ControlType.ProgrammaticName -eq 'ControlType.ListItem') { break } }
        Send-Key '{HOME}'; Send-Key '{RIGHT}'; Send-Key '{RIGHT}'; Send-Key '{ENTER}'
        Check 'arrows and Enter choose the third tile' (Wait { Is-Used $other }) $uia::FocusedElement.Current.Name
        $before = (Get-Library).Count
        Send-Key '{DELETE}'
        Check 'Delete removes it, but not its file' ((Wait { (Get-Library).Count -eq $before - 1 }) -and (Test-Path -LiteralPath $other))

        # Files from the dialog of Windows: a good one and a broken one.
        Press (Vi 'Th\u00eam h\u00ecnh n\u1ec1n') 'Button'
        if (Wait { Get-Control (Vi 'Ch\u1ecdn file kh\u00e1c') } 6000) { Press (Vi 'Ch\u1ecdn file kh\u00e1c') }
        $still = Join-Path $samples 'still.mp4'
        Check 'the file dialog opens' (Wait { [Win]::Answer($window, "`"$still`" `"$broken`"") } 8000)
        Check 'adds the good one and uses it' (Wait { ((Get-Library) -contains $still) -and (Is-Used $still) } 15000)
        $told = Wait { Get-Control (Vi 'Kh\u00f4ng d\u00f9ng \u0111\u01b0\u1ee3c h\u1ecfng.mp4') } 6000
        Check 'says that the other one is broken' ($told -and -not ((Get-Library) -contains $broken))
        Shoot 'broken'

        # A clock on a video, the way somebody new would make it, and what a friend gets of it.
        $title = Vi '\u0110\u1ed3ng h\u1ed3 tr\u00ean video'
        $folder = Join-Path $data "Wallpapers\$title"
        $package = Join-Path $files 'clock.naptop'
        Remove-Item -LiteralPath $package -ErrorAction SilentlyContinue # Or the dialog asks about it.
        Press (Vi 'T\u1ef1 t\u1ea1o') 'Button'
        Press $title 'Button'
        Check 'a template asks for its video' (Wait { [Win]::Answer($window, $sea) } 8000)
        Check 'and opens with it' (Wait { Get-Control (Vi 'Video: C\u1ea3nh bi\u1ec3n') 'ListItem' } 8000)
        Start-Sleep -Milliseconds 1500 # Its first picture, which goes into the file as well.
        Press (Vi 'D\u00f9ng l\u00e0m h\u00ecnh n\u1ec1n') 'Button'
        Check 'it is used and plays' ((Wait { Is-Used "$folder\naptop.json" }) -and (Wait { @(Get-States) -match 'Playing|Resting' } 8000)) "$(Get-States)"
        Shoot 'clock'
        Press (Vi 'Xu\u1ea5t file \u0111\u1ec3 chia s\u1ebb') 'Button'
        Check 'asks for the name of the file' (Wait { [Win]::Answer($window, $package) } 8000)
        Check 'puts everything into it' ((Wait { Get-Control (Vi '\u0110\u00e3 xu\u1ea5t file') } 20000) -and (Get-Item -LiteralPath $package).Length -gt (Get-Item -LiteralPath $sea).Length / 2)
        Press (Vi 'Quay l\u1ea1i')
        [void](Wait { Get-Control $title 'ListItem' })
        foreach ($i in 1..20) { Send-Key '{TAB}'; if ($uia::FocusedElement.Current.ControlType.ProgrammaticName -eq 'ControlType.ListItem') { break } }
        foreach ($i in 1..20) { if ($uia::FocusedElement.Current.Name.StartsWith($title)) { break }; Send-Key '{RIGHT}' }
        Send-Key '{DELETE}'
        Press (Vi '\u0110\u01b0a v\u00e0o Th\u00f9ng r\u00e1c') 'Button'
        Check 'its files go to the Recycle Bin' ((Wait { -not (Test-Path -LiteralPath $folder) } 8000) -and (Test-Path -LiteralPath $sea))
        Press (Vi 'Th\u00eam h\u00ecnh n\u1ec1n') 'Button'
        if (Wait { Get-Control (Vi 'Ch\u1ecdn file kh\u00e1c') } 6000) { Press (Vi 'Ch\u1ecdn file kh\u00e1c') }
        Check 'the dialog opens again' (Wait { [Win]::Answer($window, $package) } 8000)
        # It is named after the file now.
        $folder = Join-Path $data 'Wallpapers\clock'
        $back = Wait { Is-Used "$folder\naptop.json" } 15000
        Check 'the file brings everything back' ($back -and @(Get-ChildItem -LiteralPath $folder -Recurse -Filter *.mp4).Count -eq 1 -and (Test-Path "$folder\preview.jpg")) ((Get-ChildItem -LiteralPath $folder -Recurse -Name) -join ', ')
        Shoot 'again'

        $second = Start-Process $Exe -PassThru
        Check 'a second start only shows this window' ($second.WaitForExit(4000))
    }

    [void][Win]::PostMessage($window, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    Check 'closing the window leaves the background program' ((Wait { -not (Get-Process -Id $started -ErrorAction SilentlyContinue) }) -and [Win]::Find('NaptopBackground') -ne [IntPtr]::Zero)
}
finally {
    foreach ($class in 'NaptopSettings', 'NaptopBackground') {
        $h = [Win]::Find($class)
        if ($h -ne [IntPtr]::Zero) { [void][Win]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
    }
    $ended = Wait { -not (Get-Process naptop -ErrorAction SilentlyContinue) } 6000
    Check 'everything ends' $ended
    Get-Process naptop -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe } | Stop-Process -Force
    Remove-Item $app, $data -Recurse -Force -ErrorAction SilentlyContinue
}
"$script:wrong wrong"
exit $script:wrong
