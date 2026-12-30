//! What a cell does according to its functions, and which changes of its inputs there are.

use std::collections::VecDeque;

use crate::logic::{Function, State};

/// More would take too long: every combination of their values is simulated.
pub(super) const MAX_INPUTS: usize = 10;
/// The names of the stored bit and its inverse in functions, as most Liberty files have them.
pub(super) const STORED: [&str; 2] = ["IQ", "IQN"];

/// What the stored bit and its inverse are while both `clear` and `preset` are active.
pub(super) type Both = [bool; 2];

/// Clear and preset of a cell with storage.
#[derive(Clone, Debug, Default)]
pub(super) struct Forces {
    pub(super) clear: Option<Function>,
    pub(super) preset: Option<Function>,
    pub(super) both: Option<Both>,
}

/// How a cell keeps a bit.
#[derive(Clone, Debug)]
pub(super) enum Storage {
    /// It takes the value of `next` when `clock` becomes true.
    FlipFlop { clock: Function, next: Function, forces: Forces },
    /// It follows `data` while `enable` is true.
    Latch { enable: Function, data: Function, forces: Forces },
}

impl Storage {
    pub(super) const fn forces(&self) -> &Forces {
        match self {
            Self::FlipFlop { forces, .. } | Self::Latch { forces, .. } => forces,
        }
    }

    /// The function whose edge matters: the clock, or the enable of a latch.
    pub(super) const fn gate(&self) -> &Function {
        match self {
            Self::FlipFlop { clock, .. } => clock,
            Self::Latch { enable, .. } => enable,
        }
    }

    /// The function of the bit that is taken over.
    pub(super) const fn data(&self) -> &Function {
        match self {
            Self::FlipFlop { next, .. } => next,
            Self::Latch { data, .. } => data,
        }
    }

    fn functions(&self) -> impl Iterator<Item = &Function> {
        let forces = self.forces();
        [self.gate(), self.data()].into_iter().chain(&forces.clear).chain(&forces.preset)
    }
}

/// An output with its function.
#[derive(Clone, Debug)]
pub(super) struct Output {
    pub(super) name: String,
    pub(super) function: Function,
}

/// The logic of a cell.
#[derive(Clone, Debug)]
pub(super) struct Model {
    pub(super) inputs: Vec<String>,
    pub(super) outputs: Vec<Output>,
    pub(super) storage: Option<Storage>,
}

/// The values of the inputs, one bit for each, and the stored bit if it is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Situation {
    pub(super) inputs: u16,
    pub(super) stored: Option<bool>,
}

impl Situation {
    pub(super) const fn input(self, index: usize) -> bool {
        self.inputs >> index & 1 == 1
    }
}

/// One input changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Event {
    pub(super) before: Situation,
    pub(super) after: Situation,
    pub(super) input: usize,
}

impl Event {
    /// Whether the input rises.
    pub(super) const fn rises(self) -> bool {
        self.after.input(self.input)
    }
}

/// A situation to start in, and the events from there. Only those that are marked are measured.
#[derive(Clone, Debug)]
pub(super) struct Walk {
    pub(super) start: Situation,
    pub(super) events: Vec<(Event, bool)>,
}

impl Model {
    /// Takes the inputs from the functions: all names but those of the stored bit.
    pub(super) fn new(mut outputs: Vec<Output>, mut storage: Option<Storage>) -> Self {
        let mut inputs: Vec<String> = Vec::new();
        let mut spell = |name: &str| {
            if STORED.iter().any(|stored| stored.eq_ignore_ascii_case(name)) {
                return name.to_ascii_uppercase();
            }
            let known = inputs.iter().find(|own| own.eq_ignore_ascii_case(name));
            known.cloned().unwrap_or_else(|| {
                inputs.push(name.to_owned());
                name.to_owned()
            })
        };
        let mut collect = |function: &mut Function| {
            let names: Vec<String> = function.names().iter().map(|name| spell(name)).collect();
            let old = function.names().to_vec();
            function.rename(|name| {
                let at = old.iter().position(|own| own == name);
                at.map_or_else(|| name.to_owned(), |at| names[at].clone())
            });
        };
        for output in &mut outputs {
            collect(&mut output.function);
        }
        if let Some(
            Storage::FlipFlop { clock: gate, next: data, forces }
            | Storage::Latch { enable: gate, data, forces },
        ) = &mut storage
        {
            [gate, data].into_iter().for_each(&mut collect);
            forces.clear.iter_mut().chain(&mut forces.preset).for_each(&mut collect);
        }
        Self { inputs, outputs, storage }
    }

