param(
    [Parameter(Mandatory)]
    [ValidateSet('status', 'prepare', 'capture', 'cleanup', 'stop', 'fixture', 'fixture-serve', 'fixture-stop')]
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

function Get-FixturePidFile {
    return (Join-Path (Get-Location).Path 'fixture.pid.json')
}

function Stop-FixtureServer {
    $pidFile = Get-FixturePidFile
    $stopped = $false
    if (Test-Path -LiteralPath $pidFile -PathType Leaf) {
        try {
            $info = Get-Content -LiteralPath $pidFile -Raw | ConvertFrom-Json
            $srvPid = [int]$info.pid
            $proc = Get-Process -Id $srvPid -ErrorAction SilentlyContinue
            if ($proc -and $proc.ProcessName -like 'powershell*') {
                Stop-Process -Id $srvPid -Force -ErrorAction Stop
                $stopped = $true
            }
        } catch {}
        Remove-Item -LiteralPath $pidFile -Force -ErrorAction SilentlyContinue
    }
    return $stopped
}

function Test-FixtureListening([int]$TestPort) {
    $client = New-Object Net.Sockets.TcpClient
    try {
        $task = $client.ConnectAsync([Net.IPAddress]::Loopback, $TestPort)
        if (-not $task.Wait(800)) { return $false }
        return $client.Connected
    } catch {
        return $false
    } finally {
        $client.Close()
    }
}

function Invoke-FixtureSelfCheck([int]$CheckPort, [string]$FileName) {
    $request = [Net.HttpWebRequest]::Create("http://127.0.0.1:$CheckPort/$FileName")
    $request.Timeout = 5000
    $response = $request.GetResponse()
    try {
        $stream = $response.GetResponseStream()
        $memory = New-Object IO.MemoryStream
        $stream.CopyTo($memory)
        $bytes = $memory.ToArray()
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $hex = ([BitConverter]::ToString($sha.ComputeHash($bytes))).Replace('-', '').ToLowerInvariant()
        } finally {
            $sha.Dispose()
        }
        return @{ status = [int]$response.StatusCode; bytes = $bytes.Length; sha256 = $hex }
    } finally {
        $response.Close()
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
    'fixture-stop' {
        $stoppedFixture = Stop-FixtureServer
        Write-Result ([ordered]@{ stopped = $stoppedFixture })
    }
    'fixture' {
        if (-not $FixtureFile) { throw 'FixtureFile required' }
        if (-not $ServeDir) { throw 'ServeDir required' }
        $serveFull = [IO.Path]::GetFullPath((Join-Path (Get-Location).Path $ServeDir))
        $fixturePath = Join-Path $serveFull $FixtureFile
        if (-not (Test-Path -LiteralPath $fixturePath -PathType Leaf)) { throw "Fixture file missing in guest: $fixturePath" }
        $pidFile = Get-FixturePidFile
        $existingPid = 0
        if (Test-Path -LiteralPath $pidFile -PathType Leaf) {
            try {
                $existingPid = [int]((Get-Content -LiteralPath $pidFile -Raw | ConvertFrom-Json).pid)
            } catch { $existingPid = 0 }
        }
        if ($existingPid -gt 0 -and (Get-Process -Id $existingPid -ErrorAction SilentlyContinue) -and (Test-FixtureListening $Port)) {
            $check = Invoke-FixtureSelfCheck $Port $FixtureFile
            Write-Result ([ordered]@{ pid = $existingPid; port = $Port; file = $FixtureFile; url = "http://127.0.0.1:$Port/$FixtureFile"; bytes = $check.bytes; sha256 = $check.sha256; reused = $true })
        } else {
            Stop-FixtureServer | Out-Null
            $commandLine = 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $PSCommandPath + '" -Action fixture-serve -ServeDir "' + $serveFull + '" -Port ' + $Port
            $created = Invoke-CimMethod -ClassName Win32_Process -MethodName Create -Arguments @{ CommandLine = $commandLine; CurrentDirectory = (Get-Location).Path }
            if ([int]$created.ReturnValue -ne 0) { throw "Failed to start fixture server (Win32_Process.Create return $($created.ReturnValue))" }
            $srvPid = [int]$created.ProcessId
            [ordered]@{ pid = $srvPid; port = $Port; file = $FixtureFile; serveDir = $serveFull; startedAt = (Get-Date).ToString('o') } |
                ConvertTo-Json | Set-Content -LiteralPath $pidFile -Encoding utf8
            $deadline = (Get-Date).AddSeconds(10)
            $listening = $false
            while ((Get-Date) -lt $deadline) {
                if (Test-FixtureListening $Port) { $listening = $true; break }
                if (-not (Get-Process -Id $srvPid -ErrorAction SilentlyContinue)) { break }
                Start-Sleep -Milliseconds 200
            }
            if (-not $listening) { throw "Fixture server PID $srvPid did not listen on 127.0.0.1:$Port" }
            $check = Invoke-FixtureSelfCheck $Port $FixtureFile
            Write-Result ([ordered]@{ pid = $srvPid; port = $Port; file = $FixtureFile; url = "http://127.0.0.1:$Port/$FixtureFile"; bytes = $check.bytes; sha256 = $check.sha256; reused = $false })
        }
    }
    'fixture-serve' {
        if (-not $ServeDir) { throw 'ServeDir required' }
        $serveFull = [IO.Path]::GetFullPath($ServeDir)
        $listener = New-Object Net.Sockets.TcpListener([Net.IPAddress]::Loopback, $Port)
        $listener.Start()
        while ($true) {
            $client = $listener.AcceptTcpClient()
            try {
                $stream = $client.GetStream()
                $requestBytes = New-Object Collections.Generic.List[byte]
                $buffer = New-Object byte[] 4096
                while ($true) {
                    $read = $stream.Read($buffer, 0, $buffer.Length)
                    if ($read -le 0) { break }
                    for ($i = 0; $i -lt $read; $i++) { $requestBytes.Add($buffer[$i]) }
                    $textSoFar = [Text.Encoding]::ASCII.GetString($requestBytes.ToArray())
                    if ($textSoFar.Contains("`r`n`r`n")) { break }
                    if ($requestBytes.Count -gt 65536) { break }
                }
                $requestText = [Text.Encoding]::ASCII.GetString($requestBytes.ToArray())
                $requestLine = ($requestText -split "`r`n")[0]
                $parts = $requestLine -split ' '
                $rawPath = if ($parts.Count -ge 2) { $parts[1] } else { '/' }
                $name = [Uri]::UnescapeDataString(($rawPath -split '\?')[0].TrimStart('/'))
                $leaf = Split-Path -Leaf $name
                $filePath = Join-Path $serveFull $leaf
                if ($leaf -eq $name -and (Test-Path -LiteralPath $filePath -PathType Leaf)) {
                    $body = [IO.File]::ReadAllBytes($filePath)
                    $header = "HTTP/1.1 200 OK`r`nContent-Type: application/yaml; charset=utf-8`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n"
                    $headerBytes = [Text.Encoding]::ASCII.GetBytes($header)
                    $stream.Write($headerBytes, 0, $headerBytes.Length)
                    $stream.Write($body, 0, $body.Length)
                } else {
                    $body = [Text.Encoding]::ASCII.GetBytes('not found')
                    $header = "HTTP/1.1 404 Not Found`r`nContent-Length: $($body.Length)`r`nConnection: close`r`n`r`n"
                    $headerBytes = [Text.Encoding]::ASCII.GetBytes($header)
                    $stream.Write($headerBytes, 0, $headerBytes.Length)
                    $stream.Write($body, 0, $body.Length)
                }
                $stream.Flush()
            } catch {
            } finally {
                $client.Close()
            }
        }
    }
    'cleanup' {
        Stop-FixtureServer | Out-Null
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
        Stop-FixtureServer | Out-Null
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
