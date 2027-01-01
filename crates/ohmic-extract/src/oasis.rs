//! Reads OASIS (SEMI P39), a smaller format for layouts than GDSII.
//!
//! A record leaves out what is the same as in the record before it, and says at once where all
//! copies of a shape are. Parts of a file can be compressed.

use std::collections::HashMap;
use std::io::Read as _;

use crate::layout::{Cell, FAR, Grid, LayerNumber, Layout, Path, Point, Reference, Text, outlines};

pub(crate) const MAGIC: &[u8] = b"%SEMI-OASIS\r\n";

/// More copies of one shape than this are an error in the file.
const MAX_COPIES: u64 = 1 << 24;

mod kind {
    pub(super) const PAD: u64 = 0;
    pub(super) const START: u64 = 1;
    pub(super) const END: u64 = 2;
    /// The names of cells. The second kind of each name is followed by its number.
    pub(super) const CELL_NAMES: [u64; 2] = [3, 4];
    pub(super) const TEXT_STRINGS: [u64; 2] = [5, 6];
    pub(super) const PROPERTY_NAMES: [u64; 2] = [7, 8];
    pub(super) const PROPERTY_STRINGS: [u64; 2] = [9, 10];
    pub(super) const LAYER_NAMES: [u64; 2] = [11, 12];
    pub(super) const CELL_BY_NUMBER: u64 = 13;
    pub(super) const CELL_BY_NAME: u64 = 14;
    pub(super) const XY_ABSOLUTE: u64 = 15;
    pub(super) const XY_RELATIVE: u64 = 16;
    pub(super) const PLACEMENT: u64 = 17;
    /// With any scale and angle.
    pub(super) const TURNED_PLACEMENT: u64 = 18;
    pub(super) const TEXT: u64 = 19;
    pub(super) const RECTANGLE: u64 = 20;
    pub(super) const POLYGON: u64 = 21;
    pub(super) const PATH: u64 = 22;
    /// With two slanted sides, or with only the first or the second one.
    pub(super) const TRAPEZOIDS: [u64; 3] = [23, 24, 25];
    /// One of 26 usual forms.
    pub(super) const COMPACT_TRAPEZOID: u64 = 26;
    pub(super) const CIRCLE: u64 = 27;
    pub(super) const PROPERTY: u64 = 28;
    pub(super) const SAME_PROPERTY: u64 = 29;
    pub(super) const OWN_NAMES: [u64; 2] = [30, 31];
    pub(super) const OWN_ELEMENT: u64 = 32;
    pub(super) const COMPRESSED: u64 = 34;
}

/// The bits that say what follows in the record of a shape.
mod has {
    pub(super) const LAYER: u8 = 0x01;
    pub(super) const DATATYPE: u8 = 0x02;
    pub(super) const COPIES: u8 = 0x04;
    pub(super) const Y: u8 = 0x08;
    pub(super) const X: u8 = 0x10;
    /// The corners of a polygon or path, the height of others, or the radius of a circle.
    pub(super) const FORM: u8 = 0x20;
    pub(super) const WIDTH: u8 = 0x40;
    /// What only some shapes have.
    pub(super) const OWN: u8 = 0x80;
}

/// A value, if no sum of such values can overflow.
fn near(value: i64) -> Result<i64, String> {
    if value.abs() > 4 * FAR {
        return Err("a shape is too far from its origin".into());
    }
    Ok(value)
}

fn sum(a: Point, b: Point) -> Result<Point, String> {
    Ok([near(a[0] + b[0])?, near(a[1] + b[1])?])
}

/// East, north, west, south, and the four directions between them.
const DIRECTIONS: [Point; 8] =
    [[1, 0], [0, 1], [-1, 0], [0, -1], [1, 1], [-1, 1], [-1, -1], [1, -1]];

