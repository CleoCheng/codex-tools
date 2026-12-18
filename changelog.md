## 更新日志 / Changelog

### Released

- v3.3.9

#### English

1. Harden transport-layer and client-identity isolation across the entire ChatGPT account pool: give every ChatGPT account its own isolated `reqwest::Client` TCP/TLS/HTTP2 connection pool in `UpstreamHttp` (full HTTP/2 Keep-Alive reuse within the same account, zero cross-account HTTP/2 multiplexing across different accounts), isolate batch fingerprint probe HTTP clients per account, and replace remaining `codex-tools/0.1` / `codex-tools-proxy/0.1` `User-Agent` headers across `/wham/usage`, OAuth token refresh/exchange, proxy defaults, warmup, and active probes with genuine Codex CLI identity headers (`User-Agent: codex_cli_rs/<version>`, `Originator`, `Version`, plus `x-client-request-id` and account-scoped `x-codex-installation-id`).
2. Add a zero-overhead real-traffic **Soft-Degradation Reasoning-Budget Baseline Engine** inside the passive sentinel: build robust per-(model, effort) median reasoning-token baselines across both per-account and pool peer windows on substantive heavy-reasoning turns (`high`/`xhigh`/`max`/`ultra`, filtering out short cached tool calls); when an account exhibits 4 consecutive severe thinking-budget drops (`>75%` below baseline and reasoning-to-output ratio `< 0.20`), softly deprioritize it (`30m -> 60m`) with **zero extra probe requests**, flag long-context (`>= 32k` input) splits separately, and auto-clear upon a confirmed healthy heavy-reasoning turn.
3. Upgrade heavy-vs-low **Effort-Mismatch Quarantine** from a flat `5m` window to escalating backoff (`15m -> 30m -> 60m`), respect the user's configured **5h minimum remaining quota floor** (plus expired `reset_at` windows) inside both background periodic audits and auto-recovery probes, and surface active runtime sentinel alerts (`思考骤降` / `长文本降权` / `重推理降权` / `模型失配`) directly in the Accounts list badge, hover tooltip, and detail panel with one-click manual clear.

#### 中文

1. 全链路升级账号池传输层与客户端身份隔离：在反代 `UpstreamHttp` 中为每个 ChatGPT 账号分配独立 `reqwest::Client`（同号内完整保留 Keep-Alive / HTTP/2 复用，跨号彻底杜绝多账号复用同一条 TCP/TLS/HTTP2 连接）；批量指纹检测改为单号独立 HTTP 客户端；全面清除 `/wham/usage`、OAuth 刷新/换取令牌、反代默认客户端、预热与主动探针中残留的 `codex-tools/0.1` 等管理工具 `User-Agent`，统一对齐真实 Codex CLI 请求头（`codex_cli_rs/<version>`、`Originator`、`Version`、`x-client-request-id` 与按账号隔离的 `x-codex-installation-id`）。
2. 在被动哨兵中新增**零额外请求的真实流量“同权重软降智”基线引擎**：针对重推理档位（`high` / `xhigh` / `max` / `ultra`）的实质性长任务（自动过滤短回复与高缓存工具调用），建立单号 + 全池分桶思考 token 中位数基线；当某账号连续 4 次思考预算骤降（跌破基线 `25%` 且思考/输出占比 `< 20%`）时，**不发任何主动探针**直接软降权（`30m -> 60m`），同时单独识别长文本（`>= 32k` 输入）分流降智，并在恢复正常重推理后自动解除预警。
3. 升级**推理档位分裂隔离**为阶梯退避（`15m -> 30m -> 60m`），使周期健康抽检与后台自动恢复探测统一遵守用户配置的 **5H 最低剩余额度保护红线**（并修复已过期重置窗口误延后问题）；同步将运行期被动哨兵预警（`思考骤降` / `长文本降权` / `重推理降权` / `模型失配`）实时透出至账号列表徽章、悬浮详情与侧边详情面板，支持一键手动解除临时降权。

- v3.3.8

#### English

