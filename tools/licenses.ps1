# Collects the licence texts of everything linked into naptop.exe in target/THIRD-PARTY.txt.
# Exits with 1 when a package has none; add its text to installer/licenses/<name>.txt then.
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$target = 'x86_64-pc-windows-msvc'
$utf8 = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = $utf8 # what cargo writes

Push-Location $root
try {
    $tree = cargo tree --locked -e 'normal,no-proc-macro' --target $target --prefix none -f '{p}'
    if ($LASTEXITCODE -ne 0) { throw "cargo tree failed with exit code $LASTEXITCODE" }
    $metadata = cargo metadata --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE" }
} finally { Pop-Location }

$linked = @{}
foreach ($line in $tree) {
    if ($line -match '^(\S+) v(\S+)') { $linked["$($Matches[1]) $($Matches[2])"] = $true }
}
$packages = @(($metadata | ConvertFrom-Json).packages |
    Where-Object { $_.source -and $linked["$($_.name) $($_.version)"] } |
    Sort-Object name, version)
if ($packages.Count -ne $linked.Count - 1) { throw "Found $($packages.Count) of $($linked.Count - 1) packages" }

# Many packages share the same text, so it is written once below all of their names.
$groups = [ordered]@{}
function Add-Text {
    param([string]$Name, [string]$File)
    $text = ([System.IO.File]::ReadAllText($File, $utf8) -replace "`r`n?", "`n").Trim()
    if (-not $groups.Contains($text)) { $groups[$text] = New-Object System.Collections.Generic.List[string] }
    if (-not $groups[$text].Contains($Name)) { $groups[$text].Add($Name) }
}

Add-Text 'Rust standard library (MIT OR Apache-2.0) https://github.com/rust-lang/rust' (Join-Path $root 'installer\licenses\rust.txt')
$missing = @()
foreach ($p in $packages) {
    $dir = Split-Path -Parent $p.manifest_path
    $files = @(Get-ChildItem -LiteralPath $dir -File |
        Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|UNLICENSE|NOTICE|COPYRIGHT)' -or $_.Name -eq $p.license_file })
    if (Test-Path -LiteralPath (Join-Path $dir 'LICENSES')) { $files += @(Get-ChildItem -LiteralPath (Join-Path $dir 'LICENSES') -File) }
    if ($files.Count -eq 0) {
        # Published without its licence. The parts of a project (lyon_path, webview2-com) share one file here.
        $own = Join-Path $root "installer\licenses\$(($p.name -split '[-_]')[0]).txt"
        if (Test-Path -LiteralPath $own) { $files = @(Get-Item -LiteralPath $own) }
    }
    if ($files.Count -eq 0) { $missing += "$($p.name) $($p.version) ($($p.license))" }
    foreach ($f in $files) { Add-Text "$($p.name) $($p.version) ($($p.license)) $($p.repository)" $f.FullName }
    # What some packages bring along from others.
    if ($p.name -eq 'rquickjs-sys') { Add-Text 'QuickJS-ng (MIT) https://github.com/quickjs-ng/quickjs' (Join-Path $dir 'quickjs\LICENSE') }
    if ($p.name -eq 'webview2-com-sys') { Add-Text 'Microsoft WebView2 loader (BSD-3-Clause) https://aka.ms/webview2' (Join-Path $root 'installer\licenses\webview2-loader.txt') }
}
if ($missing.Count -gt 0) {
    Write-Output 'No licence text for:' $missing
    exit 1
}

$out = New-Object System.Text.StringBuilder
[void]$out.Append("Naptop is built with the packages below. Each list is followed by the licence they share.`n")
foreach ($text in $groups.Keys) {
    [void]$out.Append("`n$('=' * 80)`n$($groups[$text] -join "`n")`n$('-' * 80)`n`n$text`n")
}
$file = Join-Path $root 'target\THIRD-PARTY.txt'
[System.IO.File]::WriteAllText($file, $out.ToString(), $utf8)
Write-Output "$($packages.Count) packages, $($groups.Count) texts, $([int]((Get-Item -LiteralPath $file).Length / 1KB)) KB: $file"
exit 0