/// The bytes of a file, or of a compressed part of it.
struct Input<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Input<'a> {
    fn take(&mut self, count: u64) -> Result<&'a [u8], String> {
        let rest = &self.bytes[self.at..];
        let taken = usize::try_from(count).ok().and_then(|count| rest.get(..count));
        let taken = taken.ok_or("the file ends too early")?;
        self.at += taken.len();
        Ok(taken)
    }

    fn byte(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    /// Seven bits in each byte, the lowest ones first.
    fn number(&mut self) -> Result<u64, String> {
        let mut number = 0;
        for shift in (0..63).step_by(7) {
            let byte = self.byte()?;
            number |= u64::from(byte & 0x7F) << shift;
            if byte & 0x80 == 0 {
                return Ok(number);
            }
        }
        Err("a number in the file is too large".into())
    }

    fn length(&mut self) -> Result<i64, String> {
        let number = self.number()?;
        near(i64::try_from(number).unwrap_or(i64::MAX))
    }

    /// A number whose lowest bit is the sign.
    fn signed(&mut self) -> Result<i64, String> {
        let number = self.number()?;
        let length = near((number >> 1) as i64)?;
        Ok(if number & 1 == 1 { -length } else { length })
    }

    fn real(&mut self) -> Result<f64, String> {
        let kind = self.number()?;
        self.real_of(kind)
    }

    fn real_of(&mut self, kind: u64) -> Result<f64, String> {
        let value = match kind {
            0 | 1 => self.number()? as f64,
            2 | 3 => 1.0 / self.number()? as f64,
            4 | 5 => self.number()? as f64 / self.number()? as f64,
            6 => {
                let bytes = self.take(4)?.first_chunk().copied().unwrap_or_default();
                f64::from(f32::from_le_bytes(bytes))
            }
            7 => f64::from_le_bytes(self.take(8)?.first_chunk().copied().unwrap_or_default()),
            _ => return Err(format!("the file has a number of the unknown kind {kind}")),
        };
        Ok(if matches!(kind, 1 | 3 | 5) { -value } else { value })
    }

    fn string(&mut self) -> Result<String, String> {
        let length = self.number()?;
        Ok(String::from_utf8_lossy(self.take(length)?).into_owned())
    }

    /// A step in one of the first directions, whose number has this many bits.
    fn step(&mut self, bits: u32) -> Result<Point, String> {
        let number = self.number()?;
        let length = near((number >> bits) as i64)?;
        let direction = DIRECTIONS[(number & ((1 << bits) - 1)) as usize];
        Ok(direction.map(|axis| axis * length))
    }

    /// A step in one of eight directions, or in any other.
    fn any_step(&mut self) -> Result<Point, String> {
        let number = self.number()?;
        if number & 1 == 0 {
            let length = near((number >> 4) as i64)?;
            return Ok(DIRECTIONS[((number >> 1) & 7) as usize].map(|axis| axis * length));
        }
        let x = near((number >> 2) as i64)?;
        Ok([if number & 2 == 0 { x } else { -x }, self.signed()?])
    }

    /// The corners of a polygon or path, of which the first one is the origin.
    fn points(&mut self, is_closed: bool) -> Result<Vec<Point>, String> {
        let kind = self.number()?;
        let count = self.number()?;
        let mut points = vec![[0, 0]];
        let (mut at, mut step) = ([0, 0], [0, 0]);
        for number in 0..count {
            step = match kind {
                // Across and up by turns.
                0 | 1 if number % 2 == kind => [self.signed()?, 0],
                0 | 1 => [0, self.signed()?],
                2 => self.step(2)?,
                3 => self.step(3)?,
                4 => self.any_step()?,
                5 => sum(step, self.any_step()?)?,
                _ => return Err(format!("the file has corners of the unknown kind {kind}")),
            };
            at = sum(at, step)?;
            points.push(at);
        }
        // The last corner follows from the others.
        match kind {
            0 if is_closed => points.push([0, at[1]]),
            1 if is_closed => points.push([at[0], 0]),
            _ => {}
        }
        Ok(points)
    }

    fn copies(&mut self, kind: u64) -> Result<Copies, String> {
        let first = self.number()?;
        let count = |number: u64| {
            u32::try_from(number + 2).map_err(|_| "the file has too many copies".to_owned())
        };
        let both = |counts: [u32; 2]| {
            if u64::from(counts[0]) * u64::from(counts[1]) > MAX_COPIES {
                return Err("the file has too many copies of a shape".to_owned());
            }
            Ok(counts)
        };
        let line =
            |count: u32, step: Point| Copies::Grid { counts: [count, 1], steps: [step, [0, 0]] };
        Ok(match kind {
            1 => {
                let counts = both([count(first)?, count(self.number()?)?])?;
                Copies::Grid { counts, steps: [[self.length()?, 0], [0, self.length()?]] }
            }
            2 => line(both([count(first)?, 1])?[0], [self.length()?, 0]),
            3 => line(both([count(first)?, 1])?[0], [0, self.length()?]),
            4..=7 => {
                let grid = if kind % 2 == 1 { self.length()? } else { 1 };
                let is_across = kind < 6;
                self.places(first, |input| {
                    let length = near(input.length()?.saturating_mul(grid))?;
                    Ok(if is_across { [length, 0] } else { [0, length] })
                })?
            }
            8 => {
                let counts = both([count(first)?, count(self.number()?)?])?;
                Copies::Grid { counts, steps: [self.any_step()?, self.any_step()?] }
            }
            9 => line(both([count(first)?, 1])?[0], self.any_step()?),
            10 | 11 => {
                let grid = if kind == 11 { self.length()? } else { 1 };
                self.places(first, |input| {
                    let [x, y] = input.any_step()?.map(|value| value.saturating_mul(grid));
                    Ok([near(x)?, near(y)?])
                })?
            }
            _ => return Err(format!("the file has copies of the unknown kind {kind}")),
        })
    }

    /// The places of copies with any distance.
    fn places(
        &mut self,
        number: u64,
        mut step: impl FnMut(&mut Self) -> Result<Point, String>,
    ) -> Result<Copies, String> {
        let mut places = vec![[0, 0]];
        let mut at = [0, 0];
        for _ in 0..=number {
            at = sum(at, step(self)?)?;
            places.push(at);
        }
        Ok(Copies::Places(places))
    }

    /// Passes over the value of a property.
    fn skip_value(&mut self) -> Result<(), String> {
        match self.number()? {
            kind @ 0..=7 => self.real_of(kind).map(|_| ()),
            8 | 9 | 13..=15 => self.number().map(|_| ()),
            10..=12 => self.skip_string(),
            kind => Err(format!("the file has a property of the unknown kind {kind}")),
        }
    }

    fn skip_string(&mut self) -> Result<(), String> {
        let length = self.number()?;
        self.take(length).map(|_| ())
    }
}

/// Where the copies of a shape are, seen from the first one.
#[derive(Clone, Debug)]
enum Copies {
    Grid { counts: [u32; 2], steps: [Point; 2] },
    Places(Vec<Point>),
}

