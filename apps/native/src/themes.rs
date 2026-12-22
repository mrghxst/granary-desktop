//! Color themes for Granary: Midnight cinema (default), True black (OLED), the four Catppuccin flavours,
//! Rosé Pine, Tokyo Night, Nord, Dracula and Gruvbox. Every palette defines only colors — layout, typography,
//! radii and spacing stay identical across themes.
#![allow(clippy::unusual_byte_groupings)]
use slint::Color;

/// Valid theme setting IDs, in the order shown in Settings.
pub const IDS: &[&str] = &[
    "midnight-cinema",
    "true-black",
    "catppuccin-latte",
    "catppuccin-frappe",
    "catppuccin-macchiato",
    "catppuccin-mocha",
    "rose-pine",
    "tokyo-night",
    "nord",
    "dracula",
    "gruvbox",
];

/// `(setting value, settings.slint word key)` pairs for the Settings picker.
pub const CHOICES: &[(&str, &str)] = &[
    ("midnight-cinema", "themeDefault"),
    ("true-black", "themeBlack"),
    ("catppuccin-latte", "themeCatppuccinLatte"),
    ("catppuccin-frappe", "themeCatppuccinFrappe"),
    ("catppuccin-macchiato", "themeCatppuccinMacchiato"),
    ("catppuccin-mocha", "themeCatppuccinMocha"),
    ("rose-pine", "themeRosePine"),
    ("tokyo-night", "themeTokyoNight"),
    ("nord", "themeNord"),
    ("dracula", "themeDracula"),
    ("gruvbox", "themeGruvbox"),
];

#[derive(Clone, Copy)]
struct Palette {
    light: bool,
    background: u32,
    foreground: u32,
    card: u32,
    popover: u32,
    player_caption: u32,
    player_track: u32,
    primary: u32,
    primary_foreground: u32,
    secondary: u32,
    muted: u32,
    muted_foreground: u32,
    subtle_foreground: u32,
    border: u32,
    border_subtle: u32,
    border_strong: u32,
    ring: u32,
    destructive: u32,
    sidebar: u32,
    surface: u32,
    surface_hover: u32,
    surface_raised: u32,
    wordmark: u32,
    favorite: u32,
    rating: u32,
    success: u32,
    waiting: u32,
    refused: u32,
    error_text: u32,
}

const MIDNIGHT_CINEMA: Palette = Palette {
    light: false,
    background: 0x141417_ff,
    foreground: 0xededf0_ff,
    card: 0x1c1c20_ff,
    popover: 0x1a1a1f_ff,
    player_caption: 0xb9b9c2_ff,
    player_track: 0x16161a_c9,
    primary: 0xededf0_ff,
    primary_foreground: 0x141417_ff,
    secondary: 0x232328_ff,
    muted: 0x232328_ff,
    muted_foreground: 0xa4a4ae_ff,
    subtle_foreground: 0x9696a2_ff,
    border: 0x3a3a44_ff,
    border_subtle: 0x222229_ff,
    border_strong: 0x5b5b68_ff,
    ring: 0xededf0_ff,
    destructive: 0xcd323a_ff,
    sidebar: 0x0f0f12_ff,
    surface: 0x1c1c20_ff,
    surface_hover: 0x26262d_ff,
    surface_raised: 0x2e2e36_ff,
    wordmark: 0x91919d_ff,
    favorite: 0xf43f5e_ff,
    rating: 0xfcd34d_ff,
    success: 0x34d399_ff,
    waiting: 0xfbbf24_ff,
    refused: 0xf87171_ff,
    error_text: 0xfca5a5_ff,
};

const TRUE_BLACK: Palette = Palette {
    background: 0x000000_ff,
    card: 0x111114_ff,
    popover: 0x0e0e11_ff,
    primary_foreground: 0x000000_ff,
    secondary: 0x19191e_ff,
    muted: 0x19191e_ff,
    border: 0x34343d_ff,
    border_subtle: 0x191920_ff,
    border_strong: 0x51515d_ff,
    sidebar: 0x000000_ff,
    surface: 0x111114_ff,
    surface_hover: 0x202027_ff,
    surface_raised: 0x292932_ff,
    ..MIDNIGHT_CINEMA
};

