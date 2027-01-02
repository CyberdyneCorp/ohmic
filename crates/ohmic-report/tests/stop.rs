//! A stop ends the work at its next step, and then there is no result.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

use ohmic_base::CancelToken;
use ohmic_report::layout::{Input, Note, Process, Refusal, Watch, extracted};
use ohmic_report::lvs::{Job, compared};

fn example(name: &str) -> Input {
    let path = format!("{}/../../examples/lvs/{name}", env!("CARGO_MANIFEST_DIR"));
    Input { path: path.into(), content: None }
}

fn sky130() -> Process {
    Process { name: Some("sky130".to_owned()), ..Process::default() }
}

/// Runs `work`, cancels it once `limit` is done, and returns the steps that it told.
fn stopped_at<T>(
    limit: f64,
    work: impl FnOnce(&mut Watch<'_>) -> Result<T, Refusal>,
) -> (Result<T, Refusal>, Vec<f64>) {
    let cancel = CancelToken::default();
    let mut told = Vec::new();
    let mut progress = |done| {
        told.push(done);
        if done >= limit {
            cancel.cancel();
        }
    };
    let tell = &mut |_: Note<'_>| ();
    let found = work(&mut Watch { cancel: &cancel, progress: &mut progress, tell });
    (found, told)
}

#[test]
fn every_step_looks_for_a_stop() {
    let job = Job {
        layout: example("inverter.gds"),
        schematic: example("inverter.spice"),
        cells: [None, None],
        rules: Vec::new(),
        libraries: Vec::new(),
        dialect: None,
        flat: false,
        process: sky130(),
        variable: |_| None,
    };
    let (found, steps) = stopped_at(2.0, |watch| compared(&job, watch));
    assert!(found.is_ok() && steps.len() > 3 && steps.is_sorted(), "{steps:?}");
    for step in &steps {
        let (found, told) = stopped_at(*step, |watch| compared(&job, watch));
        assert!(matches!(found, Err(Refusal::Cancelled)), "{step}");
        assert_eq!(told.last(), Some(step));
    }
    let layout = example("inverter.gds");
    for step in [0.0, 0.1, 1.0] {
        let (found, _) = stopped_at(step, |watch| extracted(&layout, None, &sky130(), watch));
        assert!(matches!(found, Err(Refusal::Cancelled)), "{step}");
    }
}
