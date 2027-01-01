//! Draws small layouts and writes them as GDSII.

#![allow(dead_code, reason = "no test uses all of it")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use ohmic_base::SourceId;
use ohmic_extract::{Extraction, Layout, Options, Problem, Rules, extract};

pub(crate) type Point = [i32; 2];

/// One cell. Lengths are in nanometres.
pub(crate) struct Cell {
    bytes: Vec<u8>,
}

fn record(out: &mut Vec<u8>, kind: u8, data_type: u8, data: &[u8]) {
    let length = (4 + data.len() + data.len() % 2) as u16;
    out.extend(length.to_be_bytes());
    out.extend([kind, data_type]);
    out.extend(data);
    out.extend(&[0][..data.len() % 2]);
}

fn short(out: &mut Vec<u8>, kind: u8, value: u16) {
    record(out, kind, 2, &value.to_be_bytes());
}

fn places(out: &mut Vec<u8>, points: &[Point]) {
    let data: Vec<u8> = points.iter().flatten().flat_map(|value| value.to_be_bytes()).collect();
    record(out, 0x10, 3, &data);
}

impl Cell {
    pub(crate) fn new(name: &str) -> Self {
        let mut bytes = Vec::new();
        record(&mut bytes, 0x05, 2, &[0; 24]);
        record(&mut bytes, 0x06, 6, name.as_bytes());
        Self { bytes }
    }

    pub(crate) fn polygon(mut self, layer: (u16, u16), points: &[Point]) -> Self {
        record(&mut self.bytes, 0x08, 0, &[]);
        short(&mut self.bytes, 0x0D, layer.0);
        short(&mut self.bytes, 0x0E, layer.1);
        places(&mut self.bytes, &[points, &points[..1]].concat());
        record(&mut self.bytes, 0x11, 0, &[]);
        self
    }

    /// Rectangles from a lower left to an upper right corner: `[left, bottom, right, top]`.
    pub(crate) fn boxes(self, layer: (u16, u16), boxes: &[[i32; 4]]) -> Self {
        boxes.iter().fold(self, |cell, &[left, bottom, right, top]| {
            cell.polygon(layer, &[[left, bottom], [right, bottom], [right, top], [left, top]])
        })
    }

    pub(crate) fn path(mut self, layer: (u16, u16), width: i32, points: &[Point]) -> Self {
        record(&mut self.bytes, 0x09, 0, &[]);
        short(&mut self.bytes, 0x0D, layer.0);
        short(&mut self.bytes, 0x0E, layer.1);
        record(&mut self.bytes, 0x0F, 3, &width.to_be_bytes());
        places(&mut self.bytes, points);
        record(&mut self.bytes, 0x11, 0, &[]);
        self
    }

    pub(crate) fn text(mut self, layer: (u16, u16), at: Point, text: &str) -> Self {
        record(&mut self.bytes, 0x0C, 0, &[]);
        short(&mut self.bytes, 0x0D, layer.0);
        short(&mut self.bytes, 0x16, layer.1);
        places(&mut self.bytes, &[at]);
        record(&mut self.bytes, 0x19, 6, text.as_bytes());
        record(&mut self.bytes, 0x11, 0, &[]);
        self
    }

    /// A copy of another cell. `turn` is the eight bytes of an angle in degrees.
    pub(crate) fn copy(mut self, cell: &str, mirrored: bool, turn: [u8; 8], at: Point) -> Self {
        record(&mut self.bytes, 0x0A, 0, &[]);
        record(&mut self.bytes, 0x12, 6, cell.as_bytes());
        record(&mut self.bytes, 0x1A, 1, &[u8::from(mirrored) << 7, 0]);
        record(&mut self.bytes, 0x1C, 5, &turn);
        places(&mut self.bytes, &[at]);
        record(&mut self.bytes, 0x11, 0, &[]);
        self
    }

