//! Timing worked out by hand.

use proptest::prelude::*;

use super::*;
use crate::model::{Data, Function, Gate, Pattern, Storage, Trigger};
use crate::primitive::{Action, Command, Drive, Logic, LogicOutput, Signal, Stimulus, Time, Wire};

const NS: f64 = 1e-9;

/// A network whose nodes are found by name.
#[derive(Default)]
struct Net {
    kernel: Kernel,
    names: Vec<String>,
}

impl Net {
    fn node(&mut self, name: &str) -> usize {
        self.names.iter().position(|known| known == name).unwrap_or_else(|| {
            self.names.push(name.to_owned());
            self.kernel.add_node(State::INITIAL)
        })
    }

    /// Adds a device. A name starting with `~` is inverted, `-` is open.
    fn add(&mut self, model: Model, inputs: &str, outputs: &str) {
        let connection = |net: &mut Self, name: &str| {
            let inverted = name.starts_with('~');
            (name != "-").then(|| Input { node: net.node(name.trim_start_matches('~')), inverted })
        };
        let inputs = inputs.split_whitespace().map(|name| connection(self, name)).collect();
        let outputs: Vec<_> =
            outputs.split_whitespace().map(|name| connection(self, name)).collect();
        let kernel = &mut self.kernel;
        let outputs = outputs
            .into_iter()
            .map(|output| output.map(|output| kernel.add_driver(output.node, output.inverted)))
            .collect();
        kernel.add_instance(model, inputs, outputs);
    }

    /// Plays `rows`, with times in nanoseconds, on the nodes `outputs`.
    fn play(&mut self, outputs: &str, rows: &[(f64, &str)]) {
        let text: Vec<_> =
            rows.iter().map(|(time, states)| format!("{time}n {states}\n")).collect();
        let count = outputs.split_whitespace().count();
        let pattern = Pattern::parse(&text.concat(), count).unwrap();
        self.add(Model::Pattern(pattern.into()), "", outputs);
    }

    fn start(&mut self) {
        self.kernel.settle().unwrap();
        self.kernel.begin();
    }

    /// Runs to the end. Returns the history of `node` as `time:state`, with
    /// times in units of 10 ps.
    fn history(&mut self, node: &str) -> String {
        let node = self.node(node);
        self.start();
        let mut history = self.kernel.state(node).to_string();
        while let Some(time) = self.kernel.step(1.0) {
            if self.kernel.changed().contains(&node) {
                let at = (time / NS * 100.0).round();
                history += &format!(" {at}:{}", self.kernel.state(node));
            }
        }
        history
    }
}

fn timing(rise: f64, fall: f64, inertial: bool) -> Timing {
    Timing { rise: rise * NS, fall: fall * NS, inertial }
}

fn gate(function: Function, inverted: bool, timing: Timing) -> Model {
    Model::Gate(Gate { function, inverted, timing })
}

fn buffer(timing: Timing) -> Model {
    gate(Function::Or, false, timing)
}

const PULSE: &[(f64, &str)] = &[(0.0, "0s"), (10.0, "1s"), (11.0, "0s"), (20.0, "1s")];

#[test]
fn a_transport_delay_keeps_short_pulses() {
    let mut net = Net::default();
    net.play("a", PULSE);
    net.add(buffer(timing(2.0, 2.5, false)), "a", "y");
    assert_eq!(net.history("y"), "0s 1200:1s 1350:0s 2200:1s");
}

/// The return at 11 ns arrives after 1.5 ns, before the pulse itself.
#[test]
fn a_later_change_that_arrives_earlier_replaces_the_pulse() {
    let mut net = Net::default();
    net.play("a", PULSE);
    net.add(buffer(timing(3.0, 1.5, false)), "a", "y");
    assert_eq!(net.history("y"), "0s 2300:1s");
}

#[test]
fn an_inertial_delay_swallows_short_pulses() {
    let mut net = Net::default();
    net.play("a", PULSE);
    net.add(buffer(timing(2.0, 2.5, true)), "a", "y");
    net.add(buffer(timing(0.5, 0.75, true)), "a", "fast");
    assert_eq!(net.history("y"), "0s 2200:1s");
    assert_eq!(net.history("fast"), "0s 1050:1s 1175:0s 2050:1s");
}