    /// Whether a function uses the stored bit where there is none.
    pub(super) fn lacks_storage(&self) -> bool {
        let functions = self.outputs.iter().map(|output| &output.function);
        let mut names = functions.flat_map(Function::names);
        self.storage.is_none() && names.any(|name| STORED.contains(&name.as_str()))
    }

    /// Whether the storage has functions of the bit that it stores where that makes no sense.
    pub(super) fn has_loop(&self) -> bool {
        self.storage.as_ref().is_some_and(|storage| {
            let is_latch = matches!(storage, Storage::Latch { .. });
            let mut functions = storage.functions().enumerate();
            // Only a flip-flop can depend on its bit, by its next one.
            let mut bad = |(at, function): (usize, &Function)| {
                (is_latch || at != 1)
                    && function.names().iter().any(|name| STORED.contains(&name.as_str()))
            };
            functions.any(&mut bad)
        })
    }

    fn value(&self, function: &Function, inputs: u16, stored: [Option<bool>; 2]) -> Option<bool> {
        let of = |unknown: bool| {
            function.value(|name| match STORED.iter().position(|own| *own == name) {
                Some(which) => stored[which].unwrap_or(unknown != (which == 1)),
                None => {
                    let at = self.inputs.iter().position(|own| own == name);
                    at.is_some_and(|at| inputs >> at & 1 == 1)
                }
            })
        };
        let value = of(false);
        (value == of(true)).then_some(value)
    }

    /// A function that only depends on inputs.
    fn holds(&self, function: &Function, inputs: u16) -> bool {
        self.value(function, inputs, [Some(false); 2]) == Some(true)
    }

    /// Whether clear and preset are active.
    pub(super) fn forced(&self, inputs: u16) -> [bool; 2] {
        let forces = self.storage.as_ref().map(Storage::forces);
        let active = |function: Option<&Function>| {
            function.is_some_and(|function| self.holds(function, inputs))
        };
        [
            active(forces.and_then(|forces| forces.clear.as_ref())),
            active(forces.and_then(|forces| forces.preset.as_ref())),
        ]
    }

    /// Whether the clock or the enable is true.
    pub(super) fn is_open(&self, inputs: u16) -> bool {
        self.storage.as_ref().is_some_and(|storage| self.holds(storage.gate(), inputs))
    }

    /// The stored bit and its inverse as the outputs see them.
    fn stored(&self, situation: Situation) -> [Option<bool>; 2] {
        match self.forced(situation.inputs) {
            [true, true] => {
                let both = self.storage.as_ref().and_then(|storage| storage.forces().both);
                both.map_or([None; 2], |both| both.map(Some))
            }
            _ => [situation.stored, situation.stored.map(|bit| !bit)],
        }
    }

    /// The level of each output, if it is known.
    pub(super) fn levels(&self, situation: Situation) -> Vec<Option<bool>> {
        let stored = self.stored(situation);
        let outputs = self.outputs.iter();
        outputs.map(|output| self.value(&output.function, situation.inputs, stored)).collect()
    }

    /// The bit that would be stored next with these inputs.
    pub(super) fn data(&self, inputs: u16, stored: Option<bool>) -> Option<bool> {
        let storage = self.storage.as_ref()?;
        self.value(storage.data(), inputs, [stored, stored.map(|bit| !bit)])
    }

