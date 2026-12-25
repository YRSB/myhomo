#requires -Version 7.0
<#
.SYNOPSIS
  Launch, diagnose, and clean up an isolated myhomo desktop instance for
  verification runs.

.DESCRIPTION
  One run directory holds:
    run.json          run metadata (PID, binary hash, paths, workflow id)
    pid.txt           the exact PID to pass to `winapp ui -a`
    appdata\myhomo\   the instance's %APPDATA%\myhomo (deleted by `stop`)
    artifacts\        proof artifacts (never deleted by `stop`)

  All state written by the app stays under <runDir>\appdata because the child
  process gets APPDATA=<runDir>\appdata. The script never touches the user's
  real %APPDATA%\myhomo.

.EXAMPLE
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 launch
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 doctor -RunDir <runDir>
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 stop -RunDir <runDir>
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('launch', 'doctor', 'stop')]
    [string]$Command,
    [string]$RunDir,
    [string]$Exe,
    [switch]$SkipBuild,
    [switch]$SeedTun
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$ToolVersion = 1
$RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..\..'))
$DefaultExe = Join-Path $RepoRoot 'target\debug\myhomo.exe'

function Fail([string]$Message) {
    Write-Error $Message -ErrorAction Continue
    exit 1
}

function Get-RunMeta([string]$Dir) {
    $metaPath = Join-Path $Dir 'run.json'
    if (-not (Test-Path -LiteralPath $metaPath)) {
        Fail "缺少运行元数据：$metaPath。先用 launch 启动实例。"
    }
    $meta = Get-Content -LiteralPath $metaPath -Raw | ConvertFrom-Json
    if ($meta.tool -ne 'myhomo-verify' -or [int]$meta.version -ne $ToolVersion) {
        Fail "不是本技能创建的运行目录：$metaPath"
    }
    $fullDir = [IO.Path]::GetFullPath($Dir)
    if (-not $meta.runDir -or ([IO.Path]::GetFullPath([string]$meta.runDir)) -ne $fullDir) {
        Fail "运行元数据与目录不匹配：$metaPath"
    }
    return $meta
}

function Get-ExitedChildren([int]$ParentPid) {
    try {
        return @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$ParentPid" -ErrorAction SilentlyContinue)
    } catch {
        return @()
    }
}

