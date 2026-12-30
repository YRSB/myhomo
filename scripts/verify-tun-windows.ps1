#requires -Version 7.0
<#
.SYNOPSIS
  One-off Windows harness for real TUN, Helper and isolated myhomo checks.

.DESCRIPTION
  This script changes global Windows state (the MyHomoHelperService service and,
  when measuring a real TUN run, a Wintun adapter). It refuses to run unless
  MYHOMO_TUN_VERIFY=1 is set by an operator who is inside a disposable Windows
  VM or snapshot.

  Commands:
    stage     Build and lay out myhomo.exe, the versioned Helper executable and
              the versioned Concord sidecar exactly as the installer does.
    smoke     Launch an isolated instance, start its kernel and read /configs
              without touching Helper or TUN.
    baseline  Measure trunk timings and observe current TUN/Helper failures.
              Requires an elevated shell and no existing MyHomoHelperService.
    scenario  Run one startup/Helper scenario in a disposable environment:
              launch-missing-helper or launch-broken-helper.

  Run output defaults to %USERPROFILE%\myhomo-verify-runs\tun-<label>-<stamp>
  because the Helper rejects TUN data directories outside the current user
  profile. Proof artifacts are kept under artifacts\tun. Scratch appdata is
  removed by verify-myhomo.ps1 stop.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('stage', 'smoke', 'baseline', 'scenario')]
    [string]$Command,
    [Parameter(Position = 1)]
    [ValidateSet('launch-missing-helper', 'launch-broken-helper')]
    [string]$Scenario,
    [string]$RunDir,
    [string]$StageDir,
    [ValidateSet('debug', 'release')]
    [string]$Profile = 'debug',
    [switch]$SkipBuild,
    [int]$StartTimeoutMs = 20000,
    [int]$TunTimeoutMs = 15000,
    [int]$NotifyTimeoutMs = 5000
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

$ToolVersion = 1
$RepoRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$VerifyScript = Join-Path $RepoRoot '.agents\skills\verify-myhomo\scripts\verify-myhomo.ps1'
$LatestStageFile = Join-Path $RepoRoot 'target\tun-stage\latest.json'
$HelperServiceName = 'MyHomoHelperService'
$KernelPort = 38911
$MixedPort = 38910
$KernelSecret = 'verify-secret'
$HelperLogPath = Join-Path $env:ProgramData 'MyHomo\helper.log'

$script:RunInfo = $null
$script:Stage = $null
$script:AppPid = 0
$script:ChangedHelperService = $false
$script:HelperMovedFrom = $null
$script:HelperMovedTo = $null

function Get-GitHead {
    try {
        $head = (& git -C $RepoRoot rev-parse HEAD 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -eq 0) { return $head }
    } catch { }
    return ''
}

function Write-JsonFile {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)]$Value,
        [int]$Depth = 8
    )
    $Value | ConvertTo-Json -Depth $Depth | Set-Content -LiteralPath $Path -Encoding utf8
}

function Assert-TunVerifyAllowed {
    if ($env:MYHOMO_TUN_VERIFY -ne '1') {
        throw '拒绝执行：只在一次性 Windows 环境设置 MYHOMO_TUN_VERIFY=1 后运行。'
    }
    if (-not $IsWindows) {
        throw '此脚本只支持 Windows。'
    }
    if (-not (Test-Path -LiteralPath $VerifyScript -PathType Leaf)) {
        throw "缺少隔离启动脚本：$VerifyScript"
    }
}

function Assert-Administrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'baseline 需要提升权限的 shell，才能注册和移除 MyHomoHelperService。'
    }
}

