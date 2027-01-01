#requires -Version 7.0
<#
.SYNOPSIS
  Launch, capture, diagnose, and clean up a myhomo desktop instance in Windows
  Sandbox for verification runs.

.DESCRIPTION
  The host builds myhomo, stages a loose-layout package under
  target-aux\verify-sandbox\stage, and deploys it with `winapp run --on sandbox`.
  A host run directory holds:

    run.json      run metadata (guest PID, guest paths, host paths, workflow id)
    pid.txt       the guest PID to pass to `winapp ui --on sandbox -a`
    seed\myhomo\  the settings seed copied into guest %APPDATA%\myhomo
    artifacts\    host proof artifacts (never deleted by stop)

  The app runs in the shared Windows Sandbox using its guest
  %APPDATA%\myhomo. launch replaces that scratch state from the seed and
  refuses while another myhomo process is running in the Sandbox. stop never
  stops or restarts the Sandbox.

.EXAMPLE
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 launch
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 doctor -RunDir <runDir>
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 capture -RunDir <runDir> -File settings.json -Out settings-before.json
  pwsh -NoProfile -File .agents/skills/verify-myhomo/scripts/verify-myhomo.ps1 stop -RunDir <runDir>
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('launch', 'doctor', 'stop', 'capture', 'preflight', 'fixture', 'drive', 'seal')]
    [string]$Command,
    [string]$RunDir,
    [string]$Exe,
    [switch]$SkipBuild,
    [switch]$SeedTun,
    [string]$File = 'settings.json',
    [string]$Out,
    [string]$Selector,
    [string]$UiAction = 'auto',
    [string]$ExpectText,
    [int]$TimeoutMs = 5000,
    [switch]$ResolveOnly,
    [string]$FixtureFile,
    [int]$FixturePort = 38912,
    [string]$MsvcDir
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

$ToolVersion = 2
$PackageName = 'MyHomoVerify'
$RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..\..'))
$SkillRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$DefaultExe = Join-Path $RepoRoot 'target\debug\myhomo.exe'
$StageDir = Join-Path $RepoRoot 'target-aux\verify-sandbox\stage'
$GuestHelperSource = Join-Path $PSScriptRoot 'verify-myhomo-guest.ps1'
$FixturesSource = Join-Path $SkillRoot 'fixtures'

function Fail([string]$Message) {
    Write-Error $Message -ErrorAction Continue
    exit 1
}

function Get-OptionalProperty($Object, [string]$Name) {
    if ($null -eq $Object) { return $null }
    $prop = $Object.PSObject.Properties[$Name]
    if ($null -eq $prop) { return $null }
    return $prop.Value
}

function Add-LoopbackNoProxy {
    $parts = @()
    if ($env:NO_PROXY) { $parts += ($env:NO_PROXY -split ',') }
    foreach ($hostName in 'localhost', '127.0.0.1', '::1') {
        if ($parts -notcontains $hostName) { $parts += $hostName }
    }
    $env:NO_PROXY = (@($parts | Where-Object { $_ } | Select-Object -Unique) -join ',')
}

$MsvcRuntimeFiles = @('vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll', 'msvcp140_1.dll')

function Get-MsvcDir {
    if ($MsvcDir) { return [IO.Path]::GetFullPath($MsvcDir) }
    return (Join-Path $env:SystemRoot 'System32')
}

function Get-MissingMsvcFiles {
    $dir = Get-MsvcDir
    return @($MsvcRuntimeFiles | Where-Object { -not (Test-Path -LiteralPath (Join-Path $dir $_) -PathType Leaf) })
}

function Sync-MsvcRuntimeFiles([string]$DestDir) {
    $srcDir = Get-MsvcDir
    New-Item -ItemType Directory -Force -Path $DestDir | Out-Null
    foreach ($dllName in $MsvcRuntimeFiles) {
        $dllSrc = Join-Path $srcDir $dllName
        if (-not (Test-Path -LiteralPath $dllSrc -PathType Leaf)) {
            Fail "宿主 $srcDir 缺少 $dllName；Sandbox 镜像不带 MSVC 运行库，myhomo 与内嵌 concord 都需要它（目标目录 $DestDir）。"
        }
        Sync-File -Source $dllSrc -Dest (Join-Path $DestDir $dllName)
    }
}

function Invoke-Winapp([string[]]$Arguments) {
    $output = & winapp @Arguments
    if ($LASTEXITCODE -ne 0) {
        throw "winapp $($Arguments -join ' ') 失败（退出码 $LASTEXITCODE）。"
    }
    return (($output | Out-String).Trim())
}

function Invoke-WinappJson([string[]]$Arguments) {
    $text = Invoke-Winapp $Arguments
    try {
        return ($text | ConvertFrom-Json)
    } catch {
        throw "winapp 返回的 JSON 无法解析：$text"
    }
}

function Get-SandboxSnapshot {
    return Invoke-WinappJson @('target', 'snapshot', 'sandbox', '--json')
}

function Get-SandboxSnapshotRaw {
    $text = (& winapp target snapshot sandbox --json 2>$null | Out-String).Trim()
    if ($LASTEXITCODE -eq 0 -and $text) {
        try { return @{ ok = $true; snapshot = ($text | ConvertFrom-Json); errorCode = ''; errorText = '' } } catch {}
    }
    $code = ''
    try {
        $parsed = $text | ConvertFrom-Json
        $err = Get-OptionalProperty $parsed 'error'
        if ($err) { $code = [string](Get-OptionalProperty $err 'code') }
    } catch {}
    return @{ ok = $false; snapshot = $null; errorCode = $code; errorText = $text }
}

