[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$OutputRoot,

    [Parameter(Mandatory = $true)]
    [string]$CacheDir
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$OutputRoot = [IO.Path]::GetFullPath($OutputRoot)
$CacheDir = [IO.Path]::GetFullPath($CacheDir)
New-Item -ItemType Directory -Force -Path $OutputRoot, $CacheDir | Out-Null

function Get-VerifiedFile([string]$Name, [string]$Uri, [string]$Sha256) {
    $path = Join-Path $CacheDir $Name
    $expected = $Sha256.ToLowerInvariant()
    if (Test-Path -LiteralPath $path -PathType Leaf) {
        $cached = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($cached -eq $expected) { return $path }
        Write-Host "  discarding invalid cached file: $path" -ForegroundColor Yellow
        Remove-Item -LiteralPath $path -Force
    }
    $temporary = "$path.tmp-$PID"
    Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue
    try {
        Invoke-WebRequest -Uri $Uri -OutFile $temporary -UseBasicParsing
        $actual = (Get-FileHash -LiteralPath $temporary -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "SHA-256 mismatch for $Name; expected $expected, got $actual."
        }
        Move-Item -LiteralPath $temporary -Destination $path -Force
    } finally {
        Remove-Item -LiteralPath $temporary -Force -ErrorAction SilentlyContinue
    }
    return $path
}

function Expand-VerifiedZip([string]$Name, [string]$Uri, [string]$Sha256, [string]$Destination) {
    $archive = Get-VerifiedFile $Name $Uri $Sha256
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $Destination, $true)
}

$llamaRoot = Join-Path $OutputRoot 'llama.cpp'
$whisperRoot = Join-Path $OutputRoot 'whisper.cpp'

Expand-VerifiedZip `
    'llama-b12774-bin-win-vulkan-x64.zip' `
    'https://github.com/ggml-org/llama.cpp/releases/download/b12774/llama-b12774-bin-win-vulkan-x64.zip' `
    'd29a16265d26ef7598209caaf1a544cbfa6abe2858c24b0ce4ae6bff87a76f22' `
    $llamaRoot
Remove-Item -LiteralPath (Join-Path $llamaRoot 'llama-connect.exe') -Force
Copy-Item -LiteralPath (Get-VerifiedFile `
    'llama.cpp-b12774-LICENSE.txt' `
    'https://raw.githubusercontent.com/ggml-org/llama.cpp/b12774/LICENSE' `
    '94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d') `
    -Destination (Join-Path $llamaRoot 'LICENSE')

Expand-VerifiedZip `
    'whisper-bin-x64.zip' `
    'https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.0/whisper-bin-x64.zip' `
    '00c4304b6be363a224a4b69829df49009f74131df8c3ce6a5878b89a11cd26ef' `
    $whisperRoot
Copy-Item -LiteralPath (Get-VerifiedFile `
    'whisper.cpp-v1.9.0-LICENSE.txt' `
    'https://raw.githubusercontent.com/ggml-org/whisper.cpp/v1.9.0/LICENSE' `
    '94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d') `
    -Destination (Join-Path $whisperRoot 'LICENSE')

$notices = @(
    'FileID includes the following third-party runtime components:',
    '',
    'llama.cpp b12774 Windows Vulkan runtime',
    'Source: https://github.com/ggml-org/llama.cpp/tree/b12774',
    'License: MIT; see RuntimeBundles/llama.cpp/LICENSE.',
    '',
    'whisper.cpp v1.9.0 Windows runtime',
    'Source: https://github.com/ggml-org/whisper.cpp/tree/v1.9.0',
    'License: MIT; see RuntimeBundles/whisper.cpp/LICENSE.'
)
[IO.File]::WriteAllLines(
    (Join-Path $OutputRoot 'THIRD-PARTY-NOTICES.txt'),
    $notices,
    [Text.UTF8Encoding]::new($false))

Write-Host 'Verified and staged llama.cpp Vulkan and whisper.cpp runtimes.'
