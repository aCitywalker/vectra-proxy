# Vectra 依赖清单与开源许可证合规说明（DEPENDENCIES AND LICENSES）

> **Vectra 自有代码许可证（已定案）**：**MIT License**  
> **代理内核许可证**：**GPL-3.0**（Mihomo，保持原许可证不变，仅作为独立外部进程集成）  
> **最后更新**：v0.1.0 正式版审计通过（`cargo metadata --filter-platform x86_64-pc-windows-msvc` 实测全部 340 个 Rust Crate 零 GPL/LGPL/AGPL 依赖）

---

## 1. MIT + GPL-3.0 混合分发合规红线（必须严格执行）

为确保 Vectra 自有代码合法采用 **MIT License**，同时合法集成并分发 **GPL-3.0** 的 Mihomo 代理内核，全生命周期严格遵守以下 5 条合规红线：

1. **严格进程隔离（GPL-3.0 第 5 条“聚合 / Aggregate”边界）**：
   - Mihomo 仅作为完全独立的外部可执行文件存在，由 Vectra 通过操作系统子进程启动，仅通过本机回环 HTTP/WebSocket API 进行松耦合通信。
   - **绝对禁止**将 Mihomo 的任何 Go/C/YAML 源代码片段复制、翻译、改写或静态/动态链接到 Vectra 的 Rust 或 Vue 自有模块中。
2. **保留原许可证与完整版权声明**：
   - 分发安装包及代码仓库中必须保留 Vectra 自身的 `LICENSE`（MIT）以及第三方声明文件 `THIRD_PARTY_NOTICES.md`。
   - 随安装包分发 Mihomo 二进制时，必须同时附带完整的 **GPL-3.0 许可证原文**（`licenses/GPL-3.0.txt`）与 MetaCubeX 版权声明。
3. **提供对应源代码获取方式**：
   - 在安装包、`THIRD_PARTY_NOTICES.md`、软件“设置 → 关于”页面及发布说明中，明确标注随附 Mihomo 二进制的**精确版本号（如 `v1.19.x`）**及官方源码仓库对应 Tag 下载链接（`https://github.com/MetaCubeX/mihomo/releases/tag/...`），并提供符合 GPL-3.0 要求的源代码获取说明。
4. **不得限制用户自由替换内核**：
   - Vectra 不得对独立代理内核施加任何反调试、DRM 或阻碍用户自行编译替换开源内核的限制（仅保留面向安全的官方版本可选校验提示，不锁死用户替换能力）。
5. **遵守 Mihomo 官方下游项目命名规范**：
   - 根据 Mihomo 上游社区规范，**下游衍生或封装项目名称不得包含 `mihomo` 一词**。
   - 本项目严格保持品牌名称为 **Vectra**、Git 仓库名称为 **`vectra-proxy`**、Windows 安装包为 **`Vectra-<version>-x64-setup.exe`**、虚拟网卡设备名为 **`Vectra`**、应用数据目录为 **`Vectra`**；所有面向用户的产品名称、窗口标题、包名、仓库名均不包含 `mihomo` 一词（仅在技术文档、第三方归属声明与内核版本信息中客观标注上游内核来源）。

---

## 2. 第三方二进制与外部规则资源清单

| 组件名称 | 用途 | 集成方式 | 许可证 | 分发合规要求 |
| :--- | :--- | :--- | :--- | :--- |
| **Mihomo** (`MetaCubeX/mihomo`) | 核心代理引擎（官方未修改 Windows `amd64` 稳定版） | 独立外部进程，本机 API 通信 | **GPL-3.0** | 附带 GPL-3.0 全文、精确版本号、上游源码地址；严禁代码混入；遵守下游命名规范 |
| **Wintun** (`wintun.dll`, WireGuard LLC) | Windows TUN 虚拟网卡底层封装（官方签名 `amd64` DLL） | 置于内核资源目录，仅通过官方 C API 由内核调用 | **WireGuard Prebuilt Binary License** | 仅分发未修改的官方签名二进制；随附 Wintun 版权与许可声明 |
| **GeoIP / GeoSite 规则数据** (`MetaCubeX/meta-rules-dat`) | 规则模式国内外 IP 与域名分流 | 首次连接按需拉取或随附精简版 `country.mmdb` | **GPL-3.0 / CC-BY-SA-4.0**（以对应数据文件源仓库为准） | 在 `THIRD_PARTY_NOTICES.md` 中列明数据来源与对应协议，支持用户自行更新 |

---

## 3. Rust 后端依赖清单（`src-tauri/Cargo.toml` 规划）

所有 Rust 依赖均为 MIT / Apache-2.0 等与 MIT 完全兼容的宽松许可证，零 GPL Rust Crate：

