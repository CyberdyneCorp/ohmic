//! Makes the records of `ohmic.h` from what Ohmic has found.

use ohmic_base::Severity;
use ohmic_lvs::{DeviceName, Side, Size, WrongNet};
use ohmic_report::layout::Extracted;
use ohmic_report::{Json, lvs, optimize};
use ohmic_session::faults::{Consequence, FaultReport, FaultResult, Outcome};
use ohmic_session::optimize::{Ending, Optimum, Variable};
use ohmic_session::rank::{Effect, Effects, Origin, Ranked, Ranking, State};
use ohmic_session::verify::{
    Bounds, Condition, Finding, Report, Requirement, Stop, Tally, Verdict, Verification, Yield,
};

use crate::border::{Arena, Array};
use crate::messages::Message;
use crate::records::*;

/// What a run says about limits. The numbers are those of `ohmic.h`.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum Judgement {
    NotChecked = 0,
    Pass = 1,
    Missed = 2,
    Undecided = 3,
}

/// Why a run took fewer samples than it might.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum Early {
    AllSamples = 0,
    YieldNarrow = 1,
    YieldMissed = 2,
    YieldReached = 3,
}

/// Why a search ended.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum SearchEnd {
    Met = 1,
    Settled = 2,
    Exhausted = 3,
    Limit = 4,
    Interrupted = 5,
}

/// Where a tolerance comes from.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum Basis {
    Netlist = 1,
    Specification = 2,
    Nowhere = 3,
}

/// What an effect is like.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum Kind {
    Linear = 1,
    NotLinear = 2,
    Lost = 3,
    None = 4,
    NoValue = 5,
}

/// What a fault does.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum Does {
    Kept = 1,
    Missed = 2,
    Overload = 3,
    NotKnown = 4,
}

/// Whether two circuits are the same.
#[derive(Clone, Copy, Debug)]
#[repr(i32)]
enum Same {
    Match = 1,
    Mismatch = 2,
    MatchUndecided = 3,
}

const fn judged(verdict: Option<Verdict>) -> i32 {
    (match verdict {
        None => Judgement::NotChecked,
        Some(Verdict::Pass) => Judgement::Pass,
        Some(Verdict::Miss) => Judgement::Missed,
        Some(Verdict::Undecided) => Judgement::Undecided,
    }) as i32
}

/// A number that may be missing.
fn number(value: Option<f64>) -> f64 {
    value.unwrap_or(f64::NAN)
}

fn limit(arena: &Arena, found: &Requirement) -> OhmicLimit {
    let Bounds { least, most, target, .. } = found.bounds;
    OhmicLimit {
        measurement: arena.text(&found.measurement),
        unit: arena.text(&found.unit),
        line: found.line,
        min: number(least),
        max: number(most),
        target: number(target),
    }
}

fn condition(arena: &mut Arena, found: &Condition) -> OhmicCondition {
    let (names, values): (Vec<_>, Vec<_>) = found.variation.values().unzip();
    let (names, value_count) = arena.texts(&names);
    OhmicCondition {
        corner: arena.maybe(found.corner.as_deref()),
        names,
        values: arena.numbers(values).0,
        value_count,
    }
}

fn variable(arena: &Arena, found: &Variable, value: f64) -> OhmicVariable {
    OhmicVariable {
        name: arena.text(&found.name),
        min: found.low,
        max: found.high,
        scale: arena.text(&optimize::scale(found)),
        value,
    }
}

/// What a specification asks for.
pub(crate) fn specification(
    arena: &mut Arena,
    from: &Verification,
    netlist: &str,
) -> OhmicSpecificationData {
    let (conditions, condition_count) = arena.records(from.conditions(), condition);
    let (limits, limit_count) =
        arena.records(from.requirements(), |arena, found| limit(arena, found));
    let (variables, variable_count) =
        arena.records(from.variables(), |arena, found| variable(arena, found, f64::NAN));
    let sampling = from.sampling();
    OhmicSpecificationData {
        title: arena.text(from.title()),
        netlist: arena.text(netlist),
        conditions,
        condition_count,
        limits,
        limit_count,
        variables,
        variable_count,
        sample_count: sampling.map_or(0, |sampling| sampling.count),
        confidence: number(sampling.map(|sampling| sampling.confidence)),
        required_yield: number(sampling.and_then(|sampling| sampling.required)),
    }
}

