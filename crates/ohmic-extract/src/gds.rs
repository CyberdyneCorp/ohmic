//! Reads GDSII, the format in which most layouts are sent to a foundry.

use crate::layout::{Cell, Grid, Layout, Path, Point, Reference, Text, outlines};

mod kind {
    pub(super) const HEADER: u8 = 0x00;
    pub(super) const UNITS: u8 = 0x03;
    pub(super) const ENDLIB: u8 = 0x04;
    pub(super) const BGNSTR: u8 = 0x05;
    pub(super) const STRNAME: u8 = 0x06;
    pub(super) const ENDSTR: u8 = 0x07;
    pub(super) const BOUNDARY: u8 = 0x08;
    pub(super) const PATH: u8 = 0x09;
    pub(super) const SREF: u8 = 0x0A;
    pub(super) const AREF: u8 = 0x0B;
    pub(super) const TEXT: u8 = 0x0C;
    pub(super) const LAYER: u8 = 0x0D;
    pub(super) const DATATYPE: u8 = 0x0E;
    pub(super) const WIDTH: u8 = 0x0F;
    pub(super) const XY: u8 = 0x10;
    pub(super) const ENDEL: u8 = 0x11;
    pub(super) const SNAME: u8 = 0x12;
    pub(super) const COLROW: u8 = 0x13;
    pub(super) const NODE: u8 = 0x15;
    pub(super) const TEXTTYPE: u8 = 0x16;
    pub(super) const STRING: u8 = 0x19;
    pub(super) const STRANS: u8 = 0x1A;
    pub(super) const MAG: u8 = 0x1B;
    pub(super) const ANGLE: u8 = 0x1C;
    pub(super) const PATHTYPE: u8 = 0x21;
    pub(super) const BOX: u8 = 0x2D;
    pub(super) const BOXTYPE: u8 = 0x2E;
    pub(super) const BGNEXTN: u8 = 0x30;
    pub(super) const ENDEXTN: u8 = 0x31;
}

/// One record: its kind and its data.
type Record<'a> = (u8, &'a [u8]);

struct Records<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Records<'a> {
    fn next(&mut self) -> Result<Record<'a>, String> {
        let rest = &self.bytes[self.at..];
        let cut = || format!("the file ends too early, at byte {}", self.at);
        let head = rest.first_chunk::<4>().ok_or_else(cut)?;
        let length = usize::from(u16::from_be_bytes([head[0], head[1]]));
        if length < 4 {
            return Err(format!("byte {} should begin a record of GDSII", self.at));
        }
        let data = rest.get(4..length).ok_or_else(cut)?;
        self.at += length;
        Ok((head[2], data))
    }
}

fn shorts(data: &[u8]) -> impl Iterator<Item = u16> + '_ {
    data.as_chunks::<2>().0.iter().map(|&pair| u16::from_be_bytes(pair))
}

fn longs(data: &[u8]) -> impl Iterator<Item = i64> + '_ {
    data.as_chunks::<4>().0.iter().map(|&bytes| i64::from(i32::from_be_bytes(bytes)))
}

/// Numbers of GDSII have a sign, seven bits of an exponent to the base 16, and 56 bits.
fn reals(data: &[u8]) -> impl Iterator<Item = f64> + '_ {
    data.as_chunks::<8>().0.iter().map(|&bytes| {
        let bits = u64::from_be_bytes(bytes);
        let exponent = ((bits >> 56) & 0x7F) as i32 - 64;
        let value = (bits & 0x00FF_FFFF_FFFF_FFFF) as f64 / 2_f64.powi(56) * 16_f64.powi(exponent);
        if bits >> 63 == 1 { -value } else { value }
    })
}

fn text(data: &[u8]) -> String {
    let end = data.iter().position(|&byte| byte == 0).unwrap_or(data.len());
    String::from_utf8_lossy(&data[..end]).into_owned()
}

/// What the records of an element say.
#[derive(Default)]
struct Element {
    layer: u16,
    datatype: u16,
    points: Vec<Point>,
    width: i64,
    path_type: u16,
    extensions: [i64; 2],
    name: String,
    text: String,
    mirrored: bool,
    scale: Option<f64>,
    angle: f64,
    counts: [u16; 2],
}

impl Element {
    fn read(records: &mut Records) -> Result<Self, String> {
        let mut element = Self::default();
        loop {
            let (kind, data) = records.next()?;
            let short = || shorts(data).next().unwrap_or(0);
            let long = || longs(data).next().unwrap_or(0);
            match kind {
                kind::ENDEL => return Ok(element),
                kind::LAYER => element.layer = short(),
                kind::DATATYPE | kind::TEXTTYPE | kind::BOXTYPE => element.datatype = short(),
                // Large outlines are spread over several records.
                kind::XY => {
                    let numbers: Vec<i64> = longs(data).collect();
                    element.points.extend(numbers.as_chunks::<2>().0);
                }
                kind::WIDTH => element.width = long(),
                kind::PATHTYPE => element.path_type = short(),
                kind::BGNEXTN => element.extensions[0] = long(),
                kind::ENDEXTN => element.extensions[1] = long(),
                kind::SNAME => element.name = text(data),
                kind::STRING => element.text = text(data),
                kind::STRANS => element.mirrored = short() & 0x8000 != 0,
                kind::MAG => element.scale = reals(data).next(),
                kind::ANGLE => element.angle = reals(data).next().unwrap_or(0.0),
                kind::COLROW => {
                    let mut counts = shorts(data);
                    element.counts = [counts.next().unwrap_or(0), counts.next().unwrap_or(0)];
                }
                kind::ENDSTR | kind::ENDLIB => return Err("an element has no end".into()),
                _ => {}
            }
        }
    }

