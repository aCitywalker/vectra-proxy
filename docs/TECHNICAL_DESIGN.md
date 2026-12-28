# Vectra 技术设计文档（TECHNICAL DESIGN）

> **项目正式名称**：Vectra  
> **Git 仓库名称**：`vectra-proxy`  
> **项目独立根目录**：`F:\personal\clash\vectra-proxy`  
> **产品定位**：Lightweight Proxy Client for Windows — *Simple. Fast. Connected.*  
> **自有代码许可证**：MIT License（代理内核 Mihomo 保持 GPL-3.0，以独立进程方式集成）  
> **阶段状态**：Phase 0 技术选型与设计已定案（暂未进入大规模编码）

---

## 1. 已确认的核心技术与工程决策

本阶段已锁定以下顶层技术决策，后续所有开发严格遵照执行：

1. **总体技术栈**：**Tauri 2 + Vue 3 + TypeScript + Rust + SQLite + Mihomo**。
   - **Tauri 2**：负责 Windows 桌面应用框架、系统托盘、窗口生命周期、安全 IPC 与安装包构建。
   - **Vue 3 + TypeScript**：负责前端 UI 与轻量化状态展示；**严禁在前端编写任何代理内核管理、配置合成或系统底层操作逻辑**。
   - **Rust**：负责全部核心业务逻辑、订阅解析、本地 SQLite 存储、Mihomo 进程管理与 Windows 系统集成。
   - **SQLite（`rusqlite` bundled）**：负责本地配置、订阅元数据、节点选择记录与代理恢复快照持久化。
   - **Mihomo**：作为完全独立的外部代理内核进程运行，仅通过本机回环 HTTP/WebSocket API 与 Rust 后端通信。
2. **项目目录隔离**：独立创建于 `F:\personal\clash\vectra-proxy`，不直接占用 `F:\personal\clash`，绝不修改、覆盖或删除工作区中已有的其他文件。
3. **许可证与品牌命名合规**：
   - Vectra 自主开发的前后端代码采用 **MIT License**。
   - Mihomo 保留原有 **GPL-3.0** 许可证，严禁复制、拷贝或合并任何 Mihomo GPL 源码到 Vectra 自有模块中。
   - 严格遵守 Mihomo 官方关于**下游项目名称不得包含 `mihomo` 一词**的要求：产品名统一为 **Vectra**，仓库名为 **`vectra-proxy`**，可执行文件与安装包命名均不包含 `mihomo`。

---

## 2. 开发环境与工作区现状评估

对本机 Windows 开发环境执行实测检查，结果如下：

| 检查项 | 实测结果 | 状态 | 说明与建议 |
| :--- | :--- | :---: | :--- |
| **操作系统** | Windows 10 专业版 22H2 (Build 19045, 64 位) | 正常 | 满足 Tauri 2 与 Wintun 最低要求（Windows 10+） |
| **硬件配置** | 16 GB 内存 / 4 逻辑核心 | 正常 | 足够支撑本地 Rust + Vite 编译与多场景测试 |
| **磁盘空间** | C 盘剩余 16.9 GB / F 盘剩余 245.1 GB | 需注意 | C 盘较紧，Phase 1 安装 Rust 时建议将 `CARGO_HOME` / `RUSTUP_HOME` 与编译输出指向 F 盘 |
| **Git / GitHub CLI** | Git `2.45.1.windows.1`，已安装 `gh` CLI | 正常 | 已在 `vectra-proxy` 内初始化独立 Git 仓库，GitHub 托管需确认账号后安全绑定 |
| **Node.js / 包管理** | Node `v24.14.0` / npm `11.9.0` / pnpm `10.33.0` | 正常 | 统一使用 `pnpm`，安装更快、磁盘占用更低 |
| **WebView2 Runtime** | `159.0.4402.78`（已预装） | 正常 | Tauri 2 可直接运行，无需额外下载浏览器内核 |
| **Rust 工具链** | 未检测到 `rustc` / `cargo` / `rustup` | **待安装** | 进入 Phase 1 编码前安装 `rustup`（`x86_64-pc-windows-msvc`） |
| **C++ 编译工具** | 未检测到 MSVC (`cl.exe`) 与 Windows SDK | **待安装** | 进入 Phase 1 编码前安装 Visual Studio Build Tools（勾选“使用 C++ 的桌面开发”） |
| **包安装器** | 已检测到 `winget` | 正常 | 可通过 `winget` 自动化配置缺失工具链 |
| **当前系统代理** | 已开启：`127.0.0.1:7890` | **重要发现** | 本机已有其他代理软件运行，直接验证了 Vectra“默认使用独立端口 + 绝不盲目覆盖已有代理设置”的必要性 |

