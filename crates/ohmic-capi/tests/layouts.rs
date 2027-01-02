//! Layouts compared with their schematics.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod common;

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use common::*;
use ohmic_capi::*;
use ohmic_lvs::{DeviceName, Report, Size};
use ohmic_report::layout::{Input, Process, Watch};
use ohmic_report::lvs::{Compared, Job, compared, json};

const MATCH: i32 = 1;
const MISMATCH: i32 = 2;

fn lvs(name: &str) -> String {
    in_repository(&format!("examples/lvs/{name}"))
}

/// Compares two files, and returns the status with the comparison and the messages.
fn compare_files(
    files: [&str; 2],
    options: Option<OhmicLayoutOptions>,
) -> (i32, *mut OhmicComparison, *mut OhmicMessages) {
    let paths = files.map(c_text);
    let [layout, schematic] =
        paths.each_ref().map(|path| OhmicInput { path: path.as_ptr(), ..zeroed!(OhmicInput) });
    compare_inputs(&layout, &schematic, options)
}

fn compare_inputs(
    layout: &OhmicInput,
    schematic: &OhmicInput,
    options: Option<OhmicLayoutOptions>,
) -> (i32, *mut OhmicComparison, *mut OhmicMessages) {
    let options = options.as_ref().map_or(null(), |options| &raw const *options);
    let (mut comparison, mut messages) = (null_mut(), null_mut());
    let status = c!(ohmic_compare(
        &raw const *layout,
        &raw const *schematic,
        options,
        &raw mut comparison,
        &raw mut messages
    ));
    (status, comparison, messages)
}

fn sky130() -> OhmicLayoutOptions {
    OhmicLayoutOptions { process: c"sky130".as_ptr(), ..zeroed!(OhmicLayoutOptions) }
}

