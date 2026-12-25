use super::*;
use crate::fixture::{ac_table, op_table, table, tran_table};

fn view(table: ohmic_results::Table) -> (WaveData, WaveState) {
    let mut data = WaveData::from_table(table);
    let state = WaveState::new(&data, &[]);
    state.prepare(&mut data);
    (data, state)
}

fn traces(state: &WaveState) -> Vec<Vec<usize>> {
    state.panes.iter().map(|pane| pane.traces.clone()).collect()
}

#[test]
fn a_new_view_shows_voltages_or_what_the_netlist_names() {
    let (data, state) = view(tran_table(100));
    assert_eq!(traces(&state), [[1, 2]]);
    let state = WaveState::new(&data, &["I(L1)".to_owned()]);
    assert_eq!(traces(&state), [[3]]);
    let (_, state) = view(op_table());
    assert!(state.panes.is_empty());
}

#[test]
fn ac_starts_as_a_bode_plot() {
    let (_, state) = view(ac_table(10));
    assert_eq!(state.scale, Scale::Log);
    let components: Vec<_> = state.panes.iter().map(|pane| pane.component).collect();
    assert_eq!(components, [Component::Decibel, Component::Phase]);
    assert_eq!(traces(&state), [[1], [1]]);
}

#[test]
fn units_never_share_a_pane_and_colours_stay() {
    let (data, mut state) = view(tran_table(100));
    state.toggle(&data, 3);
    assert_eq!(traces(&state), [vec![1, 2], vec![3]]);
    let before = [1, 2, 3].map(|v| state.color(v));
    assert_eq!(before, [Some(0), Some(1), Some(2)]);
    state.toggle(&data, 1);
    assert_eq!(traces(&state), [[2], [3]]);
    assert_eq!([1, 2, 3].map(|v| state.color(v)), before);
    state.toggle(&data, 2);
    assert_eq!(traces(&state), [[3]]);
}

#[test]
fn moving_a_trace_splits_and_joins_panes() {
    let (_, mut state) = view(tran_table(100));
    state.move_trace(1);
    assert_eq!(traces(&state), [[2], [1]]);
    assert_eq!(state.focus, 1);
    state.move_trace(1);
    assert_eq!(traces(&state), [[2, 1]]);
    assert_eq!(state.focus, 0);
    state.move_trace(3);
    assert_eq!(traces(&state), [[2, 1]]);
}

#[test]
fn zooming_out_ends_at_the_whole_range() {
    let (data, mut state) = view(table("tran", "v(1)", &[0.0, 10.0], &[0.0, 1.0]));
    state.zoom_x(&data, 0.5, 0.0);
    let axis = state.x_axis(&data).unwrap();
    assert_eq!((axis.low, axis.high), (0.0, 5.0));
    state.pan_x(&data, 0.5);
    let axis = state.x_axis(&data).unwrap();
    assert_eq!((axis.low, axis.high), (2.5, 7.5));
    state.pan_x(&data, 9.0);
    let axis = state.x_axis(&data).unwrap();
    assert_eq!((axis.low, axis.high), (5.0, 10.0));
    state.zoom_x(&data, 4.0, 0.5);
    assert_eq!(state.x, None);
}

#[test]
fn zooming_on_a_log_axis_is_even_in_decades() {
    let (data, mut state) = view(ac_table(61));
    state.zoom_x(&data, 1.0 / 3.0, 0.5);
    let axis = state.x_axis(&data).unwrap();
    assert!((axis.low / 1e2 - 1.0).abs() < 1e-9 && (axis.high / 1e4 - 1.0).abs() < 1e-9);
}

#[test]
fn endless_zoom_keeps_a_drawable_range() {
    let (data, mut state) = view(tran_table(1000));
    for _ in 0..500 {
        state.zoom_x(&data, 0.5, 0.7);
        state.show_y(&data, 0, 0.25, 0.75);
    }
    let x = state.x_axis(&data).unwrap();
    assert!(x.low < x.high && x.low.is_finite());
    let y = state.panes[0].y.unwrap();
    assert!(y.low < y.high && y.low.is_finite());
    for _ in 0..5000 {
        state.show_y(&data, 0, -0.5, 1.5);
    }
    let y = state.panes[0].y.unwrap();
    assert!(y.low < y.high && y.high.is_finite() && (y.high - y.low).is_finite());
}

#[test]
fn the_y_range_fits_the_visible_part() {
    let (data, mut state) =
        view(table("tran", "v(1)", &[0.0, 1.0, 2.0, 3.0], &[0.0, 1.0, 1.0, 101.0]));
    let height = |state: &WaveState| {
        let x = state.x_axis(&data).unwrap();
        let y = state.y_axis(&data, &state.panes[0], &x);
        y.high - y.low
    };
    assert!((height(&state) - 101.0 * 1.1).abs() < 1e-9);
    state.show_x(&data, 0.0, 0.5);
    assert!((height(&state) - 1.1).abs() < 1e-9);
}

#[test]
fn stepping_a_cursor_brings_it_into_view() {
    let (data, mut state) = view(table("tran", "v(1)", &[0.0, 1.0, 2.0, 9.0, 10.0], &[0.0; 5]));
    state.show_x(&data, 0.0, 0.25);
    state.activate(&data, Cursor::A);
    state.cursors[0] = Some(2.0);
    state.step(&data, true);
    assert_eq!(state.cursors[0], Some(9.0));
    let fraction = state.x_axis(&data).unwrap().fraction(9.0);
    assert!((0.0..=1.0).contains(&fraction));
}

#[test]
fn scale_changes_keep_the_visible_part_when_they_can() {
    let (data, mut state) = view(table("tran", "v(1)", &[0.0, 1.0, 100.0], &[0.0; 3]));
    state.show_x(&data, 0.0, 0.1);
    state.toggle_scale(&data).unwrap();
    let axis = state.x_axis(&data).unwrap();
    assert!((axis.low - 1.0).abs() < 1e-9 && (axis.high - 10.0).abs() < 1e-9, "{axis:?}");
    let (data, mut state) = view(table("dc", "v(1)", &[-2.0, -1.0], &[0.0; 2]));
    assert!(state.toggle_scale(&data).is_err());
    assert_eq!(state.scale, Scale::Linear);
}

#[test]
fn a_rerun_keeps_traces_by_name() {
    let (old, mut state) = view(tran_table(50));
    state.toggle(&old, 3);
    state.show_x(&old, 0.2, 0.4);
    let mut changed = tran_table(80);
    changed.info.variables.swap(1, 3);
    changed.columns.swap(1, 3);
    let new = WaveData::from_table(changed);
    let adapted = state.adapted(&old, &new);
    assert_eq!(traces(&adapted), [vec![3, 2], vec![1]]);
    assert_eq!(adapted.color(1), state.color(3));
    assert_eq!(adapted.x, state.x);
    // Nothing in common: start afresh.
    let other = WaveData::from_table(table("tran", "v(99)", &[0.0, 1.0], &[0.0; 2]));
    assert_eq!(traces(&state.adapted(&old, &other)), [[1]]);
}
