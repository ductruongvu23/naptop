# Puts a useless DLL under every Windows DLL name next to a copy of Naptop and starts it.
# None of them may be loaded: code from the same folder could otherwise slip into Naptop.
param([string]$Exe = '')

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $root 'target\release\naptop.exe' }

Add-Type -Namespace Naptop -Name DllCheck -MemberDefinition @'
[DllImport("kernel32.dll")] public static extern uint SetErrorMode(uint mode);
[DllImport("kernel32.dll", CharSet = CharSet.Unicode)] public static extern bool CreateHardLinkW(string link, string file, IntPtr none);
'@

$dir = Join-Path $root 'target\planted'
if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
[void](New-Item -ItemType Directory -Path $dir)
Copy-Item -LiteralPath $Exe -Destination (Join-Path $dir 'naptop.exe')
$dlls = [IO.Directory]::GetFiles("$env:windir\System32", '*.dll')
for ($i = 0; $i -lt $dlls.Count; $i++) {
    # One file can have 1024 names at most.
    if ($i % 1000 -eq 0) {
        $fake = Join-Path $dir "fake$i.bin"
        Copy-Item -LiteralPath "$env:windir\System32\version.dll" -Destination $fake
    }
    $name = Join-Path $dir ([IO.Path]::GetFileName($dlls[$i]))
    if (-not [Naptop.DllCheck]::CreateHardLinkW($name, $fake, [IntPtr]::Zero)) { throw "Could not make $name" }
}

# A child inherits this mode, so Windows puts no error box on the screen when it fails.
[void][Naptop.DllCheck]::SetErrorMode(1)
$start = New-Object Diagnostics.ProcessStartInfo (Join-Path $dir 'naptop.exe'), '--exit'
$start.UseShellExecute = $false
$p = [Diagnostics.Process]::Start($start)
if (-not $p.WaitForExit(10000)) { $p.Kill(); $p.WaitForExit() }
$code = $p.ExitCode
Remove-Item -LiteralPath $dir -Recurse -Force

if ($code -ne 0) {
    Write-Output ('FAIL {0} DLLs next to naptop.exe: it ended with 0x{1:X8}' -f $dlls.Count, $code)
    exit 1
}
Write-Output "PASS $($dlls.Count) DLLs next to naptop.exe: none was loaded"
