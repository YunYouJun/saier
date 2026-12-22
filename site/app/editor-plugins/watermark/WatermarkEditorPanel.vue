<script setup lang="ts">
import type { Painter } from 'saier'
import type { WatermarkDocumentHost } from './useWatermarkDocuments'
import type { PresetPlacement } from '~/features/watermark/preset-contract'
import type { QuickWatermarkLayout } from '~/features/watermark/quick-stamp'
import PainterFileInput from '@saier/vue/components/PainterFileInput.vue'
import { computed, onMounted, ref, watch } from 'vue'
import { useRuntimeConfig } from '#imports'
import WatermarkLibraryPanel from '~/components/watermark/WatermarkLibraryPanel.vue'
import WatermarkPresetControls from '~/components/watermark/WatermarkPresetControls.vue'
import WatermarkWorkspaceInspector from '~/components/watermark/WatermarkWorkspaceInspector.vue'
import { useYunlefunAuth } from '~/composables/useYunlefunAuth'
import { createCloudWatermarkProvider } from '~/features/watermark/cloud-provider'
import { MAX_WATERMARK_BYTES, WATERMARK_IMAGE_TYPES } from '~/features/watermark/custom-asset'
import {
  embedInvisibleWatermarkCanvas,
  embedInvisibleWatermarkSparseCanvas,
  extractInvisibleWatermarkCanvas,
  SWM1_MAX_PAYLOAD_BYTES,
  validateSwm1CanvasBudget,
  validateSwm1Key,
} from '~/features/watermark/invisible'
import { renderQuickTextWatermarkCanvas } from '~/features/watermark/quick-stamp'
import { useWatermarkLab } from '~/features/watermark/useWatermarkLab'
import { downloadWatermarkBlob, serializeWatermarkWorkfile } from '~/features/watermark/workfile'
import WatermarkDraftPanel from './WatermarkDraftPanel.vue'
import '@saier/vue/styles/editor-form.css'

const props = defineProps<{ painter?: Painter, host: WatermarkDocumentHost, available: boolean }>()
const auth = useYunlefunAuth()
const config = useRuntimeConfig()
const cloud = createCloudWatermarkProvider(String(config.public.saierWatermarkRuntimeUrl), auth.getRuntimeAccessToken)
const {
  addCustomAsset,
  loadWorkfile,
  selectedPlacement,
  canUndo,
  canRedo,
  undo,
  redo,
  addPlacement,
  preset,
  presetDescriptor,
  placements,
  chargedMicroPoints,
  operationId,
  loadPreset,
  toggleAsset,
  updatePlacement,
  removePlacement,
  exportPreset,
  artwork,
  regions,
  warnings,
  error,
  busy,
  loading,
  pairingCode,
  openDesktop,
  rules,
  provider,
  load,
  analyze,
  cancel,
} = useWatermarkLab(cloud)
provider.value = 'manual'
const STORAGE_KEY = 'saier:watermark-settings:v1'
const quickText = ref('© Saier')
const quickLayout = ref<QuickWatermarkLayout>('bottom-right')
const quickFontSize = ref(36)
const quickOpacity = ref(0.45)
const quickColor = ref('#ffffff')
const quickOutline = ref(true)
const quickAngleDeg = ref(-25)
const invisibleExport = props.host.invisibleExport
const utf8Encoder = new TextEncoder()
const invisiblePayloadBytes = computed(() => utf8Encoder.encode(invisibleExport.payload).length)
const quickStatus = ref('')
const locked = computed(() => !props.available || props.host.busy.value || props.host.drafts.busy.value || busy.value || loading.value)
const selected = computed(() => props.host.state.value?.layers.find(layer => layer.id === props.host.state.value?.selectedId))