/// The same comparison by the library for Rust.
fn in_rust(files: [&str; 2]) -> Compared {
    let [layout, schematic] = files.map(|path| Input { path: path.into(), content: None });
    let job = Job {
        layout,
        schematic,
        cells: [None, None],
        rules: Vec::new(),
        libraries: Vec::new(),
        dialect: None,
        flat: false,
        process: Process { name: Some("sky130".into()), ..Process::default() },
        variable: |_| None,
    };
    let cancel = ohmic_base::CancelToken::default();
    let (progress, tell) = (&mut |_: f64| (), &mut |_: ohmic_report::layout::Note<'_>| ());
    compared(&job, &mut Watch { cancel: &cancel, progress, tell }).unwrap()
}

fn same_lonely(found: &[&OhmicLonelyDevice], expected: &[DeviceName]) {
    assert_eq!(found.len(), expected.len());
    for (found, expected) in found.iter().zip(expected) {
        assert_eq!(text(found.name), expected.name);
        assert_eq!(text(found.model), expected.class);
        assert_eq!(found.joined, expected.count);
        let nets: Vec<_> = expected.nets.iter().map(|(_, net)| net.clone()).collect();
        assert_eq!(texts(found.nets, found.pin_count), nets);
        assert_eq!(texts(found.pins, found.pin_count).len(), nets.len());
    }
}

fn same_classes(found: &OhmicComparisonData, report: &Report) {
    let classes = records(found.classes, found.class_count);
    assert_eq!(classes.len(), report.classes.len());
    for (found, expected) in classes.iter().zip(&report.classes) {
        assert_eq!(text(found.name), expected.name);
        assert_eq!(text(found.kind), format!("{:?}", expected.kind).to_lowercase());
        assert_eq!(
            [found.drawn, found.devices, found.left_out],
            [expected.drawn, expected.devices, expected.left_out]
        );
        assert_eq!(texts(found.compared, found.compared_count), expected.sizes);
        assert_eq!(texts(found.not_compared, found.not_compared_count), expected.ignored);
        assert_eq!(found.only_pins == 1, expected.is_only_pins);
    }
}

fn same_sizes(found: &OhmicComparisonData, report: &Report) {
    let sizes = records(found.sizes, found.size_count);
    assert_eq!(sizes.len(), report.sizes.len());
    for (found, expected) in sizes.iter().zip(&report.sizes) {
        assert_eq!(text(found.size), expected.size);
        for side in 0..2 {
            assert_eq!(text(found.devices[side]), expected.devices[side].name);
            match &expected.values[side] {
                Some(Size::Number(value)) => {
                    assert_eq!(found.numbers[side].to_bits(), value.to_bits());
                    assert!(found.texts[side].is_null());
                }
                other => {
                    assert!(found.numbers[side].is_nan());
                    assert_eq!(found.texts[side].is_null(), other.is_none());
                }
            }
        }
    }
}

/// Everything in the data is that of the library for Rust.
fn same(found: &OhmicComparisonData, files: [&str; 2], expected: &Compared) {
    let report = &expected.report;
    assert_eq!(text(found.json), json(files.map(std::path::Path::new), expected).to_string());
    assert_eq!(found.nets, report.nets);
    assert_eq!(found.named_nets, report.named);
    assert_eq!(found.cells.map(maybe), report.cells);
    let once = records(found.compared_once, found.compared_once_count);
    let once: Vec<_> = once.iter().map(|cell| (text(cell.name), cell.calls)).collect();
    let cells = expected.once.iter().map(|cell| (cell.name.clone(), cell.calls));
    assert_eq!(once, cells.collect::<Vec<_>>());
    assert_eq!(texts(found.not_checked, found.not_checked_count), report.not_checked);
    same_classes(found, report);
    same_sizes(found, report);
    let pins = records(found.pins, found.pin_count);
    assert_eq!(pins.len(), report.pins.len());
    for (found, expected) in pins.iter().zip(&report.pins) {
        assert_eq!(
            (text(found.pin), found.nets.map(maybe)),
            (expected.pin.clone(), expected.nets.clone())
        );
    }
    for (found, expected) in [
        (records(found.shorts, found.short_count), &report.shorts),
        (records(found.opens, found.open_count), &report.opens),
    ] {
        assert_eq!(found.len(), expected.len());
        for (found, expected) in found.iter().zip(expected) {
            assert_eq!(text(found.net), expected.net);
            assert_eq!(texts(found.parts, found.part_count), expected.parts);
        }
    }
    let wrong = records(found.wrong_pins, found.wrong_pin_count);
    assert_eq!(wrong.len(), report.wrong_pins.len());
    for (found, expected) in wrong.iter().zip(&report.wrong_pins) {
        assert_eq!(found.nets.map(text), expected.nets);
        assert_eq!(
            found.devices.map(text),
            expected.devices.each_ref().map(|one| one.name.clone())
        );
    }
    let lonely = records(found.lonely_in_layout, found.lonely_in_layout_count);
    same_lonely(&lonely, report.lonely(ohmic_lvs::Side::Layout));
    let lonely = records(found.lonely_in_schematic, found.lonely_in_schematic_count);
    same_lonely(&lonely, report.lonely(ohmic_lvs::Side::Schematic));
}

#[test]
fn a_layout_matches_its_schematic_and_not_another_one() {
    let wide = written(
        "wide.spice",
        "An inverter\n.subckt inverter a y vdd vss\n\
         Xn y a vss vss sky130_fd_pr__nfet_01v8 w=0.9 l=0.15\n\
         Xp y a vdd vdd sky130_fd_pr__pfet_01v8_hvt w=2 l=0.15\n.ends\n.end\n",
    );
    let crossed = written(
        "crossed.spice",
        "An inverter\n.subckt inverter a y vdd vss\n\
         Xn vss a y vss sky130_fd_pr__nfet_01v8 w=0.65 l=0.15\n\
         Xp y y vdd vdd sky130_fd_pr__pfet_01v8_hvt w=2 l=0.15\n.ends\n.end\n",
    );
    for (layout, schematic, verdict) in [
        (lvs("inverter.gds"), lvs("inverter.spice"), MATCH),
        (lvs("inverter.oas"), lvs("inverter.spice"), MATCH),
        (lvs("inverter.gds"), lvs("inverter_open.spice"), MISMATCH),
        (lvs("inverter.gds"), wide, MISMATCH),
        (lvs("inverter.gds"), crossed, MISMATCH),
    ] {
        let files = [&*layout, &*schematic];
        let (status, comparison, said) = compare_files(files, Some(sky130()));
        assert_eq!(status, OK, "{}", error());
        let found = record(ohmic_comparison_data_of(comparison));
        assert_eq!(found.verdict, verdict, "{}", text(found.json));
        let expected = in_rust(files);
        same(found, files, &expected);
        // The circuit of the layout comes with it.
        let circuit = record(found.extraction);
        assert_eq!(text(circuit.netlist), expected.extracted.unwrap().netlist);
        // Both lists say the same.
        assert_eq!(messages(said), messages(ohmic_comparison_messages(comparison)));
        assert_eq!(found.warning_count, messages(said).len());
        ohmic_messages_free(said);
        ohmic_comparison_free(comparison);
    }
}

#[test]
fn netlists_from_memory() {
    let [layout, schematic] =
        ["inverter_open.spice", "inverter.spice"].map(|name| std::fs::read(lvs(name)).unwrap());
    let given = |text: &Vec<u8>| OhmicInput {
        data: text.as_ptr().cast(),
        data_size: text.len(),
        cell: c"inverter".as_ptr(),
        ..zeroed!(OhmicInput)
    };
    let (status, comparison, said) = compare_inputs(&given(&layout), &given(&schematic), None);
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_comparison_data_of(comparison));
    assert_eq!(found.verdict, MISMATCH);
    assert!(found.extraction.is_null());
    assert_eq!(found.cells.map(text), ["inverter", "inverter"]);
    assert!(text(found.json).contains(r#""layout":"<layout>""#), "{}", text(found.json));
    assert_eq!(records(found.lonely_in_layout, found.lonely_in_layout_count).len(), 1);
    ohmic_comparison_free(comparison);
    ohmic_messages_free(said);
    // Without the cell it is the only one that no other uses, and a cell that is not there is an error.
    let other = OhmicInput { cell: c"nand".as_ptr(), ..given(&layout) };
    let (status, comparison, said) = compare_inputs(&other, &given(&schematic), None);
    assert_ne!(status, OK);
    assert!(comparison.is_null() && error().contains("nand"), "{}", error());
    ohmic_messages_free(said);
}

#[test]
fn repeated_cells_are_named_unless_all_is_flat() {
    let circuit = |net: &str| {
        let name = |at: usize| match at {
            0 => "a".to_owned(),
            10 => "y".to_owned(),
            at => format!("{net}{at}"),
        };
        let chain = (0..10)
            .map(|at| format!("M{at} {} {} v v nch w=2u l=1u\n", name(at + 1), name(at)))
            .collect::<String>();
        let calls =
            (0..20).map(|at| format!("X{at} n{at} n{} 0 blk\n", at + 1)).collect::<String>();
        format!("Cells\n.subckt blk a y v\n{chain}.ends\n.subckt top n0 n20\n{calls}.ends\n")
    };
    let files = [written("once-a.spice", &circuit("m")), written("once-b.spice", &circuit("z"))];
    let files = files.each_ref().map(String::as_str);
    for (flat, expected) in [(0, vec![("blk".to_owned(), [20, 20])]), (1, Vec::new())] {
        let options = OhmicLayoutOptions { flat, ..zeroed!(OhmicLayoutOptions) };
        let (status, comparison, said) = compare_files(files, Some(options));
        assert_eq!(status, OK, "{}", error());
        let found = record(ohmic_comparison_data_of(comparison));
        let once = records(found.compared_once, found.compared_once_count);
        let once: Vec<_> = once.iter().map(|cell| (text(cell.name), cell.calls)).collect();
        assert_eq!((found.verdict, once), (MATCH, expected));
        assert_eq!(text(found.json).contains(r#""name":"blk""#), flat == 0);
        ohmic_messages_free(said);
        ohmic_comparison_free(comparison);
    }
}

#[test]
fn rules_decide_and_their_mistakes_are_told() {
    let files = [lvs("inverter_layout.spice"), lvs("inverter.spice")];
    let files = files.each_ref().map(String::as_str);
    let wrong = OhmicLayoutOptions {
        rules_text: c"nonsense here\n".as_ptr(),
        ..zeroed!(OhmicLayoutOptions)
    };
    let (status, comparison, said) = compare_files(files, Some(wrong));
    assert_eq!((status, comparison), (NETLIST, null_mut()), "{}", error());
    assert_eq!(ohmic_messages_about(said, 0), 6);
    assert_eq!(text(ohmic_messages_path(said, 0)), "<rules>");
    assert_eq!(ohmic_messages_line(said, 0), 1);
    ohmic_messages_free(said);

    // What is for a layout has no effect on a netlist, and a warning says so.
    let (status, comparison, said) = compare_files(files, Some(sky130()));
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_comparison_data_of(comparison));
    assert_eq!((found.verdict, found.warning_count), (MATCH, 1));
    assert!(messages(said)[0].contains("only for a layout"), "{}", messages(said)[0]);
    assert_eq!(ohmic_messages_about(said, 0), 4);
    let (mut x, mut y) = (7.0, 7.0);
    assert_eq!(c!(ohmic_messages_position(said, 0, &raw mut x, &raw mut y)), NOT_FOUND);
    ohmic_messages_free(said);
    ohmic_comparison_free(comparison);
}

#[test]
fn black_boxes_are_compared_by_their_pins() {
    let paths = [lvs("pads.gds"), lvs("pads.spice")];
    let paths = paths.each_ref().map(String::as_str);
    let with = |name: &*const std::ffi::c_char| OhmicLayoutOptions {
        black_boxes: std::ptr::from_ref(name),
        black_box_count: 1,
        ..sky130()
    };
    let (status, comparison, said) = compare_files(paths, Some(with(&c"esd_*".as_ptr())));
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_comparison_data_of(comparison));
    assert_eq!((found.verdict, found.warning_count), (MATCH, 0));
    assert_eq!(texts(found.not_checked, found.not_checked_count), ["the inside of `esd_pad`"]);
    let extraction = record(found.extraction);
    let gaps = texts(extraction.not_checked, extraction.not_checked_count);
    assert_eq!(gaps, ["the inside of `esd_pad`"]);
    let devices = records(extraction.devices, extraction.device_count);
    assert_eq!((text(devices[0].model), devices[0].net_count), ("esd_pad".into(), 4));
    ohmic_messages_free(said);
    ohmic_comparison_free(comparison);

    let (status, _, said) = compare_files(paths, Some(with(&c"pad".as_ptr())));
    assert_eq!(status, NETLIST);
    assert!(messages(said)[0].contains("fits the black box `pad`"), "{}", messages(said)[0]);
    ohmic_messages_free(said);
}

#[test]
fn a_schematic_in_verilog_has_libraries() {
    let paths = [lvs("inverter.gds"), lvs("inverter.v")];
    let paths = paths.each_ref().map(String::as_str);
    let library = [c_text(&lvs("cells.spice"))];
    let library = [library[0].as_ptr()];
    let rules = c".supply vdd vpwr\n.supply vss vgnd\n.device sky130_inv_2 kind=cell\n";
    let with = |rules_text, library_count| OhmicLayoutOptions {
        rules_text,
        libraries: library.as_ptr(),
        library_count,
        ..sky130()
    };
    let (status, comparison, said) =
        compare_files(paths, Some(with(c".supply vdd vpwr\n.supply vss vgnd\n".as_ptr(), 1)));
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_comparison_data_of(comparison));
    assert_eq!((found.verdict, found.warning_count, found.not_checked_count), (MATCH, 0, 0));
    ohmic_messages_free(said);
    ohmic_comparison_free(comparison);

    let (status, _, said) = compare_files(paths, Some(with(c"".as_ptr(), 0)));
    assert_eq!(status, NETLIST);
    assert!(messages(said)[0].contains("sky130_inv_2"), "{}", messages(said)[0]);
    ohmic_messages_free(said);

    // As a box the cell has pins only, which the result names. The transistors have no partner then.
    let (status, comparison, said) = compare_files(paths, Some(with(rules.as_ptr(), 0)));
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_comparison_data_of(comparison));
    assert_eq!(found.verdict, MISMATCH);
    let gaps = texts(found.not_checked, found.not_checked_count);
    assert!(gaps.contains(&"the inside of `sky130_inv_2`".to_owned()), "{gaps:?}");
    ohmic_messages_free(said);
    ohmic_comparison_free(comparison);

    let (status, extraction, _) = {
        let path = c_text(paths[0]);
        let input = OhmicInput { path: path.as_ptr(), ..zeroed!(OhmicInput) };
        let (mut extraction, mut said) = (null_mut(), null_mut());
        let options = with(null(), 1);
        let call = c!(ohmic_extract(
            &raw const input,
            &raw const options,
            &raw mut extraction,
            &raw mut said
        ));
        (call, extraction, said)
    };
    assert_eq!((status, extraction), (ARGUMENT, null_mut()));
}