function Quote-WinArg {
    param([Parameter(Mandatory)][string]$Value)
    if ($Value -notmatch '[\s"]') { return $Value }
    $builder = [Text.StringBuilder]::new()
    [void]$builder.Append('"')
    $backslashes = 0
    foreach ($ch in $Value.ToCharArray()) {
        if ($ch -eq '\') {
            $backslashes++
            continue
        }
        if ($ch -eq '"') {
            [void]$builder.Append('\' * (($backslashes * 2) + 1))
            [void]$builder.Append('"')
            $backslashes = 0
            continue
        }
        if ($backslashes -gt 0) {
            [void]$builder.Append('\' * $backslashes)
            $backslashes = 0
        }
        [void]$builder.Append($ch)
    }
    if ($backslashes -gt 0) {
        [void]$builder.Append('\' * ($backslashes * 2))
    }
    [void]$builder.Append('"')
    return $builder.ToString()
}

function Get-KernelFingerprint {
    param([Parameter(Mandatory)][string]$Path)
    if (-not ('MyhomoTunKernelHash' -as [type])) {
        Add-Type -TypeDefinition @"
using System;
using System.IO;
public static class MyhomoTunKernelHash {
    public static string Fnv1a64(string path) {
        ulong hash = 14695981039346656037UL;
        byte[] buffer = new byte[1 << 20];
        using (FileStream stream = File.OpenRead(path)) {
            int read;
            while ((read = stream.Read(buffer, 0, buffer.Length)) > 0) {
                for (int i = 0; i < read; i++) {
                    hash ^= buffer[i];
                    hash *= 1099511628211UL;
                }
            }
        }
        return hash.ToString("x16");
    }
}
"@
    }
    return [MyhomoTunKernelHash]::Fnv1a64($Path)
}

function Get-FileSha256 {
    param([Parameter(Mandatory)][string]$Path)
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Resolve-Stage {
    $source = $StageDir
    if (-not $source) {
        if (-not (Test-Path -LiteralPath $LatestStageFile -PathType Leaf)) {
            throw "先运行 stage 生成暂存目录，或用 -StageDir 指定。缺少：$LatestStageFile"
        }
        $latest = Get-Content -LiteralPath $LatestStageFile -Raw | ConvertFrom-Json
        $source = [string]$latest.stageDir
    }
    $full = [IO.Path]::GetFullPath($source)
    $metaPath = Join-Path $full 'stage.json'
    if (-not (Test-Path -LiteralPath $metaPath -PathType Leaf)) {
        throw "暂存目录缺少 stage.json：$full"
    }
    $meta = Get-Content -LiteralPath $metaPath -Raw | ConvertFrom-Json
    $exe = Join-Path $full 'myhomo.exe'
    if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
        throw "暂存目录缺少 myhomo.exe：$full"
    }
    return [pscustomobject]@{
        StageDir = $full
        Exe = $exe
        Meta = $meta
    }
}

function Invoke-StageCommand {
    if (-not $SkipBuild) {
        Write-Host "构建 myhomo 与 myhomo-helper（$Profile）..."
        $buildArgs = @('build', '--locked', '--bin', 'myhomo', '--bin', 'myhomo-helper')
        if ($Profile -eq 'release') { $buildArgs += '--release' }
        Push-Location $RepoRoot
        try {
            & cargo @buildArgs
            if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（退出码 $LASTEXITCODE）。" }
        } finally {
            Pop-Location
        }
    }

    $targetDir = Join-Path $RepoRoot "target\$Profile"
    $exe = Join-Path $targetDir 'myhomo.exe'
    $helperExe = Join-Path $targetDir 'myhomo-helper.exe'
    $helperNameFile = Join-Path $targetDir 'myhomo-helper-filename.txt'
    $kernelSource = Join-Path $RepoRoot 'resources\bin\concord.exe'
    foreach ($required in @($exe, $helperExe, $helperNameFile, $kernelSource)) {
        if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
            throw "缺少构建产物：$required"
        }
    }

    $helperName = (Get-Content -LiteralPath $helperNameFile -Raw).Trim()
    if ($helperName -notmatch '^myhomo-helper-[0-9a-f]+-[0-9a-f]+\.exe$') {
        throw "Helper 文件名不符合预期：$helperName"
    }
    $fingerprint = Get-KernelFingerprint $kernelSource
    $kernelName = "concord-$fingerprint.exe"

    if ($StageDir) {
        $stage = [IO.Path]::GetFullPath($StageDir)
    } else {
        $base = Join-Path $RepoRoot "target\tun-stage\$(Get-Date -Format 'yyyyMMdd-HHmmss')"
        $stage = $base
        $n = 2
        while (Test-Path -LiteralPath $stage) {
            $stage = "$base-$n"
            $n++
        }
    }
    if (Test-Path -LiteralPath $stage) {
        $existing = @(Get-ChildItem -LiteralPath $stage -Force -ErrorAction SilentlyContinue)
        if ($existing.Count -gt 0) {
            throw "暂存目录已存在且非空：$stage"
        }
    }
    $binDir = Join-Path $stage 'bin'
    New-Item -ItemType Directory -Force -Path $binDir | Out-Null

    $stagedExe = Join-Path $stage 'myhomo.exe'
    $stagedHelper = Join-Path $stage $helperName
    $stagedKernel = Join-Path $binDir $kernelName
    Copy-Item -LiteralPath $exe -Destination $stagedExe -Force
    Copy-Item -LiteralPath $helperExe -Destination $stagedHelper -Force
    Copy-Item -LiteralPath $kernelSource -Destination $stagedKernel -Force

    $meta = [ordered]@{
        tool         = 'myhomo-tun-verify-stage'
        version      = $ToolVersion
        createdAt    = (Get-Date).ToString('o')
        gitHead      = Get-GitHead
        profile      = $Profile
        stageDir     = $stage
        exe          = $stagedExe
        exeSha256    = Get-FileSha256 $stagedExe
        helperName   = $helperName
        helperSha256 = Get-FileSha256 $stagedHelper
        kernelName   = $kernelName
        kernelSha256 = Get-FileSha256 $stagedKernel
    }
    Write-JsonFile -Path (Join-Path $stage 'stage.json') -Value $meta

    $latestDir = Split-Path -Parent $LatestStageFile
    New-Item -ItemType Directory -Force -Path $latestDir | Out-Null
    Write-JsonFile -Path $LatestStageFile -Value ([ordered]@{
        stageDir  = $stage
        profile   = $Profile
        createdAt = $meta.createdAt
        gitHead   = $meta.gitHead
    })

    Write-Host "STAGE_DIR=$stage"
    Write-Host "STAGE_EXE=$stagedExe"
    Write-Host "STAGE_HELPER=$stagedHelper"
    Write-Host "STAGE_KERNEL=$stagedKernel"
}

function Get-DecodedUiText {
    param([string]$Text)
    if (-not $Text) { return '' }
    return [regex]::Replace($Text, '\\u([0-9a-fA-F]{4})', {
            param($match)
            [string][char][Convert]::ToInt32($match.Groups[1].Value, 16)
        })
}

function Invoke-Winapp {
    param(
        [Parameter(Mandatory)][AllowEmptyString()][string[]]$Arguments,
        [switch]$AllowFailure
    )
    $output = & winapp @Arguments 2>&1
    $code = $LASTEXITCODE
    $text = ($output | ForEach-Object { "$_" }) -join "`n"
    if ($code -ne 0 -and -not $AllowFailure) {
        throw "winapp $($Arguments -join ' ') 失败（退出码 $code）：$text"
    }
    return [pscustomobject]@{ ExitCode = $code; Text = $text }
}

function Expand-UiNodes {
    param(
        $Node,
        [System.Collections.Generic.List[object]]$Out
    )
    if ($null -eq $Node) { return }
    if ($Node.PSObject.Properties['type']) { $Out.Add($Node) }
    $childrenProp = $Node.PSObject.Properties['children']
    if ($null -ne $childrenProp -and $null -ne $childrenProp.Value) {
        foreach ($child in @($childrenProp.Value)) {
            Expand-UiNodes -Node $child -Out $Out
        }
    }
}

function Get-UiProperty {
    param(
        $Object,
        [Parameter(Mandatory)][string]$Name
    )
    if ($null -eq $Object) { return $null }
    $prop = $Object.PSObject.Properties[$Name]
    if ($null -eq $prop) { return $null }
    return $prop.Value
}

function Find-UiSelector {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$Name,
        [string[]]$Types = @(),
        [int]$Index = 0
    )
    $result = Invoke-Winapp -Arguments @('ui', 'inspect', '-a', "$AppPid", '--json', '--depth', '12') -AllowFailure
    if ($result.ExitCode -ne 0) { return $null }
    try {
        $tree = $result.Text | ConvertFrom-Json
    } catch {
        return $null
    }
    $nodes = [System.Collections.Generic.List[object]]::new()
    $windowsProp = $tree.PSObject.Properties['windows']
    if ($null -eq $windowsProp -or $null -eq $windowsProp.Value) { return $null }
    foreach ($window in @($windowsProp.Value)) {
        $elementsProp = $window.PSObject.Properties['elements']
        if ($null -eq $elementsProp -or $null -eq $elementsProp.Value) { continue }
        foreach ($element in @($elementsProp.Value)) {
            Expand-UiNodes -Node $element -Out $nodes
        }
    }
    $candidates = @($nodes | Where-Object {
            (Get-UiProperty $_ 'name') -eq $Name -and
            (Get-UiProperty $_ 'selector') -and
            (Get-UiProperty $_ 'isEnabled') -ne $false -and
            (Get-UiProperty $_ 'isOffscreen') -ne $true
        })
    $selected = $candidates
    if ($Types.Count -gt 0) {
        foreach ($type in $Types) {
            $typed = @($candidates | Where-Object { (Get-UiProperty $_ 'type') -eq $type })
            if ($typed.Count -gt 0) {
                $selected = $typed
                break
            }
        }
    }
    if ($Index -lt 0 -or $Index -ge $selected.Count) { return $null }
    return [string](Get-UiProperty $selected[$Index] 'selector')
}

function Focus-AppWindow {
    param([Parameter(Mandatory)][int]$AppPid)
    if (-not ('TunVerifyFocus' -as [type])) {
        Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class TunVerifyFocus {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
}
"@
    }
    $process = Get-Process -Id $AppPid -ErrorAction SilentlyContinue
    if (-not $process) { return $false }
    $handle = $process.MainWindowHandle
    if ($handle -eq [IntPtr]::Zero) { return $false }
    if ([TunVerifyFocus]::GetForegroundWindow() -eq $handle) { return $true }
    $rect = [TunVerifyFocus+RECT]::new()
    if (-not [TunVerifyFocus]::GetWindowRect($handle, [ref]$rect)) { return $false }
    $x = [Math]::Max(4, [Math]::Min($rect.Left + 1200, $rect.Right - 12))
    $y = [Math]::Max(4, [Math]::Min($rect.Top + 220, $rect.Bottom - 12))
    [void][TunVerifyFocus]::SetCursorPos($x, $y)
    [TunVerifyFocus]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero)
    [TunVerifyFocus]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 250
    return ([TunVerifyFocus]::GetForegroundWindow() -eq $handle)
}

