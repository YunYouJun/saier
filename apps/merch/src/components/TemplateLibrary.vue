<script setup lang="ts">
import type { PrintTemplateCategory, PrintTemplateSpec } from '@saier/print'
import { buildPrintTemplateSvgData, BUILTIN_PRINT_TEMPLATES, printTemplatePixelSize } from '@saier/print'
import { onUnmounted, ref, watch } from 'vue'
import { useWorkshop } from '../workshop'

defineEmits<{ help: [] }>()
const ws = useWorkshop()
const open = ref<PrintTemplateCategory | null>(ws.spec.category)
const compact = matchMedia('(max-width: 960px)')

// On narrow screens the accordion becomes a tab strip with one visible panel.
function showActiveGroup(): void {
  if (compact.matches && !open.value)
    open.value = ws.spec.category
}
compact.addEventListener('change', showActiveGroup)
onUnmounted(() => compact.removeEventListener('change', showActiveGroup))

function tile(spec: PrintTemplateSpec) {
  const size = printTemplatePixelSize(spec)
  const [w, h] = size
  const path = buildPrintTemplateSvgData(spec, size).guides.find(g => g.role === 'trim')!.d
  const title = ({
    badge_58_circle: '圆形 58 mm',
    badge_75_circle: '圆形 75 mm',
    badge_65x40_rect: '长方形 65×40',
    badge_57x52_heart: '心形 57×52',
    book_b5_cover_spread: 'B5 封面书脊',
    book_a5_cover_spread: 'A5 封面书脊',
    book_b5_manga_600: 'B5 漫画内页',
    acrylic_standee_10cm: '立牌 10 cm',
    acrylic_standee_15cm: '立牌 15 cm',
    acrylic_standee_18cm: '立牌 18 cm',
    acrylic_keychain_6cm: '挂件 6 cm',
  } as Record<string, string>)[spec.id] ?? spec.name_zh.split(' (')[0]!
  const short = title.replace(/ mm| \d+×\d+|单页|书脊| \/ 票根/, '').replace(' cm', 'cm').replace('漫画内页', '漫画')
  return { spec, w, h, path, title, short }
}

const groups = [
  { id: 'badge', title: '吧唧徽章', icon: 'i-ph-circle' },
  { id: 'acrylic', title: '亚克力', icon: 'i-ph-stack' },
  { id: 'paper', title: '纸品票根', icon: 'i-ph-ticket' },
  { id: 'book', title: '本子印刷', icon: 'i-ph-book-open' },
] as const
const categories = groups.map(group => ({
  ...group,
  items: BUILTIN_PRINT_TEMPLATES.filter(p => p.spec.category === group.id).map(p => tile(p.spec)),
}))

watch(() => ws.spec.id, () => { open.value = ws.spec.category })
</script>

<template>
  <aside class="library" aria-label="模板库">
    <div class="library-title">
      <h2>模板库</h2>
      <span>{{ BUILTIN_PRINT_TEMPLATES.length }} 款</span>
    </div>
    <div class="categories">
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
          <button
            v-for="item in group.items" :key="item.spec.id" class="tile"
            :aria-pressed="item.spec.id === ws.spec.id"
            :aria-label="item.spec.name_zh" :title="item.spec.note_zh"
            @click="ws.select(item.spec)"
          >
            <svg :viewBox="`0 0 ${item.w} ${item.h}`" aria-hidden="true" :class="{ small: item.spec.id === 'badge_58_circle' }">
              <clipPath :id="`tile-${item.spec.id}`"><path :d="item.path" /></clipPath>
              <g :clip-path="`url(#tile-${item.spec.id})`">
                <rect v-if="item.spec.category !== 'acrylic'" :width="item.w" :height="item.h" fill="white" />
                <image v-bind="ws.thumbnail(item.spec, item.w, item.h)" />
              </g>
              <ellipse
                v-if="item.spec.standee_slot_mm" :cx="item.w / 2" :cy="item.h * 0.94" :rx="item.w * 0.34" :ry="item.h * 0.033"
                fill="#c2d6e780" stroke="#a0bed1" :stroke-width="item.h / 120"
              />
            </svg>
            <span class="desktop-only">{{ item.title }}</span>
            <span class="mobile-only">{{ item.short }}</span>
            <span v-if="item.spec.id === ws.spec.id" class="tile-check"><span class="i-ph-check-bold" /></span>
          </button>
        </div>
      </div>
      <button class="help" aria-label="使用帮助" @click="$emit('help')">
        <span class="i-ph-question" /><span class="desktop-only">使用帮助</span>
      </button>
    </div>
  </aside>
</template>
