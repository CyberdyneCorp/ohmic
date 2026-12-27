//! Measures how long a frame takes and prints one as text.
//!
//! Run with `cargo run --release -p ohmic-tui --example frame_time`.
#![allow(clippy::print_stdout, reason = "printing is the purpose of this program")]

use std::time::{Duration, Instant};

use ohmic_results::{Bus, BusTrace, Openings, Quantity, Table, TableInfo, Variable};
use ohmic_tui::App;
use termite::immediate::ImmediateTerminal;
use termite::{InteractionInput, KeySymbol, Size, Theme};

/// Frames drawn for every measurement.
const FRAMES: usize = 60;

/// Three signals of a damped oscillation with steps of varying length.
fn ringing(points: usize) -> Table {
    let mut columns = vec![Vec::new(); 4];
    for index in 0..points {
        let share = index as f64 / points as f64;
        let time = 5e-3 * share.powf(1.2);
        let ring = (-time / 1e-3).exp() * (std::f64::consts::TAU * 2e3 * time).cos();
        let row = [time, f64::from(u8::from(index > 0)), 1.0 - ring, 2e-3 * ring];
        for (column, value) in columns.iter_mut().zip(row) {
            column.push(value);
        }
    }
    let names = [
        ("time", Quantity::Time),
        ("v(in)", Quantity::Voltage),
        ("v(out)", Quantity::Voltage),
        ("i(l1)", Quantity::Current),
    ];
    let variables = names.map(|(name, quantity)| Variable { name: name.to_owned(), quantity });
    let info = TableInfo {
        analysis: "tran",
        title: "RLC step response".to_owned(),
        complex: false,
        variables: variables.to_vec(),
    };
    Table { info, columns, complete: true, openings: Openings::default() }
}

/// A bus of eight bits that counts, as transient results have it: two rows for each change.
fn counting(changes: usize) -> Table {
    const BITS: usize = 8;
    let mut columns = vec![Vec::with_capacity(2 * changes); BITS + 1];
    for row in 1..=2 * changes {
        columns[0].push(row.div_ceil(2) as f64 * 1e-9);
        for bit in 0..BITS {
            columns[BITS - bit].push(f64::from(u8::from((row / 2) >> bit & 1 == 1)));
        }
    }
    let logic = |bit| Variable { name: format!("v(q{bit})"), quantity: Quantity::Logic };
    let time = Variable { name: "time".to_owned(), quantity: Quantity::Time };
    let info = TableInfo {
        analysis: "tran",
        title: "Counter".to_owned(),
        complex: false,
        variables: std::iter::once(time).chain((0..BITS).rev().map(logic)).collect(),
    };
    Table { info, columns, complete: true, openings: Openings::default() }
}

/// Times a bus with all of its bits.
fn measure_bus(changes: usize) -> Result<(), termite::Error> {
    let table = counting(changes);
    if let Ok(bus) = Bus::parse("q[7:0]", &table.info) {
        let started = Instant::now();
        let trace = BusTrace::of(&bus, &table);
        println!("bus of {} values: read in {:.2?}", trace.len(), started.elapsed());
    }
    let mut app = App::from_tables("frame_time", vec![table]);
    let mut terminal = ImmediateTerminal::headless(Size::new(160, 45), Theme::default())?;
    terminal.draw(|frame| app.draw(frame))?;
    for character in "gq[7:0]".chars() {
        key(&mut app, character);
    }
    app.handle(&InteractionInput::key(KeySymbol::Enter));
    let started = Instant::now();
    terminal.draw(|frame| app.draw(frame))?;
    let whole = started.elapsed();
    key(&mut app, 'u');
    let started = Instant::now();
    terminal.draw(|frame| app.draw(frame))?;
    let bits = started.elapsed();
    let times = measure(&mut app, &mut terminal)?;
    println!(
        "160x45 bus: first frame {whole:.2?}, first with bits {bits:.2?}, \
         then median {:.2?}, worst {:.2?}",
        times[FRAMES / 2],
        times[FRAMES - 1]
    );
    Ok(())
}

fn key(app: &mut App, character: char) {
    app.handle(&InteractionInput::key(KeySymbol::Character(character)));
}

/// Draws while moving the view and returns the times in order of size.
fn measure(
    app: &mut App,
    terminal: &mut ImmediateTerminal,
) -> Result<Vec<Duration>, termite::Error> {
    let mut times = Vec::with_capacity(FRAMES);
    for frame in 0..FRAMES {
        // Changing the view each time keeps any cache from hiding the cost.
        key(app, if frame % 2 == 0 { '+' } else { '-' });
        let started = Instant::now();
        terminal.draw(|frame| app.draw(frame))?;
        times.push(started.elapsed());
    }
    times.sort_unstable();
    Ok(times)
}

fn main() -> Result<(), termite::Error> {
    measure_bus(1_000_000)?;
    for (columns, rows) in [(100, 30), (160, 45), (240, 70)] {
        for points in [1_000, 100_000, 1_000_000] {
            let mut app = App::from_tables("frame_time", vec![ringing(points)]);
            let mut terminal =
                ImmediateTerminal::headless(Size::new(columns, rows), Theme::default())?;
            terminal.draw(|frame| app.draw(frame))?;
            // Shows the current in a second pane and places both cursors.
            for character in "jj abf".chars() {
                key(&mut app, character);
            }
            let started = Instant::now();
            terminal.draw(|frame| app.draw(frame))?;
            let first = started.elapsed();
            let times = measure(&mut app, &mut terminal)?;
            let (best, median, worst) = (times[0], times[FRAMES / 2], times[FRAMES - 1]);
            println!(
                "{columns:>3}x{rows:<3} {points:>8} samples: next {first:>8.2?}, \
                 best {best:>8.2?}, median {median:>8.2?}, worst {worst:>8.2?}"
            );
            if (columns, points) == (100, 1_000) {
                println!("{}", screen(&mut app)?);
            }
        }
    }
    Ok(())
}

/// The characters of one frame at 100 by 30 cells.
fn screen(app: &mut App) -> Result<String, termite::Error> {
    key(app, 'f');
    let mut terminal = ImmediateTerminal::headless(Size::new(100, 30), Theme::default())?;
    let frame = terminal.draw(|frame| app.draw(frame))?;
    let rows = frame.cells().chunks(100);
    let rows = rows.map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>());
    Ok(rows.collect::<Vec<_>>().join("\n"))
}
