//! The pixel creature and what it wears. A mascot is a 16 by 16 grid, drawn as
//! a template image for the menu bar, as SVG in the windows and as squares in
//! the widget. In colour he is solid, with the session shown by a bar under his
//! feet; in the menu bar, which has no colour, he fills from the feet up.
//!
//! Mascots and outfits are text files, so anyone can draw a new one. The built
//! in ones live in `assets/`; yours go in the `wardrobe` folder.

use std::fs;
use std::path::Path;

/// Cells across and down.
pub const GRID: usize = 16;

/// Pixels across the menu bar image: two per cell, drawn at 16pt.
pub const ICON_PIXELS: usize = GRID * 2;

/// Alpha for a row not yet consumed.
const COLD_ALPHA: u8 = 62;

/// A still picture of a moving prop, for places that do not animate.
pub const STILL: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mood {
    #[default]
    Awake,
    /// Reading a book.
    Working,
    /// Nothing is being used: eyes shut.
    Asleep,
    /// The session is nearly spent.
    Worried,
    Thinking,
    Writing,
    /// Running a command.
    Running,
    Testing,
    Done,
    Error,
    /// Claude needs you.
    Waiting,
    /// A break, just for fun.
    Coffee,
}

/// What his eyes are doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eyes {
    Open,
    Shut,
    /// Looking up, in thought.
    Up,
    /// Lowered to what he is reading or typing.
    Down,
    Happy,
}

impl Eyes {
    const ALL: [Self; 5] = [Self::Open, Self::Shut, Self::Up, Self::Down, Self::Happy];

    fn name(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Shut => "shut",
            Self::Up => "up",
            Self::Down => "down",
            Self::Happy => "happy",
        }
    }
}

/// The ink of his eyes.
pub const EYE_INK: u32 = 0x141410;

/// The colour of the usage bar once the session is nearly gone.
pub const BAR_ALARM: u32 = 0xD64541;

/// The colour of the usage bar.
pub fn bar_colour(percent: f64, palette: Palette) -> u32 {
    if percent >= 90.0 {
        BAR_ALARM
    } else {
        palette.body
    }
}

/// Something drawn over him: column, row and colour. Rows above the grid are
/// negative.
pub type Paint = (i32, i32, u32);

