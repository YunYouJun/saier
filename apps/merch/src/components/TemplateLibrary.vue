<script setup lang="ts">
import type { PrintMotionHintAction, PrintTemplateCategory, PrintTemplateFamily, PrintTemplatePreset, PrintTemplateSpec } from '@saier/print'
import {
  buildPrintTemplateSvgData,
  BUILTIN_PRINT_TEMPLATES,
  findTemplateMotionHint,
  getPrintTemplateCatalog,
  groupPrintTemplatesByFamily,
  printTemplatePixelSize,
  searchPrintTemplates,
} from '@saier/print'
import { computed, nextTick, onUnmounted, reactive, ref, useTemplateRef, watch } from 'vue'
import { useWorkshop } from '../workshop'

const emit = defineEmits<{
  help: []
  selected: [spec: PrintTemplateSpec]
  motionHint: [action: PrintMotionHintAction]
}>()
const ws = useWorkshop()
const open = ref<PrintTemplateCategory | null>(ws.spec.category)
const query = ref('')
const searchInput = useTemplateRef('searchInput')
const expandedFamilyId = ref<string | null>(getPrintTemplateCatalog(ws.spec.id)?.family_id ?? null)
const lastVariantByFamily = reactive<Record<string, string>>({})
const compact = matchMedia('(max-width: 960px)')

// On narrow screens the accordion becomes a tab strip with one visible panel.
function showActiveGroup(): void {
  if (compact.matches && !open.value)
    open.value = ws.spec.category
}
compact.addEventListener('change', showActiveGroup)
onUnmounted(() => compact.removeEventListener('change', showActiveGroup))

const previewGeomCache = new WeakMap<PrintTemplateSpec, { spec: PrintTemplateSpec, w: number, h: number, path: string }>()

function previewGeom(spec: PrintTemplateSpec) {
  const cached = previewGeomCache.get(spec)
  if (cached)
    return cached
  const size = printTemplatePixelSize(spec)
  const [w, h] = size
  const path = buildPrintTemplateSvgData(spec, size).guides.find(g => g.role === 'trim')!.d
  const geom = { spec, w, h, path }
  previewGeomCache.set(spec, geom)
  return geom
}

function focusSearch(): void {
  ws.panel = 'templates'
  void nextTick(() => {
    searchInput.value?.focus()
    searchInput.value?.select()
  })
}

function onSearchEscape(e: KeyboardEvent): void {
  if (e.isComposing)
    return
  e.preventDefault()
  e.stopPropagation()
  if (query.value)
    query.value = ''
  else
    searchInput.value?.blur()
}

defineExpose({ focusSearch })

const groups = [
  { id: 'badge', title: '吧唧徽章', icon: 'i-ph-circle' },
  { id: 'acrylic', title: '亚克力', icon: 'i-ph-stack' },
  { id: 'paper', title: '纸品票根', icon: 'i-ph-ticket' },
  { id: 'book', title: '本子印刷', icon: 'i-ph-book-open' },
] as const

const categories = groups.map(group => ({
  ...group,
  families: groupPrintTemplatesByFamily(BUILTIN_PRINT_TEMPLATES, group.id),
  count: BUILTIN_PRINT_TEMPLATES.filter(p => p.spec.category === group.id).length,
}))

const isSearching = computed(() => query.value.trim().length > 0)
const searchMatches = computed(() => searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, query.value))
const motionHint = computed(() => findTemplateMotionHint(query.value))

function displayPresetFor(family: PrintTemplateFamily): PrintTemplatePreset {
  const active = family.variants.find(v => v.spec.id === ws.spec.id)
  if (active)
    return active
  const rememberedId = lastVariantByFamily[family.family_id]
  const remembered = rememberedId ? family.variants.find(v => v.spec.id === rememberedId) : undefined
  return remembered ?? family.default_preset
}

function familyContainsActive(family: PrintTemplateFamily): boolean {
  return family.variants.some(v => v.spec.id === ws.spec.id)
}

function isFamilyExpanded(family: PrintTemplateFamily): boolean {
  if (family.variants.length <= 1)
    return false
  return expandedFamilyId.value !== null
    ? expandedFamilyId.value === family.family_id
    : familyContainsActive(family)
}

function selectVariant(preset: PrintTemplatePreset): void {
  if (ws.exporting)
    return
  const fid = preset.catalog?.family_id
  if (fid) {
    lastVariantByFamily[fid] = preset.spec.id
    expandedFamilyId.value = fid
  }
  const changed = ws.select(preset.spec)
  if (changed)
    emit('selected', preset.spec)
}

