[CmdletBinding()]
param(
    [ValidateSet('x64', 'arm64')]
    [string]$Architecture = 'x64',
    [switch]$SkipEngineBuild,
    [string]$EnginePath = '',
    [string]$OutputDirectory = ''
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$platformRoot = Split-Path $PSScriptRoot -Parent
$repoRoot = (Resolve-Path (Join-Path $platformRoot '../..')).Path
$engineRoot = Join-Path $platformRoot 'src/engine'
$rustTarget = @{ 'x64' = 'x86_64-pc-windows-msvc'; 'arm64' = 'aarch64-pc-windows-msvc' }[$Architecture]
$version = (Get-Content (Join-Path $platformRoot 'VERSION') -Raw).Trim()
& (Join-Path $PSScriptRoot 'verify-version.ps1')
$packageVersion = "$version.0"
if ([string]::IsNullOrWhiteSpace($OutputDirectory)) {
    $OutputDirectory = Join-Path $platformRoot 'dist/store'
}
$OutputDirectory = [IO.Path]::GetFullPath($OutputDirectory)
New-Item -ItemType Directory -Force -Path $OutputDirectory | Out-Null
$stage = Join-Path $OutputDirectory ("stage-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $stage | Out-Null
try {

function Invoke-Checked {
    param([string]$Executable, [string[]]$Arguments)
    & $Executable @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Executable failed with exit code $LASTEXITCODE." }
}

$vswhere = "${env:ProgramFiles(x86)}/Microsoft Visual Studio/Installer/vswhere.exe"
if (-not (Test-Path $vswhere)) { throw 'Visual Studio with WinUI build tools is required.' }
$msbuild = & $vswhere -latest -products '*' -requires Microsoft.Component.MSBuild -find 'MSBuild/**/Bin/MSBuild.exe' |
    Select-Object -First 1
if (-not $msbuild) { throw 'MSBuild was not found by vswhere.' }
$sdkBin = Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin" -Directory |
    Where-Object { $_.Name -match '^10\.0\.\d+\.\d+$' } |
    Sort-Object { [version]$_.Name } -Descending |
    ForEach-Object { Join-Path $_.FullName 'x64/MakeAppx.exe' } |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $sdkBin) { throw 'MakeAppx.exe from the Windows SDK is required.' }

if (-not $SkipEngineBuild) {
    # The engine names its sources fileid/…, cargo/… or ~/…; the privacy gate fails on a runner or home path.
    . (Join-Path $repoRoot 'shared/scripts/remap-paths.ps1')
    Push-Location $engineRoot
    try {
        Invoke-Checked 'cargo' @('build', '--locked', '--release', '--target', $rustTarget, '--config', $FileIDCargoRemap)
    } finally { Pop-Location }
}
if ([string]::IsNullOrWhiteSpace($EnginePath)) {
    $EnginePath = Join-Path $engineRoot "target/$rustTarget/release/FileIDEngine.exe"
}
if (-not (Test-Path -LiteralPath $EnginePath -PathType Leaf)) { throw "Engine not found: $EnginePath" }

$publishArgs = @(
    (Join-Path $platformRoot 'src/FileID.App/FileID.App.csproj'),
    '/restore', '/t:Publish', '/p:Configuration=Release', "/p:Platform=$Architecture",
    "/p:RuntimeIdentifier=win-$Architecture", '/p:SelfContained=true',
    '/p:FileIDStoreBuild=true', "/p:PublishDir=$stage/", '/m', '/nologo'
)
# VS 2022 Build Tools includes MSBuild 17, which cannot resolve the .NET 10 SDK.
if ((Get-Item -LiteralPath $msbuild).VersionInfo.FileMajorPart -lt 18) {
    Push-Location $platformRoot
    try { Invoke-Checked 'dotnet' (@('msbuild') + $publishArgs) }
    finally { Pop-Location }
} else {
    Invoke-Checked $msbuild $publishArgs
}
Copy-Item -LiteralPath $EnginePath -Destination (Join-Path $stage 'FileIDEngine.exe')
# Project references can still copy portable symbols alongside their DLLs.
# Retain symbols in the build output only, outside the Store upload.
Get-ChildItem -LiteralPath $stage -File -Filter 'FileID*.pdb' | Remove-Item -Force
$runtimeBundleDir = Join-Path $stage 'RuntimeBundles'
Invoke-Checked 'pwsh' @(
    '-NoProfile',
    '-File', (Join-Path $PSScriptRoot 'fetch-store-runtimes.ps1'),
    '-OutputRoot', $runtimeBundleDir,
    '-Architecture', $Architecture,
    '-CacheDir', (Join-Path $platformRoot 'dist/runtime-cache')
)
foreach ($required in @(
    'FileID.exe', 'FileIDEngine.exe', 'FileID.pri', 'e_sqlite3.dll',
    'RuntimeBundles/llama.cpp/llama-server.exe',
    'RuntimeBundles/llama.cpp/llama-mtmd-cli.exe',
    'RuntimeBundles/THIRD-PARTY-NOTICES.txt'
)) {
    if (-not (Test-Path (Join-Path $stage $required))) { throw "Missing package payload: $required" }
}
$unused = @(Get-ChildItem -LiteralPath $stage -Recurse -File |
    Where-Object { $_.Name -like 'Microsoft.Web.WebView2.*' -or $_.Name -eq 'WebView2Loader.dll' -or $_.Name -like 'Microsoft.Graphics.Canvas*' })
if ($unused.Count -gt 0) {
    throw "$($unused[0].Name) is in the package payload. FileID has no WebView and draws with Microsoft.UI.Composition; WebView2 and Win2D must not ship."
}
Copy-Item -Path (Join-Path $platformRoot 'store/Assets/*.png') -Destination (Join-Path $stage 'Assets')
Copy-Item -LiteralPath (Join-Path $repoRoot 'LICENSE') -Destination (Join-Path $stage 'LICENSE.txt')
Copy-Item -LiteralPath (Join-Path $repoRoot 'THIRD_PARTY_NOTICES.txt') -Destination (Join-Path $stage 'THIRD_PARTY_NOTICES.txt')
$docsStage = Join-Path $stage 'Docs'
New-Item -ItemType Directory -Force -Path $docsStage | Out-Null
Copy-Item -LiteralPath (Join-Path $repoRoot 'shared/docs/PRIVACY.md') -Destination (Join-Path $docsStage 'PRIVACY.md')

[xml]$manifest = Get-Content (Join-Path $platformRoot 'store/AppxManifest.xml') -Raw
$manifest.Package.Identity.Version = $packageVersion
$manifest.Package.Identity.ProcessorArchitecture = $Architecture
$manifest.Save((Join-Path $stage 'AppxManifest.xml'))
Invoke-Checked 'python' @((Join-Path $repoRoot 'shared/scripts/check_binary_privacy.py'), $stage)
$package = Join-Path $OutputDirectory "FileID-$version-$Architecture.msix"
Invoke-Checked $sdkBin @('pack', '/d', $stage, '/p', $package, '/o')
& (Join-Path $PSScriptRoot 'verify-store-package.ps1') -Path $package
$hash = (Get-FileHash -LiteralPath $package -Algorithm SHA256).Hash.ToLowerInvariant()
[IO.File]::WriteAllText("$package.sha256", "$hash  $([IO.Path]::GetFileName($package))`n")
Write-Host "Store package: $package"
Write-Host 'Unsigned upload artifact; Microsoft signs the distributed Store package.'
Write-Host 'Complete the release blockers in shared/docs/WINDOWS_STORE.md before submission.'
} finally {
    Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
}
