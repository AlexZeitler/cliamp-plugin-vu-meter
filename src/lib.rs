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

// Grid shapes the layout picker tries: meters per row, number of rows.
// Two rows of five give each meter twice the width, and with it a taller
// needle, once the panel is high enough.
const GRIDS: [(usize, usize); 2] = [(10, 1), (5, 2)];
const ROW_GAP: usize = 1; // blank lines between two meter rows
const MIN_NEEDLE_H: usize = 3; // braille rows in the needle area, at least
const SWING_DEG: f64 = 60.0; // max swing each side of vertical
const NEEDLE_FRACTION: f64 = 0.92; // needle length relative to canvas height
const MIN_METER_W: usize = 5; // narrowest meter (cells), always odd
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
    let pivot_col = meter_w.div_ceil(2); // 1-based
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

/// Length of the needle in braille sub-pixels for a needle area of
/// `needle_h` cell rows: about the full canvas height.
fn needle_len(needle_h: usize) -> f64 {
    (needle_h * 4 - 1) as f64 * NEEDLE_FRACTION
}

/// Horizontal reach of the needle tip in sub-pixels at full swing.
fn needle_reach(needle_h: usize) -> f64 {
    needle_len(needle_h) * SWING_DEG.to_radians().sin()
}

/// Tallest needle area (cell rows) whose needle still reaches the full
/// swing inside a meter of `meter_w` cells.
fn needle_h_for_width(meter_w: usize) -> usize {
    let mut h = 1;
    while needle_reach(h + 1) <= (meter_w - 1) as f64 {
        h += 1;
    }
    h
}

/// Narrowest odd meter width (cells) that gives a needle area of
/// `needle_h` cell rows its full swing.
fn width_for_needle_h(needle_h: usize) -> usize {
    let w = (needle_reach(needle_h).ceil() as usize + 1).max(MIN_METER_W);
    w | 1
}

