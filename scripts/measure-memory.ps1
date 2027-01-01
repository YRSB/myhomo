<#
.SYNOPSIS
Frozen memory measurement for the myhomo UI process on Windows.

Protocol (keep this file unchanged once a baseline is recorded so every
comparison uses the same command and procedure):

  Process   myhomo.exe (UI process, guest PID recorded in run.json; the
            concord.exe kernel child is never measured)
  Metric    Windows working set (WorkingSetSize), read inside the guest with
            `tasklist.exe /FI "PID eq <guest pid>" /FO CSV /NH` ("Mem Usage" KB)
  Runs      -Runs N (default 5), each a fresh sandbox launch with the seeded
            settings and fresh guest appdata; the median of N is reported
            (the verify helper seed sets geo_data.auto_update=false so the
            launch does not download ~30 MB of geo data into memory)
  Idle      A: after `展开导航栏` is rendered, wait -IdleSettleSeconds
            (default 75: shorter settles still catch the untrimmed startup
            working set, 80.3-123.2 MB across runs; 70-80 s settles to ~80.5 MB)
  Scenario  B: expand the rail, open Subscriptions, import the local fixture
            `realistic-subscription.yaml` (64 proxies, 5 groups, 125 rules),
            open `查看与编辑配置` and wait for `配置文件内容（YAML）`, then wait
            -ScenarioSettleSeconds

Usage:
  pwsh -NoProfile -File scripts/measure-memory.ps1 -Runs 5 -OutDir target-aux/mem-runs/baseline

The script records `results.json` in -OutDir with the exe hash, git head and
script hash so a baseline can be tied to the exact binary and command.
#>
param(
    [string]$Exe = '',
    [int]$Runs = 5,
    [string]$OutDir = '',
    [int]$IdleSettleSeconds = 75,
    [int]$ScenarioSettleSeconds = 5,
    [string]$Fixture = 'realistic-subscription.yaml',
    [int]$LaunchTimeoutSeconds = 600
)