function Invoke-Preflight {
    Add-LoopbackNoProxy
    $missing = @(Get-MissingMsvcFiles)
    if ($missing.Count -gt 0) {
        Write-Host "FAIL: 宿主 $(Get-MsvcDir) 缺少 MSVC 运行库：$($missing -join ', ')"
        exit 1
    }
    Write-Host "MSVC=ok dir=$(Get-MsvcDir) files=$($MsvcRuntimeFiles -join ',')"
    Write-Host "NO_PROXY=$env:NO_PROXY"

    $raw = Get-SandboxSnapshotRaw
    if (-not $raw.ok) {
        if ($raw.errorCode -eq 'sandbox_target_stale' -or $raw.errorText -match 'sandbox_target_stale') {
            Write-Host 'PREFLIGHT=sandbox-not-started'
            Write-Host 'HINT: Sandbox 尚未启动；launch 的 winapp run --on sandbox 会启动并连接它，不要把 snapshot 失败当作通道损坏，也不要自动启停 Sandbox。'
            exit 2
        }
        Write-Host "FAIL: winapp sandbox 通道不可用（errorCode=$($raw.errorCode)）。"
        Write-Host "DETAIL: $($raw.errorText)"
        Write-Host 'HINT: 本脚本启动时已合并 NO_PROXY=localhost,127.0.0.1,::1；仍失败先确认 HTTP_PROXY/HTTPS_PROXY 与 Sandbox 服务状态，不要重启主机或自动停掉 Sandbox。'
        exit 1
    }
    $snap = $raw.snapshot
    $desktop = Get-OptionalProperty $snap 'desktop'
    $inputReady = Get-OptionalProperty $desktop 'effectiveInputReady'
    $captureReady = Get-OptionalProperty $desktop 'effectiveCaptureReady'
    if ($snap.running -and $snap.attached) {
        Write-Host 'PREFLIGHT=sandbox-ready'
        Write-Host "RUNNING=$($snap.running) ATTACHED=$($snap.attached) INPUT_READY=$inputReady CAPTURE_READY=$captureReady"
        Write-Host "WORKROOT=$($snap.workRoot)"
        exit 0
    }
    Write-Host 'PREFLIGHT=sandbox-not-started'
    Write-Host "RUNNING=$($snap.running) ATTACHED=$($snap.attached)"
    Write-Host 'HINT: 通道正常但 Sandbox 未运行/未连接；用 launch 启动，不要直接调用裸 winapp target snapshot 判断状态。'
    exit 2
}

function Assert-SandboxAttached($Snapshot, [string]$Context) {
    if (-not $Snapshot.running -or -not $Snapshot.attached) {
        Fail "$Context 需要已连接的 Windows Sandbox（running=$($Snapshot.running), attached=$($Snapshot.attached)）。先 launch；不要自动启动、重启或停止 Sandbox。"
    }
    if (-not $Snapshot.workRoot) {
        Fail 'Sandbox 快照没有返回 workRoot。'
    }
}

