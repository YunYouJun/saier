use std::collections::HashMap;

use saier_brush::BrushTextureKind;
use saier_command::{AuthorKind, DocumentStore, KernelCommand, TileDelta};
use saier_scene::{
    f32_to_u16, u16_to_f32, NodeId, SelectionMask, TileBuffer, TileCoord, TILE_SIZE,
};
use serde::{Deserialize, Serialize};

use crate::theme::{ThemeRegistry, ThemeSpec};

/// Capability class declared by a [`StudioPlugin`] manifest.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PluginCapability {
    RasterFilter,
    BrushPack,
    ThemePack,
    CommandMacro,
}

/// Declarative command exposed by a plugin into the Studio command palette / toolbar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginActionSpec {
    pub id: String,
    pub label: String,
    pub description: String,
}

/// Metadata manifest identifying a Studio extension plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub capabilities: Vec<PluginCapability>,
    pub actions: Vec<PluginActionSpec>,
}

/// Mediated host interface allowing plugins to inspect/mutate the canvas atomically with full Undo.
pub struct PluginHost<'a> {
    store: &'a mut DocumentStore,
    active_layer: NodeId,
    selection: Option<&'a SelectionMask>,
    brush_texture: &'a mut BrushTextureKind,
    brush_texture_strength: &'a mut f32,
    watercolor_dilution: &'a mut f32,
    watercolor_persistence: &'a mut f32,
    requested_tool_id: Option<&'static str>,
    committed_tiles: bool,
}

impl<'a> PluginHost<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        store: &'a mut DocumentStore,
        active_layer: NodeId,
        selection: Option<&'a SelectionMask>,
        brush_texture: &'a mut BrushTextureKind,
        brush_texture_strength: &'a mut f32,
        watercolor_dilution: &'a mut f32,
        watercolor_persistence: &'a mut f32,
    ) -> Self {
        Self {
            store,
            active_layer,
            selection,
            brush_texture,
            brush_texture_strength,
            watercolor_dilution,
            watercolor_persistence,
            requested_tool_id: None,
            committed_tiles: false,
        }
    }

    #[must_use]
    pub const fn requested_tool_id(&self) -> Option<&'static str> {
        self.requested_tool_id
    }

    #[must_use]
    pub const fn did_commit_tiles(&self) -> bool {
        self.committed_tiles
    }

    /// Configures active brush texture & optional watercolor dynamics from a brush-pack plugin.
    pub fn apply_brush_pack_preset(
        &mut self,
        tool_id: &'static str,
        texture: BrushTextureKind,
        strength: f32,
        dilution: Option<f32>,
        persistence: Option<f32>,
    ) {
        self.requested_tool_id = Some(tool_id);
        *self.brush_texture = texture;
        *self.brush_texture_strength = strength.clamp(0.0, 1.0);
        if let Some(d) = dilution {
            *self.watercolor_dilution = d.clamp(0.0, 1.0);
        }
        if let Some(p) = persistence {
            *self.watercolor_persistence = p.clamp(0.0, 0.98);
        }
    }

    /// Applies a per-pixel linear premultiplied filter to the active raster layer (respecting active selection),
    /// committed as one atomic [`KernelCommand::PatchRasterTiles`] (`Cmd/Ctrl+Z` undoable).
    pub fn transform_active_raster_pixels<F>(
        &mut self,
        commit_label: &str,
        mut f: F,
    ) -> Result<usize, String>
    where
        F: FnMut(i32, i32, [f32; 4]) -> [f32; 4],
    {
        let snap = self
            .store
            .snapshot("main")
            .map_err(|e| format!("无法读取文档快照: {e}"))?;
        let Some(node) = snap.node(self.active_layer) else {
            return Err("找不到当前活动图层".to_owned());
        };
        let Some(tiles) = node.tiles() else {
            return Err("当前图层不是栅格图层，请先切换到栅格图层".to_owned());
        };
        if tiles.is_empty() {
            return Err("当前图层为空，没有可处理的像素".to_owned());
        }

        let mut new_bufs: Vec<(TileCoord, Option<saier_scene::TileId>, TileBuffer)> = Vec::new();
        let mut modified_pixels = 0usize;

        for (&coord, &tid) in tiles.iter() {
            let Some(buf) = self.store.pool().get(tid) else {
                continue;
            };
            let (ox, oy) = coord.pixel_origin();
            let mut next = (**buf).clone();
            let mut tile_changed = false;

            for ly in 0..TILE_SIZE {
                let doc_y = oy + ly as i32;
                for lx in 0..TILE_SIZE {
                    let doc_x = ox + lx as i32;
                    let sel = self.selection.map_or(1.0, |m| m.alpha_at(doc_x, doc_y));
                    if sel <= 0.0 {
                        continue;
                    }
                    let raw = buf.get_pixel(lx, ly);
                    if raw[3] == 0 {
                        continue;
                    }
                    let src = [
                        u16_to_f32(raw[0]),
                        u16_to_f32(raw[1]),
                        u16_to_f32(raw[2]),
                        u16_to_f32(raw[3]),
                    ];
                    let out = f(doc_x, doc_y, src);
                    let blended = if (sel - 1.0).abs() > 1e-4 {
                        [
                            src[0] * (1.0 - sel) + out[0] * sel,
                            src[1] * (1.0 - sel) + out[1] * sel,
                            src[2] * (1.0 - sel) + out[2] * sel,
                            src[3] * (1.0 - sel) + out[3] * sel,
                        ]
                    } else {
                        out
                    };
                    let encoded = [
                        f32_to_u16(blended[0].clamp(0.0, 1.0)),
                        f32_to_u16(blended[1].clamp(0.0, 1.0)),
                        f32_to_u16(blended[2].clamp(0.0, 1.0)),
                        f32_to_u16(blended[3].clamp(0.0, 1.0)),
                    ];
                    if encoded != raw {
                        next.set_pixel(lx, ly, encoded);
                        tile_changed = true;
                        modified_pixels += 1;
                    }
                }
            }

            if tile_changed {
                new_bufs.push((coord, Some(tid), next));
            }
        }

        if new_bufs.is_empty() {
            return Ok(0);
        }

        let mut deltas = Vec::with_capacity(new_bufs.len());
        for (coord, before, buf) in new_bufs {
            let after = self.store.pool_mut().insert(buf);
            if before != after {
                deltas.push(TileDelta {
                    coord,
                    before,
                    after,
                });
            }
        }

        if !deltas.is_empty() {
            self.store
                .commit(
                    "main",
                    commit_label,
                    AuthorKind::Human,
                    KernelCommand::PatchRasterTiles {
                        layer_id: self.active_layer,
                        deltas,
                        source_meta: None,
                    },
                )
                .map_err(|e| format!("提交滤镜失败: {e}"))?;
            self.committed_tiles = true;
        }

        Ok(modified_pixels)
    }
}

