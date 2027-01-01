//! Devices of SG13G2 and GF180MCU, drawn by hand.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod common;

use common::{Cell, errors, find, lines, try_find_with};
use ohmic_extract::Options;

/// The frame around a box: `[left, bottom, right, top]` inside, and how wide it is.
fn frame([left, bottom, right, top]: [i32; 4], width: i32) -> [[i32; 4]; 4] {
    let [l, b, r, t] = [left - width, bottom - width, right + width, top + width];
    [[l, b, r, bottom], [l, top, r, t], [l, bottom, left, top], [right, bottom, r, top]]
}

mod ihp {
    use super::*;

    const ACTIV: (u16, u16) = (1, 0);
    const MASK: (u16, u16) = (1, 20);
    const POLY: (u16, u16) = (5, 0);
    const CONT: (u16, u16) = (6, 0);
    const NSD_BLOCK: (u16, u16) = (7, 21);
    const MET1: (u16, u16) = (8, 0);
    const MET1_TEXT: (u16, u16) = (8, 25);
    const PSD: (u16, u16) = (14, 0);
    const TRANS: (u16, u16) = (26, 0);
    const COIL: (u16, u16) = (27, 0);
    const COIL_PIN: (u16, u16) = (27, 2);
    const NWELL: (u16, u16) = (31, 0);
    const NBULAY: (u16, u16) = (32, 0);
    const EMWIND: (u16, u16) = (33, 0);
    const TEXT: (u16, u16) = (63, 0);
    const TOP2: (u16, u16) = (134, 0);

    #[test]
    fn a_bipolar_transistor_counts_its_emitters() {
        let transistor = |emitters: &[[i32; 4]]| {
            Cell::new("npn")
                .boxes(TRANS, &[[-3000, -3000, 8000, 5000]])
                .boxes(ACTIV, &[[0, -1000, 5000, -500]])
                .boxes(NSD_BLOCK, &[[0, 0, 5000, 2000]])
                .boxes(EMWIND, emitters)
                .boxes(MASK, emitters)
                .boxes(CONT, &[[200, -830, 360, -670], [200, 200, 360, 360]])
                .boxes(MET1, &[[100, -900, 500, -600], [100, 100, 500, 500]])
                .boxes(MET1, &[[900, 400, 3200, 1500]])
                .text(MET1_TEXT, [300, -700], "C")
                .text(MET1_TEXT, [300, 300], "B")
                .text(MET1_TEXT, [1500, 1000], "E")
        };
        let two = transistor(&[[1000, 500, 1070, 1400], [3000, 500, 3070, 1400]]);
        let (devices, warnings) = find("sg13g2", vec![two]);
        assert_eq!(devices, ["npn13G2: C B E sub we=0.00000007 le=0.0000009 nx=2"]);
        assert!(warnings.is_empty(), "{warnings:?}");
        let unlike = transistor(&[[1000, 500, 1070, 1400], [3000, 500, 3070, 1300]]);
        assert!(errors("sg13g2", vec![unlike]).contains("the pieces of `emit`"));
    }

    #[test]
    fn diffusion_around_an_emitter_is_no_collector() {
        let transistor = Cell::new("npn")
            .boxes(TRANS, &[[-3000, -3000, 9000, 7000]])
            .boxes(MASK, &frame([1000, 500, 1300, 3000], 1000))
            .boxes(ACTIV, &[[1000, 500, 1300, 3000], [5000, 0, 5500, 4000]])
            .boxes(EMWIND, &[[1100, 600, 1200, 2900]])
            .boxes(CONT, &[[200, 1000, 360, 1160], [5170, 1000, 5330, 1160]])
            .boxes(MET1, &[[100, 900, 500, 1300], [5100, 900, 5400, 1300], [1050, 550, 1250, 2950]])
            .text(MET1_TEXT, [300, 1100], "B")
            .text(MET1_TEXT, [5200, 1100], "C")
            .text(MET1_TEXT, [1150, 1100], "E");
        let (devices, _) = find("sg13g2", vec![transistor]);
        assert_eq!(devices, ["npn13G2l: C B E sub we=0.0000001 le=0.0000023 nx=1"]);
    }

