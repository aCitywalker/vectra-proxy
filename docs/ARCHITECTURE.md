# Vectra 系统架构设计文档（ARCHITECTURE）

> **项目正式名称**：Vectra  
> **发布版本**：v0.1.0（Phase 0–5 全部落地实现）  
> **Git 仓库名称**：`vectra-proxy`  
> **许可证边界**：Vectra 自有代码（MIT） ⇄ 独立进程接口（`127.0.0.1` REST / WebSocket + Windows Job Object） ⇄ Mihomo 代理内核（GPL-3.0）

---

## 1. 总体五层架构与许可证隔离边界

Vectra 采用严格的五层分层架构，同时在架构物理边界上清晰划分 **MIT 自有代码域** 与 **GPL-3.0 外部进程域**，确保模块解耦、安全可控、法律合规且面向未来 Android 扩展：

```mermaid
flowchart TB
    subgraph MIT_DOMAIN["Vectra 自有代码域 (MIT License — 零 GPL 源码混入)"]
        subgraph UI["前端表现层 (Vue 3 + TypeScript + Pinia + Tailwind)"]
            Views["视图: Overview / Profiles / Proxies / Rules / Connections / Settings"]
            Stores["Pinia 视图状态 (严禁包含内核/系统逻辑)"]
            Services["Typed IPC Services (src/services/)"]
            Views --> Stores --> Services
        end

        subgraph IPC["Tauri 2 安全通信边界"]
            Commands["Tauri Commands (请求/校验/响应)"]
            Events["Tauri Events (单向状态/流量推送)"]
            Caps["Capabilities 最小权限白名单"]
        end

        subgraph Core["跨平台核心业务层 (Rust — 100% 平台无关)"]
            StateMachine["真实连接状态机"]
            ProfileMgr["订阅下载、YAML 解析/校验与配置合成"]
            CoreClient["ProxyCore Trait 与本地 API 客户端"]
            TrafficMgr["流量聚合与 1Hz 节流推送"]
            LogMgr["脱敏日志管道与文件轮转"]
            DB["SQLite 仓储层 (rusqlite bundled)"]
        end

        subgraph Platform["平台适配层 (Platform Traits)"]
            Traits["SystemProxyAdapter / TunnelAdapter / ProcessManager / SecretStore / AutostartAdapter"]
            subgraph WinImpl["Windows 专属实现 (#[cfg(target_os = 'windows')])"]
                WinProxy["WinINet + 注册表快照与归属恢复"]
                WinJob["Windows Job Object 防孤儿进程"]
                WinDPAPI["Windows DPAPI 凭据加密"]
                WinTun["Wintun 检测 + 按需 UAC 提权"]
                WinTray["系统托盘与关机/注销清理钩子"]
            end
            subgraph AndroidFuture["未来 Android 实现 (当前不编码，仅预留边界)"]
                AndVpn["Android VpnService + TUN FD"]
                AndKey["Android Keystore"]
            end
            Traits --> WinImpl
            Traits -.-> AndroidFuture
        end
    end

    subgraph EXTERNAL_BIN["外部独立进程域 (聚合分发，无静态/动态代码链接)"]
        Mihomo["Mihomo 官方未修改二进制 (GPL-3.0)"]
        WintunDLL["wintun.dll 官方签名驱动库 (WireGuard License)"]
    end

    Services <--> Commands
    Events --> Stores
    Commands --> Core
    Core --> Events
    Core --> Traits
    CoreClient <-->|"仅通过 127.0.0.1 HTTP/WS + 随机 Bearer Secret"| Mihomo
    WinJob -->|"操作系统级进程生命周期托管"| Mihomo
    WinTun -.-> WintunDLL
```

---

## 2. 真实状态驱动的连接状态机

UI 上展示的连接状态**永远以 Rust 后端真实状态为准**，禁止仅因按钮点击就伪造“已连接”状态：

```mermaid
stateDiagram-v2
    [*] --> Disconnected
    Disconnected --> Connecting: 用户点击连接 / 启动自动连接
    Connecting --> Connected: 离线配置校验通过 + 内核 API 就绪 + 代理模式生效
    Connecting --> Error: 配置无效 / 端口冲突 / 内核超时 / TUN 提权失败
    Connected --> Disconnecting: 用户点击断开 / 退出软件
    Connected --> Error: 内核异常退出 / 探活连续失败
    Disconnecting --> Disconnected: 系统代理已安全还原 + 内核已停止
    Error --> Disconnected: 自动清理回滚完成 / 用户重置
    Error --> Connecting: 用户点击重试
```

### 双状态独立管理（核心架构约束）

