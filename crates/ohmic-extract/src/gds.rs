//! Reads GDSII, the format in which layouts are sent to a foundry.

use std::collections::HashMap;

/// A corner of a shape, in units of the file.
pub(crate) type Point = [i64; 2];

/// A layer and its data type, such as 68/20.
pub(crate) type LayerNumber = (u16, u16);

/// Coordinates beyond this would overflow later. It is half a metre at 1 nm.
pub(crate) const FAR: i64 = 1 << 29;

/// A filled outline without its first point at the end.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Polygon {
    pub(crate) layer: LayerNumber,
    pub(crate) points: Vec<Point>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Text {
    pub(crate) layer: LayerNumber,
    pub(crate) at: Point,
    pub(crate) text: String,
}

/// One or many copies of another cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reference {
    pub(crate) cell: String,
    pub(crate) mirrored: bool,
    pub(crate) scale: f64,
    /// In degrees, against the clock.
    pub(crate) angle: f64,
    pub(crate) at: Point,
    pub(crate) counts: [u16; 2],
    /// Where the copies behind the last column and the last row would be.
    pub(crate) ends: [Point; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    pub(crate) name: String,
    pub(crate) polygons: Vec<Polygon>,
    pub(crate) texts: Vec<Text>,
    pub(crate) references: Vec<Reference>,
}

/// A layout with all its cells.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The length of one unit in metres.
    pub(crate) unit: f64,
    pub(crate) cells: Vec<Cell>,
    pub(crate) places: HashMap<String, usize>,
}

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

    fn add_to(mut self, kind: u8, cell: &mut Cell) -> Result<(), String> {
        let layer = (self.layer, self.datatype);
        if self.points.iter().flatten().any(|value| value.abs() > FAR) {
            return Err(format!("a shape of `{}` is too far from its origin", cell.name));
        }
        let first = self.points.first().copied();
        match kind {
            kind::BOUNDARY | kind::BOX => {
                if self.points.len() > 1 && self.points.last().copied() == first {
                    self.points.pop();
                }
                cell.polygons.push(Polygon { layer, points: self.points });
            }
            kind::PATH => {
                let outlines = outlines(&self);
                cell.polygons.extend(outlines.into_iter().map(|points| Polygon { layer, points }));
            }
            kind::TEXT => {
                let at = first.ok_or("a text has no place")?;
                cell.texts.push(Text { layer, at, text: self.text });
            }
            kind::SREF | kind::AREF => {
                let at = first.ok_or("a reference has no place")?;
                let (counts, ends) = match (kind, &self.points[1..]) {
                    (kind::SREF, _) => ([1, 1], [at, at]),
                    (_, &[column, row, ..]) => (self.counts, [column, row]),
                    _ => return Err("an array of cells has no size".into()),
                };
                cell.references.push(Reference {
                    cell: self.name,
                    mirrored: self.mirrored,
                    scale: self.scale.unwrap_or(1.0),
                    angle: self.angle,
                    at,
                    counts,
                    ends,
                });
            }
            _ => {}
        }
        Ok(())
    }
}

/// The largest mitre, which is that of a turn by 135 degrees. Sharper turns are cut.
const LARGEST_MITRE: f64 = 2.5;

/// A path as one outline for each of its straight parts. Neighbours share the corners of their
/// mitre, so that no gap is left between them.
fn outlines(path: &Element) -> Vec<Vec<Point>> {
    let half = path.width.abs() as f64 / 2.0;
    let mut points = path.points.clone();
    points.dedup();
    if half == 0.0 || points.len() < 2 {
        return Vec::new();
    }
    let directions: Vec<[f64; 2]> = points
        .windows(2)
        .map(|pair| {
            let [dx, dy] = [0, 1].map(|axis: usize| (pair[1][axis] - pair[0][axis]) as f64);
            [dx / dx.hypot(dy), dy / dx.hypot(dy)]
        })
        .collect();
    let longer = match path.path_type {
        2 => [half, half],
        4 => path.extensions.map(|length| length as f64),
        _ => [0.0, 0.0],
    };
    // How far the right side goes beyond each inner corner; the left side goes back as far.
    let mitres = directions.windows(2).map(|pair| {
        let [[ax, ay], [bx, by]] = [pair[0], pair[1]];
        let tangent = (ax * by - ay * bx) / (1.0 + ax * bx + ay * by).max(1e-9);
        half * tangent.clamp(-LARGEST_MITRE, LARGEST_MITRE)
    });
    let mitres: Vec<f64> = mitres.collect();
    let part = |(at, &[dx, dy]): (usize, &[f64; 2])| {
        // Pairs of a distance along the part and one to its left.
        let mut corners = Vec::with_capacity(4);
        let beyond = mitres.get(at).copied();
        let end = beyond.map_or([longer[1]; 2], |mitre| [mitre, -mitre]);
        let before = at.checked_sub(1).map(|before| mitres[before]);
        let start = before.map_or([-longer[0]; 2], |mitre| [mitre, -mitre]);
        let is_round = path.path_type == 1;
        let slant = half * std::f64::consts::FRAC_1_SQRT_2;
        let cap = [[slant, -slant], [half, 0.0], [slant, slant]];
        corners.push((at + 1, [end[0], -half]));
        if is_round && beyond.is_none() {
            corners.extend(cap.map(|corner| (at + 1, corner)));
        }
        corners.push((at + 1, [end[1], half]));
        corners.push((at, [start[0], half]));
        if is_round && before.is_none() {
            corners.extend(cap.map(|[along, left]| (at, [-along, -left])));
        }
        corners.push((at, [start[1], -half]));
        let place = |(point, [along, left]): (usize, [f64; 2])| {
            let [x, y] = points[point].map(|value| value as f64);
            [x + along * dx - left * dy, y + along * dy + left * dx]
                .map(|value| value.round() as i64)
        };
        corners.into_iter().map(place).collect()
    };
    directions.iter().enumerate().map(part).collect()
}

