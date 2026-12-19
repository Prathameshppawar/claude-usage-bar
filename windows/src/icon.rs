//! The tray icon: two tiny bars (S on top, W below) with the even-pace mark, drawn as RGBA pixels.

use crate::present::Level;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconRow {
    /// Filled part of the bar, 0..1; None when there is no data.
    pub fill: Option<f64>,
    /// Even-pace mark, 0..1 of the bar.
    pub mark: Option<f64>,
    pub level: Level,
}

type Rgb = [u8; 3];

/// Bar colours that read on both a light and a dark taskbar.
pub fn fill_colour(level: Level) -> Rgb {
    match level {
        Level::Danger => [0xE5, 0x48, 0x4D],
        Level::Warn => [0xF5, 0x8A, 0x07],
        _ => [0x3B, 0x8E, 0xEA],
    }
}

/// Square RGBA image, `size` pixels a side. `light_taskbar` picks the track and mark colours;
/// `dim` halves the opacity, for numbers more than 15 minutes old.
pub fn render(size: u32, rows: [IconRow; 2], light_taskbar: bool, dim: bool) -> Vec<u8> {
    let s = size.max(8) as i32;
    let mut px = vec![0u8; (s * s * 4) as usize];
    let unit = (s / 16).max(1); // 1 px at 16, 2 px at 32
    let bar_h = ((s as f64) * 0.25).round() as i32;
    let gap = ((s as f64) * 0.19).round() as i32;
    let top = (s - (2 * bar_h + gap)) / 2;
    let left = unit;
    let width = s - 2 * unit;
    let (track, track_alpha, mark) = if light_taskbar {
        ([0u8, 0, 0], 70u8, [0x1A, 0x1A, 0x1A])
    } else {
        ([255u8, 255, 255], 80u8, [0xFF, 0xFF, 0xFF])
    };
    let opacity = if dim { 0.5 } else { 1.0 };

    let mut put = |x: i32, y: i32, rgb: Rgb, alpha: f64| {
        if x < 0 || y < 0 || x >= s || y >= s || alpha <= 0.0 {
            return;
        }
        let i = ((y * s + x) * 4) as usize;
        let a = (alpha.min(1.0) * opacity * 255.0).round() as u8;
        px[i..i + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
    };

    for (n, row) in rows.iter().enumerate() {
        let y0 = top + n as i32 * (bar_h + gap);
        let filled = row.fill.map_or(0.0, |f| f.clamp(0.0, 1.0) * width as f64);
        for x in 0..width {
            // Coverage of this pixel by the fill, for a smooth end.
            let cover = (filled - x as f64).clamp(0.0, 1.0);
            for y in y0..y0 + bar_h {
                put(left + x, y, track, track_alpha as f64 / 255.0);
                if cover > 0.0 {
                    put(
                        left + x,
                        y,
                        fill_colour(row.level),
                        cover.max(track_alpha as f64 / 255.0),
                    );
                }
            }
        }
        if let Some(m) = row.mark {
            let mx = left + (m.clamp(0.0, 1.0) * width as f64 - unit as f64 / 2.0).round() as i32;
            let mx = mx.clamp(left, left + width - unit);
            for x in mx..mx + unit {
                for y in y0 - unit..y0 + bar_h + unit {
                    put(x, y, mark, 1.0);
                }
            }
        }
    }
    px
}