- **内核运行状态（`coreRunning`）**：反映外部代理内核是否正在运行且控制 API 可响应。
- **系统代理状态（`systemProxyEnabled`）**：反映 Windows 注册表 `Internet Settings` 是否指向 Vectra 代理端口，且未遭到其他软件覆写。
- **TUN 模式状态（`tunEnabled`）**：反映 Wintun 虚拟网卡是否经过真实验证并处于运行状态。

三者独立追踪、清晰展示：例如用户可以保持内核运行以供局部应用使用，而单独关闭系统代理。

---

## 3. 关键业务时序图

### 3.1 连接建立与流量推送时序

```mermaid
sequenceDiagram
    participant User as 用户 (Vue UI)
    participant Cmd as Rust 状态机
    participant Cfg as 配置合成器
    participant Win as Windows 平台层
    participant Core as 独立代理内核进程

    User->>Cmd: invoke("connect")
    Cmd->>User: emit("vectra://state-changed", Connecting)
    Cmd->>Cfg: 合成 runtime.yaml (原订阅只读 + 用户端口/模式/随机 Secret)
    Cmd->>Core: 执行离线配置校验 (-t -f runtime.yaml)
    alt 校验失败
        Cmd->>User: emit("vectra://state-changed", Error + 中文原因)
    else 校验通过
        Cmd->>Win: 创建/绑定 Windows Job Object (KILL_ON_JOB_CLOSE)
        Cmd->>Core: 启动独立子进程 (127.0.0.1)
        Cmd->>Core: 轮询 GET /version 直至就绪 (最长 5s)
        Cmd->>Core: 恢复该订阅上次选中的节点 (PUT /proxies/:group)
        opt 系统代理开关已启用
            Cmd->>Win: 备份注册表快照 -> 写入 Vectra 代理 -> InternetSetOptionW 刷新
        end
        Cmd->>Core: 建立单条 /traffic WebSocket 流 (1Hz 聚合)
        Cmd->>User: emit("vectra://state-changed", Connected)
    end
```

### 3.2 订阅更新原子安全时序

```mermaid
sequenceDiagram
    participant User as 用户 (Profiles 页面)
    participant Prof as Rust ProfileManager
    participant Net as HTTP Client (带超时)
    participant Val as YAML & 内核校验器
    participant DB as SQLite

    User->>Prof: invoke("update_profile", id)
    Prof->>DB: 标记 updating（旧配置文件原封不动）
    Prof->>Net: DPAPI 解密 URL -> 下载（连接 10s / 总超时 30s）
    alt 网络失败或超时
        Prof->>DB: 记录脱敏错误，旧配置完好保留
        Prof->>User: 返回清晰中文提示
    else 下载成功
        Prof->>Val: 校验 YAML 结构与节点数 + 离线语法检查
        alt 格式无效
            Prof->>DB: 丢弃临时文件，旧配置完好保留
        else 校验通过
            Prof->>Prof: 原子替换本地 YAML 文件
            Prof->>DB: 更新 node_count / updated_at / status=success
            opt 为当前生效订阅且内核运行中
                Prof->>Prof: 重新合成 runtime.yaml 并热重载内核
            end
            Prof->>User: emit("vectra://profile-updated", success)
        end
    end
```

---

## 4. 独立工程目录结构规范

