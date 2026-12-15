//! Core interactive on-canvas text editing state machine (selection, caret, IME preedit, and box handles).

use std::collections::HashMap;
use std::ops::Range;

use saier_scene::{NodeId, TextLayerSpec, TextOrientation, TileBuffer, TileCoord};

use crate::text_render::{
    find_caret_line_index, layout_text_layer, text_word_range_at, TextLayout,
};

/// Interactive hit zone on an active on-canvas text editing box.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextBoxHandle {
    Body,
    TopLeft,
    TopRight,
    BottomRight,
    BottomLeft,
    Rotate,
}

/// Editing navigation/mutation commands routed from keyboard events while editing text on canvas.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TextEditKeyAction {
    Backspace,
    Delete,
    Enter,
    Left { extend: bool },
    Right { extend: bool },
    Up { extend: bool },
    Down { extend: bool },
    Home { extend: bool },
    End { extend: bool },
    SelectAll,
}

/// Active OS IME composition string (Preedit) displayed inline on canvas prior to commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextImePreedit {
    pub text: String,
    pub cursor_start: usize,
    pub cursor_end: usize,
}

#[derive(Clone, Debug)]
pub(crate) enum TextEditDrag {
    SelectChars,
    MoveBox {
        start_doc: [f32; 2],
        orig_x: f32,
        orig_y: f32,
    },
    ResizeCorner {
        handle: TextBoxHandle,
        start_doc: [f32; 2],
        orig_x: f32,
        orig_y: f32,
        orig_font_size: f32,
        orig_box_w: f32,
        orig_box_h: f32,
    },
    RotateBox {
        orig_x: f32,
        orig_y: f32,
        pivot_doc: [f32; 2],
        start_angle_rad: f32,
        orig_rot_deg: f32,
    },
}

/// Screen-space geometry & live properties exposed to UI shells (egui / SwiftUI) for rendering the text box.
#[derive(Clone, Debug, PartialEq)]
pub struct TextEditOverlayView {
    pub layer_id: NodeId,
    pub box_corners_screen: [[f32; 2]; 4],
    pub rotate_knob_screen: [f32; 2],
    pub caret_screen: ([f32; 2], [f32; 2]),
    pub selection_quads_screen: Vec<[[f32; 2]; 4]>,
    pub preedit_quads_screen: Vec<[[f32; 2]; 4]>,
    pub ime_rect_screen: [f32; 4],
    pub spec: TextLayerSpec,
    pub has_preedit: bool,
    pub has_selection: bool,
}

/// Active per-layer editing state held by [`crate::controller::StudioController`] until commit or cancel.
#[derive(Clone, Debug)]
pub struct TextEditSession {
    pub layer_id: NodeId,
    pub original_spec: TextLayerSpec,
    pub working_spec: TextLayerSpec,
    pub created_new: bool,
    pub caret: usize,
    pub anchor: usize,
    pub caret_affinity_downstream: bool,
    pub preedit: Option<TextImePreedit>,
    pub preview_tiles: HashMap<TileCoord, TileBuffer>,
    pub(crate) active_drag: Option<TextEditDrag>,
    pub last_click_ms: f64,
    pub last_click_pos: [f32; 2],
    pub click_streak: u8,
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn char_offset_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map_or(s.len(), |(b, _)| b)
}

impl TextEditSession {
    /// Creates a new editing session for `layer_id`, placing the initial caret at end of text.
    #[must_use]
    pub fn new(
        layer_id: NodeId,
        spec: TextLayerSpec,
        created_new: bool,
        preview_tiles: HashMap<TileCoord, TileBuffer>,
    ) -> Self {
        let len = spec.text.len();
        Self {
            layer_id,
            original_spec: spec.clone(),
            working_spec: spec,
            created_new,
            caret: len,
            anchor: len,
            caret_affinity_downstream: false,
            preedit: None,
            preview_tiles,
            active_drag: None,
            last_click_ms: -10_000.0,
            last_click_pos: [0.0, 0.0],
            click_streak: 0,
        }
    }

