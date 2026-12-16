/// Generates a crisp 32x32 RGBA Pear Desktop icon programmatically.
pub fn generate_rgba_icon(size: u32) -> Vec<u8> {
    let Some(byte_len) = (size as usize)
        .checked_mul(size as usize)
        .and_then(|px| px.checked_mul(4))
    else {
        return Vec::new();
    };
    let mut rgba = vec![0u8; byte_len];
    let s = size as f32;
    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) / s;
            let ny = (y as f32 + 0.5) / s;
            let idx = ((y as usize) * (size as usize) + (x as usize)) * 4;

            // Pear silhouette: lower circle + upper narrower circle
            let dx_low = (nx - 0.50) / 0.34;
            let dy_low = (ny - 0.62) / 0.30;
            let in_low = dx_low * dx_low + dy_low * dy_low <= 1.0;

            let dx_top = (nx - 0.50) / 0.21;
            let dy_top = (ny - 0.36) / 0.22;
            let in_top = dx_top * dx_top + dy_top * dy_top <= 1.0;

            // Leaf
            let dx_leaf = (nx - 0.58) / 0.14;
            let dy_leaf = (ny - 0.14) / 0.07;
            let in_leaf = dx_leaf * dx_leaf + dy_leaf * dy_leaf <= 1.0;

            if in_low || in_top {
                // Subtle play triangle cutout inside pear
                let in_play = (0.43..=0.61).contains(&nx)
                    && (ny - 0.58).abs() <= (0.61 - nx) * 0.68;
                if in_play {
                    rgba[idx] = 20;
                    rgba[idx + 1] = 24;
                    rgba[idx + 2] = 28;
                    rgba[idx + 3] = 255;
                } else {
                    rgba[idx] = 122;
                    rgba[idx + 1] = 229;
                    rgba[idx + 2] = 130;
                    rgba[idx + 3] = 255;
                }
            } else if in_leaf {
                rgba[idx] = 62;
                rgba[idx + 1] = 184;
                rgba[idx + 2] = 92;
                rgba[idx + 3] = 255;
            }
        }
    }
    rgba
}

pub fn tao_icon() -> Option<tao::window::Icon> {
    let size = 32u32;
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
        assert!(opaque_pixels > 150);
    }
}