function Invoke-UiSelector {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$Selector
    )
    $result = Invoke-Winapp -Arguments @('ui', 'invoke', $Selector, '-a', "$AppPid") -AllowFailure
    if ($result.ExitCode -ne 0) {
        $null = Focus-AppWindow -AppPid $AppPid
        $result = Invoke-Winapp -Arguments @('ui', 'click', $Selector, '-a', "$AppPid") -AllowFailure
    }
    if ($result.ExitCode -ne 0) {
        throw "无法操作 UI 选择器 [$Selector]：$($result.Text)"
    }
}

function Invoke-UiButton {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$Label,
        [int]$Index = 0
    )
    $selector = Find-UiSelector -AppPid $AppPid -Name $Label -Index $Index
    $target = if ($selector) { $selector } else { $Label }
    Invoke-UiSelector -AppPid $AppPid -Selector $target
}

function Set-UiSwitchByAutomation {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$Label,
        [Parameter(Mandatory)][bool]$On
    )
    try {
        Add-Type -AssemblyName UIAutomationClient
        Add-Type -AssemblyName UIAutomationTypes
    } catch {
        return $null
    }
    try {
        $root = [System.Windows.Automation.AutomationElement]::RootElement
        $titleCondition = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::NameProperty, 'myhomo')
        $windows = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $titleCondition)
        if ($windows.Count -eq 0) {
            $procCondition = New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::ProcessIdProperty, $AppPid)
            $windows = $root.FindAll([System.Windows.Automation.TreeScope]::Children, $procCondition)
        }
        $nameCondition = New-Object System.Windows.Automation.PropertyCondition(
            [System.Windows.Automation.AutomationElement]::NameProperty, $Label)
        $desired = if ($On) {
            [System.Windows.Automation.ToggleState]::On
        } else {
            [System.Windows.Automation.ToggleState]::Off
        }
        foreach ($window in $windows) {
            $elements = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $nameCondition)
            foreach ($element in $elements) {
                if ($element.Current.ControlType -ne [System.Windows.Automation.ControlType]::Button) { continue }
                if (-not $element.Current.IsEnabled -or $element.Current.IsOffscreen) { continue }
                $toggle = $null
                if ($element.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
                    if ($toggle.Current.ToggleState -ne $desired) { $toggle.Toggle() }
                    return [pscustomobject]@{ ExitCode = 0; Text = "toggled [$Label] to $On via UIA TogglePattern" }
                }
                $invoke = $null
                if ($element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
                    $invoke.Invoke()
                    return [pscustomobject]@{ ExitCode = 0; Text = "invoked [$Label] via UIA InvokePattern" }
                }
            }
        }
        return [pscustomobject]@{ ExitCode = 1; Text = "未找到可切换的 [$Label] 开关（不可用或不在界面中）" }
    } catch {
        return [pscustomobject]@{ ExitCode = 1; Text = "UIA 切换 [$Label] 失败：$($_.Exception.Message)" }
    }
}

function Set-UiSwitch {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$Label,
        [Parameter(Mandatory)][bool]$On
    )
    $automation = Set-UiSwitchByAutomation -AppPid $AppPid -Label $Label -On $On
    if ($null -ne $automation) { return $automation }
    $selector = Find-UiSelector -AppPid $AppPid -Name $Label -Types @('Switch', 'CheckBox', 'Button')
    $target = if ($selector) { $selector } else { $Label }
    $action = if ($On) { 'toggle-on' } else { 'toggle-off' }
    $result = Invoke-Winapp -Arguments @('ui', 'invoke', $target, '-a', "$AppPid", '--action', $action) -AllowFailure
    if ($result.ExitCode -ne 0) {
        $result = Invoke-Winapp -Arguments @('ui', 'invoke', $target, '--type', 'Switch', '-a', "$AppPid", '--action', $action) -AllowFailure
    }
    if ($result.ExitCode -ne 0) {
        $result = Invoke-Winapp -Arguments @('ui', 'click', $target, '-a', "$AppPid") -AllowFailure
    }
    return $result
}

function Wait-UiText {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string[]]$Texts,
        [int]$TimeoutMs = 5000
    )
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    do {
        $result = Invoke-Winapp -Arguments @('ui', 'inspect', '-a', "$AppPid", '--json', '--depth', '12') -AllowFailure
        if ($result.ExitCode -eq 0) {
            $decoded = Get-DecodedUiText $result.Text
            foreach ($text in $Texts) {
                if ($decoded.Contains($text) -or $result.Text.Contains($text)) { return $text }
            }
        }
        Start-Sleep -Milliseconds 150
    } while ((Get-Date) -lt $deadline)
    throw "UI 在 ${TimeoutMs}ms 内未出现文本：$($Texts -join ' | ')"
}

function Save-UiProof {
    param(
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$Directory,
        [Parameter(Mandatory)][string]$Name
    )
    $inspect = Invoke-Winapp -Arguments @('ui', 'inspect', '-a', "$AppPid", '--json', '--depth', '12') -AllowFailure
    if ($inspect.ExitCode -eq 0) {
        Set-Content -LiteralPath (Join-Path $Directory "$Name.uia.json") -Value $inspect.Text -Encoding utf8
    }
    $shot = Join-Path $Directory "$Name.png"
    $capture = Invoke-Winapp -Arguments @('ui', 'screenshot', '-a', "$AppPid", '--output', $shot) -AllowFailure
    if ($capture.ExitCode -ne 0) {
        throw "截图失败 [$Name]：$($capture.Text)"
    }
}