impl Mood {
    const WITH_PROPS: [Self; 10] = [
        Self::Working,
        Self::Asleep,
        Self::Worried,
        Self::Thinking,
        Self::Writing,
        Self::Running,
        Self::Testing,
        Self::Done,
        Self::Error,
        Self::Waiting,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Awake => "awake",
            Self::Working => "working",
            Self::Asleep => "asleep",
            Self::Worried => "worried",
            Self::Thinking => "thinking",
            Self::Writing => "writing",
            Self::Running => "running",
            Self::Testing => "testing",
            Self::Done => "done",
            Self::Error => "error",
            Self::Waiting => "waiting",
            Self::Coffee => "coffee",
        }
    }

    pub fn eyes(self) -> Eyes {
        match self {
            Self::Asleep => Eyes::Shut,
            Self::Thinking => Eyes::Up,
            Self::Working | Self::Writing | Self::Running => Eyes::Down,
            Self::Done => Eyes::Happy,
            _ => Eyes::Open,
        }
    }

    /// Whether the prop floats beside him, rather than moving with him.
    pub fn floats(self) -> bool {
        !matches!(
            self,
            Self::Working | Self::Writing | Self::Running | Self::Coffee
        )
    }

    /// Whether the prop changes from moment to moment.
    pub fn moves(self) -> bool {
        matches!(
            self,
            Self::Working
                | Self::Writing
                | Self::Running
                | Self::Thinking
                | Self::Testing
                | Self::Done
                | Self::Coffee
        )
    }

    /// The prop, at animation step `frame` (0 to 3).
    pub fn cells(self, frame: usize) -> Vec<Paint> {
        const BLUE: u32 = 0x7FA7D9;
        const DROP: u32 = 0x4A90D9;
        const GOLD: u32 = 0xE0B040;
        const RED: u32 = 0xD64541;
        const GREEN: u32 = 0x57B26A;
        const GLASS: u32 = 0xC8D6E0;
        const WHITE: u32 = 0xFAF6EA;
        const DARK: u32 = 0x26262A;
        const METAL: u32 = 0x9AA0A8;
        const COFFEE: u32 = 0x6F4A35;
        const LID: u32 = 0xC3CAD4;
        const SHINE: u32 = 0xE6EAF0;
        const BASE: u32 = 0x8B929C;
        const HINGE: u32 = 0x666C76;

        let dots = |points: &[(i32, i32)], colour| -> Vec<Paint> {
            points.iter().map(|&(x, y)| (x, y, colour)).collect()
        };
        let other = frame % 2 == 1;

        match self {
            Self::Awake => Vec::new(),
            // A "z", top to bottom.
            Self::Asleep => dots(
                &[
                    (13, 0),
                    (14, 0),
                    (15, 0),
                    (15, 1),
                    (14, 2),
                    (13, 3),
                    (13, 4),
                    (14, 4),
                    (15, 4),
                ],
                BLUE,
            ),
            Self::Worried => dots(&[(14, 3), (14, 4), (15, 4), (14, 5), (15, 5)], DROP),
            Self::Working => book(frame / 2 % 2 == 1),
            // A sheet of paper, and a pencil that scribbles on it.
            Self::Writing => {
                let mut cells: Vec<Paint> = (10..=12)
                    .flat_map(|y| (4..=10).map(move |x| (x, y, WHITE)))
                    .collect();
                cells.extend(dots(&[(5, 11), (6, 11), (7, 11), (8, 11)], METAL));
                let x = if other { 9 } else { 10 };
                cells.extend([(x, 12, DARK), (x + 1, 11, GOLD), (x + 2, 10, GOLD)]);
                cells.push((x + 3, 9, RED));

                cells
            }
            // A laptop seen from behind: a lid with a mark that glows, and a wider
            // base.
            Self::Running => {
                let mut cells: Vec<Paint> = (8..=11)
                    .flat_map(|y| (4..=11).map(move |x| (x, y, LID)))
                    .collect();
                cells.extend((4..=11).map(|x| (x, 8, SHINE)));
                let mark = if other { WHITE } else { GREEN };
                cells.extend(dots(&[(7, 9), (8, 9), (7, 10), (8, 10)], mark));
                cells.extend((2..=13).map(|x| (x, 12, BASE)));
                cells.extend(dots(&[(7, 12), (8, 12)], HINGE));
                cells
            }
            // A flask that bubbles.
            Self::Testing => {
                let mut cells = dots(&[(15, -1), (15, 0), (14, 1), (16, 1)], GLASS);
                cells.extend(dots(&[(15, 1), (14, 2), (15, 2), (16, 2)], GREEN));
                cells.push(if other {
                    (16, -1, GREEN)
                } else {
                    (14, -2, GREEN)
                });

                cells
            }
            // A thought cloud, its dots appearing one by one.
            Self::Thinking => {
                const SHAPE: [&str; 5] = [".#####.", "#######", "#######", "#######", ".#####."];
                let mut cells: Vec<Paint> = (-3..)
                    .zip(SHAPE)
                    .flat_map(|(y, row)| {
                        (12..)
                            .zip(row.bytes())
                            .filter(|(_, cell)| *cell == b'#')
                            .map(move |(x, _)| (x, y, WHITE))
                    })
                    .collect();
                // The trail leading down to his head.
                cells.extend(dots(&[(14, 2), (13, 3)], WHITE));
                cells.extend(dots(&[(13, -1), (15, -1), (17, -1)][..frame.min(3)], DARK));

                cells
            }
            Self::Done if other => dots(&[(2, -1), (14, 0), (0, 3), (15, 9)], GOLD),
            Self::Done => dots(
                &[
                    (0, 1),
                    (1, 0),
                    (1, 2),
                    (2, 1),
                    (14, -1),
                    (13, 0),
                    (15, 0),
                    (14, 1),
                    (15, 9),
                    (0, 10),
                ],
                GOLD,
            ),
            Self::Error => dots(&[(14, -1), (14, 0), (14, 1), (14, 3)], RED),
            // A question mark.
            Self::Waiting => dots(&[(13, -2), (14, -2), (15, -1), (14, 0), (14, 2)], GOLD),
            // A mug with rising steam.
            Self::Coffee => {
                let mut cells = dots(&[(14, 10), (15, 10)], COFFEE);
                cells.extend(dots(&[(14, 11), (15, 11), (14, 12), (15, 12)], WHITE));
                cells.push(if other {
                    (15, 8, METAL)
                } else {
                    (15, 9, METAL)
                });

                cells
            }
        }
    }
}