所有 Vectra 文件均严格收敛于独立目录 `F:\personal\clash\vectra-proxy\` 内，绝不触碰上层工作区其他文件：

```text
F:\personal\clash\vectra-proxy\         # 独立 Git 仓库根目录 (vectra-proxy)
├── LICENSE                             # Vectra 自有代码 MIT License
├── THIRD_PARTY_NOTICES.md              # 第三方开源组件与内核/驱动许可证声明
├── README.md                           # 项目简介、架构、构建与使用文档
├── .gitignore                          # 忽略构建产物、敏感配置、本地数据库与缓存
├── docs/                               # Phase 0 及各阶段设计文档
│   ├── TECHNICAL_DESIGN.md
│   ├── ARCHITECTURE.md
│   ├── DEVELOPMENT_PLAN.md
│   ├── WINDOWS_COMPATIBILITY.md
│   └── DEPENDENCIES_AND_LICENSES.md
├── src/                                # Vue 3 + TypeScript 前端（纯 UI 与状态展示）
│   ├── assets/                         # Vectra 品牌 SVG 与全局 CSS Tokens
│   ├── components/                     # 自研轻量通用组件（Button/Modal/Switch 等）
│   ├── layouts/                        # AppShell（左侧固定导航 + 右侧内容区）
│   ├── router/                         # Vue Router 路由
│   ├── stores/                         # Pinia 状态管理
│   ├── services/                       # 强类型 Tauri IPC 封装
│   ├── types/                          # 前后端对齐的数据类型定义
│   ├── utils/                          # 速率/时长格式化与脱敏展示
│   ├── views/
│   │   ├── overview/                   # 首页
│   │   ├── profiles/                   # 订阅管理
│   │   ├── proxies/                    # 节点管理
│   │   ├── rules/                      # 代理规则与模式
│   │   ├── connections/                # 连接管理
│   │   └── settings/                   # 应用设置
│   └── main.ts
├── src-tauri/                          # Rust 后端与 Tauri 2 配置
│   ├── src/
│   │   ├── commands/                   # Tauri Command 薄接口层
│   │   ├── core/                       # 状态机、流量聚合、事件推送、应用上下文
│   │   ├── proxy/                      # ProxyCore Trait、外部内核适配器与 API 客户端
│   │   ├── config/                     # 订阅下载、YAML 解析校验与 runtime.yaml 合成
│   │   ├── database/                   # SQLite 初始化、迁移与仓储
│   │   ├── platform/                   # 跨平台 Trait 边界
│   │   │   ├── mod.rs                  # 平台无关 Trait 与能力声明
│   │   │   └── windows/                # Windows 专属实现 (sysproxy/job/dpapi/tun/tray)
│   │   ├── utils/                      # 日志脱敏、错误模型、路径工具
│   │   ├── lib.rs                      # Tauri Builder 装配（兼容未来 mobile 入口）
│   │   └── main.rs                     # Windows 桌面入口
│   ├── capabilities/                   # Tauri 2 权限最小化声明
│   ├── icons/                          # Vectra 多尺寸图标与托盘图标
│   └── tauri.conf.json
├── resources/
│   ├── icons/                          # 品牌源矢量素材
│   └── core/                           # 外部代理内核与 Wintun 放置目录及校验说明
├── scripts/                            # 环境配置、官方二进制下载校验与性能测速脚本
├── tests/                              # 配置样本与集成测试用例
└── package.json
```

---

## 5. 面向未来 Android 扩展的隔离规范

当前阶段不创建 Android 工程、不写 Android 代码，但所有 Rust 模块强制执行以下边界，确保未来扩展 Android 只需新增平台实现：

| 层级 | 当前归属 | 未来 Android 复用率 | 强制边界规范 |
| :--- | :--- | :---: | :--- |
| 订阅解析 / YAML 合成 / 校验 | `src-tauri/src/config/` | **100%** | 统一使用 `PathBuf` 与应用私有目录 API，禁止硬编码 Windows 路径 |
| SQLite 数据仓储 | `src-tauri/src/database/` | **100%** | 敏感列仅存加密字节流，由 `SecretStore` Trait 负责加解密 |
| 状态机与本地 API 客户端 | `src-tauri/src/core/` & `proxy/` | **90%+** | 通过 `ProxyCore` Trait 隔离进程拉起方式（Windows 子进程 vs Android `VpnService` 绑定） |
| Windows 系统代理 / TUN / DPAPI | `src-tauri/src/platform/windows/` | 0%（Android 独立实现） | 全部 `windows-sys` / `winreg` 调用严格限定在 `#[cfg(target_os = "windows")]` 内，业务层零直接引用 |
| 前端能力适配 | `src/stores/` & `views/` | 业务 Store 100% 复用 | 前端通过 `get_platform_capabilities()` 动态判断系统代理/托盘/TUN 是否可用 |

---

## 6. 架构决策记录（ADR）

| 编号 | 主题 | 已定案决策 | 核心考量 |
| :---: | :--- | :--- | :--- |
| ADR-01 | 桌面框架 | Tauri 2 | 极致轻量、低内存、原生 Rust 底层系统集成与安全边界 |
| ADR-02 | 代理内核 | Mihomo（官方未修改独立进程） | 100% 兼容 Clash YAML 订阅与原生 Clash API，桌面端最稳定 |
| ADR-03 | 数据存储 | `rusqlite`（bundled） | 最低内存占用、无外部依赖、强限制前端直接操作数据库 |
| ADR-04 | 敏感信息加密 | Windows DPAPI（封装于 `SecretStore` Trait） | 依托系统用户凭据加密，无硬编码密钥风险，且易于跨平台替换 |
| ADR-05 | 进程防孤儿 | Windows Job Object (`KILL_ON_JOB_CLOSE`) | 内核级回收子进程，零孤儿残留，绝不按进程名误杀其他软件 |
| ADR-06 | 代理异常恢复 | 快照备份 + 归属签名校验 + 启动自愈 + 一键修复命令 | 不增常驻后台进程、不覆盖外部代理软件、崩溃断电后可秒级恢复 |
| ADR-07 | 许可证与命名合规 | Vectra 自有代码 **MIT**；Mihomo **GPL-3.0** 严格进程隔离；全项目名称禁用 `mihomo` 一词 | 满足 GPL-3.0 第 5 条聚合边界与上游官方下游命名要求，品牌清晰合规 |