const CATPPUCCIN_LATTE: Palette = Palette {
    light: true,
    background: 0xeff1f5_ff,
    foreground: 0x404258_ff,
    card: 0xe6e9ef_ff,
    popover: 0xe6e9ef_ff,
    player_caption: 0xb9b9c2_ff,
    player_track: 0x1e1e2e_c9,
    primary: 0x8839ef_ff,
    primary_foreground: 0xeff1f5_ff,
    secondary: 0xccd0da_ff,
    muted: 0xccd0da_ff,
    muted_foreground: 0x4b4e62_ff,
    subtle_foreground: 0x555869_ff,
    border: 0xbcc0cc_ff,
    border_subtle: 0xccd0da_ff,
    border_strong: 0x9ca0b0_ff,
    ring: 0x8839ef_ff,
    destructive: 0xd20f39_ff,
    sidebar: 0xdce0e8_ff,
    surface: 0xe6e9ef_ff,
    surface_hover: 0xbcc0cc_ff,
    surface_raised: 0xacb0be_ff,
    wordmark: 0x5f6275_ff,
    favorite: 0xe64553_ff,
    rating: 0xdf8e1d_ff,
    success: 0x307820_ff,
    waiting: 0xb24608_ff,
    refused: 0xd00f38_ff,
    error_text: 0xd00f38_ff,
};

const CATPPUCCIN_FRAPPE: Palette = Palette {
    light: false,
    background: 0x303446_ff,
    foreground: 0xe2e8fa_ff,
    card: 0x292c3c_ff,
    popover: 0x292c3c_ff,
    player_caption: 0xb5bfe2_ff,
    player_track: 0x232634_c9,
    primary: 0xca9ee6_ff,
    primary_foreground: 0x232634_ff,
    secondary: 0x414559_ff,
    muted: 0x414559_ff,
    muted_foreground: 0xc5cde8_ff,
    subtle_foreground: 0xaab2d1_ff,
    border: 0x51576d_ff,
    border_subtle: 0x414559_ff,
    border_strong: 0x737994_ff,
    ring: 0xca9ee6_ff,
    destructive: 0xe78284_ff,
    sidebar: 0x232634_ff,
    surface: 0x292c3c_ff,
    surface_hover: 0x51576d_ff,
    surface_raised: 0x626880_ff,
    wordmark: 0xa5adce_ff,
    favorite: 0xea999c_ff,
    rating: 0xe5c890_ff,
    success: 0xa6d189_ff,
    waiting: 0xef9f76_ff,
    refused: 0xe78284_ff,
    error_text: 0xf2a6a8_ff,
};

const CATPPUCCIN_MACCHIATO: Palette = Palette {
    light: false,
    background: 0x24273a_ff,
    foreground: 0xd4dbf7_ff,
    card: 0x1e2030_ff,
    popover: 0x1e2030_ff,
    player_caption: 0xb8c0e0_ff,
    player_track: 0x181926_c9,
    primary: 0xc6a0f6_ff,
    primary_foreground: 0x181926_ff,
    secondary: 0x363a4f_ff,
    muted: 0x363a4f_ff,
    muted_foreground: 0xb8c0e0_ff,
    subtle_foreground: 0xa5adcb_ff,
    border: 0x494d64_ff,
    border_subtle: 0x363a4f_ff,
    border_strong: 0x6e738d_ff,
    ring: 0xc6a0f6_ff,
    destructive: 0xed8796_ff,
    sidebar: 0x181926_ff,
    surface: 0x1e2030_ff,
    surface_hover: 0x494d64_ff,
    surface_raised: 0x5b6078_ff,
    wordmark: 0xa5adcb_ff,
    favorite: 0xee99a0_ff,
    rating: 0xeed49f_ff,
    success: 0xa6da95_ff,
    waiting: 0xf5a97f_ff,
    refused: 0xed8796_ff,
    error_text: 0xf5a8b3_ff,
};

