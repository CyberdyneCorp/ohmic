//! What the standard demands of a file as a whole.

use std::collections::HashSet;

use super::report::Report;
use crate::file::{COLUMNS, Component, File, Model, Role, Sides, Table, Waveform};
use crate::{DOUBTFUL, INCOMPLETE, Joint, Pair};

/// A total current may fall by this part of its largest value, which rounded numbers in a file
/// can cause.
const FLAT: f64 = 1e-3;

/// A delay between two pins in seconds, and a difference in volts, above which somebody has
/// forgotten the unit.
const LONG: f64 = 1e-6;
const HIGH: f64 = 10.0;

/// Reports what is missing or looks wrong.
pub(super) fn check(file: &File, report: &mut Report) {
    let models: HashSet<&str> = file.models.iter().map(|model| model.name.as_str()).collect();
    let selectors: HashSet<&str> = file.selectors.iter().map(|one| one.name.as_str()).collect();
    for selector in &file.selectors {
        if selector.choices.is_empty() {
            let message = format!("the selector `{}` has no models", selector.name);
            report.error_at(INCOMPLETE, message, selector.place);
        }
        for (model, _) in
            selector.choices.iter().filter(|(name, _)| !models.contains(name.as_str()))
        {
            let message = format!(
                "the selector `{}` names the model `{model}`, which is not in this file",
                selector.name
            );
            report.error_at(INCOMPLETE, message, selector.place);
        }
    }
    for part in &file.components {
        component(part, |name| models.contains(name) || selectors.contains(name), report);
        pairs(file, part, report);
        joints(file, part, report);
    }
    file.models.iter().for_each(|part| model(part, report));
}

fn component(component: &Component, is_known: impl Fn(&str) -> bool, report: &mut Report) {
    if component.pins.is_empty() {
        let message = format!("the component `{}` has no pins", component.name);
        report.error_at(INCOMPLETE, message, component.place);
    }
    let parts = component.package.iter().zip(["`R_pkg`", "`L_pkg`", "`C_pkg`"]);
    let without: Vec<&str> =
        parts.filter(|(part, _)| part.is_none()).map(|(_, name)| name).collect();
    if !without.is_empty() {
        let message = format!(
            "the `[Package]` of the component `{}` lacks {}; pins without a value of their own \
             have zero",
            component.name,
            without.join(", ")
        );
        report.warn_at(DOUBTFUL, message, component.title);
    }
    let mut names = HashSet::new();
    for pin in &component.pins {
        if !names.insert(pin.name.as_str()) {
            let message = format!("there is already a pin `{}`; the first one is used", pin.name);
            report.error_at(INCOMPLETE, message, pin.place);
        }
        if !pin.is_reserved() && !is_known(&pin.model) {
            let message = format!("the file has no model or selector `{}`", pin.model);
            report.error_at(INCOMPLETE, message, pin.place);
        }
    }
}

/// Whether the pins of a line exist and are not the same one. Otherwise an error tells it.
fn has_pins(
    component: &Component,
    pins: &[String; 2],
    at: ohmic_base::Span,
    report: &mut Report,
) -> bool {
    let missing = pins.iter().find(|pin| component.pin(pin).is_none());
    let message = match missing {
        Some(pin) => format!("the component `{}` has no pin `{pin}`", component.name),
        None if pins[0] == pins[1] => format!("the pin `{}` stands here twice", pins[0]),
        None => return true,
    };
    report.error_at(INCOMPLETE, message, at);
    false
}

/// The lines of `[Diff Pin]`.
fn pairs(file: &File, component: &Component, report: &mut Report) {
    let mut seen = HashSet::new();
    for pair in &component.pairs {
        for pin in &pair.pins {
            if !seen.insert(pin.as_str()) && pair.pins[0] != pair.pins[1] {
                let message = format!("the pin `{pin}` is in another pair already");
                report.error_at(INCOMPLETE, message, pair.place);
            }
        }
        if pair.threshold > HIGH || pair.delays.iter().any(|delay| delay.abs() > LONG) {
            let message =
                "a pair with more than 10 V or 1 us; is a unit such as `mV` or `ns` missing?";
            report.warn_at(DOUBTFUL, message, pair.place);
        }
        if has_pins(component, &pair.pins, pair.place, report)
            && let Some(message) = misfit(file, component, pair)
        {
            report.error_at(INCOMPLETE, message, pair.place);
        }
    }
}

/// Why the models of two pins cannot be a pair. Behind a selector its first model counts.
fn misfit(file: &File, component: &Component, pair: &Pair) -> Option<String> {
    let pins = [component.pin(&pair.pins[0])?, component.pin(&pair.pins[1])?];
    if pins.iter().any(|pin| pin.model.eq_ignore_ascii_case("CIRCUITCALL")) {
        return None;
    }
    if let Some(pin) = pins.iter().find(|pin| pin.is_reserved()) {
        return Some(format!("the pin `{}` of this pair is `{}`", pin.name, pin.model));
    }
    let [first, second] =
        [file.default_model(&pins[0].model)?, file.default_model(&pins[1].model)?];
    let names = format!("the models `{}` and `{}` cannot be a pair", first.name, second.name);
    if let Some(reason) = first.kind.misfit(second.kind) {
        return Some(format!("{names}: {reason}"));
    }
    let is_one = pins[0].model == pins[1].model;
    (first.kind.is_differential && !is_one)
        .then(|| format!("{names}: both pins of the type `{}` need the same one", first.kind.name))
}