/// A finding with its place. `condition` counts from 0 here, and from 1 for C.
fn finding(arena: &Arena, condition: usize, sample: Option<u64>, found: &Finding) -> OhmicFinding {
    let reason = match found {
        Finding::Nothing(reason) => Some(reason.as_str()),
        Finding::Value { .. } => None,
    };
    OhmicFinding {
        condition: condition + 1,
        sample: sample.unwrap_or(0),
        value: number(found.value()),
        margin: number(found.margin()),
        reason: arena.maybe(reason),
    }
}

/// Why there are no results under a condition.
fn without(arena: &Arena, condition: usize, sample: Option<u64>, reason: &str) -> OhmicFinding {
    finding(arena, condition, sample, &Finding::Nothing(reason.to_owned()))
}

fn share(arena: &mut Arena, found: Option<&Yield>) -> *const OhmicYield {
    let Some(found) = found else { return std::ptr::null() };
    let stop = match found.stop {
        None => Early::AllSamples,
        Some(Stop::Narrow) => Early::YieldNarrow,
        Some(Stop::Missed) => Early::YieldMissed,
        Some(Stop::Reached) => Early::YieldReached,
    };
    arena.record(OhmicYield {
        good: found.good,
        samples: found.total,
        share: found.share(),
        low: found.interval.low,
        high: found.interval.high,
        stop: stop as i32,
    })
}

fn tally(arena: &mut Arena, at: usize, found: &Tally, bounds: &Bounds) -> OhmicTally {
    let worst = found.worst.as_ref().map_or(std::ptr::null(), |worst| {
        let worst = finding(arena, at, worst.sample, &worst.finding);
        arena.record(worst)
    });
    OhmicTally {
        condition: at + 1,
        points: found.count,
        missed: found.missed,
        measured: found.measured,
        mean: number(found.mean()),
        std_dev: number(found.deviation()),
        cpk: number(found.capability(bounds)),
        worst,
    }
}

/// What came out, and the values that a search has found.
pub(crate) fn verification(
    arena: &mut Arena,
    (from, specification): (&Verification, *const OhmicSpecificationData),
    report: &Report,
    optimum: Option<&Optimum>,
    json: &Json,
) -> OhmicVerificationData {
    let limits = from.requirements().iter().zip(&report.limits);
    let (limits, limit_count) = arena.records(limits, |arena, (asked, found)| {
        let (tallies, tally_count) =
            arena.records(&found.tallies, |arena, (at, one)| tally(arena, *at, one, &asked.bounds));
        let worst = found.worst().map_or(std::ptr::null(), |worst| {
            let worst = finding(arena, worst.condition, worst.sample, &worst.finding);
            arena.record(worst)
        });
        let asked = limit(arena, asked);
        OhmicLimitResult {
            limit: arena.record(asked),
            verdict: judged(found.verdict),
            yield_: share(arena, found.share.as_ref()),
            worst,
            tallies,
            tally_count,
        }
    });
    let (failures, failure_count) = arena.records(&report.failures, |arena, failure| {
        without(arena, failure.condition, failure.sample, &failure.reason)
    });
    let sampling = from.sampling().filter(|_| report.overall.is_some());
    OhmicVerificationData {
        specification,
        json: arena.text(&json.to_string()),
        verdict: judged(Some(report.verdict)),
        interrupted: i32::from(report.interrupted),
        points: report.points,
        failed_points: report.failed,
        yield_: share(arena, report.overall.as_ref()),
        looks: sampling.map_or(0, |sampling| sampling.looks().len()),
        limits,
        limit_count,
        failures,
        failure_count,
        optimum: optimum.map_or(std::ptr::null(), |found| self::optimum(arena, from, found)),
    }
}

fn optimum(arena: &mut Arena, from: &Verification, found: &Optimum) -> *const OhmicOptimum {
    let ending = match found.ending {
        Ending::Met => SearchEnd::Met,
        Ending::Settled => SearchEnd::Settled,
        Ending::Exhausted => SearchEnd::Exhausted,
        Ending::Limit => SearchEnd::Limit,
        Ending::Interrupted => SearchEnd::Interrupted,
    };
    let values = from.variables().iter().zip(&found.values);
    let (variables, variable_count) =
        arena.records(values, |arena, (known, value)| variable(arena, known, *value));
    let objective = from.objective();
    let (condition, value) = found.objective.unzip();
    arena.record(OhmicOptimum {
        passed: i32::from(found.is_good(from)),
        ending: ending as i32,
        tried: found.tried,
        simulations: found.simulations,
        variables,
        variable_count,
        objective: arena.maybe(objective.map(|goal| goal.measurement.as_str())),
        objective_unit: arena.maybe(objective.map(|goal| goal.unit.as_str())),
        is_largest: i32::from(objective.is_some_and(|goal| goal.is_largest)),
        objective_value: number(value),
        objective_condition: condition.map_or(0, |at| at + 1),
    })
}

