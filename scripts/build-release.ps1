# Run from a Windows checkout. Keep local build paths out of Rust diagnostics.
$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$registry = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$previous = $env:CARGO_ENCODED_RUSTFLAGS
$separator = [char]31
$flags = @()
if ($previous) {
    $flags += $previous.Split($separator)
} elseif ($env:RUSTFLAGS) {
    $flags += $env:RUSTFLAGS -split '\s+' | Where-Object { $_ }
}
# Rust uses the last matching prefix. Put the more specific paths last.
$paths = @(
    @($HOME, 'home'),
    @($root, 'pal-edit'),
    @([IO.Path]::GetFullPath($registry), 'cargo'),
    @([IO.Path]::GetFullPath($target), 'target')
)
foreach ($pair in $paths) {
    $flags += "--remap-path-prefix=$($pair[0])=$($pair[1])"
}
try {
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join $separator
    cargo build --release --locked --manifest-path (Join-Path $root 'Cargo.toml')
    if ($LASTEXITCODE) { throw 'Release build failed' }
    $exe = Join-Path $target 'release/pal-edit.exe'
    $bytes = [IO.File]::ReadAllBytes($exe)
    $text = [Text.Encoding]::UTF8.GetString($bytes)
    foreach ($pair in $paths) {
        foreach ($path in @($pair[0], $pair[0].Replace('\', '/'))) {
            if ($text.IndexOf($path, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "Found a local $($pair[1]) path in the release binary"
            }
        }
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $previous
}