    /// The situation with these inputs if nothing is known of what was before.
    fn fresh(&self, inputs: u16) -> Situation {
        let stored = match self.forced(inputs) {
            [true, false] => Some(false),
            [false, true] => Some(true),
            // The bit has no meaning, so that one value stands for both.
            [true, true] => Some(false),
            _ if matches!(self.storage, Some(Storage::Latch { .. })) && self.is_open(inputs) => {
                self.data(inputs, None)
            }
            _ => None,
        };
        Situation { inputs, stored }
    }

    /// One input changes.
    pub(super) fn event(&self, before: Situation, input: usize) -> Event {
        let inputs = before.inputs ^ 1 << input;
        let mut after = self.fresh(inputs);
        if self.forced(inputs) == [false; 2] {
            let is_flip_flop = matches!(self.storage, Some(Storage::FlipFlop { .. }));
            let has_edge = self.is_open(inputs) && !self.is_open(before.inputs);
            if is_flip_flop && has_edge {
                after.stored = self.data(inputs, before.stored);
            } else if is_flip_flop || !self.is_open(inputs) {
                // Nobody knows which one wins if clear and preset end together.
                let is_known = self.forced(before.inputs) != [true; 2];
                after.stored = before.stored.filter(|_| is_known);
            }
        }
        Event { before, after, input }
    }

    /// Every situation in which nothing is unknown.
    pub(super) fn situations(&self) -> Vec<Situation> {
        let stored: &[Option<bool>] =
            if self.storage.is_some() { &[Some(false), Some(true)] } else { &[None] };
        let all = (0..1_u16 << self.inputs.len()).flat_map(|inputs| {
            stored.iter().map(move |stored| Situation { inputs, stored: *stored })
        });
        all.filter(|situation| {
            let fresh = self.fresh(situation.inputs);
            (fresh.stored.is_none() || fresh.stored == situation.stored)
                && self.levels(*situation).iter().all(Option::is_some)
        })
        .collect()
    }

    /// Every event between known situations.
    pub(super) fn events(&self) -> Vec<Event> {
        let situations = self.situations();
        let mut events = Vec::new();
        for before in &situations {
            for input in 0..self.inputs.len() {
                let event = self.event(*before, input);
                if situations.contains(&event.after) {
                    events.push(event);
                }
            }
        }
        events
    }

    /// Whether each output changes.
    pub(super) fn changes(&self, event: Event) -> Vec<bool> {
        let levels = self.levels(event.before).into_iter().zip(self.levels(event.after));
        levels.map(|(before, after)| before != after).collect()
    }

    /// `A & !B` for all inputs but one. With storage, the bit follows if it is asked for.
    pub(super) fn state(
        &self,
        situation: Situation,
        without: Option<usize>,
        outputs: bool,
    ) -> String {
        let inputs = self.inputs.iter().enumerate().filter(|(at, _)| Some(*at) != without);
        let mut state: Vec<(&str, bool)> =
            inputs.map(|(at, name)| (name.as_str(), situation.input(at))).collect();
        if outputs && self.storage.is_some() {
            let levels = self.outputs.iter().zip(self.levels(situation));
            state.extend(levels.filter_map(|(output, level)| Some((output.name.as_str(), level?))));
        }
        State(&state).to_string()
    }

    /// The ways to measure these events. Without storage every pair, there and back, has its own
    /// start. With storage one walk has them all.
    pub(super) fn walks(&self, events: &[Event]) -> Vec<Walk> {
        if self.storage.is_some() {
            return self.walk(events, &[]).into_iter().collect();
        }
        let mut walks: Vec<Walk> = Vec::new();
        for event in events {
            let is_back = |walk: &&mut Walk| {
                walk.start == event.after && walk.events[0].0.input == event.input
            };
            match walks.iter_mut().find(is_back) {
                Some(walk) => walk.events.push((*event, true)),
                None => walks.push(Walk { start: event.before, events: vec![(*event, true)] }),
            }
        }
        walks
    }