1. Add a configurable **Window close behavior** (`windowCloseBehavior`: `minimizeToTray` / `exit`) in General Settings for both Windows and macOS: choose whether clicking the top-right close button hides the window to the system tray (keeping the local API proxy running in the background) or exits the entire application cleanly.
2. Add Cockpit-Tools-inspired **Account Groups** (`apiProxyAccountPools`) and **Client Key pool binding** (`ApiProxyKey.accountPoolId`), plus optional `x-codex-tools-pool` / `x-codex-tools-group` header routing for unrestricted keys: partition accounts into isolated groups with per-group sequential state and fail-closed isolation so concurrent workflows (or Magpie / multi-key setups) never compete for the same 5h quota or Prompt Cache.
3. Add **Concurrent multi-task session auto-spread** (`apiProxyConcurrentSessionIsolation`, enabled by default in `sequential` mode) with **parent-child subagent affinity inheritance** (`x-codex-parent-thread-id`) and in-flight anti-collision guards: simultaneous tasks automatically bind to separate idle accounts to preserve Prompt Cache hit rates, each task and its subagents stay sticky on one account, and single-task sessions still reuse the primary account without waking unnecessary accounts.
4. Add a global **5h minimum remaining quota guard** (`apiProxyFiveHourMinRemainingPercent`, `0%–80%`) across all load-balancing modes and groups, backed by zero-cost live quota tracking from upstream HTTP headers (`x-codex-primary-used-percent`) and SSE `codex.rate_limits` events (automatically treating expired `reset_at` windows as reset): once an account drops below the configured 5h remaining floor (e.g. `10%`), new requests will no longer select it.

#### 中文

1. 通用设置新增跨平台（Windows / macOS）**关闭按钮行为**开关（`windowCloseBehavior`）：可自由选择点击右上角关闭按钮时「缩小到系统托盘（保持反代后台运行）」或「退出整个应用」。
2. 参考 Cockpit Tools 方案新增**账号分组池**（`apiProxyAccountPools`）与**下游 Key 分组绑定**（`accountPoolId`），同时为未锁定分组的 Key 支持 `x-codex-tools-pool` / `x-codex-tools-group` 请求头动态路由：不同分组拥有独立顺序指针与 fail-closed 硬隔离，适配 Magpie 或多 Key 多任务并发互不干扰。
3. 在 `sequential`（逐个）模式内置**并发多任务自动分号**（`apiProxyConcurrentSessionIsolation`，默认开启）与**子 Agent 父会话继承**（`x-codex-parent-thread-id`）及在途防撞车锁：同时运行多个任务时自动分散绑定到不同空闲账号以大幅提升 Prompt Cache 命中率，同任务及其子 Agent 持续粘在同一个账号上，单任务时仍只复用主账号不额外唤醒多余账号，兼顾高缓存与低降智风险。
4. 新增全模式与全分组生效的 **5h 最低剩余额度保护**（`apiProxyFiveHourMinRemainingPercent`，可设 `0%~80%`，如 `10%`），并零额外请求开销地从上游响应头（`x-codex-primary-used-percent`）及 SSE `codex.rate_limits` 实时采集最新 5h 用量（自动识别已过期重置窗口）：某账号 5h 剩余额度低于设定阈值后，新请求将不再选用该账号。

- v3.3.7

#### English

1. Sync upstream `170-carry/codex-tools` PR `#266` to fix Codex Persistent (`∞`) mode requests being rejected with `不支持的推理强度: disabled`: preserve wire `reasoning.effort = "disabled"` and `configuration_update` input items across `/v1/responses`, WebSocket `response.create`, and `/v1/responses/compact`, skip injecting `summary: "auto"` in Persistent mode, validate Persistent support against the model catalog (`supported_reasoning_levels`), keep Chat Completions & Anthropic strict, preserve `"disabled"` in proxy usage logs, and prevent restricted API keys from falling back to `xhigh` to bypass reasoning restrictions.
2. Optimize Persistent-mode normalization, catalog discovery, and UI clarity on top of PR `#266`: also accept catalog slug `"persistent"` -> wire `"disabled"` (mirroring `"ultra"` -> `"max"`), normalize & validate `reasoning` / legacy `reasoning_effort` consistently before catalog checks in `/v1/responses/compact`, resolve dated snapshots & aliases via `normalize_model_for_permissions`, filter `supported_reasoning_levels` (including `persistent` and `ultra`) in Codex `/models` for restricted API keys so clients do not offer forbidden modes, and display `"disabled"` as `persistent` in Proxy Key usage logs.
3. Make the passive fingerprint sentinel Persistent-mode aware: classify variable-depth Persistent turns (`reasoning.effort = "disabled"`) as `PassiveTraffic` so they never trigger false-positive low-reasoning alerts or reset active `xhigh`/`max` streaks, while still counting completed Persistent turns toward conservative periodic health audits (`48` calls / `2h`) and preserving immediate hard `response.model` mismatch protection.