function Invoke-Launch {
    $customExe = [bool]$Exe
    if (-not $Exe) { $Exe = $DefaultExe }
    $exeFull = [IO.Path]::GetFullPath($Exe)
    if ($SkipBuild -and -not (Test-Path -LiteralPath $exeFull -PathType Leaf)) {
        Fail "找不到可执行文件：$exeFull（-SkipBuild 禁止自动构建）。"
    }

    if (-not $SkipBuild -and -not $customExe) {
        Write-Host "Building myhomo... ($RepoRoot)"
        Push-Location $RepoRoot
        try {
            & cargo build --locked --bin myhomo
            if ($LASTEXITCODE -ne 0) { Fail 'cargo build 失败。' }
        } finally {
            Pop-Location
        }
    }
    if (-not (Test-Path -LiteralPath $exeFull -PathType Leaf)) {
        Fail "找不到可执行文件：$exeFull。"
    }

    if (-not $RunDir) {
        $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
        $RunDir = Join-Path $RepoRoot "target\verify-runs\$stamp"
        $n = 2
        while (Test-Path -LiteralPath $RunDir) {
            $RunDir = Join-Path $RepoRoot "target\verify-runs\$stamp-$n"
            $n++
        }
    }
    $runFull = [IO.Path]::GetFullPath($RunDir)
    if (Test-Path -LiteralPath $runFull) {
        $existing = @(Get-ChildItem -LiteralPath $runFull -Force)
        if ($existing.Count -gt 0) { Fail "运行目录已存在且非空：$runFull" }
    }
    $appdata = Join-Path $runFull 'appdata'
    $dataDir = Join-Path $appdata 'myhomo'
    $artifacts = Join-Path $runFull 'artifacts'
    New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
    New-Item -ItemType Directory -Force -Path $artifacts | Out-Null

    $settings = @'
{
  "auto_start": false,
  "check_updates_on_startup": false,
  "auto_launch": false,
  "silent_launch": false,
  "hotkeys_enabled": false,
  "system_proxy": false,
  "tun": false,
  "close_to_tray": false,
  "follow_system": false,
  "dark": false,
  "pure_black": false,
  "theme": 0,
  "rail_expanded": false,
  "mixed_port": 38910,
  "controller_port": 38911,
  "secret": "verify-secret",
  "selected_profile": null
}
'@
    if ($SeedTun) {
        $seed = $settings | ConvertFrom-Json
        $seed.tun = $true
        $settings = $seed | ConvertTo-Json -Depth 4
    }
    $settingsPath = Join-Path $dataDir 'settings.json'
    Set-Content -LiteralPath $settingsPath -Value $settings -Encoding utf8

    $sha = (Get-FileHash -LiteralPath $exeFull -Algorithm SHA256).Hash
    $gitHead = ''
    Push-Location $RepoRoot
    try {
        $gitHead = (& git rev-parse HEAD 2>$null | Out-String).Trim()
    } catch {
        $gitHead = ''
    } finally {
        Pop-Location
    }

    $meta = [ordered]@{
        tool          = 'myhomo-verify'
        version       = $ToolVersion
        runDir        = $runFull
        appdata       = $appdata
        settings      = $settingsPath
        artifacts     = $artifacts
        exe           = $exeFull
        exeSha256     = $sha
        gitHead       = $gitHead
        startedAt     = (Get-Date).ToString('o')
        pid           = 0
        workflowId    = ''
        windowTitle   = ''
        childWarnings = @()
    }

    $oldAppData = $env:APPDATA
    try {
        $env:APPDATA = $appdata
        $p = Start-Process -FilePath $exeFull -PassThru -WorkingDirectory $RepoRoot
    } finally {
        if ($null -eq $oldAppData) {
            Remove-Item Env:APPDATA -ErrorAction SilentlyContinue
        } else {
            $env:APPDATA = $oldAppData
        }
    }
    $meta.pid = $p.Id
    $meta.workflowId = "verify-myhomo-$($p.Id)"

    $deadline = (Get-Date).AddSeconds(20)
    $windowTitle = ''
    while ((Get-Date) -lt $deadline) {
        $live = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
        if (-not $live) {
            Fail "myhomo 启动后立即退出（PID $($p.Id)）。检查 APPDATA=$appdata 下的 settings.json。"
        }
        $live.Refresh()
        if ($live.MainWindowHandle -ne 0 -and $live.MainWindowTitle -eq 'myhomo') {
            $windowTitle = $live.MainWindowTitle
            break
        }
        Start-Sleep -Milliseconds 250
    }
    if (-not $windowTitle) {
        try { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue } catch {}
        Fail "myhomo 在 20 秒内没有出现标题为 myhomo 的窗口（PID $($p.Id)）。"
    }
    $meta.windowTitle = $windowTitle
    $meta | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run.json') -Encoding utf8
    Set-Content -LiteralPath (Join-Path $runFull 'pid.txt') -Value "$($p.Id)" -Encoding ascii

    Write-Host "RUN_DIR=$runFull"
    Write-Host "PID=$($p.Id)"
    Write-Host "APPDATA=$appdata"
    Write-Host "ARTIFACTS=$artifacts"
    exit 0
}

