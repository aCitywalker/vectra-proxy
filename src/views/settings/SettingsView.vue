<script setup lang="ts">
import {
  CheckCircle2,
  FolderOpen,
  RotateCcw,
  Terminal,
  Upload,
  Download,
  RefreshCw,
} from 'lucide-vue-next'
import ToggleSwitch from '@/components/ToggleSwitch.vue'
import { useVectraStore } from '@/stores/useVectraStore'
import type { LanguagePreference, LogLevel, ThemePreference } from '@/types'

const store = useVectraStore()

function onThemeChange(theme: ThemePreference) {
  store.applyTheme(theme)
  store.pushToast('主题外观已更新', 'success')
}

function onLanguageChange(event: Event) {
  const val = (event.target as HTMLSelectElement).value as LanguagePreference
  store.settings.language = val
  store.pushToast(val === 'zh-CN' ? '语言已设为简体中文' : 'Language set to English (Phase 2 完善多语言)', 'info')
}

function onLogLevelChange(event: Event) {
  store.settings.logLevel = (event.target as HTMLSelectElement).value as LogLevel
  store.pushToast(`日志等级已调整为 ${store.settings.logLevel}`, 'info')
}

function handleCoreRestart() {
  store.appendLog('[原型模拟] 请求重启代理内核（真实内核重启将在 Phase 3 实现）')
  store.pushToast('内核重启交互已触发（Phase 3 接入真实内核）', 'info')
}

function handleConfigCheck() {
  store.appendLog('[原型模拟] 执行配置文件格式校验：通过')
  store.pushToast('配置检查通过（原型演示）', 'success')
}

function handlePrototypeAction(label: string) {
  store.pushToast(`${label}将在 Phase 2 接入本地存储后正式生效`, 'info')
}
</script>

