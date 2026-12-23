# Installs, upgrades and removes Naptop on this PC and checks what is left behind. The upgrade starts from
# the oldest installer in target/installer, such as 0.1.0, and shows the new window for a moment.
# Does nothing when Naptop is already installed or has settings here. No window may cover the last display.
param([string]$Installer = '', [string]$Older = '')

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$all = @(Get-ChildItem -LiteralPath (Join-Path $root 'target\installer') -Filter 'Naptop-Setup-*.exe' |
    Sort-Object { [version]($_.BaseName -replace '^Naptop-Setup-', '') } | Select-Object -ExpandProperty FullName)
if (-not $Installer) { $Installer = $all[-1] }
if (-not $Older) { $Older = $all[0] }

$app = Join-Path $env:LOCALAPPDATA 'Programs\Naptop'
$exe = Join-Path $app 'naptop.exe'
$listed = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Naptop_is1'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$approved = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run'
$settings = 'HKCU:\Software\Naptop'
$data = Join-Path $env:LOCALAPPDATA 'Naptop'
$box = Join-Path $env:LOCALAPPDATA 'Packages\Naptop.Wallpaper'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Naptop.lnk'

Add-Type -AssemblyName System.Windows.Forms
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
$display = [Displays]::Id(([Windows.Forms.Screen]::AllScreens | Sort-Object Primary | Select-Object -First 1).DeviceName)

function Get-Value { param($Key, $Name) (Get-ItemProperty -LiteralPath $Key -ErrorAction SilentlyContinue).$Name }

foreach ($there in $app, $listed, $settings, $data) {
    if (Test-Path -LiteralPath $there) { throw "Naptop is already on this PC ($there). Nothing was changed." }
}
if ((Get-Value $run 'Naptop') -or (Get-Process naptop -ErrorAction SilentlyContinue)) {
    throw 'Naptop already runs on this PC. Nothing was changed.'
}

$script:failures = 0
function Check {
    param([string]$Name, [bool]$Ok, $Actual)
    if (-not $Ok) { $script:failures++ }
    Write-Output "$(if ($Ok) { 'PASS' } else { 'FAIL' }) ${Name}: $Actual"
}
function Wait-For {
    param([scriptblock]$Condition, [int]$Seconds = 10)
    $end = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Condition) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 100 }
    return [bool](& $Condition)
}
function Install {
    param([string]$File, [string[]]$More = @())
    # Not -Wait: that would also wait for the Naptop which an upgrade starts again.
    $p = Start-Process -FilePath $File -ArgumentList (@('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART') + $More) -PassThru
    [void]$p.Handle # keeps the exit code readable after it ends
    if (-not $p.WaitForExit(60000)) { throw 'The installer did not finish within a minute.' }
    return $p.ExitCode
}

$samples = Join-Path $root 'target\samples'
$video = Get-ChildItem -LiteralPath $samples -Filter '60.mp4' | Select-Object -ExpandProperty FullName
$before = Get-FileHash -LiteralPath $video