#### 中文

1. 同步原仓库 `170-carry/codex-tools` PR `#266`，修复本机反代拒绝 Codex Persistent（连续模式 `∞`）请求报 `不支持的推理强度: disabled` 的问题：在 `/v1/responses`、WebSocket `response.create` 与 `/v1/responses/compact` 路径保留 `reasoning.effort = "disabled"` 与 `configuration_update` 输入项，持续模式不再额外注入 `summary: "auto"`，仅对模型目录声明支持 `persistent` 的模型放行，Chat Completions 与 Anthropic 维持既有规则，并在受限平台 Key 鉴权中防止未知推理值回退 `xhigh` 绕过限制。
2. 在 PR `#266` 基础上补齐多处工程优化：同步支持目录标识 `persistent` 自动映射为 wire 值 `disabled`（与 `ultra -> max` 对齐）；修复 `compact` 路径先校验后归一化的顺序问题并补齐 `reasoning_effort` 兼容与非字符串拦截；通过 `normalize_model_for_permissions` 兼容模型别名与日期后缀；在 Codex `/models` 目录中按受限平台 Key 同步裁剪 `supported_reasoning_levels`（含 `persistent` / `ultra`），避免客户端面板露出无权选项；反代 Key 用量日志中将 `disabled` 友好展示为 `persistent`。
3. 优化本分支被动降智哨兵以适配 Persistent 模式：新增 `PassiveTraffic` 分类，避免模型在 Persistent 模式下自主调整思考深度导致低思考误报或误清 `xhigh`/`max` 异常计数，同时继续计入保守周期健康抽检（`48` 次调用 / `2h`）并保持硬 `response.model` 失配秒级拦截，确保长期使用连续模式时依然具备静默降智兜底监控。

- v3.3.6

#### English

1. Isolate per-account proxy identity headers and payloads across the ChatGPT account pool: deterministically derive per-account UUIDs for `x-codex-installation-id`, `x-codex-window-id`, `session-id`, `thread-id`, `x-codex-parent-thread-id`, `x-codex-image-turn-id`, and `prompt_cache_key` (preserving within-account Prompt Cache & session continuity while preventing cross-account linkage), generate a fresh `x-client-request-id` per upstream attempt, strip `traceparent`/`tracestate`, and bind `x-codex-turn-state` to its issuing account so sticky routing tokens are never replayed onto another account or during failover.
2. Add a global upstream overload circuit breaker in API proxy failover: stop fanning out after `3` consecutive `server_is_overloaded` / `Selected model is at capacity` accounts in a single request and return `503 Service Unavailable`, capping SSE preflight retries to `6` to prevent storming the entire pool from one IP during upstream capacity outages.
3. Throttle background `/wham/usage` polling: widen the periodic background refresh interval from `60s` to `300s` (+ `0–45s` jitter) and cap background worker concurrency to `2` with `300–750ms` randomized stagger between accounts (keeping foreground manual refresh responsive).
4. Fix the 60-second recovery probe storm bug and harden recovery anti-flapping: always record `last_recovery_attempt_at` and disable early window-reset bypass after probe errors, track `disabled_window_reset_at` at disable time, enforce relapse backoff (`last_reenabled_at` within `3h` starts backoff at step 2), guard idle `0%` 5h-window accounts for `6h`, and enforce global inter-account recovery spacing (`10m` conservative / `2m` standard).
5. Add **Background auto-recovery probes** (`fingerprintAutoRecoveryEnabled`, default on) and **Conservative anti-risk pacing** (`fingerprintConservativePacing`, default on) in Settings: conservative mode runs batch/recovery probes single-account serialized with `3–5s` account stagger and `1–2s` sample stagger, stretches recovery backoff to `2h -> 4h -> 8h -> 12h -> 24h` (+ `0–15m` jitter), and widens passive sentinel periodic audits to `48` calls / `2h`.

