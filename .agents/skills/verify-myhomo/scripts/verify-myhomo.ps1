#requires -Version 7.0
<#
.SYNOPSIS
  Launch, capture, diagnose, and clean up a myhomo desktop instance in Windows
  Sandbox for verification runs.

.DESCRIPTION
  The host builds myhomo, stages a loose-layout package under
  target\verify-sandbox\stage, and deploys it with `winapp run --on sandbox`.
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
$StageDir = Join-Path $RepoRoot 'target\verify-sandbox\stage'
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
        $RunDir = Join-Path $RepoRoot "target\verify-runs\$stamp"
        $n = 2
        while (Test-Path -LiteralPath $RunDir) {
            $RunDir = Join-Path $RepoRoot "target\verify-runs\$stamp-$n"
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
  "selected_profile": null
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
    Write-Host "DOCTOR OK: myhomo guest PID=$($meta.pid) run=$runFull"
    Write-Host "EXE=$($meta.exe) ($($meta.exeSha256.Substring(0,12)))"
    Write-Host "GUEST_APPDATA=$($meta.guestAppdata) (sandbox scratch)"
    Write-Host "GUEST_FIXTURES=$($meta.guestFixtures)"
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
    $meta | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $runFull 'run.json') -Encoding utf8

    foreach ($w in $warnings) { Write-Host "WARN: $w" }
    if (-not (Test-Path -LiteralPath ([string]$meta.artifacts) -PathType Container)) {
        Fail "清理后发现 artifacts 目录不存在：$($meta.artifacts)"
    }
    Write-Host "STOP OK: guest PID $recordedPid ($stopMethod); guest appdata cleaned=$appdataCleaned"
    Write-Host "EVIDENCE: $($meta.artifacts)"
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
