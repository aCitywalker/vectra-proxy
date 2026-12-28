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
} from 'lucide-vue-next'
import { useVectraStore } from '@/stores/useVectraStore'
import { formatRelativeTime } from '@/utils/format'
import type { ProfileItem } from '@/types'

const store = useVectraStore()

// Add / Edit modal state
const modalOpen = ref(false)
const editingId = ref<string | null>(null)
const formName = ref('')
const formUrl = ref('')
const formError = ref('')

// Delete confirmation modal
const deleteTarget = ref<ProfileItem | null>(null)
const fileInputRef = ref<HTMLInputElement | null>(null)

function openAddModal() {
  editingId.value = null
  formName.value = ''
  formUrl.value = ''
  formError.value = ''
  modalOpen.value = true
}

function openEditModal(item: ProfileItem) {
  editingId.value = item.id
  formName.value = item.name
  formUrl.value = ''
  formError.value = ''
  modalOpen.value = true
}

function submitProfileForm() {
  formError.value = ''
  if (!formName.value.trim()) {
    formError.value = '请填写订阅名称'
    return
  }

  if (editingId.value) {
    store.editProfile(editingId.value, formName.value, formUrl.value)
    modalOpen.value = false
    return
  }

  const trimmedUrl = formUrl.value.trim()
  if (!/^https?:\/\//i.test(trimmedUrl)) {
    formError.value = '请输入以 http:// 或 https:// 开头的有效订阅地址'
    return
  }

  const ok = store.addRemoteProfile(formName.value, trimmedUrl)
  if (ok) {
    modalOpen.value = false
  }
}

function triggerLocalImport() {
  fileInputRef.value?.click()
}

function handleLocalFileChange(event: Event) {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  if (!/\.(ya?ml)$/i.test(file.name)) {
    store.pushToast('请选择标准 Clash YAML (.yaml / .yml) 配置文件', 'error')
    input.value = ''
    return
  }
  store.importLocalProfile(file.name.replace(/\.(ya?ml)$/i, ''), file.name)
  input.value = ''
}

function confirmDelete() {
  if (!deleteTarget.value) return
  store.deleteProfile(deleteTarget.value.id)
  deleteTarget.value = null
}
</script>

<template>
  <div class="space-y-5">
    <!-- Header -->
    <div class="flex flex-wrap items-end justify-between gap-3">
      <div>
        <h1 class="text-[20px] font-semibold tracking-tight text-[var(--text-primary)]">订阅管理</h1>
        <p class="mt-0.5 text-xs text-[var(--text-muted)]">
          管理远程订阅链接或本地 Clash YAML 配置，订阅凭据默认脱敏展示
        </p>
      </div>

      <div class="flex items-center gap-2">
        <input
          ref="fileInputRef"
          type="file"
          accept=".yaml,.yml"
          class="hidden"
          @change="handleLocalFileChange"
        />
        <button
          type="button"
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
          @click="triggerLocalImport"
        >
          <FileUp class="h-3.5 w-3.5" />
          导入本地配置
        </button>

        <button
          type="button"
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:border-[var(--border-strong)] hover:text-[var(--text-primary)]"
          @click="store.updateAllProfiles"
        >
          <RefreshCw class="h-3.5 w-3.5" />
          更新全部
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
        v-if="store.profiles.length === 0"
        class="px-6 py-12 text-center text-xs text-[var(--text-muted)]"
      >
        暂无订阅配置，点击右上角「添加订阅」或「导入本地配置」开始使用。
      </div>

      <div
        v-for="item in store.profiles"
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
            </div>

            <div class="mt-1 truncate font-mono text-[11.5px] text-[var(--text-muted)]">
              {{ item.urlMasked ?? item.fileName }}
            </div>

            <div class="mt-1.5 flex flex-wrap items-center gap-4 text-[11.5px] text-[var(--text-muted)]">
              <span class="tabular-nums">{{ item.nodeCount }} 个节点</span>
              <span>更新于 {{ formatRelativeTime(item.updatedAt) }}</span>
              <span v-if="item.status === 'updating'" class="text-[var(--accent-text)]">
                正在更新…
              </span>
              <span v-else-if="item.status === 'error'" class="text-[var(--status-error)]">
                更新失败：{{ item.lastError ?? '已保留旧配置' }}
              </span>
            </div>
          </div>
        </div>

        <!-- Row Actions -->
        <div class="flex shrink-0 items-center gap-1 self-end sm:self-center">
          <button
            v-if="item.sourceType === 'remote'"
            type="button"
            class="cursor-pointer rounded-md p-2 text-[var(--text-muted)] transition-colors hover:bg-[var(--bg-subtle)] hover:text-[var(--text-primary)]"
            title="更新此订阅"
            @click="store.updateProfile(item.id)"
          >
            <RefreshCw class="h-3.5 w-3.5" :class="{ 'animate-spin': item.status === 'updating' }" />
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
        @click.self="modalOpen = false"
      >
        <div
          class="w-full max-w-[440px] rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-5 shadow-xl"
        >
          <div class="flex items-center justify-between">
            <h3 class="text-sm font-semibold text-[var(--text-primary)]">
              {{ editingId ? '编辑订阅信息' : '添加远程订阅' }}
            </h3>
            <button
              type="button"
              class="cursor-pointer rounded-md p-1 text-[var(--text-muted)] hover:bg-[var(--bg-subtle)]"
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
                placeholder="例如：日常主力订阅"
                class="mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-2 text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
              />
            </div>

            <div>
              <label class="block text-xs font-medium text-[var(--text-secondary)]">
                订阅地址（Clash YAML URL）
              </label>
              <input
                v-model="formUrl"
                type="url"
                :placeholder="editingId ? '留空表示保持原订阅地址不变' : 'https://...'"
                class="mt-1.5 w-full rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-canvas)] px-3 py-2 font-mono text-xs text-[var(--text-primary)] outline-none focus:border-[var(--accent)]"
              />
              <p class="mt-1 text-[11px] text-[var(--text-muted)]">
                订阅地址中的敏感参数将自动加密保存并脱敏显示，不会明文写入日志。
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
              class="cursor-pointer rounded-lg border border-[var(--border-subtle)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-secondary)] hover:bg-[var(--bg-subtle)]"
              @click="modalOpen = false"
            >
              取消
            </button>
            <button
              type="button"
              class="cursor-pointer rounded-lg bg-[var(--accent)] px-4 py-1.5 text-xs font-medium text-white hover:bg-[var(--accent-hover)]"
              @click="submitProfileForm"
            >
              {{ editingId ? '保存修改' : '确认添加' }}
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
            即将删除配置「<strong>{{ deleteTarget.name }}</strong>」，删除后无法恢复。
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
