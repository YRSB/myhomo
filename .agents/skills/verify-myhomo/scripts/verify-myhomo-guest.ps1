param(
    [Parameter(Mandatory)]
    [ValidateSet('status', 'prepare', 'capture', 'cleanup', 'stop')]
    [string]$Action,
    [int]$ProcessId = 0,
    [string]$Source,
    [string]$OutDir,
    [string]$SeedFile,
    [string]$DllDir,
    [string]$ServeDir,
    [string]$FixtureFile,
    [int]$Port = 38912
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$myhomoData = Join-Path $env:APPDATA 'myhomo'

function Write-Result($value) {
    $value | ConvertTo-Json -Depth 8 -Compress
}

function Get-MyhomoProcesses {
    return @(Get-Process -Name myhomo -ErrorAction SilentlyContinue)
}

function Remove-MyhomoDirectory([string]$Target) {
    if (-not (Test-Path -LiteralPath $Target -PathType Container)) { return }
    $files = @(Get-ChildItem -LiteralPath $Target -Recurse -Force -File -ErrorAction SilentlyContinue)
    foreach ($file in $files) {
        Remove-Item -LiteralPath $file.FullName -Force -ErrorAction Stop
    }
    $dirs = @(Get-ChildItem -LiteralPath $Target -Recurse -Force -Directory -ErrorAction SilentlyContinue |
        Sort-Object { $_.FullName.Length } -Descending)
    foreach ($dir in $dirs) {
        if (-not (Get-ChildItem -LiteralPath $dir.FullName -Force -ErrorAction SilentlyContinue)) {
            Remove-Item -LiteralPath $dir.FullName -Force -ErrorAction Stop
        }
    }
    if (-not (Get-ChildItem -LiteralPath $Target -Force -ErrorAction SilentlyContinue)) {
        Remove-Item -LiteralPath $Target -Force -ErrorAction Stop
    }
}

switch ($Action) {
    'status' {
        $settingsPath = Join-Path $myhomoData 'settings.json'
        $settings = $null
        $valid = $false
        if (Test-Path -LiteralPath $settingsPath -PathType Leaf) {
            try {
                $settings = Get-Content -LiteralPath $settingsPath -Raw | ConvertFrom-Json
                $valid = $true
            } catch {}
        }
        $processes = @(Get-MyhomoProcesses | ForEach-Object {
            $proc = $_
            $path = ''
            try { $path = $proc.Path } catch {}
            [ordered]@{ pid = $proc.Id; path = $path; responding = $proc.Responding }
        })
        Write-Result ([ordered]@{
            appdata = $myhomoData
            settingsPath = $settingsPath
            settingsExists = (Test-Path -LiteralPath $settingsPath -PathType Leaf)
            settingsValid = $valid
            settings = $settings
            processes = $processes
        })
    }
    'prepare' {
        if (-not $SeedFile) { throw 'SeedFile required' }
        if (-not (Test-Path -LiteralPath $SeedFile -PathType Leaf)) { throw "Seed file missing: $SeedFile" }
        $running = @(Get-MyhomoProcesses)
        if ($running.Count -gt 0) {
            throw "myhomo is already running in the Sandbox (PID $(($running | ForEach-Object { $_.Id }) -join ', ')); Windows Sandbox shares %APPDATA%\myhomo, stop that instance before launch."
        }
        if (Test-Path -LiteralPath $myhomoData) {
            Remove-MyhomoDirectory $myhomoData
        }
        New-Item -ItemType Directory -Force -Path $myhomoData | Out-Null
        Copy-Item -LiteralPath $SeedFile -Destination (Join-Path $myhomoData 'settings.json') -Force
        $stagedDlls = @()
        if ($DllDir) {
            if (-not (Test-Path -LiteralPath $DllDir -PathType Container)) { throw "DllDir missing: $DllDir" }
            $binDir = Join-Path $myhomoData 'bin'
            New-Item -ItemType Directory -Force -Path $binDir | Out-Null
            foreach ($dll in Get-ChildItem -LiteralPath $DllDir -Filter '*.dll' -File) {
                Copy-Item -LiteralPath $dll.FullName -Destination (Join-Path $binDir $dll.Name) -Force
                $stagedDlls += $dll.Name
            }
            if ($stagedDlls.Count -eq 0) { throw "DllDir contains no DLLs: $DllDir" }
        }
        Write-Result ([ordered]@{
            appdata = $myhomoData
            settings = (Join-Path $myhomoData 'settings.json')
            removedExisting = $true
            stagedDlls = $stagedDlls
            binDir = (Join-Path $myhomoData 'bin')
        })
    }
    'capture' {
        if (-not $Source) { throw 'Source required' }
        if (-not $OutDir) { throw 'OutDir required' }
        $src = Join-Path $myhomoData $Source
        if (-not (Test-Path -LiteralPath $src)) { throw "Guest file not found: $src" }
        $dest = Join-Path $OutDir $Source
        $destParent = Split-Path -Parent $dest
        if ($destParent) { New-Item -ItemType Directory -Force -Path $destParent | Out-Null }
        if (Test-Path -LiteralPath $src -PathType Container) {
            if (-not (Test-Path -LiteralPath $dest)) { New-Item -ItemType Directory -Force -Path $dest | Out-Null }
            Copy-Item -Path (Join-Path $src '*') -Destination $dest -Recurse -Force
        } else {
            Copy-Item -LiteralPath $src -Destination $dest -Force
        }
        Write-Result ([ordered]@{ source = $src; dest = $dest })
    }
    'cleanup' {
        $removed = $false
        $skippedReason = $null
        $remaining = @(Get-MyhomoProcesses | ForEach-Object { $_.Id })
        if ($remaining.Count -gt 0) {
            $skippedReason = "myhomo processes still running: $($remaining -join ', ')"
        } else {
            if (Test-Path -LiteralPath $myhomoData) {
                Remove-MyhomoDirectory $myhomoData
                $removed = -not (Test-Path -LiteralPath $myhomoData)
            }
        }
        Write-Result ([ordered]@{
            appdata = $myhomoData
            removed = $removed
            skippedReason = $skippedReason
            remainingMyhomoPids = $remaining
        })
    }
    'stop' {
        if ($ProcessId -le 0) { throw 'ProcessId required' }
        $stopMethod = 'already-exited'
        $childrenBefore = @()
        $proc = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
        if ($proc) {
            $childrenBefore = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$ProcessId" -ErrorAction SilentlyContinue)
            $closed = $false
            try { $closed = $proc.CloseMainWindow() } catch { $closed = $false }
            if ($closed) {
                $deadline = (Get-Date).AddSeconds(6)
                while ((Get-Date) -lt $deadline) {
                    if (-not (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)) { break }
                    Start-Sleep -Milliseconds 150
                }
            }
            if (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue) {
                Stop-Process -Id $ProcessId -Force -ErrorAction Stop
                $stopMethod = 'force-killed-app-by-pid'
                Start-Sleep -Milliseconds 300
            } elseif ($closed) {
                $stopMethod = 'graceful-close-main-window'
            }
        }
        $killedChildren = @()
        $childWarnings = @()
        foreach ($child in $childrenBefore) {
            $childPid = [int]$child.ProcessId
            $now = Get-Process -Id $childPid -ErrorAction SilentlyContinue
            if ($now) {
                if ([string]$child.Name -like 'concord*') {
                    try {
                        Stop-Process -Id $childPid -Force -ErrorAction Stop
                        $killedChildren += $childPid
                    } catch {
                        $childWarnings += "Failed to stop leftover kernel child PID $($childPid): $($_.Exception.Message)"
                    }
                } else {
                    $childWarnings += "Unknown child of this instance still running, left alone: $($child.Name) PID $childPid"
                }
            }
        }
        $remaining = @(Get-MyhomoProcesses | ForEach-Object { $_.Id })
        Write-Result ([ordered]@{
            stopMethod = $stopMethod
            killedLeftoverChildren = $killedChildren
            childWarnings = $childWarnings
            remainingMyhomoPids = $remaining
        })
    }
}