#### 中文

1. 代理池全链路按账号隔离可关联上下文头与载荷：为 `x-codex-installation-id`、`x-codex-window-id`、`session-id`、`thread-id`、`x-codex-parent-thread-id`、`x-codex-image-turn-id` 及 `prompt_cache_key` 生成「账号维度确定性派生 UUID」（既保留单账号内 Prompt Cache 与会话连贯性，又彻底切断跨账号关联），每次上游尝试生成全新 `x-client-request-id`，移除 `traceparent`/`tracestate`，并建立 `x-codex-turn-state` 归属台账，严禁跨号或在故障转移时重放旧账号的粘性路由令牌。
2. 新增反代全局上游满载熔断机制：单次请求连续遇到 `3` 个账号返回 `server_is_overloaded` / `Selected model is at capacity` 时立即熔断并返回 `503 Service Unavailable`，并将 SSE 预检换号上限收紧至 `6` 次，彻底杜绝上游模型全局拥堵时单 IP 瞬时横扫整个账号池。
3. 限流后台 `/wham/usage` 额度轮询：后台周期刷新间隔由 `60s` 拉长至 `300s`（叠加 `0~45s` 随机抖动），后台并发上限降至 `2` 并增加账号间 `300~750ms` 随机错峰（前台手动刷新仍保持高速响应）。
4. 修复降智恢复探针 60 秒重试风暴 Bug 并强化防抖动：无论探测成功或网络报错均记录 `last_recovery_attempt_at` 且出错后禁止早于退避期绕过；停用时锁定 `disabled_window_reset_at` 防止重置窗口漂移误触发；新增 3 小时内复发降智自动升档退避、空置 `0%` 5h 窗口 6 小时冷静期，以及跨账号全局复检最小间距（保守 `10` 分钟 / 标准 `2` 分钟）。
5. 设置页新增「后台自动恢复检测」（`fingerprintAutoRecoveryEnabled`，默认开启）与「保守风控检测节流」（`fingerprintConservativePacing`，默认开启）开关：保守模式下批量检测与后台复检改为单账号串行错峰（账号间 `3~5s`、样本间 `1~2s` 随机延迟），退避拉长至 `2h -> 4h -> 8h -> 12h -> 24h`（含 `0~15m` 随机抖动），并将被动哨兵定期健康复审放宽至 `48` 次调用 / `2h` 冷却。

- v3.3.5

#### English

1. Add zero-restart automatic hot-reloading for the fingerprint detector bank (`shared_detector.bin` + model metadata): checks `lm.ikale.io` with jsdmirror/jsDelivr fallback mirrors on startup (15s delay) and every 6 hours, validates schemas, bounded `zstd` decompression, SHA-256, and monotonic `built_at`, caches atomically on disk, swaps the live detector pointer via `RwLock<Arc<_>>`, and surfaces bank status & manual check in Settings.
2. Harden fingerprint probing, scoring, and recovery: fix partial scoring wipeout on failed extra sampling, run first 2 samples concurrently with `response.model` hard-mismatch short-circuiting and 1x soft-invalid retry, detect per-sample A/B mixed routing and low-confidence normal verdicts, guard unbanked custom models against false disabling, fix multi-model summary merging & partial-failure recovery safety, and unify `fingerprintFallbackModels` across SSE preflight, non-streaming/compact replay, sentinel, and immediate settings reconciliation.
3. Upgrade passive sentinel and auto-switch: decouple periodic healthy audits from candidate deprioritization to protect Prompt Cache / sequential session affinity, add `cached_input_tokens` filtering for short tool-call false positives, use 60s debounce with targeted single-model re-probing for `ImmediateModelMismatch`, add reasoning-effort mismatch quarantine, and softly prefer clean fingerprint candidates during auto-switch.
4. Improve API proxy capacity/overload failover: extend SSE preflight opening window from `3s` to `15s` (45s total failover budget, up to 12 retries) while treating `codex.rate_limits` / keepalive events as non-content control frames so delayed `server_is_overloaded` / `Selected model is at capacity` rejections transparently switch to healthy accounts, classify non-5xx HTTP capacity errors as retriable, and prevent older concurrent streams from clearing newer overload cooldowns.