    /// A transistor in a ring of contacts to the substrate.
    fn in_a_ring() -> Cell {
        Cell::new("fet")
            .boxes(ACTIV, &[[0, 0, 850, 500]])
            .boxes(POLY, &[[350, -150, 500, 650]])
            .boxes(ACTIV, &frame([-1000, -1000, 2000, 1500], 300))
            .boxes(PSD, &frame([-1000, -1000, 2000, 1500], 300))
    }

    #[test]
    fn a_text_makes_a_transistor_one_for_radio_frequencies() {
        let name = |cell: Cell| {
            let (devices, warnings) = find("sg13g2", vec![cell]);
            let name = devices[0].split(':').next().unwrap().to_owned();
            (name, warnings)
        };
        assert_eq!(name(in_a_ring()).0, "sg13_lv_nmos");
        for at in [[-500, 1000], [-1100, 0]] {
            let (found, warnings) = name(in_a_ring().text(TEXT, at, "rfnmos"));
            assert_eq!((found.as_str(), warnings.len()), ("rfnmos", 0), "{warnings:?}");
        }
        let (found, warnings) = name(in_a_ring().text(TEXT, [5000, 0], "rfnmos"));
        assert_eq!(found, "sg13_lv_nmos", "the text is outside");
        assert!(warnings[0].contains("the text `rfnmos` marks no device"), "{warnings:?}");
    }

    /// Two gates, each with one finger between those of the other.
    fn varactor(finger: i32) -> Cell {
        Cell::new("varactor")
            .boxes(ACTIV, &[[6575, 1635, 8245, 5925]])
            .boxes(ACTIV, &[[7370, 5925, 7610, 6685], [7370, 875, 7610, 1635]])
            .boxes(POLY, &[[7065, finger, 7365, 5775], [7615, 1785, 7915, 5525]])
            .boxes(POLY, &[[7065, 5775, 7915, 6275], [7065, 1285, 7915, 1785]])
            .boxes(PSD, &[[7270, 6025, 7710, 6785], [7270, 775, 7710, 1535]])
            .boxes(NWELL, &[[6335, 1395, 8485, 6165]])
            .boxes(NBULAY, &[[6575, 1635, 8245, 5925]])
    }

    #[test]
    fn a_varactor_with_two_gates_is_measured_at_its_fingers() {
        let marked = |cell: Cell| cell.text(TEXT, [6800, 3000], "SVaricap");
        let (devices, warnings) = find("sg13g2", vec![marked(varactor(2035))]);
        assert_eq!(devices.len(), 1, "{devices:?}");
        let device = &devices[0];
        assert!(device.starts_with("sg13_hv_svaricap: "), "{device}");
        assert!(device.ends_with(" sub w=0.00000374 l=0.0000003 nx=1"), "{device}");
        assert!(warnings.is_empty(), "{warnings:?}");
        let uneven = errors("sg13g2", vec![marked(varactor(3035))]);
        assert!(uneven.contains("not drawn as regularly"), "{uneven}");
        let plain = errors("sg13g2", vec![varactor(2035)]);
        assert!(plain.contains("a `sg13_hv_svaricap` has no text `svaricap`"), "{plain}");
    }

    /// A square coil with ends at the bottom, and its turns from the outer one.
    fn coil(text: &str, turn: &[[i32; 4]]) -> Cell {
        let ends = [[11000, -5000, 13000, 0], [17000, -5000, 19000, 0]];
        Cell::new("coil")
            .boxes(TOP2, turn)
            .boxes(TOP2, &ends)
            .boxes(COIL, &[[-2000, -5000, 32000, 32000]])
            .boxes(COIL_PIN, &ends.map(|[left, bottom, right, _]| [left, bottom, right, -4000]))
            .text(TEXT, [15000, 15000], text)
    }