/// A small open book held low: two pages with a line of print each, a blue
/// spine and cover.
fn book(turned: bool) -> Vec<Paint> {
    const COVER: u32 = 0x3E6C9E;
    const PAPER: u32 = 0xFAF6EA;
    const PRINT: u32 = 0xB5AFA2;

    (9..=11)
        .flat_map(|row| {
            (4..=11).map(move |column| {
                let cover = row == 11 || matches!(column, 7 | 8);
                let print = row == if turned { 10 } else { 9 } && matches!(column, 5 | 6 | 9 | 10);
                let colour = if cover {
                    COVER
                } else if print {
                    PRINT
                } else {
                    PAPER
                };

                (column, row, colour)
            })
        })
        .collect()
}

/// The lines of a mascot or outfit file.
struct Sheet {
    settings: Vec<(String, String)>,
    frames: Vec<Vec<Vec<u8>>>,
}

impl Sheet {
    fn read(text: &str) -> Result<Self, String> {
        let mut settings = Vec::new();
        let mut frames = vec![Vec::new()];

        for (number, line) in text.lines().enumerate() {
            let line = line.trim();
            let row = |cell: u8| cell == b'.' || cell.is_ascii_alphabetic();

            if line.is_empty() || line.starts_with('#') {
                continue;
            } else if line == "---" {
                frames.push(Vec::new());
            } else if let Some((key, value)) = line.split_once('=') {
                settings.push((key.trim().to_string(), value.trim().to_string()));
            } else if line.len() <= GRID && line.bytes().all(row) {
                if let Some(frame) = frames.last_mut() {
                    frame.push(line.as_bytes().to_vec());
                }
            } else {
                return Err(format!("line {} is not understood", number + 1));
            }
        }

        Ok(Self { settings, frames })
    }

    fn setting(&self, name: &str) -> Option<&str> {
        self.settings
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The name shown in Settings.
    fn label(&self, id: &str) -> String {
        let name = self
            .setting("name")
            .filter(|name| !name.is_empty())
            .unwrap_or(id);

        name.chars().take(30).collect()
    }
}

/// One square of a mascot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub x: usize,
    pub y: usize,
    pub eye: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mascot {
    pub id: String,
    pub label: String,
    cells: Vec<Cell>,
    top: usize,
    bottom: usize,
    /// The row of the eyes that closes.
    lid: Option<usize>,
    /// The first and last columns of the trunk. Cells beyond them are arms.
    torso: (usize, usize),
}

impl Mascot {
    pub fn parse(id: &str, text: &str) -> Result<Self, String> {
        let sheet = Sheet::read(text)?;
        let [rows] = sheet.frames.as_slice() else {
            return Err("a mascot has one frame".to_string());
        };

        if rows.len() > GRID {
            return Err(format!("more than {GRID} rows"));
        }

        let mut cells = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            for (x, cell) in row.iter().enumerate() {
                match cell {
                    b'.' => {}
                    b'B' | b'E' => cells.push(Cell {
                        x,
                        y,
                        eye: *cell == b'E',
                    }),
                    _ => return Err("a mascot uses only B, E and dots".to_string()),
                }
            }
        }

        let body = cells.iter().filter(|cell| !cell.eye);
        let (Some(top), Some(bottom)) = (
            body.clone().map(|cell| cell.y).min(),
            cells.iter().map(|cell| cell.y).max(),
        ) else {
            return Err("there is no body".to_string());
        };

        // The trunk is the width that most rows share.
        let mut widths: Vec<((usize, usize), usize)> = Vec::new();
        for y in top..=bottom {
            let columns = cells.iter().filter(|cell| cell.y == y).map(|cell| cell.x);
            let (Some(first), Some(last)) = (columns.clone().min(), columns.max()) else {
                continue;
            };

            match widths.iter_mut().find(|(width, _)| *width == (first, last)) {
                Some((_, rows)) => *rows += 1,
                None => widths.push(((first, last), 1)),
            }
        }
        let torso = widths
            .iter()
            .rev()
            .max_by_key(|(_, rows)| *rows)
            .map_or((0, GRID - 1), |(width, _)| *width);

