//! Times the solver on synthetic circuit matrices.
//!
//! `cargo run --release -p ohmic-linalg --example timing`
#![allow(clippy::print_stdout, reason = "printing the table is the purpose")]

use std::error::Error;
use std::time::{Duration, Instant};

use ohmic_linalg::{Lu, Pattern, SparseLu, backward_error};

type Entries = Vec<(usize, usize, f64)>;

fn conductance(entries: &mut Entries, a: usize, b: usize, g: f64) {
    entries.extend([(a, a, g), (b, b, g), (a, b, -g), (b, a, -g)]);
}

/// A square resistor grid with a small conductance from each node to ground.
fn grid(side: usize) -> (usize, Entries) {
    let mut entries = Entries::new();
    for x in 0..side {
        for y in 0..side {
            let node = x * side + y;
            entries.push((node, node, 1e-3));
            if x + 1 < side {
                conductance(&mut entries, node, node + side, 1.0 + (node % 7) as f64);
            }
            if y + 1 < side {
                conductance(&mut entries, node, node + 1, 1.0 + (node % 5) as f64);
            }
        }
    }
    (side * side, entries)
}

/// A chain of amplifier cells that share a supply rail fed by a source.
fn supply_rail(cells: usize) -> (usize, Entries) {
    let (rail, source) = (4 * cells, 4 * cells + 1);
    let mut entries = vec![(rail, source, 1.0), (source, rail, 1.0)];
    for cell in 0..cells {
        let [input, base, out, tail] = [0, 1, 2, 3].map(|k| 4 * cell + k);
        conductance(&mut entries, input, base, 1e-3);
        conductance(&mut entries, rail, base, 1e-5);
        conductance(&mut entries, rail, out, 1e-4);
        conductance(&mut entries, base, tail, 1e-5);
        entries.push((tail, tail, 1e-3));
        entries.push((input, input, 1e-9));
        for (control, sign) in [(base, 1.0), (tail, -1.0)] {
            entries.push((out, control, sign * 4e-2));
            entries.push((tail, control, -sign * 4e-2));
        }
        if cell + 1 < cells {
            conductance(&mut entries, out, input + 4, 1e-6);
        }
    }
    (4 * cells + 2, entries)
}

fn median(mut run: impl FnMut() -> Result<(), Box<dyn Error>>) -> Result<Duration, Box<dyn Error>> {
    let mut times = Vec::new();
    for _ in 0..15 {
        let start = Instant::now();
        run()?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    Ok(times[times.len() / 2])
}

fn report(name: &str, (size, entries): (usize, Entries)) -> Result<(), Box<dyn Error>> {
    let pairs: Vec<_> = entries.iter().map(|&(i, j, _)| (i, j)).collect();
    let (pattern, slots) = Pattern::from_pairs(size, &pairs)?;
    let mut values = vec![0.0; pattern.entry_count()];
    for (slot, (_, _, value)) in slots.into_iter().zip(entries) {
        values[slot] += value;
    }
    let mut lu = Lu::new(&pattern)?;
    let analyse = median(|| {
        lu = Lu::new(&pattern)?;
        Ok(())
    })?;
    let factor = median(|| {
        lu.forget_pivots();
        Ok(lu.factor(&values)?)
    })?;
    let refactor = median(|| Ok(lu.factor(&values)?))?;
    let b: Vec<f64> = (0..size).map(|k| (k % 11) as f64 - 5.0).collect();
    let mut x = b.clone();
    let solve = median(|| {
        x.copy_from_slice(&b);
        lu.solve(&mut x);
        Ok(())
    })?;
    let stats = lu.stats();
    let error = backward_error(&pattern, &values, &x, &b)?;
    let micros = |time: Duration| time.as_secs_f64() * 1e6;
    println!(
        "{name:<12} {size:>7} {:>8} {:>8} {:>7} {:>10.0} {:>10.0} {:>10.0} {:>10.0}  {error:.0e}",
        pattern.entry_count(),
        stats.factor_entries,
        stats.blocks,
        micros(analyse),
        micros(factor),
        micros(refactor),
        micros(solve),
    );
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("Median of 15 runs, in microseconds");
    println!(
        "{:<12} {:>7} {:>8} {:>8} {:>7} {:>10} {:>10} {:>10} {:>10}  error",
        "matrix", "size", "entries", "factors", "blocks", "analyse", "factor", "refactor", "solve"
    );
    for side in [32, 64, 100] {
        report(&format!("grid {side}"), grid(side))?;
    }
    for cells in [200, 2_000, 20_000] {
        report(&format!("rail {cells}"), supply_rail(cells))?;
    }
    Ok(())
}