const CATPPUCCIN_MOCHA: Palette = Palette {
    light: false,
    background: 0x1e1e2e_ff,
    foreground: 0xcdd6f4_ff,
    card: 0x181825_ff,
    popover: 0x181825_ff,
    player_caption: 0xbac2de_ff,
    player_track: 0x11111b_c9,
    primary: 0xcba6f7_ff,
    primary_foreground: 0x11111b_ff,
    secondary: 0x313244_ff,
    muted: 0x313244_ff,
    muted_foreground: 0xbac2de_ff,
    subtle_foreground: 0xa6adc8_ff,
    border: 0x45475a_ff,
    border_subtle: 0x313244_ff,
    border_strong: 0x6c7086_ff,
    ring: 0xcba6f7_ff,
    destructive: 0xf38ba8_ff,
    sidebar: 0x11111b_ff,
    surface: 0x181825_ff,
    surface_hover: 0x45475a_ff,
    surface_raised: 0x585b70_ff,
    wordmark: 0xa6adc8_ff,
    favorite: 0xf38ba8_ff,
    rating: 0xf9e2af_ff,
    success: 0xa6e3a1_ff,
    waiting: 0xfab387_ff,
    refused: 0xf38ba8_ff,
    error_text: 0xf7b2c5_ff,
};

const ROSE_PINE: Palette = Palette {
    light: false,
    background: 0x191724_ff,
    foreground: 0xe0def4_ff,
    card: 0x1f1d2e_ff,
    popover: 0x26233a_ff,
    player_caption: 0xc4c0dc_ff,
    player_track: 0x14121d_c9,
    primary: 0xebbcba_ff,
    primary_foreground: 0x191724_ff,
    secondary: 0x26233a_ff,
    muted: 0x26233a_ff,
    muted_foreground: 0x9692ae_ff,
    subtle_foreground: 0x908caa_ff,
    border: 0x403d52_ff,
    border_subtle: 0x26233a_ff,
    border_strong: 0x524f67_ff,
    ring: 0xc4a7e7_ff,
    destructive: 0xeb6f92_ff,
    sidebar: 0x14121d_ff,
    surface: 0x1f1d2e_ff,
    surface_hover: 0x2e2b44_ff,
    surface_raised: 0x403d52_ff,
    wordmark: 0x908caa_ff,
    favorite: 0xeb6f92_ff,
    rating: 0xf6c177_ff,
    success: 0x9ccfd8_ff,
    waiting: 0xf6c177_ff,
    refused: 0xeb6f92_ff,
    error_text: 0xf29db5_ff,
};

const TOKYO_NIGHT: Palette = Palette {
    light: false,
    background: 0x1a1b26_ff,
    foreground: 0xc0caf5_ff,
    card: 0x1f2335_ff,
    popover: 0x1f2335_ff,
    player_caption: 0xa9b1d6_ff,
    player_track: 0x16161e_c9,
    primary: 0x7aa2f7_ff,
    primary_foreground: 0x16161e_ff,
    secondary: 0x292e42_ff,
    muted: 0x292e42_ff,
    muted_foreground: 0xa9b1d6_ff,
    subtle_foreground: 0x8b94bb_ff,
    border: 0x3b4261_ff,
    border_subtle: 0x292e42_ff,
    border_strong: 0x545c7e_ff,
    ring: 0x7aa2f7_ff,
    destructive: 0xf7768e_ff,
    sidebar: 0x16161e_ff,
    surface: 0x1f2335_ff,
    surface_hover: 0x323850_ff,
    surface_raised: 0x414868_ff,
    wordmark: 0x7882b0_ff,
    favorite: 0xf7768e_ff,
    rating: 0xe0af68_ff,
    success: 0x9ece6a_ff,
    waiting: 0xe0af68_ff,
    refused: 0xf7768e_ff,
    error_text: 0xff9e64_ff,
};

const NORD: Palette = Palette {
    light: false,
    background: 0x2e3440_ff,
    foreground: 0xeceff4_ff,
    card: 0x3b4252_ff,
    popover: 0x3b4252_ff,
    player_caption: 0xd8dee9_ff,
    player_track: 0x242933_c9,
    primary: 0x88c0d0_ff,
    primary_foreground: 0x2e3440_ff,
    secondary: 0x434c5e_ff,
    muted: 0x434c5e_ff,
    muted_foreground: 0xd8dee9_ff,
    subtle_foreground: 0xb4bccc_ff,
    border: 0x4c566a_ff,
    border_subtle: 0x3b4252_ff,
    border_strong: 0x616e88_ff,
    ring: 0x88c0d0_ff,
    destructive: 0xbf616a_ff,
    sidebar: 0x242933_ff,
    surface: 0x3b4252_ff,
    surface_hover: 0x4c566a_ff,
    surface_raised: 0x586379_ff,
    wordmark: 0xaeb7c8_ff,
    favorite: 0xbf616a_ff,
    rating: 0xebcb8b_ff,
    success: 0xa3be8c_ff,
    waiting: 0xebcb8b_ff,
    refused: 0xd89fa4_ff,
    error_text: 0xdd9da4_ff,
};

