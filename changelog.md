## 更新日志 / Changelog

### Released

- v3.3.3

#### English

1. Align fingerprint probe `reasoning.effort` with the `Ikaleio/dubias` reference bank (`low`) to eliminate reasoning-effort mismatch and reduce probe latency/timeouts.
2. Add confidence & score-margin gating (`>= 85%` calibrated confidence with `>= 0.35` margin, or `>= 0.50` uncalibrated margin) plus automatic extra sampling (up to 5 samples) before marking degradation; inconclusive verdicts are shown as uncertain without auto-disabling accounts.
3. Add configurable **Fallback models (keep enabled)** (`fingerprintFallbackModels`) in Settings and Account Detail: when a probed model degrades into a configured fallback model, display it with a distinct fallback badge/status while keeping the account enabled for smart switch and the API proxy.

#### 中文

1. 将模型指纹探针的 `reasoning.effort` 调整为 `low`，对齐 `Ikaleio/dubias` 参考指纹库采集口径，减少高推理深度漂移与超时。
2. 为降智判定加入置信度与分差门控（3 样本标定置信度 ≥ 85% 且分差 ≥ 0.35，补采后未标定分差 ≥ 0.50）与自动补采（最多 5 样本）；补采后仍不明确则标记为「置信度不足」，不误停账号。
3. 在设置页与账号详情「配置模型」中新增可选的「兜底模型（不停用）」（`fingerprintFallbackModels`）：当模型降智到已配置的兜底模型时，保留实测指纹展示并以独立兜底样式区分，同时继续检测其余模型且不停用账号（智能切换与反代池保持可用）。

- v3.3.2

#### English

1. Sync upstream `170-carry/codex-tools` up to `v3.3.2` (live Codex model discovery, `gpt-6.3-astra` support, dynamic stable Codex client version/header refresh, upstream HTTP connection recovery, Windows taskbar embedded quota widget, API/Relay token usage statistics fix, and Antigravity multi-account & proxy integration), excluding upstream's silent startup GitHub star module.
2. Update the embedded model fingerprint detector bank to the 2026-12-14 release (83 models including `gpt-6.3-astra`) and sync sample truncation (`requestedNumbers`) from `Ikaleio/dubias`.
3. Make model fingerprint probe targets configurable (`fingerprintProbeModels`, defaulting to `gpt-6.3-astra` & `gpt-6.2-sol`) in both Settings and Account Detail, supporting single/multi-model selection and custom model IDs.
4. Enable signed GitHub Releases in-app auto-updating (`latest.json`) and add a **Silent auto-update** toggle (enabled by default) in Settings to silently download, install, and restart when new versions are released.

#### 中文

1. 同步合并原仓库 `170-carry/codex-tools` 至 `v3.3.2`（在线 Codex 模型目录发现、`gpt-6.3-astra` 支持、稳定版 Codex 客户端版本头动态刷新、上游连接异常重连、Windows 任务栏嵌入式额度组件、API/中转账号 Token 统计修复及 Antigravity 多账号与反代接入），剔除原仓库启动自动给 GitHub 点 Star 的静默逻辑。
2. 更新内置模型指纹检测库至 2026-12-14 版本（83 模型，新增 `gpt-6.3-astra`）并同步 `Ikaleio/dubias` 的样本截断评分逻辑。
3. 将模型指纹检测目标改为可配置项（`fingerprintProbeModels`，默认 `gpt-6.3-astra` 与 `gpt-6.2-sol`），支持在设置页与账号详情页直接勾选预设模型或添加自定义模型 ID，单模型/多模型徽章与恢复/哨兵探针均按配置动态执行。
4. 启用基于签名 GitHub Release（`latest.json`）的应用内自动更新，并在设置页新增「静默升级」开关（默认开启），检测到新版本后自动后台静默下载、覆盖安装并重启。

- v3.2.2

#### English

1. Add dual-model (`gpt-6.2-sol` & `gpt-6.2-astra` `xhigh`) fingerprint degradation detection, passive proxy sentinel monitoring, and auto-disable guards.
2. Add rate-limit-aware recovery probing aligned with official 5h/7d quota windows and exponential backoff (`1h -> 2h -> 4h -> 8h -> 12h`), skipping manually disabled or auth-revoked accounts and automatically re-enabling recovered accounts.
3. Add SSE opening-event `response.model` preflight failover, non-streaming/compact synchronous sentinel verification & replay, and runtime deprioritization for probing/quarantined candidates so triggering requests do not deliver downgraded answers.
4. Preserve local compatibility data identifier (`com.carry.codex-tools`) while updating repository links, documentation, workflows, and MIT attribution (`LICENSE` / `NOTICE`) for `CleoCheng/codex-tools`.

#### 中文

1. 新增 `gpt-6.2-sol` 与 `gpt-6.2-astra`（`xhigh`）双模型降智指纹检测、反代运行期被动哨兵监控与自动停用保护。
2. 新增贴合官方 `5h` / `7d` 限流窗口与指数退避（`1h -> 2h -> 4h -> 8h -> 12h`）的恢复探针调度，自动跳过手动停用及授权失效账号，指纹恢复正常后自动重新启用并入池。
3. 新增流式首包 SSE `response.model` 预检故障转移、非流式与 Compact 请求同步复检回调重放，以及探针/隔离期候选降权，确保触发降智的当次请求不会把降级回答直接返回给客户端。
4. 在保留既有本机数据兼容标识（`com.carry.codex-tools`）的前提下，整理仓库链接、文档、CI 构建工作流与 MIT 开源归属声明（[LICENSE](LICENSE) / [NOTICE](NOTICE)）。

### Baseline

- Based on [170-carry/codex-tools](https://github.com/170-carry/codex-tools) `v3.3.2` (MIT License), with Windows auto-switch/continuation enhancements documented in [docs/custom-windows-maintenance.md](docs/custom-windows-maintenance.md).