impl Copies {
    /// All places, if they are not too far away.
    fn places(&self) -> Result<Vec<Point>, String> {
        let (counts, steps) = match self {
            Self::Places(places) => return Ok(places.clone()),
            Self::Grid { counts, steps } => (counts, steps),
        };
        let mut places = Vec::new();
        for row in 0..i64::from(counts[1]) {
            for column in 0..i64::from(counts[0]) {
                let axis = |axis: usize| near(column * steps[0][axis] + row * steps[1][axis]);
                places.push([axis(0)?, axis(1)?]);
            }
        }
        Ok(places)
    }
}

/// A name in the file, or the number of one that can come later.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Name {
    Number(u64),
    Text(String),
}

/// Names with their numbers.
#[derive(Default)]
struct Names {
    known: HashMap<u64, String>,
    next: u64,
}

impl Names {
    fn read(&mut self, input: &mut Input, has_number: bool) -> Result<(), String> {
        let name = input.string()?;
        let number = if has_number { input.number()? } else { self.next };
        self.next += 1;
        self.known.insert(number, name);
        Ok(())
    }

    fn resolve(&self, name: &Name) -> Result<String, String> {
        match name {
            Name::Text(text) => Ok(text.clone()),
            Name::Number(number) => {
                let known = self.known.get(number).cloned();
                known.ok_or_else(|| format!("the file has no name with the number {number}"))
            }
        }
    }
}

/// What a record leaves out if it is the same as before.
#[derive(Default)]
struct Last {
    is_relative: bool,
    layer: Option<u16>,
    datatype: Option<u16>,
    at: Point,
    width: Option<i64>,
    height: Option<i64>,
    polygon: Option<Vec<Point>>,
    path: Option<Vec<Point>>,
    half_width: Option<i64>,
    longer: [Option<i64>; 2],
    trapezoid: Option<u64>,
    radius: Option<i64>,
    text: Option<Name>,
    text_layer: Option<u16>,
    text_type: Option<u16>,
    text_at: Point,
    /// The number of a cell in the list of the reader.
    cell: Option<u32>,
    cell_at: Point,
    copies: Option<Copies>,
}

/// Sets a value if the record has one, and gives the last one.
fn latest<T: Clone>(
    last: &mut Option<T>,
    is_given: bool,
    read: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if is_given {
        *last = Some(read()?);
    }
    last.clone().ok_or_else(|| "a record needs a value that no record before it has".into())
}

fn layer_number(input: &mut Input) -> Result<u16, String> {
    let number = input.number()?;
    u16::try_from(number).map_err(|_| format!("the layer {number} is beyond 65535"))
}

#[derive(Default)]
struct Reader {
    unit: f64,
    /// The cells so far, with the number of their name in `used`.
    cells: Vec<(u32, Cell)>,
    /// The names of cells, in the order in which they are first used.
    used: Vec<Name>,
    numbers: HashMap<Name, u32>,
    cell_names: Names,
    text_names: Names,
    /// Texts whose string can come later: the cell, the text and the number of the string.
    open_texts: Vec<(usize, usize, Name)>,
    last: Last,
}

pub(crate) fn read(bytes: &[u8]) -> Result<Layout, String> {
    let mut reader = Reader::default();
    let mut input = Input { bytes, at: MAGIC.len() };
    let is_whole = reader
        .records(&mut input, false)
        .map_err(|message| format!("{message}, before byte {}", input.at))?;
    if !is_whole {
        return Err("the file ends too early".into());
    }
    reader.finish()
}

impl Reader {
    /// Reads records up to the end of the input, or to the end of the file, and says which it was.
    fn records(&mut self, input: &mut Input, is_packed: bool) -> Result<bool, String> {
        while input.at < input.bytes.len() {
            match input.number()? {
                kind::END if !is_packed => return Ok(true),
                kind::COMPRESSED if !is_packed => {
                    let content = unpacked(input)?;
                    self.records(&mut Input { bytes: &content, at: 0 }, true)?;
                }
                kind => self.record(kind, input)?,
            }
        }
        Ok(false)
    }

    fn record(&mut self, kind: u64, input: &mut Input) -> Result<(), String> {
        match kind {
            kind::PAD | kind::SAME_PROPERTY => Ok(()),
            kind::START => self.start(input),
            _ if kind::CELL_NAMES.contains(&kind) => {
                self.cell_names.read(input, kind == kind::CELL_NAMES[1])
            }
            _ if kind::TEXT_STRINGS.contains(&kind) => {
                self.text_names.read(input, kind == kind::TEXT_STRINGS[1])
            }
            _ if kind::PROPERTY_NAMES.contains(&kind) || kind::PROPERTY_STRINGS.contains(&kind) => {
                Names::default().read(input, kind.is_multiple_of(2))
            }
            _ if kind::LAYER_NAMES.contains(&kind) => skip_layer_name(input),
            _ if kind::OWN_NAMES.contains(&kind) => {
                input.number()?;
                Names::default().read(input, kind == kind::OWN_NAMES[1])
            }
            kind::OWN_ELEMENT => {
                input.number()?;
                input.skip_string()
            }
            kind::PROPERTY => skip_property(input),
            kind::CELL_BY_NUMBER => {
                let name = Name::Number(input.number()?);
                self.begin(name);
                Ok(())
            }
            kind::CELL_BY_NAME => {
                let name = Name::Text(input.string()?);
                self.begin(name);
                Ok(())
            }
            kind::XY_ABSOLUTE | kind::XY_RELATIVE => {
                self.last.is_relative = kind == kind::XY_RELATIVE;
                Ok(())
            }
            kind::PLACEMENT | kind::TURNED_PLACEMENT => self.placement(kind, input),
            kind::TEXT => self.text(input),
            _ => self.shape(kind, input),
        }
    }

