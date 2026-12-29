//! Warnings about values that have no effect or are replaced.

use std::collections::{HashMap, HashSet};

use ohmic_device::{BuildWarning, ElementSpec, ModelCard, ParamSet, ParamValue};
use ohmic_models::kit::{Reader, note_unread};

/// Parameters that only count with some switch, and that switch in words.
pub(crate) type Group = (&'static [&'static str], &'static str);

/// What a user is told about the values of a card or an element: the name of a
/// parameter, and a sentence.
#[derive(Clone, Debug, Default)]
pub(crate) struct Remarks(Vec<(String, String)>);

/// Whether `given` is the parameter `name`, or says how that depends on the size.
fn belongs(given: &str, name: &str) -> bool {
    given == name || given.strip_prefix(['l', 'w', 'p']) == Some(name)
}

/// Those of `names` that `params` give for any size, but for zeros.
fn given<'a>(params: &'a ParamSet, names: &[&str]) -> Vec<&'a str> {
    params
        .iter()
        .filter(|(_, value)| **value != ParamValue::Number(0.0))
        .map(|(given, _)| given)
        .filter(|given| names.iter().any(|name| belongs(given, name)))
        .collect()
}

/// Whether `params` give one of `names` for any size, but for zeros.
pub(crate) fn gives_any(params: &ParamSet, names: &[&str]) -> bool {
    !given(params, names).is_empty()
}

impl Remarks {
    pub(crate) fn add(&mut self, name: &str, message: String) {
        self.0.push((name.to_owned(), message));
    }

    /// Tells in one sentence which parameters of a group have no effect, and why.
    pub(crate) fn idle(&mut self, params: &ParamSet, (names, why): Group) {
        let given = given(params, names);
        let Some(first) = given.first() else { return };
        let has = if given.len() == 1 { "has" } else { "have" };
        self.add(first, format!("`{}` {has} no effect: {why}", given.join("`, `")));
    }

    /// Moves `value` between `least` and `most`, as the original does.
    pub(crate) fn confine(&mut self, name: &str, value: &mut f64, [least, most]: [f64; 2]) {
        let taken = value.clamp(least, most);
        if taken != *value {
            let message = format!("`{name}` = {value} is out of range, so it is set to {taken}");
            self.add(name, message);
            *value = taken;
        }
    }

    /// Turns the remarks into warnings about the card `model`, or about the element
    /// itself.
    fn warn(&self, instance: &str, model: Option<&str>, warnings: &mut Vec<BuildWarning>) {
        warnings.extend(self.0.iter().map(|(parameter, message)| BuildWarning {
            instance: instance.to_owned(),
            model: model.map(str::to_owned),
            parameter: parameter.clone(),
            message: message.clone(),
        }));
    }
}

/// Adds the warnings about one card: parameters that the model does not have, and
/// the remarks. `reader` has read the whole card.
pub(crate) fn note_card(
    spec: &ElementSpec,
    card: &ModelCard,
    reader: &Reader<'_>,
    remarks: &Remarks,
    warnings: &mut Vec<BuildWarning>,
) {
    note_unread(spec, card, reader, warnings);
    let mut unknown = Remarks::default();
    for name in reader.leftover() {
        unknown.add(name, format!("`{name}` has no effect: the model has no such parameter"));
    }
    for remarks in [&unknown, remarks] {
        remarks.warn(&spec.name, Some(&card.name), warnings);
    }
}

/// Parameters of an element that have no effect without its resistances of the gate and
/// of the `substrate`, or without `codfm`.
pub(crate) fn idle_on_element(
    has_gate: bool,
    has_substrate: bool,
    varies: bool,
    substrate: &'static [&'static str],
) -> Vec<Group> {
    let groups: [(bool, Group); 3] = [
        (has_gate, (&["ngcon", "xgw", "xgl"], "only with `corg` = 1 and `rshg` above zero")),
        (has_substrate, (substrate, "only with `corbnet` = 1")),
        (varies, (&["nsubcdfm", "mphdfm"], "only with `codfm` = 1")),
    ];
    groups.into_iter().filter(|(counts, _)| !counts).map(|(_, group)| group).collect()
}

/// The first element with a card, and which switches any of its elements has on.
struct Used<const N: usize> {
    instance: String,
    model: String,
    params: ParamSet,
    on: [bool; N],
}

/// What the elements make of their cards. Some switches are on the card and on the
/// element, so that only all elements together tell what has no effect.
pub(crate) struct Elements<const N: usize> {
    cards: Vec<Used<N>>,
    places: HashMap<*const (), usize>,
    /// Groups that the elements of a card were told of.
    told: HashSet<(usize, &'static str)>,
}

impl<const N: usize> Default for Elements<N> {
    fn default() -> Self {
        Self { cards: Vec::new(), places: HashMap::new(), told: HashSet::new() }
    }
}

impl<const N: usize> Elements<N> {
    /// Takes note of an element with the parsed card at `parsed`, whose switches are
    /// `on`, and warns about its own parameters in `idle`, once for each card.
    pub(crate) fn add<T>(
        &mut self,
        spec: &ElementSpec,
        card: &ModelCard,
        parsed: &T,
        on: [bool; N],
        idle: &[Group],
        warnings: &mut Vec<BuildWarning>,
    ) {
        let place = *self.places.entry(std::ptr::from_ref(parsed).cast()).or_insert_with(|| {
            self.cards.push(Used {
                instance: spec.name.clone(),
                model: card.name.clone(),
                params: card.params.clone(),
                on: [false; N],
            });
            self.cards.len() - 1
        });
        for (any, on) in self.cards[place].on.iter_mut().zip(on) {
            *any |= on;
        }
        for group in idle {
            if gives_any(&spec.params, group.0) && self.told.insert((place, group.1)) {
                let mut remarks = Remarks::default();
                remarks.idle(&spec.params, *group);
                remarks.warn(&spec.name, None, warnings);
            }
        }
    }

    /// Warns about parameters of the cards in `groups` whose switch no element has on.
    pub(crate) fn finish(&self, groups: [Group; N], warnings: &mut Vec<BuildWarning>) {
        for card in &self.cards {
            let mut remarks = Remarks::default();
            for (group, _) in groups.into_iter().zip(card.on).filter(|(_, on)| !on) {
                remarks.idle(&card.params, group);
            }
            remarks.warn(&card.instance, Some(&card.model), warnings);
        }
    }
}