        Ok(Self {
            id: id.to_string(),
            label: sheet.label(id),
            lid: cells
                .iter()
                .filter(|cell| cell.eye)
                .map(|cell| cell.y)
                .min(),
            cells,
            top,
            bottom,
            torso,
        })
    }

    pub fn built_in() -> Self {
        Self::parse("claude", include_str!("../assets/mascots/claude.txt"))
            .expect("the built-in mascot is valid")
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// The first and last rows he occupies.
    pub fn body_bounds(&self) -> (usize, usize) {
        (self.top, self.bottom)
    }

    pub fn row_is_lit(&self, percent: Option<f64>, row: usize) -> bool {
        let Some(percent) = percent.filter(|percent| *percent > 0.0) else {
            return false;
        };

        let height = self.bottom - self.top + 1;
        let lit = (percent.min(100.0) / 100.0 * height as f64).round() as usize;

        row + lit > self.bottom
    }

    /// Where to ink the eyes, over the body.
    pub fn eyes(&self, look: Eyes) -> Vec<(i32, i32)> {
        let drawn = || self.cells.iter().filter(|cell| cell.eye);
        let at = |cell: &Cell| (cell.x as i32, cell.y as i32);
        let lowered = |cell: &&Cell| Some(cell.y) != self.lid;

        match look {
            Eyes::Open => drawn().map(at).collect(),
            Eyes::Up => drawn()
                .map(|cell| (cell.x as i32, cell.y as i32 - 1))
                .collect(),
            // Eyes one row tall have nothing to lower, so they stay.
            Eyes::Down if !drawn().any(|cell| lowered(&cell)) => drawn().map(at).collect(),
            Eyes::Shut | Eyes::Down => drawn().filter(lowered).map(at).collect(),
            Eyes::Happy => self.arches(),
        }
    }

    /// Each eye as an upturned arch.
    fn arches(&self) -> Vec<(i32, i32)> {
        let mut columns: Vec<usize> = self
            .cells
            .iter()
            .filter(|cell| cell.eye)
            .map(|cell| cell.x)
            .collect();
        columns.sort_unstable();
        columns.dedup();
        let Some(lid) = self.lid.map(|lid| lid as i32) else {
            return Vec::new();
        };

        columns
            .chunk_by(|a, b| *b == a + 1)
            .flat_map(|eye| {
                let (first, last) = (eye[0] as i32, eye[eye.len() - 1] as i32);

                (first..=last)
                    .map(move |x| (x, lid))
                    .chain([(first - 1, lid + 1), (last + 1, lid + 1)])
            })
            .collect()
    }

    /// 0 for the left arm, 1 for the right. Feet are never arms.
    pub fn arm(&self, cell: Cell) -> Option<usize> {
        if cell.y + 3 > self.bottom {
            return None;
        }

        if cell.x < self.torso.0 {
            Some(0)
        } else {
            (cell.x > self.torso.1).then_some(1)
        }
    }

    /// Which of the two sets of feet a cell on the bottom row belongs to.
    pub fn foot(&self, cell: Cell) -> Option<usize> {
        if cell.y != self.bottom {
            return None;
        }

        // Count the gaps to the left of it along the bottom row.
        let mut columns: Vec<usize> = self
            .cells
            .iter()
            .filter(|other| other.y == self.bottom && other.x <= cell.x)
            .map(|other| other.x)
            .collect();
        columns.sort_unstable();
        let gaps = columns
            .windows(2)
            .filter(|pair| pair[1] > pair[0] + 1)
            .count();

        Some(gaps % 2)
    }

    /// RGBA for the menu bar. A macOS template image is black plus alpha; only
    /// the alpha carries meaning. The eyes are holes punched clean through.
    pub fn icon_rgba(&self, percent: Option<f64>, mood: Mood) -> Vec<u8> {
        let scale = ICON_PIXELS / GRID;
        let mut rgba = vec![0; ICON_PIXELS * ICON_PIXELS * 4];
        let mut fill = |x: usize, y: usize, alpha: u8| {
            for py in y * scale..(y + 1) * scale {
                for px in x * scale..(x + 1) * scale {
                    rgba[(py * ICON_PIXELS + px) * 4 + 3] = alpha;
                }
            }
        };

        for &cell in &self.cells {
            let shut = mood == Mood::Asleep && cell.eye && Some(cell.y) == self.lid;

            if !cell.eye || shut {
                let lit = self.row_is_lit(percent, cell.y);
                fill(cell.x, cell.y, if lit { 255 } else { COLD_ALPHA });
            }
        }

        // Things held in the hands are too fine to read at 16pt.
        if mood.floats() {
            let prop = match mood {
                // Too big for the icon: just the dots.
                Mood::Thinking => vec![(11, 0, 0), (13, 0, 0), (15, 0, 0)],
                _ => mood.cells(STILL),
            };
            let drop = prop.iter().map(|&(_, y, _)| -y).max().unwrap_or(0).max(0);

            for (x, y, _) in prop {
                let inside = |value: i32| usize::try_from(value).ok().filter(|at| *at < GRID);

                if let (Some(x), Some(y)) = (inside(x), inside(y + drop)) {
                    fill(x, y, 255);
                }
            }
        }

        rgba
    }

    /// The panel's SVG: the body, then each way his eyes can be. The page
    /// shows the eyes that fit.
    pub fn svg(&self) -> String {
        let body: Vec<(i32, i32)> = self
            .cells
            .iter()
            .map(|cell| (cell.x as i32, cell.y as i32))
            .collect();
        let eyes: String = Eyes::ALL
            .into_iter()
            .map(|look| {
                format!(
                    r#"<g class="eyes eyes-{}">{}</g>"#,
                    look.name(),
                    squares(&self.eyes(look), EYE_INK)
                )
            })
            .collect();

        format!(
            r#"<g class="body">{}</g>{eyes}"#,
            squares(&body, 0xD9704A).replace(r##" fill="#D9704A""##, "")
        )
    }
}

fn squares(cells: &[(i32, i32)], colour: u32) -> String {
    cells.iter().map(|&(x, y)| square(x, y, colour)).collect()
}

fn square(x: i32, y: i32, colour: u32) -> String {
    format!(r##"<rect x="{x}" y="{y}" width="1" height="1" fill="#{colour:06X}"></rect>"##)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outfit {
    pub id: String,
    pub label: String,
    frames: Vec<Vec<Paint>>,
}

impl Outfit {
    pub fn plain() -> Self {
        Self {
            id: "plain".to_string(),
            label: "No outfit".to_string(),
            frames: Vec::new(),
        }
    }

    pub fn parse(id: &str, text: &str) -> Result<Self, String> {
        let sheet = Sheet::read(text)?;
        let top: i32 = match sheet.setting("top") {
            Some(top) => top.parse().map_err(|_| "top is not a number")?,
            None => 0,
        };

        if !(-2..GRID as i32).contains(&top) {
            return Err("top is out of range".to_string());
        }

        let colour = |letter: u8| {
            sheet
                .setting(&char::from(letter).to_string())
                .and_then(|value| value.strip_prefix('#'))
                .filter(|hex| hex.len() == 6)
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .ok_or_else(|| format!("no colour for {}", char::from(letter)))
        };

        let mut frames = Vec::new();
        for rows in &sheet.frames {
            let mut cells = Vec::new();

            for (index, row) in rows.iter().enumerate() {
                let y = top + index as i32;

                if y >= GRID as i32 {
                    return Err("too many rows".to_string());
                }

                for (x, &letter) in row.iter().enumerate() {
                    if letter != b'.' {
                        cells.push((x as i32, y, colour(letter)?));
                    }
                }
            }

            if !cells.is_empty() {
                frames.push(cells);
            }
        }

        if frames.is_empty() {
            return Err("nothing is drawn".to_string());
        }

        Ok(Self {
            id: id.to_string(),
            label: sheet.label(id),
            frames,
        })
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    /// Whether it hides any of these places.
    pub fn covers(&self, places: &[(i32, i32)]) -> bool {
        self.cells(0)
            .iter()
            .any(|(x, y, _)| places.contains(&(*x, *y)))
    }

    pub fn cells(&self, frame: usize) -> &[Paint] {
        match self.frames.len() {
            0 => &[],
            count => &self.frames[frame % count],
        }
    }
}

/// The colours he can be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub id: &'static str,
    pub label: &'static str,
    pub body: u32,
}

pub const PALETTES: [Palette; 5] = [
    Palette {
        id: "clay",
        label: "Clay",
        body: 0xD9704A,
    },
    Palette {
        id: "ocean",
        label: "Ocean",
        body: 0x3F8EDB,
    },
    Palette {
        id: "forest",
        label: "Forest",
        body: 0x479C60,
    },
    Palette {
        id: "plum",
        label: "Plum",
        body: 0x9B5FC7,
    },
    Palette {
        id: "slate",
        label: "Slate",
        body: 0x7C899B,
    },
];

impl Palette {
    pub fn from_id(id: &str) -> Self {
        PALETTES
            .into_iter()
            .find(|palette| palette.id == id)
            .unwrap_or(PALETTES[0])
    }
}

/// How he is dressed.
#[derive(Clone, Debug)]
pub struct Look {
    pub mascot: Mascot,
    pub outfit: Outfit,
    pub palette: Palette,
    /// Coffee, dancing and naps when nothing is going on.
    pub silly: bool,
}

impl Look {
    /// The eyes to draw: left alone if the outfit hides them.
    pub fn eyes(&self, wanted: Eyes) -> Vec<(i32, i32)> {
        let open = self.mascot.eyes(Eyes::Open);

        if wanted != Eyes::Shut && self.outfit.covers(&open) {
            open
        } else {
            self.mascot.eyes(wanted)
        }
    }

    /// Every square of him in one mood, back to front, for the weekly card.
    pub fn squares(&self, mood: Mood) -> Vec<Paint> {
        let body = self.mascot.cells.iter();

        body.map(|cell| (cell.x as i32, cell.y as i32, self.palette.body))
            .chain(
                self.eyes(mood.eyes())
                    .into_iter()
                    .map(|(x, y)| (x, y, EYE_INK)),
            )
            .chain(self.outfit.cells(0).iter().copied())
            .collect()
    }

    /// A still picture of him in one mood, as a whole SVG.
    pub fn picture(&self, mood: Mood) -> String {
        let body: Vec<(i32, i32)> = self
            .mascot
            .cells
            .iter()
            .map(|cell| (cell.x as i32, cell.y as i32))
            .collect();
        let extras: String = self
            .outfit
            .cells(0)
            .iter()
            .copied()
            .chain(mood.cells(STILL))
            .map(|(x, y, colour)| square(x, y, colour))
            .collect();

        format!(
            r#"<svg viewBox="-3 -3 22 20" shape-rendering="crispEdges">{}{}{extras}</svg>"#,
            squares(&body, self.palette.body),
            squares(&self.eyes(mood.eyes()), EYE_INK),
        )
    }
}

const BUILT_IN_OUTFITS: [(&str, &str); 10] = [
    ("hat", include_str!("../assets/outfits/hat.txt")),
    ("glasses", include_str!("../assets/outfits/glasses.txt")),
    ("crown", include_str!("../assets/outfits/crown.txt")),
    ("nightcap", include_str!("../assets/outfits/nightcap.txt")),
    ("propeller", include_str!("../assets/outfits/propeller.txt")),
    // These are won; see `prizes.rs`.
    ("party", include_str!("../assets/outfits/party.txt")),
    (
        "headphones",
        include_str!("../assets/outfits/headphones.txt"),
    ),
    ("unicorn", include_str!("../assets/outfits/unicorn.txt")),
    ("astronaut", include_str!("../assets/outfits/astronaut.txt")),
    ("golden", include_str!("../assets/outfits/golden.txt")),
];

/// The text files in a folder, by name. Anything large is not a drawing.
fn drawings(dir: &Path) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "txt"))
        .filter(|path| fs::metadata(path).is_ok_and(|file| file.len() < 16 * 1024))
        .filter_map(|path| {
            let id = path.file_stem()?.to_str()?.to_string();

            Some((id, fs::read_to_string(path).ok()?))
        })
        .collect();
    found.sort();

