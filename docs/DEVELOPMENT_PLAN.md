# Vectra 分阶段开发计划（DEVELOPMENT PLAN）

> **项目根目录**：`F:\personal\clash\vectra-proxy`  
> **Git 仓库名**：`vectra-proxy`（自有代码 MIT License）  
> **开发纪律**：按阶段顺序推进、不一次性生成全部代码、每阶段必须实测验收、每阶段以清晰中文汇报结果后再推进下一阶段。

---

## 阶段路线图

```mermaid
flowchart LR
    P0["Phase 0: 调研与设计 (已定案)"]
    P1["Phase 1: 环境配置与桌面 UI 原型"]
    P2["Phase 2: SQLite 与订阅配置业务"]
    P3["Phase 3: Mihomo 内核独立进程集成"]
    P4["Phase 4: Windows 系统集成与 TUN"]
    P5["Phase 5: 全量测试、性能验证与安装包交付"]

    P0 --> P1 --> P2 --> P3 --> P4 --> P5
```

---

## Phase 0：技术调研与架构设计（当前阶段 — 已定案）

- **已完成**：
  - 本机 Windows 开发环境与系统代理现状实测检查；
  - 确定技术栈：**Tauri 2 + Vue 3 + TypeScript + Rust + SQLite + Mihomo**；
  - 建立独立项目目录 `F:\personal\clash\vectra-proxy`（不干扰工作区已有文件）；
  - 确定许可证策略：Vectra 自有代码 **MIT License**，Mihomo **GPL-3.0** 严格进程隔离，严格遵守下游命名不含 `mihomo` 规范；
  - 完成全部 5 份架构与技术文档，并初始化本地 Git 仓库与 `LICENSE` / `THIRD_PARTY_NOTICES.md`。
- **GitHub 托管准备**：本地 Git 仓库已就绪；为确保账户安全，待用户确认本机 GitHub CLI 认证账号与仓库可见性（公开/私有）后安全推送至 `vectra-proxy`（绝不在代码、配置或日志中记录明文密码）。

---

## Phase 1：环境准备与可运行的桌面 UI 原型

### 1.0 前置编译环境配置
- 通过 `winget` / 官方安装器补齐缺失环境：
  1. **Visual Studio Build Tools**（MSVC C++ 工具链 + Windows SDK）；
  2. **Rust 工具链**（`rustup` + `stable-x86_64-pc-windows-msvc`）。
- **磁盘保护**：将 `RUSTUP_HOME`、`CARGO_HOME` 及 Rust 编译缓存目录优先配置到空间充足的 `F:` 盘（245 GB 空闲），保护 `C:` 盘（16.9 GB 空闲）。

### 1.1 原型开发任务
- 在 `F:\personal\clash\vectra-proxy` 内初始化 Tauri 2 + Vue 3 + TypeScript + Pinia + Vue Router + Tailwind CSS v4 工程骨架。
- 设计并生成 **Vectra 几何品牌 Logo**（SVG 源文件、Windows `.ico`、双态托盘图标）。
- 搭建左侧导航（Overview / Profiles / Proxies / Rules / Connections / Settings）+ 右侧内容区主框架。
- 完成 6 大页面的极简现代 UI、浅色/深色/跟随系统主题切换、窗口响应式适配与基础弹窗交互。
- **模拟数据隔离**：使用独立 `src/mocks/` 适配器，并在 UI 清晰提示当前为“原型演示数据”，确保后续阶段一键替换且绝不混淆。

### 1.2 阶段验收测试
- `pnpm run build`、`vue-tsc --noEmit`、`cargo check` 全部通过；
- Windows 桌面真实启动 Vectra 窗口，实测 6 页面切换、主题切换、弹窗与缩放；
- 采集并汇报 **Phase 1 性能基线**（冷启动时间、空闲内存）。

---

## Phase 2：SQLite 持久化与真实订阅/配置业务

### 2.1 核心开发任务
- 集成 `rusqlite`（bundled）并实现 Schema 自动迁移（`profiles`、`settings`、`proxy_selections`、`runtime_state`、`operation_logs`）。
- 实现 `platform/windows/secret.rs`（Windows DPAPI 加密）及统一日志脱敏过滤器。
- 实现订阅管理真实 Rust 后端与前端联调：
  - 添加订阅 URL（自定义名称、重复检测、10s 连接/30s 总超时、YAML 结构与节点数解析、失败保留旧配置）；
  - 导入本地 `.yaml` / `.yml` 文件；
  - 修改名称/地址、更新单个/全部订阅、切换激活订阅、删除确认弹窗。
- 实现设置页真实持久化、配置导入/导出、恢复默认设置与打开数据目录。

### 2.2 阶段验收测试
- Rust 自动化单元/集成测试覆盖：正常 YAML 解析、畸形 YAML 拒绝且旧配置完好、下载超时处理、重复订阅防护、DPAPI 加解密、日志脱敏（确认零敏感明文泄露）；
- 重启应用验证订阅列表、激活状态与全部设置持久保留。