#[test]
fn what_cannot_be_compared_is_an_error() {
    let (gds, netlist) = (lvs("inverter.gds"), lvs("inverter.spice"));
    let refused =
        |files: [&str; 2], options: Option<OhmicLayoutOptions>, status: i32, why: &str| {
            let (found, comparison, said) = compare_files(files, options);
            assert_eq!(found, status, "{}", error());
            assert!(comparison.is_null() && error().contains(why), "{}", error());
            ohmic_messages_free(said);
        };
    refused([&gds, &netlist], None, ARGUMENT, "a layout needs `process`: `sky130`");
    refused([&gds, "/nowhere.spice"], Some(sky130()), FILE, "cannot read `/nowhere.spice`");
    let unknown = OhmicLayoutOptions { process: c"n7".as_ptr(), ..sky130() };
    refused([&gds, &netlist], Some(unknown), ARGUMENT, "`n7` is no file and none of");
    let choices = [c"mim".as_ptr()];
    let choice = OhmicLayoutOptions { choices: choices.as_ptr(), choice_count: 1, ..sky130() };
    refused([&gds, &netlist], Some(choice), ARGUMENT, "`name=value`, but this is `mim`");
    let dialect = OhmicLayoutOptions { dialect: c"fortran".as_ptr(), ..sky130() };
    refused([&gds, &netlist], Some(dialect), ARGUMENT, "fortran");

    let none = zeroed!(OhmicInput);
    let (status, _, _) = compare_inputs(&none, &none, None);
    assert_eq!((status, &*error()), (ARGUMENT, "the layout has neither `path` nor `data`"));
    let none = OhmicInput { data_size: 1, ..none };
    let (status, _, _) = compare_inputs(&none, &none, None);
    assert_eq!((status, &*error()), (ARGUMENT, "`data` of the layout is null"));
}

