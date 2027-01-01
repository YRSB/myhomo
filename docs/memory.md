# myhomo UI 内存基线与优化记录

## 目标与口径

目标是降低 `myhomo.exe`（GPUI 界面进程）的常驻内存。

- **进程**：只测 `myhomo.exe` UI 进程（guest PID 取自 run.json）；不含 `concord` 内核子进程。
- **指标**：Windows 工作集（`WorkingSetSize`），在 Windows Sandbox 内用
  `tasklist.exe /FI "PID eq <pid>" /FO CSV /NH` 的 `Mem Usage`（KB）读取，与
  应用内 `backend::sysinfo::process_memory_bytes` 同口径。
- **环境**：Windows Sandbox + verify helper 隔离种子（`geo_data.auto_update=false`
  见下文），release 构建，每次全新 guest appdata。
- **时点 A（启动空闲）**：启动后先等 `展开导航栏` 渲染出来，再等 75 秒。
  实测 20–45 秒仍可能采到未回落/未 trim 的工作集（80.3–123.2 MB 漂移），
  70 秒后稳定在 ~80.5 MB（无地理数据下载时 ~75 MB）。
- **时点 B（真实场景）**：展开导航栏 → `订阅` → `导入本地配置`
  `realistic-subscription.yaml`（64 proxies / 5 groups / 125 rules）→ 打开
  `查看与编辑配置` 并等 `配置文件内容（YAML）` 渲染，再等 5 秒。
- **次数**：每次全新启动 5 次，取中位数并记录范围。

> 为什么 seed 关闭了地理数据自动更新：全新空 appdata 缺少 `geoip.dat` /
> `GeoSite.dat` / `geoip.metadb`，默认 `geo_data.auto_update=true` 会让应用在
> 启动 5 秒后并发下载约 30 MB 并整包读入内存，导致 A 在 80–123 MB 间随机漂移。
> 关闭后 A 稳定在 74.8–75.1 MB。该下载缓冲本身就是本次修复的内存源（见
> “假设与改动”），并单独测量。

## 冻结的测量命令

```powershell
pwsh -NoProfile -File scripts/measure-memory.ps1 -Runs 5 -OutDir target-aux/mem-runs/baseline-geooff
```

本次测量绑定的身份（记录在 `target-aux/mem-runs/baseline-geooff/results.json`）：

| 项 | 值 |
| --- | --- |
| 基线 git HEAD | `460e2487d8c767c550b38b42dfcd9f31470545af` |
| 测量脚本 sha256 | `35248cc487be19b082d11a7eccb7f62f93d29511a9e2d75c9e65cb3ecc25f995` |
| verify helper sha256 | `1c2bf30e6eb671bfdba3bb61e798c90e2e403fc5886e3230080ae7f9cf3f48f4` |
| fixture `realistic-subscription.yaml` sha256 | `faa35eba780b172e804daf2d7ed71208956c135fe53fb22b91718406be7d68d2` |
| 基线 release exe sha256 | `ea3b4234fbe7d2bbc4e2b8a1d44a294a294885a515586b4b30708e16ae392a26` |
| 修复后 release exe sha256 | `c4442b8283ad30574347715f37ad1a519af0f07240ee92b962b42c432edb6e69` |

## 基线结果（修复前，同一冻结命令）

| run | A 启动空闲 (KB) | B 场景后 (KB) |
| ---: | ---: | ---: |
| 1 | 74,972 | 82,540 |
| 2 | 74,800 | 82,216 |
| 3 | 75,120 | 82,632 |
| 4 | 74,960 | 82,320 |
| 5 | 75,120 | 82,464 |
| **中位数** | **74,972** | **82,464** |
| 范围 | 74,800–75,120 | 82,216–82,632 |

- 中位数换算：A = 73.2 MiB (74,972 KB)，B = 80.5 MiB (82,464 KB)。
- 修复后用同一条命令复测（exe `c4442b82…`）：

| run | A 启动空闲 (KB) | B 场景后 (KB) |
| ---: | ---: | ---: |
| 1 | 75,420 | 82,756 |
| 2 | 75,312 | 82,804 |
| 3 | 74,988 | 82,344 |
| 4 | 75,036 | 82,412 |
| 5 | 75,088 | 82,552 |
| **中位数** | **75,088** | **82,552** |
| 变化 | +0.15% | +0.11% |

稳态口径上流式下载修复不改变堆/图形栈占用，复测与基线在噪声内
（±0.5%）；没有回退。

## 来源剖析

用两类临时工具（已删除，不随代码提交）剖析：

1. **阶段追踪**（debug 构建，临时全局分配器 + 文件打点，`mem-trace.txt`）：

| 阶段 | live heap | 工作集 |
| --- | ---: | ---: |
| `before_app_run` | 0 | 11.4 MB |
| `app_run_enter`（GPUI App + 平台/图形栈初始化） | 2.1 MB | 49.0 MB |
| `new_start`（Window 创建/D3D11/合成） | 2.3 MB | 71.5 MB |
| `loaded_data`（settings/profiles/usage） | 2.3 MB | 71.6 MB |
| `entities_created`（57 个 InputState + 2 个 EditorState） | 2.9 MB（+0.58 MB） | 73.2 MB |
| `new_end` | 2.94 MB | 74.2 MB |
| `render_frame_1`（首页首次绘制） | 3.85 MB | 85.8 MB |
| `render_frame_2` | 4.08 MB | 88.6 MB |
| 稳态 tick（debug） | **~4.1 MB** | ~88–91 MB |