function handleFamilyTileClick(family: PrintTemplateFamily): void {
  if (family.variants.length <= 1) {
    selectVariant(family.default_preset)
    return
  }
  // Clicking an unselected multi-variant family tile only toggles expansion without mutating design.
  if (expandedFamilyId.value === family.family_id && !familyContainsActive(family))
    expandedFamilyId.value = null
  else
    expandedFamilyId.value = family.family_id
}

function rowFamilies(families: PrintTemplateFamily[]): Array<{ key: string, families: PrintTemplateFamily[], expanded?: PrintTemplateFamily }> {
  const cols = compact.matches ? 4 : 2
  const rows: Array<{ key: string, families: PrintTemplateFamily[], expanded?: PrintTemplateFamily }> = []
  for (let i = 0; i < families.length; i += cols) {
    const chunk = families.slice(i, i + cols)
    const exp = chunk.find(f => isFamilyExpanded(f))
    rows.push({ key: chunk.map(f => f.family_id).join('-'), families: chunk, expanded: exp })
  }
  return rows
}

function shortLabel(text: string): string {
  return text.replace(/ \/ .+$/, '').replace('亚克力', '').replace('圆角', '')
}

watch(() => ws.spec.id, (newId) => {
  open.value = ws.spec.category
  const fid = getPrintTemplateCatalog(newId)?.family_id
  if (fid) {
    lastVariantByFamily[fid] = newId
    expandedFamilyId.value = fid
  }
})
</script>