/// Extension interface for Studio filters, brush packs, custom skins, and automated workflows.
pub trait StudioPlugin: Send + Sync {
    fn manifest(&self) -> PluginManifest;

    /// Called once when the plugin is registered so it can register custom themes or assets.
    fn on_register(&self, _themes: &mut ThemeRegistry) {}

    /// Runs a plugin action through the sandboxed [`PluginHost`].
    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String>;
}

/// Registry managing built-in and external plugins loaded into `Saier Studio`.
#[derive(Default)]
pub struct PluginRegistry {
    plugins: Vec<Box<dyn StudioPlugin>>,
    enabled: HashMap<String, bool>,
}

impl PluginRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, plugin: Box<dyn StudioPlugin>, themes: &mut ThemeRegistry) {
        let manifest = plugin.manifest();
        plugin.on_register(themes);
        self.enabled.insert(manifest.id, true);
        self.plugins.push(plugin);
    }

    #[must_use]
    pub fn list_manifests(&self) -> Vec<(PluginManifest, bool)> {
        self.plugins
            .iter()
            .map(|p| {
                let m = p.manifest();
                let on = self.enabled.get(&m.id).copied().unwrap_or(true);
                (m, on)
            })
            .collect()
    }

    pub fn toggle_enabled(&mut self, plugin_id: &str) {
        if let Some(flag) = self.enabled.get_mut(plugin_id) {
            *flag = !*flag;
        }
    }

    pub fn execute(
        &self,
        plugin_id: &str,
        action_id: &str,
        host: &mut PluginHost<'_>,
    ) -> Result<String, String> {
        let is_on = self.enabled.get(plugin_id).copied().unwrap_or(false);
        if !is_on {
            return Err("该插件已禁用".to_owned());
        }
        let Some(plugin) = self.plugins.iter().find(|p| p.manifest().id == plugin_id) else {
            return Err(format!("未找到插件: {plugin_id}"));
        };
        plugin.execute(action_id, host)
    }
}

/// Registers default built-in plugins showcasing SAI2 raster filters, brush packs, and themes.
pub fn register_builtin_plugins(registry: &mut PluginRegistry, themes: &mut ThemeRegistry) {
    registry.register(Box::new(Sai2LineExtractPlugin), themes);
    registry.register(Box::new(SaierStudioPackPlugin), themes);
}

struct Sai2LineExtractPlugin;

