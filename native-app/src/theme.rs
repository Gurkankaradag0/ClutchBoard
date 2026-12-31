//! Design tokens: the sRGB values of the OKLCH palette, radii and the Tailwind type scale.

use egui::Color32;

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const BACKGROUND: Color32 = hex(0x0b0f14);
pub const FOREGROUND: Color32 = hex(0xebeff4);
pub const CARD: Color32 = hex(0x13171f);
pub const POPOVER: Color32 = hex(0x151a21);
pub const PRIMARY: Color32 = hex(0xfc4857);
pub const PRIMARY_FOREGROUND: Color32 = hex(0xfcf7f7);
pub const SECONDARY: Color32 = hex(0x1f242d);
pub const SECONDARY_FOREGROUND: Color32 = hex(0xe4e8ed);
pub const MUTED: Color32 = hex(0x1b2027);
pub const MUTED_FOREGROUND: Color32 = hex(0x9099a5);
pub const ACCENT: Color32 = hex(0x222934);
pub const ACCENT_FOREGROUND: Color32 = hex(0xeef2f7);
pub const DESTRUCTIVE: Color32 = hex(0xe64343);
pub const BORDER: Color32 = hex(0x262c34);
pub const INPUT: Color32 = hex(0x2a313b);
pub const RING: Color32 = hex(0x91a0b1);
pub const WIN: Color32 = hex(0x3ad2b7);
pub const LOSS: Color32 = hex(0xf0555b);
pub const DRAW: Color32 = hex(0x98a6b8);
pub const GOLD: Color32 = hex(0xefc05b);
/// Party stripes, distinct from the win/loss colours.
pub const PARTY: [Color32; 5] = [hex(0xedc14d), hex(0x4dacf6), hex(0xfd8b4a), hex(0xe27cda), hex(0xacde64)];
pub const SCROLLBAR: Color32 = hex(0x373e48);
pub const SCROLLBAR_HOVER: Color32 = hex(0x505966);

/// `--radius` (6px) and its Tailwind steps.
pub const RADIUS_SM: f32 = 4.0;
pub const RADIUS: f32 = 6.0;
pub const RADIUS_LG: f32 = 8.0;
pub const RADIUS_XL: f32 = 12.0;

/// A Tailwind text size: font size and line height, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub font: f32,
    pub line: f32,
}

const fn size(font: f32, line: f32) -> Size {
    Size { font, line }
}

pub const TEXT_XS: Size = size(12.0, 16.0);
pub const TEXT_SM: Size = size(14.0, 20.0);
pub const TEXT_BASE: Size = size(16.0, 24.0);
pub const TEXT_LG: Size = size(18.0, 28.0);
pub const TEXT_XL: Size = size(20.0, 28.0);
pub const TEXT_2XL: Size = size(24.0, 32.0);
pub const TEXT_3XL: Size = size(30.0, 36.0);
pub const TEXT_4XL: Size = size(36.0, 40.0);

/// Tailwind's `color/NN` opacity, blended as the browser does (in gamma space).
pub fn alpha(color: Color32, opacity: f32) -> Color32 {
    let [r, g, b, a] = color.to_array();
    let scale = |v: u8| (f32::from(v) * opacity).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(scale(r), scale(g), scale(b), scale(a))
}

/// `top` over an opaque `bottom`.
pub fn over(bottom: Color32, top: Color32) -> Color32 {
    let keep = 1.0 - f32::from(top.a()) / 255.0;
    let mix = |b: u8, t: u8| (f32::from(t) + f32::from(b) * keep).round().min(255.0) as u8;
    Color32::from_rgb(mix(bottom.r(), top.r()), mix(bottom.g(), top.g()), mix(bottom.b(), top.b()))
}

/// Parses `RRGGBB` or `RRGGBBAA` (the alpha is ignored), with or without `#`.
pub fn parse_hex(text: &str) -> Option<Color32> {
    let digits = text.trim_start_matches('#').get(..6)?;
    u32::from_str_radix(digits, 16).ok().map(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oklch(l: f32, c: f32, h: f32) -> Color32 {
        let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
        let lms = [(l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3), (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3), (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3)];
        let row = |m: [f32; 3]| m[0] * lms[0] + m[1] * lms[1] + m[2] * lms[2];
        let gamma = |x: f32| {
            let x = x.clamp(0.0, 1.0);
            let v = if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
            (v * 255.0).round() as u8
        };
        Color32::from_rgb(gamma(row([4.076_741_7, -3.307_711_6, 0.230_969_94])), gamma(row([-1.268_438, 2.609_757_4, -0.341_319_38])), gamma(row([-0.004_196_086_3, -0.703_418_6, 1.707_614_7])))
    }

    /// Every token is the sRGB value of its OKLCH design colour (the palette's source).
    #[test]
    fn tokens_match_oklch() {
        let tokens = [
            ((0.165, 0.014, 258.0), BACKGROUND),
            ((0.95, 0.008, 250.0), FOREGROUND),
            ((0.205, 0.016, 258.0), CARD),
            ((0.215, 0.017, 258.0), POPOVER),
            ((0.665, 0.215, 21.0), PRIMARY),
            ((0.98, 0.005, 20.0), PRIMARY_FOREGROUND),
            ((0.26, 0.018, 258.0), SECONDARY),
            ((0.93, 0.008, 250.0), SECONDARY_FOREGROUND),
            ((0.24, 0.016, 258.0), MUTED),
            ((0.68, 0.02, 255.0), MUTED_FOREGROUND),
            ((0.28, 0.022, 258.0), ACCENT),
            ((0.96, 0.008, 250.0), ACCENT_FOREGROUND),
            ((0.62, 0.2, 25.0), DESTRUCTIVE),
            ((0.29, 0.018, 258.0), BORDER),
            ((0.31, 0.02, 258.0), INPUT),
            ((0.7, 0.03, 250.0), RING),
            ((0.78, 0.13, 178.0), WIN),
            ((0.66, 0.19, 22.0), LOSS),
            ((0.72, 0.03, 255.0), DRAW),
            ((0.83, 0.13, 84.0), GOLD),
            ((0.83, 0.14, 88.0), PARTY[0]),
            ((0.72, 0.14, 245.0), PARTY[1]),
            ((0.75, 0.16, 48.0), PARTY[2]),
            ((0.73, 0.17, 330.0), PARTY[3]),
            ((0.84, 0.16, 128.0), PARTY[4]),
            ((0.36, 0.02, 258.0), SCROLLBAR),
            ((0.46, 0.025, 258.0), SCROLLBAR_HOVER),
        ];
        for ((l, c, h), color) in tokens {
            assert_eq!(oklch(l, c, h), color, "oklch({l} {c} {h})");
        }
    }
}