function Invoke-Doctor {
    if (-not $RunDir) { Fail 'doctor 需要 -RunDir <runDir>。' }
    $meta = Get-RunMeta $RunDir
    $runFull = [string]$meta.runDir
    $failures = @()
    $warnings = @()

    if (-not (Test-Path -LiteralPath ([string]$meta.appdata) -PathType Container)) {
        $failures += "隔离数据目录不存在：$($meta.appdata)"
    }
    if (-not (Test-Path -LiteralPath ([string]$meta.settings) -PathType Leaf)) {
        $failures += "设置文件不存在：$($meta.settings)"
    } else {
        try {
            $s = Get-Content -LiteralPath ([string]$meta.settings) -Raw | ConvertFrom-Json
            foreach ($mustBeFalse in @('auto_launch', 'hotkeys_enabled', 'system_proxy', 'tun', 'close_to_tray')) {
                if ($null -ne $s.$mustBeFalse -and [bool]$s.$mustBeFalse) {
                    $warnings += "settings.$mustBeFalse 已变为 true（运行期间被修改过，属预期仅当该 journey 针对此设置）。"
                }
            }
        } catch {
            $failures += "settings.json 无法解析：$($_.Exception.Message)"
        }
    }

    $proc = Get-Process -Id ([int]$meta.pid) -ErrorAction SilentlyContinue
    if (-not $proc) {
        $failures += "记录的进程已退出：PID $($meta.pid)"
    } else {
        $proc.Refresh()
        $actualPath = ''
        try { $actualPath = [IO.Path]::GetFullPath($proc.Path) } catch {}
        if ($actualPath -and ($actualPath -ne [IO.Path]::GetFullPath([string]$meta.exe))) {
            $failures += "PID $($meta.pid) 的可执行文件不是本会话启动的：$actualPath"
        }
        if ($proc.MainWindowHandle -eq 0 -or $proc.MainWindowTitle -ne 'myhomo') {
            $failures += "PID $($meta.pid) 没有标题为 myhomo 的主窗口。"
        }
        if (-not $proc.Responding) {
            $failures += "PID $($meta.pid) 无响应。"
        }
        $currentHash = (Get-FileHash -LiteralPath ([string]$meta.exe) -Algorithm SHA256).Hash
        if ($currentHash -ne [string]$meta.exeSha256) {
            $failures += "可执行文件在启动后已变化（hash 不匹配）。重新 launch。"
        }
        try {
            $status = & winapp ui status -a "$($meta.pid)" 2>&1 | Out-String
            if ($LASTEXITCODE -ne 0) {
                $failures += "winapp ui status 失败：$($status.Trim())"
            }
        } catch {
            $failures += "无法运行 winapp ui：$($_.Exception.Message)"
        }

        $children = Get-ExitedChildren ([int]$meta.pid)
        foreach ($child in $children) {
            if ([string]$child.Name -like 'concord*') {
                $warnings += "本实例仍有子进程 $($child.Name)（PID $($child.ProcessId)）；仅当刚启动过内核时属预期。"
            }
        }
    }

    foreach ($w in $warnings) { Write-Host "WARN: $w" }
    if ($failures.Count -gt 0) {
        foreach ($f in $failures) { Write-Host "FAIL: $f" }
        exit 1
    }
    Write-Host "DOCTOR OK: myhomo PID=$($meta.pid) run=$runFull"
    Write-Host "APP=$($meta.exe) ($($meta.exeSha256.Substring(0,12)))"
    Write-Host "APPDATA=$($meta.appdata) (isolated)"
    exit 0
}