#[test]
fn a_damaged_layout_is_an_error_about_the_layout() {
    let schematic = c_text(&lvs("inverter.spice"));
    let schematic = OhmicInput { path: schematic.as_ptr(), ..zeroed!(OhmicInput) };
    let whole = std::fs::read(lvs("inverter.gds")).unwrap();
    let path = c"cell.gds";
    for (size, why) in [(400, "ends too early"), (0, "the file is empty")] {
        let input = OhmicInput {
            path: path.as_ptr(),
            data: whole.as_ptr().cast(),
            data_size: size,
            ..zeroed!(OhmicInput)
        };
        let (status, comparison, said) = compare_inputs(&input, &schematic, Some(sky130()));
        assert_eq!((status, comparison), (NETLIST, null_mut()), "{}", error());
        assert!(error().contains(why), "{}", error());
        assert_eq!(ohmic_messages_count(said), 1);
        assert!(text(ohmic_messages_text(said, 0)).contains(why));
        assert_eq!(text(ohmic_messages_path(said, 0)), "cell.gds");
        assert_eq!((ohmic_messages_severity(said, 0), ohmic_messages_about(said, 0)), (2, 4));
        ohmic_messages_free(said);
    }
}

#[test]
fn a_layout_alone() {
    let bytes = std::fs::read(lvs("inverter.gds")).unwrap();
    let input =
        OhmicInput { data: bytes.as_ptr().cast(), data_size: bytes.len(), ..zeroed!(OhmicInput) };
    let take = |options: &OhmicLayoutOptions| {
        let (mut extraction, mut said) = (null_mut(), null_mut());
        let (place, messages) = (&raw mut extraction, &raw mut said);
        let status = c!(ohmic_extract(&raw const input, &raw const *options, place, messages));
        (status, extraction, said)
    };
    let (status, extraction, said) = take(&sky130());
    assert_eq!(status, OK, "{}", error());
    let found = record(ohmic_extraction_data_of(extraction));
    assert_eq!(text(found.cell), "inverter");
    let mut pins = texts(found.pins, found.pin_count);
    pins.sort();
    assert_eq!(pins.len(), 4, "{pins:?}");
    let nets = texts(found.nets, found.net_count);
    let devices = records(found.devices, found.device_count);
    assert!(!devices.is_empty());
    for device in devices {
        assert!(text(device.model).starts_with("sky130_fd_pr__"));
        assert!(texts(device.nets, device.net_count).iter().all(|net| nets.contains(net)));
        let sizes = texts(device.size_names, device.size_count);
        let width = sizes.iter().position(|name| name == "w").unwrap();
        assert!(array(device.sizes, device.size_count)[width] > 0.0);
    }
    assert!(text(found.netlist).contains(".subckt inverter"), "{}", text(found.netlist));
    assert_eq!(messages(ohmic_extraction_messages(extraction)), messages(said));
    ohmic_messages_free(said);
    ohmic_extraction_free(extraction);

    let (status, extraction, _) =
        take(&OhmicLayoutOptions { rules_text: c"x".as_ptr(), ..sky130() });
    assert_eq!((status, extraction), (ARGUMENT, null_mut()));
    assert!(
        error().starts_with("rules, libraries, a dialect and `flat` are for a comparison"),
        "{}",
        error()
    );
}

