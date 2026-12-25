import type { SitePainterPanelItem } from '~/types/painter-shell'

export const CORE_PAINTER_PANEL_ITEMS: readonly SitePainterPanelItem[] = [
  { id: 'options', icon: 'i-ph-sliders-horizontal' },
  { id: 'controls', icon: 'i-ph-palette' },
  { id: 'layers', icon: 'i-ph-stack' },
  { id: 'navigator', icon: 'i-ph-map-trifold' },
  { id: 'diagnostics', icon: 'i-ph-activity' },
]