    /// A walk through all these events, and to all these situations. `None` if there is nothing to
    /// do, or something cannot be reached.
    pub(super) fn walk(&self, events: &[Event], places: &[Situation]) -> Option<Walk> {
        let mut events = events.to_vec();
        let mut places = places.to_vec();
        if events.is_empty() && places.is_empty() {
            return None;
        }
        // Where the stored bit is known from the beginning, or else at rest.
        let all = 0..1_u16 << self.inputs.len();
        let known = |inputs: &u16| self.fresh(*inputs).stored.is_some();
        let at_rest = |inputs: &u16| !self.is_open(*inputs);
        let start = all.clone().find(known).or_else(|| all.clone().find(at_rest)).unwrap_or(0);
        let start = self.fresh(start);
        let mut walk = Walk { start, events: Vec::new() };
        let mut here = start;
        loop {
            places.retain(|place| *place != here);
            let Some(path) = self.path(here, &events, &places) else {
                return (events.is_empty() && places.is_empty()).then_some(walk);
            };
            for event in path {
                let wanted = events.iter().position(|own| *own == event);
                walk.events.push((event, wanted.is_some()));
                if let Some(at) = wanted {
                    events.swap_remove(at);
                }
                here = event.after;
                places.retain(|place| *place != here);
            }
        }
    }