---

## Phase 3：Mihomo 独立代理内核集成

### 3.1 核心开发任务
- 编写官方 Mihomo Windows `amd64` 稳定版下载与 SHA-256 校验脚本，随附 `licenses/GPL-3.0.txt` 与版本元数据（严禁复制任何 GPL 源码）。
- 实现 `ProxyCore` Trait 与独立进程适配器：
  - 合成 `runtime.yaml`（默认混合端口 `7897`、本机随机可用控制端口 + 随机高强度 `secret`）；
  - 启动前强制执行 `-t` 配置校验；
  - 进程启动、停止、重启、崩溃检测与真实状态机同步。
- 对接真实内核 REST/WebSocket API：
  - `/version` 就绪探测与版本展示；
  - `/proxies` 与 `PUT /proxies/:name` 节点与策略组真实读取/切换（切换结果写入 SQLite）；
  - `/proxies/:name/delay` 真实延迟测试（区分：测试中 / 成功 ms / 超时 / 失败 / 未测试，绝不造假）；
  - `PATCH /configs` 真实切换 `Rule` / `Global` / `Direct` 并展示规则摘要；
  - `/traffic` 单连接 1Hz 节流流量统计（窗口隐藏自动暂停推送）；
  - `/connections` 按需活跃连接查看与单条/全部断开；
  - `/logs` 脱敏日志流与 5MB×3 文件轮转。
- 彻底清除前端模拟数据，全页面接入真实数据。

### 3.2 阶段验收测试
- 真实启动内核并验证通过 `127.0.0.1:7897` 转发代理流量；
- 验证节点延迟测试真实反映成功/超时/失败；
- 验证规则/全局/直连切换与内核真实配置一致；
- 验证内核被外部意外终止时状态机准确切换为 `Error` 并支持恢复；
- 采集并汇报 **Phase 3 运行态性能基线**。

---

## Phase 4：Windows 系统级集成与 TUN 模式

### 4.1 核心开发任务
- 实现 Windows 系统代理控制（注册表读写 + `InternetSetOptionW` 立即刷新 + 修改前快照 + 归属签名校验，绝不覆写其他代理软件）。
- 实现三层防孤儿与异常恢复（Windows Job Object + 优雅退出/关机钩子 + 启动自愈与 `--restore-proxy` 一键恢复命令）。
- 实现系统托盘（双态图标、快捷菜单、关闭最小化到托盘）、开机自启（`--silent` 静默驻留）与单实例保护。
- 实现进阶 **TUN 模式**：官方 `wintun.dll` 集成与校验、管理员权限检测与按需 UAC 提权引导、冲突 VPN 网卡预检、真实虚拟网卡可用性闭环校验与失败自动回滚。

### 4.2 阶段验收测试
- 在本机已有代理（`127.0.0.1:7890`）与无代理两种前提下，实测开启/关闭、正常退出、强杀后启动自愈、外部修改后不覆盖四类场景；
- 强杀 `Vectra.exe` 后验证内核进程自动消失（零孤儿）且不影响其他无关进程；
- 实测非管理员与管理员下的 TUN 开启引导、虚拟网卡建立、流量接管与退出清理。

---

## Phase 5：全量测试、性能优化与 Windows 安装包交付

### 5.1 核心交付任务
- 执行完整测试矩阵：功能测试、配置/订阅/网络/内核异常测试、代理恢复测试、长时间运行内存与日志轮转测试。
- 对比 Phase 1 / Phase 3 / Phase 5 性能数据并针对瓶颈调优，形成真实性能实测报告。
- 执行开源许可证传递依赖终审（MIT + GPL-3.0 聚合合规 + 命名检查）。
- 构建 NSIS 安装包（`Vectra-<version>-x64-setup.exe`），实测全新安装、运行、代理修复快捷方式与卸载清理。
- 交付完整中文 `README.md`、使用说明、构建说明、故障排查指南与 `THIRD_PARTY_NOTICES.md`。

---

## 主要风险与应对

| 风险 | 等级 | 应对措施 |
| :--- | :---: | :--- |
| 本机缺少 Rust / MSVC 工具链且 C 盘仅剩 16.9 GB | 高 | Phase 1 首步配置工具链并将 Cargo/Rustup/编译缓存放在 F 盘 |
| 测试阶段误影响本机现有 `127.0.0.1:7890` 系统代理 | 高 | 默认端口定为 `7897`；Phase 4 测试前先留存注册表备份，严格执行归属还原 |
| 第三方依赖意外引入 GPL Rust Crate 破坏 MIT 边界 | 中 | 严格审批依赖并在 Phase 5 使用许可证扫描工具自动核查 |
| 各类 Clash 订阅存在非标准写法 | 中 | 核心转发完全交给 Mihomo 自身解析并通过 `-t` 预检，不强行重写用户规则 |
| GitHub 托管凭据安全风险 | 高 | 严禁将明文密码写入代码、Git 远程 URL 或日志；统一使用 `gh auth` OAuth 或个人访问令牌（PAT） |
