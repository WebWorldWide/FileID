[CmdletBinding()]
param([Parameter(Mandatory)][string]$Path)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
$packagePath = (Resolve-Path -LiteralPath $Path).Path
$archive = [IO.Compression.ZipFile]::OpenRead($packagePath)
try {
    $entry = $archive.GetEntry('AppxManifest.xml')
    if (-not $entry) { throw 'Package manifest is missing.' }
    $reader = [IO.StreamReader]::new($entry.Open())
    try { [xml]$manifest = $reader.ReadToEnd() } finally { $reader.Dispose() }
    $identity = $manifest.Package.Identity
    if ($archive.Entries.FullName -match '^FileID[^/]*\.pdb$') {
        throw 'FileID debug symbols must stay outside the Store package.'
    }
    if ($identity.Name -ne 'AdamNolle.FileID' -or
        $identity.Publisher -ne 'CN=B6BC6354-0217-4C63-8B82-7040B465A25E' -or
        $manifest.Package.Properties.PublisherDisplayName -ne 'Adam Nolle') {
        throw 'Package identity does not match the reserved Partner Center listing.'
    }
    $version = (Get-Content (Join-Path $PSScriptRoot '../VERSION') -Raw).Trim() + '.0'
    if ($identity.Version -ne $version -or $identity.ProcessorArchitecture -notin @('x64', 'arm64')) {
        throw 'Package version or architecture does not match the supported release.'
    }
    foreach ($required in @('FileID.exe', 'FileIDEngine.exe', 'FileID.pri',
    'RuntimeBundles/llama.cpp/llama-server.exe',
    'RuntimeBundles/llama.cpp/llama-mtmd-cli.exe', 'RuntimeBundles/llama.cpp/LICENSE', 'Assets/StoreLogo.png', 'Assets/Square44x44Logo.png',
        'Assets/Square150x150Logo.png', 'Assets/FileID.ico', 'Assets/Square44x44Logo.targetsize-256_altform-unplated.png',
        'Assets/Fonts/Archivo-OFL.txt', 'Assets/Fonts/InstrumentSerif-OFL.txt',
        'Assets/Fonts/Archivo-Variable.ttf', 'Assets/Fonts/InstrumentSerif-Regular.ttf',
        'LICENSE.txt', 'THIRD_PARTY_NOTICES.txt')) {
        if (-not $archive.GetEntry($required)) { throw "Package payload missing: $required" }
    }
    $pdfium = @($archive.Entries | Where-Object { $_.FullName -match '(^|/)pdfium\.dll$|^licenses/pdfium/' })
    if ($pdfium.Count -gt 0) {
        throw "The package carries pdfium ($($pdfium[0].FullName)); the engine draws PDF pages with Windows.Data.Pdf."
    }
    $unused = @($archive.Entries | Where-Object { $_.Name -match '^(Microsoft\.Web\.WebView2\..*|WebView2Loader\.dll|Microsoft\.Graphics\.Canvas.*)$' })
    if ($unused.Count -gt 0) {
        throw "The package carries $($unused[0].FullName); FileID has no WebView and draws with Microsoft.UI.Composition."
    }
    foreach ($mark in @('library','favorites','people','moments','describe','chat','takes','duplicates','organize','tools','settings')) {
        if (-not $archive.GetEntry("Assets/Navigation/$mark.svg")) { throw "Missing navigation mark: $mark" }
    }
    $expectedMachine = @{ 'x64' = 0x8664; 'arm64' = 0xAA64 }[[string]$identity.ProcessorArchitecture]
    $server = 'RuntimeBundles/llama.cpp/llama-server.exe'
    $binaries = @('FileIDEngine.exe', $server)
    if ($archive.GetEntry($server).Length -lt 20000) {
        $implementation = 'RuntimeBundles/llama.cpp/llama-server-impl.dll'
        if ($archive.GetEntry($server).Length -lt 8192 -or $archive.GetEntry($implementation).Length -lt 20000) {
            throw 'The llama-server launcher requires its matching implementation DLL.'
        }
        $binaries += $implementation
    }
    foreach ($binary in $binaries) {
        $stream = $archive.GetEntry($binary).Open()
        try {
            $header = [byte[]]::new(4096)
            $read = 0
            while ($read -lt $header.Length) {
                $count = $stream.Read($header, $read, $header.Length - $read)
                if ($count -le 0) { break }
                $read += $count
            }
        } finally { $stream.Dispose() }
        $peOffset = if ($read -ge 0x40) { [BitConverter]::ToInt32($header, 0x3c) } else { -1 }
        if ($peOffset -lt 0 -or $peOffset + 6 -gt $read -or
            [BitConverter]::ToUInt16($header, $peOffset + 4) -ne $expectedMachine) {
            throw "$binary is not built for the package architecture ($($identity.ProcessorArchitecture))."
        }
    }
    foreach ($name in @('Microsoft.WindowsAppRuntime.1.7', 'Microsoft.VCLibs.140.00.UWPDesktop')) {
        if ($name -notin @($manifest.Package.Dependencies.PackageDependency.Name)) {
            throw "Store-managed runtime dependency missing: $name"
        }
    }
    if ($manifest.Package.Capabilities.Capability.Name -ne 'runFullTrust') {
        throw 'The native app requires the declared runFullTrust capability.'
    }
    if ($manifest.Package.Applications.Application.Executable -ne 'FileID.exe') {
        throw 'Unexpected application entry point.'
    }
    Write-Host "Store identity and payload verified: $($identity.Name) $version"
} finally { $archive.Dispose() }
