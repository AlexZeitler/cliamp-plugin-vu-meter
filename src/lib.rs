//! Ten analog-needle VU meters, one per cliamp spectrum band. Needles
//! are drawn at sub-pixel resolution using Unicode braille
//! (U+2800..U+28FF, 2x4 dots per cell) so diagonals stay smooth at
//! any angle. Sibling of led-burst and block-burst.
//!
//! The frame is returned as UTF-8 text with SGR escapes instead of the
//! 0xff cell buffer: the cell buffer always sets an explicit background
//! color, the text path keeps the terminal's default background.

use cliamp_plugin::{Frame, Reply, Value, json, plugin};

const RESET: &str = "\x1b[0m";
// ANSI 16-color SGR codes (30-37 / 90-97) so the terminal theme
// (Omarchy, etc.) drives the actual RGB values. 256-color slots would
// be hardcoded and ignore the theme.
const TICK_C: &str = "\x1b[90m"; // bright black (grey)
const TICK_HOT: &str = "\x1b[91m"; // bright red
const ZERO_C: &str = "\x1b[93m"; // bright yellow
const LABEL_C: &str = "\x1b[90m"; // bright black (grey)
const NEEDLE_C: &str = "\x1b[97m"; // bright white
const NEEDLE_HOT: &str = "\x1b[91m"; // bright red

const N_METERS: usize = 10;
const NEEDLE_CELL_H: usize = 3; // braille rows in the needle area
const TOTAL_ROWS: usize = 2 + NEEDLE_CELL_H; // scale + needle area + label
const SWING_DEG: f64 = 60.0; // max swing each side of vertical
// Candidate meter widths (cells). The layout picker tries them from
// widest to narrowest so wide panels get fat meters and lots of swing.
const METER_WIDTHS: [usize; 5] = [13, 11, 9, 7, 5];
const MIN_GAP: usize = 2; // keeps + / - apart, but lets the picker grab wider meters
const MAX_GAP: usize = 8; // cap so meters don't spread too thin
const FALLBACK_GAP: usize = 1; // if nothing fits at MIN_GAP

// Bit value at sub-cell position (col 0..1, row 0..3) inside a braille
// cell. The order matches the Unicode braille spec (rows 0..2 use bits
// 0/1/2 + 3/4/5, row 3 uses bits 6 + 7).
const BR_BIT: [[u8; 4]; 2] = [[1, 2, 4, 64], [8, 16, 32, 128]];

fn braille_char(bits: u8) -> char {
    char::from_u32(0x2800 + bits as u32).unwrap_or(' ')
}

fn build_scale(meter_w: usize) -> String {
    let mut cells: Vec<String> = vec![" ".to_string(); meter_w];
    let pivot_col = (meter_w + 1) / 2; // 1-based
    cells[0] = format!("{TICK_C}-{RESET}");
    cells[meter_w - 1] = format!("{TICK_HOT}+{RESET}");
    cells[pivot_col - 1] = format!("{ZERO_C}0{RESET}");
    let mut c = 3;
    while c + 2 <= meter_w {
        if c != pivot_col {
            let color = if c < pivot_col { TICK_C } else { TICK_HOT };
            cells[c - 1] = format!("{color}·{RESET}");
        }
        c += 2;
    }
    cells.concat()
}

/// Returns the NEEDLE_CELL_H rows of braille characters for one meter.
/// The needle has a constant length so it looks the same at every
/// angle. The length is fixed at about the full canvas height, and the
/// swing angle is reduced for narrow meters so the tip just reaches the
/// side wall instead of overshooting.
fn render_needle_rows(level: f32, meter_w: usize) -> Vec<String> {
    let sub_w = (meter_w * 2) as i64;
    let sub_h = (NEEDLE_CELL_H * 4) as i64;
    let pivot_x = sub_w / 2;
    let pivot_y = sub_h - 1;
    let half_swing_x = sub_w - 1 - pivot_x;

    let len = pivot_y as f64 * 0.92;
    let width_cap = (half_swing_x as f64 / len).min(1.0).asin();
    let theta_max = SWING_DEG.to_radians().min(width_cap);
    let theta = (level as f64 * 2.0 - 1.0) * theta_max;
    let tip_x = pivot_x + (len * theta.sin() + 0.5).floor() as i64;
    let tip_y = pivot_y - (len * theta.cos() + 0.5).floor() as i64;

    let mut dots = vec![0u8; meter_w * NEEDLE_CELL_H];
    let mut set_dot = |sx: i64, sy: i64| {
        if sx < 0 || sx >= sub_w || sy < 0 || sy >= sub_h {
            return;
        }
        let (cx, cy) = (sx / 2, sy / 4);
        let bit = BR_BIT[(sx - cx * 2) as usize][(sy - cy * 4) as usize];
        dots[cy as usize * meter_w + cx as usize] |= bit;
    };

    // Bresenham from pivot to tip, single sub-pixel wide (thin line).
    let (mut x0, mut y0) = (pivot_x, pivot_y);
    let dx = (tip_x - x0).abs();
    let dy = (tip_y - y0).abs();
    let sx = if x0 < tip_x { 1 } else { -1 };
    let sy = if y0 < tip_y { 1 } else { -1 };
    let mut err = dx - dy;
    loop {
        set_dot(x0, y0);
        if x0 == tip_x && y0 == tip_y {
            break;
        }
        let e2 = 2 * err;
        if e2 > -dy {
            err -= dy;
            x0 += sx;
        }
        if e2 < dx {
            err += dx;
            y0 += sy;
        }
    }

    // Pivot blob (three sub-pixels at the bottom row for visibility).
    set_dot(pivot_x - 1, pivot_y);
    set_dot(pivot_x, pivot_y);
    set_dot(pivot_x + 1, pivot_y);

    // Compare in f32: the host sends f32 levels, and 0.92 as f32 is
    // slightly above 0.92 as f64.
    let color = if level > 0.92 { NEEDLE_HOT } else { NEEDLE_C };
    dots.chunks(meter_w)
        .map(|row| {
            let glyphs: String = row.iter().map(|&b| braille_char(b)).collect();
            format!("{color}{glyphs}{RESET}")
        })
        .collect()
}