/// The lines of `[Series Pin Mapping]`.
fn joints(file: &File, component: &Component, report: &mut Report) {
    for joint in &component.joints {
        if has_pins(component, &joint.pins, joint.place, report)
            && let Some(message) = no_joint(file, joint)
        {
            report.error_at(INCOMPLETE, message, joint.place);
        }
    }
}

/// Why a model cannot lie between two pins.
fn no_joint(file: &File, joint: &Joint) -> Option<String> {
    let name = &joint.model;
    let Some(model) = file.default_model(name) else {
        return Some(format!("the file has no model or selector `{name}`"));
    };
    let kind = model.kind;
    (kind.role != Role::Series && !kind.name.is_empty())
        .then(|| format!("the model `{name}` has the type `{}`, not `Series`", kind.name))
}

fn model(model: &Model, report: &mut Report) {
    let mut missing = |what: &str| {
        let message = format!("the model `{}` has no {what}", model.name);
        report.error_at(INCOMPLETE, message, model.title);
    };
    if model.kind.name.is_empty() {
        return missing("`Model_type`");
    }
    if model.kind.role == Role::Series {
        if model.resistance.is_some_and(|ohms| COLUMNS.iter().any(|column| ohms.at(*column) <= 0.0))
        {
            missing("`[R Series]` above zero");
        }
        return;
    }
    // Models in another language have no tables here, and need no capacitance.
    let is_external =
        model.left_out.iter().any(|one| one.keyword.to_lowercase().starts_with("external m"));
    if model.kind.is_differential && !is_external {
        missing("`[External Model]`, which its type demands");
        return;
    }
    let has_capacitance =
        model.capacitance.is_some() || model.capacitances.iter().any(Option::is_some);
    if !has_capacitance && !is_external {
        missing("`C_comp`");
    }
    let is_without_rail = |table: usize| {
        model.tables[table].is_some() && model.reference(table, COLUMNS[0]).is_none()
    };
    if (0..4).any(is_without_rail) {
        missing("`[Voltage Range]`");
    }
    if model.kind.drives() && !is_external {
        let has_edges = !model.rising.is_empty() && !model.falling.is_empty();
        match &model.ramp {
            None if !has_edges => missing("`[Ramp]`"),
            Some(ramp) if !has_edges && (ramp.rise.is_none() || ramp.fall.is_none()) => {
                missing("complete `[Ramp]`: it needs `dV/dt_r` and `dV/dt_f`");
            }
            _ => {}
        }
        if model.kind.sides != Sides::Up && model.tables[Model::PULLDOWN].is_none() {
            missing("`[Pulldown]`");
        }
        if model.kind.sides != Sides::Down && model.tables[Model::PULLUP].is_none() {
            missing("`[Pullup]`");
        }
    }
    thresholds(model, report);
    open_side(model, report);
    signs(model, report);
    totals(model, report);
    model.rising.iter().chain(&model.falling).for_each(|one| fixture(one, report));
}

fn warn(model: &Model, message: &str, report: &mut Report) {
    report.warn_at(DOUBTFUL, format!("the model `{}` {message}", model.name), model.title);
}

fn thresholds(model: &Model, report: &mut Report) {
    if !model.kind.listens() {
        return;
    }
    match model.thresholds {
        [Some(low), Some(high)] => {
            if COLUMNS.iter().any(|column| low.at(*column) > high.at(*column)) {
                warn(model, "has a `Vinl` above its `Vinh`", report);
            }
        }
        _ => {
            let message =
                "does not give both `Vinl` and `Vinh`; 0.8 V and 2.0 V stand for a missing one";
            warn(model, message, report);
        }
    }
}

/// An open drain has no current in the half that it does not have.
fn open_side(model: &Model, report: &mut Report) {
    let open = match model.kind.sides {
        Sides::Both => return,
        Sides::Down => Model::PULLUP,
        Sides::Up => Model::PULLDOWN,
    };
    let has_current =
        |table: &Table| table.rows.iter().any(|(_, row)| row[0].is_some_and(|i| i != 0.0));
    if model.kind.drives() && model.tables[open].as_ref().is_some_and(has_current) {
        let message = "is open on one side, but has currents for it; they are left out";
        warn(model, message, report);
    }
}