    fn start(&mut self, input: &mut Input) -> Result<(), String> {
        let version = input.string()?;
        if version != "1.0" {
            return Err(format!("the file has the unknown version `{version}` of OASIS"));
        }
        self.unit = 1e-6 / input.real()?;
        // Where the tables of names are, which are read in their turn.
        if input.number()? == 0 {
            for _ in 0..12 {
                input.number()?;
            }
        }
        Ok(())
    }

    fn begin(&mut self, name: Name) {
        let number = self.number(name);
        self.cells.push((number, Cell::default()));
        self.last = Last::default();
    }

    /// The number of the name of a cell in the list of used names.
    fn number(&mut self, name: Name) -> u32 {
        let next = self.used.len() as u32;
        *self.numbers.entry(name).or_insert_with_key(|name| {
            self.used.push(name.clone());
            next
        })
    }

    fn cell(&mut self) -> Result<&mut Cell, String> {
        let cell = self.cells.last_mut().map(|(_, cell)| cell);
        cell.ok_or_else(|| "the file has a shape outside of all cells".into())
    }

    /// Reads a place, and that of the copies. The bits say what the record has.
    fn place(
        input: &mut Input,
        last: &mut Point,
        is_relative: bool,
        has: [bool; 2],
    ) -> Result<Point, String> {
        for axis in 0..2 {
            if has[axis] {
                let value = input.signed()?;
                last[axis] = if is_relative { near(last[axis] + value)? } else { value };
            }
        }
        Ok(*last)
    }

    /// Reads where the copies are, if there are any.
    fn read_copies(&mut self, input: &mut Input, has_copies: bool) -> Result<(), String> {
        if has_copies {
            match input.number()? {
                0 if self.last.copies.is_some() => {}
                kind => self.last.copies = Some(input.copies(kind)?),
            }
        }
        Ok(())
    }

    /// The places of a shape and its copies.
    fn places(&self, at: Point, has_copies: bool) -> Result<Vec<Point>, String> {
        match &self.last.copies {
            Some(copies) if has_copies => {
                copies.places()?.into_iter().map(|place| sum(at, place)).collect()
            }
            _ => Ok(vec![at]),
        }
    }

    fn placement(&mut self, kind: u64, input: &mut Input) -> Result<(), String> {
        let info = input.byte()?;
        if info & 0x80 != 0 {
            let name = read_name(input, info & 0x40 != 0)?;
            self.last.cell = Some(self.number(name));
        }
        let (scale, angle) = if kind == kind::PLACEMENT {
            (1.0, f64::from((info >> 1) & 3) * 90.0)
        } else {
            let scale = if info & 4 != 0 { input.real()? } else { 1.0 };
            (scale, if info & 2 != 0 { input.real()? } else { 0.0 })
        };
        let cell = self.last.cell.ok_or("the file places a cell without a name")?;
        let has = [info & 0x20 != 0, info & 0x10 != 0];
        let at = Self::place(input, &mut self.last.cell_at, self.last.is_relative, has)?;
        let has_copies = info & 8 != 0;
        self.read_copies(input, has_copies)?;
        let mirrored = info & 1 != 0;
        let reference = |at, grid| Reference { cell, mirrored, scale, angle, at, grid };
        let found = match &self.last.copies {
            Some(Copies::Grid { counts, steps }) if has_copies => {
                let end = |axis: usize| {
                    let count = i64::from(counts[axis]);
                    let [x, y] = steps[axis].map(|step| step.saturating_mul(count));
                    Ok::<_, String>([
                        near(at[0].saturating_add(x))?,
                        near(at[1].saturating_add(y))?,
                    ])
                };
                let grid = Grid { counts: *counts, ends: [end(0)?, end(1)?] };
                vec![reference(at, Some(Box::new(grid)))]
            }
            _ => {
                let places = self.places(at, has_copies)?;
                places.into_iter().map(|at| reference(at, None)).collect()
            }
        };
        let cell = self.cell()?;
        for reference in found {
            cell.near(reference.at)?;
            cell.references.push(reference);
        }
        Ok(())
    }

    fn text(&mut self, input: &mut Input) -> Result<(), String> {
        let info = input.byte()?;
        let last = &mut self.last;
        let read = || read_name(input, info & 0x20 != 0);
        let text = latest(&mut last.text, info & 0x40 != 0, read)?;
        let layer = latest(&mut last.text_layer, info & 1 != 0, || layer_number(input))?;
        let kind = latest(&mut last.text_type, info & 2 != 0, || layer_number(input))?;
        let has = [info & has::X != 0, info & has::Y != 0];
        let at = Self::place(input, &mut last.text_at, last.is_relative, has)?;
        let has_copies = info & has::COPIES != 0;
        self.read_copies(input, has_copies)?;
        let number = self.cells.len().wrapping_sub(1);
        for at in self.places(at, has_copies)? {
            let cell = self.cell()?;
            cell.near(at)?;
            let (string, open) = match &text {
                Name::Text(text) => (text.clone(), None),
                name => (String::new(), Some(name.clone())),
            };
            let place = cell.texts.len();
            cell.texts.push(Text { layer: (layer, kind), at, text: string });
            self.open_texts.extend(open.map(|name| (number, place, name)));
        }
        Ok(())
    }

