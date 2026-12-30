use std::io::Cursor;

use proptest::prelude::*;

use super::*;
use crate::{Openings, ResultSink, Table, TableInfo, Variable};

/// `ngspice -b` with `set filetype=ascii` for a 1 kohm, 100 nF low-pass:
/// `ac dec 1 10 100`, `write`, then `op`, `set appendwrite`, `write`.
const NGSPICE_ASCII: &str = "\
Title: asc
Date: Fri Dec 25 16:50:07  2026
Command: ngspice-47+.0, Build 2026-12-25
Plotname: AC Analysis
Flags: complex
No. Variables: 4
No. Points: 2
Variables:
\t0\tfrequency\tfrequency grid=3
\t1\tv(in)\tvoltage
\t2\tv(out)\tvoltage
\t3\ti(v1)\tcurrent
Values:
 0\t1.000000000000000e+01,0.000000000000000e+00
\t1.000000000000000e+00,0.000000000000000e+00
\t9.999605231408795e-01,-6.282937266758387e-03
\t-3.947685912062196e-08,-6.282937266758387e-06

 1\t1.000000000000000e+02,0.000000000000000e+00
\t1.000000000000000e+00,0.000000000000000e+00
\t9.960676824071726e-01,-6.258477827057171e-02
\t-3.932317592827365e-06,-6.258477827057171e-05

Title: asc
Date: Fri Dec 25 16:50:07  2026
Command: ngspice-47+.0, Build 2026-12-25
Plotname: Operating Point
Flags: real
No. Variables: 1
No. Points: 1
Variables:
\t0\tv(in)\tvoltage
Values:
 0\t1.000000000000000e+00

";

fn table(analysis: &'static str, complex: bool, kinds: &[Quantity], rows: usize) -> Table {
    let variables: Vec<Variable> = kinds
        .iter()
        .enumerate()
        .map(|(i, &quantity)| Variable { name: format!("x{i}"), quantity })
        .collect();
    let width = if complex { 2 } else { 1 };
    let columns = (0..kinds.len())
        .map(|c| (0..rows * width).map(|r| (r as f64 + 0.1) / (c as f64 + 3.0)).collect())
        .collect();
    let info = TableInfo { analysis, title: "t: x".into(), complex, variables };
    Table { info, columns, complete: true, openings: Openings::default() }
}

fn feed(sink: &mut dyn ResultSink, table: &Table) {
    sink.begin(&table.info).unwrap();
    let width = table.info.values_per_cell();
    for row in 0..table.rows() {
        let cells = table.columns.iter().flat_map(|c| &c[row * width..(row + 1) * width]);
        sink.row(&cells.copied().collect::<Vec<f64>>()).unwrap();
    }
}

fn write(tables: &[Table], encoding: RawEncoding) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut writer = RawWriter::new(&mut out, encoding);
    for table in tables {
        feed(&mut writer, table);
        writer.end().unwrap();
    }
    drop(writer);
    out.into_inner()
}

fn message(bytes: impl AsRef<[u8]>) -> String {
    read_raw(bytes.as_ref()).unwrap_err().to_string()
}

#[test]
fn several_tables_survive_a_round_trip() {
    use Quantity::{Current, Frequency, NoiseDensity, Other, Temperature, Time, Voltage};
    let tables = [
        table("tran", false, &[Time, Voltage, Current], 17),
        table("ac", true, &[Frequency, Voltage], 5),
        table("op", false, &[Voltage, Temperature], 1),
        table("dc", false, &[Temperature, Other], 0),
        table("noise", false, &[Frequency, NoiseDensity], 3),
        table(INTEGRATED_NOISE, false, &[Voltage], 1),
    ];
    for encoding in [RawEncoding::Binary, RawEncoding::Ascii] {
        let plots = read_raw(&write(&tables, encoding)[..]).unwrap();
        assert_eq!(plots.len(), tables.len());
        for (plot, table) in plots.iter().zip(&tables) {
            assert_eq!(&plot.table, table, "{encoding:?}");
        }
        assert_eq!(plots[1].variables[0].attributes, ["grid=3"]);
        assert_eq!(plots[3].variables[0].type_name, "temp-sweep");
    }
}