/// One record of a file in GDSII.
fn gds(kind: u16, data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len() + 4).unwrap();
    [&length.to_be_bytes(), &kind.to_be_bytes(), data].concat()
}

/// A rectangle in nanometres.
fn rectangle(layer: i16, [left, bottom, right, top]: [i32; 4]) -> Vec<u8> {
    let corners = [left, bottom, right, bottom, right, top, left, top, left, bottom];
    let corners: Vec<u8> = corners.iter().flat_map(|value| value.to_be_bytes()).collect();
    [
        gds(0x0800, &[]),
        gds(0x0D02, &layer.to_be_bytes()),
        gds(0x0E02, &20_i16.to_be_bytes()),
        gds(0x1003, &corners),
        gds(0x1100, &[]),
    ]
    .concat()
}

#[test]
fn messages_about_a_layout_have_their_place() {
    let mut layout = std::fs::read(lvs("inverter.gds")).unwrap();
    let end = gds(0x0700, &[]);
    let end = layout.windows(end.len()).rposition(|bytes| bytes == end).unwrap();
    // Polysilicon over diffusion without an implant makes no transistor.
    let extra =
        [rectangle(65, [20_000, 0, 21_000, 1_000]), rectangle(66, [20_400, -200, 20_600, 1_200])];
    layout.splice(end..end, extra.concat());
    let given =
        OhmicInput { data: layout.as_ptr().cast(), data_size: layout.len(), ..zeroed!(OhmicInput) };
    let path = c_text(&lvs("inverter.spice"));
    let schematic = OhmicInput { path: path.as_ptr(), ..zeroed!(OhmicInput) };
    let (status, comparison, said) = compare_inputs(&given, &schematic, Some(sky130()));
    assert_eq!((status, comparison), (NETLIST, null_mut()));
    let all = messages(said);
    let at = all.iter().position(|text| text.contains("make no transistor")).unwrap();
    assert!(all[at].starts_with("<layout>: "), "{}", all[at]);
    assert_eq!((ohmic_messages_severity(said, at), ohmic_messages_about(said, at)), (2, 4));
    let (mut x, mut y) = (0.0, 7.0);
    assert_eq!(c!(ohmic_messages_position(said, at, &raw mut x, &raw mut y)), OK);
    assert!((x - 20.4).abs() < 1e-9 && y.abs() < 1e-9, "{x} {y}");
    ohmic_messages_free(said);
}

unsafe extern "C" fn count(done: f64, user: *mut c_void) -> i32 {
    // SAFETY: the test passes a list that lives longer than the call.
    unsafe { &mut *user.cast::<Vec<f64>>() }.push(done);
    0
}

#[test]
fn progress_and_a_stop() {
    let files = [lvs("inverter.gds"), lvs("inverter.spice")];
    let files = files.each_ref().map(String::as_str);
    let mut told: Vec<f64> = Vec::new();
    let user = (&raw mut told).cast();
    let options = OhmicLayoutOptions { progress: Some(count), user, ..sky130() };
    let (status, comparison, said) = compare_files(files, Some(options));
    assert_eq!(status, OK);
    assert_eq!(told.last(), Some(&1.0));
    assert!(told.is_sorted());
    ohmic_comparison_free(comparison);
    ohmic_messages_free(said);

    let stop = stop_handle();
    assert_eq!(ohmic_stop_request(stop), OK);
    let options = OhmicLayoutOptions { stop, ..sky130() };
    let (status, comparison, _) = compare_files(files, Some(options));
    assert_eq!((status, comparison), (STOPPED, null_mut()));
    ohmic_stop_free(stop);
}