function Get-RunMeta([string]$Dir) {
    $fullDir = [IO.Path]::GetFullPath($Dir).TrimEnd('\')
    $metaPath = Join-Path $fullDir 'run.json'
    if (-not (Test-Path -LiteralPath $metaPath)) {
        Fail "缺少运行元数据：$metaPath。先用 launch 启动实例。"
    }
    $meta = Get-Content -LiteralPath $metaPath -Raw | ConvertFrom-Json
    $metaVersion = Get-OptionalProperty $meta 'version'
    $metaTarget = Get-OptionalProperty $meta 'target'
    if ((Get-OptionalProperty $meta 'tool') -ne 'myhomo-verify' -or [int]$metaVersion -ne $ToolVersion -or [string]$metaTarget -ne 'sandbox') {
        Fail "不是当前 verify-myhomo 创建的沙盒运行目录：$metaPath"
    }
    $metaRunDir = [string](Get-OptionalProperty $meta 'runDir')
    if (-not $metaRunDir -or ([IO.Path]::GetFullPath($metaRunDir).TrimEnd('\') -ne $fullDir)) {
        Fail "运行元数据与目录不匹配：$metaPath"
    }
    $metaPid = [int](Get-OptionalProperty $meta 'pid')
    if ($metaPid -le 0) {
        Fail "运行元数据缺少有效 guest PID：$metaPath"
    }
    $pidFile = Join-Path $fullDir 'pid.txt'
    if (-not (Test-Path -LiteralPath $pidFile -PathType Leaf)) {
        Fail "缺少单一身份记录 pid.txt：$pidFile。不要再手工拼 guest PID，先用 launch 生成完整 run 目录。"
    }
    $pidText = (Get-Content -LiteralPath $pidFile -Raw).Trim()
    if ($pidText -ne [string]$metaPid) {
        Fail "guest 身份不一致：run.json pid=$metaPid，但 pid.txt 为 '$pidText'。以 run.json 为准并重新 launch，不要混用宿主 PID。"
    }
    if ([string](Get-OptionalProperty $meta 'workflowId') -ne "verify-myhomo-$metaPid") {
        Fail "guest 身份不一致：workflowId 应为 verify-myhomo-$metaPid。"
    }
    return $meta
}

function Invoke-GuestHelper([string]$GuestRunDir, [string]$RunId, [string[]]$HelperArgs) {
    Invoke-Winapp @(
        'target', 'push', 'sandbox', $GuestHelperSource,
        "verify-myhomo/$RunId/verify-myhomo-guest.ps1", '--json'
    ) | Out-Null
    $winappArgs = @(
        'target', 'exec', 'sandbox', '--cwd', $GuestRunDir, '--',
        'powershell.exe', '-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
        '-File', '.\verify-myhomo-guest.ps1'
    ) + $HelperArgs
    $text = Invoke-Winapp $winappArgs
    try {
        return ($text | ConvertFrom-Json)
    } catch {
        throw "guest helper 返回的 JSON 无法解析：$text"
    }
}

function Get-GuestUiStatus([int]$GuestPid) {
    $json = & winapp ui status --on sandbox -a "$GuestPid" --json 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    try {
        return (($json | Out-String) | ConvertFrom-Json)
    } catch {
        return $null
    }
}

function Sync-File([string]$Source, [string]$Dest) {
    if (Test-Path -LiteralPath $Dest -PathType Leaf) {
        $srcHash = (Get-FileHash -LiteralPath $Source -Algorithm SHA256).Hash
        $dstHash = (Get-FileHash -LiteralPath $Dest -Algorithm SHA256).Hash
        if ($srcHash -eq $dstHash) { return }
    }
    Copy-Item -LiteralPath $Source -Destination $Dest -Force
}

function Assert-SafeRelativePath([string]$Value, [string]$Name) {
    if ([string]::IsNullOrWhiteSpace($Value)) { Fail "$Name 不能为空。" }
    if ([IO.Path]::IsPathRooted($Value) -or $Value.Contains(':')) {
        Fail "$Name 必须是相对路径：$Value"
    }
    $segments = @($Value -split '[\\/]')
    if ($segments -contains '..') { Fail "$Name 不允许包含 ..：$Value" }
    if (-not ($segments | Where-Object { $_ -and $_ -ne '.' })) { Fail "$Name 路径为空。" }
}

function Invoke-Launch {
    $customExe = [bool]$Exe
    if (-not $Exe) { $Exe = $DefaultExe }
    $exeFull = [IO.Path]::GetFullPath($Exe)
    if ($SkipBuild -and -not (Test-Path -LiteralPath $exeFull -PathType Leaf)) {
        Fail "找不到可执行文件：$exeFull（-SkipBuild 禁止自动构建）。"
    }

    if (-not $SkipBuild -and -not $customExe) {
        Write-Host "Building myhomo on the host... ($RepoRoot)"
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
        $RunDir = Join-Path $RepoRoot "target-aux\verify-runs\$stamp"
        $n = 2
        while (Test-Path -LiteralPath $RunDir) {
            $RunDir = Join-Path $RepoRoot "target-aux\verify-runs\$stamp-$n"
            $n++
        }
    }
    $runFull = [IO.Path]::GetFullPath($RunDir).TrimEnd('\')
    if (Test-Path -LiteralPath $runFull) {
        $existing = @(Get-ChildItem -LiteralPath $runFull -Force)
        if ($existing.Count -gt 0) { Fail "运行目录已存在且非空：$runFull" }
    }
    $runId = Split-Path -Leaf $runFull
    $seedDir = Join-Path $runFull 'seed\myhomo'
    $artifacts = Join-Path $runFull 'artifacts'
    New-Item -ItemType Directory -Force -Path $seedDir | Out-Null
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
  "selected_profile": null,
  "geo_data": {
    "auto_update": false
  }
}
'@
    if ($SeedTun) {
        $seed = $settings | ConvertFrom-Json
        $seed.tun = $true
        $settings = $seed | ConvertTo-Json -Depth 4
    }
    $seedPath = Join-Path $seedDir 'settings.json'
    Set-Content -LiteralPath $seedPath -Value $settings -Encoding utf8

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

    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    Sync-File -Source $exeFull -Dest (Join-Path $StageDir 'myhomo.exe')
    Sync-MsvcRuntimeFiles $StageDir
    $stageBin = Join-Path $StageDir 'bin'
    if (Test-Path -LiteralPath $stageBin -PathType Container) {
        Sync-MsvcRuntimeFiles $stageBin
    }
    if (-not (Test-Path -LiteralPath (Join-Path $StageDir 'Package.appxmanifest') -PathType Leaf)) {
        Push-Location $StageDir
        try {
            Invoke-Winapp @(
                'manifest', 'generate', '.',
                '--package-name', $PackageName,
                '--publisher-name', "CN=$PackageName",
                '--entrypoint', 'myhomo.exe',
                '--template', 'packaged',
                '--description', 'myhomo sandbox verification',
                '--if-exists', 'overwrite'
            ) | Out-Null
        } finally {
            Pop-Location
        }
    }

    Invoke-WinappJson @('run', $StageDir, '--on', 'sandbox', '--no-launch', '--json') | Out-Null
    $snapshot = Get-SandboxSnapshot
    Assert-SandboxAttached $snapshot 'launch'
    $workRoot = [string]$snapshot.workRoot
    $guestRunDir = Join-Path $workRoot "verify-myhomo\$runId"
    $guestFixtures = Join-Path $guestRunDir 'fixtures'

    Invoke-Winapp @('target', 'push', 'sandbox', $FixturesSource, "verify-myhomo/$runId/fixtures", '--json') | Out-Null
    Invoke-Winapp @('target', 'push', 'sandbox', $seedDir, "verify-myhomo/$runId/seed/myhomo", '--json') | Out-Null
    foreach ($dllName in $MsvcRuntimeFiles) {
        Invoke-Winapp @('target', 'push', 'sandbox', (Join-Path $StageDir $dllName), "verify-myhomo/$runId/dll/$dllName", '--json') | Out-Null
    }
    $prep = Invoke-GuestHelper $guestRunDir $runId @(
        '-Action', 'prepare', '-SeedFile', '.\seed\myhomo\settings.json', '-DllDir', '.\dll'
    )

    $startedAt = (Get-Date).ToString('o')
    $runResult = Invoke-WinappJson @('run', $StageDir, '--on', 'sandbox', '--detach', '--json')
    $appPid = [int](Get-OptionalProperty $runResult 'ProcessId')
    if ($appPid -le 0) { Fail 'winapp run 没有返回 guest PID。' }
    $uiTargetArgs = [string](Get-OptionalProperty $runResult 'UiTargetArgs')

    $deadline = (Get-Date).AddSeconds(20)
    $windowTitle = ''
    while ((Get-Date) -lt $deadline) {
        $st = Get-GuestUiStatus $appPid
        if ($st -and [int](Get-OptionalProperty $st 'hwnd') -ne 0 -and [string](Get-OptionalProperty $st 'windowTitle') -eq 'myhomo') {
            $windowTitle = 'myhomo'
            break
        }
        Start-Sleep -Milliseconds 250
    }
    if (-not $windowTitle) {
        try {
            & winapp target exec sandbox -- taskkill.exe /PID "$appPid" /T /F 2>$null | Out-Null
        } catch {}
        Fail "myhomo 在 20 秒内没有在沙盒中出现标题为 myhomo 的主窗口（guest PID $appPid）。"
    }

    $aumid = [string](Get-OptionalProperty $runResult 'AUMID')
    $meta = [ordered]@{
        tool          = 'myhomo-verify'
        version       = $ToolVersion
        target        = 'sandbox'
        runDir        = $runFull
        seedDir       = $seedDir
        artifacts     = $artifacts
        exe           = $exeFull
        exeSha256     = $sha
        gitHead       = $gitHead
        startedAt     = $startedAt
        pid           = $appPid
        workflowId    = "verify-myhomo-$appPid"
        windowTitle   = $windowTitle
        uiTargetArgs  = $uiTargetArgs
        aumid         = $aumid
        stageDir      = $StageDir
        guestWorkRoot = $workRoot
        guestRunDir   = $guestRunDir
        guestFixtures = $guestFixtures
        guestAppdata  = [string]$prep.appdata
        guestSettings = [string]$prep.settings
        seedMixedPort = 38910
        seedControllerPort = 38911
        seedSecret = 'verify-secret'
        childWarnings = @()
    }
    $meta | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run.json') -Encoding utf8
    Set-Content -LiteralPath (Join-Path $runFull 'pid.txt') -Value "$appPid" -Encoding ascii

    Write-Host "RUN_DIR=$runFull"
    Write-Host "PID=$appPid"
    Write-Host "WORKFLOW_ID=verify-myhomo-$appPid"
    Write-Host "UI_TARGET=$uiTargetArgs"
    Write-Host "ARTIFACTS=$artifacts"
    Write-Host "GUEST_APPDATA=$($prep.appdata)"
    Write-Host "GUEST_FIXTURES=$guestFixtures"
    exit 0
}

function Invoke-Doctor {
    if (-not $RunDir) { Fail 'doctor 需要 -RunDir <runDir>。' }
    $meta = Get-RunMeta $RunDir
    $runFull = [string]$meta.runDir
    $runId = Split-Path -Leaf $runFull
    $failures = @()
    $warnings = @()

    if (-not (Test-Path -LiteralPath ([string]$meta.artifacts) -PathType Container)) {
        $failures += "artifacts 目录不存在：$($meta.artifacts)"
    }
    if (-not (Test-Path -LiteralPath ([string]$meta.exe) -PathType Leaf)) {
        $failures += "宿主可执行文件不存在：$($meta.exe)"
    } else {
        try {
            $currentHash = (Get-FileHash -LiteralPath ([string]$meta.exe) -Algorithm SHA256).Hash
            if ($currentHash -ne [string]$meta.exeSha256) {
                $failures += "宿主可执行文件在启动后已变化（hash 不匹配）；重新 launch。"
            }
        } catch {
            $failures += "无法读取宿主可执行文件 hash：$($_.Exception.Message)"
        }
    }

    $env:WINAPP_UI_WORKFLOW_ID = [string]$meta.workflowId
    $snapshot = $null
    $snapInputReady = $false
    $snapCaptureReady = $false
    $snapUnavailable = ''
    try {
        $snapshot = Get-SandboxSnapshot
    } catch {
        $failures += "无法获取 Sandbox 快照：$($_.Exception.Message)"
    }
    $guestUsable = $false
    if ($snapshot) {
        $desktop = Get-OptionalProperty $snapshot 'desktop'
        $snapInputReady = [bool](Get-OptionalProperty $desktop 'effectiveInputReady')
        $snapCaptureReady = [bool](Get-OptionalProperty $desktop 'effectiveCaptureReady')
        $snapUnavailable = [string](Get-OptionalProperty $desktop 'unavailable')
        if (-not $snapshot.running -or -not $snapshot.attached) {
            $failures += "Windows Sandbox 未运行或未连接（running=$($snapshot.running), attached=$($snapshot.attached)）。"
        } else {
            $guestUsable = $true
        }
    }

    $uiInspect = $false
    $pointerOk = $false
    $pointerError = ''
    $captureOk = $false
    $captureError = ''
    if ($guestUsable) {
        $uiStatus = Get-GuestUiStatus ([int]$meta.pid)
        if (-not $uiStatus) {
            $failures += "guest PID $($meta.pid) 不存在或 winapp ui status 失败。"
        } else {
            $uiTitle = [string](Get-OptionalProperty $uiStatus 'windowTitle')
            $uiHwnd = [int](Get-OptionalProperty $uiStatus 'hwnd')
            if ($uiHwnd -eq 0 -or $uiTitle -ne 'myhomo') {
                $failures += "guest PID $($meta.pid) 没有标题为 myhomo 的主窗口（hwnd=$uiHwnd, title=$uiTitle）。"
            } else {
                $uiInspect = $true
                $focusOut = (& winapp ui focus --on sandbox -a "$($meta.pid)" 2>&1 | Out-String).Trim()
                if ($LASTEXITCODE -eq 0) {
                    $pointerOk = $true
                } else {
                    $pointerError = $focusOut
                    $warnings += "pointer 探针失败（focus 未能确认前台）：$focusOut。真实指针输入不可用；可用 UIA invoke/send-keys，并必须在证明中标注 inputMode=uia-only，不要冒报真实点击。"
                }
                $probeShot = Join-Path ([string]$meta.artifacts) 'doctor-probe.png'
                $shotOut = (& winapp ui screenshot --on sandbox -a "$($meta.pid)" -o $probeShot 2>&1 | Out-String).Trim()
                if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $probeShot -PathType Leaf)) {
                    $captureOk = $true
                } else {
                    $captureError = $shotOut
                    $warnings += "capture 探针失败：$shotOut。截图不可用时旅程不能按标准出证。"
                }
            }
        }

        try {
            $st = Invoke-GuestHelper ([string]$meta.guestRunDir) $runId @('-Action', 'status')
            if (-not $st.settingsExists) {
                $failures += "guest 设置文件不存在：$($st.settingsPath)"
            } elseif (-not $st.settingsValid) {
                $failures += "guest settings.json 无法解析：$($st.settingsPath)"
            } else {
                $s = $st.settings
                foreach ($mustBeFalse in 'auto_launch', 'hotkeys_enabled', 'system_proxy', 'tun', 'close_to_tray') {
                    $val = Get-OptionalProperty $s $mustBeFalse
                    if ($null -ne $val -and [bool]$val) {
                        $warnings += "settings.$mustBeFalse 已变为 true（属预期仅当该 journey 针对此设置）。"
                    }
                }
                $mixedPort = Get-OptionalProperty $s 'mixed_port'
                $controllerPort = Get-OptionalProperty $s 'controller_port'
                if (($mixedPort -ne $null -and [int]$mixedPort -eq 7890) -or ($controllerPort -ne $null -and [int]$controllerPort -eq 19090)) {
                    $failures += "guest settings 端口为宿主默认值（mixed_port=$mixedPort, controller_port=$controllerPort），疑似读到了宿主数据而非沙箱 seed；不要在这个实例上出证。"
                }
                $seedSecretMeta = [string](Get-OptionalProperty $meta 'seedSecret')
                $guestSecret = Get-OptionalProperty $s 'secret'
                if ($seedSecretMeta -and $null -ne $guestSecret -and [string]$guestSecret -ne $seedSecretMeta) {
                    $warnings += "settings.secret 与 seed 不一致（journey 修改过 secret 时属预期）。"
                }
            }
            $guestPids = @($st.processes | ForEach-Object { [int]$_.pid })
            if ($guestPids -notcontains [int]$meta.pid) {
                $failures += "guest 进程列表中找不到记录的 PID $($meta.pid)。"
            }
            $others = @($guestPids | Where-Object { $_ -ne [int]$meta.pid })
            if ($others.Count -gt 0) {
                $warnings += "Sandbox 内还有其他 myhomo 进程：$($others -join ', ')。"
            }
        } catch {
            $failures += "无法读取 guest 状态：$($_.Exception.Message)"
        }
    }

    $inputMode = if (-not $uiInspect) { 'none' } elseif ($pointerOk) { 'pointer' } else { 'uia-only' }
    $capabilities = [ordered]@{
        generatedAt  = (Get-Date).ToString('o')
        runDir       = $runFull
        pid          = [int]$meta.pid
        workflowId   = [string]$meta.workflowId
        uiInspect    = $uiInspect
        pointerClick = $pointerOk
        capture      = $captureOk
        foreground   = $pointerOk
        inputMode    = $inputMode
        snapshot     = [ordered]@{
            running               = if ($snapshot) { [bool]$snapshot.running } else { $false }
            attached              = if ($snapshot) { [bool]$snapshot.attached } else { $false }
            effectiveInputReady   = $snapInputReady
            effectiveCaptureReady = $snapCaptureReady
            unavailable           = $snapUnavailable
        }
        pointerProbe = [ordered]@{ command = 'winapp ui focus --on sandbox -a <guestPid>'; ok = $pointerOk; error = $pointerError }
        captureProbe = [ordered]@{ command = 'winapp ui screenshot --on sandbox -a <guestPid> -o artifacts/doctor-probe.png'; ok = $captureOk; error = $captureError }
        failures     = @($failures)
        warnings     = @($warnings)
    }
    $capabilitiesPath = Join-Path $runFull 'capabilities.json'
    $capabilities | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $capabilitiesPath -Encoding utf8

    foreach ($w in $warnings) { Write-Host "WARN: $w" }
    Write-Host "CAPABILITIES=$capabilitiesPath"
    Write-Host "UI_INSPECT=$uiInspect POINTER=$pointerOk CAPTURE=$captureOk INPUT_MODE=$inputMode"
    if ($failures.Count -gt 0) {
        foreach ($f in $failures) { Write-Host "FAIL: $f" }
        exit 1
    }
    Write-Host "DOCTOR OK: myhomo guest PID=$($meta.pid) run=$runFull inputMode=$inputMode"
    Write-Host "EXE=$($meta.exe) ($($meta.exeSha256.Substring(0,12)))"
    Write-Host "GUEST_APPDATA=$($meta.guestAppdata) (sandbox scratch)"
    Write-Host "GUEST_FIXTURES=$($meta.guestFixtures)"
    exit 0
}

function Get-ProofAssessment([string]$ArtifactsDir) {
    $files = @()
    if ($ArtifactsDir -and (Test-Path -LiteralPath $ArtifactsDir -PathType Container)) {
        $files = @(Get-ChildItem -LiteralPath $ArtifactsDir -Recurse -File)
    }
    $shots = @($files | Where-Object { $_.Extension -ieq '.png' })
    $uias = @($files | Where-Object { $_.Name -like '*.uia.json' })
    $captures = @($files | Where-Object { $_.Extension -ieq '.json' -and $_.Name -notlike '*.uia.json' })
    $dataFiles = @($files | Where-Object { $_.Extension -ieq '.dat' -or $_.Extension -ieq '.metadb' -or $_.Extension -ieq '.yaml' -or $_.Extension -ieq '.yml' })
    $missing = @()
    if ($shots.Count -eq 0) { $missing += 'screenshot (*.png)' }
    if ($uias.Count -eq 0) { $missing += 'uia snapshot (*.uia.json)' }
    if ($captures.Count -eq 0) { $missing += 'guest capture json (settings/profiles 的 capture 副本，非 .uia.json)' }
    $shotBases = @($shots | ForEach-Object { [IO.Path]::GetFileNameWithoutExtension($_.Name) })
    $unpaired = @($uias | Where-Object {
        $base = $_.Name -replace '\.uia\.json$', ''
        $shotBases -notcontains $base
    } | ForEach-Object { $_.Name })
    $rootLen = if ($ArtifactsDir) { ([IO.Path]::GetFullPath($ArtifactsDir).TrimEnd('\') + '\').Length } else { 0 }
    $relFiles = @()
    if ($rootLen -gt 0) {
        $relFiles = @($files | ForEach-Object {
            $full = [IO.Path]::GetFullPath($_.FullName)
            if ($full.Length -ge $rootLen) { $full.Substring($rootLen) -replace '\\', '/' } else { $_.Name }
        })
    }
    return [ordered]@{
        screenshots    = $shots.Count
        uiaSnapshots   = $uias.Count
        captureJson    = $captures.Count
        dataFiles      = $dataFiles.Count
        missing        = @($missing)
        proofComplete  = ($missing.Count -eq 0)
        unpairedUia    = @($unpaired)
        files          = @($relFiles)
    }
}

function Write-ProofFile([string]$RunFull, [string]$ArtifactsDir, $Assessment) {
    $inputMode = $null
    $capPath = Join-Path $RunFull 'capabilities.json'
    if (Test-Path -LiteralPath $capPath -PathType Leaf) {
        try { $inputMode = [string](Get-OptionalProperty ((Get-Content -LiteralPath $capPath -Raw | ConvertFrom-Json)) 'inputMode') } catch { $inputMode = $null }
    }
    $proof = [ordered]@{
        generatedAt   = (Get-Date).ToString('o')
        runDir        = $RunFull
        artifacts     = $ArtifactsDir
        inputMode     = $inputMode
        screenshots   = $Assessment.screenshots
        uiaSnapshots  = $Assessment.uiaSnapshots
        captureJson   = $Assessment.captureJson
        dataFiles     = $Assessment.dataFiles
        missing       = @($Assessment.missing)
        proofComplete = [bool]$Assessment.proofComplete
        unpairedUia   = @($Assessment.unpairedUia)
        files         = @($Assessment.files)
    }
    $proofPath = Join-Path $RunFull 'proof.json'
    $proof | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $proofPath -Encoding utf8
    return $proof
}

function Get-RunMetaForSeal([string]$Dir) {
    $fullDir = [IO.Path]::GetFullPath($Dir).TrimEnd('\')
    $metaPath = Join-Path $fullDir 'run.json'
    if (-not (Test-Path -LiteralPath $metaPath)) {
        Fail "缺少运行元数据：$metaPath。seal 需要 launch 生成的 run 目录。"
    }
    $meta = Get-Content -LiteralPath $metaPath -Raw | ConvertFrom-Json
    if ((Get-OptionalProperty $meta 'tool') -ne 'myhomo-verify') {
        Fail "不是 verify-myhomo 运行目录：$metaPath"
    }
    $version = Get-OptionalProperty $meta 'version'
    if ($version -ne 1 -and $version -ne 2) {
        Fail "不支持的 run.json version=$version：$metaPath"
    }
    $metaRunDir = [string](Get-OptionalProperty $meta 'runDir')
    if ($metaRunDir -and ([IO.Path]::GetFullPath($metaRunDir).TrimEnd('\') -ne $fullDir)) {
        Fail "运行元数据与目录不匹配：$metaPath"
    }
    $artifactsDir = [string](Get-OptionalProperty $meta 'artifacts')
    if (-not $artifactsDir) { $artifactsDir = Join-Path $fullDir 'artifacts' }
    return @{ meta = $meta; fullDir = $fullDir; artifactsDir = $artifactsDir }
}

function Invoke-Seal {
    if (-not $RunDir) { Fail 'seal 需要 -RunDir <runDir>。' }
    $ctx = Get-RunMetaForSeal $RunDir
    $assessment = Get-ProofAssessment $ctx.artifactsDir
    $proof = Write-ProofFile $ctx.fullDir $ctx.artifactsDir $assessment
    $meta = $ctx.meta
    $meta | Add-Member -NotePropertyName proofComplete -NotePropertyValue ([bool]$proof.proofComplete) -Force
    $meta | Add-Member -NotePropertyName proofMissing -NotePropertyValue @($proof.missing) -Force
    $meta | Add-Member -NotePropertyName sealedAt -NotePropertyValue ((Get-Date).ToString('o')) -Force
    $meta | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $ctx.fullDir 'run.json') -Encoding utf8
    Write-Host "PROOF=$($ctx.fullDir)\proof.json"
    Write-Host "SEAL proofComplete=$($proof.proofComplete) screenshots=$($proof.screenshots) uia=$($proof.uiaSnapshots) captureJson=$($proof.captureJson) inputMode=$($proof.inputMode)"
    if (-not $proof.proofComplete) {
        Write-Host "FAIL: 证明不完整，缺失：$($proof.missing -join '; ')。不要把该 run 报为已验证。"
        exit 1
    }
    Write-Host 'SEAL OK: 截图/UIA/capture 三类证据齐备。'
    exit 0
}

function Invoke-Stop {
    if (-not $RunDir) { Fail 'stop 需要 -RunDir <runDir>。' }
    $meta = Get-RunMeta $RunDir
    $runFull = [string]$meta.runDir
    $runId = Split-Path -Leaf $runFull
    $recordedPid = [int]$meta.pid
    $stopMethod = 'sandbox-not-running'
    $killedChildren = @()
    $warnings = @()
    $remaining = @()
    $appdataCleaned = $false

    $snapshot = Get-SandboxSnapshot
    if ($snapshot.running -and $snapshot.attached) {
        $st = Invoke-GuestHelper ([string]$meta.guestRunDir) $runId @(
            '-Action', 'stop', '-ProcessId', "$recordedPid"
        )
        $stopMethod = [string](Get-OptionalProperty $st 'stopMethod')
        $killedChildren = @((Get-OptionalProperty $st 'killedLeftoverChildren') | ForEach-Object { [int]$_ })
        $warnings = @((Get-OptionalProperty $st 'childWarnings') | ForEach-Object { [string]$_ })
        $remaining = @((Get-OptionalProperty $st 'remainingMyhomoPids') | ForEach-Object { [int]$_ })

        if ($remaining -contains $recordedPid) {
            Fail "guest PID $recordedPid 在 stop 后仍存在。"
        }
        if ($remaining.Count -eq 0) {
            $cleanup = Invoke-GuestHelper ([string]$meta.guestRunDir) $runId @('-Action', 'cleanup')
            $remaining = @((Get-OptionalProperty $cleanup 'remainingMyhomoPids') | ForEach-Object { [int]$_ })
            if ($remaining.Count -eq 0) {
                $appdataCleaned = $true
            } else {
                $warnings += "guest 仍有其他 myhomo 进程（PID $($remaining -join ', ')）；保留共享 appdata。"
            }
        } else {
            $warnings += "guest 仍有其他 myhomo 进程（PID $($remaining -join ', ')）；保留共享 appdata。"
        }
        if ($remaining -contains $recordedPid) {
            Fail "guest PID $recordedPid 在 stop 后仍存在。"
        }
    } elseif ($snapshot.running -and -not $snapshot.attached) {
        Fail 'Windows Sandbox 正在运行但未连接；无法清理 guest 进程或数据。恢复连接后重试。'
    } else {
        $appdataCleaned = $true
    }

    $meta | Add-Member -NotePropertyName stoppedAt -NotePropertyValue ((Get-Date).ToString('o')) -Force
    $meta | Add-Member -NotePropertyName stopMethod -NotePropertyValue $stopMethod -Force
    $meta | Add-Member -NotePropertyName killedLeftoverChildren -NotePropertyValue $killedChildren -Force
    $meta | Add-Member -NotePropertyName childWarnings -NotePropertyValue $warnings -Force
    $meta | Add-Member -NotePropertyName remainingMyhomoPids -NotePropertyValue $remaining -Force
    $meta | Add-Member -NotePropertyName guestAppdataCleaned -NotePropertyValue $appdataCleaned -Force
    $proofComplete = $false
    $proofMissing = @()
    try {
        $assessment = Get-ProofAssessment ([string]$meta.artifacts)
        $proof = Write-ProofFile $runFull ([string]$meta.artifacts) $assessment
        $proofComplete = [bool]$proof.proofComplete
        $proofMissing = @($proof.missing)
        if (-not $proofComplete) {
            $warnings += "证明工件不完整（proofComplete=false），缺失：$($proofMissing -join '; ')。该 run 不得报为已验证；先用 seal 查看 proof.json。"
        }
    } catch {
        $warnings += "proof 评估失败：$($_.Exception.Message)"
    }
    $meta | Add-Member -NotePropertyName proofComplete -NotePropertyValue $proofComplete -Force
    $meta | Add-Member -NotePropertyName proofMissing -NotePropertyValue @($proofMissing) -Force
    $meta | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run.json') -Encoding utf8

    foreach ($w in $warnings) { Write-Host "WARN: $w" }
    if (-not (Test-Path -LiteralPath ([string]$meta.artifacts) -PathType Container)) {
        Fail "清理后发现 artifacts 目录不存在：$($meta.artifacts)"
    }
    Write-Host "STOP OK: guest PID $recordedPid ($stopMethod); guest appdata cleaned=$appdataCleaned"
    Write-Host "EVIDENCE: $($meta.artifacts)"
    exit 0
}

function Add-UiElementsFlat($Node, [System.Collections.ArrayList]$List) {
    if ($null -eq $Node) { return }
    $List.Add($Node) | Out-Null
    $children = Get-OptionalProperty $Node 'children'
    if ($children) {
        foreach ($child in @($children)) { Add-UiElementsFlat $child $List }
    }
}

function Get-DriveSnapshot([int]$GuestPid) {
    return Invoke-WinappJson @('ui', 'inspect', '--on', 'sandbox', '-a', "$GuestPid", '--json', '--depth', '8')
}

function Resolve-DriveSelector($Snapshot, [string]$Selector) {
    $flat = New-Object System.Collections.ArrayList
    $windows = Get-OptionalProperty $Snapshot 'windows'
    if ($windows) {
        foreach ($window in @($windows)) {
            $roots = Get-OptionalProperty $window 'elements'
            if ($roots) {
                foreach ($root in @($roots)) { Add-UiElementsFlat $root $flat }
            }
        }
    }
    $matches = @($flat | Where-Object {
        ([string](Get-OptionalProperty $_ 'name')) -ieq $Selector -or
        ([string](Get-OptionalProperty $_ 'selector')) -ieq $Selector -or
        ([string](Get-OptionalProperty $_ 'automationId')) -ieq $Selector
    })
    return @{ flat = $flat; matches = $matches }
}

function Invoke-UiRaw([string[]]$Arguments) {
    $out = (& winapp @Arguments 2>&1 | Out-String).Trim()
    return @{ ok = ($LASTEXITCODE -eq 0); out = $out }
}

function Invoke-Drive {
    if (-not $RunDir) { Fail 'drive 需要 -RunDir <runDir>。' }
    if (-not $Selector) { Fail 'drive 需要 -Selector <名称或 slug>。' }
    if ($UiAction -notin 'auto', 'invoke', 'click', 'send-keys') {
        Fail "-UiAction 只能是 auto|invoke|click|send-keys，当前为 $UiAction。"
    }
    $meta = Get-RunMeta $RunDir
    $guestPid = [int]$meta.pid
    $env:WINAPP_UI_WORKFLOW_ID = [string]$meta.workflowId
    $snapshot = Get-SandboxSnapshot
    Assert-SandboxAttached $snapshot 'drive'

    $resolvedInfo = Resolve-DriveSelector (Get-DriveSnapshot $guestPid) $Selector
    $matches = @($resolvedInfo.matches)
    if ($matches.Count -eq 0) {
        Fail "drive: 选择器 '$Selector' 未命中任何元素。先 inspect 确认名称/slug，不要靠猜测标签驱动。"
    }
    if ($matches.Count -gt 1) {
        $candidates = foreach ($m in $matches) {
            $sel = [string](Get-OptionalProperty $m 'selector')
            $nm = [string](Get-OptionalProperty $m 'name')
            $tp = [string](Get-OptionalProperty $m 'type')
            $off = [bool](Get-OptionalProperty $m 'isOffscreen')
            "selector=$sel name=$nm type=$tp offscreen=$off"
        }
        Fail "drive: 选择器 '$Selector' 命中 $($matches.Count) 个元素，拒绝猜测（Pi 会话 '启动内核' 双命中样本）：`n$($candidates -join "`n")。改传唯一 slug 或先收窄到唯一容器。"
    }
    $element = $matches[0]
    $resolved = [string](Get-OptionalProperty $element 'selector')
    if (-not $resolved) { $resolved = [string](Get-OptionalProperty $element 'automationId') }
    if (-not $resolved) { $resolved = [string](Get-OptionalProperty $element 'name') }
    if (-not $resolved) { Fail "drive: 命中元素没有可用的 selector/automationId/name，无法驱动。" }

    $wasOffscreen = [bool](Get-OptionalProperty $element 'isOffscreen')
    if ($wasOffscreen) {
        Write-Host "INFO: 元素 '$Selector' 离屏，先 scroll-into-view（resolved=$resolved）。"
        $scroll = Invoke-UiRaw @('ui', 'scroll-into-view', $resolved, '--on', 'sandbox', '-a', "$guestPid")
        if (-not $scroll.ok) {
            Fail "drive: 元素 '$Selector' 离屏且 scroll-into-view 失败：$($scroll.out)。拒绝离屏点击（GEO 视口外误点样本）。"
        }
        $after = Resolve-DriveSelector (Get-DriveSnapshot $guestPid) $Selector
        $afterMatches = @($after.matches)
        if ($afterMatches.Count -ne 1) {
            Fail "drive: scroll-into-view 后选择器 '$Selector' 命中 $($afterMatches.Count) 个（期望 1），拒绝继续。"
        }
        $element = $afterMatches[0]
        $resolved = [string](Get-OptionalProperty $element 'selector')
        if (-not $resolved) { $resolved = $Selector }
        if ([bool](Get-OptionalProperty $element 'isOffscreen')) {
            Fail "drive: 元素 '$Selector' scroll-into-view 后仍离屏，拒绝离屏点击。"
        }
    }

    if ($ResolveOnly) {
        $onlyResult = [ordered]@{ selector = $Selector; resolved = $resolved; mode = 'resolve-only'; wasOffscreen = $wasOffscreen }
        Write-Host "DRIVE RESOLVED selector=$Selector resolved=$resolved wasOffscreen=$wasOffscreen"
        Write-Host "DRIVE_RESULT=$($onlyResult | ConvertTo-Json -Compress)"
        exit 0
    }

    $mode = ''
    if ($UiAction -eq 'invoke') {
        $r = Invoke-UiRaw @('ui', 'invoke', $resolved, '--on', 'sandbox', '-a', "$guestPid")
        if (-not $r.ok) { Fail "drive: invoke '$resolved' 失败：$($r.out)" }
        $mode = 'invoke'
    } elseif ($UiAction -eq 'click') {
        $r = Invoke-UiRaw @('ui', 'click', $resolved, '--on', 'sandbox', '-a', "$guestPid")
        if (-not $r.ok) { Fail "drive: click '$resolved' 失败：$($r.out)" }
        $mode = 'click'
    } elseif ($UiAction -eq 'send-keys') {
        $r = Invoke-UiRaw @('ui', 'send-keys', 'enter', '--target', $resolved, '--on', 'sandbox', '-a', "$guestPid")
        if (-not $r.ok) { Fail "drive: send-keys enter --target '$resolved' 失败：$($r.out)" }
        $mode = 'send-keys'
    } else {
        $invokable = Get-OptionalProperty $element 'isInvokable'
        if ($invokable -eq $true) {
            $r = Invoke-UiRaw @('ui', 'invoke', $resolved, '--on', 'sandbox', '-a', "$guestPid")
            if ($r.ok) {
                $mode = 'invoke'
            } else {
                $r2 = Invoke-UiRaw @('ui', 'click', $resolved, '--on', 'sandbox', '-a', "$guestPid")
                if ($r2.ok) {
                    $mode = 'click-fallback-after-invoke-error'
                    Write-Host "WARN: invoke '$resolved' 失败（$($r.out)），已降级 click 并记录 mode=$mode。"
                } else {
                    $r3 = Invoke-UiRaw @('ui', 'send-keys', 'enter', '--target', $resolved, '--on', 'sandbox', '-a', "$guestPid")
                    if ($r3.ok) {
                        $mode = 'send-keys-uia-only'
                        Write-Host "WARN: invoke/click '$resolved' 均失败，已降级 send-keys (post-message)，mode=$mode，不得冒报真实指针点击。"
                    } else {
                        Fail "drive: invoke 失败：$($r.out)；click 失败：$($r2.out)；send-keys 失败：$($r3.out)"
                    }
                }
            }
        } else {
            $r = Invoke-UiRaw @('ui', 'click', $resolved, '--on', 'sandbox', '-a', "$guestPid")
            if ($r.ok) {
                $mode = 'click'
            } else {
                $r2 = Invoke-UiRaw @('ui', 'send-keys', 'enter', '--target', $resolved, '--on', 'sandbox', '-a', "$guestPid")
                if ($r2.ok) {
                    $mode = 'send-keys-uia-only'
                    Write-Host "WARN: click '$resolved' 失败（$($r.out)），已降级 send-keys (post-message)，mode=$mode，不得冒报真实指针点击。"
                } else {
                    Fail "drive: click 失败：$($r.out)；send-keys 失败：$($r2.out)"
                }
            }
        }
    }

    $foundExpect = $false
    if ($ExpectText) {
        $wait = Invoke-UiRaw @('ui', 'wait-for', $ExpectText, '--on', 'sandbox', '-a', "$guestPid", '--timeout', "$TimeoutMs")
        if (-not $wait.ok) {
            Fail "drive: wait-for '$ExpectText' 未在 ${TimeoutMs}ms 内出现（异步重绘样本：立即 inspect 会读到旧页）：$($wait.out)"
        }
        $afterWait = Resolve-DriveSelector (Get-DriveSnapshot $guestPid) $ExpectText
        $contains = @($afterWait.flat | Where-Object {
            ([string](Get-OptionalProperty $_ 'name')) -like "*$ExpectText*" -or
            ([string](Get-OptionalProperty $_ 'value')) -like "*$ExpectText*"
        })
        if ($contains.Count -eq 0) {
            Fail "drive: wait-for 通过但复查 inspect 未找到期望文本 '$ExpectText'。"
        }
        $foundExpect = $true
    }

    & winapp ui yield --on sandbox 2>$null | Out-Null
    $result = [ordered]@{ selector = $Selector; resolved = $resolved; mode = $mode; wasOffscreen = $wasOffscreen; expectText = $ExpectText; expectFound = $foundExpect }
    Write-Host "DRIVE OK selector=$Selector resolved=$resolved mode=$mode"
    Write-Host "DRIVE_RESULT=$($result | ConvertTo-Json -Compress)"
    exit 0
}

function Invoke-Fixture {
    if (-not $RunDir) { Fail 'fixture 需要 -RunDir <runDir>。' }
    if (-not $FixtureFile) { Fail 'fixture 需要 -FixtureFile <name>（guest fixtures 目录内的文件名，如 verify-block.yaml）。' }
    if ($FixtureFile -match '[\\/]' -or $FixtureFile.Contains('..')) {
        Fail "FixtureFile 必须是 guest fixtures 目录内的裸文件名：$FixtureFile"
    }
    $meta = Get-RunMeta $RunDir
    $runFull = [string]$meta.runDir
    $runId = Split-Path -Leaf $runFull
    $snapshot = Get-SandboxSnapshot
    Assert-SandboxAttached $snapshot 'fixture'
    $result = Invoke-GuestHelper ([string]$meta.guestRunDir) $runId @(
        '-Action', 'fixture', '-ServeDir', '.\fixtures', '-FixtureFile', $FixtureFile, '-Port', "$FixturePort"
    )
    Write-Host "FIXTURE_URL=http://127.0.0.1:$FixturePort/$FixtureFile"
    Write-Host "FIXTURE_PID=$($result.pid) BYTES=$($result.bytes) SHA256=$($result.sha256)"
    Write-Host 'NOTE: 该 URL 只在 Sandbox guest 回环有效；宿主回环不可达，guest app 只能经此地址取 fixture。'
    exit 0
}

function Invoke-Capture {
    if (-not $RunDir) { Fail 'capture 需要 -RunDir <runDir>。' }
    $meta = Get-RunMeta $RunDir
    $runFull = [string]$meta.runDir
    $runId = Split-Path -Leaf $runFull
    $relFile = $File.Trim()
    $relOut = if ($Out) { $Out.Trim() } else { $relFile }
    Assert-SafeRelativePath $relFile 'File'
    Assert-SafeRelativePath $relOut 'Out'

    $snapshot = Get-SandboxSnapshot
    Assert-SandboxAttached $snapshot 'capture'

    Invoke-GuestHelper ([string]$meta.guestRunDir) $runId @(
        '-Action', 'capture', '-Source', $relFile, '-OutDir', '.\outbox'
    ) | Out-Null

    $artifactsRoot = [IO.Path]::GetFullPath([string]$meta.artifacts).TrimEnd('\') + '\'
    $artifactPath = [IO.Path]::GetFullPath((Join-Path ([string]$meta.artifacts) $relOut))
    if (-not $artifactPath.StartsWith($artifactsRoot, [StringComparison]::OrdinalIgnoreCase)) {
        Fail "拒绝写出 artifacts 目录：$artifactPath"
    }
    $artifactParent = Split-Path -Parent $artifactPath
    if ($artifactParent) { New-Item -ItemType Directory -Force -Path $artifactParent | Out-Null }

    $guestRel = "verify-myhomo/$runId/outbox/$($relFile -replace '\\', '/')"
    Invoke-Winapp @('target', 'pull', 'sandbox', $guestRel, $artifactPath, '--json') | Out-Null
    if (-not (Test-Path -LiteralPath $artifactPath)) {
        Fail "capture 后宿主未找到 artifact：$artifactPath"
    }
    Write-Host "CAPTURED=$artifactPath"
    exit 0
}

Add-LoopbackNoProxy
try {
    switch ($Command) {
        'launch'  { Invoke-Launch }
        'doctor'  { Invoke-Doctor }
        'stop'    { Invoke-Stop }
        'capture' { Invoke-Capture }
        'preflight' { Invoke-Preflight }
        'fixture' { Invoke-Fixture }
        'drive' { Invoke-Drive }
        'seal' { Invoke-Seal }
    }
} catch {
    Fail $_.Exception.Message
}