    fn shape(&mut self, kind: u64, input: &mut Input) -> Result<(), String> {
        if !(kind::RECTANGLE..=kind::CIRCLE).contains(&kind) {
            return Err(format!("the file has a record of the unknown kind {kind}"));
        }
        let info = input.byte()?;
        let last = &mut self.last;
        let layer = latest(&mut last.layer, info & has::LAYER != 0, || layer_number(input))?;
        let datatype =
            latest(&mut last.datatype, info & has::DATATYPE != 0, || layer_number(input))?;
        let outlines = last.outlines(kind, info, input)?;
        let has = [info & has::X != 0, info & has::Y != 0];
        let at = Self::place(input, &mut last.at, last.is_relative, has)?;
        let has_copies = info & has::COPIES != 0;
        self.read_copies(input, has_copies)?;
        self.draw((layer, datatype), &outlines, &self.places(at, has_copies)?)
    }

    fn draw(
        &mut self,
        layer: LayerNumber,
        outlines: &[Vec<Point>],
        places: &[Point],
    ) -> Result<(), String> {
        let cell = self.cell()?;
        let mut moved = Vec::new();
        for &at in places {
            for outline in outlines {
                moved.clear();
                for &point in outline {
                    moved.push(sum(at, point)?);
                }
                cell.draw(layer, &moved)?;
            }
        }
        Ok(())
    }

    /// Gives all cells and texts their names.
    fn finish(mut self) -> Result<Layout, String> {
        for (cell, text, name) in &self.open_texts {
            self.cells[*cell].1.texts[*text].text = self.text_names.resolve(name)?;
        }
        let mut layout = Layout::empty();
        layout.unit = self.unit;
        let names = self.used.iter().map(|name| self.cell_names.resolve(name));
        let names: Vec<String> = names.collect::<Result<_, _>>()?;
        let numbers: Vec<u32> = names.iter().map(|name| layout.number(name)).collect();
        for (number, mut cell) in self.cells {
            cell.name.clone_from(&names[number as usize]);
            for reference in &mut cell.references {
                reference.cell = numbers[reference.cell as usize];
            }
            layout.define(cell)?;
        }
        Ok(layout)
    }
}

impl Last {
    /// Reads the form of a shape. Its outlines are seen from its place.
    fn outlines(
        &mut self,
        kind: u64,
        info: u8,
        input: &mut Input,
    ) -> Result<Vec<Vec<Point>>, String> {
        let has = |bit: u8| info & bit != 0;
        Ok(match kind {
            kind::POLYGON => {
                vec![latest(&mut self.polygon, has(has::FORM), || input.points(true))?]
            }
            kind::PATH => return self.path(info, input),
            kind::CIRCLE => {
                let radius = latest(&mut self.radius, has(has::FORM), || input.length())?;
                vec![circle(radius)]
            }
            kind::COMPACT_TRAPEZOID => {
                let form = latest(&mut self.trapezoid, has(has::OWN), || input.number())?;
                // Some forms need only one of both lengths.
                if has(has::WIDTH) {
                    self.width = Some(input.length()?);
                }
                if has(has::FORM) {
                    self.height = Some(input.length()?);
                }
                vec![compact_trapezoid(form, self.width, self.height)?]
            }
            _ => {
                let width = latest(&mut self.width, has(has::WIDTH), || input.length())?;
                let is_square = kind == kind::RECTANGLE && has(has::OWN);
                if is_square {
                    self.height = Some(width);
                }
                let height = latest(&mut self.height, has(has::FORM), || input.length())?;
                let mut slant = |is_given: bool| if is_given { input.signed() } else { Ok(0) };
                let slants = [
                    slant(kind::TRAPEZOIDS[..2].contains(&kind))?,
                    slant(kind == kind::TRAPEZOIDS[0] || kind == kind::TRAPEZOIDS[2])?,
                ];
                let is_upright = kind != kind::RECTANGLE && has(has::OWN);
                vec![trapezoid([width, height], slants, is_upright)]
            }
        })
    }

    fn path(&mut self, info: u8, input: &mut Input) -> Result<Vec<Vec<Point>>, String> {
        let half = latest(&mut self.half_width, info & has::WIDTH != 0, || input.length())?;
        if info & has::OWN != 0 {
            let ends = input.number()?;
            for (end, longer) in [(ends >> 2) & 3, ends & 3].into_iter().zip(&mut self.longer) {
                match end {
                    0 => {}
                    1 => *longer = Some(0),
                    2 => *longer = Some(half),
                    _ => *longer = Some(input.signed()?),
                }
            }
        }
        let points = latest(&mut self.path, info & has::FORM != 0, || input.points(false))?;
        let [Some(start), Some(end)] = self.longer else {
            return Err("a path does not say where its ends are".into());
        };
        let longer = [start as f64, end as f64];
        Ok(outlines(&Path { points: &points, width: 2.0 * half as f64, longer, is_round: false }))
    }
}

fn read_name(input: &mut Input, is_number: bool) -> Result<Name, String> {
    Ok(if is_number { Name::Number(input.number()?) } else { Name::Text(input.string()?) })
}

fn skip_layer_name(input: &mut Input) -> Result<(), String> {
    input.skip_string()?;
    // The layers and data types with this name.
    for _ in 0..2 {
        let bounds = match input.number()? {
            0 => 0,
            4 => 2,
            _ => 1,
        };
        for _ in 0..bounds {
            input.number()?;
        }
    }
    Ok(())
}