---

## 3. 桌面框架评估：Tauri 2 可行性结论

### 3.1 Tauri 2 vs Electron 对比

| 评估维度 | Tauri 2（已定案） | Electron | 对 Vectra 的价值 |
| :--- | :--- | :--- | :--- |
| **安装包体积** | 约 8–15 MB（随附内核约 20–30 MB） | 约 90–130 MB | 下载安装轻快，符合轻量定位 |
| **空闲内存占用** | 约 40–70 MB（复用系统 WebView2） | 约 160–300 MB（内置整套 Chromium） | 长期驻留 Windows 托盘不拖慢电脑 |
| **冷启动速度** | < 1 秒 | 1.5–3 秒 | 打开即可快速连接与切换节点 |
| **系统底层能力** | Rust 原生调用 Win32 API、Job Object、DPAPI | 需 C++ Native Addon 或额外桥接 | 系统代理、防孤儿进程、权限检测更稳定 |
| **前后端安全边界** | Capabilities 权限白名单 + Rust 后端强隔离 | Node 上下文泄露风险偏高 | 天然保障前端无法直接触碰内核与系统资源 |
| **Windows 打包** | 原生支持 NSIS（`Vectra-setup.exe`）与 WiX | 需 `electron-builder` | 支持 WebView2 缺失自动引导安装 |
| **未来 Android 扩展** | 支持移动目标入口，Rust 核心业务可直接复用 | 不支持 Android | 跨平台演进成本最低 |

### 3.2 风险控制

1. **WebView2 兼容性**：Windows 11 与新版 Windows 10 已内置；NSIS 安装包配置 `downloadBootstrapper`，极少数未安装机器可自动补齐。
2. **托盘常驻内存控制**：窗口隐藏至托盘后暂停前端实时速率渲染与高频事件推送，降低 WebView2 活跃内存与 CPU 唤醒。
3. **编译体积与速度**：Rust Release 构建启用 `lto = true`、`strip = true`、`opt-level = "s"`，同时精简 Cargo 特性集。

---

## 4. 代理内核对比与集成方案：Mihomo vs sing-box

| 对比维度 | Mihomo（`v1.19.x`，已定案） | sing-box（`v1.14.x`） | 综合判定 |
| :--- | :--- | :--- | :--- |
| **Clash 订阅生态** | **原生 100% 兼容 Clash YAML**（含 `proxies`、`proxy-groups`、`rules`、`proxy-providers`、`rule-providers`） | 仅支持严格 JSON；支持 Clash 订阅需自研复杂转换器，极易因订阅字段差异失败 | **Mihomo 绝对胜出** |
| **代理协议覆盖** | SS / SSR / VMess / VLESS(+Reality) / Trojan / Hysteria2 / TUIC / WireGuard 等 | 同等主流现代协议覆盖 | 平手 |
| **控制 API 能力** | **原生 Clash REST + WebSocket API**（`/traffic`, `/connections`, `/proxies`, `/proxies/:name/delay`, `/configs`, `/logs`, `/version`） | Clash API 为兼容层，策略组与热重载细节存在边角差异 | **Mihomo 胜出** |
| **配置校验与热重载** | 支持 `mihomo -t -f runtime.yaml` 离线校验；支持 `PATCH /configs` 与 `PUT /configs` 热更新 | 较多变更需完整重启；小版本间配置字段经常出现破坏性调整 | **Mihomo 胜出** |
| **Windows TUN 稳定度** | 配合 Wintun（`wintun.dll`），桌面端实战成熟度最高 | 配合 Wintun 性能好，但路由/DNS 规则更易配错导致回环 | **Mihomo 略胜** |
| **许可证与隔离方式** | **GPL-3.0**（标准条款，独立进程聚合合规路径清晰） | GPL-3.0（含附加品牌与命名限制） | **Mihomo 清晰可控** |

### 4.1 独立进程集成与隔离规范（严格遵守 MIT / GPL-3.0 边界）