#[test]
fn special_values_survive_both_encodings() {
    let mut special = table("tran", false, &[Quantity::Time], 0);
    special.columns[0] = vec![-0.0, f64::MIN_POSITIVE, f64::from_bits(1), f64::MAX, f64::INFINITY];
    for encoding in [RawEncoding::Binary, RawEncoding::Ascii] {
        let plots = read_raw(&write(&[special.clone()], encoding)[..]).unwrap();
        let bits = |values: &[f64]| values.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&plots[0].table.columns[0]), bits(&special.columns[0]));
    }
    special.columns[0] = vec![f64::NAN];
    for encoding in [RawEncoding::Binary, RawEncoding::Ascii] {
        let plots = read_raw(&write(&[special.clone()], encoding)[..]).unwrap();
        assert!(plots[0].table.columns[0][0].is_nan());
    }
}

#[test]
fn a_finished_table_is_written_as_if_row_by_row() {
    // The long ones take several blocks.
    let tables = [
        table("tran", false, &[Quantity::Time, Quantity::Voltage, Quantity::Current], 30_000),
        table("ac", true, &[Quantity::Frequency, Quantity::Voltage], 20_000),
        table("op", false, &[Quantity::Voltage], 1),
        table("dc", false, &[Quantity::Voltage], 0),
    ];
    for table in tables {
        let mut out = Vec::new();
        write_raw_table(&mut out, &table).unwrap();
        assert!(out == write(&[table], RawEncoding::Binary));
    }
}

#[test]
fn a_table_that_never_ends_is_still_readable() {
    let partial = table("tran", false, &[Quantity::Time, Quantity::Voltage], 9);
    let mut out = Cursor::new(Vec::new());
    let mut writer = RawWriter::new(&mut out, RawEncoding::Binary);
    feed(&mut writer, &partial);
    drop(writer);
    assert_eq!(read_raw(&out.into_inner()[..]).unwrap()[0].table.rows(), 9);
}

/// Keeps the bytes, and counts how often the writer went back.
#[derive(Default)]
struct OneWay {
    out: Cursor<Vec<u8>>,
    jumps: usize,
}

impl std::io::Write for OneWay {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.out.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Seek for OneWay {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.jumps += usize::from(!matches!(to, std::io::SeekFrom::Current(0)));
        self.out.seek(to)
    }
}

#[test]
fn an_announced_count_needs_no_going_back() {
    let given = table("tran", false, &[Quantity::Time, Quantity::Voltage], 9);
    for (announced, jumps) in [(9, 0), (8, 2)] {
        let mut out = OneWay::default();
        let mut writer = RawWriter::new(&mut out, RawEncoding::Binary).announcing(announced);
        feed(&mut writer, &given);
        writer.end().unwrap();
        drop(writer);
        assert_eq!(out.jumps, jumps);
        assert!(out.out.into_inner() == write(std::slice::from_ref(&given), RawEncoding::Binary));
    }
}

#[test]
fn the_writer_refuses_what_the_format_cannot_hold() {
    let mut out = Cursor::new(Vec::new());
    let mut writer = RawWriter::new(&mut out, RawEncoding::Binary);
    assert!(writer.row(&[1.0]).is_err());
    let mut bad = table("tran", false, &[Quantity::Time], 0);
    bad.info.variables[0].name = "a b".into();
    assert!(writer.begin(&bad.info).is_err());
    bad.info.variables.clear();
    assert!(writer.begin(&bad.info).is_err());
    writer.begin(&table("tran", false, &[Quantity::Time], 0).info).unwrap();
    assert!(writer.row(&[1.0, 2.0]).is_err());
}

#[test]
fn a_title_cannot_forge_header_lines() {
    let mut forged = table("op", false, &[Quantity::Voltage], 1);
    forged.info.title = "a\nNo. Points: 7".into();
    let plots = read_raw(&write(&[forged], RawEncoding::Ascii)[..]).unwrap();
    assert_eq!(plots[0].table.info.title, "a No. Points: 7");
    assert_eq!(plots[0].table.rows(), 1);
}