/// Returns the `needle_h` rows of braille characters for one meter.
/// The needle has a constant length so it looks the same at every
/// angle. The length is fixed at about the full canvas height, and the
/// swing angle is reduced for narrow meters so the tip just reaches the
/// side wall instead of overshooting.
fn render_needle_rows(level: f32, meter_w: usize, needle_h: usize) -> Vec<String> {
    let sub_w = (meter_w * 2) as i64;
    let sub_h = (needle_h * 4) as i64;
    let pivot_x = sub_w / 2;
    let pivot_y = sub_h - 1;
    let half_swing_x = sub_w - 1 - pivot_x;

    let len = needle_len(needle_h);
    let width_cap = (half_swing_x as f64 / len).min(1.0).asin();
    let theta_max = SWING_DEG.to_radians().min(width_cap);
    let theta = (level as f64 * 2.0 - 1.0) * theta_max;
    let tip_x = pivot_x + (len * theta.sin() + 0.5).floor() as i64;
    let tip_y = pivot_y - (len * theta.cos() + 0.5).floor() as i64;

    let mut dots = vec![0u8; meter_w * needle_h];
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

/// Size of the meter block for one panel.
#[derive(Debug, PartialEq)]
struct Layout {
    per_row: usize,  // meters in one row
    rows: usize,     // rows of meters
    meter_w: usize,  // cells per meter
    gap: usize,      // spaces between adjacent meters
    needle_h: usize, // braille rows in the needle area
}

impl Layout {
    /// Terminal lines the whole block takes.
    fn height(&self) -> usize {
        self.rows * (self.needle_h + 2) + (self.rows - 1) * ROW_GAP
    }
}

/// Widest odd meter that fits `per_row` meters with `gap` spaces between
/// them into `cols`.
fn widest_meter(cols: usize, per_row: usize, gap: usize) -> Option<usize> {
    let w = cols.checked_sub((per_row - 1) * gap)? / per_row;
    let w = if w.is_multiple_of(2) { w.checked_sub(1)? } else { w };
    (w >= MIN_METER_W).then_some(w)
}

/// Lays out one grid shape. The width bounds the needle height, and the
/// height bounds it again; the meter then shrinks to the width that this
/// needle needs, so a short panel does not get flat, wide meters. The
/// leftover width goes into the gaps, up to MAX_GAP.
fn layout_grid(rows: usize, cols: usize, per_row: usize, grid_rows: usize) -> Option<Layout> {
    let chrome = grid_rows * 2 + (grid_rows - 1) * ROW_GAP;
    let avail_h = rows.checked_sub(chrome)? / grid_rows;
    if avail_h < MIN_NEEDLE_H {
        return None;
    }
    let widest = widest_meter(cols, per_row, MIN_GAP)
        .or_else(|| widest_meter(cols, per_row, FALLBACK_GAP))?;
    let needle_h = needle_h_for_width(widest).min(avail_h).max(MIN_NEEDLE_H);
    let meter_w = widest.min(width_for_needle_h(needle_h));
    let fits = |g: usize| per_row * meter_w + (per_row - 1) * g <= cols;
    let gap = (MIN_GAP..=MAX_GAP).rev().find(|&g| fits(g)).unwrap_or(FALLBACK_GAP);
    Some(Layout { per_row, rows: grid_rows, meter_w, gap, needle_h })
}

/// Picks the grid shape that gives the tallest needle. On a tie the
/// single row wins. Returns None if the panel is too small.
fn pick_layout(rows: usize, cols: usize) -> Option<Layout> {
    GRIDS
        .iter()
        .filter_map(|&(per_row, grid_rows)| layout_grid(rows, cols, per_row, grid_rows))
        .reduce(|best, l| if l.needle_h > best.needle_h { l } else { best })
}

fn pad_center(s: &str, w: usize) -> String {
    let n = s.chars().count();
    if n >= w {
        return s.to_string();
    }
    let l = (w - n) / 2;
    format!("{}{s}{}", " ".repeat(l), " ".repeat(w - n - l))
}

/// Draws the meter block for the given panel size and band levels,
/// centered in both directions. Returns an empty string if the panel is
/// too small.
fn render(bands: &[f32], rows: usize, cols: usize) -> String {
    let Some(l) = pick_layout(rows, cols) else {
        return String::new();
    };

    let row_w = l.per_row * l.meter_w + (l.per_row - 1) * l.gap;
    let pad = " ".repeat(cols.saturating_sub(row_w) / 2);
    let gap = " ".repeat(l.gap);
    let join = |parts: Vec<String>| format!("{pad}{}", parts.join(&gap));

    let mut lines = vec![String::new(); (rows - l.height()) / 2];
    for grid_row in 0..l.rows {
        if grid_row > 0 {
            lines.extend(std::iter::repeat_n(String::new(), ROW_GAP));
        }
        let meters = grid_row * l.per_row..(grid_row + 1) * l.per_row;

        // Direct tracking: the needle follows the raw band level each frame.
        let blocks: Vec<Vec<String>> = meters
            .clone()
            .map(|i| {
                let level = bands.get(i).copied().unwrap_or(0.0);
                render_needle_rows(level, l.meter_w, l.needle_h)
            })
            .collect();

        lines.push(join((0..l.per_row).map(|_| build_scale(l.meter_w)).collect()));
        for br in 0..l.needle_h {
            lines.push(join(blocks.iter().map(|b| b[br].clone()).collect()));
        }
        // Label row (band numbers) below the needles.
        lines.push(join(
            meters
                .map(|i| format!("{LABEL_C}{}{RESET}", pad_center(&(i + 1).to_string(), l.meter_w)))
                .collect(),
        ));
    }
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

    fn layout(rows: usize, cols: usize) -> Option<(usize, usize, usize, usize)> {
        pick_layout(rows, cols).map(|l| (l.rows, l.meter_w, l.gap, l.needle_h))
    }

    #[test]
    fn narrow_panel_keeps_one_row_of_small_meters() {
        assert_eq!(layout(5, 100), Some((1, 7, 3, 3)));
        assert_eq!(layout(5, 59), Some((1, 5, 1, 3)));
        assert_eq!(layout(5, 58), None);
        assert_eq!(layout(4, 200), None);
    }

    #[test]
    fn short_panel_does_not_stretch_meters_sideways() {
        // 200 columns would allow 17-cell meters, 5 lines only carry a
        // 3-row needle, which needs 11 cells.
        assert_eq!(layout(5, 200), Some((1, 11, 8, 3)));
    }

    #[test]
    fn needle_grows_with_the_panel() {
        assert_eq!(layout(7, 206), Some((1, 17, 4, 5)));
    }

    #[test]
    fn tall_panel_switches_to_two_rows() {
        assert_eq!(layout(44, 206), Some((2, 39, 2, 12)));
    }

    #[test]
    fn needle_reaches_full_swing_inside_its_meter() {
        for h in MIN_NEEDLE_H..30 {
            let w = width_for_needle_h(h);
            assert!(needle_reach(h) <= (w - 1) as f64, "h={h} w={w}");
            assert_eq!(w % 2, 1);
        }
    }

    #[test]
    fn block_is_centered_vertically() {
        let frame = render(&[0.5; 10], 20, 120);
        let lines: Vec<&str> = frame.split('\n').collect();
        let l = pick_layout(20, 120).unwrap();
        let top = (20 - l.height()) / 2;
        assert_eq!(lines.len(), top + l.height());
        assert!(lines[..top].iter().all(|s| s.is_empty()));
        assert!(!lines[top].is_empty());
    }

    #[test]
    fn two_row_layout_labels_all_ten_bands() {
        let frame = render(&[0.5; 10], 44, 206);
        for n in 1..=10 {
            assert!(frame.contains(&format!(" {n} ")), "label {n}");
        }
    }
}