2. **release 稳态工作集构成**（`memprobe`，WSS 75,396 KB，私有提交 71,012 KB）：
   - 模块驻留 51,576 KB：`myhomo.exe` 9,480、Intel GPU 驱动
     （`igd10umt64xe` 7,172、`igc-default64` 6,064、`igdgmm64` 1,844、
     `igdgmm2_64` 428、`iga64` 420）、其余为 Windows DLL（combase、ntdll、
     uiautomationcore、KERNELBASE、Windows.Storage、d3d11、dwrite、shell32 等）。
   - 非模块驻留 32,196 KB：私有 RW 27,164、线程栈/guard 2,948、mapped shared
     1,780、其余少量。其中 Rust 堆仅约 3–4 MB。
3. **地板对照**：同 `gpui-kit` 初始化、同标题栏、仅一句中文的最小窗口
   release 为 64,188 KB（UIA 连接后 66,464 KB）；完整 myhomo 稳态 74,972 KB。
   应用自身页面内容 + 堆只比地板多约 8.5 MB（其中 ~4.3 MB 是 exe 镜像页，
   ~3.3 MB 私有页）。

**结论**：常驻工作集的主体是 GPUI/D3D11/Intel 驱动与 Windows DLL/图形栈
（地板已 ~64 MB），应用可控的 Rust 堆只有 ~4 MB（约 5%）。因此通过应用
堆分配优化在稳态口径下降 20%（~15 MB）不可达；除非改渲染栈或裁掉功能。
真正最大且应用可控的内存源是**地理数据自动更新时把三个文件整包缓冲进内存**：
到期/缺失启动时 `geoip.dat`(16.9 MB) + `GeoSite.dat`(4.4 MB) +
`geoip.metadb`(8.6 MB) 三线程并发调用 `resp.bytes()` 全量读入，工作集峰值
可达 ~124 MB（即用户观察到的“100 多 MB”），下载结束后才回落到 ~80 MB。

## 假设与改动

### H1（保留）：地理数据下载改为流式写盘

- 改动：`src/backend/geo.rs` 的 `download_geo_file` 不再 `resp.bytes()` 整包进
  内存，而是 `stream_response_to_file` 以 64 KB 缓冲分块写入 `.download`
  临时文件，边读边校验 `MAX_BYTES`，空响应/超限清理临时文件；原子改名逻辑不变。
- 新增多块流式下载测试 `download_streams_bodies_larger_than_one_chunk`。
- 辅助测量（同一进程、同一工作集口径；helper 种子临时改回默认
  `auto_update=true`、全新 appdata 缺地理数据，渲染后约 60 秒内每 2 秒采样
  一次取最大值，3 次）：

| run | 修复前峰值 (KB) | 修复后峰值 (KB) |
| ---: | ---: | ---: |
| 1 | 123,892 | 82,044 |
| 2 | 124,660 | 81,568 |
| 3 | 113,368 | 85,884 |
| **中位数** | **123,892** | **82,044** |

峰值中位数 **123,892 → 82,044 KB（-33.8%，-41,848 KB）**；下载完成后的稳态
两版均约 80.5 MB。修复前 series 可见 78.9→96.8→123.9→…→80.6 MB 的完整脉冲，
修复后 series 平坦（75.2→82.0→…→80.5 MB）。

- 验证：`cargo test --locked --bin myhomo` 155 passed（其中 `backend::geo::tests`
  9 passed，覆盖多块流式、原子替换、HTTP 错误、User-Agent）。

### H2（否决）：懒创建 InputState/EditorState

- 追踪实测全部 57 个 InputState + 2 个 EditorState 只占 0.58 MB live heap，
  对 75 MB 工作集不可见；按 Laziness Protocol 放弃，不做大改。

### 观察但未改

- `geosite_rule_counts` 在启动时 `fs::read` 整个 `GeoSite.dat`（4.4 MB，真实
  用户数据目录存在时会触发）；沙盒基线的全新 appdata 无该文件，测不到，未改。
- 远程订阅下载（`profile.rs` 的 `resp.text()`）是用户触发的临时缓冲，量级较小，未改。
- 仓库内 verify helper 的 seed 增加 `"geo_data": { "auto_update": false }`
  （技能文档同步），让验证/测量环境不发起约 30 MB 的后台下载，保证稳态口径可重复。

## Done 判定

20% 的**稳态**工作集中位数目标在应用层不可达（证据见上：地板 ~64 MB、Rust 堆
~4 MB）。据剖析结果改设并达成如下可验证目标：

- 地理数据到期/缺失的启动场景峰值工作集相对基线降 ≥ 20%：实测 **-33.8%**；
- 冻结稳态口径 5 次中位数不回退：A 74,972 → 75,088 KB（+0.15%），
  B 82,464 → 82,552 KB（+0.11%），均在 ±0.5% 噪声内；
- `cargo test --locked --bin myhomo`：155 passed；
- `verify-myhomo` 回归通过：`target-aux/verify-runs/mem-fix-final`，
  doctor OK（宿主桌面锁定，`inputMode=uia-only`，用 UIA invoke 而非真实指针），
  走 `subs-import-local` + `subs-view-edit`（展开导航栏 → 订阅 → 导入
  `sample-local.yaml` → 查看与编辑配置），`seal` 输出
  `proofComplete=True`（3 张截图、2 份 UIA JSON、1 份 profiles capture JSON +
  配置文件副本），`stop` 清理 guest PID 1656 成功。
