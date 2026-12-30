//! What one file of a drawing contains.

use std::collections::HashMap;
use std::ops::Range;

use crate::sexpr::{Node, Tree};
use crate::turn::Placing;

/// A place on a sheet in ten-thousandths of a millimetre. KiCad has no finer grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub(crate) struct Point {
    pub(crate) x: i64,
    pub(crate) y: i64,
}

/// The first format with the fields for simulation, of KiCad 7.
const OLDEST: u32 = 20_230_121;
/// The format of KiCad 9.
const NEWEST: u32 = 20_250_114;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    Damaged,
    Version,
}

/// Why a file cannot be used, and where in it.
#[derive(Debug)]
pub(crate) struct Refused {
    pub(crate) reason: Reason,
    pub(crate) message: String,
    pub(crate) place: Range<usize>,
}

fn damaged<T>(message: impl Into<String>, node: Node<'_>) -> Result<T, Refused> {
    Err(Refused { reason: Reason::Damaged, message: message.into(), place: node.head() })
}

/// A text of a symbol or a sheet.
pub(crate) struct Field {
    pub(crate) name: String,
    pub(crate) value: String,
}

/// The value of a field. An empty one counts as none.
pub(crate) fn field<'f>(fields: &'f [Field], name: &str) -> Option<&'f str> {
    let found = fields.iter().find(|field| field.name == name)?;
    (!found.value.is_empty()).then_some(found.value.as_str())
}

pub(crate) struct Pin {
    pub(crate) number: String,
    pub(crate) name: String,
    /// Such as `power_in`.
    pub(crate) kind: String,
    pub(crate) hidden: bool,
    at: Point,
    /// The part of the symbol and the style of its body. Zero is all of them.
    unit: u32,
    style: u32,
}

/// A symbol of the library in the file.
#[derive(Default)]
pub(crate) struct Definition {
    pins: Vec<Pin>,
    pub(crate) is_power: bool,
    /// The symbol that this one takes its pins from.
    parent: Option<String>,
    pub(crate) units: u32,
}

/// A symbol on the sheet.
pub(crate) struct Symbol {
    pub(crate) library: String,
    placing: Placing,
    unit: u32,
    style: u32,
    pub(crate) fields: Vec<Field>,
    /// The path of a sheet with the reference and the unit that the symbol has there.
    places: Vec<(String, String, u32)>,
    pub(crate) is_excluded: bool,
    pub(crate) is_fitted: bool,
    pub(crate) place: Range<usize>,
}