    /// The shortest way that ends with one of the events or places.
    fn path(&self, here: Situation, events: &[Event], places: &[Situation]) -> Option<Vec<Event>> {
        let mut seen = vec![here];
        let mut ways: VecDeque<(Situation, Vec<Event>)> = VecDeque::from([(here, Vec::new())]);
        while let Some((place, way)) = ways.pop_front() {
            for input in 0..self.inputs.len() {
                let event = self.event(place, input);
                let mut longer = way.clone();
                longer.push(event);
                let ends = events.contains(&event) || places.contains(&event.after);
                if ends {
                    return Some(longer);
                }
                if !seen.contains(&event.after) {
                    seen.push(event.after);
                    ways.push_back((event.after, longer));
                }
            }
        }
        None
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn function(text: &str) -> Function {
        Function::parse(text).unwrap()
    }

    fn outputs(functions: &[(&str, &str)]) -> Vec<Output> {
        let output = |(name, text): &(&str, &str)| Output {
            name: (*name).to_owned(),
            function: function(text),
        };
        functions.iter().map(output).collect()
    }

    pub(in super::super) fn flip_flop() -> Model {
        let clear = Some(function("!R"));
        let forces = Forces { clear, ..Forces::default() };
        let storage = Storage::FlipFlop { clock: function("CK"), next: function("D"), forces };
        Model::new(outputs(&[("Q", "IQ"), ("QN", "IQN")]), Some(storage))
    }

    #[test]
    fn a_gate_has_an_event_for_each_sensitive_state() {
        let nand = Model::new(outputs(&[("Y", "!(A & b)")]), None);
        assert_eq!(nand.inputs, ["A", "b"]);
        let events = nand.events();
        assert_eq!(events.len(), 8);
        let active: Vec<Event> =
            events.into_iter().filter(|event| nand.changes(*event)[0]).collect();
        let states: Vec<String> =
            active.iter().map(|e| nand.state(e.before, Some(e.input), true)).collect();
        assert_eq!(states, ["A", "b", "b", "A"]);
        let walks = nand.walks(&active);
        assert_eq!(walks.len(), 2);
        assert!(walks.iter().all(|walk| walk.events.len() == 2));
    }

    #[test]
    fn one_spelling_counts() {
        let xor = Model::new(outputs(&[("Y", "A & !b | !a & B")]), None);
        assert_eq!(xor.inputs, ["A", "b"]);
        let level = |inputs| xor.levels(Situation { inputs, stored: None })[0];
        assert_eq!([0, 1, 2, 3].map(level), [false, true, true, false].map(Some));
    }

    #[test]
    fn a_flip_flop_takes_its_bit_at_the_edge() {
        let cell = flip_flop();
        assert_eq!(cell.inputs, ["CK", "D", "R"]);
        // The eight combinations of the inputs, of which four have two stored bits.
        assert_eq!(cell.situations().len(), 12);
        let low = Situation { inputs: 0b110, stored: Some(false) };
        assert_eq!(cell.event(low, 0).after.stored, Some(true));
        // Neither the data nor the falling clock does anything.
        assert_eq!(cell.event(low, 1).after.stored, Some(false));
        let high = Situation { inputs: 0b111, stored: Some(true) };
        assert_eq!(cell.event(high, 0).after.stored, Some(true));
        assert_eq!(cell.event(high, 2).after.stored, Some(false));
        assert_eq!(cell.levels(high), [Some(true), Some(false)]);
    }

    #[test]
    fn a_walk_has_every_event_once() {
        let cell = flip_flop();
        let events = cell.events();
        let walk = cell.walk(&events, &cell.situations()).unwrap();
        let wanted = walk.events.iter().filter(|(_, is_wanted)| *is_wanted);
        assert_eq!(wanted.count(), events.len());
        assert!(walk.start.stored.is_some());
        let mut here = walk.start;
        for (event, _) in &walk.events {
            assert_eq!(event.before, here);
            here = event.after;
        }
    }

    #[test]
    fn a_walk_defines_the_bit_first() {
        let forces = Forces::default();
        let storage = Storage::FlipFlop { clock: function("!CK"), next: function("D"), forces };
        let cell = Model::new(outputs(&[("Q", "IQ")]), Some(storage));
        let walk = cell.walk(&cell.events(), &[]).unwrap();
        assert_eq!(walk.start.stored, None);
        let first = walk.events.iter().find(|(_, is_wanted)| *is_wanted).unwrap();
        assert!(first.0.before.stored.is_some());
    }

    #[test]
    fn a_latch_is_open_while_it_is_enabled() {
        let forces = Forces::default();
        let storage = Storage::Latch { enable: function("G"), data: function("D"), forces };
        let cell = Model::new(outputs(&[("Q", "IQ")]), Some(storage));
        // Open: the bit is that of the data. Closed: two for each of the data.
        assert_eq!(cell.situations().len(), 6);
        let open = Situation { inputs: 0b01, stored: Some(false) };
        assert_eq!(cell.event(open, 1).after.stored, Some(true));
        let closed = Situation { inputs: 0b00, stored: Some(false) };
        assert_eq!(cell.event(closed, 1).after.stored, Some(false));
    }

    #[test]
    fn clear_and_preset_can_both_be_active() {
        let (clear, preset) = (Some(function("R")), Some(function("S")));
        for (both, count) in [(Some([false, true]), 20), (None, 16)] {
            let forces = Forces { clear: clear.clone(), preset: preset.clone(), both };
            let (clock, next) = (function("CK"), function("D"));
            let storage = Storage::FlipFlop { clock, next, forces };
            let cell = Model::new(outputs(&[("Q", "IQ"), ("QN", "IQN")]), Some(storage));
            assert_eq!(cell.situations().len(), count);
            let events = cell.events();
            let walk = cell.walk(&events, &cell.situations()).unwrap();
            assert_eq!(
                walk.events.iter().filter(|(_, is_wanted)| *is_wanted).count(),
                events.len()
            );
        }
    }

    #[test]
    fn an_enable_can_hold_the_bit_of_a_flip_flop() {
        let next = function("(E & D) | (!E & IQ)");
        let storage = Storage::FlipFlop { clock: function("CK"), next, forces: Forces::default() };
        let cell = Model::new(outputs(&[("Q", "IQ")]), Some(storage));
        assert!(!cell.has_loop());
        assert_eq!(cell.inputs, ["CK", "E", "D"]);
        let held = Situation { inputs: 0b100, stored: Some(false) };
        assert_eq!(cell.event(held, 0).after.stored, Some(false));
    }
}