    /// Returns the clamped ordered byte selection range, or `None` when caret == anchor.
    #[must_use]
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let a = clamp_char_boundary(&self.working_spec.text, self.anchor);
        let c = clamp_char_boundary(&self.working_spec.text, self.caret);
        let (start, end) = if a <= c { (a, c) } else { (c, a) };
        (start < end).then_some(start..end)
    }

    /// Returns the currently selected substring, if any.
    #[must_use]
    pub fn selected_text(&self) -> Option<&str> {
        let range = self.selection_range()?;
        self.working_spec.text.get(range)
    }

    /// Computes the display [`TextLayerSpec`] (with live IME preedit spliced inline), optional preedit byte range,
    /// and effective caret byte offset within the spliced string.
    #[must_use]
    pub fn display_spec_and_preedit(&self) -> (TextLayerSpec, Option<Range<usize>>, usize) {
        let text = &self.working_spec.text;
        let del_start = clamp_char_boundary(text, self.anchor.min(self.caret));
        let del_end = clamp_char_boundary(text, self.anchor.max(self.caret));

        if let Some(ref pre) = self.preedit {
            if !pre.text.is_empty() {
                let mut spliced =
                    String::with_capacity(text.len() - (del_end - del_start) + pre.text.len());
                spliced.push_str(&text[..del_start]);
                spliced.push_str(&pre.text);
                spliced.push_str(&text[del_end..]);
                let pre_end = del_start + pre.text.len();
                let caret_pos = del_start + clamp_char_boundary(&pre.text, pre.cursor_start);
                let mut spec = self.working_spec.clone();
                spec.text = spliced;
                return (spec, Some(del_start..pre_end), caret_pos);
            }
        }
        (
            self.working_spec.clone(),
            None,
            clamp_char_boundary(text, self.caret),
        )
    }

    /// Deletes the active selection range (if any) and returns `true` if text changed.
    pub fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.working_spec.text.replace_range(range.clone(), "");
        self.caret = range.start;
        self.anchor = range.start;
        true
    }

    /// Replaces any active selection and inserts committed text at the caret, clearing IME preedit.
    pub fn insert_text(&mut self, text: &str) {
        self.preedit = None;
        let _ = self.delete_selection();
        let insert_at = clamp_char_boundary(&self.working_spec.text, self.caret);
        let clean = crate::os_clipboard::normalize_clipboard_text(text);
        self.working_spec.text.insert_str(insert_at, &clean);
        let next = insert_at + clean.len();
        self.caret = next;
        self.anchor = next;
    }

    /// Updates or clears the active IME composition (Preedit) using SDL3 character start/length offsets.
    pub fn set_preedit(&mut self, text: String, char_start: i32, char_len: i32) {
        if text.is_empty() {
            self.preedit = None;
            return;
        }
        let clean: String = text.chars().filter(|&c| c != '\r').collect();
        let (cursor_start, cursor_end) = if char_start < 0 {
            (clean.len(), clean.len())
        } else {
            let cs = char_offset_to_byte(&clean, char_start as usize);
            let ce = char_offset_to_byte(&clean, (char_start as usize) + char_len.max(0) as usize);
            (cs, ce.max(cs))
        };
        self.preedit = Some(TextImePreedit {
            text: clean,
            cursor_start,
            cursor_end,
        });
    }

    /// Selects the word/CJK unit around `byte_idx`.
    pub fn select_word_at(&mut self, byte_idx: usize) {
        let r = text_word_range_at(&self.working_spec.text, byte_idx);
        self.anchor = r.start;
        self.caret = r.end;
    }

    /// Applies an editing/navigation key command and returns `true` when state changed.
    pub fn handle_key(&mut self, action: TextEditKeyAction, layout: &TextLayout) -> bool {
        // Ignore stale preedit if a discrete non-IME navigation/delete command arrives directly.
        self.preedit = None;
        let len = self.working_spec.text.len();
        self.caret = clamp_char_boundary(&self.working_spec.text, self.caret);
        self.anchor = clamp_char_boundary(&self.working_spec.text, self.anchor);

        match action {
            TextEditKeyAction::Backspace => {
                if self.delete_selection() {
                    return true;
                }
                if self.caret == 0 {
                    return false;
                }
                if let Some((prev_idx, _)) = self.working_spec.text[..self.caret]
                    .char_indices()
                    .next_back()
                {
                    self.working_spec
                        .text
                        .replace_range(prev_idx..self.caret, "");
                    self.caret = prev_idx;
                    self.anchor = prev_idx;
                    return true;
                }
                false
            }
            TextEditKeyAction::Delete => {
                if self.delete_selection() {
                    return true;
                }
                if self.caret >= len {
                    return false;
                }
                if let Some(ch) = self.working_spec.text[self.caret..].chars().next() {
                    let end = self.caret + ch.len_utf8();
                    self.working_spec.text.replace_range(self.caret..end, "");
                    self.anchor = self.caret;
                    return true;
                }
                false
            }
            TextEditKeyAction::Enter => {
                self.insert_text("\n");
                true
            }
            TextEditKeyAction::SelectAll => {
                if self.anchor == 0 && self.caret == len {
                    return false;
                }
                self.anchor = 0;
                self.caret = len;
                true
            }
            TextEditKeyAction::Left { extend } => {
                self.caret_affinity_downstream = false;
                if !extend && self.caret != self.anchor {
                    let s = self.caret.min(self.anchor);
                    self.caret = s;
                    self.anchor = s;
                    return true;
                }
                let next = if self.caret == 0 {
                    0
                } else {
                    self.working_spec.text[..self.caret]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(idx, _)| idx)
                };
                self.move_caret_to(next, extend)
            }
            TextEditKeyAction::Right { extend } => {
                self.caret_affinity_downstream = false;
                if !extend && self.caret != self.anchor {
                    let e = self.caret.max(self.anchor);
                    self.caret = e;
                    self.anchor = e;
                    return true;
                }
                let next = if self.caret >= len {
                    len
                } else {
                    self.working_spec.text[self.caret..]
                        .chars()
                        .next()
                        .map_or(len, |ch| self.caret + ch.len_utf8())
                };
                if is_soft_wrap_start(layout, next) {
                    self.caret_affinity_downstream = true;
                }
                self.move_caret_to(next, extend)
            }
            TextEditKeyAction::Home { extend } => {
                let line_idx =
                    find_caret_line_index(layout, self.caret, self.caret_affinity_downstream);
                let target = layout.lines.get(line_idx).map_or(0, |l| l.byte_start);
                self.caret_affinity_downstream = is_soft_wrap_start(layout, target);
                self.move_caret_to(target.min(len), extend)
            }
            TextEditKeyAction::End { extend } => {
                let line_idx =
                    find_caret_line_index(layout, self.caret, self.caret_affinity_downstream);
                let target = layout.lines.get(line_idx).map_or(len, |l| l.byte_end);
                self.caret_affinity_downstream = false;
                self.move_caret_to(target.min(len), extend)
            }
            TextEditKeyAction::Up { extend } => {
                let (target, downstream) = move_caret_vertical(
                    &self.working_spec,
                    layout,
                    self.caret,
                    self.caret_affinity_downstream,
                    -1,
                );
                self.caret_affinity_downstream = downstream;
                self.move_caret_to(target, extend)
            }
            TextEditKeyAction::Down { extend } => {
                let (target, downstream) = move_caret_vertical(
                    &self.working_spec,
                    layout,
                    self.caret,
                    self.caret_affinity_downstream,
                    1,
                );
                self.caret_affinity_downstream = downstream;
                self.move_caret_to(target, extend)
            }
        }
    }

    fn move_caret_to(&mut self, next: usize, extend: bool) -> bool {
        let next = clamp_char_boundary(&self.working_spec.text, next);
        let prev = (self.caret, self.anchor);
        self.caret = next;
        if !extend {
            self.anchor = next;
        }
        (self.caret, self.anchor) != prev
    }

    /// Recomputes layout using the current `display_spec_and_preedit()` string.
    #[must_use]
    pub fn display_layout(&self) -> (TextLayerSpec, Option<Range<usize>>, usize, TextLayout) {
        let (spec, pre_range, eff_caret) = self.display_spec_and_preedit();
        let layout = layout_text_layer(&spec);
        (spec, pre_range, eff_caret, layout)
    }
}

