[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$OutputRoot,

    [Parameter(Mandatory = $true)]
    [string]$CacheDir,

    [ValidateSet('x64', 'arm64')]
    [string]$Architecture = 'x64'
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

$llamaSha256 = @{
    'x64'   = 'd29a16265d26ef7598209caaf1a544cbfa6abe2858c24b0ce4ae6bff87a76f22'
    'arm64' = 'f361ee4fe49562933b2b795519bc39174eebcb2b4cf61f4ad0cc5fb42abe9e53'
}[$Architecture]
$llamaArchive = "llama-b12774-bin-win-vulkan-$Architecture.zip"
Expand-VerifiedZip `
    $llamaArchive `
    "https://github.com/ggml-org/llama.cpp/releases/download/b12774/$llamaArchive" `
    $llamaSha256 `
    $llamaRoot
Remove-Item -LiteralPath (Join-Path $llamaRoot 'llama-connect.exe') -Force -ErrorAction SilentlyContinue
Copy-Item -LiteralPath (Get-VerifiedFile `
    'llama.cpp-b12774-LICENSE.txt' `
    'https://raw.githubusercontent.com/ggml-org/llama.cpp/b12774/LICENSE' `
    '94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d') `
    -Destination (Join-Path $llamaRoot 'LICENSE')

$notices = @(
    'FileID includes the following third-party runtime components:',
    '',
    "llama.cpp b12774 Windows Vulkan runtime ($Architecture)",
    'Source: https://github.com/ggml-org/llama.cpp/tree/b12774',
    'License: MIT; see RuntimeBundles/llama.cpp/LICENSE.'
)
[IO.File]::WriteAllLines(
    (Join-Path $OutputRoot 'THIRD-PARTY-NOTICES.txt'),
    $notices,
    [Text.UTF8Encoding]::new($false))

Write-Host "Verified and staged the llama.cpp Vulkan runtime ($Architecture)."