impl Symbol {
    /// The reference and the unit on the sheet with this path of identifiers.
    pub(crate) fn on(&self, path: &str) -> (&str, u32) {
        self.places.iter().find(|(known, ..)| known == path).map_or_else(
            || (field(&self.fields, "Reference").unwrap_or("?"), self.unit),
            |(_, reference, unit)| (reference.as_str(), *unit),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LabelKind {
    Global,
    Local,
    Hierarchical,
}

pub(crate) struct Label {
    pub(crate) kind: LabelKind,
    pub(crate) text: String,
    pub(crate) at: Point,
    pub(crate) place: Range<usize>,
}

/// A straight piece of a wire or a bus.
pub(crate) type Segment = [Point; 2];

/// A sheet as a symbol on another one.
pub(crate) struct SubSheet {
    pub(crate) name: String,
    pub(crate) file: String,
    pub(crate) identifier: String,
    pub(crate) is_excluded: bool,
    pub(crate) pins: Vec<(String, Point)>,
    pub(crate) place: Range<usize>,
}

pub(crate) struct Text {
    pub(crate) text: String,
    pub(crate) place: Range<usize>,
}

#[derive(Default)]
pub(crate) struct Sheet {
    pub(crate) identifier: String,
    pub(crate) definitions: HashMap<String, Definition>,
    pub(crate) symbols: Vec<Symbol>,
    pub(crate) wires: Vec<Segment>,
    pub(crate) buses: Vec<Segment>,
    /// The two ends of each entry into a bus.
    pub(crate) entries: Vec<Segment>,
    pub(crate) labels: Vec<Label>,
    pub(crate) junctions: Vec<(Point, Range<usize>)>,
    pub(crate) no_connects: Vec<Point>,
    pub(crate) sheets: Vec<SubSheet>,
    pub(crate) texts: Vec<Text>,
    /// The members of buses that have a short name.
    pub(crate) aliases: HashMap<String, Vec<String>>,
}

impl Sheet {
    pub(crate) fn read(source: &str) -> Result<Self, Refused> {
        let tree = Tree::read(source).map_err(|broken| Refused {
            reason: Reason::Damaged,
            message: broken.message.to_owned(),
            place: broken.place..broken.place + 1,
        })?;
        let root = tree.root();
        check_version(root)?;
        let identifier = root.text_of("uuid").unwrap_or_default().into_owned();
        let mut sheet = Self { identifier, ..Self::default() };
        for node in root.children() {
            sheet.add(node)?;
        }
        Ok(sheet)
    }

    fn add(&mut self, node: Node<'_>) -> Result<(), Refused> {
        match node.name() {
            "lib_symbols" => {
                for symbol in node.lists("symbol") {
                    let name = symbol.value(0).unwrap_or_default().into_owned();
                    self.definitions.insert(name, definition(symbol)?);
                }
            }
            "symbol" => self.symbols.push(symbol(node)?),
            "sheet" => self.sheets.push(sub_sheet(node)?),
            "wire" => segments(node, &mut self.wires)?,
            "bus" => segments(node, &mut self.buses)?,
            "bus_entry" => {
                let start = point(node, "at")?;
                let size = point(node, "size")?;
                self.entries.push([start, Point { x: start.x + size.x, y: start.y + size.y }]);
            }
            "label" => self.labels.push(label(node, LabelKind::Local)?),
            "global_label" => self.labels.push(label(node, LabelKind::Global)?),
            "hierarchical_label" => self.labels.push(label(node, LabelKind::Hierarchical)?),
            "junction" => self.junctions.push((point(node, "at")?, node.head())),
            "no_connect" => self.no_connects.push(point(node, "at")?),
            "text" | "text_box" if !node.flag("exclude_from_sim") => {
                let text = node.value(0).unwrap_or_default().into_owned();
                self.texts.push(Text { text, place: node.head() });
            }
            "bus_alias" => {
                let name = node.value(0).unwrap_or_default().into_owned();
                let members = node.list("members").into_iter();
                let members = members.flat_map(|list| list.children().skip(1));
                let members = members.filter_map(|member| Some(member.text()?.into_owned()));
                self.aliases.insert(name, members.collect());
            }
            _ => {}
        }
        Ok(())
    }

    /// The pins of a symbol with the places where they connect.
    pub(crate) fn pins<'s>(&'s self, symbol: &'s Symbol, unit: u32) -> Vec<(&'s Pin, Point)> {
        let Some(definition) = self.definitions.get(&symbol.library) else { return Vec::new() };
        // A symbol that extends another one has its pins, and that one is complete.
        let source = definition.parent.as_ref().and_then(|name| self.definition(name));
        let is_here = |pin: &&Pin| {
            (pin.unit == 0 || pin.unit == unit) && (pin.style == 0 || pin.style == symbol.style)
        };
        let pins = source.unwrap_or(definition).pins.iter().filter(is_here);
        pins.map(|pin| (pin, symbol.placing.apply(pin.at))).collect()
    }

    /// The parts that a symbol consists of.
    pub(crate) fn units(&self, symbol: &Symbol) -> u32 {
        let Some(definition) = self.definitions.get(&symbol.library) else { return 1 };
        let source = definition.parent.as_ref().and_then(|name| self.definition(name));
        source.unwrap_or(definition).units
    }

    /// A symbol with this name, whose library may be left out.
    fn definition(&self, name: &str) -> Option<&Definition> {
        self.definitions.get(name).or_else(|| {
            let is_same = |known: &&String| known.split_once(':').is_some_and(|(_, n)| n == name);
            let mut names: Vec<_> = self.definitions.keys().filter(is_same).collect();
            names.sort();
            self.definitions.get(*names.first()?)
        })
    }
}

fn check_version(root: Node<'_>) -> Result<(), Refused> {
    let refuse =
        |message: String| Err(Refused { reason: Reason::Version, message, place: root.head() });
    if root.name() != "kicad_sch" {
        return damaged("this is not a schematic of KiCad, which begins with `(kicad_sch`", root);
    }
    let Some(written) = root.text_of("version") else {
        return damaged("the schematic does not say which version of the format it has", root);
    };
    match written.parse::<u32>() {
        Ok(version) if version < OLDEST => refuse(format!(
            "this schematic is older than KiCad 7 (its format is {written}); open it in KiCad 7, 8 \
             or 9 and save it"
        )),
        Ok(version) if version > NEWEST => refuse(format!(
            "this schematic is newer than KiCad 9 (its format is {written}), and Ohmic does not \
             know what has changed; export the netlist in KiCad instead"
        )),
        Ok(_) => Ok(()),
        Err(_) => damaged(format!("`{written}` is not a version of the format"), root),
    }
}

/// A coordinate in ten-thousandths of a millimetre.
fn coordinate(node: Node<'_>, position: usize) -> Result<i64, Refused> {
    let text = node.value(position).unwrap_or_default();
    match text.parse::<f64>() {
        // Nothing is ten kilometres away.
        Ok(number) if number.abs() < 1e7 => Ok((number * 1e4).round() as i64),
        _ => damaged(format!("`{text}` is not a coordinate"), node),
    }
}

fn point_at(node: Node<'_>) -> Result<Point, Refused> {
    Ok(Point { x: coordinate(node, 0)?, y: coordinate(node, 1)? })
}

/// The point in the list `name`, as in `(at 10 20)`.
fn point(node: Node<'_>, name: &str) -> Result<Point, Refused> {
    match node.list(name) {
        Some(list) => point_at(list),
        None => damaged(format!("`({}` has no `({name}`", node.name()), node),
    }
}

fn segments(node: Node<'_>, segments: &mut Vec<Segment>) -> Result<(), Refused> {
    let Some(points) = node.list("pts") else { return damaged("a line has no points", node) };
    let points = points.lists("xy").map(point_at).collect::<Result<Vec<_>, _>>()?;
    segments
        .extend(points.windows(2).filter(|ends| ends[0] != ends[1]).map(|ends| [ends[0], ends[1]]));
    Ok(())
}

fn label(node: Node<'_>, kind: LabelKind) -> Result<Label, Refused> {
    let text = node.value(0).unwrap_or_default().into_owned();
    Ok(Label { kind, text, at: point(node, "at")?, place: node.head() })
}

fn fields(node: Node<'_>) -> Vec<Field> {
    let text = |node: Node<'_>, position| node.value(position).unwrap_or_default().into_owned();
    let field = |node: Node<'_>| Field { name: text(node, 0), value: text(node, 1) };
    node.lists("property").map(field).collect()
}

fn definition(node: Node<'_>) -> Result<Definition, Refused> {
    let parent = node.text_of("extends").map(std::borrow::Cow::into_owned);
    let is_power = node.list("power").is_some();
    let mut definition = Definition { pins: Vec::new(), is_power, parent, units: 1 };
    for part in node.lists("symbol") {
        let name = part.value(0).unwrap_or_default();
        // The end of the name is the unit and the style: `LM358_2_1`.
        let mut ends = name.rsplitn(3, '_').map(str::parse::<u32>);
        let (Some(Ok(style)), Some(Ok(unit))) = (ends.next(), ends.next()) else {
            return damaged(format!("the part `{name}` of a symbol has no number"), part);
        };
        definition.units = definition.units.max(unit);
        for pin in part.lists("pin") {
            definition.pins.push(Pin {
                number: pin.text_of("number").filter(|n| n != "~").unwrap_or_default().into_owned(),
                name: pin.text_of("name").unwrap_or_default().into_owned(),
                kind: pin.value(0).unwrap_or_default().into_owned(),
                hidden: pin.flag("hide"),
                at: point(pin, "at")?,
                unit,
                style,
            });
        }
    }
    Ok(definition)
}

fn number(node: Node<'_>, name: &str) -> u32 {
    node.text_of(name).and_then(|text| text.parse().ok()).unwrap_or(1)
}

fn symbol(node: Node<'_>) -> Result<Symbol, Refused> {
    let library = node.text_of("lib_name").or_else(|| node.text_of("lib_id"));
    let Some(library) = library else { return damaged("a symbol has no `(lib_id`", node) };
    let Some(at) = node.list("at") else { return damaged("a symbol has no `(at`", node) };
    let angle = at.value(2).unwrap_or(std::borrow::Cow::Borrowed("0"));
    let mirror = node.text_of("mirror");
    let Some(placing) = Placing::new(point_at(at)?, &angle, mirror.as_deref()) else {
        return damaged(format!("a symbol cannot be turned by `{angle}`"), at);
    };
    let paths = node.list("instances").into_iter().flat_map(|all| all.lists("project"));
    let places = paths.flat_map(|project| project.lists("path")).map(|path| {
        let reference = path.text_of("reference").unwrap_or_default().into_owned();
        (path.value(0).unwrap_or_default().into_owned(), reference, number(path, "unit"))
    });
    Ok(Symbol {
        library: library.into_owned(),
        placing,
        unit: number(node, "unit"),
        style: number(node, "convert"),
        fields: fields(node),
        places: places.collect(),
        is_excluded: node.flag("exclude_from_sim"),
        is_fitted: !node.flag("dnp"),
        place: node.head(),
    })
}

fn sub_sheet(node: Node<'_>) -> Result<SubSheet, Refused> {
    let fields = fields(node);
    // The first versions of KiCad 7 wrote a space.
    let named = |names: [&str; 2]| names.iter().find_map(|name| field(&fields, name));
    let Some(file) = named(["Sheetfile", "Sheet file"]) else {
        return damaged("a sheet does not name its file", node);
    };
    let pins = node
        .lists("pin")
        .map(|pin| Ok((pin.value(0).unwrap_or_default().into_owned(), point(pin, "at")?)));
    Ok(SubSheet {
        name: named(["Sheetname", "Sheet name"]).unwrap_or("Untitled Sheet").to_owned(),
        file: file.to_owned(),
        identifier: node.text_of("uuid").unwrap_or_default().into_owned(),
        is_excluded: node.flag("exclude_from_sim"),
        pins: pins.collect::<Result<_, _>>()?,
        place: node.head(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(items: &str) -> String {
        format!("(kicad_sch (version 20250114) (uuid \"r\")\n{items})")
    }

    #[test]
    fn other_versions_are_refused() {
        let refused =
            |text: &str| Sheet::read(text).err().map(|found| (found.reason, found.message));
        let old = refused("(kicad_sch (version 20211123))").unwrap();
        assert!(old.0 == Reason::Version && old.1.contains("older than KiCad 7"), "{old:?}");
        let new = refused("(kicad_sch (version 20260306))").unwrap();
        assert!(new.0 == Reason::Version && new.1.contains("newer than KiCad 9"), "{new:?}");
        for text in ["(kicad_pcb (version 20241229))", "(kicad_sch)", "(kicad_sch (version x))"] {
            assert_eq!(refused(text).unwrap().0, Reason::Damaged, "{text}");
        }
        assert!(refused("(kicad_sch (version 20230121))").is_none());
    }

    #[test]
    fn mistakes_have_a_place() {
        for (item, message) in [
            ("(wire (pts (xy 1 a) (xy 1 1)))", "`a` is not a coordinate"),
            ("(wire (pts (xy 1e300 0) (xy 1 1)))", "`1e300` is not a coordinate"),
            ("(wire)", "a line has no points"),
            ("(label \"a\")", "`(label` has no `(at`"),
            ("(symbol (at 0 0 0))", "a symbol has no `(lib_id`"),
            ("(symbol (lib_id \"a\") (at 0 0 45))", "a symbol cannot be turned by `45`"),
            ("(sheet (at 0 0))", "a sheet does not name its file"),
            ("(lib_symbols (symbol \"a:b\" (symbol \"b_x\")))", "the part `b_x` of a symbol"),
        ] {
            let text = drawing(item);
            let refused = Sheet::read(&text).err().unwrap();
            assert!(refused.message.starts_with(message), "{item}: {}", refused.message);
            assert!(refused.place.start > 20 && refused.place.end <= text.len(), "{item}");
        }
    }

    #[test]
    fn a_symbol_can_take_its_pins_from_another() {
        let sheet = Sheet::read(&drawing(
            "(lib_symbols (symbol \"l:a\" (symbol \"a_1_1\" (pin input line (at 2.54 0 0)\
             (name \"X\") (number \"7\")))) (symbol \"l:b\" (extends \"a\")))\
             (symbol (lib_id \"l:b\") (at 10 20 0) (unit 1))",
        ))
        .unwrap();
        let pins = sheet.pins(&sheet.symbols[0], 1);
        assert_eq!(pins.len(), 1);
        assert_eq!((pins[0].0.number.as_str(), pins[0].1), ("7", Point { x: 125_400, y: 200_000 }));
    }
}
