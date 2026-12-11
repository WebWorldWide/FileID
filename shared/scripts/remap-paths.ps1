# Dot-sourced by Windows release builds; the PowerShell twin of remap-paths.sh (read it for the why). Sets
# $FileIDRemapPairs (OLD=NEW, general to specific: rustc applies the last match) and $FileIDCargoRemap, a value for
# `cargo build --config` that Cargo joins with .cargo/config.toml's rustflags.

function Get-FileIDRemapPair([string]$Prefix, [string]$Replacement) {
    if (-not $Prefix -or -not [System.IO.Path]::IsPathRooted($Prefix)) { return }
    $trimmed = $Prefix.TrimEnd('\', '/')
    if (-not $trimmed -or $trimmed -match '^[A-Za-z]:$') { return }
    if ($trimmed.Contains("'")) { throw "remap-paths.ps1: cannot remap a path with a single quote: $trimmed" }
    "$trimmed=$Replacement"
}
$fileIdHome = if ($env:USERPROFILE) { $env:USERPROFILE } else { $env:HOME }
$FileIDRemapPairs = @(
    Get-FileIDRemapPair $fileIdHome '~'
    Get-FileIDRemapPair $(if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } elseif ($fileIdHome) { Join-Path $fileIdHome '.rustup' }) 'rustup'
    Get-FileIDRemapPair $(if ($env:CARGO_HOME) { $env:CARGO_HOME } elseif ($fileIdHome) { Join-Path $fileIdHome '.cargo' }) 'cargo'
    Get-FileIDRemapPair $env:CARGO_TARGET_DIR 'target'
    Get-FileIDRemapPair (Split-Path (Split-Path $PSScriptRoot -Parent) -Parent) 'fileid'
)
$FileIDCargoRemap = "target.'cfg(all())'.rustflags=[" + (($FileIDRemapPairs | ForEach-Object { "'--remap-path-prefix=$_'," }) -join '') + ']'
Remove-Variable fileIdHome