    fn add_to(mut self, kind: u8, cell: &mut Cell, layout: &mut Layout) -> Result<(), String> {
        let layer = (self.layer, self.datatype);
        for &point in &self.points {
            cell.near(point)?;
        }
        let first = self.points.first().copied();
        match kind {
            kind::BOUNDARY | kind::BOX => {
                if self.points.len() > 1 && self.points.last().copied() == first {
                    self.points.pop();
                }
                cell.draw(layer, &self.points)?;
            }
            kind::PATH => {
                let width = self.width.abs() as f64;
                let longer = match self.path_type {
                    2 => [width / 2.0; 2],
                    4 => self.extensions.map(|length| length as f64),
                    _ => [0.0; 2],
                };
                let is_round = self.path_type == 1;
                for outline in outlines(&Path { points: &self.points, width, longer, is_round }) {
                    cell.draw(layer, &outline)?;
                }
            }
            kind::TEXT => {
                let at = first.ok_or("a text has no place")?;
                cell.texts.push(Text { layer, at, text: self.text });
            }
            kind::SREF | kind::AREF => {
                let at = first.ok_or("a reference has no place")?;
                let grid = match (kind, &self.points[1..]) {
                    (kind::SREF, _) => None,
                    (_, &[column, row, ..]) => {
                        let counts = self.counts.map(u32::from);
                        Some(Box::new(Grid { counts, ends: [column, row] }))
                    }
                    _ => return Err("an array of cells has no size".into()),
                };
                cell.references.push(Reference {
                    cell: layout.number(&self.name),
                    mirrored: self.mirrored,
                    scale: self.scale.unwrap_or(1.0),
                    angle: self.angle,
                    at,
                    grid,
                });
            }
            _ => {}
        }
        Ok(())
    }
}

/// Whether a file begins like GDSII.
pub(crate) fn is_gds(bytes: &[u8]) -> bool {
    bytes.len() > 4 && bytes[0] == 0 && bytes[2..4] == [kind::HEADER, 2]
}

pub(crate) fn read(bytes: &[u8]) -> Result<Layout, String> {
    let mut records = Records { bytes, at: 0 };
    let mut layout = Layout::empty();
    loop {
        let (kind, data) = records.next()?;
        match kind {
            kind::ENDLIB => return Ok(layout),
            kind::UNITS => layout.unit = reals(data).nth(1).unwrap_or(0.0),
            kind::BGNSTR => {
                let cell = read_cell(&mut records, &mut layout)?;
                layout.define(cell)?;
            }
            _ => {}
        }
    }
}

fn read_cell(records: &mut Records, layout: &mut Layout) -> Result<Cell, String> {
    let mut cell = Cell::default();
    loop {
        let (kind, data) = records.next()?;
        match kind {
            kind::ENDSTR => return Ok(cell),
            kind::STRNAME => cell.name = text(data),
            kind::BOUNDARY
            | kind::PATH
            | kind::SREF
            | kind::AREF
            | kind::TEXT
            | kind::NODE
            | kind::BOX => Element::read(records)?.add_to(kind, &mut cell, layout)?,
            kind::BGNSTR | kind::ENDLIB => return Err(format!("`{}` has no end", cell.name)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_of_gdsii_are_read() {
        let thousandth = [0x3E, 0x41, 0x89, 0x37, 0x4B, 0xC6, 0xA7, 0xF0];
        let value = reals(&thousandth).next().unwrap();
        assert!((value - 1e-3).abs() < 1e-15);
        assert_eq!(reals(&[0xC1, 0x10, 0, 0, 0, 0, 0, 0]).next(), Some(-1.0));
    }

    #[test]
    fn broken_files_are_errors() {
        let begin = [0, 6, 0, 2, 0, 5];
        for (bytes, part) in [
            (&b"* netlist"[..], "no layout in GDSII or OASIS"),
            (&begin, "ends too early"),
            (&[&begin[..], &[0, 0, 0, 0]].concat(), "should begin a record"),
            (&[&begin[..], &[0, 4, 4, 0]].concat(), "how long its unit"),
            (&[&begin[..], &[0, 4, 5, 0, 0, 4, 4, 0]].concat(), "no end"),
        ] {
            let error = Layout::read(bytes).unwrap_err();
            assert!(error.contains(part), "{error}");
        }
    }
}