| Crate | 用途 | 许可证 | 选型与轻量化说明 |
| :--- | :--- | :--- | :--- |
| `tauri` (v2) | 桌面窗口、托盘、IPC、打包 | MIT / Apache-2.0 | 核心桌面框架 |
| `tauri-plugin-autostart` | Windows 开机自启 | MIT / Apache-2.0 | 官方插件 |
| `tauri-plugin-single-instance` | 防止重复多开 | MIT / Apache-2.0 | 官方插件 |
| `tauri-plugin-dialog` | 本地文件导入/导出对话框 | MIT / Apache-2.0 | 官方插件 |
| `tauri-plugin-opener` | 打开数据目录与外部链接 | MIT / Apache-2.0 | 官方插件 |
| `tokio` | 异步运行时（按需最小特性集） | MIT | 不启用 `full`，控制编译与体积 |
| `rusqlite` (`bundled`) | 本地 SQLite 数据库 | MIT（SQLite 为 Public Domain） | 内存最轻、静态内嵌零 DLL 依赖 |
| `reqwest` (`rustls-tls`, `json`, `stream`) | 订阅下载与内核 REST API 调用 | MIT / Apache-2.0 | 纯 Rust TLS，无 OpenSSL 依赖 |
| `tokio-tungstenite` | 内核 `/traffic`、`/logs`、`/connections` WebSocket 客户端 | MIT / Apache-2.0 | 事件推送取代轮询 |
| `serde` / `serde_json` | 数据序列化 | MIT / Apache-2.0 | Rust 标准 |
| `serde_yaml_ng`（或 `serde_yml`） | Clash YAML 订阅解析与 `runtime.yaml` 合成 | MIT / Apache-2.0 | 维护活跃的轻量 YAML 解析库 |
| `windows-sys` / `winreg` | 注册表系统代理、WinINet 刷新、Job Object、DPAPI、UAC 权限检测 | MIT / Apache-2.0 | 严格限定在 `platform/windows/` |
| `tracing` / `tracing-subscriber` | 结构化日志与脱敏输出 | MIT | 搭配自定义脱敏层与 5MB×3 轮转 |
| `uuid` / `chrono` / `thiserror` / `url` / `sha2` | ID、时间、错误类型、URL 脱敏、文件哈希校验 | MIT / Apache-2.0 | 基础工具集 |

---

## 4. 前端依赖清单（`package.json` 规划）

全部采用 MIT / ISC 许可证，严禁引入大型后台管理 UI 框架：

| 包名 | 用途 | 许可证 | 说明 |
| :--- | :--- | :--- | :--- |
| `vue` (v3) | UI 响应式框架（Composition API） | MIT | 轻量核心 |
| `vue-router` (v4) | 6 大主视图路由 | MIT | 官方路由 |
| `pinia` | 轻量状态管理 | MIT | 仅存视图状态 |
| `@tauri-apps/api` 及官方插件 JS 绑定 | IPC Command 与 Event 桥接 | MIT / Apache-2.0 | 前端通信唯一入口 |
| `tailwindcss` (v4) + `@tailwindcss/vite` | 原子化轻量样式与深浅色主题 | MIT | 编译裁剪，零多余 CSS |
| `lucide-vue-next` | 统一几何线条图标 | ISC | 按需 Tree-shaking |
| `typescript` / `vite` / `vue-tsc` / `vitest` | 构建、类型检查与单元测试（仅开发依赖） | MIT | 不进入最终运行包 |

---

## 5. 各阶段许可证与合规检查门禁

- **Phase 1**：初始化仓库时落位 `LICENSE`（MIT）与 `THIRD_PARTY_NOTICES.md`，确认全部包名、应用名、窗口标题不含 `mihomo`。
- **Phase 3**：集成官方代理内核二进制时，同步归档其精确版本号、SHA-256 校验脚本与 `licenses/GPL-3.0.txt`。
- **Phase 4**：集成 `wintun.dll` 时，同步归档 `licenses/WINTUN-LICENSE.txt` 与官方签名校验记录。
- **Phase 5（打包前终审）**：
  - 使用 `cargo-license` / `pnpm licenses list` 自动扫描全部传递依赖，确认 Vectra 自有模块无任何意外 GPL 传染依赖；
  - 核查安装包内已完整打包 `LICENSE`、`THIRD_PARTY_NOTICES.md`、`licenses/GPL-3.0.txt`、`licenses/WINTUN-LICENSE.txt`；
  - 核查软件“设置 → 关于”页面完整展示 Vectra（MIT）与 Mihomo（GPL-3.0 + 官方源码链接）、Wintun 声明。
