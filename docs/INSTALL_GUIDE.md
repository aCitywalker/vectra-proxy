# Vectra 中文安装、升级与卸载指南

本指南帮助您在 Windows 10 / Windows 11 电脑上正确安装、配置、升级与卸载 **Vectra v0.1.0**。

---

## 一、系统环境与组件说明

Vectra 采用模块化轻量设计，清晰区分以下四个独立部分：

| 组件 | 说明 | 获取方式 | 许可证 |
|---|---|---|---|
| **Vectra 主程序** | 桌面客户端（Tauri 2 + Rust + Vue 3），约 6.72 MB | 包含在 `Vectra-0.1.0-x64-setup.exe` 安装包内 | MIT |
| **WebView2 运行环境** | 微软官方桌面界面渲染引擎（Windows 11 及新版 Windows 10 已内置） | 若系统缺失，安装程序会自动引导下载微软官方轻量安装器 | Microsoft |
| **Mihomo 代理内核** | 负责真实流量代理转发的独立外部进程（推荐 `v1.19.36`） | 首次启动后在应用内一键下载并校验 SHA-256，或手动离线导入 | GPL-3.0 |
| **Wintun 驱动库（可选）** | 仅开启 TUN 虚拟网卡模式时需要的官方签名驱动（`0.14.1`） | 需使用 TUN 时在「设置 → 网络设置」一键下载并校验 SHA-256 | WireGuard |

> **系统要求**：Windows 10（1903 及以上）或 Windows 11，64 位（x64 / x86_64）处理器，建议可用磁盘空间 ≥ 150 MB。不需要安装 Node.js、Rust 或任何开发工具。

---

## 二、校验安装包完整性（推荐）

下载 `Vectra-0.1.0-x64-setup.exe` 后，可在 PowerShell 中核对 SHA-256 校验值：

```powershell
Get-FileHash .\Vectra-0.1.0-x64-setup.exe -Algorithm SHA256
```

- **v0.1.0 官方校验值**：`57fc38dff09d404f6aea65ea41e176fa9044896eca3895d8e44faa56c2015189`

---

## 三、安装步骤

1. 双击运行 **`Vectra-0.1.0-x64-setup.exe`**。
2. 阅读并确认 MIT 许可协议。
3. **选择安装目录**：默认安装至当前用户的 `%LOCALAPPDATA%\Vectra`（无需管理员权限即可完成安装），也可以点击「浏览」自定义任意磁盘路径（如 `D:\Apps\Vectra`）。
4. 等待数秒完成文件释放，安装程序将自动：
   - 在 **开始菜单 → Vectra** 中创建主程序快捷方式与 **「恢复 Windows 系统代理」** 应急快捷方式；
   - 在安装目录 `licenses\` 下附带完整的 MIT、GPL-3.0、Wintun 及第三方组件许可证文本。
5. 在完成界面可自主勾选：
   - **创建桌面快捷方式**（可选）；
   - **立即运行 Vectra**。

---

## 四、首次启动与代理内核准备

首次打开 Vectra 后，软件会自动检测代理内核状态：

### 方式 A：在线一键安装官方内核（推荐）
1. 在 **首页顶部提示条** 或 **设置 → 内核设置** 中点击 **「一键安装官方内核」**。
2. Vectra 将从 GitHub 官方发布源下载 `mihomo-windows-amd64-compatible-v1.19.36.zip`，并严格比对官方 SHA-256 校验值后解压至个人数据目录 `%APPDATA%\app.vectra.proxy\core\mihomo.exe`。
3. 若本机已配置其他系统代理，Vectra 会自动读取当前系统代理完成下载。

### 方式 B：离线手动导入内核（无外网环境）
1. 在其他可联网设备上，从 Mihomo 官方发布页获取：
   - `https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.36`
   - 下载文件：`mihomo-windows-amd64-compatible-v1.19.36.zip`（或解压后的 `mihomo.exe`）。
2. 在 Vectra **设置 → 内核设置** 中点击 **「手动导入内核」**，选择该 `.zip` 或 `.exe` 文件即可完成验证与安装。

---

## 五、如何升级到新版本

1. 直接下载并运行新版 `Vectra-x.y.z-x64-setup.exe` 安装包。
2. 安装程序会自动执行以下安全步骤：
   - 通过 `vectra.exe --uninstall-cleanup` 安全停止旧版 Vectra 自己启动的 Mihomo 内核进程；
   - 若旧版正在接管系统代理，先将其安全恢复；
   - 关闭旧版主程序并覆盖更新安装目录中的程序文件。
3. **数据完整保留**：升级过程绝不会删除 `%APPDATA%\app.vectra.proxy` 目录，您原有的 **所有订阅、本地配置、节点选择记录与软件设置** 均会无缝保留。

---

## 六、如何卸载 Vectra

1. 打开 Windows **设置 → 应用 → 已安装的应用**（或控制面板 → 程序和功能），找到 **Vectra** 并点击 **卸载**（也可直接运行安装目录下的 `uninstall.exe`）。
2. 卸载程序在移除文件前会自动执行清理钩子：
   - 关闭 Vectra 自己启动的 Mihomo 内核进程（不会误杀其他软件进程）；
   - 若当前 Windows 系统代理仍由 Vectra 接管，自动恢复到 Vectra 修改前的原始代理设置；
   - 清理 Vectra 创建的 `Vectra` TUN 虚拟网卡。
3. **个人数据保留确认**：
   - 卸载向导中提供 **「删除应用数据」** 勾选框，**默认不勾选**。
   - **保持不勾选**：仅卸载程序本体，完整保留 `%APPDATA%\app.vectra.proxy` 中的订阅、设置与节点选择，日后重装即可自动恢复。
   - **主动勾选**：彻底删除个人数据目录。