<template>
  <div class="space-y-6 pb-4">
    <div>
      <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">设置</h1>
      <p class="mt-0.5 text-xs text-[var(--text-muted)]">
        常规偏好、Windows 网络参数、代理内核与高级维护选项
      </p>
    </div>

    <!-- 1. General Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        常规设置
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">主题外观</div>
            <div class="text-xs text-[var(--text-muted)]">支持浅色、深色或跟随 Windows 系统自动切换</div>
          </div>
          <div class="inline-flex rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-subtle)] p-0.5">
            <button
              v-for="opt in [
                { id: 'light', label: '浅色' },
                { id: 'dark', label: '深色' },
                { id: 'system', label: '跟随系统' },
              ] as Array<{ id: ThemePreference; label: string }>"
              :key="opt.id"
              type="button"
              class="cursor-pointer rounded-md px-2.5 py-1 text-xs font-medium transition-colors"
              :class="
                store.settings.theme === opt.id
                  ? 'bg-[var(--bg-surface)] text-[var(--text-primary)] shadow-2xs'
                  : 'text-[var(--text-muted)] hover:text-[var(--text-primary)]'
              "
              @click="onThemeChange(opt.id)"
            >
              {{ opt.label }}
            </button>
          </div>
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">界面语言</div>
            <div class="text-xs text-[var(--text-muted)]">选择界面显示语言</div>
          </div>
          <select
            :value="store.settings.language"
            class="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            @change="onLanguageChange"
          >
            <option value="zh-CN">简体中文</option>
            <option value="en-US">English</option>
          </select>
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">开机自动启动</div>
            <div class="text-xs text-[var(--text-muted)]">登录 Windows 时在后台静默启动 Vectra</div>
          </div>
          <ToggleSwitch v-model="store.settings.autostart" />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">启动时自动连接</div>
            <div class="text-xs text-[var(--text-muted)]">打开软件后自动连接上次选中的节点</div>
          </div>
          <ToggleSwitch v-model="store.settings.autoConnectOnStart" />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">最小化到系统托盘</div>
            <div class="text-xs text-[var(--text-muted)]">最小化窗口时隐藏任务栏图标，降低前台资源占用</div>
          </div>
          <ToggleSwitch v-model="store.settings.minimizeToTray" />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">关闭窗口时最小化到托盘</div>
            <div class="text-xs text-[var(--text-muted)]">点击右上角关闭按钮时不中断代理连接</div>
          </div>
          <ToggleSwitch v-model="store.settings.closeToTray" />
        </div>
      </div>
    </section>

    <!-- 2. Network Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        网络设置
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">Windows 系统代理</div>
            <div class="text-xs text-[var(--text-muted)]">
              独立于内核运行状态管理；退出时自动恢复修改前的系统设置
            </div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.systemProxy"
            @update:model-value="store.toggleSystemProxy"
          />
        </div>

        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="flex items-center gap-2 text-sm text-[var(--text-primary)]">
              <span>TUN 虚拟网卡模式</span>
              <span class="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[11px] text-[var(--text-muted)]">
                进阶 · Phase 4 开放
              </span>
            </div>
            <div class="text-xs text-[var(--text-muted)]">
              接管全系统 TCP/UDP 流量，需要 Wintun 驱动与管理员权限
            </div>
          </div>
          <ToggleSwitch
            :model-value="store.settings.tunMode"
            @update:model-value="store.toggleTunMode"
          />
        </div>

        <div class="grid grid-cols-1 gap-4 px-5 py-4 sm:grid-cols-3">
          <div>
            <label class="block text-xs text-[var(--text-muted)]">混合端口（HTTP + SOCKS）</label>
            <input
              v-model.number="store.settings.mixedPort"
              type="number"
              min="1024"
              max="65535"
              class="tabular-nums mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            />
          </div>
          <div>
            <label class="block text-xs text-[var(--text-muted)]">HTTP 端口</label>
            <input
              v-model.number="store.settings.httpPort"
              type="number"
              min="1024"
              max="65535"
              class="tabular-nums mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            />
          </div>
          <div>
            <label class="block text-xs text-[var(--text-muted)]">SOCKS 端口</label>
            <input
              v-model.number="store.settings.socksPort"
              type="number"
              min="1024"
              max="65535"
              class="tabular-nums mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            />
          </div>
        </div>
      </div>
    </section>

    <!-- 3. Core Settings -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        内核设置
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">代理内核版本</div>
            <div class="text-xs text-[var(--text-muted)]">{{ store.settings.coreVersion }}</div>
          </div>
          <span class="rounded-full bg-[var(--bg-subtle)] px-2.5 py-1 text-xs text-[var(--text-secondary)]">
            {{ store.coreRunning ? '运行中（模拟）' : '未启动' }}
          </span>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5">
          <div class="text-xs text-[var(--text-muted)]">内核维护与诊断操作</div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="store.logDrawerOpen = true"
            >
              <Terminal class="h-3.5 w-3.5" />
              查看日志
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="handleConfigCheck"
            >
              <CheckCircle2 class="h-3.5 w-3.5" />
              检查配置
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="handleCoreRestart"
            >
              <RefreshCw class="h-3.5 w-3.5" />
              重启内核
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- 4. Advanced & About -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div class="border-b border-[var(--border-subtle)] px-5 py-3 text-xs font-semibold text-[var(--text-secondary)]">
        高级设置与关于
      </div>

      <div class="divide-y divide-[var(--border-subtle)]">
        <div class="flex items-center justify-between px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">日志等级</div>
            <div class="text-xs text-[var(--text-muted)]">所有日志均自动脱敏，不记录密码与订阅 Token</div>
          </div>
          <select
            :value="store.settings.logLevel"
            class="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
            @change="onLogLevelChange"
          >
            <option value="debug">Debug</option>
            <option value="info">Info（推荐）</option>
            <option value="warning">Warning</option>
            <option value="error">Error</option>
          </select>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2 px-5 py-3.5">
          <div>
            <div class="text-sm text-[var(--text-primary)]">数据目录</div>
            <div class="font-mono text-xs text-[var(--text-muted)]">{{ store.settings.dataDir }}</div>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="handlePrototypeAction('打开数据目录')"
            >
              <FolderOpen class="h-3.5 w-3.5" />
              打开目录
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="handlePrototypeAction('配置导入')"
            >
              <Upload class="h-3.5 w-3.5" />
              导入设置
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
              @click="handlePrototypeAction('配置导出')"
            >
              <Download class="h-3.5 w-3.5" />
              导出设置
            </button>
            <button
              type="button"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-1.5 text-xs text-[var(--status-error)] hover:border-[var(--status-error)]"
              @click="store.resetSettings"
            >
              <RotateCcw class="h-3.5 w-3.5" />
              恢复默认
            </button>
          </div>
        </div>

        <div class="px-5 py-3.5 text-xs leading-relaxed text-[var(--text-muted)]">
          <div class="font-medium text-[var(--text-secondary)]">
            Vectra v{{ store.appMeta.version }} · {{ store.appMeta.license }} License
          </div>
          <p class="mt-1">
            Vectra 自有源码遵循 MIT 协议开源；独立外部代理内核（Mihomo）保持 GPL-3.0 许可证，以独立进程方式通过本地 API 通信，详见项目 THIRD_PARTY_NOTICES.md。
          </p>
        </div>
      </div>
    </section>
  </div>
</template>
