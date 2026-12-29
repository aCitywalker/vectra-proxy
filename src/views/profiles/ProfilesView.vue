<script setup lang="ts">
import { ref } from 'vue'
import {
  Check,
  FileUp,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
  X,
  AlertCircle,
  Loader2,
  Zap,
} from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'
import { formatLocalDateTime, formatRelativeTime } from '@/utils/format'
import type { ProfileItem } from '@/types'

const store = useVectraStore()

function normalizedUpdateState(item: ProfileItem): 'idle' | 'updating' | 'success' | 'failed' {
  if (store.updatingProfileIds[item.id] || item.status === 'updating') return 'updating'
  if (item.status === 'error' || item.status === 'failed') return 'failed'
  if (item.status === 'success') return 'success'
  return 'idle'
}

function updateStateLabel(state: 'idle' | 'updating' | 'success' | 'failed'): string {
  switch (state) {
    case 'updating':
      return '正在更新'
    case 'success':
      return '更新成功'
    case 'failed':
      return '更新失败'
    default:
      return '空闲'
  }
}

// Add / Edit modal state
const modalOpen = ref(false)
const editingItem = ref<ProfileItem | null>(null)
const formName = ref('')
const formUrl = ref('')
const formError = ref('')

// Delete confirmation modal
const deleteTarget = ref<ProfileItem | null>(null)

function openAddModal() {
  editingItem.value = null
  formName.value = ''
  formUrl.value = ''
  formError.value = ''
  modalOpen.value = true
}

function openEditModal(item: ProfileItem) {
  editingItem.value = item
  formName.value = item.name
  formUrl.value = ''
  formError.value = ''
  modalOpen.value = true
}

async function submitProfileForm() {
  if (store.submittingProfile) return
  formError.value = ''

  if (!formName.value.trim()) {
    formError.value = '请填写订阅名称'
    return
  }

  if (editingItem.value) {
    const res = await store.editProfile(editingItem.value.id, formName.value, formUrl.value)
    if (res.ok) {
      modalOpen.value = false
    } else {
      formError.value = res.error ?? '保存失败'
    }
    return
  }

  const trimmedUrl = formUrl.value.trim()
  if (!/^https?:\/\//i.test(trimmedUrl)) {
    formError.value = '请输入以 http:// 或 https:// 开头的有效订阅地址'
    return
  }

  const res = await store.addRemoteProfile(formName.value, trimmedUrl)
  if (res.ok) {
    modalOpen.value = false
  } else {
    formError.value = res.error ?? '添加订阅失败'
  }
}

async function confirmDelete() {
  if (!deleteTarget.value) return
  const targetId = deleteTarget.value.id
  deleteTarget.value = null
  await store.deleteProfile(targetId)
}
</script>