#[test]
fn ngspice_ascii_files_are_read() {
    let plots = read_raw(NGSPICE_ASCII.as_bytes()).unwrap();
    assert_eq!(plots.len(), 2);
    assert_eq!(plots[0].table.info.analysis, "ac");
    assert_eq!(plots[0].commands, ["ngspice-47+.0, Build 2026-12-25"]);
    assert_eq!(plots[0].date.as_deref(), Some("Fri Dec 25 16:50:07  2026"));
    assert_eq!(plots[0].table.info.variables[0].quantity, Quantity::Frequency);
    assert_eq!(plots[0].table.scale(), Some(vec![10.0, 100.0]));
    assert_eq!(plots[0].table.columns[2][3], -6.258477827057171e-02);
    assert_eq!(plots[1].table.info.analysis, "op");
    assert_eq!(plots[1].table.columns, [[1.0]]);
}

#[test]
fn damaged_files_are_reported() {
    let good = write(&[table("tran", false, &[Quantity::Time], 3)], RawEncoding::Binary);
    assert!(message(&good[..good.len() - 1]).contains("within point 2"));
    assert!(message(&good[..40]).contains("within a header"));
    assert!(message(b"").contains("empty"));
    assert!(message(b"T\0i\0t\0l\0e\0").contains("UTF-16"));
    for (from, to, expected) in [
        ("No. Points: 2", "No. Points: 3", "numbered `Title:`"),
        ("No. Points: 2", "No. Points: 1", "unexpected line"),
        ("No. Points: 2", "No. Points: -2", "bad count"),
        ("No. Points: 2\n", "", "points is missing"),
        ("Flags: complex", "Flags: complex fastaccess", "fastaccess"),
        ("Plotname: AC Analysis\n", "", "plot name is missing"),
        ("No. Variables: 4\n", "", "variables is missing"),
        ("No. Variables: 4", "No. Variables: 5", "bad variable line `Values:`"),
        ("\t2\tv(out)", "\t7\tv(out)", "numbered `7`"),
        ("1.000000000000000e+02", "1.0x", "not a number"),
        ("Title: asc", "Ttle: asc", "unknown header line `ttle`"),
        ("Flags: complex", "Dimensions: 3,2", "dimensions"),
    ] {
        let text = message(NGSPICE_ASCII.replacen(from, to, 1));
        assert!(text.contains(expected), "{to}: {text}");
    }
}

#[test]
fn huge_counts_do_not_allocate() {
    for (from, to) in [
        ("No. Points: 2", "No. Points: 18446744073709551615"),
        ("No. Variables: 4", "No. Variables: 18446744073709551615"),
    ] {
        assert!(read_raw(NGSPICE_ASCII.replacen(from, to, 1).as_bytes()).is_err());
        assert!(
            read_raw(NGSPICE_ASCII.replacen(from, to, 1).replace("Values", "Binary").as_bytes())
                .is_err()
        );
    }
}

#[test]
fn short_vectors_are_marked_and_nested_sweeps_kept() {
    let text = "Title: t\nPlotname: DC transfer characteristic\nFlags: real\n\
                No. Variables: 2\nNo. Points: 4\nDimensions: 2,2\nVariables:\n\
                0 v(v-sweep) voltage\n1 3 voltage dims=2\nValues:\n\
                0 1 5\n1 2 6\n2 1 0\n3 2 0\n";
    let plot = &read_raw(text.as_bytes()).unwrap()[0];
    assert_eq!(plot.dimensions, [2, 2]);
    assert_eq!(plot.table.info.variables[1].name, "v(3)");
    assert_eq!(plot.table.columns[1][..2], [5.0, 6.0]);
    assert!(plot.table.columns[1][2..].iter().all(|value| value.is_nan()));
    let unpadded = text.replace("Flags: real", "Flags: real unpadded");
    assert!(message(unpadded).contains("unpadded"));
}

/// Header lines and data in random order, so the reader gets past the start.
fn header_soup() -> impl Strategy<Value = Vec<u8>> {
    let line = prop_oneof![
        Just("Title: x\n".to_owned()),
        Just("Plotname: AC Analysis\n".to_owned()),
        Just("Flags: complex\n".to_owned()),
        Just("Flags: real unpadded\n".to_owned()),
        (0u64..4).prop_map(|n| format!("No. Variables: {n}\n")),
        any::<u64>().prop_map(|n| format!("No. Points: {n}\n")),
        (0u64..4).prop_map(|n| format!("No. Points: {n}\n")),
        Just("Dimensions: 2,2\n".to_owned()),
        Just("Variables:\n".to_owned()),
        (0u64..3).prop_map(|n| format!("\t{n}\ta\tvoltage\tdims=1\n")),
        Just("Values:\n".to_owned()),
        Just("Binary:\n".to_owned()),
        Just(" 0 1.0,2.0\n".to_owned()),
    ];
    let lines = prop::collection::vec(line, 0..20);
    (lines, prop::collection::vec(any::<u8>(), 0..64))
        .prop_map(|(lines, tail)| [lines.concat().into_bytes(), tail].concat())
}