    #[test]
    fn a_coil_is_measured_through_its_middle() {
        let turn = [
            [0, 0, 13000, 2000],
            [17000, 0, 30000, 2000],
            [0, 2000, 2000, 30000],
            [28000, 2000, 30000, 30000],
            [2000, 28000, 28000, 30000],
        ];
        let (devices, _) = find("sg13g2", vec![coil("inductor2_x", &turn)]);
        assert_eq!(devices.len(), 1, "{devices:?}");
        let sizes = " sub w=0.000002 s=0.000004 d=0.000026 nr_r=1";
        assert!(devices[0].starts_with("inductor: ") && devices[0].ends_with(sizes), "{devices:?}");
        let mut wide = turn;
        wide[2][2] = 3000;
        let uneven = errors("sg13g2", vec![coil("inductor2_x", &wide)]);
        assert!(uneven.contains("not drawn as regularly"), "{uneven}");
    }
}

mod gf {
    use super::*;

    const COMP: (u16, u16) = (22, 0);
    const DNWELL: (u16, u16) = (12, 0);
    const LVPWELL: (u16, u16) = (204, 0);
    const NWELL: (u16, u16) = (21, 0);
    const POLY: (u16, u16) = (30, 0);
    const PPLUS: (u16, u16) = (31, 0);
    const NPLUS: (u16, u16) = (32, 0);
    const MET2: (u16, u16) = (36, 0);
    const MET2_TEXT: (u16, u16) = (36, 10);
    const VIA2: (u16, u16) = (38, 0);
    const MET3: (u16, u16) = (42, 0);
    const MET3_TEXT: (u16, u16) = (42, 10);
    const RESISTOR: (u16, u16) = (62, 0);
    const FUSETOP: (u16, u16) = (75, 0);
    const RES: (u16, u16) = (110, 5);
    const DIODE: (u16, u16) = (115, 5);
    const BIPOLAR: (u16, u16) = (118, 5);
    const WELL_DIODE: (u16, u16) = (153, 51);
    const CAPACITOR: (u16, u16) = (166, 5);

    fn with(choices: &[(&str, &str)], cell: Cell) -> Result<Vec<String>, String> {
        let found = try_find_with("gf180mcu", choices, vec![cell], &Options::default());
        found.map(|found| lines(&found)).map_err(|problems| {
            problems.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n")
        })
    }

    #[test]
    fn options_say_what_a_plate_between_metals_is() {
        let plate = || {
            Cell::new("mim")
                .boxes(MET2, &[[0, 0, 7000, 7000]])
                .boxes(FUSETOP, &[[1000, 1000, 6000, 5000]])
                .boxes(VIA2, &[[2000, 2000, 2260, 2260]])
                .boxes(MET3, &[[1500, 1500, 9000, 3000]])
                .text(MET2_TEXT, [100, 100], "BOTTOM")
                .text(MET3_TEXT, [8000, 2000], "TOP")
        };
        let found = with(&[("mim", "2f0"), ("mimlevel", "m2m3")], plate()).unwrap();
        assert_eq!(found, ["cap_mim_2f0_m2m3_noshield: TOP BOTTOM w=0.000004 l=0.000005"]);
        let refused = with(&[], plate()).unwrap_err();
        assert!(refused.contains("give the option `mim`"), "{refused}");
        let refused = with(&[("mim", "2f0")], plate()).unwrap_err();
        assert!(refused.contains("give the option `mimlevel`"), "{refused}");
    }

