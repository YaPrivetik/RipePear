/// Canonical SVG source for the high-visibility RipePear vector icon.
pub const PEAR_ICON_SVG: &str = include_str!("../../assets/pear-icon.svg");

#[inline]
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn mix_rgb(c1: (f32, f32, f32), c2: (f32, f32, f32), t: f32) -> (f32, f32, f32) {
    let t = t.clamp(0.0, 1.0);
    (lerp(c1.0, c2.0, t), lerp(c1.1, c2.1, t), lerp(c1.2, c2.2, t))
}

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    lerp(b, a, h) - k * h * (1.0 - h)
}

#[inline]
fn blend(dst: (f32, f32, f32, f32), src_rgb: (f32, f32, f32), src_a: f32) -> (f32, f32, f32, f32) {
    let src_a = src_a.clamp(0.0, 1.0);
    if src_a <= 0.0 {
        return dst;
    }
    let (dr, dg, db, da) = dst;
    let out_a = src_a + da * (1.0 - src_a);
    if out_a <= 1e-6 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    let inv = 1.0 - src_a;
    let r = (src_rgb.0 * src_a + dr * da * inv) / out_a;
    let g = (src_rgb.1 * src_a + dg * da * inv) / out_a;
    let b = (src_rgb.2 * src_a + db * da * inv) / out_a;
    (r, g, b, out_a)
}

#[inline]
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - hx + r;
    let qy = (py - cy).abs() - hy + r;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[inline]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom > 0.0 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (pax - bax * h).hypot(pay - bay * h)
}

#[inline]
fn sd_pear(px: f32, py: f32) -> f32 {
    let d_top = (px - 128.0).hypot(py - 97.0) - 31.0;
    let d_bot = (px - 128.0).hypot(py - 159.0) - 57.0;
    smin(d_top, d_bot, 26.0)
}

#[inline]
fn sd_leaf(x: f32, y: f32) -> f32 {
    // Symmetric lens matching M133 57 C134 37 150 25 170 28 C168 48 152 60 133 57 Z
    let cx = 151.5;
    let cy = 42.5;
    let cos_a = 0.7871;
    let sin_a = -0.6169;
    let dx = x - cx;
    let dy = y - cy;
    let lx = dx * cos_a + dy * sin_a;
    let ly = -dx * sin_a + dy * cos_a;
    (lx.hypot(ly - 21.05) - 31.55).max(lx.hypot(ly + 21.05) - 31.55)
}

#[inline]
fn sd_triangle(px: f32, py: f32, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32)) -> f32 {
    let (x0, y0) = p0;
    let (x1, y1) = p1;
    let (x2, y2) = p2;
    let e0x = x1 - x0;
    let e0y = y1 - y0;
    let e1x = x2 - x1;
    let e1y = y2 - y1;
    let e2x = x0 - x2;
    let e2y = y0 - y2;
    let v0x = px - x0;
    let v0y = py - y0;
    let v1x = px - x1;
    let v1y = py - y1;
    let v2x = px - x2;
    let v2y = py - y2;
    let d0 = sd_segment(px, py, x0, y0, x1, y1);
    let d1 = sd_segment(px, py, x1, y1, x2, y2);
    let d2 = sd_segment(px, py, x2, y2, x0, y0);
    let s = if e0x * e2y - e0y * e2x < 0.0 {
        1.0
    } else {
        -1.0
    };
    let c0 = s * (v0x * e0y - v0y * e0x);
    let c1 = s * (v1x * e1y - v1y * e1x);
    let c2 = s * (v2x * e2y - v2y * e2x);
    let d = d0.min(d1).min(d2);
    if c0 <= 0.0 && c1 <= 0.0 && c2 <= 0.0 {
        -d
    } else {
        d
    }
}

/// Evaluates the minimalist geometric icon in 256x256 space matching `assets/pear-icon.svg`.
#[inline]
fn sample_icon(x: f32, y: f32) -> (f32, f32, f32, f32) {
    let mut col = (0.0, 0.0, 0.0, 0.0);

    // 1. Matte obsidian squircle base (no border, no gloss)
    let d_sq = sd_rounded_box(x, y, 128.0, 128.0, 116.0, 116.0, 58.0);
    if d_sq <= 0.0 {
        let ux = ((x - 12.0) / 232.0).clamp(0.0, 1.0);
        let uy = ((y - 12.0) / 232.0).clamp(0.0, 1.0);
        let diag = (ux * 0.5 + uy * 0.5).clamp(0.0, 1.0);
        let bg = mix_rgb((23.0, 27.0, 25.0), (13.0, 16.0, 15.0), diag);
        col = blend(col, bg, 1.0);
    }

    // 2. Pure geometric pear silhouette (smooth union of two circles)
    if sd_pear(x, y) <= 0.0 {
        let t = ((y - 66.0) / 150.0).clamp(0.0, 1.0);
        let pear_col = mix_rgb((216.0, 245.0, 83.0), (134.0, 217.0, 59.0), t);
        col = blend(col, pear_col, 1.0);
    }

    // 3. Minimal geometric leaf
    if sd_leaf(x, y) <= 0.0 {
        col = blend(col, (74.0, 222.0, 128.0), 1.0);
    }

    // 4. Negative-space rounded play triangle cutout
    let d_tri = sd_triangle(x, y, (114.0, 138.0), (154.0, 160.0), (114.0, 182.0)) - 6.0;
    if d_tri <= 0.0 {
        col = blend(col, (17.0, 20.0, 19.0), 1.0);
    }

    col
}

