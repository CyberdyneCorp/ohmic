//! What a layout file says: cells with shapes, texts and other cells.

use std::collections::HashMap;
use std::io::Read as _;

use crate::{gds, oasis};

/// A corner of a shape, in units of the file.
pub(crate) type Point = [i64; 2];

/// A layer and its data type, such as 68/20.
pub(crate) type LayerNumber = (u16, u16);

/// Coordinates beyond this would overflow later. It is half a metre at 1 nm.
pub(crate) const FAR: i64 = 1 << 29;

/// A filled outline. Its corners end at `end` in the points of its cell, without the first one
/// again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) layer: LayerNumber,
    end: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Text {
    pub(crate) layer: LayerNumber,
    pub(crate) at: Point,
    pub(crate) text: String,
}

/// Copies in columns and rows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    pub(crate) counts: [u32; 2],
    /// Where the copies behind the last column and the last row would be.
    pub(crate) ends: [Point; 2],
}

/// One or many copies of another cell.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reference {
    /// The number of the cell in the layout.
    pub(crate) cell: u32,
    pub(crate) mirrored: bool,
    pub(crate) scale: f64,
    /// In degrees, against the clock.
    pub(crate) angle: f64,
    pub(crate) at: Point,
    pub(crate) grid: Option<Box<Grid>>,
}

/// A chip has millions of shapes, so those of a cell share one list of corners.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cell {
    pub(crate) name: String,
    points: Vec<[i32; 2]>,
    drawn: Vec<Drawn>,
    pub(crate) texts: Vec<Text>,
    pub(crate) references: Vec<Reference>,
}

impl Cell {
    pub(crate) fn draw(&mut self, layer: LayerNumber, points: &[Point]) -> Result<(), String> {
        for &point in points {
            self.points.push(self.near(point)?.map(|value| value as i32));
        }
        let end = u32::try_from(self.points.len())
            .map_err(|_| format!("the shapes of `{}` have too many corners", self.name))?;
        self.drawn.push(Drawn { layer, end });
        Ok(())
    }

    /// A place, if it is not too far from the origin.
    pub(crate) fn near(&self, point: Point) -> Result<Point, String> {
        if point.iter().any(|value| value.abs() > FAR) {
            return Err(format!("a shape of `{}` is too far from its origin", self.name));
        }
        Ok(point)
    }

    /// How many shapes it has itself.
    pub(crate) fn len(&self) -> usize {
        self.drawn.len()
    }

    /// The layer and the corners of a shape.
    pub(crate) fn shape(&self, at: usize) -> (LayerNumber, &[[i32; 2]]) {
        let first = at.checked_sub(1).map_or(0, |before| self.drawn[before].end as usize);
        let Drawn { layer, end } = self.drawn[at];
        (layer, &self.points[first..end as usize])
    }
}

/// A layout with all its cells.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The length of one unit in metres.
    pub(crate) unit: f64,
    /// Every cell that is defined or used. One that is only used has no name here.
    pub(crate) cells: Vec<Option<Cell>>,
    /// The numbers of the cells.
    names: HashMap<String, u32>,
}

impl Layout {
    /// Whether a file begins like a layout in GDSII or OASIS.
    pub fn is_layout(bytes: &[u8]) -> bool {
        gds::is_gds(bytes) || bytes.starts_with(oasis::MAGIC)
    }

