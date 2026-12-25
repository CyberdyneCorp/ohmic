use termite::widget_api::render;

use super::*;
use crate::fixture::{table, tran_table};
use crate::theme::Appearance;

fn draw(table: ohmic_results::Table, columns: u16, rows: u16) -> Vec<String> {
    let mut data = WaveData::from_table(table);
    let mut state = WaveState::new(&data, &[]);
    state.prepare(&mut data);
    draw_state(&data, &mut state, columns, rows).lines()
}

fn draw_state(data: &WaveData, state: &mut WaveState, columns: u16, rows: u16) -> Buffer {
    let area = Rect::new(0, 0, columns, rows);
    let mut buffer = Buffer::empty(area);
    let view = WaveView { data, state, theme: Theme::of(Appearance::Dark) };
    render(&view, area, &mut buffer, &RenderContext::new(termite::Theme::default()));
    buffer
}

fn dots(lines: &[String]) -> u32 {
    let braille = lines.iter().flat_map(|line| line.chars());
    braille
        .filter(|c| ('\u{2800}'..='\u{28ff}').contains(c))
        .map(|c| (c as u32 - 0x2800).count_ones())
        .sum()
}

#[test]
fn a_straight_line_goes_from_corner_to_corner() {
    let lines = draw(table("tran", "v(1)", &[0.0, 4.0], &[0.0, 4.0]), 40, 10);
    // Columns left of the plot hold labels, the first row the legend and the
    // last one the x labels.
    assert!(lines[0].starts_with("    V "), "{}", lines[0]);
    assert!(lines[0].contains("━ v(1)"));
    assert_eq!(lines[9].trim_end(), "      0       1        2       3     4 s");
    let first = lines[8].chars().nth(6).unwrap();
    let last = lines[1].chars().nth(39).unwrap();
    for corner in [first, last] {
        assert!(('\u{2801}'..='\u{28ff}').contains(&corner), "{lines:#?}");
    }
}

#[test]
fn a_decimated_plot_equals_the_plot_of_every_sample() {
    // Joining all samples one by one is the reference for what decimation
    // must reproduce.
    for (from, to) in [(0.0, 1.0), (0.31, 0.32), (0.5, 0.5004)] {
        let mut data = WaveData::from_table(tran_table(20_000));
        let mut state = WaveState::new(&data, &[]);
        state.show_x(&data, from, to);
        state.solo(&data, 2);
        state.prepare(&mut data);
        let area = Rect::new(0, 0, 90, 20);
        let scene = Scene::new(area, &data, &state).unwrap();
        let shown = &scene.panes[0];
        let mut canvas = Canvas::new(usize::from(shown.plot.width), usize::from(shown.plot.height));
        let (across, down) = (canvas.width() as f64 - 1.0, canvas.height() as f64 - 1.0);
        let y = data.series((2, state.panes[0].component)).unwrap().0;
        let point = |i: usize| {
            let x = scene.x.fraction(data.x()[i]) * across;
            (x, (1.0 - shown.y.fraction(y[i])) * down)
        };
        for i in 1..data.len() {
            canvas.line(point(i - 1), point(i), 0);
        }
        let buffer = draw_state(&data, &mut state, 90, 20);
        for row in 0..usize::from(shown.plot.height) {
            for column in 0..usize::from(shown.plot.width) {
                let at = (shown.plot.x + column as i32, shown.plot.y + row as i32);
                let drawn = buffer.cell(at.0, at.1).unwrap().symbol().chars().next().unwrap();
                let expected = canvas.cell(column, row).map(|cell| cell.0);
                let drawn = ('\u{2801}'..='\u{28ff}').contains(&drawn).then_some(drawn);
                assert_eq!(drawn, expected, "{from}..{to} at {at:?}");
            }
        }
    }
}

#[test]
fn a_spike_in_a_million_samples_reaches_the_top() {
    let x: Vec<f64> = (0..1_000_000).map(|i| f64::from(i) * 1e-9).collect();
    let mut y = vec![0.0; x.len()];
    y[333_333] = 1.0;
    let lines = draw(table("tran", "v(1)", &x, &y), 80, 20);
    let tall: Vec<&String> = lines[2..18]
        .iter()
        .filter(|line| line.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c)))
        .collect();
    assert_eq!(tall.len(), 16, "{lines:#?}");
}

#[test]
fn empty_single_and_non_finite_data_have_a_picture() {
    let lines = draw(table("tran", "v(1)", &[], &[]), 40, 8);
    assert!(lines.iter().any(|line| line.contains("The table is empty")));
    let lines = draw(table("tran", "v(1)", &[1e-3], &[2.0]), 40, 8);
    assert_eq!(lines.iter().filter(|line| line.contains('●')).count(), 1, "{lines:#?}");
    let all_nan = draw(table("tran", "v(1)", &[0.0, 1.0], &[f64::NAN; 2]), 40, 8);
    assert_eq!(dots(&all_nan), 0);
    let mixed = [0.0, f64::NAN, 1.0, 1.0, f64::INFINITY, 0.0];
    let x = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0];
    let lines = draw(table("tran", "v(1)", &x, &mixed), 40, 8);
    assert!(dots(&lines) > 10, "{lines:#?}");
    // Between the samples at 0 and 2 nothing is drawn.
    let gap = lines[1..7].iter().flat_map(|line| line.chars().skip(8).take(9));
    assert!(gap.into_iter().all(|c| !('\u{2801}'..='\u{28ff}').contains(&c)), "{lines:#?}");
}

#[test]
fn every_size_can_be_drawn() {
    let mut data = WaveData::from_table(tran_table(500));
    let mut state = WaveState::new(&data, &[]);
    state.toggle(&data, 3);
    state.move_trace(1);
    state.cursors = [Some(1e-3), Some(2e-3)];
    state.drag = Some((Drag::Select(-0.5, 1.5), true));
    state.prepare(&mut data);
    for columns in 1..70 {
        for rows in 1..25 {
            draw_state(&data, &mut state, columns, rows);
        }
    }
}

#[test]
fn cursors_mark_the_interpolated_value() {
    let mut data = WaveData::from_table(table("tran", "v(1)", &[0.0, 1.0], &[0.0, 1.0]));
    let mut state = WaveState::new(&data, &[]);
    state.prepare(&mut data);
    state.cursors = [Some(0.5), None];
    let lines = draw_state(&data, &mut state, 47, 23).lines();
    let marked = lines.iter().position(|line| line.contains('◆')).unwrap();
    assert_eq!(marked, 11, "{lines:#?}");
}
