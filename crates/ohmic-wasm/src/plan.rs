//! Counts the points of an analysis before it runs. Sweeps are listed in
//! memory first, so a mistyped one must be refused and not tried.

use ohmic_base::{SimError, SimResult};
use ohmic_device::{AnalysisSpec, DcSweep, FrequencySweep, SweepScale};

/// Fails when `spec` has more than `limit` points. A transient analysis sets
/// its own steps, so only the size of its results is limited, while it runs.
pub(crate) fn check_points(spec: &AnalysisSpec, limit: usize) -> SimResult<()> {
    let points = match spec {
        AnalysisSpec::Dc(sweeps) => sweeps.iter().map(dc_points).product(),
        AnalysisSpec::Ac(sweep)
        | AnalysisSpec::Noise { sweep, .. }
        | AnalysisSpec::Scattering { sweep, .. }
        | AnalysisSpec::Distortion { sweep, .. }
        | AnalysisSpec::Sensitivity { sweep: Some(sweep), .. } => frequency_points(sweep),
        _ => 1.0,
    };
    // A sweep that makes no sense gives NaN, and the engine explains it better.
    if points > limit as f64 {
        return Err(SimError::Request(format!(
            "`.{}` has about {points:.0} points, and this page allows {limit}",
            spec.name()
        )));
    }
    Ok(())
}

fn dc_points(sweep: &DcSweep) -> f64 {
    if sweep.start == sweep.stop { 1.0 } else { (sweep.stop - sweep.start) / sweep.step + 1.0 }
}

fn frequency_points(sweep: &FrequencySweep) -> f64 {
    let points = f64::from(sweep.points);
    match sweep.scale {
        SweepScale::Linear => points,
        SweepScale::Decade => (sweep.stop / sweep.start).log10() * points + 1.0,
        SweepScale::Octave => (sweep.stop / sweep.start).log2() * points + 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(scale: SweepScale, points: u32, start: f64, stop: f64) -> AnalysisSpec {
        AnalysisSpec::Ac(FrequencySweep { scale, points, start, stop })
    }

    #[test]
    fn long_sweeps_are_refused() {
        let dc = |step| {
            let sweep = DcSweep { target: "v1".to_owned(), start: 0.0, stop: 1.0, step };
            AnalysisSpec::Dc(vec![sweep; 2])
        };
        for (spec, fits) in [
            (AnalysisSpec::Op, true),
            (dc(0.1), true),
            (dc(0.01), false),
            (sweep(SweepScale::Decade, 100, 1.0, 1e6), true),
            (sweep(SweepScale::Decade, 1000, 1.0, 1e6), false),
            (sweep(SweepScale::Octave, 1000, 1.0, 4.0), false),
            (sweep(SweepScale::Linear, u32::MAX, 1.0, 4.0), false),
            // These are for the engine to explain.
            (dc(-0.1), true),
            (sweep(SweepScale::Decade, 1000, -1.0, 4.0), true),
        ] {
            assert_eq!(check_points(&spec, 1000).is_ok(), fits, "{spec:?}");
        }
    }
}
