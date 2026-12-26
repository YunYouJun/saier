<script setup lang="ts">
import type { PresetAssetDescriptor } from '~/features/watermark/preset-contract'
import type { StorageWatermarkAsset } from '~/features/watermark/private-assets'
import PainterFileInput from '@saier/vue/components/PainterFileInput.vue'
import { computed, shallowRef, watch } from 'vue'
import { useRuntimeConfig } from '#imports'
import { useStorageAccount } from '~/composables/useStorageAccount'
import { WATERMARK_IMAGE_TYPES } from '~/features/watermark/custom-asset'
import { WATERMARK_ROLE_NAMES } from '~/features/watermark/editing'
import { usePrivateWatermarks } from '~/features/watermark/usePrivateWatermarks'

const props = defineProps<{
  disabled?: boolean
}>()

const emit = defineEmits<{
  import: [file: File, role: PresetAssetDescriptor['role'], recolorable: boolean]
}>()

const config = useRuntimeConfig()
const storage = useStorageAccount()
const enabled = computed(() => String(config.public.saierPrivateAssetsEnabled) === 'true')
const role = shallowRef<PresetAssetDescriptor['role']>('footer-signature')
const recolorable = shallowRef(true)
const authError = shallowRef('')
const signingIn = shallowRef(false)

const library = usePrivateWatermarks({
  enabled: () => enabled.value,
  userId: () => storage.account.value?.uid ?? null,
  transport: () => storage.isAuthenticated.value ? { call: storage.call } : null,
})

watch([enabled, () => storage.account.value?.uid], ([isEnabled, uid]) => {
  if (isEnabled && uid)
    void library.refresh()
}, { immediate: true })

