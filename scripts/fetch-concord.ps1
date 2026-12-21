[CmdletBinding()]
param(
    [string]$Repository = 'concord-net/concord'
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$root = Split-Path -Parent $PSScriptRoot
$binDir = Join-Path $root 'resources\bin'
$output = Join-Path $binDir 'concord.exe'
$metaFile = Join-Path $root 'resources\kernel-release.txt'

$headers = @{
    'Accept'               = 'application/vnd.github+json'
    'X-GitHub-Api-Version' = '2022-11-28'
    'User-Agent'           = 'myhomo-release-ci'
}
$token = if ($env:GITHUB_TOKEN) { $env:GITHUB_TOKEN } else { $env:GH_TOKEN }
if ($token) {
    $headers['Authorization'] = "Bearer $token"
}

$release = Invoke-RestMethod `
    -Uri "https://api.github.com/repos/$Repository/releases/latest" `
    -Headers $headers
$tag = [string]$release.tag_name
if (-not $tag) {
    throw "Latest release of $Repository has no tag name"
}

$asset = @($release.assets | Where-Object {
    $_.name -match '^concord-.*-x86_64-pc-windows-msvc\.exe$'
}) | Select-Object -First 1
if (-not $asset) {
    throw "No Windows x86_64 executable found in $Repository release $tag"
}

$sumsAsset = @($release.assets | Where-Object { $_.name -eq 'SHA256SUMS' }) | Select-Object -First 1
if (-not $sumsAsset) {
    throw "No SHA256SUMS asset found in $Repository release $tag"
}

$sumsResponse = Invoke-WebRequest -Uri $sumsAsset.browser_download_url -UseBasicParsing
$sums = $sumsResponse.Content
if ($sums -is [byte[]]) {
    $sums = [System.Text.Encoding]::UTF8.GetString($sums)
}
$pattern = '^([0-9a-fA-F]{64})\s+' + [regex]::Escape($asset.name) + '$'
$line = @($sums -split "`r?`n" | ForEach-Object { $_.Trim() } | Where-Object { $_ -match $pattern }) |
    Select-Object -First 1
if (-not $line) {
    throw "SHA256SUMS in $Repository release $tag does not list $($asset.name)"
}
$expected = ([regex]::Match($line, '^([0-9a-fA-F]{64})')).Groups[1].Value.ToLowerInvariant()

New-Item -ItemType Directory -Force -Path $binDir | Out-Null
$temp = "$output.download"
if (Test-Path -LiteralPath $temp) {
    Remove-Item -Force -LiteralPath $temp
}
try {
    Invoke-WebRequest `
        -Uri $asset.browser_download_url `
        -OutFile $temp `
        -UseBasicParsing
    $actual = (Get-FileHash -LiteralPath $temp -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "SHA256 mismatch for $($asset.name): expected $expected, got $actual"
    }
    Move-Item -Force -LiteralPath $temp -Destination $output
} finally {
    if (Test-Path -LiteralPath $temp) {
        Remove-Item -Force -LiteralPath $temp -ErrorAction SilentlyContinue
    }
}

[System.IO.File]::WriteAllText($metaFile, "$tag`n", [System.Text.Encoding]::ASCII)
Write-Host "Fetched Concord $tag ($($asset.name))"
Write-Host "SHA256: $actual"
Write-Host "Wrote $output"
Write-Host "Wrote $metaFile"