    found
}

/// No outfit, the built-in ones, then yours. A file that cannot be read is
/// left out and reported.
pub fn outfits(dir: &Path, mut report: impl FnMut(String)) -> Vec<Outfit> {
    let mut all = vec![Outfit::plain()];

    for (id, text) in BUILT_IN_OUTFITS {
        all.push(Outfit::parse(id, text).expect("the built-in outfits are valid"));
    }

    for (id, text) in drawings(&dir.join("outfits")) {
        match Outfit::parse(&id, &text) {
            Ok(outfit) => match all.iter_mut().find(|other| other.id == id) {
                Some(other) => *other = outfit,
                None => all.push(outfit),
            },
            Err(why) => report(format!("Outfit {id}.txt was skipped: {why}.")),
        }
    }

    all
}

pub fn mascots(dir: &Path, mut report: impl FnMut(String)) -> Vec<Mascot> {
    let mut all = vec![Mascot::built_in()];

    for (id, text) in drawings(&dir.join("mascots")) {
        match Mascot::parse(&id, &text) {
            Ok(mascot) => match all.iter_mut().find(|other| other.id == id) {
                Some(other) => *other = mascot,
                None => all.push(mascot),
            },
            Err(why) => report(format!("Mascot {id}.txt was skipped: {why}.")),
        }
    }

    all
}