<template>
  <div class="space-y-5">
    <!-- Header -->
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">订阅管理</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          管理远程订阅与本地配置文件，订阅地址经 Windows DPAPI 加密存储并默认脱敏显示
        </p>
      </div>

      <div class="flex items-center gap-2">
        <button
          type="button"
          :disabled="store.submittingProfile"
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-55"
          @click="store.importLocalProfileWithDialog"
        >
          <Loader2 v-if="store.submittingProfile" class="h-3.5 w-3.5 animate-spin" />
          <FileUp v-else class="h-3.5 w-3.5" />
          导入本地配置
        </button>

        <button
          type="button"
          :disabled="store.updatingAllProfiles"
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-not-allowed disabled:opacity-55"
          @click="store.updateAllProfiles"
        >
          <RefreshCw
            class="h-3.5 w-3.5"
            :class="{ 'animate-spin': store.updatingAllProfiles }"
          />
          {{ store.updatingAllProfiles ? '更新中…' : '更新全部' }}
        </button>

        <button
          type="button"
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent)] px-3.5 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)]"
          @click="openAddModal"
        >
          <Plus class="h-3.5 w-3.5" />
          添加订阅
        </button>
      </div>
    </div>

    <!-- Profiles List -->
    <section class="overflow-hidden rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)]">
      <div
        v-if="store.loadingProfiles"
        class="flex items-center justify-center gap-2 px-6 py-12 text-xs text-[var(--text-muted)]"
      >
        <Loader2 class="h-4 w-4 animate-spin" />
        <span>正在读取本地订阅列表…</span>
      </div>

      <div
        v-else-if="store.profiles.length === 0"
        class="px-6 py-12 text-center text-xs text-[var(--text-muted)]"
      >
        本地数据库暂无订阅配置，点击右上角「添加订阅」或「导入本地配置」开始使用。
      </div>

      <div
        v-for="item in store.profiles"
        v-else
        :key="item.id"
        class="flex flex-col gap-3 border-b border-[var(--border-subtle)] px-5 py-4 transition-colors last:border-b-0 sm:flex-row sm:items-center sm:justify-between"
        :class="item.isActive ? 'bg-[var(--accent-soft)]/50' : 'hover:bg-[var(--bg-surface-hover)]'"
      >
        <div
          class="flex min-w-0 flex-1 cursor-pointer items-start gap-3"
          @click="store.setActiveProfile(item.id)"
        >
          <div
            class="mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-full border transition-colors"
            :class="
              item.isActive
                ? 'border-[var(--accent)] bg-[var(--accent)] text-white'
                : 'border-[var(--border-strong)] bg-transparent'
            "
          >
            <Check v-if="item.isActive" class="h-3 w-3" :stroke-width="2.5" />
          </div>

          <div class="min-w-0 flex-1">
            <div class="flex flex-wrap items-center gap-2">
              <span class="truncate text-sm font-medium text-[var(--text-primary)]">
                {{ item.name }}
              </span>
              <span
                class="rounded bg-[var(--bg-subtle)] px-1.5 py-0.5 text-[11px] text-[var(--text-muted)]"
              >
                {{ item.sourceType === 'remote' ? '远程订阅' : '本地文件' }}
              </span>
              <span
                v-if="item.isActive"
                class="rounded bg-[var(--accent-soft)] px-1.5 py-0.5 text-[11px] font-medium text-[var(--accent-text)]"
              >
                当前使用
              </span>
              <span
                v-if="item.sourceType === 'remote'"
                class="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px]"
                :class="
                  normalizedUpdateState(item) === 'updating'
                    ? 'bg-[var(--accent-soft)] text-[var(--accent-text)]'
                    : normalizedUpdateState(item) === 'success'
                      ? 'bg-[var(--status-connected-bg)] text-[var(--status-connected)]'
                      : normalizedUpdateState(item) === 'failed'
                        ? 'bg-[var(--status-error-bg)] text-[var(--status-error)]'
                        : 'bg-[var(--bg-subtle)] text-[var(--text-muted)]'
                "
              >
                <Loader2
                  v-if="normalizedUpdateState(item) === 'updating'"
                  class="h-2.5 w-2.5 animate-spin"
                />
                {{ updateStateLabel(normalizedUpdateState(item)) }}
              </span>
            </div>

            <div class="mt-1 truncate font-mono text-[11.5px] text-[var(--text-muted)]">
              {{ item.urlMasked ?? item.fileName }}
            </div>

            <div class="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11.5px] text-[var(--text-muted)]">
              <span class="tabular-nums">已解析节点：{{ item.nodeCount }} 个</span>
              <span class="tabular-nums" :title="formatRelativeTime(item.updatedAt)">
                上次成功更新：{{ formatLocalDateTime(item.updatedAt, '尚未更新') }}
              </span>
              <span
                v-if="normalizedUpdateState(item) === 'updating'"
                class="text-[var(--accent-text)]"
              >
                正在下载并校验新配置…
              </span>
              <span v-else-if="normalizedUpdateState(item) === 'failed'" class="text-[var(--status-error)]">
                最近更新失败（已保留旧配置）：{{ item.lastError ?? '网络异常或配置格式无效' }}
              </span>
            </div>

            <!-- Distinction between persisted updated YAML and active running Mihomo config -->
            <div
              v-if="
                store.pendingReloadProfileIds[item.id] &&
                store.status === 'Connected' &&
                store.runningProfileId === item.id
              "
              class="mt-2 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[var(--accent)]/30 bg-[var(--accent-soft)]/50 px-3 py-1.5 text-[11.5px] text-[var(--accent-text)]"
              @click.stop
            >
              <span>新订阅内容已安全保存，当前代理连接未中断；重启内核后将应用最新配置。</span>
              <button
                type="button"
                class="cursor-pointer rounded bg-[var(--accent)] px-2 py-0.5 text-[11px] font-medium text-white hover:bg-[var(--accent-hover)]"
                @click="store.restartCore"
              >
                应用新配置
              </button>
            </div>

            <!-- Real-time per-profile auto/manual delay test progress -->
            <div
              v-if="store.delayTasksByProfile[item.id]"
              class="mt-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-2 text-[11.5px]"
              @click.stop
            >
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div class="flex flex-wrap items-center gap-3">
                  <span
                    v-if="store.delayTasksByProfile[item.id].status === 'running'"
                    class="inline-flex items-center gap-1 font-medium text-[var(--accent-text)]"
                  >
                    <Loader2 class="h-3 w-3 animate-spin" />
                    正在自动测速
                  </span>
                  <span
                    v-else-if="store.delayTasksByProfile[item.id].status === 'completed'"
                    class="font-medium text-[var(--status-connected)]"
                  >
                    测速完成
                  </span>
                  <span
                    v-else-if="store.delayTasksByProfile[item.id].status === 'failed'"
                    class="font-medium text-[var(--status-error)]"
                  >
                    测速失败：{{ store.delayTasksByProfile[item.id].error ?? '内核未就绪' }}
                  </span>
                  <span v-else class="text-[var(--text-muted)]">测速已取消</span>

                  <span class="tabular-nums text-[var(--text-secondary)]">
                    进度：{{ store.delayTasksByProfile[item.id].completed }} /
                    {{ store.delayTasksByProfile[item.id].total }}
                  </span>
                  <span class="tabular-nums text-[var(--status-connected)]">
                    成功：{{ store.delayTasksByProfile[item.id].succeeded }}
                  </span>
                  <span class="tabular-nums text-[var(--text-muted)]">
                    失败：{{ store.delayTasksByProfile[item.id].failed }}
                  </span>
                </div>

                <button
                  v-if="store.delayTasksByProfile[item.id].status !== 'running'"
                  type="button"
                  class="inline-flex cursor-pointer items-center gap-1 rounded px-2 py-0.5 text-[11px] text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
                  @click="store.retestProfileAllNodes(item.id)"
                >
                  <Zap class="h-3 w-3" />
                  重新测速
                </button>
              </div>
              <div
                v-if="store.delayTasksByProfile[item.id].total > 0"
                class="mt-1.5 h-1 w-full overflow-hidden rounded-full bg-[var(--bg-subtle)]"
              >
                <div
                  class="h-full rounded-full transition-all duration-200"
                  :class="
                    store.delayTasksByProfile[item.id].status === 'failed'
                      ? 'bg-[var(--status-error)]'
                      : store.delayTasksByProfile[item.id].status === 'completed'
                        ? 'bg-[var(--status-connected)]'
                        : 'bg-[var(--accent)]'
                  "
                  :style="{
                    width: `${Math.min(
                      100,
                      Math.round(
                        (store.delayTasksByProfile[item.id].completed /
                          Math.max(store.delayTasksByProfile[item.id].total, 1)) *
                          100,
                      ),
                    )}%`,
                  }"
                />
              </div>
            </div>
          </div>
        </div>

        <!-- Row Actions -->
        <div class="flex shrink-0 items-center gap-1.5 self-end sm:self-center">
          <button
            v-if="item.sourceType === 'remote'"
            type="button"
            :disabled="normalizedUpdateState(item) === 'updating'"
            class="inline-flex cursor-pointer items-center gap-1 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-2.5 py-1.5 text-[11.5px] font-medium text-[var(--text-secondary)] transition-colors hover:border-[var(--border-strong)] hover:text-[var(--text-primary)] disabled:cursor-wait disabled:opacity-60"
            title="立即更新此订阅"
            @click="store.updateProfile(item.id)"
          >
            <RefreshCw
              class="h-3 w-3"
              :class="{ 'animate-spin': normalizedUpdateState(item) === 'updating' }"
            />
            <span>{{ normalizedUpdateState(item) === 'updating' ? '更新中' : '立即更新' }}</span>
          </button>

          <button
            type="button"
            class="cursor-pointer rounded-md p-2 text-[var(--text-muted)] transition-colors hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
            title="编辑信息"
            @click="openEditModal(item)"
          >
            <Pencil class="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            class="cursor-pointer rounded-md p-2 text-[var(--text-muted)] transition-colors hover:bg-[var(--status-error-bg)] hover:text-[var(--status-error)]"
            title="删除配置"
            @click="deleteTarget = item"
          >
            <Trash2 class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </section>

    <!-- Add / Edit Subscription Modal -->
    <Teleport to="body">
      <div
        v-if="modalOpen"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4 backdrop-blur-[1px]"
        @click.self="!store.submittingProfile && (modalOpen = false)"
      >
        <div
          class="w-full max-w-[440px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-5 shadow-xl"
        >
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-[var(--text-primary)]">
              {{ editingItem ? '编辑订阅信息' : '添加远程订阅' }}
            </h3>
            <button
              type="button"
              :disabled="store.submittingProfile"
              class="cursor-pointer rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)] disabled:opacity-40"
              @click="modalOpen = false"
            >
              <X class="h-4 w-4" />
            </button>
          </div>

          <div class="mt-4 space-y-3.5">
            <div>
              <label class="block text-xs font-medium text-[var(--text-secondary)]">订阅名称</label>
              <input
                v-model="formName"
                type="text"
                :disabled="store.submittingProfile"
                placeholder="例如：日常主力订阅"
                class="mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-2 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
              />
            </div>

            <div v-if="!editingItem || editingItem.sourceType === 'remote'">
              <label class="block text-xs font-medium text-[var(--text-secondary)]">
                订阅地址（Clash YAML URL）
              </label>
              <input
                v-model="formUrl"
                type="url"
                :disabled="store.submittingProfile"
                :placeholder="editingItem ? '留空表示保持原订阅地址不变' : 'https://...'"
                class="mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-2 font-mono text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
              />
              <p class="mt-1 text-[11px] text-[var(--text-muted)]">
                订阅地址通过 Windows DPAPI 加密后写入本地数据库，严格校验 HTTPS 证书并脱敏日志。
              </p>
            </div>

            <div
              v-if="formError"
              class="flex items-center gap-1.5 rounded-lg bg-[var(--status-error-bg)] px-3 py-2 text-xs text-[var(--status-error)]"
            >
              <AlertCircle class="h-3.5 w-3.5 shrink-0" />
              <span>{{ formError }}</span>
            </div>
          </div>

          <div class="mt-5 flex justify-end gap-2">
            <button
              type="button"
              :disabled="store.submittingProfile"
              class="cursor-pointer rounded-lg border border-[var(--border-subtle)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)] disabled:opacity-45"
              @click="modalOpen = false"
            >
              取消
            </button>
            <button
              type="button"
              :disabled="store.submittingProfile"
              class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg bg-[var(--accent)] px-4 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)] disabled:cursor-wait disabled:opacity-70"
              @click="submitProfileForm"
            >
              <Loader2 v-if="store.submittingProfile" class="h-3.5 w-3.5 animate-spin" />
              <span>
                {{
                  store.submittingProfile
                    ? editingItem
                      ? '保存中…'
                      : '下载校验中…'
                    : editingItem
                      ? '保存修改'
                      : '确认添加'
                }}
              </span>
            </button>
          </div>
        </div>
      </div>
    </Teleport>

    <!-- Delete Confirm Modal -->
    <Teleport to="body">
      <div
        v-if="deleteTarget"
        class="fixed inset-0 z-50 flex items-center justify-center bg-black/35 p-4 backdrop-blur-[1px]"
        @click.self="deleteTarget = null"
      >
        <div
          class="w-full max-w-[380px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-5 shadow-xl"
        >
          <h3 class="text-sm font-semibold text-[var(--text-primary)]">确认删除订阅？</h3>
          <p class="mt-2 text-xs leading-relaxed text-[var(--text-secondary)]">
            即将删除配置「<strong>{{ deleteTarget.name }}</strong>」及其本地 YAML 文件，删除后无法恢复。
          </p>
          <div class="mt-5 flex justify-end gap-2">
            <button
              type="button"
              class="cursor-pointer rounded-lg border border-[var(--border-subtle)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              @click="deleteTarget = null"
            >
              取消
            </button>
            <button
              type="button"
              class="cursor-pointer rounded-lg bg-[var(--status-error)] px-4 py-1.5 text-xs font-medium text-white hover:opacity-90"
              @click="confirmDelete"
            >
              确认删除
            </button>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