/// Which part matters how much.
pub(crate) fn ranking(
    arena: &mut Arena,
    (from, specification): (&Verification, *const OhmicSpecificationData),
    found: &Ranking,
    json: &Json,
) -> OhmicRankingData {
    let part = |source: &ohmic_session::rank::Source, arena: &Arena| OhmicPart {
        name: arena.text(&source.name),
        value: source.nominal,
        tolerance: source.reach,
        std_dev: source.reach * source.deviation,
        origin: match source.origin {
            Origin::Netlist => Basis::Netlist,
            Origin::Specification => Basis::Specification,
            Origin::Assumed => Basis::Nowhere,
        } as i32,
    };
    let sources: Vec<_> = found.sources.iter().map(|source| part(source, arena)).collect();
    let sources: Vec<_> = sources.into_iter().map(|part| arena.record(part)).collect();
    let (measurements, measurement_count) = arena.records(&found.measurements, |arena, one| {
        let asked = one.requirement.map(|at| limit(arena, &from.requirements()[at]));
        let first = found.tighten_first(one);
        let first = found.sources.iter().zip(&sources).find_map(|(source, place)| {
            first.is_some_and(|first| first.name == source.name).then_some(*place)
        });
        let (conditions, condition_count) =
            arena.records(&one.places, |arena, place| effects(arena, one, place, &sources));
        OhmicRanked {
            measurement: arena.text(&one.measurement),
            unit: arena.text(&one.unit),
            limit: asked.map_or(std::ptr::null(), |asked| arena.record(asked)),
            tighten_first: first.unwrap_or(std::ptr::null()),
            conditions,
            condition_count,
        }
    });
    let (parts, part_count) = arena.pointers(sources);
    let (unchanged, unchanged_count) = arena.texts(&found.unchanged);
    OhmicRankingData {
        specification,
        json: arena.text(&json.to_string()),
        passed: i32::from(found.is_good()),
        interrupted: i32::from(found.interrupted),
        assumed: i32::from(found.is_assumed),
        simulations: found.simulations,
        parts,
        part_count,
        unchanged,
        unchanged_count,
        measurements,
        measurement_count,
    }
}

fn effects(
    arena: &mut Arena,
    one: &Ranked,
    place: &Effects,
    parts: &[*const OhmicPart],
) -> OhmicEffects {
    let nominal = finding(arena, place.condition, None, &place.nominal);
    let (effects, effect_count) =
        arena.records(&place.effects, |arena, found| effect(arena, found, parts));
    OhmicEffects {
        condition: nominal.condition,
        value: nominal.value,
        reason: nominal.reason,
        lowest: place.lowest,
        highest: place.highest,
        margin: number(one.requirement.map(|_| place.margin(&one.bounds))),
        std_dev: place.deviation,
        error: place.floor,
        incomplete: i32::from(place.is_incomplete),
        effects,
        effect_count,
    }
}

fn effect(arena: &Arena, found: &Effect, parts: &[*const OhmicPart]) -> OhmicEffect {
    let value = |change: &Result<f64, String>| number(change.as_ref().ok().copied());
    let reason =
        |change: &Result<f64, String>| arena.maybe(change.as_ref().err().map(String::as_str));
    let state = match found.state {
        State::Linear => Kind::Linear,
        State::Curved => Kind::NotLinear,
        State::Lost => Kind::Lost,
        State::None => Kind::None,
        State::Missing => Kind::NoValue,
    };
    OhmicEffect {
        part: parts[found.source],
        up: value(&found.up),
        up_reason: reason(&found.up),
        down: value(&found.down),
        down_reason: reason(&found.down),
        state: state as i32,
        counted: i32::from(found.counts),
        std_dev: found.deviation,
        share: found.share,
    }
}