onMounted(() => {
  try {
    const settings = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}')
    if (typeof settings.rules === 'string')
      rules.value = settings.rules.slice(0, 2000)
    if (['manual', 'codex', 'cloud'].includes(settings.provider))
      provider.value = settings.provider
    if (typeof settings.quickText === 'string')
      quickText.value = settings.quickText.slice(0, 80)
    if (['bottom-right', 'bottom-left', 'top-right', 'top-left', 'center', 'diagonal-tile'].includes(settings.quickLayout))
      quickLayout.value = settings.quickLayout
    if (typeof settings.quickFontSize === 'number' && Number.isFinite(settings.quickFontSize))
      quickFontSize.value = Math.min(180, Math.max(12, Math.round(settings.quickFontSize)))
    if (typeof settings.quickOpacity === 'number' && Number.isFinite(settings.quickOpacity))
      quickOpacity.value = Math.min(1, Math.max(0.05, settings.quickOpacity))
    if (typeof settings.quickColor === 'string' && /^#[0-9a-f]{6}$/i.test(settings.quickColor))
      quickColor.value = settings.quickColor
    if (typeof settings.quickOutline === 'boolean')
      quickOutline.value = settings.quickOutline
    if (typeof settings.quickAngleDeg === 'number' && Number.isFinite(settings.quickAngleDeg))
      quickAngleDeg.value = Math.min(60, Math.max(-60, settings.quickAngleDeg))
    if (typeof settings.invisiblePayload === 'string')
      invisibleExport.payload = settings.invisiblePayload.slice(0, 120)
    if (typeof settings.invisibleStrength === 'number' && Number.isFinite(settings.invisibleStrength))
      invisibleExport.strength = Math.min(1, Math.max(0.15, settings.invisibleStrength))
    if (typeof settings.invisibleEnabledOnExport === 'boolean')
      invisibleExport.enabled = settings.invisibleEnabledOnExport
    if (typeof settings.invisibleHasKey === 'boolean')
      invisibleExport.hasSavedKey = settings.invisibleHasKey
  }
  catch { /* Settings are optional; never persist artwork, pairing credentials, or secret keys here. */ }
  void auth.initialize().catch(report)
})
watch(() => invisibleExport.key, (nextKey) => {
  if (nextKey)
    invisibleExport.hasSavedKey = true
  else
    invisibleExport.hasSavedKey = false
})
watch([
  rules,
  provider,
  quickText,
  quickLayout,
  quickFontSize,
  quickOpacity,
  quickColor,
  quickOutline,
  quickAngleDeg,
  () => invisibleExport.payload,
  () => invisibleExport.strength,
  () => invisibleExport.enabled,
  () => invisibleExport.hasSavedKey,
], () => {
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify({
      rules: rules.value,
      provider: provider.value,
      quickText: quickText.value,
      quickLayout: quickLayout.value,
      quickFontSize: quickFontSize.value,
      quickOpacity: quickOpacity.value,
      quickColor: quickColor.value,
      quickOutline: quickOutline.value,
      quickAngleDeg: quickAngleDeg.value,
      invisiblePayload: invisibleExport.payload,
      invisibleStrength: invisibleExport.strength,
      invisibleEnabledOnExport: invisibleExport.enabled,
      invisibleHasKey: invisibleExport.hasSavedKey,
    }))
  }
  catch { /* Continue with in-memory settings. */ }
})
watch(() => props.host.active.value, cancel)
watch(() => props.available, available => !available && cancel())

