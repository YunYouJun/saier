use crate::keymap::KeyCodeName;

/// Maximum logical height (at 96 DPI) for modal dialogs and floating popovers,
/// keeping dialogs comfortable across 768p screens and 125%–250% Windows scaling.
pub const MODAL_MAX_HEIGHT_96DPI: f32 = 680.0;

/// Platform convention for primary vs. secondary/cancel dialog action placement.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DialogButtonOrder {
    /// Apple HIG convention: primary action on the far right, cancel to its left.
    PrimaryRight,
    /// Windows / Linux convention: primary action on the left, cancel on the far right.
    PrimaryLeft,
}

impl DialogButtonOrder {
    /// Resolves the platform dialog button order for `is_macos`.
    #[must_use]
    pub const fn for_os(is_macos: bool) -> Self {
        if is_macos {
            Self::PrimaryRight
        } else {
            Self::PrimaryLeft
        }
    }

    /// Returns the active dialog button order for the current compilation target.
    #[must_use]
    pub const fn current() -> Self {
        Self::for_os(cfg!(target_os = "macos"))
    }

    /// Returns `true` when the primary confirmation button belongs on the right side.
    #[must_use]
    pub const fn primary_on_right(self) -> bool {
        matches!(self, Self::PrimaryRight)
    }
}

/// Platform convention for top-level application menu bar integration.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PlatformMenuStyle {
    /// macOS global `NSApp.mainMenu` system menu bar.
    NativeSystemMenuBar,
    /// Windows / Linux in-window menu bar with `Alt` mnemonic key access.
    InWindowMenuBarWithAltMnemonics,
}

impl PlatformMenuStyle {
    #[must_use]
    pub const fn for_os(is_macos: bool) -> Self {
        if is_macos {
            Self::NativeSystemMenuBar
        } else {
            Self::InWindowMenuBarWithAltMnemonics
        }
    }

    #[must_use]
    pub const fn current() -> Self {
        Self::for_os(cfg!(target_os = "macos"))
    }
}

/// Top-level menu mnemonics (`Alt+<Key>`) used by the Windows / Linux in-window menu bar.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum TopMenuMnemonic {
    File,
    Edit,
    Image,
    Layer,
    Select,
    Filter,
    View,
    Window,
    Help,
}

impl TopMenuMnemonic {
    /// All top-level menus in left-to-right order.
    pub const ALL: [Self; 9] = [
        Self::File,
        Self::Edit,
        Self::Image,
        Self::Layer,
        Self::Select,
        Self::Filter,
        Self::View,
        Self::Window,
        Self::Help,
    ];

    /// Single ASCII mnemonic letter shown in `Alt` KeyTips (`F/E/I/L/S/R/V/W/H`).
    #[must_use]
    pub const fn key_char(self) -> char {
        match self {
            Self::File => 'F',
            Self::Edit => 'E',
            Self::Image => 'I',
            Self::Layer => 'L',
            Self::Select => 'S',
            Self::Filter => 'R',
            Self::View => 'V',
            Self::Window => 'W',
            Self::Help => 'H',
        }
    }

    /// Maps an alphabetic [`KeyCodeName`] pressed with `Alt` to the matching top-level menu.
    #[must_use]
    pub const fn from_key_code(code: KeyCodeName) -> Option<Self> {
        match code {
            KeyCodeName::F => Some(Self::File),
            KeyCodeName::E => Some(Self::Edit),
            KeyCodeName::I => Some(Self::Image),
            KeyCodeName::L => Some(Self::Layer),
            KeyCodeName::S => Some(Self::Select),
            KeyCodeName::R => Some(Self::Filter),
            KeyCodeName::V => Some(Self::View),
            KeyCodeName::W => Some(Self::Window),
            KeyCodeName::H => Some(Self::Help),
            _ => None,
        }
    }
}

/// Clamps a modal or popover scroll-body height so total dialog height stays within
/// [`MODAL_MAX_HEIGHT_96DPI`] and never clips on 768p or high-DPI Windows/macOS viewports.
#[must_use]
pub fn clamp_modal_height(screen_height: f32, margin: f32, min_h: f32, max_h: f32) -> f32 {
    let available = (screen_height - margin).max(120.0);
    let capped_max = max_h.min(MODAL_MAX_HEIGHT_96DPI);
    let floor = min_h.min(available);
    available.min(capped_max).max(floor)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use crate::keymap::KeyCodeName;

    use super::{
        clamp_modal_height, DialogButtonOrder, PlatformMenuStyle, TopMenuMnemonic,
        MODAL_MAX_HEIGHT_96DPI,
    };

    #[test]
    fn platform_button_order_and_menu_style_match_os_conventions() {
        assert_eq!(
            DialogButtonOrder::for_os(true),
            DialogButtonOrder::PrimaryRight
        );
        assert!(DialogButtonOrder::for_os(true).primary_on_right());
        assert_eq!(
            DialogButtonOrder::for_os(false),
            DialogButtonOrder::PrimaryLeft
        );
        assert!(!DialogButtonOrder::for_os(false).primary_on_right());

        assert_eq!(
            PlatformMenuStyle::for_os(true),
            PlatformMenuStyle::NativeSystemMenuBar
        );
        assert_eq!(
            PlatformMenuStyle::for_os(false),
            PlatformMenuStyle::InWindowMenuBarWithAltMnemonics
        );
    }

    #[test]
    fn top_menu_mnemonics_are_unique_and_roundtrip_key_codes() {
        let mut seen = HashSet::new();
        for mnemonic in TopMenuMnemonic::ALL {
            assert!(seen.insert(mnemonic.key_char()));
        }
        assert_eq!(seen.len(), 9);
        assert_eq!(
            TopMenuMnemonic::from_key_code(KeyCodeName::F),
            Some(TopMenuMnemonic::File)
        );
        assert_eq!(
            TopMenuMnemonic::from_key_code(KeyCodeName::R),
            Some(TopMenuMnemonic::Filter)
        );
        assert_eq!(TopMenuMnemonic::from_key_code(KeyCodeName::Z), None);
    }

    #[test]
    fn clamp_modal_height_respects_96dpi_cap_and_high_dpi_viewports() {
        // 1080p @ 96 DPI: caps at requested max_h <= MODAL_MAX_HEIGHT_96DPI
        assert_eq!(clamp_modal_height(1080.0, 120.0, 220.0, 560.0), 560.0);
        // Even if a caller requests > 680px, it is capped by MODAL_MAX_HEIGHT_96DPI
        assert_eq!(
            clamp_modal_height(1440.0, 80.0, 240.0, 900.0),
            MODAL_MAX_HEIGHT_96DPI
        );
        // 1080p @ 150% DPI (720 logical px) or 768p @ 96 DPI: stays inside screen - margin
        assert_eq!(clamp_modal_height(720.0, 120.0, 220.0, 620.0), 600.0);
        // 1080p @ 200% DPI (540 logical px): fits without overflowing
        assert_eq!(clamp_modal_height(540.0, 120.0, 220.0, 560.0), 420.0);
        // 1080p @ 250% DPI (432 logical px): still bounded by available height
        assert_eq!(clamp_modal_height(432.0, 120.0, 220.0, 560.0), 312.0);
        // Ultra-compact window (< min_h + margin): shrinks below min_h cleanly to avoid clipping
        assert_eq!(clamp_modal_height(280.0, 120.0, 220.0, 560.0), 160.0);
    }
}
