//! The shaders compute exactly what the Rust reference computes, given exact IEEE arithmetic.

use naga::Module;
use ohmic_gpu::Df32;
use ohmic_gpu::dense::{Real, eliminate, tiny_pivot};
use ohmic_gpu::probe::{Operation, compare};
use ohmic_gpu::shader::{Precision, Route, elimination_source, probe_source};

use crate::interpreter::{Machine, Value};

fn df_value(x: Df32) -> Value {
    Value::vector([x.hi, x.lo])
}

fn df_from(value: &Value) -> Df32 {
    let [hi, lo] = value.items() else { panic!("not a pair: {value:?}") };
    Df32 { hi: hi.as_f32(), lo: lo.as_f32() }
}

/// The uniform block, which every kernel declares first.
fn params(size: u32, count: u32, tiny: f32) -> Value {
    Value::Composite(vec![Value::U32(size), Value::U32(count), Value::U32(0), Value::F32(tiny)])
}

fn run_probe(module: &Module, operation: Operation, cases: &[[Df32; 2]], flush: bool) -> Vec<Df32> {
    let count = cases.len() as u32;
    let inputs = cases.iter().map(|[a, b]| Value::vector([a.hi, a.lo, b.hi, b.lo])).collect();
    let untouched = df_value(Df32 { hi: f32::NAN, lo: 0.0 });
    let mut machine = Machine {
        module,
        globals: vec![
            params(operation.selector(), count, 0.0),
            Value::Composite(inputs),
            Value::Composite(vec![untouched; cases.len()]),
        ],
        flush_subnormals: flush,
    };
    (0..count).for_each(|i| machine.invoke(i));
    machine.globals[2].items().iter().map(df_from).collect()
}

/// Also proves that no case depends on subnormal numbers, which a GPU may flush.
#[test]
fn double_float_shaders_match_the_reference_bit_for_bit() {
    for route in [Route::Plain, Route::Guarded] {
        let module = naga::front::wgsl::parse_str(&probe_source(route)).unwrap();
        for operation in Operation::ALL {
            let cases = &operation.cases()[..400];
            for flush in [false, true] {
                let got = run_probe(&module, operation, cases, flush);
                let report = compare(operation, cases, &got);
                assert_eq!(report.mismatches, 0, "{route:?}, flush {flush}: {report}");
            }
        }
    }
}

#[test]
fn double_float_shaders_match_on_special_values() {
    let module = naga::front::wgsl::parse_str(&probe_source(Route::Guarded)).unwrap();
    let numbers = [0.0, 1.0, -1.0, 0.5, 2.0, 88.72, 88.73, -87.29, -87.31, 1e30, 1e-30, 3.0];
    let numbers = numbers.map(Df32::from_f64);
    let cases: Vec<_> = numbers.iter().flat_map(|&a| numbers.map(|b| [a, b])).collect();
    for operation in Operation::ALL {
        let got = run_probe(&module, operation, &cases, false);
        for (&case, got) in cases.iter().zip(got) {
            let want = operation.reference(case);
            let same =
                (got.hi.to_bits(), got.lo.to_bits()) == (want.hi.to_bits(), want.lo.to_bits());
            // The bits of a NaN carry no meaning, only its presence does.
            assert!(same || (got.hi.is_nan() && want.hi.is_nan()), "{operation} {case:?}: {got:?}");
        }
    }
}

/// Reproducible numbers in -1..1 from the additive golden ratio sequence.
fn numbers(count: usize) -> Vec<f64> {
    (1..=count).map(|i| (i as f64 * 0.618_033_988_749_894_9).fract() * 2.0 - 1.0).collect()
}

/// Solves five systems of four unknowns in the shader and in Rust. The last one is singular.
fn check_elimination<R: Real>(
    precision: Precision,
    to_value: fn(R) -> Value,
    same: fn(R, &Value) -> bool,
) {
    let (n, count) = (4, 5);
    let module = naga::front::wgsl::parse_str(&elimination_source(precision)).unwrap();
    let mut systems: Vec<Vec<R>> = numbers((n * n + n) * count)
        .chunks(n * n + n)
        .map(|c| c.iter().map(|&x| R::from_f64(x)).collect())
        .collect();
    for j in 0..n {
        // The third row becomes a copy of the first.
        systems[count - 1][2 * n + j] = systems[count - 1][j];
    }
    let entries = (0..n * n + n).flat_map(|i| systems.iter().map(move |s| to_value(s[i])));
    let tiny = tiny_pivot::<R>(n);
    let mut machine = Machine {
        module: &module,
        globals: vec![
            params(n as u32, count as u32, tiny),
            Value::Composite(entries.collect()),
            Value::Composite(vec![Value::U32(u32::MAX); count]),
        ],
        flush_subnormals: false,
    };
    (0..64).for_each(|i| machine.invoke(i));
    let mut swapped = false;
    for (member, system) in systems.iter_mut().enumerate() {
        swapped |= system[0].magnitude().to_f64() < system[n].magnitude().to_f64();
        let (a, b) = system.split_at_mut(n * n);
        let outcome = machine.globals[2].items()[member].as_u32();
        match eliminate(a, b, tiny) {
            Err(column) => assert_eq!(outcome, column as u32 + 1),
            Ok(()) => {
                assert_eq!(outcome, 0, "member {member}");
                for (row, &x) in b.iter().enumerate() {
                    let got = &machine.globals[1].items()[(n * n + row) * count + member];
                    assert!(same(x, got), "member {member}, row {row}: {got:?}");
                }
            }
        }
    }
    assert!(swapped, "the systems never exercise a row swap");
    assert_ne!(machine.globals[2].items()[count - 1].as_u32(), 0);
}

#[test]
fn elimination_shader_matches_the_reference_bit_for_bit() {
    check_elimination::<f64>(Precision::Float64, Value::F64, |x, got| *got == Value::F64(x));
    check_elimination::<Df32>(Precision::DoubleFloat, df_value, |x, got| {
        let got = df_from(got);
        (got.hi.to_bits(), got.lo.to_bits()) == (x.hi.to_bits(), x.lo.to_bits())
    });
}
