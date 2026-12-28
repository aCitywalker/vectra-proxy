# Vectra Windows 系统集成与兼容性方案（WINDOWS COMPATIBILITY）

> **目标平台**：Windows 10（1903 及以上，64 位）与 Windows 11（64 位）  
> **核心原则**：非破坏性代理修改、零孤儿进程、异常退出可自愈、权限最小化、绝不误伤用户现有网络工具

---

## 1. Windows 系统代理控制与防破坏机制

### 1.1 底层实现机制

Windows 系统代理配置位于当前用户注册表：

- **注册表路径**：`HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Internet Settings`
- **关键键值**：
  - `ProxyEnable` (`REG_DWORD`)：`1` 开启 / `0` 关闭
  - `ProxyServer` (`REG_SZ`)：代理地址（默认 `127.0.0.1:7897`，避开常见 `7890` 端口）
  - `ProxyOverride` (`REG_SZ`)：局域网与本机绕过列表：`localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;*.local;<local>`
  - `AutoConfigURL` (`REG_SZ`)：仅备份保留，绝不擅自清除

**生效刷新（必须调用）**：写入注册表后，必须顺序调用 WinINet API 使浏览器与系统应用立刻感知变更：
1. `InternetSetOptionW(NULL, INTERNET_OPTION_SETTINGS_CHANGED, NULL, 0)`
2. `InternetSetOptionW(NULL, INTERNET_OPTION_REFRESH, NULL, 0)`

### 1.2 “修改前快照 + 归属签名校验”防覆盖机制

在本机 Phase 0 检查中，已实测发现系统当前开启着 `127.0.0.1:7890` 代理。为保证 Vectra 绝不破坏其他软件或公司代理配置，严格执行以下流程：

1. **开启前快照**：首次启用 Vectra 系统代理时，读取注册表原始值并持久化到 SQLite `runtime_state.pre_proxy_snapshot_json`，同时记录 `applied_proxy_signature = "127.0.0.1:7897"` 与 `proxy_dirty = 1`。
2. **关闭/退出时归属校验**：
   - 若当前注册表 `ProxyServer` **仍等于** `applied_proxy_signature` → 安全还原为 `pre_proxy_snapshot_json`（原无代理则关闭，原有 `127.0.0.1:7890` 则原样恢复）并触发 `InternetSetOptionW` 刷新，清零 `proxy_dirty`。
   - 若当前注册表 `ProxyServer` **已被其他程序或用户改写** → **严禁覆写覆盖**，保留外部当前配置，仅清零 `proxy_dirty` 并向用户给出温和提示。

---

## 2. 异常退出后的系统代理恢复方案（三层防线）

