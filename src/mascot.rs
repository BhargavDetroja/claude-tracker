//! The pixel creature, defined once as a grid and drawn two ways: a template
//! image for the menu bar and SVG rectangles in the panel.
//!
//! He fills from the feet up as the session is spent. The eyes never change.

/// Cells across and down.
pub const GRID: usize = 16;

/// B is body, E is an eye, a dot is empty.
const ART: [&str; GRID] = [
    "................",
    "................",
    "...BBBBBBBBBB...",
    "...BBBBBBBBBB...",
    "...BEEBBBBEEB...",
    "...BEEBBBBEEB...",
    ".BBBBBBBBBBBBBB.",
    ".BBBBBBBBBBBBBB.",
    ".BBBBBBBBBBBBBB.",
    "...BBBBBBBBBB...",
    "...BBBBBBBBBB...",
    "...BB.BB.BB.BB..",
    "...BB.BB.BB.BB..",
    "...BB.BB.BB.BB..",
    "................",
    "................",
];

/// Pixels across the menu bar image: two per cell, drawn at 16pt.
pub const ICON_PIXELS: usize = GRID * 2;

/// Alpha for a row not yet consumed.
const COLD_ALPHA: u8 = 62;

/// The first and last rows he occupies.
pub fn body_bounds() -> (usize, usize) {
    let drawn = |row: &&str| row.bytes().any(|cell| cell != b'.');

    (
        ART.iter().position(drawn).unwrap_or(0),
        ART.iter().rposition(drawn).unwrap_or(GRID - 1),
    )
}

pub fn row_is_lit(percent: Option<f64>, row: usize) -> bool {
    let Some(percent) = percent.filter(|percent| *percent > 0.0) else {
        return false;
    };

    let (top, bottom) = body_bounds();
    let height = bottom - top + 1;
    let lit = (percent.min(100.0) / 100.0 * height as f64).round() as usize;

    row + lit > bottom
}

/// RGBA for the menu bar. A macOS template image is black plus alpha; only the
/// alpha carries meaning. The eyes are holes punched clean through.
pub fn icon_rgba(percent: Option<f64>) -> Vec<u8> {
    let scale = ICON_PIXELS / GRID;
    let mut rgba = vec![0; ICON_PIXELS * ICON_PIXELS * 4];

    for (y, row) in ART.iter().enumerate() {
        for (x, _) in row.bytes().enumerate().filter(|(_, cell)| *cell == b'B') {
            let alpha = if row_is_lit(percent, y) {
                255
            } else {
                COLD_ALPHA
            };

            for py in y * scale..(y + 1) * scale {
                for px in x * scale..(x + 1) * scale {
                    rgba[(py * ICON_PIXELS + px) * 4 + 3] = alpha;
                }
            }
        }
    }

    rgba
}

/// Every drawn cell as column, row and whether it is an eye.
pub fn cells() -> impl Iterator<Item = (usize, usize, bool)> {
    ART.iter().enumerate().flat_map(|(y, row)| {
        row.bytes()
            .enumerate()
            .filter(|(_, cell)| *cell != b'.')
            .map(move |(x, cell)| (x, y, cell == b'E'))
    })
}

/// The panel's SVG rows. The page lights them itself.
pub fn svg_rows() -> String {
    let (_, bottom) = body_bounds();

    ART.iter()
        .enumerate()
        .filter(|(_, row)| row.bytes().any(|cell| cell != b'.'))
        .map(|(y, row)| {
            let cells: String = row
                .bytes()
                .enumerate()
                .filter(|(_, cell)| *cell != b'.')
                .map(|(x, cell)| {
                    let class = if cell == b'E' { "eye" } else { "body" };
                    format!(r#"<rect class="{class}" x="{x}" y="{y}" width="1" height="1"></rect>"#)
                })
                .collect();

            format!(
                r#"<g class="row" data-row="{y}" data-lit="false" style="--d: {}ms">{cells}</g>"#,
                (bottom - y) * 26
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(percent: Option<f64>, rows: std::ops::Range<usize>) -> u32 {
        icon_rgba(percent)
            .chunks(ICON_PIXELS * 4)
            .skip(rows.start)
            .take(rows.len())
            .flat_map(|row| row.chunks(4).map(|pixel| u32::from(pixel[3])))
            .sum()
    }

    #[test]
    fn leaves_the_corners_transparent() {
        let rgba = icon_rgba(Some(100.0));

        assert_eq!(rgba.len(), 32 * 32 * 4);
        assert_eq!(rgba[3], 0);
        assert_eq!(rgba[rgba.len() - 1], 0);
    }

    #[test]
    fn grows_more_solid_as_usage_climbs() {
        assert!(ink(Some(0.0), 0..32) < ink(Some(50.0), 0..32));
        assert!(ink(Some(50.0), 0..32) < ink(Some(100.0), 0..32));
    }

    #[test]
    fn fills_from_the_bottom_upward() {
        assert!(ink(Some(50.0), 16..32) > ink(Some(50.0), 0..16));

        let (top, bottom) = body_bounds();
        let lit: Vec<bool> = (top..=bottom)
            .map(|row| row_is_lit(Some(50.0), row))
            .collect();

        assert!(!lit[0] && lit[lit.len() - 1]);
        assert!(lit.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn is_empty_with_no_reading_and_solid_once_spent() {
        let (top, bottom) = body_bounds();

        assert!((top..=bottom).all(|row| !row_is_lit(None, row) && !row_is_lit(Some(0.0), row)));
        assert!((top..=bottom).all(|row| row_is_lit(Some(100.0), row)));
    }

    #[test]
    fn draws_his_eyes_in_the_panel() {
        assert!(svg_rows().contains(r#"class="eye""#));
    }
}