function Yield-UiTurn {
    if ($env:WINAPP_UI_WORKFLOW_ID) {
        $null = Invoke-Winapp -Arguments @('ui', 'yield') -AllowFailure
    }
}

function Navigate-Home {
    param([Parameter(Mandatory)][int]$AppPid)
    Invoke-UiButton -AppPid $AppPid -Label '首页'
    $null = Wait-UiText -AppPid $AppPid -Texts @('启动内核', '重启内核', '运行概况') -TimeoutMs 5000
}

function Navigate-SystemIntegration {
    param([Parameter(Mandatory)][int]$AppPid)
    Invoke-UiButton -AppPid $AppPid -Label '设置'
    $null = Wait-UiText -AppPid $AppPid -Texts @('系统集成') -TimeoutMs 5000
    Invoke-UiButton -AppPid $AppPid -Label '系统集成'
    $null = Wait-UiText -AppPid $AppPid -Texts @('TUN 模式') -TimeoutMs 5000
}

function Get-KernelRaw {
    param(
        [Parameter(Mandatory)][string]$Path,
        [int]$TimeoutSec = 2
    )
    $response = Invoke-WebRequest `
        -Uri "http://127.0.0.1:$KernelPort$Path" `
        -Headers @{ Authorization = "Bearer $KernelSecret" } `
        -TimeoutSec $TimeoutSec `
        -NoProxy `
        -UseBasicParsing
    return [string]$response.Content
}

function Wait-KernelReady {
    param(
        [int]$TimeoutMs = 20000,
        [string]$Context = '内核'
    )
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    $lastError = ''
    do {
        try {
            $raw = Get-KernelRaw -Path '/version' -TimeoutSec 1
            return $raw
        } catch {
            $lastError = $_.Exception.Message
            Start-Sleep -Milliseconds 100
        }
    } while ((Get-Date) -lt $deadline)
    throw "$Context 在 ${TimeoutMs}ms 内未就绪：$lastError"
}

function Save-KernelJson {
    param(
        [Parameter(Mandatory)][string]$Path,
        [Parameter(Mandatory)][string]$Destination
    )
    $raw = Get-KernelRaw -Path $Path
    Set-Content -LiteralPath $Destination -Value $raw -Encoding utf8
    return ($raw | ConvertFrom-Json)
}

function Get-TunEnabled {
    param($Configs)
    $tunProp = $Configs.PSObject.Properties['tun']
    if ($null -eq $tunProp -or $null -eq $tunProp.Value) { return $null }
    $enableProp = $tunProp.Value.PSObject.Properties['enable']
    if ($null -eq $enableProp) { return $null }
    return [bool]$enableProp.Value
}

function Get-Adapters {
    return @(Get-NetAdapter -IncludeHidden -ErrorAction Stop |
        Select-Object Name, InterfaceDescription, Status, ifIndex, MacAddress)
}

function Save-Adapters {
    param([Parameter(Mandatory)][string]$Path)
    $adapters = @(Get-Adapters)
    Write-JsonFile -Path $Path -Value ([ordered]@{
        capturedAt = (Get-Date).ToString('o')
        adapters   = $adapters
    }) -Depth 6
    return $adapters
}

function Find-NewTunAdapter {
    param(
        [Parameter(Mandatory)][object[]]$Before,
        [Parameter(Mandatory)][object[]]$After
    )
    $beforeNames = @($Before | ForEach-Object { [string]$_.Name })
    $new = @($After | Where-Object { $beforeNames -notcontains [string]$_.Name })
    $wintun = @($new | Where-Object { [string]$_.InterfaceDescription -like '*Wintun*' })
    if ($wintun.Count -gt 0) { return $wintun[0] }
    if ($new.Count -gt 0) { return $new[0] }
    return $null
}

function Wait-TunAdapter {
    param(
        [Parameter(Mandatory)][object[]]$Before,
        [int]$TimeoutMs = 15000
    )
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    do {
        $now = @(Get-Adapters)
        $found = Find-NewTunAdapter -Before $Before -After $now
        if ($null -ne $found) {
            return [pscustomobject]@{ Adapter = $found; Adapters = $now }
        }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $deadline)
    throw "TUN 网卡在 ${TimeoutMs}ms 内未出现。"
}

function Get-HelperService {
    $svc = Get-Service -Name $HelperServiceName -ErrorAction SilentlyContinue
    if ($null -eq $svc) {
        return [ordered]@{ exists = $false }
    }
    $cim = Get-CimInstance Win32_Service -Filter "Name='$HelperServiceName'" -ErrorAction SilentlyContinue
    return [ordered]@{
        exists     = $true
        status     = [string]$svc.Status
        startType  = if ($null -ne $cim) { [string]$cim.StartMode } else { '' }
        pathName   = if ($null -ne $cim) { [string]$cim.PathName } else { '' }
        processId  = if ($null -ne $cim) { [int]$cim.ProcessId } else { 0 }
    }
}

function Save-HelperService {
    param([Parameter(Mandatory)][string]$Path)
    $state = Get-HelperService
    Write-JsonFile -Path $Path -Value $state -Depth 5
    return $state
}

function Wait-HelperService {
    param(
        [Parameter(Mandatory)][bool]$Present,
        [int]$TimeoutMs = 10000
    )
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    do {
        $state = Get-HelperService
        if ($state.exists -eq $Present) { return $state }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $deadline)
    throw "等待 $HelperServiceName $(if ($Present) { '出现' } else { '消失' }) 超时。"
}

function Get-HelperLogTail {
    if (-not (Test-Path -LiteralPath $HelperLogPath -PathType Leaf)) { return '' }
    try {
        return (Get-Content -LiteralPath $HelperLogPath -Tail 20 -ErrorAction Stop) -join " | "
    } catch {
        return ''
    }
}

function Invoke-HelperCli {
    param(
        [Parameter(Mandatory)][string]$Exe,
        [Parameter(Mandatory)][string[]]$Arguments
    )
    $quoted = @($Arguments | ForEach-Object { Quote-WinArg ([string]$_) }) -join ' '
    $process = Start-Process -FilePath $Exe -ArgumentList $quoted -Wait -PassThru -WindowStyle Hidden
    if ($process.ExitCode -ne 0) {
        $tail = Get-HelperLogTail
        throw "Helper CLI 失败（退出码 $($process.ExitCode)）：$($Arguments -join ' ')；日志：$tail"
    }
}

function Install-HelperForApp {
    param(
        [Parameter(Mandatory)]$Stage,
        [Parameter(Mandatory)][int]$AppPid,
        [Parameter(Mandatory)][string]$DataDir
    )
    Invoke-HelperCli -Exe $Stage.Exe -Arguments @(
        '--install-helper', '--owner-pid', "$AppPid", '--data-dir', $DataDir
    )
    $script:ChangedHelperService = $true
    return Wait-HelperService -Present $true
}

function Uninstall-HelperViaCli {
    param([Parameter(Mandatory)]$Stage)
    Invoke-HelperCli -Exe $Stage.Exe -Arguments @('--uninstall-helper')
    return Wait-HelperService -Present $false
}

function Stop-HelperService {
    $state = Get-HelperService
    if (-not $state.exists -or $state.status -eq 'Stopped') {
        return $state
    }
    & sc.exe stop $HelperServiceName | Out-Null
    $deadline = (Get-Date).AddSeconds(10)
    do {
        $state = Get-HelperService
        if (-not $state.exists -or $state.status -eq 'Stopped') { return $state }
        Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $deadline)
    throw "无法停止 $HelperServiceName，当前状态：$($state.status)"
}

function Remove-HelperServiceForFailureCheck {
    $state = Stop-HelperService
    if ($state.exists) {
        & sc.exe delete $HelperServiceName | Out-Null
        $deleteCode = $LASTEXITCODE
        if ($deleteCode -notin @(0, 1060, 1072)) {
            throw "sc.exe delete 失败（退出码 $deleteCode）。"
        }
        return Wait-HelperService -Present $false
    }
    return $state
}

function Copy-SettingsSnapshot {
    param(
        [Parameter(Mandatory)]$Run,
        [Parameter(Mandatory)][string]$Name
    )
    if (Test-Path -LiteralPath $Run.SettingsPath -PathType Leaf) {
        Copy-Item -LiteralPath $Run.SettingsPath -Destination (Join-Path $Run.TunArtifactsDir $Name) -Force
    }
}

function Copy-RunEvidence {
    param(
        [Parameter(Mandatory)]$Run,
        [Parameter(Mandatory)][string]$Directory
    )
    foreach ($name in @('concord.log', 'runtime.yaml', 'settings.json')) {
        $source = Join-Path $Run.DataDir $name
        if (Test-Path -LiteralPath $source -PathType Leaf) {
            Copy-Item -LiteralPath $source -Destination (Join-Path $Directory $name) -Force
        }
    }
    if (Test-Path -LiteralPath $HelperLogPath -PathType Leaf) {
        Copy-Item -LiteralPath $HelperLogPath -Destination (Join-Path $Directory 'helper.log') -Force
    }
}

function Wait-SettingsTun {
    param(
        [Parameter(Mandatory)][string]$SettingsPath,
        [Parameter(Mandatory)][bool]$Expected,
        [int]$TimeoutMs = 3000
    )
    $deadline = (Get-Date).AddMilliseconds($TimeoutMs)
    do {
        try {
            $settings = Get-Content -LiteralPath $SettingsPath -Raw | ConvertFrom-Json
            if ([bool]$settings.tun -eq $Expected) { return }
        } catch { }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)
    throw "settings.json 的 tun 未在 ${TimeoutMs}ms 内变为 $Expected。"
}

function Set-AppWindowReachable {
    param([Parameter(Mandatory)][int]$AppPid)
    Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class TunVerifyWindow {
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int X, int Y, int nWidth, int nHeight, bool bRepaint);
}
"@
    $width = [TunVerifyWindow]::GetSystemMetrics(0)
    $height = [TunVerifyWindow]::GetSystemMetrics(1)
    $top = -80
    $deadline = (Get-Date).AddSeconds(5)
    do {
        $process = Get-Process -Id $AppPid -ErrorAction SilentlyContinue
        if (-not $process) { throw "等待 myhomo 主窗口时进程已退出：$AppPid" }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
            $null = [TunVerifyWindow]::MoveWindow(
                $process.MainWindowHandle, 0, $top, $width, $height - $top, $true)
            Start-Sleep -Milliseconds 200
            return
        }
        Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)
    throw "等待 myhomo 主窗口超时：$AppPid"
}

function Assert-PortsFree {
    $busy = @()
    try {
        $busy = @(Get-NetTCPConnection -State Listen -ErrorAction Stop |
            Where-Object { $_.LocalPort -in @($MixedPort, $KernelPort) })
    } catch {
        Write-Warning "无法预检端口占用：$($_.Exception.Message)"
    }
    if ($busy.Count -gt 0) {
        $ports = ($busy | Select-Object -ExpandProperty LocalPort -Unique) -join ', '
        throw "隔离验证端口已被占用：$ports"
    }
}

function Start-IsolatedApp {
    param(
        [Parameter(Mandatory)]$Stage,
        [Parameter(Mandatory)][string]$Label,
        [switch]$SeedTun
    )
    Assert-PortsFree
    $run = $RunDir
    if (-not $run) {
        $base = Join-Path $env:USERPROFILE "myhomo-verify-runs\tun-$Label-$(Get-Date -Format 'yyyyMMdd-HHmmss')"
        $run = $base
        $n = 2
        while (Test-Path -LiteralPath $run) {
            $run = "$base-$n"
            $n++
        }
    }
    $runFull = [IO.Path]::GetFullPath($run)

    $launchArgs = @(
        '-NoProfile', '-File', $VerifyScript, 'launch',
        '-RunDir', $runFull, '-Exe', $Stage.Exe, '-SkipBuild'
    )
    if ($SeedTun) { $launchArgs += '-SeedTun' }
    $output = & pwsh @launchArgs 2>&1
    $code = $LASTEXITCODE
    $text = ($output | ForEach-Object { "$_" }) -join "`n"
    if ($code -ne 0) {
        throw "隔离启动失败（退出码 $code）：$text"
    }
    if ($text -notmatch '(?m)^PID=(\d+)\r?$') {
        throw "无法从 verify-myhomo 输出解析 PID：$text"
    }
    $appPid = [int]$Matches[1]
    Set-AppWindowReachable -AppPid $appPid
    $null = Focus-AppWindow -AppPid $appPid
    $metaPath = Join-Path $runFull 'run.json'
    if (-not (Test-Path -LiteralPath $metaPath -PathType Leaf)) {
        throw "隔离启动后缺少 run.json：$metaPath"
    }
    $meta = Get-Content -LiteralPath $metaPath -Raw | ConvertFrom-Json
    $settingsPath = [string]$meta.settings
    $dataDir = Split-Path -Parent $settingsPath
    $tunArtifacts = Join-Path $runFull 'artifacts\tun'
    New-Item -ItemType Directory -Force -Path $tunArtifacts | Out-Null

    $script:AppPid = $appPid
    $env:WINAPP_UI_WORKFLOW_ID = "verify-tun-$appPid"

    $runInfo = [pscustomobject]@{
        RunDir          = $runFull
        AppPid          = $appPid
        AppData         = [string]$meta.appdata
        DataDir         = $dataDir
        SettingsPath    = $settingsPath
        ArtifactsDir    = [string]$meta.artifacts
        TunArtifactsDir = $tunArtifacts
        Exe             = [string]$meta.exe
        ExeSha256       = [string]$meta.exeSha256
        GitHead         = [string]$meta.gitHead
    }
    $script:RunInfo = $runInfo
    return $runInfo
}

