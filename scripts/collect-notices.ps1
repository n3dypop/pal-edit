#requires -Version 7.0
# Run from the repository root. Only cargo reads the network, and only to
# obtain the locked packages if they have not already been downloaded.
[CmdletBinding()]
param(
    [string]$OutputPath = 'dist/THIRD-PARTY-NOTICES.txt'
)

$ErrorActionPreference = 'Stop'
$platform = 'x86_64-pc-windows-msvc'
$metadata = cargo metadata --locked --format-version 1 --filter-platform $platform
if ($LASTEXITCODE) { throw 'Could not read Cargo metadata' }
$graph = $metadata | ConvertFrom-Json -AsHashtable -Depth 100
# Ignore Cargo's color setting and repeated-dependency markers in CI.
$tree = cargo tree --locked --color never --target $platform --edges normal,build --prefix none --format '{p}'
if ($LASTEXITCODE) { throw 'Could not resolve Windows dependencies' }
$crates = @($tree -replace ' \(.*$', '' | Sort-Object -Unique)
$packages = @($graph.packages | Where-Object {
    $_.source -and "$($_.name) v$($_.version)" -cin $crates
} | Sort-Object name, version)
if (!$packages.Count -or $packages.Count -ne ($crates.Count - 1)) {
    throw 'Unexpected dependency list'
}

# A "license" block supplies terms absent from the crate. A "notice" block
# supplements its license files. Both must match the published revision.
$reviewed = @{}
$blocks = [IO.File]::ReadAllText("$PSScriptRoot/third-party.txt") -csplit '(?m)(?=^@@ )'
foreach ($block in $blocks) {
    if (!$block.Trim()) { continue }
    $header, $body = $block -split '\r?\n', 2
    if ($header -cnotmatch '^@@ (license|notice) ([\w-]+ [\w.+-]+) ([a-f0-9]{40})$' -or !$body.Trim()) {
        throw "Invalid third-party entry: $header"
    }
    $key = $Matches[2]
    if ($reviewed.ContainsKey($key)) { throw "Duplicate third-party entry for $key" }
    $reviewed[$key] = @{ Kind = $Matches[1]; Revision = $Matches[3]; Text = $body.TrimEnd() }
}

$filePattern = '^(licen[cs]e|copying|copyright|notice|unlicense)([._-]|$)'
$notices = [Text.StringBuilder]::new()
foreach ($package in $packages) {
    $key = "$($package.name) $($package.version)"
    $root = Split-Path -LiteralPath $package.manifest_path
    $files = @(Get-ChildItem -LiteralPath $root -File | Where-Object {
        $_.Name -match $filePattern
    } | Sort-Object Name)
    $entry = $reviewed[$key]
    if (!$files -and $entry.Kind -cne 'license') { throw "Missing license for $key" }
    if ($entry) {
        $vcs = Get-Content -LiteralPath "$root/.cargo_vcs_info.json" -Raw | ConvertFrom-Json
        if ($entry.Revision -cne $vcs.git.sha1) { throw "Review changed source for $key" }
        if ($entry.Kind -ceq 'license' -and ($files -or
            $entry.Text -cnotmatch 'Permission is hereby granted' -or
            $entry.Text -cnotmatch 'THE SOFTWARE IS PROVIDED')) {
            throw "Review license terms for $key"
        }
        $reviewed.Remove($key)
    }

    $null = $notices.AppendLine("===== $key =====")
    $null = $notices.AppendLine($package.license).AppendLine($package.repository)
    # Some crates carry additional licenses beside generated data (for
    # example regex-syntax's Unicode tables). Exclude top-level test assets.
    if (Test-Path -LiteralPath "$root/src" -PathType Container) {
        $files += @(Get-ChildItem -LiteralPath "$root/src" -File -Recurse | Where-Object {
            $_.Name -match $filePattern
        } | Sort-Object FullName)
    }
    foreach ($file in $files) {
        $relative = [IO.Path]::GetRelativePath($root, $file.FullName).Replace('\', '/')
        $text = [IO.File]::ReadAllText($file.FullName)
        if (!$text.Trim()) { throw "Empty $($file.Name) for $key" }
        $null = $notices.AppendLine($relative).AppendLine($text)
    }
    if ($entry) {
        $null = $notices.AppendLine("Source revision $($entry.Revision)").AppendLine($entry.Text)
    }
    $null = $notices.AppendLine()
}
if ($reviewed.Count) {
    throw "Review outdated third-party entries: $($reviewed.Keys -join ', ')"
}
[IO.File]::WriteAllText([IO.Path]::GetFullPath($OutputPath, $PWD.Path), $notices.ToString())
Write-Host "Collected third-party terms for $($packages.Count) packages."