function report(reason: unknown): void {
  error.value = reason instanceof Error ? reason.message : '水印操作失败'
}
async function apply(): Promise<void> {
  if (!props.available || !artwork.value || !preset.value)
    return
  try {
    await props.host.open({ artwork: artwork.value, preset: preset.value, placements: placements.value.map(p => ({ ...p })), regions: regions.value.map(r => ({ ...r })) })
  }
  catch (reason) { report(reason) }
}
async function openWorkfile(file: File): Promise<void> {
  if (await loadWorkfile(file))
    await apply()
}
async function useCurrentCanvas(): Promise<void> {
  const p = props.painter
  if (!p || locked.value)
    return
  try {
    const workspace = props.host.active.value
    if (workspace) {
      workspace.finishTransform()
      // Start another layout from its original, never watermark an already composed result.
      await loadWorkfile(new File([serializeWatermarkWorkfile({ ...workspace.input, placements: workspace.getPlacements() })], 'current.json', { type: 'application/json' }))
      return
    }
    const canvas = await p.extractCanvas('canvas', { mode: 'content' }) as HTMLCanvasElement
    const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/png'))
    if (!blob)
      throw new Error('当前画布读取失败')
    await load(new File([blob], 'current.png', { type: 'image/png' }), 'artwork')
  }
  catch (reason) { report(reason) }
}
function update(patch: Partial<PresetPlacement>): void {
  if (!selected.value || locked.value)
    return
  try {
    props.host.active.value?.update(selected.value.id, patch)
  }
  catch (reason) { report(reason) }
}
function downloadWorkspacePng(): void {
  void props.host.download('png')
}
async function stampVisibleWatermarkLayer(): Promise<void> {
  const p = props.painter
  if (!p || locked.value || props.host.active.value)
    return
  await props.host.withExternalBusy(async () => {
    error.value = ''
    quickStatus.value = ''
    const targetDocId = p.getActiveDocumentId()
    try {
      const doc = p.document
      const overlay = renderQuickTextWatermarkCanvas(doc.width, doc.height, {
        text: quickText.value,
        layout: quickLayout.value,
        fontSize: quickFontSize.value,
        opacity: quickOpacity.value,
        color: quickColor.value,
        outline: quickOutline.value,
        angleDeg: quickAngleDeg.value,
      })
      const url = overlay.toDataURL('image/png')
      if (p.getActiveDocumentId() !== targetDocId)
        throw new Error('活动文档已切换，已取消盖印')
      const label = `水印 · ${quickText.value.trim().slice(0, 24)}`
      await p.loadImage(url, { label, autoToggleSelection: false })
      if (p.getActiveDocumentId() === targetDocId)
        p.confirmTransform()
      quickStatus.value = `已盖印水印图层「${label}」`
    }
    catch (reason) { report(reason) }
  })
}
async function quickWatermarkAndExportPng(): Promise<void> {
  const p = props.painter
  if (!p || locked.value)
    return
  await props.host.withExternalBusy(async () => {
    error.value = ''
    quickStatus.value = ''
    try {
      const cfg = props.host.resolveInvisibleExportConfig()
      if (cfg)
        validateSwm1CanvasBudget(p.document.width, p.document.height)
      const workspace = props.host.active.value
      const base = workspace
        ? workspace.exportCanvas()
        : await p.extractCanvas('canvas', { mode: 'content' }) as HTMLCanvasElement
      const out = document.createElement('canvas')
      out.width = base.width
      out.height = base.height
      const ctx = out.getContext('2d')!
      ctx.drawImage(base, 0, 0)
      const overlay = renderQuickTextWatermarkCanvas(out.width, out.height, {
        text: quickText.value,
        layout: quickLayout.value,
        fontSize: quickFontSize.value,
        opacity: quickOpacity.value,
        color: quickColor.value,
        outline: quickOutline.value,
        angleDeg: quickAngleDeg.value,
      })
      ctx.drawImage(overlay, 0, 0)
      let suffix = ''
      if (cfg) {
        const stats = embedInvisibleWatermarkCanvas(out, cfg.payload, cfg.key, cfg.strength)
        suffix = `（已写入 SWM1，${stats.redundantCopies} 份冗余）`
      }
      const blob = await new Promise<Blob | null>(resolve => out.toBlob(resolve, 'image/png'))
      if (!blob)
        throw new Error('PNG 导出失败')
      downloadWatermarkBlob(blob, 'saier-watermarked.png')
      quickStatus.value = `已导出水印 PNG${suffix}`
    }
    catch (reason) { report(reason) }
  })
}
async function stampInvisibleWatermarkLayer(): Promise<void> {
  const p = props.painter
  if (!p || locked.value || props.host.active.value)
    return
  await props.host.withExternalBusy(async () => {
    error.value = ''
    quickStatus.value = ''
    const targetDocId = p.getActiveDocumentId()
    try {
      const key = props.host.validateInvisibleEmbedKey()
      validateSwm1CanvasBudget(p.document.width, p.document.height)
      const base = await p.extractCanvas('canvas', { mode: 'content' }) as HTMLCanvasElement
      if (p.getActiveDocumentId() !== targetDocId)
        throw new Error('活动文档已切换，已取消写入')
      const { canvas: sparse, stats, changedPixels } = embedInvisibleWatermarkSparseCanvas(
        base,
        invisibleExport.payload,
        key,
        invisibleExport.strength,
      )
      if (changedPixels === 0) {
        quickStatus.value = `当前画布已包含相同隐式水印 (SWM1)：「${invisibleExport.payload}」，无需重复创建图层`
        return
      }
      if (p.getActiveDocumentId() !== targetDocId)
        throw new Error('活动文档已切换，已取消写入')
      await p.loadImage(sparse.toDataURL('image/png'), { label: '隐式水印 (SWM1)', autoToggleSelection: false })
      if (p.getActiveDocumentId() === targetDocId)
        p.confirmTransform()
      quickStatus.value = `已写入「隐式水印 (SWM1)」盖印层（${stats.redundantCopies} 份冗余，强度 ${stats.strength.toFixed(2)}）`
    }
    catch (reason) { report(reason) }
  })
}
async function verifyCurrentCanvasWatermark(): Promise<void> {
  const p = props.painter
  if (!p || locked.value)
    return
  await props.host.withExternalBusy(async () => {
    error.value = ''
    quickStatus.value = ''
    try {
      validateSwm1Key(invisibleExport.key)
      validateSwm1CanvasBudget(p.document.width, p.document.height)
      const canvas = props.host.active.value
        ? props.host.active.value.exportCanvas()
        : await p.extractCanvas('canvas', { mode: 'content' }) as HTMLCanvasElement
      const det = extractInvisibleWatermarkCanvas(canvas, invisibleExport.key)
      quickStatus.value = det
        ? `检测到隐式水印 (SWM1)：「${det.payload}」（置信度 ${Math.round(det.confidence * 100)}%，${det.redundantCopies} 份冗余）`
        : '未检测到匹配的 SWM1 隐式水印（请确认画布已写入且密钥一致）'
    }
    catch (reason) { report(reason) }
  })
}
async function verifyUploadedImageWatermark(file: File): Promise<void> {
  if (locked.value)
    return
  await props.host.withExternalBusy(async () => {
    error.value = ''
    quickStatus.value = ''
    try {
      validateSwm1Key(invisibleExport.key)
      if (!WATERMARK_IMAGE_TYPES.includes(file.type) || !file.size || file.size > MAX_WATERMARK_BYTES)
        throw new Error('请选择 25 MB 以内的 PNG / JPEG / WebP 图片')
      const bitmap = await createImageBitmap(file)
      try {
        if (bitmap.width * bitmap.height > 32_000_000 || Math.max(bitmap.width, bitmap.height) > 8192)
          throw new Error('检测图片最长边不能超过 8192px，总像素不能超过 3200 万')
        const canvas = document.createElement('canvas')
        canvas.width = bitmap.width
        canvas.height = bitmap.height
        canvas.getContext('2d')!.drawImage(bitmap, 0, 0)
        const det = extractInvisibleWatermarkCanvas(canvas, invisibleExport.key)
        quickStatus.value = det
          ? `检测到隐式水印 (SWM1)：「${det.payload}」（置信度 ${Math.round(det.confidence * 100)}%，${det.redundantCopies} 份冗余）`
          : '未在图片中检测到匹配的 SWM1 隐式水印'
      }
      finally {
        bitmap.close()
      }
    }
    catch (reason) { report(reason) }
  })
}
</script>

