# Vectra

**Lightweight Proxy Client for Windows — *Simple. Fast. Connected.***

Vectra 是一款面向 Windows 的现代化、轻量级桌面代理客户端，基于 **Tauri 2 + Vue 3 + TypeScript + Rust + SQLite** 构建，以独立进程方式集成 **Mihomo** 代理内核，追求极简界面、快速启动、低内存占用与稳健的 Windows 系统集成。

> **当前状态**：已完成 **Phase 0（架构设计）**、**Phase 1（桌面 UI 原型）**、**Phase 2（SQLite 与订阅管理）**、**Phase 3（Mihomo 代理内核集成）** 与 **Phase 4（Windows 系统代理安全恢复、系统托盘、开机自启、单实例与 TUN 模式）**，即将进入 Phase 5（全量测试与 NSIS 安装包交付）。

---

## 本地运行与构建（Phase 1）

```powershell
# 安装前端依赖
pnpm install

# 运行前端单元测试与类型检查
pnpm test
pnpm build

# 启动桌面端开发预览
pnpm tauri dev

# 构建 Release 桌面可执行文件
pnpm tauri build --no-bundle
```

---

## 核心技术栈

- **桌面框架**：Tauri 2
- **前端界面**：Vue 3 + TypeScript + Vite + Pinia + Vue Router + Tailwind CSS
- **核心后端**：Rust（配置管理、订阅解析、SQLite 持久化、独立进程托管、Windows 系统集成）
- **本地存储**：SQLite（`rusqlite` bundled）+ Windows DPAPI 敏感字段加密
- **代理内核**：Mihomo（官方未修改独立外部进程，通过本机 API 通信）

---

## Phase 0 设计文档导航

- [技术设计文档 (`docs/TECHNICAL_DESIGN.md`)](docs/TECHNICAL_DESIGN.md)
- [系统架构设计 (`docs/ARCHITECTURE.md`)](docs/ARCHITECTURE.md)
- [Windows 系统集成与兼容性方案 (`docs/WINDOWS_COMPATIBILITY.md`)](docs/WINDOWS_COMPATIBILITY.md)
- [依赖清单与开源许可证合规说明 (`docs/DEPENDENCIES_AND_LICENSES.md`)](docs/DEPENDENCIES_AND_LICENSES.md)
- [分阶段开发计划 (`docs/DEVELOPMENT_PLAN.md`)](docs/DEVELOPMENT_PLAN.md)

---

## 开源许可证

- **Vectra 自有源码**：采用 [MIT License](LICENSE) 开源。
- **第三方组件**：随附或集成的外部代理内核（Mihomo，GPL-3.0）及驱动库（Wintun）各自保留其原有许可证与版权声明，详见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 与 [docs/DEPENDENCIES_AND_LICENSES.md](docs/DEPENDENCIES_AND_LICENSES.md)。