const DRACULA: Palette = Palette {
    light: false,
    background: 0x282a36_ff,
    foreground: 0xf8f8f2_ff,
    card: 0x303341_ff,
    popover: 0x2e303e_ff,
    player_caption: 0xd6d8e5_ff,
    player_track: 0x21222c_c9,
    primary: 0xbd93f9_ff,
    primary_foreground: 0x21222c_ff,
    secondary: 0x3b3e4f_ff,
    muted: 0x3b3e4f_ff,
    muted_foreground: 0xc5c8d9_ff,
    subtle_foreground: 0xa2a9c8_ff,
    border: 0x44475a_ff,
    border_subtle: 0x363847_ff,
    border_strong: 0x6272a4_ff,
    ring: 0xbd93f9_ff,
    destructive: 0xff5555_ff,
    sidebar: 0x21222c_ff,
    surface: 0x303341_ff,
    surface_hover: 0x44475a_ff,
    surface_raised: 0x52566d_ff,
    wordmark: 0x9ca3c4_ff,
    favorite: 0xff79c6_ff,
    rating: 0xf1fa8c_ff,
    success: 0x50fa7b_ff,
    waiting: 0xffb86c_ff,
    refused: 0xff6b6b_ff,
    error_text: 0xff8080_ff,
};

const GRUVBOX: Palette = Palette {
    light: false,
    background: 0x282828_ff,
    foreground: 0xebdbb2_ff,
    card: 0x32302f_ff,
    popover: 0x32302f_ff,
    player_caption: 0xd5c4a1_ff,
    player_track: 0x1d2021_c9,
    primary: 0xfabd2f_ff,
    primary_foreground: 0x1d2021_ff,
    secondary: 0x3c3836_ff,
    muted: 0x3c3836_ff,
    muted_foreground: 0xd5c4a1_ff,
    subtle_foreground: 0xaea08d_ff,
    border: 0x504945_ff,
    border_subtle: 0x3c3836_ff,
    border_strong: 0x665c54_ff,
    ring: 0xfabd2f_ff,
    destructive: 0xfb4934_ff,
    sidebar: 0x1d2021_ff,
    surface: 0x32302f_ff,
    surface_hover: 0x504945_ff,
    surface_raised: 0x665c54_ff,
    wordmark: 0xa89984_ff,
    favorite: 0xfb4934_ff,
    rating: 0xfabd2f_ff,
    success: 0xb8bb26_ff,
    waiting: 0xfe8019_ff,
    refused: 0xfc6857_ff,
    error_text: 0xfb8a7a_ff,
};