/// Generates a crisp, 4x4 supersampled RGBA RipePear icon at any square resolution.
pub fn generate_rgba_icon(size: u32) -> Vec<u8> {
    if size == 0 {
        return Vec::new();
    }
    let Some(byte_len) = (size as usize)
        .checked_mul(size as usize)
        .and_then(|px| px.checked_mul(4))
    else {
        return Vec::new();
    };
    let mut rgba = vec![0u8; byte_len];
    const SS: usize = 4;
    let inv_ss = 1.0 / (SS as f32);
    let inv_n = 1.0 / ((SS * SS) as f32);
    let scale = 256.0 / (size as f32);

    for py in 0..size {
        for px in 0..size {
            let mut ar = 0.0f32;
            let mut ag = 0.0f32;
            let mut ab = 0.0f32;
            let mut aa = 0.0f32;

            for sy in 0..SS {
                let vy = (py as f32 + (sy as f32 + 0.5) * inv_ss) * scale;
                for sx in 0..SS {
                    let vx = (px as f32 + (sx as f32 + 0.5) * inv_ss) * scale;
                    let (r, g, b, a) = sample_icon(vx, vy);
                    ar += r * a;
                    ag += g * a;
                    ab += b * a;
                    aa += a;
                }
            }

            let alpha = aa * inv_n;
            let idx = ((py as usize) * (size as usize) + (px as usize)) * 4;
            if alpha > 1e-4 {
                rgba[idx] = (ar * inv_n / alpha).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 1] = (ag * inv_n / alpha).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 2] = (ab * inv_n / alpha).round().clamp(0.0, 255.0) as u8;
                rgba[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    rgba
}

pub fn tao_icon() -> Option<tao::window::Icon> {
    let size = 64u32;
    let rgba = generate_rgba_icon(size);
    tao::window::Icon::from_rgba(rgba, size, size).ok()
}

pub fn tray_icon_image() -> Option<tray_icon::Icon> {
    let size = 32u32;
    let rgba = generate_rgba_icon(size);
    tray_icon::Icon::from_rgba(rgba, size, size).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_rgba_has_expected_dimensions_and_nonempty_pixels() {
        let rgba = generate_rgba_icon(32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        let opaque_pixels = rgba.as_chunks::<4>().0.iter().filter(|px| px[3] == 255).count();
        assert!(opaque_pixels > 600);
    }

    #[test]
    fn icon_renders_minimalist_pear_play_and_dark_squircle() {
        let size = 64u32;
        let rgba = generate_rgba_icon(size);
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * size + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        // Corner outside squircle is transparent
        assert_eq!(px(0, 0)[3], 0);
        // Outer squircle background is matte dark obsidian
        let bg = px(6, 32);
        assert_eq!(bg[3], 255);
        assert!(bg[0] < 35 && bg[1] < 40 && bg[2] < 38, "unexpected bg: {bg:?}");
        // Pear lower bulb left of play cutout is bright ripe-pear lime
        let pear = px(22, 40);
        assert_eq!(pear[3], 255);
        assert!(pear[0] > 130 && pear[1] > 200 && pear[2] < 110, "unexpected pear: {pear:?}");
        // Center of play cutout is matte dark obsidian negative space
        let play = px(32, 40);
        assert_eq!(play[3], 255);
        assert!(play[0] < 35 && play[1] < 40 && play[2] < 38, "unexpected play: {play:?}");
        // Geometric leaf is fresh green
        let leaf = px(38, 10);
        assert_eq!(leaf[3], 255);
        assert!(leaf[1] > 180 && leaf[1] > leaf[0] + 40, "unexpected leaf: {leaf:?}");
    }

    #[test]
    fn icon_handles_zero_and_small_tray_sizes() {
        assert!(generate_rgba_icon(0).is_empty());
        assert_eq!(generate_rgba_icon(16).len(), 16 * 16 * 4);
        assert_eq!(generate_rgba_icon(24).len(), 24 * 24 * 4);
        assert!(PEAR_ICON_SVG.contains("<svg") && PEAR_ICON_SVG.contains("viewBox=\"0 0 256 256\""));
    }
}