/// What all faults do.
pub(crate) fn fault_report(
    arena: &mut Arena,
    (from, specification): (&Verification, *const OhmicSpecificationData),
    found: &FaultReport,
    json: &Json,
) -> OhmicFaultReportData {
    let nominal = fault(arena, from, None, &found.nominal);
    let is_unnoticed = |one: &FaultResult| found.unnoticed().any(|other| std::ptr::eq(one, other));
    let (faults, fault_count) = arena.records(&found.faults, |arena, one| {
        let made = fault(arena, from, Some(one), &one.consequence);
        OhmicFault { unnoticed: i32::from(is_unnoticed(one)), ..made }
    });
    let (left_out, left_out_count) = arena.texts(&found.left_out);
    let (without_drift, without_drift_count) = arena.texts(&found.without_drift);
    let rules = from.fault_rules();
    OhmicFaultReportData {
        specification,
        json: arena.text(&json.to_string()),
        passed: i32::from(found.is_good()),
        interrupted: i32::from(found.interrupted),
        has_ratings: i32::from(found.has_ratings),
        planned: found.planned,
        simulations: found.simulations,
        open_ohms: rules.open,
        short_ohms: rules.short,
        nominal: arena.record(nominal),
        faults,
        fault_count,
        left_out,
        left_out_count,
        without_drift,
        without_drift_count,
    }
}

fn fault(
    arena: &mut Arena,
    from: &Verification,
    fault: Option<&FaultResult>,
    found: &Consequence,
) -> OhmicFault {
    let (missed, missed_count) = arena.records(&found.missed, |arena, missed| {
        let asked = limit(arena, &from.requirements()[missed.requirement]);
        let finding = finding(arena, missed.condition, None, &missed.finding);
        OhmicMissedLimit { limit: arena.record(asked), finding: arena.record(finding) }
    });
    let (overloads, overload_count) =
        arena.records(&found.overloads, |arena, over| OhmicOverload {
            device: arena.text(&over.device),
            rating: arena.text(&over.rating),
            condition: over.condition + 1,
            usage: over.usage,
            allowed: over.allowed,
        });
    let (unknown, unknown_count) = arena
        .records(&found.unknown, |arena, (condition, why)| without(arena, *condition, None, why));
    let outcome = match found.outcome() {
        Outcome::Kept => Does::Kept,
        Outcome::Missed => Does::Missed,
        Outcome::Overloaded => Does::Overload,
        Outcome::Unknown => Does::NotKnown,
    };
    OhmicFault {
        part: arena.maybe(fault.map(|one| one.fault.part.as_str())),
        fault: arena.maybe(fault.map(|one| one.fault.describe()).as_deref()),
        outcome: outcome as i32,
        unnoticed: 0,
        beyond: found.size(),
        missed,
        missed_count,
        overloads,
        overload_count,
        unknown,
        unknown_count,
    }
}

/// The circuit of a layout.
pub(crate) fn extraction(arena: &mut Arena, from: &Extracted) -> OhmicExtractionData {
    let found = &from.found;
    let (nets, net_count) = arena.texts(&found.nets);
    let pins: Vec<_> = found.ports.iter().map(|&net| &found.nets[net]).collect();
    let (pins, pin_count) = arena.texts(&pins);
    let (devices, device_count) = arena.records(&found.devices, |arena, device| {
        let nets: Vec<_> = device.nets.iter().map(|&net| &found.nets[net]).collect();
        let (nets, net_count) = arena.texts(&nets);
        let (names, sizes): (Vec<_>, Vec<_>) = device.sizes.iter().cloned().unzip();
        let (size_names, size_count) = arena.texts(&names);
        OhmicExtractedDevice {
            model: arena.text(&device.model),
            nets,
            net_count,
            size_names,
            sizes: arena.numbers(sizes).0,
            size_count,
        }
    });
    let (not_checked, not_checked_count) = arena.texts(&found.not_checked());
    OhmicExtractionData {
        cell: arena.text(&found.cell),
        netlist: arena.text(&from.netlist),
        nets,
        net_count,
        pins,
        pin_count,
        devices,
        device_count,
        not_checked,
        not_checked_count,
    }
}

