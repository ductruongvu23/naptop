$ErrorActionPreference = 'Stop'

$outDir = Join-Path $PSScriptRoot '..\target\samples'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

# Use Unicode escapes so Windows PowerShell 5.1 handles Vietnamese names without a BOM.
$mainName = "C$([char]0x1EA3)nh bi$([char]0x1EC3)n #1 100%.mp4"
$portraitName = "d$([char]0x1ECD)c.mp4"
$rotatedName = 'xoay.mp4'
$hevcName = 'hevc.mp4'
$audioOnlyName = "ch$([char]0x1EC9) c$([char]0x00F3) ti$([char]0x1EBF)ng.mp4"
$corruptName = "h$([char]0x1ECF)ng.mp4"

$mainPath = Join-Path $outDir $mainName
$portraitPath = Join-Path $outDir $portraitName
$rotatedPath = Join-Path $outDir $rotatedName
$hevcPath = Join-Path $outDir $hevcName
$audioOnlyPath = Join-Path $outDir $audioOnlyName
$corruptPath = Join-Path $outDir $corruptName

function Invoke-Ffmpeg {
    param([string[]]$FfmpegArgs)
    & ffmpeg -hide_banner -loglevel error -y @FfmpegArgs
    if ($LASTEXITCODE -ne 0) {
        throw "ffmpeg failed with exit code $LASTEXITCODE"
    }
}

Invoke-Ffmpeg @(
    '-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30:duration=10',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=10',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p',
    '-c:a', 'aac', '-movflags', '+faststart',
    $mainPath
)

Invoke-Ffmpeg @(
    '-f', 'lavfi', '-i', 'testsrc2=size=1080x1920:rate=30:duration=10',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=10',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p',
    '-c:a', 'aac', '-movflags', '+faststart',
    $portraitPath
)

Invoke-Ffmpeg @(
    '-display_rotation', '90',
    '-i', $mainPath,
    '-c', 'copy',
    $rotatedPath
)

Invoke-Ffmpeg @(
    '-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30:duration=3',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=3',
    '-c:v', 'libx265', '-pix_fmt', 'yuv420p',
    '-c:a', 'aac', '-movflags', '+faststart',
    $hevcPath
)

Invoke-Ffmpeg @(
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=3',
    '-c:a', 'aac',
    $audioOnlyPath
)

$bytes = New-Object byte[] 2000
$fs = [System.IO.File]::OpenRead($mainPath)
try {
    $read = $fs.Read($bytes, 0, $bytes.Length)
} finally {
    $fs.Dispose()
}
if ($read -lt 2000) {
    $bytes = $bytes[0..($read - 1)]
}
[System.IO.File]::WriteAllBytes($corruptPath, $bytes)

Get-ChildItem -LiteralPath $outDir | Select-Object Name, Length | Format-Table -AutoSize
