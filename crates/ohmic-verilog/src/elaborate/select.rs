//! Which part of a value of any type a name with brackets and points means, IEEE 1800-2017, 7.4
//! and 11.5.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::data::Data;
use super::list::Way;
use super::path::last;
use super::scope::{Extent, ScopeId, Symbol, View};
use super::{Elaborator, Value};
use crate::bits::{Bits, Limb};
use crate::design::{Element, ExprId, Location, Node, SignalId};
use crate::limits::WIDEST;
use crate::problem::Checked;
use crate::tree::{Binary, Choice, Expr, ExprKind, Word};

/// A part of a signal and its type.
pub(super) struct Picked {
    pub(super) data: Arc<Data>,
    pub(super) location: Location,
}

/// The type of what a choice in a packed value picks, whose elements are `element`.
fn part_of(count: u32, element: &Arc<Data>) -> Data {
    let extent = Extent { left: i64::from(count) - 1, right: 0 };
    match &**element {
        Data::Bits { extent: None, settles, .. } => Data::vector(count, *settles),
        _ => Data::Packed { extent, element: element.clone(), signed: false },
    }
}

impl Data {
    /// The range and the elements of a packed value.
    fn elements(&self) -> Option<(Extent, Arc<Self>)> {
        let settles = self.settles();
        let bit = || Arc::new(Self::Bits { extent: None, signed: false, settles });
        match self {
            Self::Bits { extent, .. } => Some(((*extent)?, bit())),
            Self::Packed { extent, element, .. } => Some((*extent, element.clone())),
            Self::Enum(names) => names.base.elements(),
            Self::Record(members) if members.is_packed => {
                Some((Extent { left: self.width() as i64 - 1, right: 0 }, bit()))
            }
            _ => None,
        }
    }
}