impl StudioPlugin for Sai2LineExtractPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "sai2_line_extract".to_owned(),
            name: "SAI2 线稿提取滤镜".to_owned(),
            version: "1.0.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "将扫描纸稿的白色背景转为透明 Alpha，保留干净可上色的线稿".to_owned(),
            capabilities: vec![PluginCapability::RasterFilter],
            actions: vec![
                PluginActionSpec {
                    id: "luminance_to_alpha".to_owned(),
                    label: "亮度转化为透明度".to_owned(),
                    description: "经典 SAI 功能：白底透明化，黑线保持不透明".to_owned(),
                },
                PluginActionSpec {
                    id: "auto_contrast_ink".to_owned(),
                    label: "线稿加深强化".to_owned(),
                    description: "增强灰阶线条对比度与墨色深度".to_owned(),
                },
            ],
        }
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        match action_id {
            "luminance_to_alpha" => {
                let count = host.transform_active_raster_pixels(
                    "插件: 亮度转化为透明度",
                    |_x, _y, px| {
                        let a = px[3].clamp(0.0, 1.0);
                        if a <= 1e-5 {
                            return [0.0; 4];
                        }
                        let r = (px[0] / a).clamp(0.0, 1.0);
                        let g = (px[1] / a).clamp(0.0, 1.0);
                        let b = (px[2] / a).clamp(0.0, 1.0);
                        let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
                        let ink_alpha = ((1.0 - lum) * a).clamp(0.0, 1.0);
                        if ink_alpha <= 1e-4 {
                            [0.0; 4]
                        } else {
                            let darken = 0.25;
                            [
                                r * darken * ink_alpha,
                                g * darken * ink_alpha,
                                b * darken * ink_alpha,
                                ink_alpha,
                            ]
                        }
                    },
                )?;
                Ok(format!("已执行「亮度转化为透明度」({count} px，可撤回)"))
            }
            "auto_contrast_ink" => {
                let count = host.transform_active_raster_pixels(
                    "插件: 线稿加深强化",
                    |_x, _y, px| {
                        let a = px[3].clamp(0.0, 1.0);
                        if a <= 1e-5 {
                            return [0.0; 4];
                        }
                        let next_a = (a * 1.35).clamp(0.0, 1.0);
                        let r = (px[0] / a * 0.75).clamp(0.0, 1.0);
                        let g = (px[1] / a * 0.75).clamp(0.0, 1.0);
                        let b = (px[2] / a * 0.75).clamp(0.0, 1.0);
                        [r * next_a, g * next_a, b * next_a, next_a]
                    },
                )?;
                Ok(format!("已执行「线稿加深强化」({count} px)"))
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }
}

struct SaierStudioPackPlugin;

impl StudioPlugin for SaierStudioPackPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "saier_studio_pack".to_owned(),
            name: "水彩纸纹与画室皮肤包".to_owned(),
            version: "1.0.0".to_owned(),
            author: "Saier Built-in".to_owned(),
            description: "扩展冷压水彩纸/木炭笔刷纹理预设与「暖色画室」主题皮肤".to_owned(),
            capabilities: vec![PluginCapability::BrushPack, PluginCapability::ThemePack],
            actions: vec![
                PluginActionSpec {
                    id: "preset_cold_press_watercolor".to_owned(),
                    label: "冷压水彩纸预设".to_owned(),
                    description: "切换水彩笔 + 冷压水彩纸纹 (55%)".to_owned(),
                },
                PluginActionSpec {
                    id: "preset_charcoal_sketch".to_owned(),
                    label: "木炭粗粒素描预设".to_owned(),
                    description: "切换铅笔 + 木炭粗粒纸纹 (72%)".to_owned(),
                },
            ],
        }
    }

    fn on_register(&self, themes: &mut ThemeRegistry) {
        themes.register(ThemeSpec {
            id: "saier_atelier_warm".to_owned(),
            name: "暖色画室 (扩展皮肤)".to_owned(),
            is_dark: false,
            panel_bg: [0xf4, 0xee, 0xe3, 255],
            toolbar_bg: [0xeb, 0xe3, 0xd5, 255],
            control_bg: [0xff, 0xfd, 0xf9, 255],
            control_hover: [0xf3, 0xec, 0xe0, 255],
            border: [72, 54, 34, 38],
            text_primary: [0x2d, 0x24, 0x1c, 255],
            text_muted: [0x75, 0x67, 0x58, 255],
            accent: [0xd9, 0x6b, 0x38, 255],
            accent_fill: [0xd9, 0x6b, 0x38, 42],
            canvas_backdrop: [0xd5, 0xcc, 0xbd, 255],
            shadow_color: [45, 32, 18, 42],
            panel_radius: 10,
            control_radius: 6,
            shadow_blur: 16,
        });
    }

    fn execute(&self, action_id: &str, host: &mut PluginHost<'_>) -> Result<String, String> {
        match action_id {
            "preset_cold_press_watercolor" => {
                host.apply_brush_pack_preset(
                    "watercolor",
                    BrushTextureKind::WatercolorColdPress,
                    0.55,
                    Some(0.42),
                    Some(0.82),
                );
                Ok("已激活「冷压水彩纸」笔刷预设".to_owned())
            }
            "preset_charcoal_sketch" => {
                host.apply_brush_pack_preset(
                    "pencil",
                    BrushTextureKind::CharcoalGrain,
                    0.72,
                    None,
                    None,
                );
                Ok("已激活「木炭粗粒素描」笔刷预设".to_owned())
            }
            other => Err(format!("未知插件动作: {other}")),
        }
    }
}