proptest! {
    #[test]
    fn random_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..2000)) {
        let _ = read_raw(&bytes[..]);
    }

    #[test]
    fn shuffled_headers_never_panic(bytes in header_soup()) {
        let _ = read_raw(&bytes[..]);
    }

    #[test]
    fn damaged_real_files_never_panic(
        at in any::<prop::sample::Index>(),
        byte in any::<u8>(),
        cut in any::<prop::sample::Index>(),
        binary: bool,
    ) {
        let encoding = if binary { RawEncoding::Binary } else { RawEncoding::Ascii };
        let mut bytes = write(&[table("ac", true, &[Quantity::Frequency; 3], 4)], encoding);
        // Only the two newlines at the end of ASCII data can go unnoticed.
        let needed = if binary { bytes.len() } else { bytes.len() - 1 };
        prop_assert!(read_raw(&bytes[..cut.index(needed)]).is_err());
        let position = at.index(bytes.len());
        bytes[position] = byte;
        let _ = read_raw(&bytes[..]);
    }

    #[test]
    fn any_values_round_trip(
        rows in prop::collection::vec(any::<[f64; 4]>(), 0..20),
        complex: bool,
        binary: bool,
    ) {
        let encoding = if binary { RawEncoding::Binary } else { RawEncoding::Ascii };
        let count = if complex { 2 } else { 4 };
        let info = table("tran", complex, &vec![Quantity::Voltage; count], 0).info;
        let mut out = Cursor::new(Vec::new());
        let mut writer = RawWriter::new(&mut out, encoding);
        writer.begin(&info).unwrap();
        for row in &rows {
            writer.row(row).unwrap();
        }
        writer.end().unwrap();
        drop(writer);
        let plots = read_raw(&out.into_inner()[..]).unwrap();
        let columns = &plots[0].table.columns;
        let width = if complex { 2 } else { 1 };
        for (r, row) in rows.iter().enumerate() {
            for (i, value) in row.iter().enumerate() {
                let read = columns[i / width][r * width + i % width];
                prop_assert!(read == *value || (read.is_nan() && value.is_nan()));
            }
        }
    }
}

#[test]
fn names_are_those_that_ngspice_writes() {
    let named = |name: &str, quantity| {
        let mut table = table("op", false, &[quantity], 1);
        table.info.variables[0].name = name.to_owned();
        let mut out = Vec::new();
        write_raw_table(&mut out, &table).unwrap();
        let variable = read_raw(Cursor::new(out)).unwrap().remove(0).table.info.variables.remove(0);
        (variable.name, variable.quantity)
    };
    for (name, quantity, expected, kind) in [
        ("i(v1)", Quantity::Current, "i(v1)", Quantity::Current),
        ("i(x1.x2.vm)", Quantity::Current, "i(v.x1.x2.vm)", Quantity::Current),
        ("i(v.x1.vm)", Quantity::Current, "i(v.x1.vm)", Quantity::Current),
        ("v(x1.a)", Quantity::Voltage, "v(x1.a)", Quantity::Voltage),
        ("@x1.m1[id]", Quantity::Other, "i(@m.x1.m1[id])", Quantity::Current),
        ("@m.x1.m1[vgs]", Quantity::Other, "v(@m.x1.m1[vgs])", Quantity::Voltage),
        ("@m1[gm]", Quantity::Other, "@m1[gm]", Quantity::Other),
        ("i(v1.2)", Quantity::Current, "i(v1.2)", Quantity::Current),
        ("@r1.a[i]", Quantity::Other, "i(@r1.a[i])", Quantity::Current),
        ("@i1[current]", Quantity::Other, "i(@i1[current])", Quantity::Current),
        ("@r1[2][i]", Quantity::Other, "i(@r1[2][i])", Quantity::Current),
        ("i(v1)-i(x1.v2)", Quantity::Other, "i(v1)-i(x1.v2)", Quantity::Other),
    ] {
        assert_eq!(named(name, quantity), (expected.to_owned(), kind), "{name}");
    }
}