impl Layout {
    /// Whether a file begins like GDSII.
    pub fn is_gds(bytes: &[u8]) -> bool {
        bytes.len() > 4 && bytes[0] == 0 && bytes[2..4] == [kind::HEADER, 2]
    }

    /// Reads a file. The error says what is wrong with it.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if bytes.starts_with(&[0x1F, 0x8B]) {
            return Err("the file is compressed; unpack it with `gunzip` first".into());
        }
        if !Self::is_gds(bytes) {
            return Err("the file is not GDSII".into());
        }
        let mut records = Records { bytes, at: 0 };
        let mut layout = Self { unit: 0.0, cells: Vec::new(), places: HashMap::new() };
        loop {
            let (kind, data) = records.next()?;
            match kind {
                kind::ENDLIB => break,
                kind::UNITS => layout.unit = reals(data).nth(1).unwrap_or(0.0),
                kind::BGNSTR => {
                    let cell = read_cell(&mut records)?;
                    let at = layout.cells.len();
                    if layout.places.insert(cell.name.clone(), at).is_some() {
                        return Err(format!("the file has two cells `{}`", cell.name));
                    }
                    layout.cells.push(cell);
                }
                _ => {}
            }
        }
        if layout.unit <= 0.0 || !layout.unit.is_finite() {
            return Err("the file does not say how long its unit is".into());
        }
        Ok(layout)
    }

    /// The cells that no other cell uses, without the one in which KLayout keeps its notes.
    pub fn tops(&self) -> Vec<&str> {
        let used: std::collections::HashSet<&str> =
            self.cells.iter().flat_map(|cell| &cell.references).map(|to| &to.cell[..]).collect();
        self.cells
            .iter()
            .map(|cell| &cell.name[..])
            .filter(|&name| !used.contains(name) && name != "$$$CONTEXT_INFO$$$")
            .collect()
    }
}

fn read_cell(records: &mut Records) -> Result<Cell, String> {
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
            | kind::BOX => Element::read(records)?.add_to(kind, &mut cell)?,
            kind::BGNSTR | kind::ENDLIB => return Err(format!("`{}` has no end", cell.name)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(points: &[Point], path_type: u16) -> Vec<Vec<Point>> {
        outlines(&Element { points: points.to_vec(), width: 20, path_type, ..Element::default() })
    }

    #[test]
    fn the_parts_of_a_path_share_their_corners() {
        let parts = path(&[[0, 0], [100, 0], [100, 50]], 0);
        assert_eq!(parts[0], [[110, -10], [90, 10], [0, 10], [0, -10]]);
        assert_eq!(parts[1], [[110, 50], [90, 50], [90, 10], [110, -10]]);
        let turned = path(&[[100, 50], [100, 0], [0, 0]], 2);
        assert_eq!(turned[0], [[90, 10], [110, -10], [110, 60], [90, 60]]);
        assert_eq!(turned[1], [[-10, 10], [-10, -10], [110, -10], [90, 10]]);
    }

    #[test]
    fn round_ends_are_octagons() {
        let parts = path(&[[0, 0], [100, 0]], 1);
        assert_eq!(parts[0].len(), 10);
        assert!(parts[0].contains(&[110, 0]) && parts[0].contains(&[-7, 7]));
    }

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
            (&b"* netlist"[..], "not GDSII"),
            (&[0x1F, 0x8B, 8, 0, 0], "gunzip"),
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