- **不修改、不复制内核源码**：仅使用 MetaCubeX 官方发布的未修改 Windows `amd64` 二进制文件，Vectra 自有 Rust/Vue 代码中**零行复制或链接** Mihomo 源码。
- **抽象隔离层**：Rust 后端通过 `ProxyCore` Trait 定义高层能力，当前提供 `MihomoSidecarAdapter` 实现，仅通过标准子进程启动参数与 `127.0.0.1` HTTP/WebSocket API 通信。
- **端口与鉴权安全**：
  - 本地控制接口监听 `127.0.0.1:<controller_port>`（默认 `19090`，端口占用时自动探测可用端口），每次启动由 Rust 生成高强度随机 `secret`（Bearer Token），杜绝本机网页跨站操控。
  - 默认代理混合端口设为 **`7897`**（避开常见 `7890` 端口，避免与用户现有代理软件冲突），支持按需独立配置 HTTP / SOCKS 端口并做端口占用预检。
- **安全配置合成**：原始订阅 YAML 只读保存；每次连接前由 Rust 合并用户设置（端口、模式、Controller、Secret、DNS/TUN）生成受控的 `runtime.yaml`，先执行 `-t` 离线校验，通过后再启动或热重载内核。

---

## 5. 前端技术栈与 UI 设计系统

### 5.1 前端选型（轻量、高质感、零后台堆砌感）

| 层级 | 选型 | 说明 |
| :--- | :--- | :--- |
| **框架** | Vue 3 (`<script setup>`) + TypeScript | Composition API 模块化，强类型约束 |
| **构建工具** | Vite 6 | 快速构建与极致 Tree-shaking |
| **状态管理** | Pinia | 按业务域拆分 Store（仅管理视图态与 IPC 同步结果，不含内核逻辑） |
| **路由** | Vue Router 4 | 管理 Overview / Profiles / Proxies / Rules / Connections / Settings |
| **样式系统** | Tailwind CSS v4 + CSS Design Tokens | 零运行时开销，浅色/深色主题通过 CSS 变量瞬时切换 |
| **图标** | `lucide-vue-next` | 统一 1.5px 几何线性图标，按需引入体积仅几 KB |
| **基础组件** | 自研轻量 Headless 组件 | 拒绝引入 Element Plus / Ant Design 等数 MB 后台重型 UI 库 |

### 5.2 视觉设计规范（Clean / Minimal / Lightweight / Premium）

- **布局**：固定左侧导航（`216px`）+ 自适应右侧内容区；底部显示 Vectra 品牌徽标、版本号与真实内核状态指示点；窗口最小尺寸 `920 × 640`，默认 `1040 × 700`。
- **浅色模式**：画布 `#FAFAFB`，侧边栏 `#F3F4F6`，表面 `#FFFFFF` 配细腻 `1px solid #E5E7EB` 边框，主色低饱和科技蓝 `#3B6FD8`。
- **深色模式**：画布 `#141518`（避免纯黑），侧边栏 `#101114`，表面 `#1B1D22` 配 `1px solid #2A2D35` 边框，文字主色 `#F3F4F6` / 次色 `#9CA3AF`。
- **数字排版**：所有速率、流量、延迟与连接时长均启用 `font-variant-numeric: tabular-nums`，实时刷新时不抖动。
- **品牌标识（Vectra Logo）**：极简几何折线“V”字矢量徽标（无复杂插画），适配 `16×16` Windows 托盘图标、应用 `.ico`、安装包图标与 GitHub README；托盘图标区分“已连接”与“未连接”视觉状态。

---

## 6. 数据持久化与敏感信息保护（SQLite + DPAPI）

### 6.1 数据库选型：`rusqlite`（`bundled`）

- 相比 `sqlx` 与 `tauri-plugin-sql`，`rusqlite (bundled)` 静态编译内嵌 SQLite，无异步连接池开销、无外置 DLL、内存占用最低，且强制所有读写收口在 Rust 后端，**前端绝无权限直接执行 SQL**。
- 开启 `PRAGMA journal_mode = WAL;` 与 `PRAGMA foreign_keys = ON;`，通过 `schema_migrations` 表支持未来版本平滑升级。

### 6.2 核心表设计

1. **`profiles`（订阅与本地配置）**：`id`, `name`, `source_type` (`remote`|`local`), `url_encrypted` (BLOB, DPAPI 加密), `url_masked` (脱敏展示文本), `file_path`, `node_count`, `is_active`, `last_status`, `last_error`, `updated_at`, `created_at`。
2. **`settings`（用户设置）**：`key`, `value_json`, `updated_at`（主题、语言、开机自启、托盘最小化、自动连接、端口、代理模式、TUN 偏好、日志等级、测速地址等）。
3. **`proxy_selections`（节点选择记录）**：`(profile_id, group_name)` 联合主键 + `selected_node` + `updated_at`，重启或切回订阅时自动恢复上次选择。
4. **`runtime_state`（运行态与系统代理恢复快照）**：保存开启代理前的注册表快照 `pre_proxy_snapshot_json`、Vectra 写入签名 `applied_proxy_signature` 与脏会话标志 `proxy_dirty`，用于异常退出自愈。
5. **`operation_logs`（关键操作摘要，上限 200 条）**：只记录脱敏后的操作摘要。

