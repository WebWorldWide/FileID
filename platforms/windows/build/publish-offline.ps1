param(
    [Parameter(Mandatory)] [string] $Destination,
    [Parameter(Mandatory)] [string] $EnginePath,
    [Parameter(Mandatory)] [string] $MsvcCrtPath,
    [string] $RuntimeBundlesPath,
    [string] $StarterModelsPath,
    [switch] $IncludeRuntimeBundles
)

$ErrorActionPreference = 'Stop'
$platformRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$appProject = Join-Path $platformRoot 'src/FileID.App/FileID.App.csproj'
$destinationFull = [System.IO.Path]::GetFullPath($Destination)
$engineFull = [System.IO.Path]::GetFullPath($EnginePath)
$msvcCrtFull = [System.IO.Path]::GetFullPath($MsvcCrtPath)
$runtimeFull = if ($RuntimeBundlesPath) { [System.IO.Path]::GetFullPath($RuntimeBundlesPath) } else { $null }

if (-not (Test-Path -LiteralPath $engineFull -PathType Leaf)) {
    throw "Release engine not found: $engineFull"
}
$msvcCrtFiles = @('concrt140.dll', 'msvcp140.dll', 'msvcp140_1.dll', 'msvcp140_2.dll', 'msvcp140_atomic_wait.dll', 'msvcp140_codecvt_ids.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', 'vcruntime140_threads.dll')
foreach ($required in $msvcCrtFiles) {
    if (-not (Test-Path -LiteralPath (Join-Path $msvcCrtFull $required) -PathType Leaf)) {
        throw "App-local Microsoft C++ runtime file missing: $required"
    }
}
if ($IncludeRuntimeBundles) {
    if (-not $RuntimeBundlesPath) { throw '-RuntimeBundlesPath is required with -IncludeRuntimeBundles.' }
    foreach ($required in @('llama.cpp/llama-server.exe', 'llama.cpp/llama-mtmd-cli.exe', 'llama.cpp/LICENSE', 'llama.cpp/LICENSE-LLVM-OpenMP', 'THIRD-PARTY-NOTICES.txt')) {
        if (-not (Test-Path -LiteralPath (Join-Path $runtimeFull $required) -PathType Leaf)) {
            throw "Verified runtime file missing: RuntimeBundles/$required"
        }
    }
}
if (Test-Path -LiteralPath $destinationFull) {
    if (@(Get-ChildItem -LiteralPath $destinationFull -Force).Count -ne 0) {
        throw "Refusing to replace a non-empty offline stage: $destinationFull"
    }
}

function Get-PeMachine([string] $path) {
    $stream = [System.IO.File]::OpenRead($path)
    try {
        $reader = [System.IO.BinaryReader]::new($stream)
        try {
            if ($reader.ReadUInt16() -ne 0x5A4D) { throw "Not a PE executable: $path" }
            $stream.Position = 0x3C
            $stream.Position = $reader.ReadUInt32()
            if ($reader.ReadUInt32() -ne 0x00004550) { throw "Invalid PE signature: $path" }
            return $reader.ReadUInt16()
        } finally { $reader.Dispose() }
    } finally { $stream.Dispose() }
}

if ((Get-PeMachine $engineFull) -ne 0x8664) { throw 'FileIDEngine.exe is not an x64 PE executable.' }

