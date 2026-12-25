//! Mouse handling for the waveform view.
//!
//! The wheel zooms around the pointer, dragging moves the view or a cursor,
//! dragging with the right button marks a range to zoom to, and clicks place
//! the cursors.

use termite::widget_api::EventResult;
use termite::{Modifiers, PointerButton, PointerKind};

use super::axis::Axis;
use super::data::WaveData;
use super::scene::Scene;
use super::state::{Cursor, Drag, WaveState};

/// How much one wheel notch shrinks the visible range.
const ZOOM: f64 = 0.8;

/// How far one notch of a sideways wheel moves, as a share of the view.
const PAN: f64 = 0.1;

/// Applies a mouse action at `at`, a column and row in the scene.
pub(crate) fn handle(
    scene: &Scene,
    data: &WaveData,
    state: &mut WaveState,
    at: (i32, i32),
    kind: PointerKind,
    modifiers: Modifiers,
) -> EventResult {
    let fraction = scene.fraction_at(at.0);
    match kind {
        PointerKind::Wheel { x, y } => wheel(scene, data, state, at, (x, y), modifiers),
        PointerKind::Down(button) => {
            if let Some(pane) = scene.pane_at(at.1) {
                state.focus = pane.index;
            }
            let drag = match button {
                PointerButton::Left => {
                    grabbed(scene, state, at.0).map_or(Drag::Pan(scene.x, fraction), Drag::Cursor)
                }
                PointerButton::Right => Drag::Select(fraction, fraction),
                _ => return EventResult::Ignored,
            };
            if let Drag::Cursor(cursor) = drag {
                state.active = Some(cursor);
            }
            state.drag = Some((drag, false));
        }
        PointerKind::Drag(_) => {
            let Some((drag, _)) = state.drag else {
                return EventResult::Ignored;
            };
            state.drag = Some((moved(data, state, drag, fraction), true));
        }
        PointerKind::Up(_) => {
            let Some((drag, moved)) = state.drag.take() else {
                return EventResult::Ignored;
            };
            release(data, state, drag, moved, fraction);
        }
        _ => return EventResult::Ignored,
    }
    EventResult::Consumed
}

fn wheel(
    scene: &Scene,
    data: &WaveData,
    state: &mut WaveState,
    at: (i32, i32),
    (x, y): (i8, i8),
    modifiers: Modifiers,
) {
    if x != 0 {
        state.pan_x(data, f64::from(x) * PAN);
    }
    if y == 0 {
        return;
    }
    let factor = ZOOM.powi(-i32::from(y));
    if modifiers.shift || modifiers.control || modifiers.alt {
        if let Some(pane) = scene.pane_at(at.1) {
            let around = pane.y.fraction(pane.value_at(at.1)).clamp(0.0, 1.0);
            let (low, high) = (around - around * factor, around + (1.0 - around) * factor);
            state.show_y(data, pane.index, low, high);
        }
    } else {
        state.zoom_x(data, factor, scene.fraction_at(at.0).clamp(0.0, 1.0));
    }
}

/// The cursor within one column of the pointer, the active one first.
fn grabbed(scene: &Scene, state: &WaveState, column: i32) -> Option<Cursor> {
    let near = |cursor: Cursor| {
        let at = state.cursors[cursor as usize].and_then(|x| scene.column_of(x));
        at.is_some_and(|at| (at - column).abs() <= 1)
    };
    let order = match state.active {
        Some(Cursor::B) => [Cursor::B, Cursor::A],
        _ => [Cursor::A, Cursor::B],
    };
    order.into_iter().find(|cursor| near(*cursor))
}

/// Carries out a drag to `fraction` and returns how it goes on.
fn moved(data: &WaveData, state: &mut WaveState, drag: Drag, fraction: f64) -> Drag {
    match drag {
        Drag::Pan(start, held) => {
            // Measured from where the drag began, so that rounding does not
            // add up and the sample stays under the pointer.
            if let Some(full) = data.full_axis(start.scale) {
                let by = held - fraction;
                state.set_x(&full, start.slice(by, 1.0 + by));
            }
        }
        Drag::Select(from, _) => return Drag::Select(from, fraction),
        Drag::Cursor(cursor) => state.place(data, cursor, fraction),
    }
    drag
}