    #[test]
    fn options_say_what_a_resistor_has() {
        let resistor = || {
            Cell::new("res")
                .boxes(POLY, &[[0, 0, 12000, 1000]])
                .boxes(PPLUS, &[[-200, -200, 12200, 1200]])
                .boxes(RESISTOR, &[[-200, -200, 12200, 1200]])
                .boxes(RES, &[[1000, -100, 11000, 1100]])
        };
        let found = with(&[("highres", "1k")], resistor()).unwrap();
        assert!(found[0].starts_with("ppolyf_u_1k: "), "{found:?}");
        assert!(found[0].ends_with("w=0.000001 l=0.00001"), "{found:?}");
        assert!(with(&[], resistor()).unwrap_err().contains("give the option `highres`"));
    }

    #[test]
    fn diodes_and_bipolar_transistors_have_their_sizes() {
        let junction = Cell::new("d")
            .boxes(COMP, &[[0, 0, 1000, 2000]])
            .boxes(NPLUS, &[[-200, -200, 1200, 2200]])
            .boxes(DIODE, &[[-200, -200, 1200, 2200]]);
        let found = with(&[], junction).unwrap();
        assert!(found[0].starts_with("diode_nd2ps_03v3: VSUBS "), "{found:?}");
        assert!(found[0].ends_with("area=0.000000000002 pj=0.000006"), "{found:?}");

        let bipolar = |side: i32| {
            Cell::new("q")
                .boxes(DNWELL, &[[-5000, -5000, 15000, 15000]])
                .boxes(LVPWELL, &[[-2000, -2000, 12000, 12000]])
                .boxes(BIPOLAR, &[[-5000, -5000, 15000, 15000]])
                .boxes(COMP, &[[0, 0, side, side]])
                .boxes(NPLUS, &[[-200, -200, 10200, 10200]])
        };
        assert!(with(&[], bipolar(5000)).unwrap()[0].starts_with("npn_05p00x05p00: "));
        assert!(with(&[], bipolar(10000)).unwrap()[0].starts_with("npn_10p00x10p00: "));
        let odd = with(&[], bipolar(7000)).unwrap_err();
        assert!(odd.contains("no `npn_00p54x02p00` or other device here has this size"), "{odd}");
    }

    #[test]
    fn a_deep_well_is_a_diode_to_the_well_in_it() {
        let well = || {
            Cell::new("d")
                .boxes(DNWELL, &[[0, 0, 20000, 20000]])
                .boxes(WELL_DIODE, &[[0, 0, 20000, 20000]])
        };
        let found = with(&[], well().boxes(LVPWELL, &[[3000, 3000, 13000, 8000]])).unwrap();
        assert!(found[0].starts_with("diode_dnw2pw: "), "{found:?}");
        assert!(found[0].ends_with("area=0.00000000005 pj=0.00003"), "{found:?}");
        let found = with(&[], well()).unwrap();
        assert!(found[0].starts_with("diode_dnw2ps: VSUBS "), "{found:?}");
        assert!(found[0].ends_with("area=0.0000000004 pj=0.00008"), "{found:?}");
    }

    #[test]
    fn a_gate_with_a_marker_is_a_capacitor() {
        let gate = |well: &[[i32; 4]]| {
            Cell::new("cap")
                .boxes(COMP, &[[-500, 0, 5000, 3000]])
                .boxes(NPLUS, &[[-700, -200, 5700, 3200]])
                .boxes(NWELL, well)
                .boxes(POLY, &[[0, -300, 5000, 3300]])
                .boxes(CAPACITOR, &[[0, 0, 5000, 3000]])
        };
        let found = with(&[], gate(&[])).unwrap();
        assert!(found[0].starts_with("cap_nmos_03v3: "), "{found:?}");
        assert!(found[0].ends_with("w=0.000003 l=0.000005"), "{found:?}");
        let open = with(&[], gate(&[]).boxes(COMP, &[[5000, 0, 5500, 3000]])).unwrap_err();
        assert!(open.contains("at several nets of `nsd`"), "{open}");
        let found = with(&[], gate(&[[-1500, -1500, 6500, 4500]])).unwrap();
        assert!(found[0].starts_with("cap_nmos_03v3_b: "), "{found:?}");
    }
}