fn rgba(v: u32) -> Color {
    Color::from_argb_u8(
        (v & 0xff) as u8,
        ((v >> 24) & 0xff) as u8,
        ((v >> 16) & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
    )
}

/// WCAG contrast ratio of two opaque colours.
fn contrast(a: u32, b: u32) -> f32 {
    let luminance = |v: u32| {
        let part = |shift: u32| {
            let c = ((v >> shift) & 0xff) as f32 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * part(24) + 0.7152 * part(16) + 0.0722 * part(8)
    };
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// Text on `background`: white or near-black, whichever reads better.
fn text_on(background: u32) -> u32 {
    let (white, ink) = (0xffffff_ff, 0x0e0e11_ff);
    if contrast(white, background) >= contrast(ink, background) {
        white
    } else {
        ink
    }
}

fn palette(id: &str) -> Palette {
    match id {
        "true-black" => TRUE_BLACK,
        "catppuccin-latte" => CATPPUCCIN_LATTE,
        "catppuccin-frappe" => CATPPUCCIN_FRAPPE,
        "catppuccin-macchiato" => CATPPUCCIN_MACCHIATO,
        "catppuccin-mocha" => CATPPUCCIN_MOCHA,
        "rose-pine" => ROSE_PINE,
        "tokyo-night" => TOKYO_NIGHT,
        "nord" => NORD,
        "dracula" => DRACULA,
        "gruvbox" => GRUVBOX,
        _ => MIDNIGHT_CINEMA,
    }
}

/// Apply theme `id` to a Slint `Theme` global.
pub fn apply(t: &crate::Theme<'_>, id: &str) {
    let p = palette(id);
    t.set_theme_id(id.into());
    t.set_light(p.light);
    t.set_base_background(rgba(p.background));
    t.set_base_foreground(rgba(p.foreground));
    t.set_base_card(rgba(p.card));
    t.set_base_popover(rgba(p.popover));
    t.set_base_player_caption(rgba(p.player_caption));
    t.set_base_player_track(rgba(p.player_track));
    t.set_base_primary(rgba(p.primary));
    t.set_base_primary_foreground(rgba(p.primary_foreground));
    t.set_base_secondary(rgba(p.secondary));
    t.set_base_muted(rgba(p.muted));
    t.set_base_muted_foreground(rgba(p.muted_foreground));
    t.set_base_subtle_foreground(rgba(p.subtle_foreground));
    t.set_base_border(rgba(p.border));
    t.set_base_border_subtle(rgba(p.border_subtle));
    t.set_base_border_strong(rgba(p.border_strong));
    t.set_base_ring(rgba(p.ring));
    t.set_base_destructive(rgba(p.destructive));
    t.set_base_destructive_foreground(rgba(text_on(p.destructive)));
    t.set_base_sidebar(rgba(p.sidebar));
    t.set_base_surface(rgba(p.surface));
    t.set_base_surface_hover(rgba(p.surface_hover));
    t.set_base_surface_raised(rgba(p.surface_raised));
    t.set_base_wordmark(rgba(p.wordmark));
    t.set_base_favorite(rgba(p.favorite));
    t.set_base_rating(rgba(p.rating));
    t.set_base_success(rgba(p.success));
    t.set_base_waiting(rgba(p.waiting));
    t.set_base_refused(rgba(p.refused));
    t.set_base_error_text(rgba(p.error_text));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_readable_in_every_theme() {
        for id in IDS {
            let p = palette(id);
            for (what, text, on) in [
                ("destructive", text_on(p.destructive), p.destructive),
                ("primary", p.primary_foreground, p.primary),
                ("text", p.foreground, p.background),
                ("muted text", p.muted_foreground, p.background),
                ("muted text on a card", p.muted_foreground, p.card),
                ("player caption", p.player_caption, 0x1a1a1f_ff),
                ("text on a raised surface", p.foreground, p.surface_raised),
                ("muted text on a control", p.muted_foreground, p.secondary),
                ("muted text on a hovered row", p.muted_foreground, p.surface_hover),
                ("subtle text", p.subtle_foreground, p.background),
                ("subtle text on a card", p.subtle_foreground, p.card),
                ("subtle text on a control", p.subtle_foreground, p.secondary),
                ("subtle text in the sidebar", p.subtle_foreground, p.sidebar),
                ("wordmark", p.wordmark, p.sidebar),
                ("success", p.success, p.card),
                ("waiting", p.waiting, p.card),
                ("refused", p.refused, p.card),
                ("error", p.error_text, p.card),
            ] {
                let ratio = contrast(text, on);
                assert!(ratio >= 4.5, "{id}: {what} has a contrast of {ratio:.2}");
            }
        }
    }

    #[test]
    fn ids_and_choices_stay_in_sync() {
        let choice_ids: Vec<&str> = CHOICES.iter().map(|(id, _)| *id).collect();
        assert_eq!(choice_ids, IDS);
        assert!(palette("catppuccin-latte").light);
        assert!(!palette("catppuccin-mocha").light);
        assert_ne!(palette("nord").background, palette("dracula").background);
        assert_ne!(palette("rose-pine").background, palette("tokyo-night").background);
        assert_ne!(palette("gruvbox").background, palette("midnight-cinema").background);
    }
}