/// Picks the widest meter that fits, then the biggest gap that still
/// fits, so wide panels use their width instead of leaving empty space
/// on the sides. Returns None if the panel is too narrow.
fn pick_layout(cols: usize) -> Option<(usize, usize)> {
    let fits = |w: usize, g: usize| w * N_METERS + (N_METERS - 1) * g <= cols;
    for w in METER_WIDTHS {
        for g in (MIN_GAP..=MAX_GAP).rev() {
            if fits(w, g) {
                return Some((w, g));
            }
        }
    }
    // Narrow-panel fallback: relax the min gap.
    for w in [7, 5] {
        for g in (FALLBACK_GAP..MIN_GAP).rev() {
            if fits(w, g) {
                return Some((w, g));
            }
        }
    }
    None
}

fn pad_center(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        return s.to_string();
    }
    let l = (w - n) / 2;
    format!("{}{s}{}", " ".repeat(l), " ".repeat(w - n - l))
}

/// Draws the meter row for the given panel size and band levels.
/// Returns an empty string if the panel is too small.
fn render(bands: &[f32], rows: usize, cols: usize) -> String {
    let Some((meter_w, meter_gap)) = pick_layout(cols) else {
        return String::new();
    };
    if rows < TOTAL_ROWS {
        return String::new();
    }

    let meters_w = N_METERS * meter_w + (N_METERS - 1) * meter_gap;
    let pad = " ".repeat(cols.saturating_sub(meters_w) / 2);
    let gap = " ".repeat(meter_gap);
    let join = |parts: Vec<String>| format!("{pad}{}", parts.join(&gap));

    // Direct tracking: the needle follows the raw band level each frame.
    let blocks: Vec<Vec<String>> = (0..N_METERS)
        .map(|i| render_needle_rows(bands.get(i).copied().unwrap_or(0.0), meter_w))
        .collect();

    let mut lines = Vec::with_capacity(TOTAL_ROWS);
    lines.push(join((0..N_METERS).map(|_| build_scale(meter_w)).collect()));
    for br in 0..NEEDLE_CELL_H {
        lines.push(join(blocks.iter().map(|b| b[br].clone()).collect()));
    }
    // Label row (band numbers 1..10) below the needles.
    lines.push(join(
        (1..=N_METERS)
            .map(|i| format!("{LABEL_C}{}{RESET}", pad_center(&i.to_string(), meter_w)))
            .collect(),
    ));
    lines.join("\n")
}

fn handle(method: &str, _: &Value) -> Reply {
    Ok(if method == "command.ping" {
        json!("pong")
    } else {
        Value::Null
    })
}

fn draw(f: &Frame) -> Vec<u8> {
    render(&f.bands, f.rows, f.cols).into_bytes()
}

plugin!(handle, draw);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_picks_widest_meter_that_fits() {
        assert_eq!(pick_layout(200), Some((13, 7)));
        assert_eq!(pick_layout(148), Some((13, 2)));
        assert_eq!(pick_layout(59), Some((5, 1)));
        assert_eq!(pick_layout(58), None);
    }

    #[test]
    fn too_small_panel_renders_nothing() {
        assert_eq!(render(&[0.5; 10], TOTAL_ROWS - 1, 200), "");
        assert_eq!(render(&[0.5; 10], TOTAL_ROWS, 40), "");
    }

    #[test]
    fn frame_has_one_line_per_row() {
        assert_eq!(render(&[0.5; 10], 20, 120).lines().count(), TOTAL_ROWS);
    }
}