| 防线层级 | 覆盖场景 | 技术实现 |
| :---: | :--- | :--- |
| **第一层：优雅退出与系统会话钩子** | 托盘退出、菜单退出、Windows 关机/重启/注销 | 拦截 Tauri 退出事件以及 Windows `WM_QUERYENDSESSION` / `WM_ENDSESSION` 消息，在退出前同步恢复注册表快照并停止外部代理内核。 |
| **第二层：Windows Job Object 防孤儿** | Vectra 崩溃、Panic 或任务管理器强杀 | 创建 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` 作业对象并绑定外部代理内核子进程。主进程一旦非正常终止，Windows 内核立即自动结束子进程，**零孤儿进程、零端口残留**，且绝不会误杀本机其他同名软件。 |
| **第三层：启动自愈 + 独立一键修复入口** | 强杀、蓝屏、断电导致注册表停留在失效端口 | 1. **下次启动自动修复**：检测到 `proxy_dirty == 1` 且注册表仍指向失效的 Vectra 代理地址时，自动恢复快照并弹出通知。<br>2. **命令行与开始菜单修复入口**：支持 `Vectra.exe --restore-proxy` 无窗口秒级修复，并在安装包开始菜单中提供“Vectra 网络代理修复”快捷方式。 |

> **轻量化取舍**：不常驻额外的后台守护进程，避免多出一个长期吃内存且易被杀毒软件误报的后台进程；三层防线兼顾极致轻量与高可靠恢复。

---

## 3. TUN 模式技术方案（Phase 4 进阶功能）

TUN 模式只有在 Phase 4 完成全部真实验证后才会对外标示为可用，未验证前严禁开启或伪装可用。

### 3.1 必要依赖

- **`wintun.dll`（官方签名 `amd64` 二进制）**：由 WireGuard LLC 提供，放置于内核运行同级资源目录，并做 SHA-256 完整性校验。
- **虚拟网卡专属命名**：命名为 `Vectra`（不与其他 VPN/代理工具默认网卡重名，亦符合下游命名合规要求）。

### 3.2 管理员权限模型

- **第一版主推方案（日常标准权限 + 开启 TUN 按需 UAC 提权）**：
  - 日常使用系统代理模式以普通用户权限运行，安全、支持拖放导入、不弹 UAC。
  - 用户开启 TUN 时，检测当前进程令牌是否已提权；若未提权，弹出简明中文说明并通过 `ShellExecuteW("runas")` 请求一次 UAC 提权重启。
- **后续可选演进**：架构预留轻量 Windows Service 模式（`VectraService`），待第一版稳定后再按需评估。

### 3.3 冲突防护与真实闭环校验

1. **冲突网卡预检测**：开启 TUN 前扫描本机已激活网卡，若发现其他 VPN/TUN 适配器（如 WireGuard、OpenVPN、其他 Clash 类虚拟网卡）处于活跃状态，提前提示用户可能发生路由冲突。
2. **真实可用性校验**：开启 TUN 后必须依次确认：管理员权限有效 → `wintun.dll` 校验通过 → 代理内核成功加载 TUN 配置 → Windows 实际出现 `Vectra` 虚拟网卡。任一环节失败立即自动回滚关闭 TUN 并给出明确中文错误原因。
3. **退出清理**：关闭 TUN 或退出应用时，先优雅通知内核销毁虚拟网卡与路由表（最长等待 3 秒），避免残留死路由。

---

## 4. 系统托盘、开机自启与单实例控制

1. **系统托盘（`TrayIconBuilder`）**：
   - 左键单击快速切换显示/隐藏主窗口。
   - 右键菜单：当前状态只读行、快速连接/断开、代理模式切换（规则/全局/直连）、系统代理独立开关、打开主窗口、退出 Vectra。
   - 勾选“关闭窗口时最小化到托盘”后，拦截关闭按钮隐藏窗口并暂停前端高频流量事件推送。
2. **开机启动（`tauri-plugin-autostart`）**：
   - 写入当前用户 `HKCU\...\Run`（无需管理员权限），附带 `--silent` 参数开机静默驻留托盘；若开启“启动时自动连接”，则在后台静默建立连接。
3. **单实例保护（`tauri-plugin-single-instance`）**：
   - 防止重复打开多个实例造成数据库锁或端口冲突；二次启动时自动唤醒已有主窗口。

---

## 5. Windows 打包、防火墙与防误报兼容性

- **安装包命名与模式**：使用 NSIS 生成 `Vectra-<version>-x64-setup.exe`（默认 `perUser` 安装至 `%LOCALAPPDATA%\Vectra`，日常安装卸载无需管理员权限），卸载前自动安全关闭运行中的 Vectra 并还原系统代理。
- **防火墙友好**：默认关闭局域网共享（`allow-lan: false`），仅监听 `127.0.0.1`，不触发 Windows 防火墙公网入站拦截提示。
- **透明安全交付**：外部代理内核与 `wintun.dll` 均严格采用上游官方未修改签名/校验版本，并在发布说明中提供 SHA-256 校验值与 SmartScreen 首次运行说明。