function formatBytes(bytes: number): string {
  if (bytes < 1024)
    return `${bytes} B`
  if (bytes < 1024 * 1024)
    return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

async function onSignIn(): Promise<void> {
  if (props.disabled || signingIn.value)
    return
  signingIn.value = true
  authError.value = ''
  try {
    await storage.signIn('interactive')
  }
  catch (reason) {
    authError.value = reason instanceof Error && reason.message ? reason.message : '连接云乐坊云存储失败'
  }
  finally {
    signingIn.value = false
  }
}

function importAsset(file: File): void {
  if (!props.disabled)
    emit('import', file, role.value, recolorable.value)
}

async function onUpload(file: File): Promise<void> {
  if (props.disabled)
    return
  await library.upload(file)
}

async function onUse(item: StorageWatermarkAsset): Promise<void> {
  if (props.disabled)
    return
  const file = await library.download(item)
  if (file)
    importAsset(file)
}

async function onRemove(item: StorageWatermarkAsset): Promise<void> {
  if (props.disabled)
    return
  await library.remove(item)
}

const displayError = computed(() => authError.value || library.error.value)
</script>

<template>
  <section class="watermark-library-panel" aria-label="我的水印">
    <div class="library-title">
      我的水印
    </div>
    <div class="library-options">
      <label class="library-field">
        <span>素材用途</span>
        <select v-model="role" aria-label="自定义水印用途" :disabled="disabled">
          <option v-for="(label, key) in WATERMARK_ROLE_NAMES" :key="key" :value="key">
            {{ label }}
          </option>
        </select>
      </label>
      <label class="library-checkbox">
        <input v-model="recolorable" type="checkbox" :disabled="disabled">
        <span>跟随配色</span>
      </label>
    </div>
    <PainterFileInput
      label="添加自定义水印"
      :accept="WATERMARK_IMAGE_TYPES.join(',')"
      :disabled="disabled"
      @pick="importAsset"
    />
    <p class="editor-hint">
      支持 PNG、JPEG、WebP，单张不超过 25 MB。添加到当前预设，不会自动上传。
    </p>
  </section>

  <section v-if="enabled" class="watermark-library-panel" aria-label="云端水印素材库">
    <header class="library-header">
      <div>
        <div class="library-title">
          云端水印素材库
        </div>
        <p class="library-subtitle">
          由云乐坊云存储（storage.yunle.fun）提供跨设备素材同步
        </p>
      </div>
      <button
        v-if="storage.isAuthenticated.value"
        type="button"
        class="library-link-btn"
        :disabled="disabled || library.loading.value"
        @click="storage.clear()"
      >
        退出存储账号
      </button>
    </header>

    <div v-if="!storage.isAuthenticated.value" class="library-signin">
      <p class="editor-hint">
        登录云乐坊云存储后，可上传并管理自己的私人水印素材。
      </p>
      <button
        type="button"
        class="editor-primary"
        :disabled="disabled || signingIn"
        @click="onSignIn"
      >
        {{ signingIn ? '正在连接…' : '登录云乐坊云存储' }}
      </button>
    </div>

    <template v-else>
      <div class="library-upload-row">
        <PainterFileInput
          label="上传到云端素材库"
          :accept="WATERMARK_IMAGE_TYPES.join(',')"
          :disabled="disabled || library.uploading.value"
          @pick="onUpload"
        />
        <button
          v-if="library.pendingUpload.value"
          type="button"
          class="library-btn"
          :disabled="disabled || library.uploading.value"
          @click="library.retryComplete()"
        >
          重试确认上传
        </button>
      </div>

      <div class="library-search-row">
        <input
          v-model="library.query.value"
          type="search"
          placeholder="搜索素材文件名"
          :disabled="disabled || library.loading.value"
          @keydown.enter.prevent="library.refresh()"
        >
        <button
          type="button"
          class="library-btn"
          :disabled="disabled || library.loading.value"
          @click="library.refresh()"
        >
          {{ library.loading.value ? '加载中…' : '刷新' }}
        </button>
      </div>

      <ul v-if="library.items.value.length" class="library-list">
        <li v-for="item in library.items.value" :key="item.reservationId" class="library-item">
          <div class="library-item-meta">
            <span class="library-item-name" :title="item.fileName">{{ item.fileName }}</span>
            <span class="library-item-size">{{ formatBytes(item.sizeBytes) }}</span>
          </div>
          <div class="library-item-actions">
            <button
              type="button"
              class="library-btn"
              :disabled="disabled || library.busyId.value === item.reservationId"
              @click="onUse(item)"
            >
              {{ library.busyId.value === item.reservationId ? '处理中…' : '选用' }}
            </button>
            <button
              type="button"
              class="library-btn library-btn-danger"
              :disabled="disabled || library.busyId.value === item.reservationId"
              @click="onRemove(item)"
            >
              删除
            </button>
          </div>
        </li>
      </ul>
      <p v-else-if="!library.loading.value" class="editor-hint">
        暂无云端水印素材，可先上传本地 PNG / JPEG / WebP。
      </p>

      <button
        v-if="library.nextSkip.value !== null"
        type="button"
        class="library-btn library-load-more"
        :disabled="disabled || library.loading.value"
        @click="library.refresh(true)"
      >
        加载更多
      </button>
    </template>

    <p v-if="library.status.value" role="status" class="library-status">
      {{ library.status.value }}
    </p>
    <p v-if="displayError" role="alert" class="library-error">
      {{ displayError }}
    </p>
  </section>
</template>

<style scoped>
.watermark-library-panel {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px;
  border: 1px solid var(--saier-color-border);
  border-radius: 8px;
  background: var(--saier-color-surface);
}

.library-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.library-title {
  font-size: 12px;
  font-weight: 600;
}

.library-subtitle {
  margin: 2px 0 0;
  font-size: 11px;
  opacity: 0.65;
}

.library-link-btn {
  padding: 2px 6px;
  font-size: 11px;
  opacity: 0.8;
  background: transparent;
  border: 1px solid rgba(255, 255, 255, 0.16);
  border-radius: 4px;
  color: inherit;
  cursor: pointer;
}

.library-signin,
.library-options,
.library-upload-row,
.library-search-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.library-field {
  display: flex;
  min-width: 0;
  align-items: center;
  gap: 6px;
  font-size: 12px;
}

.library-field span {
  flex: none;
}

.library-field select {
  min-width: 0;
}

.library-checkbox {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-size: 12px;
}

.library-search-row input {
  flex: 1;
  min-width: 120px;
  padding: 4px 8px;
  font-size: 12px;
  border-radius: 4px;
  border: 1px solid rgba(255, 255, 255, 0.14);
  background: rgba(0, 0, 0, 0.25);
  color: inherit;
}

.library-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin: 0;
  padding: 0;
  list-style: none;
  max-height: 200px;
  overflow-y: auto;
}

.library-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 6px;
  background: rgba(255, 255, 255, 0.04);
}

.library-item-meta {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.library-item-name {
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.library-item-size {
  font-size: 11px;
  opacity: 0.6;
}

.library-item-actions {
  display: flex;
  gap: 4px;
  flex-shrink: 0;
}

.library-btn {
  padding: 4px 8px;
  font-size: 12px;
  border-radius: 4px;
  border: 1px solid rgba(255, 255, 255, 0.16);
  background: rgba(255, 255, 255, 0.06);
  color: inherit;
  cursor: pointer;
}

.library-btn:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.library-btn-danger {
  border-color: rgba(248, 113, 113, 0.4);
  color: #fca5a5;
}

.library-load-more {
  align-self: flex-start;
}

.library-status {
  margin: 0;
  font-size: 12px;
  color: #86efac;
}

.library-error {
  margin: 0;
  font-size: 12px;
  color: #fca5a5;
}
</style>
