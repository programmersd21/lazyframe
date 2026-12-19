// unixporn-tier truecolor palettes. color the signal, not the furniture.
// ninety percent of the screen stays in bg, muted, and idle border.

use ratatui::style::Color;

/// available built-in themes in `t` cycle order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeKind {
    Mocha,
    Macchiato,
    RosePine,
    TokyoNight,
    Gruvbox,
    Everforest,
    Nord,
    Kanagawa,
    Dracula,
    Vesper,
    Monochrome,
}

impl ThemeKind {
    /// all themes in `t` cycle order.
    pub const ALL: [ThemeKind; 11] = [
        ThemeKind::Mocha,
        ThemeKind::Macchiato,
        ThemeKind::RosePine,
        ThemeKind::TokyoNight,
        ThemeKind::Gruvbox,
        ThemeKind::Everforest,
        ThemeKind::Nord,
        ThemeKind::Kanagawa,
        ThemeKind::Dracula,
        ThemeKind::Vesper,
        ThemeKind::Monochrome,
    ];

    /// lowercase theme name used in config and toasts.
    pub fn as_str(self) -> &'static str {
        match self {
            ThemeKind::Mocha => "mocha",
            ThemeKind::Macchiato => "macchiato",
            ThemeKind::RosePine => "rose-pine",
            ThemeKind::TokyoNight => "tokyo-night",
            ThemeKind::Gruvbox => "gruvbox",
            ThemeKind::Everforest => "everforest",
            ThemeKind::Nord => "nord",
            ThemeKind::Kanagawa => "kanagawa",
            ThemeKind::Dracula => "dracula",
            ThemeKind::Vesper => "vesper",
            ThemeKind::Monochrome => "monochrome",
        }
    }

    /// parses a theme name from config, defaulting to catppuccin mocha.
    pub fn from_config(name: &str) -> Self {
        match name.trim() {
            "mocha" => ThemeKind::Mocha,
            "macchiato" => ThemeKind::Macchiato,
            "rose-pine" => ThemeKind::RosePine,
            "tokyo-night" | "tokyonight" => ThemeKind::TokyoNight,
            "gruvbox" => ThemeKind::Gruvbox,
            "everforest" => ThemeKind::Everforest,
            "nord" => ThemeKind::Nord,
            "kanagawa" => ThemeKind::Kanagawa,
            "dracula" => ThemeKind::Dracula,
            "vesper" => ThemeKind::Vesper,
            "monochrome" | "mono" => ThemeKind::Monochrome,
            _ => ThemeKind::Mocha,
        }
    }

    /// next theme in the cycle.
    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    /// returns the resolved truecolor palette for this theme.
    pub fn palette(self) -> Palette {
        match self {
            ThemeKind::Mocha => Palette {
                kind: self,
                bg: Color::Rgb(0x1e, 0x1e, 0x2e),
                fg: Color::Rgb(0xcd, 0xd6, 0xf4),
                muted: Color::Rgb(0x6c, 0x70, 0x86),
                border_idle: Color::Rgb(0x45, 0x47, 0x5a),
                preview_accent: Color::Rgb(0x89, 0xdc, 0xeb),
                settings_accent: Color::Rgb(0xcb, 0xa6, 0xf7),
                timeline_accent: Color::Rgb(0x89, 0xb4, 0xfa),
                selected_row: Color::Rgb(0xfa, 0xb3, 0x87),
                flag_flash: Color::Rgb(0xf9, 0xe2, 0xaf),
                ok: Color::Rgb(0xa6, 0xe3, 0xa1),
                reencode: Color::Rgb(0xfa, 0xb3, 0x87),
                error: Color::Rgb(0xf3, 0x8b, 0xa8),
                overlay_bg: Color::Rgb(0x28, 0x28, 0x3d),
                gradient: [
                    Color::Rgb(0x89, 0xdc, 0xeb),
                    Color::Rgb(0xcb, 0xa6, 0xf7),
                    Color::Rgb(0xf5, 0xc2, 0xe7),
                ],
                preview_accent_rgb: (0x89, 0xdc, 0xeb),
            },
            ThemeKind::Macchiato => Palette {
                kind: self,
                bg: Color::Rgb(0x24, 0x27, 0x3a),
                fg: Color::Rgb(0xca, 0xd3, 0xf5),
                muted: Color::Rgb(0x6e, 0x73, 0x8d),
                border_idle: Color::Rgb(0x49, 0x4d, 0x64),
                preview_accent: Color::Rgb(0x91, 0xd7, 0xe3),
                settings_accent: Color::Rgb(0xc6, 0xa0, 0xf6),
                timeline_accent: Color::Rgb(0x8a, 0xad, 0xf4),
                selected_row: Color::Rgb(0xf5, 0xa9, 0x7f),
                flag_flash: Color::Rgb(0xee, 0xd4, 0x9f),
                ok: Color::Rgb(0xa6, 0xda, 0x95),
                reencode: Color::Rgb(0xf5, 0xa9, 0x7f),
                error: Color::Rgb(0xed, 0x87, 0x96),
                overlay_bg: Color::Rgb(0x2f, 0x33, 0x4a),
                gradient: [
                    Color::Rgb(0x91, 0xd7, 0xe3),
                    Color::Rgb(0xc6, 0xa0, 0xf6),
                    Color::Rgb(0xf5, 0xbd, 0xe6),
                ],
                preview_accent_rgb: (0x91, 0xd7, 0xe3),
            },
            ThemeKind::RosePine => Palette {
                kind: self,
                bg: Color::Rgb(0x19, 0x17, 0x24),
                fg: Color::Rgb(0xe0, 0xde, 0xf4),
                muted: Color::Rgb(0x6e, 0x6a, 0x86),
                border_idle: Color::Rgb(0x40, 0x3d, 0x52),
                preview_accent: Color::Rgb(0x9c, 0xcf, 0xd8),
                settings_accent: Color::Rgb(0xc4, 0xa7, 0xe7),
                timeline_accent: Color::Rgb(0x31, 0x74, 0x8f),
                selected_row: Color::Rgb(0xeb, 0xbc, 0xba),
                flag_flash: Color::Rgb(0xf6, 0xc1, 0x77),
                ok: Color::Rgb(0x9c, 0xcf, 0xd8),
                reencode: Color::Rgb(0xf6, 0xc1, 0x77),
                error: Color::Rgb(0xeb, 0x6f, 0x92),
                overlay_bg: Color::Rgb(0x23, 0x21, 0x36),
                gradient: [
                    Color::Rgb(0x9c, 0xcf, 0xd8),
                    Color::Rgb(0xc4, 0xa7, 0xe7),
                    Color::Rgb(0xeb, 0xbc, 0xba),
                ],
                preview_accent_rgb: (0x9c, 0xcf, 0xd8),
            },
            ThemeKind::TokyoNight => Palette {
                kind: self,
                bg: Color::Rgb(0x1a, 0x1b, 0x26),
                fg: Color::Rgb(0xc0, 0xca, 0xf5),
                muted: Color::Rgb(0x56, 0x5f, 0x89),
                border_idle: Color::Rgb(0x3b, 0x42, 0x61),
                preview_accent: Color::Rgb(0x7d, 0xcf, 0xff),
                settings_accent: Color::Rgb(0xbb, 0x9a, 0xf7),
                timeline_accent: Color::Rgb(0x7a, 0xa2, 0xf7),
                selected_row: Color::Rgb(0xff, 0x9e, 0x64),
                flag_flash: Color::Rgb(0xe0, 0xaf, 0x68),
                ok: Color::Rgb(0x9e, 0xce, 0x6a),
                reencode: Color::Rgb(0xff, 0x9e, 0x64),
                error: Color::Rgb(0xf7, 0x76, 0x8e),
                overlay_bg: Color::Rgb(0x24, 0x28, 0x3b),
                gradient: [
                    Color::Rgb(0x7d, 0xcf, 0xff),
                    Color::Rgb(0x7a, 0xa2, 0xf7),
                    Color::Rgb(0xbb, 0x9a, 0xf7),
                ],
                preview_accent_rgb: (0x7d, 0xcf, 0xff),
            },
            ThemeKind::Gruvbox => Palette {
                kind: self,
                bg: Color::Rgb(0x1d, 0x20, 0x21),
                fg: Color::Rgb(0xeb, 0xdb, 0xb2),
                muted: Color::Rgb(0x7c, 0x6f, 0x64),
                border_idle: Color::Rgb(0x3c, 0x38, 0x36),
                preview_accent: Color::Rgb(0x83, 0xa5, 0x98),
                settings_accent: Color::Rgb(0xd3, 0x86, 0x9b),
                timeline_accent: Color::Rgb(0x8e, 0xc0, 0x7c),
                selected_row: Color::Rgb(0xfe, 0x80, 0x19),
                flag_flash: Color::Rgb(0xfa, 0xbd, 0x2f),
                ok: Color::Rgb(0xb8, 0xbb, 0x26),
                reencode: Color::Rgb(0xfe, 0x80, 0x19),
                error: Color::Rgb(0xfb, 0x49, 0x34),
                overlay_bg: Color::Rgb(0x28, 0x28, 0x28),
                gradient: [
                    Color::Rgb(0x8e, 0xc0, 0x7c),
                    Color::Rgb(0xfa, 0xbd, 0x2f),
                    Color::Rgb(0xfe, 0x80, 0x19),
                ],
                preview_accent_rgb: (0x83, 0xa5, 0x98),
            },
            ThemeKind::Everforest => Palette {
                kind: self,
                bg: Color::Rgb(0x27, 0x2e, 0x33),
                fg: Color::Rgb(0xd3, 0xc6, 0xaa),
                muted: Color::Rgb(0x7a, 0x84, 0x78),
                border_idle: Color::Rgb(0x41, 0x4b, 0x50),
                preview_accent: Color::Rgb(0x7f, 0xbb, 0xb3),
                settings_accent: Color::Rgb(0xd6, 0x99, 0xb6),
                timeline_accent: Color::Rgb(0xa7, 0xc0, 0x80),
                selected_row: Color::Rgb(0xe6, 0x98, 0x75),
                flag_flash: Color::Rgb(0xdb, 0xbc, 0x7f),
                ok: Color::Rgb(0xa7, 0xc0, 0x80),
                reencode: Color::Rgb(0xe6, 0x98, 0x75),
                error: Color::Rgb(0xe6, 0x7e, 0x80),
                overlay_bg: Color::Rgb(0x32, 0x3b, 0x41),
                gradient: [
                    Color::Rgb(0x7f, 0xbb, 0xb3),
                    Color::Rgb(0xa7, 0xc0, 0x80),
                    Color::Rgb(0xdb, 0xbc, 0x7f),
                ],
                preview_accent_rgb: (0x7f, 0xbb, 0xb3),
            },
            ThemeKind::Nord => Palette {
                kind: self,
                bg: Color::Rgb(0x2e, 0x34, 0x40),
                fg: Color::Rgb(0xec, 0xef, 0xf4),
                muted: Color::Rgb(0x6c, 0x7a, 0x96),
                border_idle: Color::Rgb(0x43, 0x4c, 0x5e),
                preview_accent: Color::Rgb(0x88, 0xc0, 0xd0),
                settings_accent: Color::Rgb(0xb4, 0x8e, 0xad),
                timeline_accent: Color::Rgb(0x81, 0xa1, 0xc1),
                selected_row: Color::Rgb(0xeb, 0xcb, 0x8b),
                flag_flash: Color::Rgb(0xeb, 0xcb, 0x8b),
                ok: Color::Rgb(0xa3, 0xbe, 0x8c),
                reencode: Color::Rgb(0xd0, 0x87, 0x70),
                error: Color::Rgb(0xbf, 0x61, 0x6a),
                overlay_bg: Color::Rgb(0x3b, 0x42, 0x52),
                gradient: [
                    Color::Rgb(0x8f, 0xbc, 0xbb),
                    Color::Rgb(0x88, 0xc0, 0xd0),
                    Color::Rgb(0x81, 0xa1, 0xc1),
                ],
                preview_accent_rgb: (0x88, 0xc0, 0xd0),
            },
            ThemeKind::Kanagawa => Palette {
                kind: self,
                bg: Color::Rgb(0x1f, 0x1f, 0x28),
                fg: Color::Rgb(0xdc, 0xd7, 0xba),
                muted: Color::Rgb(0x72, 0x71, 0x69),
                border_idle: Color::Rgb(0x36, 0x36, 0x46),
                preview_accent: Color::Rgb(0x7f, 0xb4, 0xca),
                settings_accent: Color::Rgb(0x95, 0x7f, 0xb8),
                timeline_accent: Color::Rgb(0x7e, 0x9c, 0xd8),
                selected_row: Color::Rgb(0xff, 0xa0, 0x66),
                flag_flash: Color::Rgb(0xe6, 0xc3, 0x84),
                ok: Color::Rgb(0x98, 0xbb, 0x6c),
                reencode: Color::Rgb(0xff, 0xa0, 0x66),
                error: Color::Rgb(0xe8, 0x24, 0x24),
                overlay_bg: Color::Rgb(0x2a, 0x2a, 0x37),
                gradient: [
                    Color::Rgb(0x7f, 0xb4, 0xca),
                    Color::Rgb(0x95, 0x7f, 0xb8),
                    Color::Rgb(0xd2, 0x7e, 0x99),
                ],
                preview_accent_rgb: (0x7f, 0xb4, 0xca),
            },
            ThemeKind::Dracula => Palette {
                kind: self,
                bg: Color::Rgb(0x28, 0x2a, 0x36),
                fg: Color::Rgb(0xf8, 0xf8, 0xf2),
                muted: Color::Rgb(0x62, 0x72, 0xa4),
                border_idle: Color::Rgb(0x44, 0x47, 0x5a),
                preview_accent: Color::Rgb(0x8b, 0xe9, 0xfd),
                settings_accent: Color::Rgb(0xbd, 0x93, 0xf9),
                timeline_accent: Color::Rgb(0xff, 0x79, 0xc6),
                selected_row: Color::Rgb(0xff, 0xb8, 0x6c),
                flag_flash: Color::Rgb(0xf1, 0xfa, 0x8c),
                ok: Color::Rgb(0x50, 0xfa, 0x7b),
                reencode: Color::Rgb(0xff, 0xb8, 0x6c),
                error: Color::Rgb(0xff, 0x55, 0x55),
                overlay_bg: Color::Rgb(0x34, 0x37, 0x46),
                gradient: [
                    Color::Rgb(0x8b, 0xe9, 0xfd),
                    Color::Rgb(0xbd, 0x93, 0xf9),
                    Color::Rgb(0xff, 0x79, 0xc6),
                ],
                preview_accent_rgb: (0x8b, 0xe9, 0xfd),
            },
            ThemeKind::Vesper => Palette {
                kind: self,
                bg: Color::Rgb(0x10, 0x10, 0x10),
                fg: Color::Rgb(0xff, 0xff, 0xff),
                muted: Color::Rgb(0x7e, 0x7e, 0x7e),
                border_idle: Color::Rgb(0x28, 0x28, 0x28),
                preview_accent: Color::Rgb(0x99, 0xff, 0xe4),
                settings_accent: Color::Rgb(0xff, 0xc7, 0x77),
                timeline_accent: Color::Rgb(0xa0, 0xa8, 0xcd),
                selected_row: Color::Rgb(0xff, 0xc7, 0x77),
                flag_flash: Color::Rgb(0xff, 0xe5, 0x99),
                ok: Color::Rgb(0x99, 0xff, 0xe4),
                reencode: Color::Rgb(0xff, 0xc7, 0x77),
                error: Color::Rgb(0xff, 0x80, 0x80),
                overlay_bg: Color::Rgb(0x1c, 0x1c, 0x1c),
                gradient: [
                    Color::Rgb(0x99, 0xff, 0xe4),
                    Color::Rgb(0xff, 0xc7, 0x77),
                    Color::Rgb(0xff, 0x9e, 0x64),
                ],
                preview_accent_rgb: (0x99, 0xff, 0xe4),
            },
            ThemeKind::Monochrome => Palette {
                kind: self,
                bg: Color::Rgb(0x0a, 0x0a, 0x0a),
                fg: Color::Rgb(0xe5, 0xe5, 0xe5),
                muted: Color::Rgb(0x73, 0x73, 0x73),
                border_idle: Color::Rgb(0x26, 0x26, 0x26),
                preview_accent: Color::Rgb(0xff, 0xff, 0xff),
                settings_accent: Color::Rgb(0xd4, 0xd4, 0xd4),
                timeline_accent: Color::Rgb(0xa3, 0xa3, 0xa3),
                selected_row: Color::Rgb(0xff, 0xff, 0xff),
                flag_flash: Color::Rgb(0xff, 0xff, 0xff),
                ok: Color::Rgb(0xe5, 0xe5, 0xe5),
                reencode: Color::Rgb(0xa3, 0xa3, 0xa3),
                error: Color::Rgb(0xd4, 0xd4, 0xd4),
                overlay_bg: Color::Rgb(0x17, 0x17, 0x17),
                gradient: [
                    Color::Rgb(0x73, 0x73, 0x73),
                    Color::Rgb(0xa3, 0xa3, 0xa3),
                    Color::Rgb(0xff, 0xff, 0xff),
                ],
                preview_accent_rgb: (0xff, 0xff, 0xff),
            },
        }
    }
}

/// concrete colors used by the renderer.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub kind: ThemeKind,
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub border_idle: Color,
    pub preview_accent: Color,
    pub settings_accent: Color,
    pub timeline_accent: Color,
    pub selected_row: Color,
    pub flag_flash: Color,
    pub ok: Color,
    pub reencode: Color,
    pub error: Color,
    pub overlay_bg: Color,
    pub gradient: [Color; 3],
    pub preview_accent_rgb: (u8, u8, u8),
}

/// sets the terminal window's default background color via osc 11 so padding around the cell grid matches the theme.
pub fn set_terminal_bg(color: Color) {
    use std::io::Write;
    if let Color::Rgb(r, g, b) = color {
        let mut out = std::io::stdout();
        let _ = write!(out, "\x1b]11;#{r:02x}{g:02x}{b:02x}\x07");
        let _ = out.flush();
    }
}

/// resets the terminal window's default background color via osc 111.
pub fn reset_terminal_bg() {
    use std::io::Write;
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]111\x07");
    let _ = out.flush();
}