/// How a layout differs from its schematic.
pub(crate) fn comparison(
    arena: &mut Arena,
    from: &lvs::Compared,
    messages: &[Message],
    json: &Json,
) -> OhmicComparisonData {
    use ohmic_lvs::Verdict;
    let report = &from.report;
    let verdict = match report.verdict {
        Verdict::Match => Same::Match,
        Verdict::Mismatch => Same::Mismatch,
        Verdict::Undecided => Same::MatchUndecided,
    };
    let (classes, class_count) = arena.records(&report.classes, device_class);
    let (sizes, size_count) = arena.records(&report.sizes, |arena, found| {
        let number = |size: &Option<Size>| match size {
            Some(Size::Number(value)) => *value,
            _ => f64::NAN,
        };
        let text = |size: &Option<Size>| match size {
            Some(Size::Text(text)) => arena.text(text),
            _ => std::ptr::null(),
        };
        OhmicSizeDifference {
            devices: found.devices.each_ref().map(|device| arena.text(&device.name)),
            size: arena.text(&found.size),
            numbers: found.values.each_ref().map(number),
            texts: found.values.each_ref().map(text),
        }
    });
    let (pins, pin_count) = arena.records(&report.pins, |arena, found| OhmicPinDifference {
        pin: arena.text(&found.pin),
        nets: found.nets.each_ref().map(|net| arena.maybe(net.as_deref())),
    });
    let (shorts, short_count) = arena.records(&report.shorts, wrong_net);
    let (opens, open_count) = arena.records(&report.opens, wrong_net);
    let (wrong_pins, wrong_pin_count) =
        arena.records(&report.wrong_pins, |arena, found| OhmicWrongPin {
            devices: found.devices.each_ref().map(|device| arena.text(&device.name)),
            pin: arena.text(&found.pin.replace('`', "")),
            nets: found.nets.each_ref().map(|net| arena.text(net)),
        });
    let (layout, in_layout) = arena.records(report.lonely(Side::Layout), lonely);
    let (schematic, in_schematic) = arena.records(report.lonely(Side::Schematic), lonely);
    let (compared_once, compared_once_count) = arena.records(&from.once, |arena, cell| {
        OhmicRepeatedCell { name: arena.text(&cell.name), calls: cell.calls }
    });
    let (not_checked, not_checked_count) = arena.texts(&report.not_checked);
    let warnings = messages.iter().filter(|found| found.severity == Severity::Warning);
    let extraction = from.extracted.as_ref().map_or(std::ptr::null(), |found| {
        let found = self::extraction(arena, found);
        arena.record(found)
    });
    OhmicComparisonData {
        json: arena.text(&json.to_string()),
        verdict: verdict as i32,
        warning_count: warnings.count(),
        extraction,
        cells: report.cells.each_ref().map(|cell| arena.maybe(cell.as_deref())),
        nets: report.nets,
        named_nets: report.named,
        classes,
        class_count,
        sizes,
        size_count,
        pins,
        pin_count,
        shorts,
        short_count,
        opens,
        open_count,
        wrong_pins,
        wrong_pin_count,
        lonely_in_layout: layout,
        lonely_in_layout_count: in_layout,
        lonely_in_schematic: schematic,
        lonely_in_schematic_count: in_schematic,
        compared_once,
        compared_once_count,
        not_checked,
        not_checked_count,
    }
}

fn device_class(arena: &mut Arena, found: &ohmic_lvs::ClassReport) -> OhmicDeviceClass {
    let (compared, compared_count) = arena.texts(&found.sizes);
    let (not_compared, not_compared_count) = arena.texts(&found.ignored);
    OhmicDeviceClass {
        name: arena.text(&found.name),
        kind: arena.text(&lvs::kind(found.kind)),
        drawn: found.drawn,
        devices: found.devices,
        left_out: found.left_out,
        compared,
        compared_count,
        not_compared,
        not_compared_count,
        only_pins: i32::from(found.is_only_pins),
    }
}

fn wrong_net(arena: &mut Arena, found: &WrongNet) -> OhmicWrongNet {
    let (parts, part_count): Array<_> = arena.texts(&found.parts);
    OhmicWrongNet { net: arena.text(&found.net), parts, part_count }
}

fn lonely(arena: &mut Arena, found: &DeviceName) -> OhmicLonelyDevice {
    let (pins, nets): (Vec<_>, Vec<_>) = found.nets.iter().cloned().unzip();
    let pins: Vec<_> = pins.iter().map(|pin| pin.replace('`', "")).collect();
    let (pins, pin_count) = arena.texts(&pins);
    OhmicLonelyDevice {
        name: arena.text(&found.name),
        model: arena.text(&found.class),
        joined: found.count,
        pins,
        nets: arena.texts(&nets).0,
        pin_count,
    }
}