    /// Columns and rows of a cell from `at`, with a distance to the right and one up.
    pub(crate) fn array(mut self, cell: &str, counts: [u16; 2], at: Point, steps: Point) -> Self {
        record(&mut self.bytes, 0x0B, 0, &[]);
        record(&mut self.bytes, 0x12, 6, cell.as_bytes());
        let both: Vec<u8> = counts.iter().flat_map(|count| count.to_be_bytes()).collect();
        record(&mut self.bytes, 0x13, 2, &both);
        let ends = [0, 1].map(|axis: usize| at[axis] + i32::from(counts[axis]) * steps[axis]);
        places(&mut self.bytes, &[at, [ends[0], at[1]], [at[0], ends[1]]]);
        record(&mut self.bytes, 0x11, 0, &[]);
        self
    }
}

/// Angles as GDSII writes them: 0, 45, 90 and 180 degrees.
pub(crate) const NO_TURN: [u8; 8] = [0; 8];
pub(crate) const EIGHTH: [u8; 8] = [0x42, 0x2D, 0, 0, 0, 0, 0, 0];
pub(crate) const QUARTER: [u8; 8] = [0x42, 0x5A, 0, 0, 0, 0, 0, 0];
pub(crate) const HALF: [u8; 8] = [0x42, 0xB4, 0, 0, 0, 0, 0, 0];

/// A whole file with these cells.
pub(crate) fn file(cells: Vec<Cell>) -> Vec<u8> {
    let mut out = Vec::new();
    short(&mut out, 0x00, 600);
    record(&mut out, 0x01, 2, &[0; 24]);
    record(&mut out, 0x02, 6, b"OHMIC");
    // 0.001 user units and 1e-9 metres in a unit of the file.
    let units = [
        [0x3E, 0x41, 0x89, 0x37, 0x4B, 0xC6, 0xA7, 0xF0],
        [0x39, 0x44, 0xB8, 0x2F, 0xA0, 0x9B, 0x5A, 0x54],
    ];
    record(&mut out, 0x03, 5, &units.concat());
    for cell in cells {
        out.extend(cell.bytes);
        record(&mut out, 0x07, 0, &[]);
    }
    record(&mut out, 0x04, 0, &[]);
    out
}

pub(crate) fn try_find(
    process: &str,
    cells: Vec<Cell>,
    options: &Options,
) -> Result<Extraction, Vec<Problem>> {
    try_find_with(process, &[], cells, options)
}

/// With options of the process.
pub(crate) fn try_find_with(
    process: &str,
    choices: &[(&str, &str)],
    cells: Vec<Cell>,
    options: &Options,
) -> Result<Extraction, Vec<Problem>> {
    let layout = Layout::read(&file(cells)).unwrap();
    let text = Rules::text_of(process).unwrap_or(process);
    let choices: Vec<_> =
        choices.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    let rules = Rules::read(SourceId(0), text, &choices).unwrap();
    extract(&layout, &rules, options)
}

/// The devices of a cell without their places, one in a line, and the warnings.
pub(crate) fn find(process: &str, cells: Vec<Cell>) -> (Vec<String>, Vec<String>) {
    let found = try_find(process, cells, &Options::default()).unwrap();
    let warnings = found.warnings.iter().map(ToString::to_string).collect();
    (lines(&found), warnings)
}

pub(crate) fn lines(found: &Extraction) -> Vec<String> {
    let devices = found.devices.iter().map(|device| {
        let nets: Vec<_> = device.nets.iter().map(|&net| &found.nets[net][..]).collect();
        let sizes: Vec<_> =
            device.sizes.iter().map(|(name, value)| format!("{name}={value}")).collect();
        let model = device.model.trim_start_matches("sky130_fd_pr__");
        format!("{model}: {} {}", nets.join(" "), sizes.join(" "))
    });
    devices.collect()
}

/// The messages of a layout that cannot be read.
pub(crate) fn errors(process: &str, cells: Vec<Cell>) -> String {
    let problems = try_find(process, cells, &Options::default()).unwrap_err();
    problems.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
}