### 6.3 敏感信息保护策略

- **静态加密**：订阅 URL（常含 `token` / 账号凭据）通过抽象接口 `SecretStore` 在 Windows 下调用 **DPAPI (`CryptProtectData` / `CryptUnprotectData`, `Scope::User`)** 加密存储，无硬编码主密钥。
- **日志脱敏管道**：所有本地日志与推送至前端的内核日志统一经过脱敏过滤器，自动隐藏 URL Query 参数、`userinfo`、以及 `password` / `uuid` / `secret` / `token` / `private-key` 字段。
- **数据目录隔离**：所有用户数据与订阅 YAML 存入 `%APPDATA%\Vectra\`，不污染程序安装目录。

---

## 7. 前后端通信契约（Tauri Commands & Events）

### 7.1 核心 Commands（前端仅通过 `src/services/` 调用）

- **连接与内核**：`connect`, `disconnect`, `get_connection_state`, `restart_core`, `get_core_info`, `check_config`
- **订阅管理**：`list_profiles`, `add_remote_profile`, `import_local_profile`, `update_profile`, `update_all_profiles`, `edit_profile`, `delete_profile`, `set_active_profile`
- **节点与测速**：`get_proxy_groups`, `select_proxy`, `test_node_delay`, `test_group_delays`
- **规则与模式**：`get_proxy_mode`, `set_proxy_mode`, `get_rules_summary`
- **连接管理**：`get_active_connections`, `close_connection`, `close_all_connections`
- **设置与系统**：`get_settings`, `update_settings`, `toggle_system_proxy`, `get_system_proxy_status`, `toggle_tun_mode`, `get_platform_capabilities`, `export_config`, `import_config`, `reset_settings`, `open_data_dir`

### 7.2 核心 Events（消除前端轮询）

| Event 名称 | 触发与节流策略 | 负载内容 |
| :--- | :--- | :--- |
| `vectra://state-changed` | 状态机变更立即推送 | `{ status, coreRunning, systemProxyEnabled, tunEnabled, mode, activeNode, connectedSince, error }` |
| `vectra://traffic` | Rust 维持单条 `/traffic` WS 流，**1Hz 节流**；主窗口隐藏至托盘时自动暂停推送，恢复显示立即续推 | `{ upSpeed, downSpeed, totalUp, totalDown }` |
| `vectra://log` | 仅当用户打开日志视图时按需订阅，250ms 批量推送脱敏日志 | `Array<{ timestamp, level, source, message }>` |
| `vectra://profile-updated` | 订阅更新进度与结果推送 | `{ profileId, status, nodeCount, updatedAt, error }` |

### 7.3 统一错误结构

```rust
#[derive(Serialize)]
pub struct AppError {
    pub code: String,           // 机器可读错误码，如 "SUBSCRIPTION_TIMEOUT", "TUN_REQUIRES_ADMIN"
    pub message: String,        // 面向普通用户的清晰中文说明
    pub detail: Option<String>, // 脱敏后的排障技术详情
}
```

---

## 8. 性能与轻量化实测基线目标

我们坚持**先实测、后优化，绝不凭空宣称轻量**，将在 Phase 1、Phase 3、Phase 5 三个节点记录以下实测指标并形成对比报告：

| 指标 | Release 目标基线 | 测量方式 |
| :--- | :--- | :--- |
| **冷启动至首屏可交互** | ≤ 1.2 秒 | 自动化脚本测量进程启动到首屏就绪时间 |
| **空闲内存（窗口打开）** | ≤ 90 MB（总 Private Working Set） | `Get-Process` 统计 `vectra.exe` + WebView2 子进程 |
| **托盘常驻内存（已连接内核）** | ≤ 110 MB（含代理内核进程） | `Get-Process` 统计全部关联进程 |
| **空闲 CPU 占用** | < 1.0%（60 秒均值） | 连续 60 秒采样 CPU 占用率 |
| **后台进程数量** | 仅 `vectra.exe` + WebView2 + 代理内核（连接时）；未连接时不残留任何后台进程 | 进程列表核查 |
| **NSIS 安装包体积** | ≤ 35 MB | 构建产物实际体积 |
| **日志磁盘上限** | ≤ 15 MB（单文件 5 MB × 最多 3 份轮转） | 日志目录体积检查 |