function Stop-IsolatedApp {
    param([Parameter(Mandatory)]$Run)
    $output = & pwsh -NoProfile -File $VerifyScript stop -RunDir $Run.RunDir 2>&1
    $code = $LASTEXITCODE
    $text = ($output | ForEach-Object { "$_" }) -join "`n"
    if ($code -ne 0) {
        throw "隔离清理失败（退出码 $code）：$text"
    }
    $script:AppPid = 0
}

function Invoke-Cleanup {
    $errors = @()
    if ($script:AppPid -ne 0 -and $script:RunInfo) {
        try {
            Stop-IsolatedApp -Run $script:RunInfo
        } catch {
            $errors += $_.Exception.Message
        }
    }
    if ($script:ChangedHelperService -and $script:Stage) {
        try {
            $state = Get-HelperService
            if ($state.exists) {
                $null = Uninstall-HelperViaCli -Stage $script:Stage
            }
        } catch {
            $errors += $_.Exception.Message
        }
    }
    if ($script:HelperMovedFrom -and $script:HelperMovedTo) {
        try {
            if (Test-Path -LiteralPath $script:HelperMovedTo -PathType Leaf) {
                Move-Item -LiteralPath $script:HelperMovedTo -Destination $script:HelperMovedFrom -Force
            }
        } catch {
            $errors += "恢复 Helper 文件失败：$($_.Exception.Message)"
        }
    }
    if ($errors.Count -gt 0) {
        throw ($errors -join '；')
    }
}

