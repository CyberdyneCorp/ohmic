//! Cells of ideal switches, resistors and capacitors, whose tables can be worked out.

#![allow(dead_code, reason = "each test file uses a part")]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_liberty::characterize::{Characterization, Outcome, Selection, Settings};
use ohmic_liberty::format::Group;
use ohmic_session::{LoadContext, Messages, NetlistFiles};

/// One netlist in memory.
#[derive(Debug)]
struct OnlyFile(String);

impl NetlistFiles for OnlyFile {
    fn locate(&self, path: &Path) -> std::io::Result<PathBuf> {
        Ok(path.to_owned())
    }

    fn read(&self, _: &Path) -> std::io::Result<Vec<u8>> {
        Ok(self.0.clone().into_bytes())
    }
}

/// The resistance of a closed switch.
pub(crate) const R: f64 = 1e4;
/// The capacitance of each input, and of the output itself.
pub(crate) const PIN: f64 = 2e-15;
pub(crate) const INSIDE: f64 = 5e-15;
pub(crate) const VDD: f64 = 1.8;

/// Switches that close at half of the supply. `INV` has a resistor across the supply.
pub(crate) const CELLS: &str = "Ideal cells
* Such switches jump, unlike transistors, so that a step over one of them has to be short.
.options reltol=1e-5 chgtol=1e-18
.model on sw vt=0.9 vh=0 ron=10k roff=1t
.subckt INV A Y VDD VSS
S1 Y VSS A VSS on
S2 Y VDD VDD A on
C1 A 0 2f
C2 Y 0 5f
R1 VDD VSS 1g
.ends
.subckt NAND2 A B Y VDD VSS
S1 Y m A VSS on
S2 m VSS B VSS on
S3 Y VDD VDD A on
S4 Y VDD VDD B on
C1 A 0 2f
C2 B 0 2f
C3 Y 0 5f
.ends
.subckt XOR2 A B Y VDD VSS
X1 A na VDD VSS INV
X2 B nb VDD VSS INV
S1 Y m1 A VSS on
S2 m1 VSS B VSS on
S3 Y m2 na VSS on
S4 m2 VSS nb VSS on
S5 Y m3 A VSS on
S6 m3 VDD nb VSS on
S7 Y m4 na VSS on
S8 m4 VDD B VSS on
C1 Y 0 5f
.ends
";

/// The time constant of the nodes that store a bit, in nanoseconds.
pub(crate) const STORE: f64 = 0.1;

/// A latch that stores its bit on a capacitor behind a switch, and a flip-flop of two of them.
/// Whatever has to be stored needs `STORE * ln 2` to reach half of the supply.
pub(crate) const STORAGE: &str = "Ideal cells that store
.options reltol=1e-5 chgtol=1e-18
.model on sw vt=0.9 vh=0 ron=10k roff=1e15
.model strong sw vt=0.9 vh=0 ron=10 roff=1e15
.subckt OUT m Q VDD VSS
S1 Q VDD m VSS on
S2 Q VSS VDD m on
C1 Q 0 5f
.ends
.subckt LATR D G RN Q VDD VSS
S1 D m G VSS on
C1 m 0 10f
S2 m VSS VDD RN strong
X1 m Q VDD VSS OUT
.ends
.subckt DFFR D CK RN Q VDD VSS
S1 D m VDD CK on
C1 m 0 10f
S2 m VSS VDD RN strong
S3 b VDD m VSS strong
S4 b VSS VDD m strong
S5 b s CK VSS on
C2 s 0 10f
S6 s VSS VDD RN strong
X1 s Q VDD VSS OUT
.ends
";

/// The netlist and the statements that every file needs.
pub(crate) const HEAD: &str = ".netlist cells.cir
.supply VDD=1.8 VSS=0
.table slopes=1p,10p loads=10f,50f
";

/// Characterises, or gives all messages in one text.
pub(crate) fn characterize(
    netlist: &str,
    text: &str,
    selection: &Selection,
    jobs: usize,
) -> Result<Outcome, String> {
    let texts = |found: Messages| {
        found.diagnostics.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
    };
    let file = Characterization::parse("cells.char".into(), text.to_owned());
    let context =
        LoadContext { files: Arc::new(OnlyFile(netlist.to_owned())), ..LoadContext::default() };
    let (cells, found) = file.map_err(texts)?.load(context, selection);
    let cells = cells.ok_or_else(|| texts(found))?;
    let cancel = CancelToken::default();
    let settings = Settings { jobs, ..Settings::new(&cancel) };
    cells.run(&settings).map_err(|error| error.to_string())
}

/// The only cell of a file with these statements after the usual ones.
pub(crate) fn cell(text: &str) -> Group {
    cell_of(CELLS, text)
}

pub(crate) fn cell_of(netlist: &str, text: &str) -> Group {
    let outcome = characterize(netlist, &format!("{HEAD}{text}"), &Selection::default(), 2);
    let library = outcome.unwrap().library;
    // What is written must read as the same.
    let library = Group::parse(&library.to_string()).unwrap();
    library.groups("cell").next().unwrap().clone()
}

pub(crate) fn pin(cell: &Group, name: &str) -> Group {
    cell.groups("pin").find(|pin| pin.first_argument() == name).unwrap().clone()
}

/// The `timing` group of a pin with this type.
pub(crate) fn timing(pin: &Group, kind: &str) -> Group {
    let mut groups = pin.groups("timing").filter(|own| own.text("timing_type") == Some(kind));
    let group = groups.next().unwrap_or_else(|| panic!("no {kind}")).clone();
    assert!(groups.next().is_none(), "{kind} is there twice");
    group
}

/// The values of a table in a group, row after row.
pub(crate) fn values(group: &Group, table: &str) -> Vec<f64> {
    let table = group.groups(table).next().unwrap_or_else(|| panic!("no {table}"));
    let rows = &table.attribute("values").unwrap().values;
    rows.iter()
        .flat_map(|row| row.text.split(','))
        .map(|text| text.trim().parse().unwrap())
        .collect()
}

pub(crate) fn assert_near(found: &[f64], expected: &[f64], share: f64) {
    assert_eq!(found.len(), expected.len());
    for (found, expected) in found.iter().zip(expected) {
        assert!((found - expected).abs() <= share * expected.abs(), "{found} is not {expected}");
    }
}