impl Elaborator<'_> {
    fn no_choice(word: &Word, data: &Data, choice: &Choice) -> Box<Problem> {
        let message = match choice {
            Choice::Field(field) => {
                format!("`{}` has no member `{}`: it is {}", word.text, field.text, data.name())
            }
            _ => return Self::too_many_choices(word),
        };
        Problem::error(code::WRONG_KIND, choice.place(), message).into()
    }

    /// The type of what the choices behind a name pick.
    pub(super) fn chosen_data(
        &mut self,
        scope: ScopeId,
        mut data: Arc<Data>,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Arc<Data>> {
        for choice in choices {
            data = match (&*data, choice) {
                (Data::Array { element, .. }, Choice::One(_)) => element.clone(),
                (Data::Array { element, .. }, choice) if !matches!(choice, Choice::Field(_)) => {
                    let extent = self.part_extent(scope, choice)?;
                    Arc::new(Data::Array { extent, element: element.clone() })
                }
                (Data::Record(members), Choice::Field(field)) => match members.field(&field.text) {
                    Some(field) => field.data.clone(),
                    None => return Err(Self::no_member(field, &data)),
                },
                (Data::List { element, .. } | Data::Map { element, .. }, Choice::One(_)) => {
                    element.clone()
                }
                (Data::List { element, .. }, Choice::Range(..)) => {
                    Arc::new(Data::List { element: element.clone(), queue: Some(None) })
                }
                (Data::Text, Choice::One(_)) => Arc::new(Data::byte()),
                (_, Choice::Field(_)) => return Err(Self::no_choice(word, &data, choice)),
                (packed, choice) => {
                    let Some((_, element)) = packed.elements() else {
                        return Err(Self::no_choice(word, &data, choice));
                    };
                    match choice {
                        Choice::One(_) => element,
                        _ => Arc::new(part_of(self.choice_width(scope, choice)?, &element)),
                    }
                }
            };
        }
        Ok(data)
    }

    fn no_member(field: &Word, data: &Data) -> Box<Problem> {
        let message = format!("{} has no member `{}`", data.name(), field.text);
        Problem::error(code::UNKNOWN_NAME, field.place, message).into()
    }

    /// The indices of a part of an unpacked array.
    fn part_extent(&mut self, scope: ScopeId, choice: &Choice) -> Checked<Extent> {
        if let Choice::Range(left, right) = choice {
            let left = self.whole_constant(scope, left)?;
            return Ok(Extent { left, right: self.whole_constant(scope, right)? });
        }
        let count = i64::from(self.choice_width(scope, choice)?);
        Ok(Extent { left: 0, right: count - 1 })
    }

    /// The part of a signal that a name with brackets and points means.
    pub(super) fn pick(
        &mut self,
        scope: ScopeId,
        view: &View,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Picked> {
        let data = self.data_of_view(view);
        self.pick_from(scope, (view.signal, view.start), data, word, choices)
    }

    fn pick_from(
        &mut self,
        scope: ScopeId,
        (signal, start): (SignalId, u32),
        mut data: Arc<Data>,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Picked> {
        let mut way = Way::new(Location { start, ..Location::whole(signal, 0) });
        for (at, choice) in choices.iter().enumerate() {
            let next = self.chosen_data(scope, data.clone(), word, &choices[at..=at])?;
            match (&*data, choice) {
                (Data::Record(members), Choice::Field(field)) => {
                    way.here.start += members.field(&field.text).map_or(0, |field| field.start);
                }
                (Data::Array { extent, element }, choice) => {
                    let element = Element {
                        index: ExprId(0),
                        first: extent.left,
                        falls: extent.falls(),
                        count: extent.count() as u32,
                        stride: element.width() as u32,
                    };
                    self.array_part(scope, element, choice, &mut way.here)?;
                }
                (Data::List { .. } | Data::Map { .. } | Data::Text, choice) => {
                    self.hop_into(scope, &mut way, &data, choice)?;
                }
                (packed, choice) => {
                    let Some((extent, element)) = packed.elements() else {
                        return Err(Self::no_choice(word, &data, choice));
                    };
                    let vector = data.width() as u32;
                    let element = Element {
                        index: ExprId(0),
                        first: extent.right,
                        falls: !extent.falls(),
                        count: extent.count() as u32,
                        stride: element.width() as u32,
                    };
                    let is_last = at + 1 == choices.len();
                    if let (Choice::One(index), false) = (choice, is_last && element.stride == 1) {
                        self.one_element(scope, element, index, &mut way.here)?;
                    } else if is_last {
                        self.packed_part(
                            scope,
                            (extent, vector, element.stride),
                            choice,
                            &mut way.here,
                        )?;
                        way.here.width = next.width() as u32;
                        return Ok(Picked { data: next, location: way.location() });
                    } else {
                        let message =
                            "a part of a value is the last thing that brackets can choose";
                        return Err(Problem::error(code::SYNTAX, choice.place(), message).into());
                    }
                }
            }
            data = next;
        }
        let width = data.width() as u32;
        (way.here.vector, way.here.width) = (width, width);
        Ok(Picked { data, location: way.location() })
    }

    /// Bits or elements at the end of a packed value.
    fn packed_part(
        &mut self,
        scope: ScopeId,
        (extent, vector, stride): (Extent, u32, u32),
        choice: &Choice,
        location: &mut Location,
    ) -> Checked<()> {
        let part = self.part(scope, extent, choice)?;
        let stride = i64::from(stride);
        location.vector = vector;
        location.shift = part.shift.checked_mul(stride).ok_or_else(|| Self::too_far(choice))?;
        location.select = match part.select {
            Some((index, subtracts)) if stride > 1 => {
                let signed = self.design.expr(index).signed;
                let place = choice.place();
                // An index beyond 64 bits is outside in any case.
                let index = self.resized(index, 64, signed, place)?;
                let step = self.constant(Bits::number(64, stride as u64), true, place)?;
                let index = self.binary(Binary::Multiply, index, step, true, place)?;
                Some((index, subtracts))
            }
            select => select,
        };
        Ok(())
    }

    fn too_far(choice: &Choice) -> Box<Problem> {
        Problem::error(code::BAD_CONSTANT, choice.place(), "this index is too large").into()
    }

    fn one_element(
        &mut self,
        scope: ScopeId,
        element: Element,
        index: &Expr,
        location: &mut Location,
    ) -> Checked<()> {
        let id = self.alone(scope, index)?;
        let element = Element { index: id, ..element };
        let signed = self.design.expr(id).signed;
        let known = self.fixed_index(id, index.place)?;
        match known.and_then(|bits| element.place(&bits, signed)) {
            Some(offset) => location.start += offset,
            None => location.elements.push(element),
        }
        Ok(())
    }

    /// An element of an unpacked array, or neighbours whose place is constant.
    fn array_part(
        &mut self,
        scope: ScopeId,
        element: Element,
        choice: &Choice,
        location: &mut Location,
    ) -> Checked<()> {
        let count = match choice {
            Choice::One(index) => return self.one_element(scope, element, index, location),
            choice => i64::from(self.choice_width(scope, choice)?),
        };
        let first = match choice {
            Choice::Range(left, right) => {
                let (a, b) =
                    (self.whole_constant(scope, left)?, self.whole_constant(scope, right)?);
                if a != b && (a > b) != element.falls {
                    let message = "the ends of this part are the wrong way round";
                    return Err(Problem::error(code::BAD_CONSTANT, left.place, message).into());
                }
                a
            }
            Choice::Up(index, _) | Choice::Down(index, _) => {
                let index = self.whole_constant(scope, index)?;
                match (choice, element.falls) {
                    (Choice::Up(..), true) => index.saturating_add(count - 1),
                    (Choice::Down(..), false) => index.saturating_sub(count - 1),
                    _ => index,
                }
            }
            Choice::One(_) | Choice::Field(_) => return Ok(()),
        };
        let step = if element.falls { -1 } else { 1 };
        let ends = [first, first.saturating_add(step * (count - 1))];
        match ends.map(|end| element.of(end)) {
            [Some(start), Some(_)] => {
                location.start += start;
                Ok(())
            }
            _ => {
                let message = "this part reaches beyond the ends of the array";
                Err(Problem::error(code::BAD_CONSTANT, choice.place(), message).into())
            }
        }
    }

    /// The type of a parameter, whose name was found in the scope `at`.
    pub(super) fn parameter_data(&self, at: ScopeId, name: &str) -> Option<Arc<Data>> {
        let scope = self.scope(at);
        let name = plain(name);
        if let Some(data) = scope.kinds.get(name) {
            return Some(data.clone());
        }
        match scope.names.get(name)? {
            Symbol::Parameter(Value::Bits(bits, signed)) => {
                let extent = Some(Extent { left: i64::from(bits.width()) - 1, right: 0 });
                Some(Arc::new(Data::Bits { extent, signed: *signed, settles: false }))
            }
            Symbol::Parameter(Value::Real(_)) => Some(Arc::new(Data::Real)),
            _ => None,
        }
    }

    /// The type of what a name with brackets and points means, if it is a value.
    pub(super) fn data_of_name(
        &mut self,
        scope: ScopeId,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Arc<Data>> {
        let data = match self.find(scope, &word.text) {
            Some((at, Symbol::Parameter(_))) => self.parameter_data(at, &word.text),
            _ => None,
        };
        let data = match data {
            Some(data) => data,
            None => self.data_of_view(&self.view(scope, word)?),
        };
        self.chosen_data(scope, data, word, choices)
    }

    /// The value of a name in SystemVerilog, also that of a whole array or structure.
    pub(super) fn read_part(
        &mut self,
        scope: ScopeId,
        word: &Word,
        choices: &[Choice],
        place: Place,
    ) -> Checked<ExprId> {
        let found = self.find(scope, &word.text);
        if let Some((_, Symbol::Genvar)) = found {
            let message = format!("`{}` has a value only in a generated loop", word.text);
            return Err(Problem::error(code::NOT_HERE, place, message).into());
        }
        if let Some((at, Symbol::Parameter(value))) = found {
            let bits = match value {
                Value::Bits(bits, _) => bits.clone(),
                Value::Real(value) => Bits::real(*value),
                Value::Type(_) => return Err(Self::wrong_kind(place, &word.text, "a value")),
            };
            let data = self.parameter_data(at, &word.text).unwrap_or_else(|| Arc::new(Data::BIT));
            return self.parameter_part(scope, (bits, data), word, choices, place);
        }
        if let Some(part) = self.list_part(scope, word, choices, place)? {
            return Ok(part);
        }
        let view = self.view(scope, word)?;
        let Picked { data, location } = self.pick(scope, &view, word, choices)?;
        self.value_at(location, &data, place)
    }

    /// Reads a part of a signal.
    pub(super) fn value_at(
        &mut self,
        location: Location,
        data: &Data,
        place: Place,
    ) -> Checked<ExprId> {
        let (width, signed) = (location.width, data.signed());
        if width > WIDEST {
            let message = format!("a value has at most {WIDEST} bits, and this has {width}");
            return Err(Problem::error(code::TOO_LARGE, place, message)
                .with_help("copy the elements in a loop")
                .into());
        }
        let whole = self.design.signal(location.signal).width == width;
        if whole && location.fixed() == Some(0) {
            return self.node(Node::Signal(location.signal), width, signed, place);
        }
        // An element that does not exist is 0 if it has two states. A member with two states can
        // belong to a structure with four.
        let can_miss = location.fixed().is_none() || !self.design.signal(location.signal).settles;
        let id = self.node(Node::Read(Box::new(location)), width, signed, place)?;
        if can_miss && data.settles() { self.settled(id, place) } else { Ok(id) }
    }

    fn parameter_part(
        &mut self,
        scope: ScopeId,
        (bits, data): (Bits, Arc<Data>),
        word: &Word,
        choices: &[Choice],
        place: Place,
    ) -> Checked<ExprId> {
        if choices.is_empty() {
            return self.constant(bits, data.signed(), place);
        }
        let nothing = (SignalId(0), 0);
        let Picked { data, mut location } = self.pick_from(scope, nothing, data, word, choices)?;
        if location.elements.is_empty() && location.select.is_none() && location.hops.is_empty() {
            let mut found = Bits::filled(location.width, Limb::X);
            for bit in 0..location.width {
                let from = u32::try_from(location.shift + i64::from(bit)).ok();
                if let Some(from) = from.filter(|from| *from < location.vector) {
                    found.set_bit(bit, bits.bit(location.start + from));
                }
            }
            return self.constant(found, data.signed(), place);
        }
        location.signal = self.fixed_signal(bits, word.place)?;
        self.value_at(location, &data, place)
    }

    /// Splits a name such as `block.bus[1].state.next` into the name of a signal, what it chooses
    /// from that, and a method. Returns nothing if there is nothing to split.
    pub(super) fn named(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Option<Expr>> {
        let ExprKind::Name(word, choices) = &expr.kind else { return Ok(None) };
        if !choices.iter().any(|choice| matches!(choice, Choice::Field(_))) {
            return Ok(None);
        }
        let (found, used) = self.joined(scope, word, choices)?;
        let rest = &choices[used..];
        let name = |choices: &[Choice]| Expr {
            kind: ExprKind::Name(found.clone(), choices.to_vec()),
            ..expr.clone()
        };
        if let Some((Choice::Field(method), before)) = rest.split_last() {
            let data = self.data_of_name(scope, &found, before)?;
            let is_index = &*method.text == "index"
                && before.is_empty()
                && matches!(&*data, Data::Record(members) if members.field("index").is_none());
            if !matches!(*data, Data::Record(_)) || is_index {
                let kind = ExprKind::Method(Box::new(name(before)), method.clone(), Vec::new());
                return Ok(Some(Expr { kind, ..expr.clone() }));
            }
        }
        Ok((used > 0).then(|| name(rest)))
    }

    /// Joins the parts of a name that lead through scopes. Returns the text for [`Self::find`]
    /// and how many choices are in it.
    pub(super) fn joined(
        &mut self,
        scope: ScopeId,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<(Word, usize)> {
        let mut text = word.text.to_string();
        for (at, choice) in choices.iter().enumerate() {
            let is_scope = matches!(
                self.find(scope, &text),
                None | Some((_, Symbol::Block(..) | Symbol::Task(..)))
            );
            if !is_scope {
                return Ok((Word { text: text.into(), place: word.place }, at));
            }
            match choice {
                Choice::Field(field) => {
                    text.push('.');
                    text.push_str(&field.text);
                }
                Choice::One(index) => {
                    let index = self.whole_constant(scope, index)?;
                    text.push_str(&format!("[{index}]"));
                }
                _ => {
                    return Err(Self::unknown_name(&Word { text: text.into(), place: word.place }));
                }
            }
        }
        Ok((Word { text: text.into(), place: word.place }, choices.len()))
    }

    /// The same for something that must be a scope.
    pub(super) fn scope_of(&mut self, scope: ScopeId, expr: &Expr) -> Checked<Option<ScopeId>> {
        let ExprKind::Name(word, choices) = &expr.kind else { return Ok(None) };
        let (word, used) = self.joined(scope, word, choices)?;
        Ok(match self.find(scope, &word.text) {
            Some((_, Symbol::Block(inner, _))) if used == choices.len() => Some(*inner),
            _ => None,
        })
    }
}

/// A name without its package and the scopes before it.
pub(super) fn plain(name: &str) -> &str {
    let name = last(name);
    name.rsplit("::").next().unwrap_or(name)
}