/// 0 to U takes the rise delay, 1 to U the fall delay.
#[test]
fn the_delay_to_an_unknown_level_is_that_of_leaving_the_old_one() {
    let mut net = Net::default();
    net.play("a", &[(0.0, "0s"), (10.0, "Us"), (20.0, "1s"), (30.0, "Us"), (40.0, "0s")]);
    net.add(buffer(timing(1.0, 3.0, false)), "a", "y");
    net.add(gate(Function::Or, true, timing(1.0, 3.0, false)), "a", "inverse");
    // A `~` on an output changes the node, not the delay.
    net.add(buffer(timing(1.0, 3.0, false)), "a", "~tilde");
    assert_eq!(net.history("y"), "0s 1100:Us 2100:1s 3300:Us 4300:0s");
    assert_eq!(net.history("inverse"), "1s 1300:Us 2300:0s 3100:Us 4100:1s");
    assert_eq!(net.history("tilde"), "1s 1100:Us 2100:0s 3300:Us 4300:1s");
}

/// A static hazard: the direct path is 1 ns faster than the inverted one.
#[test]
fn a_hazard_appears() {
    let mut net = Net::default();
    let one = timing(1.0, 1.0, false);
    net.play("a", &[(0.0, "0s"), (10.0, "1s"), (20.0, "0s")]);
    net.add(gate(Function::Or, true, one), "a", "n");
    net.add(gate(Function::And, false, one), "a n", "y");
    assert_eq!(net.history("y"), "0s 1100:1s 1200:0s");
}

/// Two tristate buffers share a bus. Enable of the first ends at 10 ns, that of
/// the second starts at 12 ns, and at 20 ns both drive.
#[test]
fn a_bus_resolves_its_drivers() {
    let mut net = Net::default();
    net.play("a b", &[(0.0, "0s 1s")]);
    net.play("ea eb", &[(0.0, "1s 0s"), (10.0, "0s 0s"), (12.0, "0s 1s"), (20.0, "1s 1s")]);
    net.add(Model::Tristate(Timing::same(NS, false)), "a ea", "bus");
    net.add(Model::Tristate(Timing::same(NS, false)), "b eb", "bus");
    assert_eq!(net.history("bus"), "0s 1100:Uz 1300:1s 2100:Us");
}

/// The level changes at 10 ns and the strength at 10.5 ns. With an inertial
/// delay neither disturbs the other.
#[test]
fn a_tristate_buffer_delays_level_and_strength_separately() {
    for inertial in [false, true] {
        let mut net = Net::default();
        net.play("a", &[(0.0, "0s"), (10.0, "1s")]);
        net.play("e", &[(0.0, "0s"), (10.5, "1s"), (15.0, "0s"), (15.2, "1s")]);
        net.add(Model::Tristate(Timing::same(NS, inertial)), "a e", "y");
        let glitch = if inertial { "" } else { " 1600:1z 1620:1s" };
        assert_eq!(net.history("y"), format!("0z 1100:1z 1150:1s{glitch}"));
    }
}

fn storage(trigger: Trigger, initial: Level) -> Model {
    Model::Storage(Storage {
        data: Data::Next,
        trigger,
        initial,
        data_delay: 1.0 * NS,
        control_delay: 2.0 * NS,
        set_delay: 3.0 * NS,
        reset_delay: 4.0 * NS,
        timing: timing(0.1, 0.2, false),
    })
}

#[test]
fn a_flip_flop_samples_at_the_edge() {
    let mut net = Net::default();
    net.play("d", &[(0.0, "1s"), (15.0, "0s"), (45.0, "Us")]);
    let clock = [(0.0, "0s"), (10.0, "1s"), (20.0, "0s"), (30.0, "Us"), (35.0, "1s"), (40.0, "0s")];
    net.play("c", &[&clock[..], &[(50.0, "1s")]].concat());
    net.add(storage(Trigger::Edge, Level::Zero), "d c - -", "q n");
    // 2 ns after the clock, then 0.1 ns to rise or 0.2 ns to fall.
    assert_eq!(net.history("q"), "0s 1210:1s 3720:0s 5210:Us");
    assert_eq!(net.history("n"), "1s 1220:0s 3710:1s 5220:Us");
}