    /// Reads a file. The error says what is wrong with it.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let layout = if bytes.starts_with(oasis::MAGIC) {
            oasis::read(bytes)?
        } else if gds::is_gds(bytes) {
            gds::read(bytes)?
        } else {
            return Err("the file is no layout in GDSII or OASIS".into());
        };
        if layout.unit <= 0.0 || !layout.unit.is_finite() {
            return Err("the file does not say how long its unit is".into());
        }
        Ok(layout)
    }

    pub(crate) fn empty() -> Self {
        Self { unit: 0.0, cells: Vec::new(), names: HashMap::new() }
    }

    /// The number of the cell with a name, which may be defined later.
    pub(crate) fn number(&mut self, name: &str) -> u32 {
        if let Some(&number) = self.names.get(name) {
            return number;
        }
        let number = self.cells.len() as u32;
        self.names.insert(name.to_owned(), number);
        self.cells.push(None);
        number
    }

    pub(crate) fn define(&mut self, cell: Cell) -> Result<(), String> {
        let number = self.number(&cell.name) as usize;
        if self.cells[number].is_some() {
            return Err(format!("the file has two cells `{}`", cell.name));
        }
        self.cells[number] = Some(cell);
        Ok(())
    }

    /// The number of a cell that the file defines. Large and small letters are the same if no
    /// cell has exactly this name.
    pub(crate) fn find(&self, name: &str) -> Option<u32> {
        let is_defined = |number: &u32| self.cells[*number as usize].is_some();
        let same = |cell: &Option<Cell>| {
            cell.as_ref().is_some_and(|cell| cell.name.eq_ignore_ascii_case(name))
        };
        let exact = self.names.get(name).copied().filter(is_defined);
        exact.or_else(|| self.cells.iter().position(same).map(|number| number as u32))
    }

    /// The name of a cell, which the file may only use.
    pub(crate) fn name_of(&self, number: u32) -> &str {
        if let Some(cell) = &self.cells[number as usize] {
            return &cell.name;
        }
        self.names.iter().find(|(_, own)| **own == number).map_or("", |(name, _)| name)
    }

    /// The cells that no other cell uses, without the one in which KLayout keeps its notes.
    pub fn tops(&self) -> Vec<&str> {
        let mut is_used = vec![false; self.cells.len()];
        for reference in self.cells.iter().flatten().flat_map(|cell| &cell.references) {
            is_used[reference.cell as usize] = true;
        }
        let unused = self.cells.iter().zip(is_used).filter(|(_, is_used)| !is_used);
        unused
            .filter_map(|(cell, _)| cell.as_ref())
            .map(|cell| &cell.name[..])
            .filter(|&name| name != "$$$CONTEXT_INFO$$$")
            .collect()
    }
}

/// The content of a file that may be compressed with gzip.
pub fn unpacked(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if !bytes.starts_with(&[0x1F, 0x8B]) {
        return Ok(bytes);
    }
    let mut content = Vec::new();
    flate2::read::MultiGzDecoder::new(&bytes[..])
        .read_to_end(&mut content)
        .map_err(|error| format!("the file cannot be unpacked: {error}"))?;
    Ok(content)
}

/// A line with a width.
pub(crate) struct Path<'a> {
    pub(crate) points: &'a [Point],
    pub(crate) width: f64,
    /// How far it goes beyond its first and its last point.
    pub(crate) longer: [f64; 2],
    pub(crate) is_round: bool,
}

/// The largest mitre, which is that of a turn by 135 degrees. Sharper turns are cut.
const LARGEST_MITRE: f64 = 2.5;

/// A path as one outline for each of its straight parts. Neighbours share the corners of their
/// mitre, so that no gap is left between them.
pub(crate) fn outlines(path: &Path) -> Vec<Vec<Point>> {
    let half = path.width / 2.0;
    let mut points = path.points.to_vec();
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
    let longer = path.longer;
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
        let is_round = path.is_round;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn path(points: &[Point], path_type: u16) -> Vec<Vec<Point>> {
        let longer = if path_type == 2 { [10.0; 2] } else { [0.0; 2] };
        outlines(&Path { points, width: 20.0, longer, is_round: path_type == 1 })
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
    fn packed_files_are_unpacked() {
        use std::io::Write as _;
        let mut packer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        packer.write_all(b"* netlist").unwrap();
        let packed = packer.finish().unwrap();
        assert_eq!(unpacked(packed.clone()).unwrap(), b"* netlist");
        assert_eq!(unpacked(b"* netlist".to_vec()).unwrap(), b"* netlist");
        assert!(unpacked(packed[..12].to_vec()).unwrap_err().contains("cannot be unpacked"));
    }
}
