$ErrorActionPreference = 'Stop'

$outDir = Join-Path $PSScriptRoot '..\target\samples'
$refDir = Join-Path $outDir 'refs'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
New-Item -ItemType Directory -Force -Path $refDir | Out-Null

# Use Unicode escapes so Windows PowerShell 5.1 handles Vietnamese names without a BOM.
$mainName = "C$([char]0x1EA3)nh bi$([char]0x1EC3)n #1 100%.mp4"
$portraitName = "d$([char]0x1ECD)c.mp4"
$rotatedName = 'xoay.mp4'
$mpeg4Name = 'mpeg4.mp4'
$fps60Name = '60.mp4'
$stillName = 'still.mp4'
$hevcName = 'hevc.mp4'
$audioOnlyName = "ch$([char]0x1EC9) c$([char]0x00F3) ti$([char]0x1EBF)ng.mp4"
$corruptName = "h$([char]0x1ECF)ng.mp4"

$mainPath = Join-Path $outDir $mainName
$portraitPath = Join-Path $outDir $portraitName
$rotatedPath = Join-Path $outDir $rotatedName
$mpeg4Path = Join-Path $outDir $mpeg4Name
$fps60Path = Join-Path $outDir $fps60Name
$stillPath = Join-Path $outDir $stillName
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

$hdColor = @('-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-color_range', 'tv')

Invoke-Ffmpeg (@(
    '-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30:duration=10',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=10',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p'
) + $hdColor + @(
    '-c:a', 'aac', '-movflags', '+faststart',
    $mainPath
))

Invoke-Ffmpeg (@(
    '-f', 'lavfi', '-i', 'testsrc2=size=1080x1920:rate=30:duration=10',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=10',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p'
) + $hdColor + @(
    '-c:a', 'aac', '-movflags', '+faststart',
    $portraitPath
))

Invoke-Ffmpeg @(
    '-display_rotation', '90',
    '-i', $mainPath,
    '-c', 'copy',
    $rotatedPath
)

Invoke-Ffmpeg @(
    '-f', 'lavfi', '-i', 'testsrc2=size=640x480:rate=30:duration=5',
    '-c:v', 'mpeg4', '-q:v', '4', '-pix_fmt', 'yuv420p',
    '-movflags', '+faststart',
    $mpeg4Path
)

Invoke-Ffmpeg (@(
    '-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=60:duration=10',
    '-f', 'lavfi', '-i', 'sine=frequency=440:duration=10',
    '-c:v', 'libx264', '-pix_fmt', 'yuv420p'
) + $hdColor + @(
    '-c:a', 'aac', '-movflags', '+faststart',
    $fps60Path
))

Invoke-Ffmpeg (@(
    '-f', 'lavfi', '-i', 'testsrc2=size=1920x1080:rate=30',
    '-frames:v', '1', '-c:v', 'libx264', '-pix_fmt', 'yuv420p'
) + $hdColor + @($stillPath))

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

# Raw 640x400 BGRA reference frames at 1.0 s for picture_matches_ffmpeg.
foreach ($pair in @(
    @($mainPath, 'sea.bgra'),
    @($portraitPath, 'portrait.bgra'),
    @($rotatedPath, 'rotated.bgra'),
    @($mpeg4Path, 'mpeg4.bgra')
)) {
    Invoke-Ffmpeg @(
        '-i', $pair[0],
        '-ss', '1',
        '-frames:v', '1',
        '-vf', 'scale=640:400:force_original_aspect_ratio=increase,crop=640:400,format=bgra',
        '-f', 'rawvideo',
        (Join-Path $refDir $pair[1])
    )
}

Get-ChildItem -LiteralPath $outDir -File | Select-Object Name, Length | Format-Table -AutoSize
Get-ChildItem -LiteralPath $refDir -File | Select-Object Name, Length | Format-Table -AutoSize