fn skip_property(input: &mut Input) -> Result<(), String> {
    let info = input.byte()?;
    if info & 4 != 0 {
        read_name(input, info & 2 != 0)?;
    }
    if info & 8 != 0 {
        return Ok(());
    }
    let count = match info >> 4 {
        15 => input.number()?,
        count => u64::from(count),
    };
    (0..count).try_for_each(|_| input.skip_value())
}

fn unpacked(input: &mut Input) -> Result<Vec<u8>, String> {
    let kind = input.number()?;
    if kind != 0 {
        return Err(format!("the file is compressed in the unknown way {kind}"));
    }
    let length = input.number()?;
    let packed = input.number()?;
    let packed = input.take(packed)?;
    let mut content = Vec::new();
    flate2::read::DeflateDecoder::new(packed)
        .take(length + 1)
        .read_to_end(&mut content)
        .map_err(|error| format!("a part of the file cannot be unpacked: {error}"))?;
    if content.len() as u64 != length {
        return Err("a compressed part of the file has a wrong length".into());
    }
    Ok(content)
}

/// A shape with two sides that are level, or upright, and two that can be slanted. `slants` say how
/// far to the right the upper ends of the left and the right side are, or how far down the right ends
/// of the lower and the upper side are.
fn trapezoid(size: [i64; 2], slants: [i64; 2], is_upright: bool) -> Vec<Point> {
    let [along, across] = if is_upright { [size[1], size[0]] } else { size };
    let [a, b] = slants.map(|slant| if is_upright { -slant } else { slant });
    let corners =
        [[(-a).max(0), 0], [along - b.max(0), 0], [along + b.min(0), across], [a.max(0), across]];
    corners.map(|[x, y]| if is_upright { [y, x] } else { [x, y] }).to_vec()
}

/// The 26 forms in which OASIS has common trapezoids, triangles and rectangles.
fn compact_trapezoid(
    form: u64,
    width: Option<i64>,
    height: Option<i64>,
) -> Result<Vec<Point>, String> {
    let missing = "a trapezoid has no size";
    let w = if matches!(form, 20 | 21) { 0 } else { width.ok_or(missing)? };
    let h = if matches!(form, 16..=19 | 22 | 23 | 25) { 0 } else { height.ok_or(missing)? };
    Ok(match form {
        0 => vec![[0, 0], [w, 0], [w - h, h], [0, h]],
        1 => vec![[0, 0], [w - h, 0], [w, h], [0, h]],
        2 => vec![[0, 0], [w, 0], [w, h], [h, h]],
        3 => vec![[h, 0], [w, 0], [w, h], [0, h]],
        4 => vec![[0, 0], [w, 0], [w - h, h], [h, h]],
        5 => vec![[h, 0], [w - h, 0], [w, h], [0, h]],
        6 => vec![[0, 0], [w - h, 0], [w, h], [h, h]],
        7 => vec![[h, 0], [w, 0], [w - h, h], [0, h]],
        8 => vec![[0, 0], [w, 0], [w, h - w], [0, h]],
        9 => vec![[0, 0], [w, 0], [w, h], [0, h - w]],
        10 => vec![[0, 0], [w, w], [w, h], [0, h]],
        11 => vec![[0, w], [w, 0], [w, h], [0, h]],
        12 => vec![[0, 0], [w, w], [w, h - w], [0, h]],
        13 => vec![[0, w], [w, 0], [w, h], [0, h - w]],
        14 => vec![[0, 0], [w, w], [w, h], [0, h - w]],
        15 => vec![[0, w], [w, 0], [w, h - w], [0, h]],
        16 => vec![[0, 0], [w, 0], [0, w]],
        17 => vec![[0, 0], [w, w], [0, w]],
        18 => vec![[0, 0], [w, 0], [w, w]],
        19 => vec![[w, 0], [w, w], [0, w]],
        20 => vec![[0, 0], [2 * h, 0], [h, h]],
        21 => vec![[h, 0], [2 * h, h], [0, h]],
        22 => vec![[0, 0], [w, w], [0, 2 * w]],
        23 => vec![[w, 0], [w, 2 * w], [0, w]],
        24 => vec![[0, 0], [w, 0], [w, h], [0, h]],
        25 => vec![[0, 0], [w, 0], [w, w], [0, w]],
        _ => return Err(format!("the file has a trapezoid of the unknown form {form}")),
    })
}