#[test]
fn set_and_reset_win_over_the_clock() {
    let mut net = Net::default();
    net.play("d c", &[(0.0, "0s 0s"), (15.0, "0s 1s"), (18.0, "0s 0s"), (50.0, "1s 1s")]);
    net.play(
        "s r",
        &[
            (0.0, "0s 0s"),
            (10.0, "1s 0s"), // set
            (20.0, "1s 1s"), // both: unknown
            (30.0, "0s 1s"), // only reset is left
            (40.0, "0s 0s"), // the level stays
        ],
    );
    net.add(storage(Trigger::Edge, Level::Unknown), "d c s r", "q -");
    assert_eq!(net.history("q"), "Us 1310:1s 2420:Us 3320:0s 5210:1s");
}

#[test]
fn a_latch_is_open_while_enabled() {
    let mut net = Net::default();
    net.play("d", &[(0.0, "0s"), (5.0, "1s"), (12.0, "0s"), (14.0, "1s"), (25.0, "0s")]);
    net.play("e", &[(0.0, "0s"), (10.0, "1s"), (20.0, "0s")]);
    net.add(storage(Trigger::Level, Level::Zero), "d e - -", "q -");
    assert_eq!(net.history("q"), "0s 1210:1s 1320:0s 1510:1s");
}

#[test]
fn a_latch_opens_again_after_set() {
    let mut net = Net::default();
    net.play("d e", &[(0.0, "0s 1s")]);
    net.play("s", &[(0.0, "0s"), (10.0, "1s"), (20.0, "0s")]);
    net.add(storage(Trigger::Level, Level::One), "d e s -", "q -");
    assert_eq!(net.history("q"), "0s 1310:1s 2320:0s");
}

#[test]
fn an_unknown_reset_masks_set_only_at_the_start() {
    let mut net = Net::default();
    net.play("d c", &[(0.0, "0s 0s")]);
    net.play("s r", &[(0.0, "1s Us"), (10.0, "0s Us"), (20.0, "1s Us")]);
    net.add(storage(Trigger::Edge, Level::Zero), "d c s r", "q -");
    assert_eq!(net.history("q"), "0s 2310:1s");
}

/// Two cross-coupled NOR gates.
fn latch(rows: &[(f64, &str)]) -> Net {
    let mut net = Net::default();
    let one = timing(1.0, 1.0, false);
    net.play("s r", rows);
    net.add(gate(Function::Or, true, one), "r p", "q");
    net.add(gate(Function::Or, true, one), "s q", "p");
    net
}

#[test]
fn loops_come_to_rest() {
    let mut set = latch(&[(0.0, "1s 0s"), (10.0, "0s 0s"), (20.0, "0s 1s")]);
    assert_eq!(set.history("q"), "1s 2100:0s");
    assert_eq!(set.history("p"), "0s 2200:1s");
    // With both inputs at zero either output could be one. As in XSPICE, the
    // gate that comes first decides.
    assert_eq!(latch(&[(0.0, "0s 0s")]).history("q"), "1s");
    // An inverter that drives itself has no level.
    let mut ring = Net::default();
    ring.add(gate(Function::Or, true, timing(1.0, 1.0, false)), "x", "x");
    assert_eq!(ring.history("x"), "Us");
}

#[test]
fn a_long_chain_comes_to_rest() {
    let mut net = Net::default();
    net.play("n0", &[(0.0, "1s")]);
    // Against the order in which the gates run.
    for index in (0..50).rev() {
        let (input, output) = (format!("n{index}"), format!("n{}", index + 1));
        net.add(gate(Function::Or, true, timing(1.0, 1.0, false)), &input, &output);
    }
    assert_eq!(net.history("n49"), "0s");
}

/// A counter made of flip-flops that toggle, with a bus and a latch.
fn busy(changes: &[(u32, bool)]) -> Net {
    let mut net = Net::default();
    let mut rows = vec![(0.0, "0s")];
    let mut time = 0.0;
    for &(wait, level) in changes {
        time += f64::from(wait) * 0.37;
        rows.push((time, if level { "1s" } else { "0s" }));
    }
    net.play("c", &rows);
    net.add(storage(Trigger::Edge, Level::Zero), "m c - -", "q m");
    net.add(storage(Trigger::Level, Level::Zero), "q c - -", "l -");
    net.add(gate(Function::Xor, false, timing(0.4, 0.9, true)), "q c l", "x");
    net.add(Model::Tristate(Timing::same(0.7 * NS, true)), "x c", "bus");
    net.add(Model::Tristate(Timing::same(0.3 * NS, false)), "l ~q", "bus");
    net.add(tristate(switching(1.1, 0.8, 0.3)), "x l", "line");
    net.add(tristate(switching(0.2, 1.3, f64::INFINITY)), "q c", "line");
    net
}