fn release(data: &WaveData, state: &mut WaveState, drag: Drag, moved: bool, fraction: f64) {
    match drag {
        Drag::Pan(..) if !moved => state.place(data, Cursor::A, fraction),
        Drag::Select(..) if !moved => state.place(data, Cursor::B, fraction),
        Drag::Select(from, _) => {
            let clamp = |value: f64| value.clamp(0.0, 1.0);
            let (low, high) = (clamp(from.min(fraction)), clamp(from.max(fraction)));
            if low < high
                && let (Some(axis), Some(full)) = (state.x_axis(data), data.full_axis(state.scale))
            {
                state.set_x(&full, Axis::new(axis.scale, axis.value(low), axis.value(high)));
            }
        }
        Drag::Pan(..) | Drag::Cursor(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use termite::Rect;

    use super::*;
    use crate::fixture::table;

    struct Bench {
        data: WaveData,
        state: WaveState,
    }

    impl Bench {
        fn new() -> Self {
            let mut data =
                WaveData::from_table(table("tran", "v(1)", &[0.0, 50.0, 100.0], &[0.0, 1.0, 0.0]));
            let state = WaveState::new(&data, &[]);
            state.prepare(&mut data);
            Self { data, state }
        }

        fn scene(&self) -> Scene {
            Scene::new(Rect::new(0, 0, 107, 12), &self.data, &self.state).unwrap()
        }

        fn send(&mut self, column: i32, kind: PointerKind) {
            let scene = self.scene();
            let at = (column, 4);
            let done = handle(&scene, &self.data, &mut self.state, at, kind, Modifiers::default());
            assert_eq!(done, EventResult::Consumed);
        }

        fn view(&self) -> (f64, f64) {
            let axis = self.state.x_axis(&self.data).unwrap();
            (axis.low, axis.high)
        }
    }

    #[test]
    fn the_wheel_keeps_the_value_under_the_pointer() {
        let mut bench = Bench::new();
        let before = bench.scene().x.value(bench.scene().fraction_at(40));
        for _ in 0..5 {
            bench.send(40, PointerKind::Wheel { x: 0, y: -1 });
        }
        let after = bench.scene().x.value(bench.scene().fraction_at(40));
        assert!((before - after).abs() < 1e-9);
        let (low, high) = bench.view();
        assert!((high - low - 100.0 * 0.8f64.powi(5)).abs() < 1e-9);
        for _ in 0..6 {
            bench.send(40, PointerKind::Wheel { x: 0, y: 1 });
        }
        assert_eq!(bench.view(), (0.0, 100.0));
    }

    #[test]
    fn clicks_place_cursors_and_drags_move_them() {
        let mut bench = Bench::new();
        bench.send(20, PointerKind::Down(PointerButton::Left));
        bench.send(20, PointerKind::Up(PointerButton::Left));
        bench.send(60, PointerKind::Down(PointerButton::Right));
        bench.send(60, PointerKind::Up(PointerButton::Right));
        let column = |bench: &Bench, cursor: usize| {
            bench.scene().column_of(bench.state.cursors[cursor].unwrap())
        };
        assert_eq!((column(&bench, 0), column(&bench, 1)), (Some(20), Some(60)));
        assert_eq!(bench.state.active, Some(Cursor::B));
        bench.send(21, PointerKind::Down(PointerButton::Left));
        bench.send(35, PointerKind::Drag(PointerButton::Left));
        bench.send(35, PointerKind::Up(PointerButton::Left));
        assert_eq!((column(&bench, 0), column(&bench, 1)), (Some(35), Some(60)));
        assert_eq!(bench.view(), (0.0, 100.0));
    }

    #[test]
    fn a_right_drag_zooms_to_the_marked_range() {
        let mut bench = Bench::new();
        let scene = bench.scene();
        let expected = [30, 50].map(|column| scene.x.value(scene.fraction_at(column)));
        bench.send(50, PointerKind::Down(PointerButton::Right));
        bench.send(40, PointerKind::Drag(PointerButton::Right));
        bench.send(30, PointerKind::Up(PointerButton::Right));
        let (low, high) = bench.view();
        assert!((low - expected[0]).abs() < 1e-9 && (high - expected[1]).abs() < 1e-9);
        assert_eq!(bench.state.cursors, [None, None]);
    }

    #[test]
    fn dragging_moves_the_view_and_returns() {
        let mut bench = Bench::new();
        bench.state.show_x(&bench.data, 0.4, 0.6);
        let before = bench.view();
        bench.send(50, PointerKind::Down(PointerButton::Left));
        bench.send(30, PointerKind::Drag(PointerButton::Left));
        assert!(bench.view().0 > before.0);
        bench.send(50, PointerKind::Drag(PointerButton::Left));
        bench.send(50, PointerKind::Up(PointerButton::Left));
        let after = bench.view();
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        assert_eq!(bench.state.cursors[0], None);
    }
}