<template>
  <section class="watermark-editor-panel saier-editor-form" aria-label="水印插件">
    <p v-if="!available" role="status">
      切换到本地绘画文档后使用水印插件。
    </p>
    <div class="workfile-row">
      <PainterFileInput label="打开水印工作文件" accept="application/json,.json" :disabled="locked" @pick="openWorkfile" />
    </div>
    <WatermarkDraftPanel :host="host" :disabled="!available || host.busy.value || busy || loading" />
    <template v-if="host.active.value">
      <fieldset :disabled="locked">
        <WatermarkWorkspaceInspector :layer="selected" @update="update" />
        <div class="exports">
          <div class="export-label">
            导出作品 <span>原始分辨率</span>
          </div>
          <p v-if="invisibleExport.enabled" role="status" class="editor-hint">
            {{ invisibleExport.hasSavedKey && !invisibleExport.key
              ? '已启用带密钥的 SWM1 隐式水印，请展开下方重新输入密钥后再导出 PNG。'
              : `导出 PNG 将自动写入 SWM1 隐式水印：「${invisibleExport.payload}」` }}
          </p>
          <div class="export-formats">
            <button class="editor-primary" type="button" aria-label="下载 PNG" @click="downloadWorkspacePng">
              <span class="i-ph-download-simple" aria-hidden="true" />PNG
            </button>
            <button type="button" aria-label="下载分层 PSD" title="下载分层 PSD · 可在 Krita 编辑" @click="host.download('psd')">
              分层 PSD
            </button>
            <button class="save-workfile" type="button" aria-label="保存水印工作文件" title="保存水印工作文件" @click="host.download('workfile')">
              <span class="i-ph-floppy-disk" aria-hidden="true" />
            </button>
          </div>
          <p class="editor-hint">
            下载工作文件可长期保留素材与布局。
          </p>
        </div>
      </fieldset>
    </template>
    <details :open="!host.active.value">
      <summary><span class="i-ph-caret-right disclosure-caret" aria-hidden="true" /><span>一键打水印</span><span class="i-ph-stamp" aria-hidden="true" /></summary>
      <fieldset class="setup-fields" :disabled="locked">
        <label>水印文字 <input v-model="quickText" type="text" maxlength="80" placeholder="© Saier"></label>
        <div class="quick-row">
          <label>排布
            <select v-model="quickLayout">
              <option value="bottom-right">右下角</option>
              <option value="bottom-left">左下角</option>
              <option value="top-right">右上角</option>
              <option value="top-left">左上角</option>
              <option value="center">居中</option>
              <option value="diagonal-tile">斜向平铺</option>
            </select>
          </label>
          <label>字号 <input v-model.number="quickFontSize" type="number" min="12" max="180" step="2"></label>
        </div>
        <div class="quick-row">
          <label>不透明度 {{ Math.round(quickOpacity * 100) }}% <input v-model.number="quickOpacity" type="range" min="0.05" max="1" step="0.05"></label>
          <label>颜色 <input v-model="quickColor" type="color"></label>
        </div>
        <div class="quick-row">
          <label class="inline"><input v-model="quickOutline" type="checkbox"> 对比描边</label>
          <label v-if="quickLayout === 'diagonal-tile'">角度 {{ quickAngleDeg }}° <input v-model.number="quickAngleDeg" type="range" min="-60" max="60" step="5"></label>
        </div>
        <button class="editor-primary" type="button" :disabled="!painter || !!host.active.value || !quickText.trim()" @click="stampVisibleWatermarkLayer">
          一键盖印水印图层
        </button>
        <button type="button" :disabled="!painter || !quickText.trim()" @click="quickWatermarkAndExportPng">
          一键打水印并导出 PNG
        </button>
        <hr class="section-divider">
        <strong class="sub-heading">隐式水印 (盲水印 SWM1)</strong>
        <label>隐式内容（{{ invisiblePayloadBytes }} / {{ SWM1_MAX_PAYLOAD_BYTES }} 字节） <input v-model="invisibleExport.payload" type="text" maxlength="120" placeholder="@saier"></label>
        <label>隐式密钥（可选，仅内存保存） <input v-model="invisibleExport.key" type="password" autocomplete="off" maxlength="128" placeholder="留空使用公共掩码"></label>
        <p v-if="invisibleExport.enabled && invisibleExport.hasSavedKey && !invisibleExport.key" role="status" class="editor-hint">
          刷新后需重新输入原隐式密钥，避免导出时误用公共掩码。
        </p>
        <label>嵌入强度 {{ invisibleExport.strength.toFixed(2) }} <input v-model.number="invisibleExport.strength" type="range" min="0.15" max="1" step="0.05"></label>
        <label class="inline"><input v-model="invisibleExport.enabled" type="checkbox"> 水印导出 PNG 时自动写入隐式水印</label>
        <div class="quick-row">
          <button type="button" :disabled="!painter || !!host.active.value || !invisibleExport.payload.trim() || invisiblePayloadBytes > SWM1_MAX_PAYLOAD_BYTES" @click="stampInvisibleWatermarkLayer">
            写入当前画布
          </button>
          <button type="button" :disabled="!painter" @click="verifyCurrentCanvasWatermark">
            检测当前画布
          </button>
        </div>
        <PainterFileInput label="检测图片隐式水印" accept="image/png,image/jpeg,image/webp" :disabled="locked" @pick="verifyUploadedImageWatermark" />
        <p class="editor-hint">
          SWM1 盲水印与原生桌面端互通，可抗 8px 对齐裁切与轻微量化噪声。
        </p>
      </fieldset>
    </details>
    <p v-if="quickStatus" role="status">
      {{ quickStatus }}
    </p>
    <details :open="!host.active.value">
      <summary><span class="i-ph-caret-right disclosure-caret" aria-hidden="true" /><span>素材、布局与 AI 配置</span><span class="i-ph-sliders-horizontal" aria-hidden="true" /></summary>
      <fieldset class="setup-fields" :disabled="locked">
        <button type="button" @click="useCurrentCanvas">
          使用当前画布 / 原图
        </button>
        <PainterFileInput label="或导入画作" accept="image/png,image/jpeg" @pick="load($event, 'artwork')" />
        <p v-if="artwork" class="editor-hint">
          已准备画作 {{ artwork.width }} × {{ artwork.height }}。应用后会在主画板新增水印文档。
        </p>
        <WatermarkLibraryPanel :preset="preset" :disabled="locked" @import="addCustomAsset" />
        <WatermarkPresetControls :preset="preset" :placements="placements" :selected="selectedPlacement" :can-add="!!artwork" :can-undo="canUndo" :can-redo="canRedo" :disabled="locked" @select="selectedPlacement = $event" @undo="undo" @redo="redo" @add="addPlacement" @import="loadPreset" @toggle="toggleAsset" @update="updatePlacement" @remove="removePlacement" @export="exportPreset" />
        <label>分析方式
          <select v-model="provider">
            <option value="manual">仅本地合成</option>
            <option value="codex">本机 Codex 运行时</option>
            <option value="cloud">云乐坊 AI 点 · 多模态分析</option>
          </select>
        </label>
        <template v-if="provider === 'codex'">
          <label>本机配对码 <input v-model="pairingCode" type="password" autocomplete="off"></label>
          <label class="inline"><input v-model="openDesktop" type="checkbox"> 在 Codex 打开分析记录</label>
        </template>
        <template v-if="provider === 'cloud'">
          <p v-if="auth.isAuthenticated.value">
            {{ auth.displayName.value }} · 云乐坊账号
          </p>
          <button v-else type="button" @click="auth.signIn('interactive')">
            登录云乐坊
          </button>
          <p class="editor-hint">
            分析会发送最长边 1024px 的缩略图并按 AI 点结算。停止等待后，已发出的分析仍可能完成并计费。
          </p>
          <p v-if="auth.errorMessage.value" role="alert">
            {{ auth.errorMessage.value }}
          </p>
        </template>
        <template v-if="provider !== 'manual'">
          <label>布局与避让规则 <textarea v-model="rules" rows="4" maxlength="2000" /></label>
          <button type="button" :disabled="!artwork || !presetDescriptor || (provider === 'codex' && !pairingCode) || (provider === 'cloud' && !auth.isAuthenticated.value)" @click="analyze">
            分析水印布局
          </button>
          <p class="editor-hint">
            AI 只分析位置与颜色，水印在浏览器合成。检查布局后再应用到画板。
          </p>
        </template>
        <button class="editor-primary" type="button" :disabled="!artwork || !preset || !placements.length" @click="apply">
          在主画板应用布局
        </button>
      </fieldset>
    </details>
    <button v-if="busy" type="button" @click="cancel">
      停止等待分析
    </button>
    <p v-if="host.busy.value || loading" role="status">
      正在处理图层…
    </p>
    <p v-if="chargedMicroPoints !== undefined" role="status">
      本次消耗 {{ (chargedMicroPoints / 1000).toFixed(4) }} AI 点
    </p>
    <p v-if="operationId" class="editor-hint">
      记录：{{ operationId }}
    </p>
    <p v-if="error" role="alert">
      {{ error }}
    </p>
    <p v-for="warning in warnings" :key="warning" role="status">
      {{ warning }}
    </p>
  </section>