function Invoke-SmokeCommand {
    $stage = Resolve-Stage
    $script:Stage = $stage
    $run = Start-IsolatedApp -Stage $stage -Label 'smoke'
    $artifacts = $run.TunArtifactsDir

    Save-HelperService -Path (Join-Path $artifacts 'helper-service-before.json') | Out-Null
    $adaptersBefore = Save-Adapters -Path (Join-Path $artifacts 'adapters-before.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name 'smoke-before'

    $null = Wait-UiText -AppPid $run.AppPid -Texts @('启动内核') -TimeoutMs 5000
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Invoke-UiButton -AppPid $run.AppPid -Label '启动内核'
    $versionRaw = Wait-KernelReady -TimeoutMs $StartTimeoutMs -Context 'smoke 内核'
    $sw.Stop()
    $startMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)

    Set-Content -LiteralPath (Join-Path $artifacts 'api-version.json') -Value $versionRaw -Encoding utf8
    $configs = Save-KernelJson -Path '/configs' -Destination (Join-Path $artifacts 'api-configs.json')
    $tunEnabled = Get-TunEnabled $configs
    $adaptersAfter = Save-Adapters -Path (Join-Path $artifacts 'adapters-after.json')
    $helperAfter = Save-HelperService -Path (Join-Path $artifacts 'helper-service-after.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name 'smoke-after'
    $null = Wait-UiText -AppPid $run.AppPid -Texts @('重启内核', '运行概况') -TimeoutMs 5000
    Copy-RunEvidence -Run $run -Directory $artifacts

    Stop-IsolatedApp -Run $run
    Yield-UiTurn

    $result = [ordered]@{
        tool        = 'myhomo-tun-verify-smoke'
        version     = $ToolVersion
        completedAt = (Get-Date).ToString('o')
        runDir      = $run.RunDir
        appPid      = $run.AppPid
        exeSha256   = $run.ExeSha256
        gitHead     = $run.GitHead
        timings     = [ordered]@{ kernel_start_ms = $startMs }
        kernel      = [ordered]@{ version = ($versionRaw | ConvertFrom-Json); tunEnabled = $tunEnabled }
        helper      = $helperAfter
        adapters    = [ordered]@{ before = $adaptersBefore.Count; after = $adaptersAfter.Count }
        artifacts   = $artifacts
    }
    Write-JsonFile -Path (Join-Path $artifacts 'smoke.json') -Value $result
    Write-Host "SMOKE OK: kernel ready in ${startMs}ms; TUN enabled=$tunEnabled"
    Write-Host "SMOKE_JSON=$(Join-Path $artifacts 'smoke.json')"
}

function Invoke-MissingHelperKernelCheck {
    param(
        [Parameter(Mandatory)]$Run,
        [Parameter(Mandatory)]$Stage
    )
    $artifacts = $Run.TunArtifactsDir
    $null = Remove-HelperServiceForFailureCheck
    Save-HelperService -Path (Join-Path $artifacts 'helper-service-removed.json') | Out-Null

    Navigate-Home -AppPid $Run.AppPid
    $inspect = Invoke-Winapp -Arguments @('ui', 'inspect', '-a', "$($Run.AppPid)", '--json', '--depth', '12')
    $inspectText = Get-DecodedUiText $inspect.Text
    $label = if ($inspectText.Contains('重启内核')) { '重启内核' } else { '启动内核' }
    Invoke-UiButton -AppPid $Run.AppPid -Label $label

    $failureText = Wait-UiText -AppPid $Run.AppPid -Texts @(
        'TUN 模式需要 Helper 服务',
        'Helper 服务与当前内核或应用不匹配',
        '内核启动失败'
    ) -TimeoutMs 10000
    Save-UiProof -AppPid $Run.AppPid -Directory $artifacts -Name '09-missing-helper-kernel-blocked'
    return $failureText
}

function Invoke-BaselineCommand {
    Assert-Administrator
    $stage = Resolve-Stage
    $script:Stage = $stage

    $initialService = Save-HelperService -Path (Join-Path $stage.StageDir 'baseline-helper-before.json')
    if ($initialService.exists) {
        throw "baseline 要求开始时不存在 $HelperServiceName；请使用干净的一次性环境。"
    }
    $run = Start-IsolatedApp -Stage $stage -Label 'baseline'
    $artifacts = $run.TunArtifactsDir

    $null = Save-Adapters -Path (Join-Path $artifacts '01-adapters-before.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '01-launch'
    Copy-SettingsSnapshot -Run $run -Name 'settings-initial.json'

    Navigate-SystemIntegration -AppPid $run.AppPid
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '02-system-integration'

    $toggleRejected = $false
    try {
        $toggleResult = Set-UiSwitch -AppPid $run.AppPid -Label 'TUN 模式' -On $true
        if ($toggleResult.ExitCode -ne 0) { $toggleRejected = $true }
    } catch {
        $toggleRejected = $true
    }
    Start-Sleep -Milliseconds 300
    $settingsAfterToggleAttempt = Get-Content -LiteralPath $run.SettingsPath -Raw | ConvertFrom-Json
    $toggleBlocked = (-not [bool]$settingsAfterToggleAttempt.tun)
    Copy-SettingsSnapshot -Run $run -Name 'settings-after-blocked-toggle.json'
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '03-tun-toggle-without-helper'

    $bypassRow = Find-UiSelector -AppPid $run.AppPid -Name '排除域名' -Types @('Button')
    if (-not $bypassRow) { throw '找不到“排除域名”设置行。' }
    Invoke-UiSelector -AppPid $run.AppPid -Selector $bypassRow
    $null = Wait-UiText -AppPid $run.AppPid -Texts @('取消') -TimeoutMs 5000
    $bypassSelector = Find-UiSelector -AppPid $run.AppPid -Name '排除域名' -Types @('Edit')
    if (-not $bypassSelector) { throw '找不到“排除域名”对话框输入框。' }
    $setBypass = Invoke-Winapp -Arguments @('ui', 'set-value', $bypassSelector, '', '-a', "$($run.AppPid)") -AllowFailure
    if ($setBypass.ExitCode -ne 0) { throw "无法清空 [排除域名] 输入框：$($setBypass.Text)" }
    $saveSelector = Find-UiSelector -AppPid $run.AppPid -Name '保存' -Types @('Button')
    if (-not $saveSelector) { throw '找不到系统代理排除域名对话框的保存按钮。' }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Invoke-UiSelector -AppPid $run.AppPid -Selector $saveSelector
    $null = Wait-UiText -AppPid $run.AppPid -Texts @('排除域名不能为空') -TimeoutMs $NotifyTimeoutMs
    $sw.Stop()
    $notificationMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '04-notification-visible'
    Invoke-UiButton -AppPid $run.AppPid -Label '取消'
    Yield-UiTurn

    Navigate-Home -AppPid $run.AppPid
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '05-home-before-start'
    $startSelector = Find-UiSelector -AppPid $run.AppPid -Name '启动内核'
    if (-not $startSelector) { throw '找不到“启动内核”按钮。' }
    $sw.Restart()
    Invoke-UiSelector -AppPid $run.AppPid -Selector $startSelector
    $versionRaw = Wait-KernelReady -TimeoutMs $StartTimeoutMs -Context 'baseline 内核'
    $sw.Stop()
    $coldStartMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    Set-Content -LiteralPath (Join-Path $artifacts 'api-version.json') -Value $versionRaw -Encoding utf8
    $configsBefore = Save-KernelJson -Path '/configs' -Destination (Join-Path $artifacts '05-configs-before-tun.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '06-home-kernel-running'

    $installedService = Install-HelperForApp -Stage $stage -AppPid $run.AppPid -DataDir $run.DataDir
    Save-HelperService -Path (Join-Path $artifacts '07-helper-service-installed.json') | Out-Null

    Navigate-Home -AppPid $run.AppPid
    Start-Sleep -Milliseconds 300
    Navigate-SystemIntegration -AppPid $run.AppPid
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '07-system-integration-helper-ready'

    $toggleOn = Set-UiSwitch -AppPid $run.AppPid -Label 'TUN 模式' -On $true
    if ($toggleOn.ExitCode -ne 0) {
        throw "Helper 就绪后无法打开 TUN 开关：$($toggleOn.Text)"
    }
    Wait-SettingsTun -SettingsPath $run.SettingsPath -Expected $true -TimeoutMs 3000
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '08-tun-toggle-on'
    Copy-SettingsSnapshot -Run $run -Name 'settings-after-tun-on.json'

    $configsAfterToggle = Save-KernelJson -Path '/configs' -Destination (Join-Path $artifacts '08-configs-after-toggle.json')
    $liveTunBeforeRestart = Get-TunEnabled $configsAfterToggle
    $manualRestartRequired = -not [bool]$liveTunBeforeRestart

    Navigate-Home -AppPid $run.AppPid
    $adaptersBeforeRestart = Save-Adapters -Path (Join-Path $artifacts '09-adapters-before-restart.json')
    $restartSelector = Find-UiSelector -AppPid $run.AppPid -Name '重启内核'
    if (-not $restartSelector) { throw '找不到“重启内核”按钮。' }
    $sw.Restart()
    Invoke-UiSelector -AppPid $run.AppPid -Selector $restartSelector
    $adapterResult = Wait-TunAdapter -Before $adaptersBeforeRestart -TimeoutMs $TunTimeoutMs
    $sw.Stop()
    $tunReadyMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    $null = Wait-KernelReady -TimeoutMs $StartTimeoutMs -Context 'baseline TUN 内核'
    $configsAfterRestart = Save-KernelJson -Path '/configs' -Destination (Join-Path $artifacts '10-configs-after-restart.json')
    $tunEnabledAfterRestart = Get-TunEnabled $configsAfterRestart
    if ($tunEnabledAfterRestart -ne $true) {
        throw "重启后 /configs 未报告 tun.enable=true，实测值：$tunEnabledAfterRestart"
    }
    $null = Save-Adapters -Path (Join-Path $artifacts '10-adapters-after-restart.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '10-tun-running'
    Copy-SettingsSnapshot -Run $run -Name 'settings-after-tun-running.json'

    $failureText = Invoke-MissingHelperKernelCheck -Run $run -Stage $stage
    Copy-SettingsSnapshot -Run $run -Name 'settings-after-helper-removed.json'
    Copy-RunEvidence -Run $run -Directory $artifacts

    Stop-IsolatedApp -Run $run
    Yield-UiTurn

    $timings = [ordered]@{
        cold_start_direct_ms = $coldStartMs
        tun_ready_ms         = $tunReadyMs
        notification_ms      = $notificationMs
    }
    Write-JsonFile -Path (Join-Path $artifacts 'timings.json') -Value $timings
    $baseline = [ordered]@{
        tool        = 'myhomo-tun-verify-baseline'
        version     = $ToolVersion
        recordedAt  = (Get-Date).ToString('o')
        gitHead     = $run.GitHead
        stageDir    = $stage.StageDir
        runDir      = $run.RunDir
        exeSha256   = $run.ExeSha256
        timings     = $timings
        observations = [ordered]@{
            helperInitiallyPresent       = $initialService.exists
            helperInstalledForBaseline   = $installedService.exists
            toggleRejectedWithoutHelper  = $toggleRejected
            toggleBlockedWithoutHelper   = $toggleBlocked
            toggleRequiresManualRestart  = $manualRestartRequired
            liveTunBeforeRestart         = $liveTunBeforeRestart
            missingHelperBlocksKernel    = $true
            missingHelperFailureText     = $failureText
        }
        tunAdapter = $adapterResult.Adapter
        artifacts  = [ordered]@{
            directory = $artifacts
            baseline  = (Join-Path $artifacts 'baseline.json')
            timings   = (Join-Path $artifacts 'timings.json')
        }
    }
    Write-JsonFile -Path (Join-Path $artifacts 'baseline.json') -Value $baseline
    Write-Host "BASELINE OK: cold_start_direct_ms=$coldStartMs tun_ready_ms=$tunReadyMs notification_ms=$notificationMs"
    Write-Host "BASELINE_JSON=$(Join-Path $artifacts 'baseline.json')"
}

function Invoke-ScenarioStartKernel {
    param([Parameter(Mandatory)]$Run)
    $null = Wait-UiText -AppPid $Run.AppPid -Texts @('启动内核') -TimeoutMs 5000
    $selector = Find-UiSelector -AppPid $Run.AppPid -Name '启动内核'
    if (-not $selector) { throw '找不到启动内核按钮。' }
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Invoke-UiSelector -AppPid $Run.AppPid -Selector $selector
    $versionRaw = Wait-KernelReady -TimeoutMs $StartTimeoutMs -Context 'scenario 内核'
    $sw.Stop()
    $startMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    $null = Wait-UiText -AppPid $Run.AppPid -Texts @('重启内核', '运行概况') -TimeoutMs 5000
    $configs = Save-KernelJson -Path '/configs' -Destination (Join-Path $Run.TunArtifactsDir 'api-configs.json')
    Set-Content -LiteralPath (Join-Path $Run.TunArtifactsDir 'api-version.json') -Value $versionRaw -Encoding utf8
    return [pscustomobject]@{
        StartMs   = $startMs
        Configs   = $configs
        VersionRaw = $versionRaw
    }
}

function Invoke-ScenarioCommand {
    if (-not $Scenario) {
        throw 'scenario 需要 launch-missing-helper 或 launch-broken-helper。'
    }
    Assert-Administrator
    $stage = Resolve-Stage
    $script:Stage = $stage
    $initialService = Get-HelperService
    if ($initialService.exists) {
        throw "scenario 要求开始时不存在 $HelperServiceName；请使用干净的一次性环境。"
    }

    $run = Start-IsolatedApp -Stage $stage -Label $Scenario -SeedTun
    $artifacts = $run.TunArtifactsDir
    $null = Save-HelperService -Path (Join-Path $artifacts 'helper-service-before.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '01-launch'
    Copy-SettingsSnapshot -Run $run -Name 'settings-initial.json'

    $helperInstalled = $false
    if ($Scenario -eq 'launch-broken-helper') {
        $null = Install-HelperForApp -Stage $stage -AppPid $run.AppPid -DataDir $run.DataDir
        $helperInstalled = $true
        $null = Stop-HelperService
        $null = Save-HelperService -Path (Join-Path $artifacts 'helper-service-stopped.json')
        $helperPath = Join-Path $stage.StageDir ([string]$stage.Meta.helperName)
        if (-not (Test-Path -LiteralPath $helperPath -PathType Leaf)) {
            throw "找不到暂存的 Helper 文件：$helperPath"
        }
        $script:HelperMovedFrom = $helperPath
        $script:HelperMovedTo = "$helperPath.disabled"
        if (Test-Path -LiteralPath $script:HelperMovedTo) {
            throw "临时 Helper 文件已存在：$($script:HelperMovedTo)"
        }
        Move-Item -LiteralPath $helperPath -Destination $script:HelperMovedTo
        $null = Save-HelperService -Path (Join-Path $artifacts 'helper-service-broken.json')
    }

    $result = Invoke-ScenarioStartKernel -Run $run
    $settings = Get-Content -LiteralPath $run.SettingsPath -Raw | ConvertFrom-Json
    $tunSaved = [bool]$settings.tun
    $tunEnabled = Get-TunEnabled $result.Configs
    $null = Save-Adapters -Path (Join-Path $artifacts 'adapters-after.json')
    Save-UiProof -AppPid $run.AppPid -Directory $artifacts -Name '02-kernel-running'
    Copy-SettingsSnapshot -Run $run -Name 'settings-after-start.json'
    Copy-RunEvidence -Run $run -Directory $artifacts

    $pass = $tunSaved -and ($tunEnabled -eq $false)
    $scenarioResult = [ordered]@{
        tool            = 'myhomo-tun-verify-scenario'
        version         = $ToolVersion
        scenario        = $Scenario
        completedAt     = (Get-Date).ToString('o')
        runDir          = $run.RunDir
        exeSha256       = $run.ExeSha256
        gitHead         = $run.GitHead
        pass            = $pass
        timings         = [ordered]@{ kernel_start_ms = $result.StartMs }
        observations    = [ordered]@{
            helperInstalledDuringScenario = $helperInstalled
            savedTun                      = $tunSaved
            effectiveTun                  = $tunEnabled
            helperAfter                   = (Get-HelperService)
        }
        artifacts       = $artifacts
    }
    Write-JsonFile -Path (Join-Path $artifacts 'scenario.json') -Value $scenarioResult
    Stop-IsolatedApp -Run $run
    Yield-UiTurn

    if (-not $pass) {
        throw "场景 $Scenario 失败：savedTun=$tunSaved effectiveTun=$tunEnabled"
    }
    Write-Host "SCENARIO OK: $Scenario savedTun=$tunSaved effectiveTun=$tunEnabled kernel_start_ms=$($result.StartMs)"
    Write-Host "SCENARIO_JSON=$(Join-Path $artifacts 'scenario.json')"
}

$exitCode = 0
try {
    Assert-TunVerifyAllowed
    switch ($Command) {
        'stage'    { Invoke-StageCommand }
        'smoke'    { Invoke-SmokeCommand }
        'baseline' { Invoke-BaselineCommand }
        'scenario' { Invoke-ScenarioCommand }
    }
} catch {
    [Console]::Error.WriteLine("FAIL: $($_.Exception.Message)")
    $exitCode = 1
} finally {
    try {
        Invoke-Cleanup
    } catch {
        [Console]::Error.WriteLine("CLEANUP FAIL: $($_.Exception.Message)")
        $exitCode = 1
    }
}
exit $exitCode