try {
    $code = Install $Older '/LANG=vi'
    Check 'installs' ($code -eq 0 -and (Test-Path -LiteralPath $exe)) "exit code $code"
    $entry = Get-ItemProperty -LiteralPath $listed -ErrorAction SilentlyContinue
    $version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    Check 'is in the list of apps' ($entry.DisplayName -eq 'Naptop' -and $entry.DisplayVersion -eq $version) "$($entry.DisplayName) $($entry.DisplayVersion)"
    Check 'has a shortcut and the licences' ((Test-Path -LiteralPath $shortcut) -and (Test-Path "$app\LICENSE.txt") -and (Test-Path "$app\THIRD-PARTY.txt")) ((Get-ChildItem -LiteralPath $app).Name -join ', ')
    Check 'starts with Windows' ((Get-Value $run 'Naptop') -eq "`"$exe`" --background") (Get-Value $run 'Naptop')

    # What a person does in the app: choose a video, turn autostart off. Then a new version comes.
    [void](New-Item -Path "$settings\Monitors" -Force)
    Set-ItemProperty -LiteralPath $settings -Name Library -Type MultiString -Value @($video)
    Remove-ItemProperty -LiteralPath $run -Name Naptop
    $old = Start-Process -FilePath $exe -ArgumentList '--background' -PassThru
    Start-Sleep -Milliseconds 1500
    # The way the app itself installs an update.
    $code = Install $Installer '/UPDATE'
    function Get-Roles { @(Get-CimInstance Win32_Process -Filter "Name='naptop.exe'" | ForEach-Object { if ($_.CommandLine -match '--(\w+)') { $Matches[1] } else { 'window' } } | Sort-Object) }
    $back = Wait-For { "$(Get-Roles)" -eq 'background window' }
    Check 'upgrades while running' ($code -eq 0 -and $old.HasExited -and $back) "exit code $code, old one closed: $($old.HasExited), running now: $(Get-Roles)"
    $now = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
    Check 'is the new version' ([version]$now -ge [version]$version) "$version, then $now"
    Check 'an upgrade leaves autostart off' ($null -eq (Get-Value $run 'Naptop')) "Run value: '$(Get-Value $run 'Naptop')'"
    Check 'an upgrade keeps the videos' ((Get-Value $settings 'Library') -contains $video) (Get-Value $settings 'Library')

    # A wallpaper of one's own and a web page, so that there is something to leave behind.
    $own = Join-Path $data 'Wallpapers\Test\naptop.json'
    $page = Join-Path $data 'Wallpapers\Page\index.html'
    [void](New-Item -ItemType Directory -Force (Split-Path $own), (Split-Path $page), "$data\Update")
    [IO.File]::WriteAllText($own, '{"naptop":1,"title":"Test","layers":[{"name":"a","type":"clock"}]}')
    [IO.File]::WriteAllText($page, '<!doctype html><title>x</title><body style="background:#246">')
    [IO.File]::WriteAllText("$data\Update\old.txt", 'x')
    foreach ($one in $own, $page) {
        Get-Process naptop -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe } | Stop-Process -Force
        # The name of a display has backslashes, which the registry cmdlets would take for a path.
        $k = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Software\Naptop\Monitors')
        $k.SetValue($display, $one)
        $k.Dispose()
        [void](Start-Process -FilePath $exe -ArgumentList '--background' -PassThru)
        $sign = if ($one -eq $own) { $box } else { "$data\Web" }
        [void](Wait-For { Test-Path -LiteralPath $sign })
        Start-Sleep -Milliseconds 700
    }
    Check 'effects and web pages leave something behind' ((Test-Path -LiteralPath $box) -and (Test-Path -LiteralPath "$data\Web")) ((Get-ChildItem -LiteralPath $data).Name -join ', ')

    # Turned on in the app and then off in Task Manager leaves two values behind.
    Set-ItemProperty -LiteralPath $run -Name Naptop -Value "`"$exe`" --background"
    if (-not (Test-Path -LiteralPath $approved)) { [void](New-Item -Path $approved -Force) }
    Set-ItemProperty -LiteralPath $approved -Name Naptop -Type Binary -Value ([byte[]](3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))
} finally {
    $uninstaller = Join-Path $app 'unins000.exe'
    if (Test-Path -LiteralPath $uninstaller) {
        Start-Process -FilePath $uninstaller -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
        [void](Wait-For { -not (Test-Path -LiteralPath $app) })
    }
}
Check 'uninstall stops the app' (-not (Get-Process naptop -ErrorAction SilentlyContinue)) "running: $(@(Get-Process naptop -ErrorAction SilentlyContinue).Count)"
$left = @($app, $listed, $settings, $shortcut, $box, "$data\Web", "$data\Update" | Where-Object { Test-Path -LiteralPath $_ })
if (Get-Value $run 'Naptop') { $left += 'Run' }
if (Get-Value $approved 'Naptop') { $left += 'StartupApproved' }
Check 'uninstall leaves nothing behind' ($left.Count -eq 0) "left: $($left -join ', ')"
Check 'wallpapers of one''s own stay' ((Test-Path -LiteralPath $own) -and (Test-Path -LiteralPath $page)) "$data\Wallpapers"
Remove-Item -LiteralPath $data -Recurse -Force -ErrorAction SilentlyContinue # It was not there before.
Check 'the videos are untouched' ((Get-FileHash -LiteralPath $video).Hash -eq $before.Hash) $video
exit $script:failures
