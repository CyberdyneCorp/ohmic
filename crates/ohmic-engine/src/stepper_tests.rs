use ohmic_device::{Batch, Circuit, DeviceModel};
use ohmic_device::{
    CircuitLayout, DeviceBatch, EvalContext, NoiseSource, Options, Ratings, Stamps,
};

use super::*;

/// A device with corners at fixed times.
#[derive(Clone)]
struct Corners(Vec<f64>);

impl DeviceModel for Corners {
    fn name(&self) -> &str {
        "corners"
    }
    fn eval(&self, _: &EvalContext<'_>, _: &mut Stamps<'_>) {}
    fn noise(&self, _: &EvalContext<'_>, _: &mut Vec<NoiseSource>) {}
    fn next_breakpoint(&self, time: f64) -> Option<f64> {
        self.0.iter().copied().find(|&corner| corner > time)
    }
}

fn circuit(corners: &[f64]) -> Circuit {
    let batch: Box<dyn DeviceBatch> = Box::new(Batch(vec![Corners(corners.to_vec())]));
    Circuit {
        title: String::new(),
        topology: CircuitLayout::new().finish(),
        batches: vec![batch],
        options: Options::default(),
        nodesets: Vec::new(),
        initial_conditions: Vec::new(),
        events: None,
        detached: None,
        ratings: Ratings::default(),
        identity: 0,
    }
}

const LIMITS: StepLimits =
    StepLimits { longest: 0.1, shortest: 1e-12, initial: 1e-3, reference: 0.02 };
const SPACING: f64 = 1e-11;

/// Accepts every point and doubles every step.
fn walk(circuit: &Circuit) -> Vec<Proposal> {
    let breakpoints = Breakpoints::new(circuit, 1.0, &[], SPACING);
    let mut stepper = Stepper::new(LIMITS);
    let mut taken = Vec::new();
    while stepper.time() < 1.0 {
        let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        assert!(proposal.step > 0.0 && proposal.step <= LIMITS.longest * (1.0 + 1e-9));
        stepper.accept(&proposal, 2.0 * proposal.step, 2);
        taken.push(proposal);
        assert!(taken.len() < 1000);
    }
    taken
}

#[test]
fn corners_and_the_end_are_hit_exactly() {
    let corners = [0.1, 0.1 + 1e-13, 0.3, 0.7, 1.0 - 1e-12];
    let points = walk(&circuit(&corners));
    let hit: Vec<f64> = points.iter().filter(|p| p.corner).map(|p| p.time).collect();
    // The second and the last corner are too close to their neighbours.
    assert_eq!(hit, [0.1, 0.3, 0.7, 1.0]);
    for (before, after) in points.iter().zip(&points[1..]) {
        if before.corner {
            assert_eq!(after.order, 1);
            assert!(after.step <= 0.1 * 0.4, "{after:?}");
        }
    }
    // The first step follows the rule of ngspice: a tenth of the least of
    // the initial step, a tenth of the reference and of the first gap.
    assert!((points[0].step - 1e-4).abs() < 1e-18, "{:?}", points[0]);
}

#[test]
fn rejected_steps_shrink_until_the_shortest_one_fails() {
    let circuit = circuit(&[0.5]);
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    let mut stepper = Stepper::new(LIMITS);
    let mut last = f64::INFINITY;
    let mut attempts = 0;
    loop {
        let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        assert!(proposal.step < last && !proposal.corner);
        last = proposal.step;
        attempts += 1;
        if !stepper.reject(proposal.step * 0.9, 1) {
            break;
        }
    }
    assert_eq!(last, LIMITS.shortest);
    assert!(attempts < 200);
}

#[test]
fn a_corner_is_not_lost_when_the_step_to_it_is_rejected() {
    let circuit = circuit(&[1e-3]);
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    let mut stepper = Stepper::new(LIMITS);
    let mut times = Vec::new();
    while stepper.time() < 0.01 {
        let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        // Reject the first attempt at every corner by a hair.
        if proposal.corner && proposal.step > 1e-6 {
            assert!(stepper.reject(proposal.step * (1.0 - 1e-15), 1));
            continue;
        }
        stepper.accept(&proposal, 2.0 * proposal.step, 2);
        times.push(proposal.time);
    }
    assert!(times.contains(&1e-3), "{times:?}");
}

#[test]
fn a_device_that_repeats_a_breakpoint_is_reported() {
    #[derive(Clone)]
    struct Stuck;
    impl DeviceModel for Stuck {
        fn name(&self) -> &str {
            "stuck"
        }
        fn eval(&self, _: &EvalContext<'_>, _: &mut Stamps<'_>) {}
        fn next_breakpoint(&self, _: f64) -> Option<f64> {
            Some(0.0)
        }
    }
    let mut circuit = circuit(&[]);
    circuit.batches.push(Box::new(Batch(vec![Stuck])));
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    assert!(breakpoints.after(0.0).unwrap_err().to_string().contains("breakpoint"));
}

#[test]
fn a_disturbance_is_a_corner_for_one_step() {
    let circuit = circuit(&[0.3]);
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    // Known before: the steps lead up to it.
    let mut stepper = Stepper::new(LIMITS);
    let mut proposal = stepper.propose(&breakpoints, 0.01).unwrap();
    while !proposal.corner {
        stepper.accept(&proposal, 2.0 * proposal.step, 2);
        proposal = stepper.propose(&breakpoints, 0.01).unwrap();
    }
    assert_eq!(proposal.time, 0.01);
    // Withdrawn: the next corner is the breakpoint, and one that misses it by
    // rounding is the same.
    let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
    assert!(!proposal.corner && proposal.time > stepper.time());
    let mut late = stepper.clone();
    loop {
        let proposal = late.propose(&breakpoints, 0.3 - 1e-13).unwrap();
        late.accept(&proposal, 2.0 * proposal.step, 2);
        if proposal.corner {
            assert_eq!(proposal.time, 0.3);
            break;
        }
    }
    // Found during the step: it ends there, and the next one starts small.
    let cut = proposal.time - proposal.step / 4.0;
    let proposal = stepper.interrupt(&proposal, cut);
    assert_eq!((proposal.time, proposal.corner), (cut, true));
    stepper.accept(&proposal, 1.0, 2);
    assert_eq!(stepper.smooth_points(), 1);
    let next = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
    assert!(next.step < proposal.step);
}

/// Whatever step is asked for, time goes on, also just before a corner.
#[test]
fn time_never_stands_still() {
    let circuit = circuit(&[0.5]);
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    let mut stepper = Stepper::new(LIMITS);
    let mut count = 0;
    while stepper.time() < 0.5 {
        let before = stepper.time();
        let near = before > 0.5 - 20.0 * LIMITS.shortest;
        let mut proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        // The solution jumps somewhere before the corner.
        while proposal.time > 0.5 - 10.0 * LIMITS.shortest && stepper.reject(0.1 * proposal.step, 1)
        {
            proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        }
        assert!(proposal.time > before && proposal.time <= 0.5, "{before} {proposal:?}");
        stepper.accept(&proposal, if near { 0.0 } else { 0.1 }, 1);
        count += 1;
        assert!(count < 1000);
    }
    assert_eq!(stepper.time(), 0.5);
}

/// A corner so close that the search would count it as the present point is still ahead.
#[test]
fn a_corner_next_to_a_pause_is_kept() {
    let mut stepper = Stepper::new(LIMITS);
    let old = circuit(&[0.3]);
    let breakpoints = Breakpoints::new(&old, 1.0, &[], SPACING);
    while stepper.time() < 0.29 {
        let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        stepper.accept(&proposal, proposal.step.max(0.01), 2);
    }
    let near = Proposal { time: 0.3 - 0.5 * SPACING, step: 1e-3, order: 2, corner: false };
    stepper.accept(&near, 1e-3, 2);
    stepper.look_again(SPACING);
    stepper.look_again(SPACING);
    assert_eq!(stepper.propose(&breakpoints, f64::INFINITY).unwrap().time, 0.3);
}

/// A digital part ends a step where it was going to end anyway. The step is then longer than the
/// shortest one by rounding alone, and nothing shorter is left.
#[test]
fn a_step_that_is_the_shortest_but_for_rounding_is_not_tried_again() {
    let circuit = circuit(&[]);
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    let mut is_rounded_up = false;
    for index in 1..100 {
        let mut stepper = Stepper::new(LIMITS);
        let start = 0.005 * f64::from(index);
        let first = Proposal { time: start, step: start, order: 1, corner: false };
        stepper.accept(&first, 1e-3, 1);
        let mut attempts = 0;
        loop {
            let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
            let proposal = stepper.interrupt(&proposal, proposal.time);
            is_rounded_up |= proposal.step > LIMITS.shortest && proposal.step < 1.001e-12;
            attempts += 1;
            assert!(attempts < 100, "{proposal:?}");
            if !stepper.reject(0.5 * proposal.step, 1) {
                break;
            }
        }
    }
    assert!(is_rounded_up);
}

/// Something that wants a step only a hair shorter each time does not hold up the analysis.
#[test]
fn many_rejections_in_a_row_end() {
    let circuit = circuit(&[]);
    let breakpoints = Breakpoints::new(&circuit, 1.0, &[], SPACING);
    let mut stepper = Stepper::new(LIMITS);
    let first = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
    stepper.accept(&first, 0.1, 1);
    let mut attempts = 0;
    loop {
        let proposal = stepper.propose(&breakpoints, f64::INFINITY).unwrap();
        attempts += 1;
        assert!(attempts < 200);
        if !stepper.reject(proposal.step * (1.0 - 1e-12), 1) {
            break;
        }
    }
}