</template>

<style scoped>
.watermark-editor-panel {
  min-width: 0;
}
.workfile-row {
  padding: 10px 12px;
  border-bottom: 1px solid var(--saier-color-border);
}
fieldset {
  min-width: 0;
  margin: 0;
  padding: 0;
  border: 0;
}
.setup-fields {
  display: grid;
  gap: 10px;
  padding: 4px 12px 12px;
}
.setup-fields > label:not(.painter-file-input) {
  display: grid;
  gap: 5px;
  color: var(--saier-color-text-muted);
}
.setup-fields > label.inline {
  display: flex;
  align-items: center;
  gap: 6px;
}
.setup-fields :where(select, textarea, input[type='password'], input[type='text'], input[type='number']) {
  width: 100%;
}
.quick-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 8px;
  align-items: center;
}
.quick-row > label:not(.inline) {
  display: grid;
  gap: 4px;
  color: var(--saier-color-text-muted);
}
.section-divider {
  width: 100%;
  margin: 2px 0;
  border: 0;
  border-top: 1px solid var(--saier-color-border);
}
.sub-heading {
  font-size: 12px;
  color: var(--saier-color-text);
}
textarea {
  resize: vertical;
}
summary {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 36px;
  padding: 0 12px;
  cursor: pointer;
  list-style: none;
  font-weight: 500;
}
summary::-webkit-details-marker {
  display: none;
}
summary > :last-child {
  margin-left: auto;
  color: var(--saier-color-text-subtle);
}
.disclosure-caret {
  font-size: 11px;
  color: var(--saier-color-text-muted);
}
details[open] .disclosure-caret {
  transform: rotate(90deg);
}
details {
  border-top: 1px solid var(--saier-color-border);
}
.exports {
  display: grid;
  gap: 8px;
  padding: 12px;
  border-top: 1px solid var(--saier-color-border);
}
.export-label {
  display: flex;
  justify-content: space-between;
  font-size: 11px;
  color: var(--saier-color-text-muted);
}
.export-label span {
  color: var(--saier-color-text-subtle);
}
.export-formats {
  display: grid;
  grid-template-columns: 1fr 1fr var(--saier-control-size);
  gap: 6px;
}
.save-workfile {
  padding: 0;
}
.watermark-editor-panel > p {
  padding: 8px 12px;
  margin: 0;
  overflow-wrap: anywhere;
}
[role='alert'] {
  color: var(--saier-color-danger);
}
@media (pointer: coarse) {
  summary {
    min-height: 44px;
  }
}
</style>