#### 中文

1. 新增指纹检测模型库（`shared_detector.bin` 及模型元数据）免重启自动热更新：启动 15 秒后及每 6 小时自动按 `lm.ikale.io` -> jsdmirror -> jsDelivr 顺序拉取校验（含 Schema、限额 `zstd` 解压、SHA-256 与 `built_at` 防降级），原子落盘缓存并通过 `RwLock<Arc<_>>` 在线热切换，设置页实时展示模型库状态并支持手动检查更新。
2. 全面优化降智探测、评分与恢复机制：修复补采失败导致已有有效样本被清零的问题；首轮 2 样本并发采样并新增 `response.model` 硬失配短路与格式软无效重试；新增逐样本 A/B 混合路由与正常侧低置信度识别；未内置新模型默认参考展示避免误停用；修复多模型合并覆盖与部分失败误恢复；全链路统一 `fingerprintFallbackModels`（SSE 预检 / 非流式与 compact 重放 / 哨兵）并在修改设置后即时重算启用状态。
3. 升级被动哨兵与自动切换联动：定期健康抽检不再降权健康账号（保护 Prompt Cache 与顺序会话亲和）；结合 `cached_input_tokens` 抑制短工具调用假阳性；`ImmediateModelMismatch` 改为 60s 防抖与定向单模型快速复检；新增按推理档位分流保护隔离；自动切换增加指纹健康分级软偏好。
4. 强化反代满载/过载自动切换：将 SSE 首包预检窗口从 `3s` 延长至 `15s`（跨账号总预算 `45s`、最多连续换号 12 次），并将 `codex.rate_limits` / 心跳帧识别为控制事件，在不增加正常请求首字延迟的前提下完整拦截 5~15 秒延迟返回的 `server_is_overloaded` / `Selected model is at capacity` 并透明切换健康账号；补全非 5xx HTTP 满载错误重试识别，并修复并发旧流完成时误清最新冷却的竞态问题。

- v3.3.4

#### English

1. Fix API proxy `average`-mode deadlock when upstream returns HTTP 200 with in-stream SSE errors (`server_is_overloaded` / `response.failed`): add an in-memory per-account cooldown & health tier shared by desktop and `codex-tools-proxyd`, honoring `retry-after` / `retry-after-ms` (clamped `30s-600s`) with exponential backoff and graceful fallback to the earliest-thawing account when all accounts are cooling down.
2. Upgrade SSE opening preflight to buffer initial control events (`response.created` / `in_progress` / `metadata`, bounded to 3s) and transparently fail over to the next healthy account before first output while excluding non-retriable client errors (`invalid_request_error`, `context_length_exceeded`), plus late-stream terminal health hooks and redacted account/SSE outcome logging.
3. Add short jittered retry on transient Windows file-lock sharing violations (`os error 32` / `PROJECT_SHARING_BUSY`) for `.accounts-store.lock` to prevent dropped settings/proxy state persistence during background usage refreshes.

#### 中文

1. 修复 API 反代在 `average` 模式下因上游返回 HTTP 200 但 SSE 流内报错（如 `server_is_overloaded` / `response.failed`）导致低周用量异常账号无限死锁的问题：新增内存级账号冷却与健康分层排序（桌面端与独立 `proxyd` 共享），优先按 `retry-after` / `retry-after-ms`（钳位 `30s~600s`）或指数退避冷却，全池冷却时自动回退至最早解冻账号。
2. 升级 SSE 首包预检缓冲（覆盖 `response.created / in_progress / metadata` 且上限 3s），在首字输出前捕获可重试流内错误时透明切下一个健康账号（严格排除 `invalid_request_error` / `context_length_exceeded` 等客户端错误），并补齐后期流终态冷却回调与脱敏账号/SSE 终态日志。
3. 为 Windows 账号存储锁 `.accounts-store.lock` 增加针对 `os error 32`（`PROJECT_SHARING_BUSY`）的短退避抖动重试，避免后台用量刷新期间丢失反代模式或账号状态持久化。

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
