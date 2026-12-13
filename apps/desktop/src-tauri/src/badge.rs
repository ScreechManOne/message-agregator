//! Draws the unread counter shown on the taskbar button (Windows overlay icon).

use std::collections::BTreeMap;

/// Side of the square badge in pixels.
pub const SIZE: u32 = 32;

const ACCENT: [u8; 4] = [0x44, 0xBB, 0xA4, 0xFF];
const INK: [u8; 4] = [0x39, 0x3E, 0x41, 0xFF];
const CLEAR: [u8; 4] = [0, 0, 0, 0];

/// 3x5 glyphs, one string of 15 cells per glyph.
fn glyphs() -> BTreeMap<char, &'static str> {
    BTreeMap::from([
        ('0', "111101101101111"),
        ('1', "010110010010111"),
        ('2', "111001111100111"),
        ('3', "111001111001111"),
        ('4', "101101111001001"),
        ('5', "111100111001111"),
        ('6', "111100111101111"),
        ('7', "111001001001001"),
        ('8', "111101111101111"),
        ('9', "111101111001111"),
        ('+', "000010111010000"),
    ])
}

/// Text on the badge: the number, or `99+` from 100 on.
pub fn label(count: u32) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}

/// Renders the badge as RGBA pixels (`SIZE` x `SIZE`). Returns `None` for zero unread.
pub fn render(count: u32) -> Option<Vec<u8>> {
    if count == 0 {
        return None;
    }
    let text = label(count);
    let glyphs = glyphs();
    let scale: u32 = if text.len() > 2 { 2 } else { 3 };
    let gap = scale;
    let width = text.len() as u32 * 3 * scale + (text.len() as u32 - 1) * gap;
    let height = 5 * scale;
    let (x0, y0) = ((SIZE - width) / 2, (SIZE - height) / 2);

    let mut px = vec![0u8; (SIZE * SIZE * 4) as usize];
    let mut put = |x: u32, y: u32, color: [u8; 4]| {
        let i = ((y * SIZE + x) * 4) as usize;
        px[i..i + 4].copy_from_slice(&color);
    };
    let r = SIZE as f32 / 2.0;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
            put(
                x,
                y,
                if dx * dx + dy * dy <= r * r {
                    ACCENT
                } else {
                    CLEAR
                },
            );
        }
    }
    for (n, ch) in text.chars().enumerate() {
        let Some(cells) = glyphs.get(&ch) else {
            continue;
        };
        let gx = x0 + n as u32 * (3 * scale + gap);
        for (i, cell) in cells.bytes().enumerate() {
            if cell != b'1' {
                continue;
            }
            let (cx, cy) = (i as u32 % 3, i as u32 / 3);
            for sy in 0..scale {
                for sx in 0..scale {
                    put(gx + cx * scale + sx, y0 + cy * scale + sy, INK);
                }
            }
        }
    }
    Some(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_has_no_badge() {
        assert!(render(0).is_none());
    }

    #[test]
    fn labels_are_capped() {
        assert_eq!(label(7), "7");
        assert_eq!(label(99), "99");
        assert_eq!(label(100), "99+");
    }

    #[test]
    fn badge_uses_only_palette_colors_and_clear_corners() {
        for count in [1, 42, 250] {
            let px = render(count).expect("badge");
            assert_eq!(px.len(), (SIZE * SIZE * 4) as usize);
            assert_eq!(&px[0..4], &CLEAR, "corner must be transparent");
            let mut has_ink = false;
            for chunk in px.chunks_exact(4) {
                let c = [chunk[0], chunk[1], chunk[2], chunk[3]];
                assert!(c == ACCENT || c == INK || c == CLEAR);
                has_ink |= c == INK;
            }
            assert!(has_ink, "digits must be drawn");
        }
    }
}