/// A circle with 64 corners, as most programs draw it.
fn circle(radius: i64) -> Vec<Point> {
    let corner = |number: i32| {
        let angle = f64::from(number) * std::f64::consts::TAU / 64.0;
        [angle.cos(), angle.sin()].map(|part| (part * radius as f64).round() as i64)
    };
    (0..64).map(corner).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(mut value: u64) -> Vec<u8> {
        let mut bytes = Vec::new();
        while value > 0x7F {
            bytes.push(value as u8 | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
        bytes
    }

    fn signed(value: i64) -> Vec<u8> {
        number(value.unsigned_abs() << 1 | u64::from(value < 0))
    }

    fn string(text: &str) -> Vec<u8> {
        [number(text.len() as u64), text.into()].concat()
    }

    /// A file with these records, 1000 units in a micrometre.
    fn file(records: &[Vec<u8>]) -> Vec<u8> {
        let start = [vec![1], string("1.0"), vec![0], number(1000), vec![1]].concat();
        [MAGIC, &start, &records.concat(), &[2]].concat()
    }

    fn cell(name: &str) -> Vec<u8> {
        [vec![14], string(name)].concat()
    }

    /// A record with all its parts: layer 1/0 and a form, and then its place and what follows.
    fn shape(kind: u8, own: u8, form: &[Vec<u8>], at: Point, copies: Option<Vec<u8>>) -> Vec<u8> {
        let bits = 0x1B | own | if copies.is_some() { 4 } else { 0 };
        let place = [signed(at[0]), signed(at[1])].concat();
        [vec![kind, bits, 1, 0], form.concat(), place, copies.unwrap_or_default()].concat()
    }

    fn outlines_of(layout: &Layout, name: &str) -> Vec<Vec<[i32; 2]>> {
        let cell = layout.cells[layout.find(name).unwrap() as usize].as_ref().unwrap();
        (0..cell.len()).map(|at| cell.shape(at).1.to_vec()).collect()
    }

    fn only(record: Vec<u8>) -> Vec<Vec<[i32; 2]>> {
        outlines_of(&Layout::read(&file(&[cell("a"), record])).unwrap(), "a")
    }

    fn twice_the_area(points: &[[i32; 2]]) -> i32 {
        let next = points.iter().cycle().skip(1);
        points.iter().zip(next).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum()
    }

    #[test]
    fn trapezoids_lean_to_the_right_side() {
        // As KLayout reads them.
        let size = [number(100), number(200)];
        let form = |a, b| [size.concat(), signed(a), signed(b)];
        let level = only(shape(23, 0x60, &form(10, 30), [0, 0], None));
        assert_eq!(level, [[[0, 0], [70, 0], [100, 200], [10, 200]]]);
        let upright = only(shape(23, 0xE0, &form(10, 30), [0, 0], None));
        assert_eq!(upright, [[[0, 10], [0, 200], [100, 170], [100, 0]]]);
        let left = only(shape(24, 0x60, &[size.concat(), signed(-10)], [0, 0], None));
        assert_eq!(left, [[[10, 0], [100, 0], [100, 200], [0, 200]]]);
        let right = only(shape(25, 0x60, &[size.concat(), signed(-10)], [0, 0], None));
        assert_eq!(right, [[[0, 0], [100, 0], [90, 200], [0, 200]]]);
    }

    #[test]
    fn all_compact_trapezoids_have_their_area() {
        let (long, short) = (300, 100);
        for form in 0..26 {
            let [w, h] = if form < 8 { [long, short] } else { [short, long] };
            let points = compact_trapezoid(form, Some(w), Some(h)).unwrap();
            let points: Vec<_> = points.iter().map(|point| point.map(|v| v as i32)).collect();
            let expected = match form {
                0..=3 | 8..=11 => 2 * long * short - short * short,
                4..=7 | 12..=15 => 2 * long * short - 2 * short * short,
                16..=19 => short * short,
                20 | 21 => 2 * long * long,
                22 | 23 => 2 * short * short,
                24 => 2 * long * short,
                _ => 2 * short * short,
            };
            assert_eq!(i64::from(twice_the_area(&points)), expected, "{form}");
        }
        assert!(compact_trapezoid(26, Some(1), Some(1)).is_err());
        assert!(compact_trapezoid(3, Some(1), None).is_err());
    }

    #[test]
    fn polygons_can_leave_out_their_last_corner() {
        let across = [vec![0, 4], signed(30), signed(10), signed(-20), signed(20)].concat();
        let polygon = only(shape(21, 0x20, &[across], [5, 7], None));
        assert_eq!(polygon, [[[5, 7], [35, 7], [35, 17], [15, 17], [15, 37], [5, 37]]]);
        let any = [vec![4, 2], number(30 << 4), number(10 << 2 | 3), signed(20)].concat();
        let triangle = only(shape(21, 0x20, &[any], [0, 0], None));
        assert_eq!(triangle, [[[0, 0], [30, 0], [20, 20]]]);
        // The second step is the first one and a change of it.
        let steps = [vec![5, 2], number(30 << 4), number(30 << 4 | 2 << 1)].concat();
        let flat = only(shape(21, 0x20, &[steps], [0, 0], None));
        assert_eq!(flat, [[[0, 0], [30, 0], [30, 0]]]);
    }

    #[test]
    fn paths_and_circles_are_outlines() {
        // Half its width longer at its start, and 7 at its end.
        let form = [number(10), vec![2 << 2 | 3], signed(7), vec![0, 1], signed(100)];
        let path = only(shape(22, 0xE0, &form, [0, 0], None));
        assert_eq!(path, [[[107, -10], [107, 10], [-10, 10], [-10, -10]]]);
        let circle = only(shape(27, 0x20, &[number(1000)], [0, 0], None));
        let area = f64::from(twice_the_area(&circle[0])) / 2.0;
        assert!((area / 1e6 - std::f64::consts::PI).abs() < 0.01, "{area}");
    }

    #[test]
    fn copies_are_at_all_their_places() {
        let places = |copies: Vec<u8>| -> Vec<[i32; 2]> {
            let found = only(shape(20, 0x60, &[number(5), number(5)], [1, 2], Some(copies)));
            found.iter().map(|outline| [outline[0][0] - 1, outline[0][1] - 2]).collect()
        };
        assert_eq!(places(vec![1, 0, 0, 10, 20]), [[0, 0], [10, 0], [0, 20], [10, 20]]);
        assert_eq!(places(vec![2, 1, 10]), [[0, 0], [10, 0], [20, 0]]);
        assert_eq!(places(vec![3, 0, 10]), [[0, 0], [0, 10]]);
        assert_eq!(places(vec![4, 1, 10, 15]), [[0, 0], [10, 0], [25, 0]]);
        assert_eq!(places(vec![5, 1, 2, 10, 15]), [[0, 0], [20, 0], [50, 0]]);
        assert_eq!(places(vec![6, 0, 9]), [[0, 0], [0, 9]]);
        assert_eq!(places(vec![7, 0, 2, 9]), [[0, 0], [0, 18]]);
        let slanted = [vec![8, 0, 0], number(3 << 4 | 4 << 1), number(4 << 4)].concat();
        assert_eq!(places(slanted), [[0, 0], [3, 3], [4, 0], [7, 3]]);
        assert_eq!(
            places([vec![9, 1], number(3 << 4 | 1 << 1)].concat()),
            [[0, 0], [0, 3], [0, 6]]
        );
        assert_eq!(places([vec![10, 0], number(3 << 4)].concat()), [[0, 0], [3, 0]]);
        assert_eq!(places([vec![11, 0, 5], number(3 << 4)].concat()), [[0, 0], [15, 0]]);
    }

    /// Two cells: names and a text come behind their use, one part is compressed, and records
    /// leave out what the one before them says.
    fn example() -> Vec<u8> {
        use std::io::Write as _;
        let first = shape(20, 0x60, &[number(50), number(40)], [0, 0], Some(vec![2, 0, 100]));
        // At the last place and 10 further up, as large as before, with the last copies.
        let second = [vec![16, 20, 0x0C], signed(10), vec![0]].concat();
        let text = [vec![19, 0x7B, 0, 5, 1], signed(3), signed(4)].concat();
        let property = [vec![28, 0x24], string("S"), vec![8, 7, 10], string("x")].concat();
        let content = [first, second, text, property].concat();
        let mut packer =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
        packer.write_all(&content).unwrap();
        let packed = packer.finish().unwrap();
        let sizes = [number(content.len() as u64), number(packed.len() as u64)].concat();
        // A quarter turn, mirrored, as two copies, and the same cell again with a scale.
        let turned = [vec![17, 0xFB, 1], signed(5), signed(6), vec![3, 0, 99]].concat();
        let scaled = [vec![18, 0x34, 0, 2], signed(7), signed(8)].concat();
        file(&[
            vec![13, 1],
            [vec![34, 0], sizes, packed].concat(),
            vec![13, 0],
            turned,
            scaled,
            [vec![3], string("top"), vec![3], string("part")].concat(),
            [vec![6], string("net"), vec![0]].concat(),
            [vec![11], string("metal"), vec![3, 1, 4, 0, 9]].concat(),
        ])
    }

    #[test]
    fn a_file_with_names_texts_and_cells_is_read() {
        let layout = Layout::read(&example()).unwrap();
        assert!((layout.unit - 1e-9).abs() < 1e-20);
        assert_eq!(layout.tops(), ["top"]);
        let corners: Vec<_> = outlines_of(&layout, "part").iter().map(|points| points[0]).collect();
        assert_eq!(corners, [[0, 0], [100, 0], [0, 10], [100, 10]]);
        let find = |name: &str| layout.cells[layout.find(name).unwrap() as usize].as_ref().unwrap();
        let text = Text { layer: (5, 1), at: [3, 4], text: "net".into() };
        assert_eq!(find("part").texts, [text]);
        let [turned, scaled] = &find("top").references[..] else { panic!() };
        assert_eq!((turned.mirrored, turned.angle, turned.at), (true, 90.0, [5, 6]));
        let grid = Grid { counts: [2, 1], ends: [[5, 204], [5, 6]] };
        assert_eq!(turned.grid.as_deref(), Some(&grid));
        assert_eq!((scaled.cell, scaled.scale, scaled.at), (turned.cell, 2.0, [7, 8]));
        assert_eq!((scaled.mirrored, scaled.angle, scaled.grid.is_none()), (false, 0.0, true));
    }

    #[test]
    fn broken_files_are_errors_and_end() {
        let whole = example();
        for end in 0..whole.len() {
            assert!(Layout::read(&whole[..end]).is_err(), "{end}");
        }
        // Any byte can be wrong. What comes out does not matter, only that it does.
        for at in MAGIC.len()..whole.len() {
            for value in 0..=255 {
                let mut wrong = whole.clone();
                wrong[at] = value;
                drop(Layout::read(&wrong));
            }
        }
        let many = [vec![1], number(1 << 20), number(1 << 20), vec![1, 1]].concat();
        for (record, part) in [
            (vec![99], "unknown kind 99"),
            (vec![20, 0], "no record before it"),
            (vec![17, 0], "without a name"),
            (vec![13, 7], "no name with the number 7"),
            (vec![34, 5, 0, 0], "unknown way 5"),
            (vec![34, 0, 9, 1, 0], "unpack"),
            (shape(20, 0x60, &[number(5), number(5)], [0, 0], Some(many)), "too many copies"),
            (shape(20, 0x60, &[number(5), number(5)], [1 << 40, 0], None), "too far"),
            (shape(21, 0x20, &[vec![9, 1, 1]], [0, 0], None), "unknown kind 9"),
        ] {
            let error = Layout::read(&file(&[cell("a"), record])).unwrap_err();
            assert!(error.contains(part), "{part}: {error}");
        }
        let error = Layout::read(&file(&[shape(20, 0xC0, &[vec![5]], [0, 0], None)])).unwrap_err();
        assert!(error.contains("outside of all cells"), "{error}");
        let newer = [MAGIC, &[1], &string("2.0")[..]].concat();
        assert!(Layout::read(&newer).unwrap_err().contains("unknown version"));
    }
}