fn is_soft_wrap_start(layout: &TextLayout, byte_idx: usize) -> bool {
    layout
        .lines
        .windows(2)
        .any(|pair| byte_idx == pair[1].byte_start && pair[1].byte_start == pair[0].byte_end)
}

fn move_caret_vertical(
    spec: &TextLayerSpec,
    layout: &TextLayout,
    caret: usize,
    prefer_downstream: bool,
    delta: i32,
) -> (usize, bool) {
    if layout.lines.is_empty() {
        return (caret, prefer_downstream);
    }
    let cur_idx = find_caret_line_index(layout, caret, prefer_downstream);
    let cur_line = &layout.lines[cur_idx];
    let next_idx = if delta < 0 {
        cur_line.line_idx.saturating_sub(1)
    } else {
        (cur_line.line_idx + 1).min(layout.lines.len() - 1)
    };
    if next_idx == cur_line.line_idx {
        return if delta < 0 {
            (0, false)
        } else {
            (spec.text.len(), false)
        };
    }

    let cur_coord = if let Some(g) = layout.glyphs[cur_line.glyph_range.clone()]
        .iter()
        .find(|g| caret <= g.byte_start)
    {
        match spec.orientation {
            TextOrientation::Horizontal => g.local_x,
            TextOrientation::Vertical => g.local_y,
        }
    } else {
        match spec.orientation {
            TextOrientation::Horizontal => cur_line.origin_x + cur_line.width,
            TextOrientation::Vertical => cur_line.origin_y + cur_line.height,
        }
    };

    let target_line = &layout.lines[next_idx];
    for g in &layout.glyphs[target_line.glyph_range.clone()] {
        let mid = match spec.orientation {
            TextOrientation::Horizontal => g.local_x + g.advance * 0.5,
            TextOrientation::Vertical => g.local_y + g.advance * 0.5,
        };
        if cur_coord <= mid {
            let downstream = target_line.line_idx > 0
                && g.byte_start == target_line.byte_start
                && target_line.byte_start == layout.lines[target_line.line_idx - 1].byte_end;
            return (g.byte_start, downstream);
        }
    }
    (target_line.byte_end, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_preedit_preserves_selection_and_commit_replaces_it_once() {
        let spec = TextLayerSpec {
            text: "A旧字B".into(),
            ..Default::default()
        };
        let mut s = TextEditSession::new(NodeId(1), spec, false, HashMap::new());
        s.anchor = 1;
        s.caret = "A旧字".len();
        s.set_preedit("あ🙂".into(), 1, 1);
        let (display, _, caret) = s.display_spec_and_preedit();
        assert_eq!((display.text.as_str(), caret), ("Aあ🙂B", "Aあ".len()));
        s.set_preedit(String::new(), 0, 0);
        assert_eq!(s.selected_text(), Some("旧字"));
        s.insert_text("新\r\n字");
        assert_eq!(s.working_spec.text, "A新\n字B");
        assert_eq!(s.caret, "A新\n字".len());
    }

    #[test]
    fn text_edit_session_handles_ime_preedit_selection_and_multibyte_keys() {
        let spec = TextLayerSpec {
            text: "Hello".to_owned(),
            ..TextLayerSpec::default()
        };
        let mut s = TextEditSession::new(NodeId(1), spec, false, HashMap::new());
        s.set_preedit("nihao".to_owned(), 2, 0);
        let (disp, pre_range, eff_caret) = s.display_spec_and_preedit();
        assert_eq!(disp.text, "Hellonihao");
        assert_eq!(pre_range, Some(5..10));
        assert_eq!(eff_caret, 7);

        s.insert_text("你好世界");
        assert_eq!(s.working_spec.text, "Hello你好世界");
        assert!(s.preedit.is_none());
        assert_eq!(s.caret, s.working_spec.text.len());

        let layout = layout_text_layer(&s.working_spec);
        assert!(s.handle_key(TextEditKeyAction::Left { extend: true }, &layout));
        assert_eq!(s.selected_text(), Some("界"));
        s.insert_text("!");
        assert_eq!(s.working_spec.text, "Hello你好世!");

        let layout2 = layout_text_layer(&s.working_spec);
        assert!(s.handle_key(TextEditKeyAction::Backspace, &layout2));
        assert_eq!(s.working_spec.text, "Hello你好世");
        let layout3 = layout_text_layer(&s.working_spec);
        assert!(s.handle_key(TextEditKeyAction::Home { extend: false }, &layout3));
        assert_eq!(s.caret, 0);
        assert!(s.handle_key(TextEditKeyAction::Delete, &layout3));
        assert_eq!(s.working_spec.text, "ello你好世");
        let layout4 = layout_text_layer(&s.working_spec);
        assert!(s.handle_key(TextEditKeyAction::SelectAll, &layout4));
        assert_eq!(s.selected_text(), Some("ello你好世"));
    }

    #[test]
    fn text_edit_session_handles_multiline_up_down_arrows() {
        let spec = TextLayerSpec {
            text: "ABCD\nXY".to_owned(),
            ..TextLayerSpec::default()
        };
        let mut s = TextEditSession::new(NodeId(1), spec, false, HashMap::new());
        let layout = layout_text_layer(&s.working_spec);
        assert_eq!(s.caret, 7);
        assert!(s.handle_key(TextEditKeyAction::Up { extend: false }, &layout));
        assert!(s.caret <= 4, "moved to first line at byte {}", s.caret);
        assert!(s.handle_key(TextEditKeyAction::Down { extend: false }, &layout));
        assert!(
            s.caret >= 5,
            "moved back to second line at byte {}",
            s.caret
        );
    }
}