/// The delays of an output of `PSpice` in nanoseconds: on, off, and the shortest
/// pulse that shows.
fn switching(on: f64, off: f64, narrowest: f64) -> Switching {
    let (on, off) = (on * NS, off * NS);
    Switching {
        rise: on,
        fall: on,
        high_to_off: off,
        low_to_off: off,
        off_to_high: on,
        off_to_low: on,
        inertial: true,
        narrowest: narrowest * NS,
    }
}

/// A buffer of `PSpice` with the inputs `in` and `enable`.
fn tristate(switching: Switching) -> Model {
    let drive = Drive { high: 40, low: 41 };
    let output = LogicOutput { source: Wire::Input(0), drive, switching };
    Model::Logic(Logic { steps: Vec::new(), outputs: vec![output], enable: Some(1) }.into())
}

/// Pulses of 1, 3 and 1 ns through a delay of 4 ns.
#[test]
fn a_pulse_that_is_a_little_too_short_makes_the_output_unknown() {
    let pulses =
        [(0.0, "0s 1s"), (10.0, "1s 1s"), (11.0, "0s 1s"), (20.0, "1s 1s"), (23.0, "0s 1s")];
    let mut net = Net::default();
    net.play("a on", &pulses);
    net.add(tristate(switching(4.0, 4.0, f64::INFINITY)), "a on", "y");
    net.add(tristate(switching(4.0, 4.0, 2.0)), "a on", "marked");
    net.add(tristate(switching(0.5, 0.5, 2.0)), "a on", "fast");
    assert_eq!(net.history("y"), "0s");
    assert_eq!(net.history("marked"), "0s 2400:Us 2700:0s");
    assert_eq!(net.history("fast"), "0s 1050:1s 1150:0s 2050:1s 2350:0s");
}

/// The end of a pulse can arrive before its start, or with it. The output shows
/// even then that there was one, and goes on with its usual delays.
#[test]
fn the_end_of_a_pulse_may_overtake_its_start() {
    let pulses = [
        (0.0, "0s 1s"),
        (10.0, "1s 1s"),
        (12.0, "0s 1s"),
        (20.0, "1s 1s"),
        (23.0, "0s 1s"),
        (30.0, "1s 1s"),
        (40.0, "0s 1s"),
    ];
    let mut net = Net::default();
    net.play("a on", &pulses);
    let slow = Switching { fall: 1.0 * NS, ..switching(4.0, 4.0, 2.0) };
    net.add(tristate(slow), "a on", "y");
    assert_eq!(net.history("y"), "0s 1300:Us 1400:0s 2400:Us 2400:0s 3400:1s 4100:0s");
}

/// Two pulses at an output that is off when it is one. It may be zero at any
/// time from the first one on, and then has the strength of a zero.
#[test]
fn an_unknown_output_is_as_strong_as_the_level_it_may_have() {
    let pulses = [(0.0, "1s 1s"), (10.0, "0s 1s"), (13.0, "1s 1s"), (16.0, "0s 1s")];
    let mut net = Net::default();
    net.play("a on", &pulses);
    let slow = Switching { rise: 50.0 * NS, fall: 8.0 * NS, ..switching(8.0, 8.0, 2.0) };
    let output =
        LogicOutput { source: Wire::Input(0), drive: Drive { high: 0, low: 63 }, switching: slow };
    let gate = Logic { steps: Vec::new(), outputs: vec![output], enable: Some(1) };
    net.add(Model::Logic(gate.into()), "a on", "y");
    assert_eq!(net.history("y"), "Uz 1800:Us 6300:0s");
}