/// The folder for your own drawings, with a note on how to make one.
pub fn prepare_wardrobe(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir.join("mascots"))?;
    fs::create_dir_all(dir.join("outfits"))?;
    fs::write(dir.join("README.md"), include_str!("../assets/wardrobe.md"))
}

/// The panel's prop and outfit cells; the page shows the ones that apply.
pub fn svg_extras(outfits: &[Outfit]) -> String {
    let group = |attributes: String, cells: &[Paint]| {
        let cells: String = cells
            .iter()
            .map(|&(x, y, colour)| square(x, y, colour))
            .collect();

        format!("<g {attributes}>{cells}</g>")
    };

    // Ids come from file names, so only harmless characters reach the page.
    let outfits = outfits.iter().map(|outfit| {
        group(
            format!(r#"class="outfit" data-name="{}""#, safe_id(&outfit.id)),
            outfit.cells(0),
        )
    });
    let moods = Mood::WITH_PROPS.iter().map(|mood| {
        group(
            format!(r#"class="mood mood-{}""#, mood.name()),
            &mood.cells(STILL),
        )
    });

    outfits.chain(moods).collect()
}

/// An id stripped to letters, digits, dashes and underscores.
pub fn safe_id(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(percent: Option<f64>, rows: std::ops::Range<usize>) -> u32 {
        Mascot::built_in()
            .icon_rgba(percent, Mood::Awake)
            .chunks(ICON_PIXELS * 4)
            .skip(rows.start)
            .take(rows.len())
            .flat_map(|row| row.chunks(4).map(|pixel| u32::from(pixel[3])))
            .sum()
    }

    #[test]
    fn leaves_the_corners_transparent() {
        let rgba = Mascot::built_in().icon_rgba(Some(100.0), Mood::Awake);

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

        let mascot = Mascot::built_in();
        let (top, bottom) = mascot.body_bounds();
        let lit: Vec<bool> = (top..=bottom)
            .map(|row| mascot.row_is_lit(Some(50.0), row))
            .collect();

        assert!(!lit[0] && lit[lit.len() - 1]);
        assert!(lit.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn is_empty_with_no_reading_and_solid_once_spent() {
        let mascot = Mascot::built_in();
        let (top, bottom) = mascot.body_bounds();

        assert!((top..=bottom)
            .all(|row| !mascot.row_is_lit(None, row) && !mascot.row_is_lit(Some(0.0), row)));
        assert!((top..=bottom).all(|row| mascot.row_is_lit(Some(100.0), row)));
    }

    #[test]
    fn shows_marks_in_the_menu_bar() {
        let mascot = Mascot::built_in();
        let awake = mascot.icon_rgba(Some(50.0), Mood::Awake);

        for mood in [
            Mood::Asleep,
            Mood::Worried,
            Mood::Waiting,
            Mood::Error,
            Mood::Thinking,
            Mood::Testing,
        ] {
            assert_ne!(mascot.icon_rgba(Some(50.0), mood), awake, "{mood:?}");
        }
    }

    #[test]
    fn knows_arms_feet_and_eyelids() {
        let mascot = Mascot::built_in();
        let cell = |x, y| Cell { x, y, eye: false };

        assert_eq!(mascot.arm(cell(1, 7)), Some(0));
        assert_eq!(mascot.arm(cell(14, 7)), Some(1));
        assert_eq!(mascot.arm(cell(5, 7)), None);
        assert_eq!(mascot.arm(cell(13, 12)), None);

        let feet: Vec<_> = [3, 4, 6, 7, 9, 10, 12, 13]
            .map(|x| mascot.foot(cell(x, 13)))
            .to_vec();
        assert_eq!(feet, [0, 0, 1, 1, 0, 0, 1, 1].map(Some));
    }

    #[test]
    fn moves_its_eyes_with_its_mood() {
        let mascot = Mascot::built_in();

        assert_eq!(mascot.eyes(Eyes::Open).len(), 8);
        assert!(mascot.eyes(Eyes::Shut).iter().all(|&(_, y)| y == 5));
        assert!(mascot.eyes(Eyes::Up).contains(&(4, 3)));
        assert!(mascot.eyes(Eyes::Happy).contains(&(3, 5)));
        assert_eq!(mascot.eyes(Eyes::Happy).len(), 8);

        // One-row eyes do not vanish when lowered.
        let small = Mascot::parse("a", "BBBB\nBEEB\nBBBB").unwrap();
        assert_eq!(small.eyes(Eyes::Down), small.eyes(Eyes::Open));
    }

    #[test]
    fn leaves_the_eyes_alone_under_glasses() {
        let outfits = outfits(Path::new("/nonexistent"), |_| {});
        let look = |id: &str| Look {
            mascot: Mascot::built_in(),
            outfit: outfits.iter().find(|o| o.id == id).unwrap().clone(),
            palette: PALETTES[0],
            silly: true,
        };

        assert_eq!(
            look("glasses").eyes(Eyes::Happy),
            look("glasses").eyes(Eyes::Open)
        );
        assert_ne!(
            look("crown").eyes(Eyes::Happy),
            look("crown").eyes(Eyes::Open)
        );
        assert!(look("crown").picture(Mood::Done).starts_with("<svg"));
    }

    #[test]
    fn fits_every_outfit_in_the_room_above_him() {
        let outfits = outfits(Path::new("/nonexistent"), |why| panic!("{why}"));

        assert_eq!(outfits.len(), 11);
        for outfit in &outfits[1..] {
            assert!(outfit
                .cells(0)
                .iter()
                .all(|(x, y, _)| (0..16).contains(x) && (-2..16).contains(y)));
        }
        assert!(outfits.iter().any(Outfit::is_animated));
        assert!(svg_extras(&outfits).contains(r#"data-name="crown""#));
    }

    #[test]
    fn reads_your_drawings_and_skips_broken_ones() {
        let dir = std::env::temp_dir().join(format!("claude-wardrobe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        prepare_wardrobe(&dir).unwrap();
        fs::write(
            dir.join("outfits/bow.txt"),
            "name = Bow\ntop = 9\nR = #FF0000\nRR.RR\n",
        )
        .unwrap();
        fs::write(dir.join("outfits/bad.txt"), "top = 0\nZZ\n").unwrap();
        fs::write(
            dir.join("mascots/box.txt"),
            "name = Box\nBBBB\nBEEB\nBBBB\n",
        )
        .unwrap();

        let mut skipped = Vec::new();
        let outfits = outfits(&dir, |why| skipped.push(why));
        let mascots = mascots(&dir, |why| skipped.push(why));

        assert_eq!(outfits.last().unwrap().label, "Bow");
        assert_eq!(mascots.last().unwrap().label, "Box");
        assert_eq!(skipped.len(), 1, "{skipped:?}");
    }

    #[test]
    fn refuses_drawings_that_make_no_sense() {
        assert!(Mascot::parse("a", "").is_err());
        assert!(Mascot::parse("a", "QQ").is_err());
        assert!(Outfit::parse("a", "top = -9\nK = #000000\nK").is_err());
        assert!(Outfit::parse("a", "K = black\nK").is_err());
        assert_eq!(safe_id(r#"a"><script>"#), "ascript");
    }
}
