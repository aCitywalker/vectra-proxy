# Vectra

**Lightweight Proxy Client for Windows — *Simple. Fast. Connected.***

Vectra 是一款面向 Windows 的现代化、轻量级桌面代理客户端，采用 **Tauri 2 + Vue 3 + TypeScript + Rust + SQLite** 构建，以独立进程方式集成 **Mihomo** 代理内核，专注提供克制清晰的极简界面、秒级启动体验、低内存占用以及安全可回滚的 Windows 系统代理与 TUN 集成。

---

## 核心特性（v0.1.0 正式版）

- **极简清晰的 6 页面工作台**：首页（Overview）、订阅管理（Profiles）、节点管理（Proxies）、代理规则（Rules）、连接管理（Connections）、设置（Settings），支持浅色 / 深色 / 跟随 Windows 系统主题。
- **状态边界明确**：首页严格区分并实时展示 **代理内核运行状态**、**本地代理服务端口**、**Windows 系统代理状态** 与 **TUN 虚拟网卡状态**，绝不混淆概念。
- **安全可信的数据存储**：基于本地 SQLite（WAL 模式）持久化订阅、设置与节点选择；远程订阅地址经 **Windows DPAPI** 加密存储，所有日志与前端展示默认脱敏。
- **开箱即用的内置独立代理内核**：Windows 正式安装包默认内置经过 SHA-256 校验的官方 `Mihomo v1.19.36` 独立进程（部署于安装目录 `core\mihomo.exe`，与 `%APPDATA%` 用户数据严格分离），安装后无需访问 GitHub 下载内核；通过 `127.0.0.1` 回环 API 与随机 Bearer 密钥通信，配合 **Windows Job Object** 彻底杜绝孤儿进程，且始终保持用户原始订阅 YAML 只读不被修改。
- **订阅导入后自动测速**：远程订阅导入、本地 YAML 导入或订阅更新成功后自动触发后台全节点延迟测速（无需先连接代理、绝不私自开启系统代理或 TUN、不干扰现有连接），支持多订阅隔离、单节点实时更新与手动重新测速。
- **安全可恢复的 Windows 系统代理**：开启前完整快照原有 `ProxyEnable / ProxyServer / ProxyOverride / AutoConfigURL`，断开、退出或卸载时仅在仍由 Vectra 接管时恢复修改前的原始状态，绝不粗暴清空或覆盖用户手动修改；内置 `vectra.exe --restore-proxy` 紧急恢复入口。
- **经实机验证的 TUN 虚拟网卡模式**：集成官方签名 **Wintun 0.14.1**（SHA-256 校验），支持 UAC 管理员权限检测与按需提权、其他 VPN 网卡冲突检测、API + Win32 双重真实网卡校验、失败自动回滚以及 Windows 10 幽灵设备节点自愈。
- **完整版本化配置备份与恢复**：一键导出/导入订阅列表、节点选择记录与用户设置（`vectra-backup` v1），远程订阅地址仅以 DPAPI 密文保存，绝不明文导出；导入前完整校验，失败时零破坏保留现有数据。
- **Windows 正式安装包（NSIS）**：**19.63 MB**（已完整内置官方 `Mihomo v1.19.36` 内核），支持自定义安装目录、开始菜单与可选桌面快捷方式、覆盖升级同步更新内核并保留全部个人数据、卸载前自动清理内核/系统代理/虚拟网卡并明确询问是否保留用户数据。

---

## 性能实测（Windows 10 x64 Release 安装版）

| 指标 | 实测数据 |
|---|---|
| 安装包体积（`Vectra-0.1.0-x64-setup.exe`，含内置 Mihomo） | **19.63 MB** (`20,586,892 bytes`) |
| 主程序体积（`vectra.exe`） | **6.80 MB** (`7,132,672 bytes`) |
| 常规冷启动 / 热重启耗时 | **345 ms** / **76–78 ms** |
| Vectra 主进程私有内存 | **38.8 MB**（60 秒连续运行无增长） |
| WebView2 私有内存 | **156.8–170.7 MB** |
| Mihomo 内核空闲内存 / CPU | **59.7 MB** / **0.00%** |

---

## 文档导航

- [中文安装与升级卸载指南 (`docs/INSTALL_GUIDE.md`)](docs/INSTALL_GUIDE.md)
- [中文用户使用手册 (`docs/USER_GUIDE.md`)](docs/USER_GUIDE.md)
- [常见问题与故障排查 (`docs/TROUBLESHOOTING.md`)](docs/TROUBLESHOOTING.md)
- [系统架构设计 (`docs/ARCHITECTURE.md`)](docs/ARCHITECTURE.md)
- [技术设计文档 (`docs/TECHNICAL_DESIGN.md`)](docs/TECHNICAL_DESIGN.md)
- [Windows 兼容性设计 (`docs/WINDOWS_COMPATIBILITY.md`)](docs/WINDOWS_COMPATIBILITY.md)
- [第三方依赖与开源许可证清单 (`docs/DEPENDENCIES_AND_LICENSES.md`)](docs/DEPENDENCIES_AND_LICENSES.md)
- [完整第三方声明 (`THIRD_PARTY_NOTICES.md`)](THIRD_PARTY_NOTICES.md)
- [版本更新日志 (`CHANGELOG.md`)](CHANGELOG.md)

---

## 从源码构建（开发者）

前置环境：Node.js 20+、`pnpm` 9+、Rust 1.80+（MSVC 工具链）、Visual Studio 2022 C++ Build Tools、Windows 10/11 WebView2 Runtime。

```powershell
# 1. 安装前端依赖
pnpm install

# 2. 运行前端与 Rust 全部自动化测试
pnpm test
Set-Location src-tauri; cargo test; Set-Location ..

# 3. 启动桌面端开发模式
pnpm tauri dev

# 4. 构建 Release 可执行文件与 Windows NSIS 安装包
pnpm tauri build --bundles nsis
```

安装包默认生成于 `src-tauri/target/release/bundle/nsis/`。

---

## 开源许可证与合规声明

- **Vectra 自有源码**：遵循 [MIT License](LICENSE) 开源（Windows x64 全部 340 个 Rust 依赖与全部前端依赖均经 `cargo metadata` 审计确认不含任何 GPL/LGPL/AGPL 依赖）。
- **Mihomo 独立代理内核**：遵循 **GNU GPL-3.0**（全文见 [licenses/GPL-3.0.txt](licenses/GPL-3.0.txt)），以独立外部进程形式运行，未合并或静态链接至 Vectra 源码。
- **Wintun 驱动库**：遵循 WireGuard Prebuilt Binary License（全文见 [licenses/WINTUN-LICENSE.txt](licenses/WINTUN-LICENSE.txt)）。
- 完整版权与源码获取方式详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