/// A level that is not known on the way to another one is no pulse, however short
/// it is. With a delay of 4 ns, all from 30 to 33 ns is one.
#[test]
fn the_time_of_a_slow_edge_passes_through() {
    use Level::{Falling, One, Rising, Unknown, Zero};
    let edge = [(10.0, Rising), (11.0, One), (20.0, Falling), (22.0, Zero)];
    let pulse = [(30.0, Rising), (31.0, One), (32.0, Falling), (33.0, Zero)];
    let lost = [(40.0, One), (42.0, Unknown), (45.0, One)];
    let commands = [(0.0, Zero)].iter().chain(&edge).chain(&pulse).chain(&lost);
    let commands = commands.map(|&(time, level)| {
        Command::Timed(Time::At(time * NS), Action::Set(vec![Signal::Level(level)]))
    });
    let stimulus = Stimulus::new(1, commands.collect());
    let mut net = Net::default();
    net.add(Model::Stimulus(stimulus.into(), Drive { high: 63, low: 63 }), "", "a");
    net.play("on", &[(0.0, "1s")]);
    net.add(tristate(switching(4.0, 4.0, f64::INFINITY)), "a on", "y");
    assert_eq!(net.history("y"), "0s 1400:Rs 1500:1s 2400:Fs 2600:0s 4400:Us 4900:1s");
}

/// Two outputs share a bus with a weak pull-up. They overlap from 20 to 25 ns.
#[test]
fn a_bus_goes_to_the_strongest_driver() {
    let mut net = Net::default();
    net.play("a", &[(0.0, "0s"), (15.0, "1s")]);
    net.play("one", &[(0.0, "1s"), (10.0, "0s"), (20.0, "1s")]);
    net.play("two", &[(0.0, "0s"), (25.0, "1s")]);
    net.play("low", &[(0.0, "0s")]);
    net.add(tristate(switching(1.0, 2.0, f64::INFINITY)), "a one", "bus");
    net.add(tristate(switching(1.0, 2.0, f64::INFINITY)), "low two", "bus");
    assert_eq!(net.history("bus"), "0s 1200:Uz 2100:1s 2600:Us");
    let bus = net.node("bus");
    let weak = State { level: Level::One, strength: Strength::Drive(5) };
    net.kernel.add_fresh_driver(bus, weak);
    assert_eq!(net.history("bus"), "0s 1200:1r 2100:1s 2600:Us");
}

/// Every change of every node from now up to `limit`.
fn record(kernel: &mut Kernel, limit: f64) -> Vec<(f64, usize, String)> {
    let mut record = Vec::new();
    while let Some(time) = kernel.step(limit) {
        let changes = kernel.changed().iter();
        record.extend(changes.map(|&node| (time, node, kernel.state(node).to_string())));
    }
    record
}

proptest! {
    /// Whatever is tried and undone, the outcome is that of going straight on.
    #[test]
    fn undone_work_leaves_no_trace(
        changes in prop::collection::vec((1_u32..12, any::<bool>()), 1..30),
        steps in prop::collection::vec((0.01_f64..4.0, 0.01_f64..8.0), 1..60),
    ) {
        let mut straight = busy(&changes);
        straight.start();
        let mut tried = busy(&changes);
        tried.start();
        let mut time = 0.0;
        let mut history = Vec::new();
        for (step, trial) in steps {
            record(&mut tried.kernel, time + trial * NS);
            tried.kernel.rollback();
            time += step * NS;
            history.extend(record(&mut tried.kernel, time));
            tried.kernel.commit();
        }
        prop_assert_eq!(history, record(&mut straight.kernel, time));
    }
}

/// The smaller group moves, so that a node changes its group only a few times.
#[test]
fn a_chain_of_switches_grows_from_both_ends() {
    const LENGTH: usize = 1000;
    let most = Drive { high: 63, low: 63 };
    for backwards in [false, true] {
        let mut kernel = Kernel::default();
        let nodes: Vec<usize> = (0..=LENGTH).map(|_| kernel.add_node(State::FLOATING)).collect();
        let controls: Vec<usize> =
            (0..LENGTH).map(|_| kernel.add_node(State::strong(Level::One))).collect();
        for index in 0..LENGTH {
            let place = if backwards { LENGTH - 1 - index } else { index };
            kernel.add_switch(controls[place], [nodes[place], nodes[place + 1]], most);
        }
        assert!(controls.iter().all(|&control| kernel.nodes[control].steers.len() <= 2));
        let driver = kernel.add_fresh_driver(nodes[0], State::strong(Level::One));
        kernel.drivers[driver].state = State::strong(Level::One);
        kernel.resolve_all();
        assert_eq!(kernel.state(nodes[LENGTH]).level, Level::One);
    }
}
