//! How long the programs of published models take: sizes, and times without a circuit.
//!
//! ```sh
//! OHMIC_VERILOGA_MODELS=folder cargo test --release -p ohmic-veriloga speed -- --ignored --nocapture
//! ```
//!
//! Every model has its usual parameters. For others, `OHMIC_VERILOGA_SETTINGS` names a file with
//! a line for each device: the module, then all its [settings](crate::settings) as bits in
//! hexadecimal digits.

use std::path::Path;
use std::time::Instant;

use super::Variant;
use crate::form::Module;
use crate::graph::Source;
use crate::program::Registers;
use crate::settings::Given;
use crate::trace::Subject;
use crate::{Options, compile, coverage};

const LANES: usize = 16;
/// Points of a circuit of logic: every unknown is near 0 or near 1 V.
const POINTS: usize = 64;

/// The settings of the devices to measure.
fn subjects(module: &Module) -> Vec<Subject> {
    let fixed = [300.15, 1.0, 27.0, 1e-3, 1e-6, 1e-12];
    let usual = Given::new(module).subject(fixed, module.terminals, usize::MAX);
    let Some(path) = std::env::var_os("OHMIC_VERILOGA_SETTINGS") else { return vec![usual] };
    let text = std::fs::read_to_string(path).unwrap();
    let own = text.lines().filter_map(|line| line.strip_prefix(&module.name)?.strip_prefix(' '));
    let number = |word| f64::from_bits(u64::from_str_radix(word, 16).unwrap());
    let settings = own.map(|line| line.split_whitespace().map(number).collect());
    settings.map(|settings| Subject { settings, ..usual.clone() }).collect()
}

/// The time of a clock cycle in seconds. A product that waits for the one before takes four.
fn cycle() -> f64 {
    const COUNT: u32 = 20_000;
    let factor = std::hint::black_box(1.000_000_1);
    let begin = Instant::now();
    std::hint::black_box((0..COUNT).fold(factor, |product, _| product * factor));
    begin.elapsed().as_secs_f64() / f64::from(4 * COUNT)
}

/// The least time for one device, in nanoseconds and in clock cycles. The cycles depend less on
/// what else the machine does.
fn time(variant: &Variant, table: &[f64]) -> [f64; 2] {
    let program = &variant.main;
    let mut memory = Registers::<LANES>::default();
    memory.share(program, table);
    let mut state = 1_u64;
    let mut unknown = || {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let number = ohmic_device::scatter(state);
        0.05 * number + if number > 0.0 { 1.0 } else { 0.0 }
    };
    let points: Vec<Vec<[f64; LANES]>> = (0..POINTS)
        .map(|_| {
            let mut x = vec![[0.0; LANES]; variant.unknowns.len()];
            x.iter_mut().for_each(|lanes| lanes.iter_mut().for_each(|value| *value = unknown()));
            let input = |source: &Source| match source {
                Source::Axis(axis) => {
                    let ends = variant.axes[*axis as usize];
                    let [high, low] = ends.map(|end| end.map_or([0.0; LANES], |end| x[end]));
                    std::array::from_fn(|lane| high[lane] - low[lane])
                }
                Source::Gmin => [1e-12; LANES],
                Source::Ramp => [1.0; LANES],
                _ => [0.0; LANES],
            };
            program.inputs.iter().map(input).collect()
        })
        .collect();
    let mut least = f64::INFINITY;
    let mut clock = f64::INFINITY;
    for _ in 0..400 {
        clock = clock.min(cycle());
        let begin = Instant::now();
        for inputs in &points {
            memory.inputs(program).copy_from_slice(inputs);
            std::hint::black_box(program.run(&mut memory, true));
        }
        least = least.min(begin.elapsed().as_secs_f64());
    }
    let each = least / (POINTS * LANES) as f64;
    [1e9 * each, each / clock]
}

#[test]
#[ignore = "measures, and needs published models"]
fn speed_of_published_models() {
    let folder = std::env::var_os("OHMIC_VERILOGA_MODELS").unwrap();
    let mut paths = Vec::new();
    coverage::models(Path::new(&folder), &mut paths);
    for path in paths {
        let text = coverage::read(&path).unwrap();
        let name = path.display().to_string();
        let library = compile(&name, &text, &coverage::Folder, &Options::default()).unwrap();
        for module in &library.modules {
            for subject in subjects(module) {
                let begin = Instant::now();
                let variant = Variant::new(module, &subject).unwrap();
                let made = begin.elapsed().as_secs_f64();
                let table = variant.table(&subject).unwrap();
                let [nanoseconds, cycles] = time(&variant, &table);
                let rests = if variant.can_rest { "may rest" } else { "never rests" };
                eprintln!(
                    "{:12} {}, {nanoseconds:.0} ns, {cycles:.0} cycles, made in {:.0} ms, {rests}",
                    module.name,
                    variant.main.describe(),
                    1e3 * made
                );
            }
        }
    }
}