$tempStage = Join-Path ([System.IO.Path]::GetDirectoryName($destinationFull)) ('.offline-stage-' + [guid]::NewGuid().ToString('N'))
try {
    New-Item -ItemType Directory -Path $tempStage | Out-Null
    & dotnet publish $appProject -c Release -r win-x64 --self-contained true --no-restore `
        -p:Platform=x64 -p:FileIDOfflineBuild=true -p:WindowsAppSDKSelfContained=true `
        -p:PublishReadyToRun=true -p:CopyOutputSymbolsToPublishDirectory=false `
        -p:RestoreLockedMode=true "-p:PublishDir=$tempStage/" --nologo
    if ($LASTEXITCODE -ne 0) { throw "dotnet publish failed with exit code $LASTEXITCODE." }

    Copy-Item -LiteralPath $engineFull -Destination (Join-Path $tempStage 'FileIDEngine.exe')
    foreach ($runtimeDll in $msvcCrtFiles) {
        if ((Get-PeMachine (Join-Path $msvcCrtFull $runtimeDll)) -ne 0x8664) { throw "$runtimeDll is not x64." }
        Copy-Item -LiteralPath (Join-Path $msvcCrtFull $runtimeDll) -Destination $tempStage
    }
    if ($IncludeRuntimeBundles) {
        foreach ($binary in @('llama-server.exe', 'llama-mtmd-cli.exe')) {
            if ((Get-PeMachine (Join-Path $runtimeFull "llama.cpp/$binary")) -ne 0x8664) { throw "$binary is not an x64 PE executable." }
        }
        Copy-Item -LiteralPath $runtimeFull -Destination (Join-Path $tempStage 'RuntimeBundles') -Recurse
    }
    Copy-Item -LiteralPath (Join-Path $platformRoot '../../LICENSE') -Destination (Join-Path $tempStage 'LICENSE.txt')
    Copy-Item -LiteralPath (Join-Path $platformRoot '../../THIRD_PARTY_NOTICES.txt') -Destination (Join-Path $tempStage 'THIRD_PARTY_NOTICES.txt')

    Get-ChildItem -LiteralPath $tempStage -Recurse -File -Filter '*.pdb' | Remove-Item -Force
    $forbidden = @(Get-ChildItem -LiteralPath $tempStage -Recurse -File | Where-Object {
        $_.Name -like 'Microsoft.Web.WebView2.*' -or $_.Name -eq 'WebView2Loader.dll' -or $_.Extension -eq '.pdb'
    })
    if ($forbidden.Count -gt 0) { throw "Unexpected WebView2 or symbol file in stage: $($forbidden[0].Name)" }
    if ((Get-PeMachine (Join-Path $tempStage 'FileID.exe')) -ne 0x8664) { throw 'FileID.exe is not an x64 PE executable.' }
    foreach ($required in @('coreclr.dll', 'Microsoft.WindowsAppRuntime.dll', 'Microsoft.UI.Xaml.dll', 'Assets/FileID.ico', 'FileID.pri')) {
        if (-not (Test-Path -LiteralPath (Join-Path $tempStage $required) -PathType Leaf)) {
            throw "Incomplete app-local runtime or assets: $required"
        }
    }
    $scripts = Join-Path $platformRoot '../../shared/scripts'
    & python -B (Join-Path $scripts 'check_binary_privacy.py') $tempStage
    if ($LASTEXITCODE -ne 0) { throw 'Offline payload privacy check failed.' }
    if ($StarterModelsPath) {
        & python -B (Join-Path $scripts 'stage_offline_models.py') --source $StarterModelsPath --destination (Join-Path $tempStage 'Models')
        if ($LASTEXITCODE -ne 0) { throw 'Offline starter model validation failed.' }
        $notices = Join-Path $tempStage 'THIRD_PARTY_NOTICES.txt'
        $body = [IO.File]::ReadAllText($notices).Replace('downloaded on request, never bundled', 'offline starter and optional downloads')
        $body = $body.Replace('FileID does not ship model weights.', 'This offline edition includes the models listed in Models/OFFLINE-MODELS.json. Other models are optional.')
        [IO.File]::WriteAllText($notices, $body)
    }

    if (-not (Test-Path -LiteralPath $destinationFull)) {
        New-Item -ItemType Directory -Path ([System.IO.Path]::GetDirectoryName($destinationFull)) -Force | Out-Null
        [System.IO.Directory]::Move($tempStage, $destinationFull)
    } else {
        Get-ChildItem -LiteralPath $tempStage -Force | Move-Item -Destination $destinationFull
    }
    Write-Host "Offline x64 app staged: $destinationFull"
    Write-Host "Includes app-local .NET, Windows App SDK, VC++ and FileIDEngine.exe."
} finally {
    if (Test-Path -LiteralPath $tempStage) { Remove-Item -LiteralPath $tempStage -Recurse -Force }
}