$ErrorActionPreference = 'Stop'
try { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8 } catch {}
$RepoRoot = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $RepoRoot 'target\release\myhomo.exe' }
$Exe = [IO.Path]::GetFullPath($Exe)
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "找不到可执行文件：$Exe（先构建 release：cargo build --locked --release --bin myhomo）"
}
if ($Runs -lt 1) { throw '-Runs 必须 >= 1' }
if (-not $OutDir) { $OutDir = Join-Path $RepoRoot ("target-aux\mem-runs\" + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
$OutFull = [IO.Path]::GetFullPath($OutDir)
if (-not $OutFull.StartsWith($RepoRoot, [StringComparison]::OrdinalIgnoreCase)) {
    throw "-OutDir 必须位于仓库内：$OutFull"
}
if (Test-Path -LiteralPath $OutFull) {
    $existing = @(Get-ChildItem -LiteralPath $OutFull -Force)
    if ($existing.Count -gt 0) { throw "输出目录已存在且非空：$OutFull" }
}
New-Item -ItemType Directory -Force -Path $OutFull | Out-Null

$Helper = Join-Path $RepoRoot '.agents\skills\verify-myhomo\scripts\verify-myhomo.ps1'
if (-not (Test-Path -LiteralPath $Helper -PathType Leaf)) { throw "找不到 verify helper：$Helper" }

# Merge loopback into NO_PROXY so winapp's sandbox gRPC channel works when the
# host has HTTP(S)_PROXY set. Same rule as the verify helper.
$NoProxy = @($env:NO_PROXY -split ',' | Where-Object { $_ }) + @('localhost', '127.0.0.1', '::1')
$env:NO_PROXY = ($NoProxy | Select-Object -Unique) -join ','

function Get-Sha256([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-GuestWorkingSetKb([int]$GuestPid) {
    $out = & winapp target exec sandbox -- tasklist.exe /FI "PID eq $GuestPid" /FO CSV /NH 2>&1
    if ($LASTEXITCODE -ne 0) { throw "tasklist 在沙盒内失败（exit $LASTEXITCODE）：$out" }
    $line = @($out | Where-Object { "$_" -match '^"myhomo\.exe"' }) | Select-Object -First 1
    if (-not $line) { throw "沙盒 tasklist 未找到 myhomo.exe PID $GuestPid：$out" }
    $fields = "$line" | ConvertFrom-Csv -Header image, procpid, session, sessionnum, mem
    $kb = [int64](($fields.mem -replace '[^0-9]', ''))
    if ($kb -le 0) { throw "无法解析 tasklist 内存字段：$line" }
    return $kb
}

function Invoke-GuestUi([int]$GuestPid, [string[]]$UiArgs) {
    $out = & winapp ui @UiArgs --on sandbox -a "$GuestPid" 2>&1
    $text = ($out | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or $text -match '❌|\[ERROR\]') {
        throw "winapp ui $($UiArgs -join ' ') 失败（exit $LASTEXITCODE）：$text"
    }
    return $text
}

function Get-Median([double[]]$Values) {
    $sorted = @($Values | Sort-Object)
    $n = $sorted.Count
    if ($n -eq 0) { return 0 }
    if ($n % 2 -eq 1) { return [double]$sorted[($n - 1) / 2] }
    return ([double]$sorted[$n / 2 - 1] + [double]$sorted[$n / 2]) / 2
}

$exeSha = Get-Sha256 $Exe
$scriptSha = Get-Sha256 $PSCommandPath
$helperSha = Get-Sha256 $Helper
$gitHead = ''
Push-Location $RepoRoot
try {
    $gitHead = (& git rev-parse HEAD 2>$null | Out-String).Trim()
} finally {
    Pop-Location
}
$fixturePath = Join-Path $RepoRoot ".agents\skills\verify-myhomo\fixtures\$Fixture"
if (-not (Test-Path -LiteralPath $fixturePath -PathType Leaf)) { throw "找不到 fixture：$fixturePath" }
$fixtureSha = Get-Sha256 $fixturePath

$results = [System.Collections.Generic.List[object]]::new()
$stopped = $false
try {
    for ($i = 1; $i -le $Runs; $i++) {
        $runDir = Join-Path $OutFull ("run-{0:d2}" -f $i)
        if (Test-Path -LiteralPath $runDir) { throw "run 目录已存在：$runDir" }
        Write-Host "=== run $i/$Runs : launch $Exe"
        $launchOut = & pwsh -NoProfile -File $Helper launch -Exe $Exe -SkipBuild -RunDir $runDir 2>&1
        if ($LASTEXITCODE -ne 0) { throw "launch 失败：$($launchOut | Out-String)" }
        $meta = Get-Content -LiteralPath (Join-Path $runDir 'run.json') -Raw | ConvertFrom-Json
        $guestPid = [int]$meta.pid
        $env:WINAPP_UI_WORKFLOW_ID = [string]$meta.workflowId
        Write-Host "    pid=$guestPid waiting for rendered home page"
        # The title appears before GPUI finishes its first render; wait for a
        # rendered control so the idle timepoint is a rendered idle window.
        Invoke-GuestUi $guestPid @('wait-for', '展开导航栏', '--timeout', '60000') | Out-Null
        Write-Host "    idle-settle=${IdleSettleSeconds}s"
        Start-Sleep -Seconds $IdleSettleSeconds
        $idleKb = Get-GuestWorkingSetKb $guestPid
        Write-Host "    A idle_kb=$idleKb"

        $guestFixture = Join-Path ([string]$meta.guestFixtures) $Fixture
        Invoke-GuestUi $guestPid @('invoke', '展开导航栏') | Out-Null
        Invoke-GuestUi $guestPid @('wait-for', '订阅', '--timeout', '5000') | Out-Null
        Invoke-GuestUi $guestPid @('invoke', '订阅') | Out-Null
        Invoke-GuestUi $guestPid @('wait-for', '导入本地配置', '--timeout', '5000') | Out-Null
        Invoke-GuestUi $guestPid @('invoke', '导入本地配置') | Out-Null
        Invoke-GuestUi $guestPid @('wait-for', '配置文件路径', '--timeout', '5000') | Out-Null
        Invoke-GuestUi $guestPid @('set-value', '配置文件路径', $guestFixture) | Out-Null
        Invoke-GuestUi $guestPid @('invoke', '导入') | Out-Null
        Invoke-GuestUi $guestPid @('wait-for', '查看与编辑配置', '--timeout', '15000') | Out-Null
        Invoke-GuestUi $guestPid @('invoke', '查看与编辑配置') | Out-Null
        Invoke-GuestUi $guestPid @('wait-for', '配置文件内容（YAML）', '--timeout', '5000') | Out-Null
        Start-Sleep -Seconds $ScenarioSettleSeconds
        $scenarioKb = Get-GuestWorkingSetKb $guestPid
        Write-Host "    B scenario_kb=$scenarioKb"

        $results.Add([ordered]@{
            run        = $i
            pid        = $guestPid
            runDir     = $runDir
            idleKb     = $idleKb
            scenarioKb = $scenarioKb
        })

        $stopOut = & pwsh -NoProfile -File $Helper stop -RunDir $runDir 2>&1
        $stopped = $true
        if ($LASTEXITCODE -ne 0) { throw "stop 失败：$($stopOut | Out-String)" }
        Write-Host "    stopped $guestPid"
    }
} finally {
    if (-not $stopped) {
        try {
            $runDir = Join-Path $OutFull ("run-{0:d2}" -f $Runs)
            if (Test-Path -LiteralPath (Join-Path $runDir 'run.json')) {
                & pwsh -NoProfile -File $Helper stop -RunDir $runDir 2>&1 | Out-Null
            }
        } catch {}
    }
}

$idleValues = [double[]]@($results | ForEach-Object { [double]$_.idleKb })
$scenarioValues = [double[]]@($results | ForEach-Object { [double]$_.scenarioKb })
$summary = [ordered]@{
    protocol            = 'myhomo.exe Windows working set via guest tasklist.exe; A=idle after settle; B=after local fixture import + YAML config editor'
    measuredAt          = (Get-Date).ToString('o')
    exe                 = $Exe
    exeSha256           = $exeSha
    gitHead             = $gitHead
    script              = $PSCommandPath
    scriptSha256        = $scriptSha
    helper              = $Helper
    helperSha256        = $helperSha
    fixture             = $Fixture
    fixtureSha256       = $fixtureSha
    runsRequested       = $Runs
    idleSettleSeconds   = $IdleSettleSeconds
    scenarioSettleSeconds = $ScenarioSettleSeconds
    runs                = $results
    medianIdleKb        = Get-Median $idleValues
    medianScenarioKb    = Get-Median $scenarioValues
}
$summaryPath = Join-Path $OutFull 'results.json'
$summary | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $summaryPath -Encoding utf8
Write-Host ''
Write-Host "MEDIAN idle_kb=$($summary.medianIdleKb) scenario_kb=$($summary.medianScenarioKb)"
Write-Host "RESULTS=$summaryPath"