/// The current of a table at a voltage, on straight lines between its points and constant
/// beyond them.
fn current(points: &[(f64, f64)], at: f64) -> f64 {
    let next = points.partition_point(|(x, _)| *x < at);
    match (next.checked_sub(1).and_then(|before| points.get(before)), points.get(next)) {
        (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (at - a.0) / (b.0 - a.0),
        (Some(end), None) | (None, Some(end)) => end.1,
        (None, None) => 0.0,
    }
}

/// Tables over the voltage from the pin to the supply have their zero there. Tables that were
/// written over the voltage of the pin, a common mistake, have it at ground.
fn signs(model: &Model, report: &mut Report) {
    let Some(supply) = model.supply.map(|supply| supply.typical).filter(|supply| *supply > 0.0)
    else {
        return;
    };
    if !model.kind.drives() || model.kind.is_ecl {
        return;
    }
    for (table, name, sign) in
        [(Model::PULLUP, "[Pullup]", -1.0), (Model::PULLDOWN, "[Pulldown]", 1.0)]
    {
        let Some(points) = model.tables[table].as_ref().map(|table| table.points(COLUMNS[0]))
        else {
            continue;
        };
        let [near, far] = [0.0, supply].map(|at| sign * current(&points, at));
        // Sparse tables are not zero at 0 V, either.
        if near.abs() > 2.0 * far.abs() {
            let message = format!(
                "has a `{name}` with more current at 0 V than at {supply} V; its voltage has to count from the {}",
                if table == Model::PULLUP {
                    "supply down to the pin"
                } else {
                    "ground up to the pin"
                }
            );
            warn(model, &message, report);
        } else if far < 0.0 {
            let message =
                format!("has a `{name}` with the wrong sign; currents into the pin are positive");
            warn(model, &message, report);
        }
    }
}

/// The current of the clamps and of one half together must not fall while the voltage grows.
fn totals(model: &Model, report: &mut Report) {
    let halves = [(Model::PULLUP, "[Pullup]"), (Model::PULLDOWN, "[Pulldown]")];
    let used = halves.into_iter().filter(|(table, _)| {
        model.kind.drives()
            && model.tables[*table].is_some()
            && !(model.kind.sides == Sides::Down && *table == Model::PULLUP)
            && !(model.kind.sides == Sides::Up && *table == Model::PULLDOWN)
    });
    for (half, name) in used {
        let names = ["typical", "minimum", "maximum"];
        let falling = COLUMNS.into_iter().zip(names).find(|(column, _)| {
            let is_given = model.tables[half].as_ref().is_some_and(|table| table.has(*column));
            is_given && falls(model, half, *column)
        });
        if let Some((_, column)) = falling {
            let message = format!(
                "has a total current of `{name}` and the clamps that falls while the voltage \
                 rises, in the {column} column"
            );
            warn(model, &message, report);
        }
    }
}

/// Whether the total current with this half falls somewhere.
fn falls(model: &Model, half: usize, column: crate::Column) -> bool {
    let mut parts = Vec::new();
    for table in [half, Model::POWER_CLAMP, Model::GROUND_CLAMP] {
        let Some(points) = model.tables[table].as_ref().map(|table| table.points(column)) else {
            continue;
        };
        let Some(rail) = model.reference(table, column) else { return false };
        // Over the voltage of the pin.
        parts.push(if model.is_over_supply(table) {
            points.into_iter().rev().map(|(v, i)| (rail - v, i)).collect::<Vec<_>>()
        } else {
            points.into_iter().map(|(v, i)| (rail + v, i)).collect()
        });
    }
    let mut voltages: Vec<f64> = parts.iter().flatten().map(|(v, _)| *v).collect();
    voltages.sort_by(f64::total_cmp);
    voltages.dedup();
    // Two or three tables have a common range, beyond which one of them says nothing.
    let from =
        parts.iter().filter_map(|part| Some(part.first()?.0)).fold(f64::NEG_INFINITY, f64::max);
    let to = parts.iter().filter_map(|part| Some(part.last()?.0)).fold(f64::INFINITY, f64::min);
    voltages.retain(|v| from <= *v && *v <= to);
    let total = |v: f64| parts.iter().map(|part| current(part, v)).sum::<f64>();
    let currents: Vec<f64> = voltages.iter().map(|v| total(*v)).collect();
    let largest = currents.iter().fold(0.0, |most: f64, i| most.max(i.abs()));
    currents.windows(2).any(|pair| pair[1] < pair[0] - FLAT * largest)
}

/// Loads that a buffer cannot be calculated from.
fn fixture(waveform: &Waveform, report: &mut Report) {
    if waveform.resistance <= 0.0 {
        let message = "a waveform needs `R_fixture` above zero";
        report.error_at(INCOMPLETE, message, waveform.place);
    } else if waveform.is_left_out() {
        let message = "this waveform is not used, because its load has an inductance or a package";
        report.warn_at(crate::LEFT_OUT, message, waveform.place);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn currents_lie_on_straight_lines() {
        let points = [(0.0, 0.0), (2.0, 4.0)];
        assert_eq!(
            [-1.0, 0.0, 0.5, 2.0, 3.0].map(|v| current(&points, v)),
            [0.0, 0.0, 1.0, 4.0, 4.0]
        );
    }
}