<template>
  <aside class="library" aria-label="模板库">
    <div class="library-title">
      <h2>模板库</h2>
      <span>{{ BUILTIN_PRINT_TEMPLATES.length }} 款</span>
    </div>
    <div class="library-search">
      <span class="i-ph-magnifying-glass" aria-hidden="true" />
      <input
        ref="searchInput"
        v-model="query"
        type="search"
        :placeholder="`搜索 ${BUILTIN_PRINT_TEMPLATES.length} 款模板 / 钥匙扣 / 尺寸`"
        aria-label="搜索模板"
        @keydown.escape="onSearchEscape"
      >
      <button v-if="query" class="search-clear" type="button" aria-label="清除搜索" @click="query = ''">
        <span class="i-ph-x-circle-fill" />
      </button>
    </div>

    <div v-if="isSearching" class="search-results">
      <button
        v-if="motionHint"
        class="motion-hint-card"
        type="button"
        @click="emit('motionHint', motionHint.action)"
      >
        <span class="i-ph-sparkle" aria-hidden="true" />
        <span class="motion-hint-text">
          <strong>{{ motionHint.labelZh }}</strong>
          <small>{{ motionHint.hintZh }}</small>
        </span>
        <span class="i-ph-caret-right" aria-hidden="true" />
      </button>
      <p v-if="!searchMatches.length && !motionHint" class="search-empty">
        未找到匹配的制品模板
      </p>
      <div v-else class="tiles search-tiles">
        <button
          v-for="match in searchMatches" :key="match.preset.spec.id" class="tile"
          :disabled="ws.exporting"
          :aria-pressed="match.preset.spec.id === ws.spec.id"
          :aria-label="match.preset.spec.name_zh"
          :title="match.preset.spec.note_zh"
          @click="selectVariant(match.preset)"
        >
          <span v-if="match.matchedTag" class="tile-tag">{{ match.matchedTag }}</span>
          <svg :viewBox="`0 0 ${previewGeom(match.preset.spec).w} ${previewGeom(match.preset.spec).h}`" aria-hidden="true">
            <clipPath :id="`search-${match.preset.spec.id}`"><path :d="previewGeom(match.preset.spec).path" /></clipPath>
            <g :clip-path="`url(#search-${match.preset.spec.id})`">
              <rect v-if="match.preset.spec.category !== 'acrylic'" :width="previewGeom(match.preset.spec).w" :height="previewGeom(match.preset.spec).h" fill="white" />
              <image v-bind="ws.thumbnail(match.preset.spec, previewGeom(match.preset.spec).w, previewGeom(match.preset.spec).h)" />
            </g>
            <ellipse
              v-if="match.preset.spec.standee_slot_mm"
              :cx="previewGeom(match.preset.spec).w / 2" :cy="previewGeom(match.preset.spec).h * 0.94"
              :rx="previewGeom(match.preset.spec).w * 0.34" :ry="previewGeom(match.preset.spec).h * 0.033"
              fill="#c2d6e780" stroke="#a0bed1" :stroke-width="previewGeom(match.preset.spec).h / 120"
            />
          </svg>
          <span class="desktop-only">{{ match.preset.spec.name_zh }}</span>
          <span class="mobile-only">{{ match.preset.catalog?.variant_label_zh ?? match.preset.spec.name_zh }}</span>
          <span v-if="match.preset.spec.id === ws.spec.id" class="tile-check"><span class="i-ph-check-bold" /></span>
        </button>
      </div>
    </div>

    <div v-else class="categories">
      <div v-for="group in categories" :key="group.id" class="category">
        <button
          class="category-label"
          :class="{ active: open === group.id }"
          :aria-expanded="open === group.id"
          @click="open = !compact.matches && open === group.id ? null : group.id"
        >
          <span :class="group.icon" />
          {{ group.title }}
          <span :class="open === group.id ? 'i-ph-caret-down' : 'i-ph-caret-right'" />
        </button>
        <div v-if="open === group.id" class="tiles">
          <template v-for="row in rowFamilies(group.families)" :key="row.key">
            <button
              v-for="family in row.families" :key="family.family_id" class="tile"
              :class="{ 'is-family': family.variants.length > 1 }"
              :disabled="ws.exporting && family.variants.length <= 1"
              :aria-pressed="familyContainsActive(family)"
              :aria-expanded="family.variants.length > 1 ? isFamilyExpanded(family) : undefined"
              :aria-label="family.variants.length > 1 ? `${family.family_name_zh}（${family.variants.length} 款）` : family.default_preset.spec.name_zh"
              :title="displayPresetFor(family).spec.note_zh"
              @click="handleFamilyTileClick(family)"
            >
              <span v-if="family.variants.length > 1" class="tile-count">{{ family.variants.length }} 款</span>
              <svg :viewBox="`0 0 ${previewGeom(displayPresetFor(family).spec).w} ${previewGeom(displayPresetFor(family).spec).h}`" aria-hidden="true" :class="{ small: displayPresetFor(family).spec.id === 'badge_58_circle' }">
                <clipPath :id="`tile-${family.family_id}`"><path :d="previewGeom(displayPresetFor(family).spec).path" /></clipPath>
                <g :clip-path="`url(#tile-${family.family_id})`">
                  <rect v-if="displayPresetFor(family).spec.category !== 'acrylic'" :width="previewGeom(displayPresetFor(family).spec).w" :height="previewGeom(displayPresetFor(family).spec).h" fill="white" />
                  <image v-bind="ws.thumbnail(displayPresetFor(family).spec, previewGeom(displayPresetFor(family).spec).w, previewGeom(displayPresetFor(family).spec).h)" />
                </g>
                <ellipse
                  v-if="displayPresetFor(family).spec.standee_slot_mm"
                  :cx="previewGeom(displayPresetFor(family).spec).w / 2" :cy="previewGeom(displayPresetFor(family).spec).h * 0.94"
                  :rx="previewGeom(displayPresetFor(family).spec).w * 0.34" :ry="previewGeom(displayPresetFor(family).spec).h * 0.033"
                  fill="#c2d6e780" stroke="#a0bed1" :stroke-width="previewGeom(displayPresetFor(family).spec).h / 120"
                />
              </svg>
              <span class="desktop-only">{{ family.family_name_zh }}</span>
              <span class="mobile-only">{{ shortLabel(family.family_name_zh) }}</span>
              <span v-if="familyContainsActive(family)" class="tile-check"><span class="i-ph-check-bold" /></span>
            </button>
            <div v-if="row.expanded" class="variant-strip" role="group" :aria-label="`${row.expanded.family_name_zh}规格`">
              <button
                v-for="variant in row.expanded.variants" :key="variant.spec.id"
                class="variant-pill"
                type="button"
                :disabled="ws.exporting"
                :aria-pressed="variant.spec.id === ws.spec.id"
                :aria-label="variant.spec.name_zh"
                :title="`${variant.spec.name_zh} · ${Math.round(variant.spec.spine_width_mm ? variant.spec.trim_width_mm * 2 + variant.spec.spine_width_mm : variant.spec.trim_width_mm)}×${Math.round(variant.spec.trim_height_mm)} mm`"
                @click="selectVariant(variant)"
              >
                <span v-if="variant.spec.id === ws.spec.id" class="i-ph-check-bold" aria-hidden="true" />
                {{ variant.catalog?.variant_label_zh ?? variant.spec.name_zh }}
              </button>
            </div>
          </template>
        </div>
      </div>
      <button class="help" aria-label="使用帮助" @click="$emit('help')">
        <span class="i-ph-question" /><span class="desktop-only">使用帮助</span>
      </button>
    </div>
  </aside>
</template>