function Invoke-Stop {
    if (-not $RunDir) { Fail 'stop 需要 -RunDir <runDir>。' }
    $meta = Get-RunMeta $RunDir
    $runFull = [string]$meta.runDir
    $pidToStop = [int]$meta.pid
    $stopMethod = 'already-exited'

    $childrenBefore = @()
    $proc = Get-Process -Id $pidToStop -ErrorAction SilentlyContinue
    if ($proc) {
        $childrenBefore = Get-ExitedChildren $pidToStop
        $closed = $false
        try { $closed = $proc.CloseMainWindow() } catch { $closed = $false }
        if ($closed) {
            $deadline = (Get-Date).AddSeconds(6)
            while ((Get-Date) -lt $deadline) {
                if (-not (Get-Process -Id $pidToStop -ErrorAction SilentlyContinue)) { break }
                Start-Sleep -Milliseconds 150
            }
        }
        if (Get-Process -Id $pidToStop -ErrorAction SilentlyContinue) {
            try {
                Stop-Process -Id $pidToStop -Force -ErrorAction Stop
                $stopMethod = 'force-killed-app-by-pid'
            } catch {
                Fail "无法结束 PID $pidToStop：$($_.Exception.Message)"
            }
            Start-Sleep -Milliseconds 300
        } else {
            $stopMethod = 'graceful-close-main-window'
        }
    }

    $leftoverChildren = @()
    foreach ($child in $childrenBefore) {
        $childPid = [int]$child.ProcessId
        $now = Get-Process -Id $childPid -ErrorAction SilentlyContinue
        if ($now) {
            if ([string]$child.Name -like 'concord*') {
                try {
                    Stop-Process -Id $childPid -Force -ErrorAction Stop
                    $leftoverChildren += $childPid
                } catch {
                    Write-Warning "无法结束本实例的内核子进程 PID $childPid：$($_.Exception.Message)"
                }
            } else {
                Write-Warning "本实例的未知子进程仍在运行，未自动结束：$($child.Name) PID $childPid"
            }
        }
    }

    $appdata = [string]$meta.appdata
    $expectedPrefix = [IO.Path]::GetFullPath($runFull).TrimEnd('\') + '\'
    if (-not ([IO.Path]::GetFullPath($appdata)).StartsWith($expectedPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        Fail "拒绝清理不在运行目录内的路径：$appdata"
    }
    $cleanupErrors = @()
    if (Test-Path -LiteralPath $appdata -PathType Container) {
        $files = @(Get-ChildItem -LiteralPath $appdata -Recurse -Force -File -ErrorAction SilentlyContinue)
        foreach ($file in $files) {
            try {
                Remove-Item -LiteralPath $file.FullName -Force -ErrorAction Stop
            } catch {
                $cleanupErrors += "文件 $($file.FullName)：$($_.Exception.Message)"
            }
        }
        $dirs = @(Get-ChildItem -LiteralPath $appdata -Recurse -Force -Directory -ErrorAction SilentlyContinue |
            Sort-Object { $_.FullName.Length } -Descending)
        foreach ($dir in $dirs) {
            try {
                if (-not (Get-ChildItem -LiteralPath $dir.FullName -Force -ErrorAction SilentlyContinue)) {
                    Remove-Item -LiteralPath $dir.FullName -Force -ErrorAction Stop
                } else {
                    $cleanupErrors += "目录非空，保留：$($dir.FullName)"
                }
            } catch {
                $cleanupErrors += "目录 $($dir.FullName)：$($_.Exception.Message)"
            }
        }
        if (-not (Get-ChildItem -LiteralPath $appdata -Force -ErrorAction SilentlyContinue)) {
            try { Remove-Item -LiteralPath $appdata -Force -ErrorAction Stop } catch {
                $cleanupErrors += "目录 $appdata：$($_.Exception.Message)"
            }
        }
    }

    $meta | Add-Member -NotePropertyName stoppedAt -NotePropertyValue ((Get-Date).ToString('o')) -Force
    $meta | Add-Member -NotePropertyName stopMethod -NotePropertyValue $stopMethod -Force
    $meta | Add-Member -NotePropertyName killedLeftoverChildren -NotePropertyValue $leftoverChildren -Force
    $meta | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run.json') -Encoding utf8

    if ($cleanupErrors.Count -gt 0) {
        foreach ($e in $cleanupErrors) { Write-Host "CLEANUP: $e" }
        Write-Host "CLEANUP INCOMPLETE: scratch appdata remains under $appdata"
        exit 1
    }
    if (-not (Test-Path -LiteralPath ([string]$meta.artifacts) -PathType Container)) {
        Fail "清理后发现 artifacts 目录不存在：$($meta.artifacts)"
    }
    Write-Host "STOP OK: PID $pidToStop ($stopMethod); scratch appdata removed"
    Write-Host "EVIDENCE: $($meta.artifacts)"
    exit 0
}

switch ($Command) {
    'launch' { Invoke-Launch }
    'doctor' { Invoke-Doctor }
    'stop'   { Invoke-Stop }
}
