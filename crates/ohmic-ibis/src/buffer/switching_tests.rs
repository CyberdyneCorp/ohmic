use super::*;
use crate::{Choice, read};
use ohmic_base::SourceId;

/// An output whose rising edge takes 4 s after 1 s of delay, and whose falling edge takes 2 s
/// without one.
fn behaviour() -> Behaviour {
    let text = "[IBIS Ver] 4.2\n[Model] OUT\nModel_type Output\nC_comp 0 NA NA\n\
                [Voltage Range] 3 NA NA\n[Pulldown]\n-3 -0.3 NA NA\n6 0.6 NA NA\n\
                [Pullup]\n-3 0.3 NA NA\n6 -0.6 NA NA\n\
                [Rising Waveform]\nR_fixture = 10\nV_fixture = 0\n0 0 NA NA\n1 0 NA NA\n\
                5 1.5 NA NA\n6 1.5 NA NA\n\
                [Falling Waveform]\nR_fixture = 10\nV_fixture = 0\n0 1.5 NA NA\n2 0 NA NA\n[End]\n";
    let (file, _) = read(text, SourceId(0));
    Behaviour::new(&file.models[0], Choice::default()).unwrap()
}

/// The shares of a half in steps of 10 ms after switches at some times.
fn shares(half: usize, switches: &[(f64, bool)]) -> Vec<f64> {
    let behaviour = behaviour();
    let mut half = Half::new(half);
    half.rest(half.index == Model::PULLDOWN);
    let mut switches = switches.iter().peekable();
    (0..2000)
        .map(|step| {
            let time = f64::from(step) * 0.01;
            while let Some((start, is_high)) = switches.next_if(|(start, _)| *start <= time) {
                let is_on = *is_high == (half.index == Model::PULLUP);
                assert!(half.switch(is_on, *start, &behaviour).is_some());
            }
            half.forget(&behaviour, time);
            half.share(&behaviour, time)
        })
        .collect()
}

fn largest_jump(shares: &[f64]) -> f64 {
    shares.windows(2).fold(0.0, |most, pair| most.max((pair[1] - pair[0]).abs()))
}

#[test]
fn an_edge_has_its_delay_and_reaches_the_other_state() {
    let up = shares(Model::PULLUP, &[(1.0, true)]);
    assert_eq!((up[0], up[190]), (0.0, 0.0));
    assert!(up[400] > 0.2 && up[400] < 0.8);
    assert_eq!(up[1999], 1.0);
    let down = shares(Model::PULLDOWN, &[(1.0, true)]);
    assert_eq!((down[0], down[1999]), (1.0, 0.0));
}

#[test]
fn an_edge_before_the_end_of_the_last_one_does_not_jump() {
    let smooth = largest_jump(&shares(Model::PULLUP, &[(1.0, true), (12.0, false)]));
    for second in [1.0, 1.5, 2.5, 4.0, 5.9, 6.5] {
        let up = shares(Model::PULLUP, &[(1.0, true), (second, false), (second + 1.0, true)]);
        assert!(largest_jump(&up) < 2.0 * smooth, "{second}: {}", largest_jump(&up));
        assert!(up.iter().all(|share| (-0.05..=1.05).contains(share)));
        assert_eq!(up[1999], 1.0);
    }
    // The rising edge has a delay of 1 s, the falling one has none. A shorter pulse never arrives.
    let up = shares(Model::PULLUP, &[(1.0, true), (1.9, false)]);
    assert!(up.iter().all(|share| *share == 0.0));
}

#[test]
fn many_early_edges_stay_between_the_states() {
    let switches: Vec<(f64, bool)> =
        (0..15).map(|index| (1.0 + 0.7 * f64::from(index), index % 2 == 0)).collect();
    for half in [Model::PULLUP, Model::PULLDOWN] {
        let shares = shares(half, &switches);
        assert!(shares.iter().all(|share| (-0.02..=1.02).contains(share)));
        assert_eq!(shares[1999], f64::from(half == Model::PULLUP));
    }
}

#[test]
fn a_crossing_is_found_where_the_voltage_passes() {
    let at = |is_high, from, to| crossing(is_high, [0.2, 0.8], [(1.0, from), (3.0, to)]);
    let found = at(false, 0.0, 1.6).unwrap();
    assert!((found.time - 2.0).abs() < 1e-12 && found.just_after > found.time);
    assert!(at(false, 0.0, 0.7).is_none() && at(true, 1.0, 0.3).is_none());
    assert!((at(true, 1.0, 0.0).unwrap().time - 2.6).abs() < 1e-12);
    // A level that is behind its voltage changes at once.
    assert_eq!(at(false, 0.9, 0.9).unwrap().time, 3.0);
}

#[test]
fn a_die_without_capacitance_has_no_shares_below_zero() {
    // The waveforms of the file ask for some.
    let chip = include_str!("../../../../examples/ibis/io_cell.ibs");
    let least = |text: &str| {
        let (file, _) = read(text, SourceId(0));
        let behaviour = Behaviour::new(file.model("OUT").unwrap(), Choice::default()).unwrap();
        let shapes = behaviour.shapes(true).unwrap();
        let shares = (0..1000).flat_map(|step| shapes.at(f64::from(step) * 5e-12));
        shares.fold(0.0, f64::min)
    };
    assert!(least(chip) < -0.01);
    let without = chip.replace("C_comp           2.6246pF  2.7056pF  2.4952pF", "C_comp 0 0 0");
    assert_eq!(least(&without), 0.0);
}
