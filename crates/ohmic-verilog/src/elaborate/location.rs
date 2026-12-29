//! Which bits of which signal a name with brackets means.

use ohmic_veriloga::{Place, Problem, code};

use super::array::slice_of;
use super::scope::{Extent, Role, ScopeId, Symbol, View};
use super::{Elaborator, Value};
use crate::bits::{Bits, Limb};
use crate::design::{Element, ExprId, Location, Node, SignalId, Target};
use crate::limits::WIDEST;
use crate::pooled::NUMBER_WIDTH;
use crate::problem::Checked;
use crate::tree::{Choice, Expr, ExprKind, NetKind, Word};

/// Bits inside a vector: the lowest one is `shift`, plus or minus an index.
pub(super) struct Part {
    pub(super) shift: i64,
    pub(super) select: Option<(ExprId, bool)>,
    pub(super) width: u32,
}

impl Elaborator<'_> {
    pub(super) fn too_many_choices(word: &Word) -> Box<Problem> {
        let message = format!("`{}` has fewer brackets in its declaration", word.text);
        Problem::error(code::WRONG_KIND, word.place, message).into()
    }

    fn no_field(field: &Word) -> Box<Problem> {
        let message = format!("there is no member `{}` here", field.text);
        Problem::error(code::UNKNOWN_NAME, field.place, message).into()
    }

    /// The brackets that belong to the vector, after those of the arrays.
    pub(super) fn vector_choices<'c>(
        &self,
        view: &View,
        word: &Word,
        choices: &'c [Choice],
    ) -> Checked<&'c [Choice]> {
        let arrays = view.arrays.len();
        if choices.len() < arrays {
            let message = format!("`{}` is an array, and needs an index for each range", word.text);
            return Err(Problem::error(code::WRONG_KIND, word.place, message).into());
        }
        let rest = &choices[arrays..];
        let has_bits = view.vector.is_some() && !self.is_real(view.signal);
        if rest.len() > 1 || !rest.is_empty() && !has_bits {
            return Err(Self::too_many_choices(word));
        }
        Ok(rest)
    }

    /// How many bits are chosen.
    pub(super) fn choice_width(&mut self, scope: ScopeId, choice: &Choice) -> Checked<u32> {
        let (count, place) = match choice {
            Choice::One(_) => return Ok(1),
            Choice::Field(field) => return Err(Self::no_field(field)),
            Choice::Range(left, right) => {
                let (a, b) =
                    (self.whole_constant(scope, left)?, self.whole_constant(scope, right)?);
                (a.abs_diff(b).saturating_add(1), left.place)
            }
            Choice::Up(_, width) | Choice::Down(_, width) => {
                let width = self.whole_constant(scope, width)?;
                (u64::try_from(width).unwrap_or(0), choice.place())
            }
        };
        let count = u32::try_from(count).ok().filter(|count| (1..=WIDEST).contains(count));
        count.ok_or_else(|| {
            let message = format!("a part has 1 to {WIDEST} bits");
            Problem::error(code::BAD_CONSTANT, place, message).into()
        })
    }

    /// Where a choice lies in a vector.
    pub(super) fn part(
        &mut self,
        scope: ScopeId,
        extent: Extent,
        choice: &Choice,
    ) -> Checked<Part> {
        let width = self.choice_width(scope, choice)?;
        let beyond = i64::from(width) - 1;
        let falls = extent.falls();
        let index = match choice {
            Choice::Range(left, right) => {
                let (a, b) =
                    (self.whole_constant(scope, left)?, self.whole_constant(scope, right)?);
                if a != b && (a > b) != falls {
                    let message = "the ends of this part are the wrong way round";
                    return Err(Problem::error(code::BAD_CONSTANT, left.place, message).into());
                }
                let shift = if falls { b - extent.right } else { extent.right - b };
                return Ok(Part { shift, select: None, width });
            }
            Choice::One(index) | Choice::Up(index, _) | Choice::Down(index, _) => index,
            Choice::Field(field) => return Err(Self::no_field(field)),
        };
        // How far the lowest bit is from the one at the index.
        let below = match (choice, falls) {
            (Choice::Up(..), false) | (Choice::Down(..), true) => beyond,
            _ => 0,
        };
        let shift = if falls { -extent.right - below } else { extent.right - below };
        let id = self.alone(scope, index)?;
        let signed = self.design.expr(id).signed;
        if let Some(value) = self.fixed_index(id, index.place)?.and_then(|bits| bits.to_i64(signed))
            && value.unsigned_abs() < 1 << 40
        {
            let shift = if falls { shift + value } else { shift - value };
            return Ok(Part { shift, select: None, width });
        }
        Ok(Part { shift, select: Some((id, !falls)), width })
    }

    /// The bits that a name with brackets means.
    pub(super) fn location(
        &mut self,
        scope: ScopeId,
        view: &View,
        word: &Word,
        choices: &[Choice],
    ) -> Checked<Location> {
        if self.around.is_system {
            return Ok(self.pick(scope, view, word, choices)?.location);
        }
        let of_vector = self.vector_choices(view, word, choices)?;
        let vector = view.width();
        let part = match of_vector.first() {
            Some(choice) => self.part(scope, view.vector.unwrap_or(Extent::BIT), choice)?,
            None => Part { shift: 0, select: None, width: vector },
        };
        let mut location = Location {
            signal: view.signal,
            start: view.start,
            elements: Vec::new(),
            vector,
            shift: part.shift,
            select: part.select,
            width: part.width,
            hops: Vec::new(),
        };
        let mut stride = view.arrays.iter().map(|array| array.count()).product::<u64>();
        for (array, choice) in view.arrays.iter().zip(choices) {
            stride /= array.count();
            let Choice::One(index) = choice else {
                let message = "a part of an array cannot be used at once";
                return Err(Problem::unsupported(choice.place(), message).into());
            };
            let id = self.alone(scope, index)?;
            let element = Element {
                index: id,
                first: array.left,
                falls: array.falls(),
                count: array.count() as u32,
                stride: stride as u32 * vector,
            };
            let signed = self.design.expr(id).signed;
            let known = self.fixed_index(id, index.place)?;
            let known = known.and_then(|bits| element.place(&bits, signed));
            match known {
                Some(offset) => location.start += offset,
                None => location.elements.push(element),
            }
        }
        Ok(location)
    }

    /// The value of a name.
    pub(super) fn read(
        &mut self,
        scope: ScopeId,
        word: &Word,
        choices: &[Choice],
        place: Place,
    ) -> Checked<ExprId> {
        if self.around.is_system {
            return self.read_part(scope, word, choices, place);
        }
        match self.find(scope, &word.text) {
            Some((_, Symbol::Parameter(Value::Bits(bits, signed)))) => {
                let (bits, signed) = (bits.clone(), *signed);
                return self.read_parameter(scope, word, bits, signed, choices);
            }
            Some((_, Symbol::Genvar)) => {
                let message = format!("`{}` has a value only in a generated loop", word.text);
                return Err(Problem::error(code::NOT_HERE, place, message).into());
            }
            _ => {}
        }
        let view = self.view(scope, word)?;
        let location = self.location(scope, &view, word, choices)?;
        let (width, signed) = (location.width, view.signed && choices.len() == view.arrays.len());
        let whole = self.design.signal(location.signal).width == width;
        if whole && location.fixed() == Some(0) {
            return self.node(Node::Signal(location.signal), width, signed, place);
        }
        self.node(Node::Read(Box::new(location)), width, signed, place)
    }

    fn read_parameter(
        &mut self,
        scope: ScopeId,
        word: &Word,
        bits: Bits,
        signed: bool,
        choices: &[Choice],
    ) -> Checked<ExprId> {
        let choice = match choices {
            [] => return self.constant(bits, signed, word.place),
            [choice] => choice,
            _ => return Err(Self::too_many_choices(word)),
        };
        // Parameters are vectors that end with bit 0.
        let extent = Extent { left: i64::from(bits.width()) - 1, right: 0 };
        let part = self.part(scope, extent, choice)?;
        if part.select.is_none() {
            // Bits outside of the parameter are unknown.
            let mut wide = Bits::filled(part.width, Limb::X);
            for index in 0..part.width {
                if let Ok(from) = u32::try_from(part.shift + i64::from(index)) {
                    wide.set_bit(index, bits.bit(from));
                }
            }
            return self.constant(wide, false, word.place);
        }
        let Part { shift, select: Some((index, _)), width } = part else {
            return Err(Self::too_many_choices(word));
        };
        self.shifted_parameter(bits, index, shift, width, word.place)
    }

    /// A part of a parameter at a place that depends on a signal. The parameter becomes a signal
    /// that nothing changes.
    fn shifted_parameter(
        &mut self,
        bits: Bits,
        index: ExprId,
        shift: i64,
        width: u32,
        place: Place,
    ) -> Checked<ExprId> {
        let signal = self.fixed_signal(bits, place)?;
        let location = Location {
            signal,
            start: 0,
            elements: Vec::new(),
            vector: self.design.signal(signal).width,
            shift,
            select: Some((index, false)),
            width,
            hops: Vec::new(),
        };
        self.node(Node::Read(Box::new(location)), width, false, place)
    }

    /// The bits that an assignment changes. `role` says what may be assigned to.
    pub(super) fn target(&mut self, scope: ScopeId, expr: &Expr, role: Role) -> Checked<Target> {
        let mut target = Target { parts: Vec::new(), width: 0, is_text: false };
        self.target_parts(scope, expr, role, &mut target)?;
        target.is_text = target.width == NUMBER_WIDTH && self.is_text(scope, expr)?;
        Ok(target)
    }

    fn target_parts(
        &mut self,
        scope: ScopeId,
        expr: &Expr,
        role: Role,
        target: &mut Target,
    ) -> Checked<()> {
        if let Some(other) = self.named(scope, expr)? {
            return self.target_parts(scope, &other, role, target);
        }
        match &expr.kind {
            ExprKind::Concat(parts) => {
                parts.iter().try_for_each(|part| self.target_parts(scope, part, role, target))
            }
            ExprKind::Stream(stream) => {
                for part in &stream.parts {
                    if self.kind_of(scope, part)?.is_some_and(|data| !data.is_single()) {
                        let what = "an array or structure in a stream that is assigned to";
                        return Err(Problem::unsupported(part.place, what).into());
                    }
                    self.target_parts(scope, part, role, target)?;
                }
                Ok(())
            }
            ExprKind::Pattern(_) => {
                Err(Problem::unsupported(expr.place, "a pattern that is assigned to").into())
            }
            ExprKind::Name(word, choices) => {
                let view = self.view(scope, word)?;
                if view.role == Role::Analog {
                    return Err(self.set_twice(scope, word));
                }
                let becomes_net =
                    self.around.is_system && role == Role::Net && view.role == Role::Variable;
                if view.role != role && !becomes_net {
                    return Err(Self::wrong_role(word, view.role));
                }
                if self.state.constants.contains(&view.signal) {
                    let message = format!("`{}` is constant", word.text);
                    return Err(Problem::error(code::WRONG_KIND, word.place, message).into());
                }
                let location = self.location(scope, &view, word, choices)?;
                if becomes_net && view.data.as_ref().is_some_and(|data| data.is_pooled()) {
                    let what = "a continuous assignment to a string or to something whose size \
                                changes";
                    return Err(Problem::unsupported(word.place, what)
                        .with_help("assign it in a procedure, such as `always_comb`")
                        .into());
                }
                if becomes_net {
                    self.drive_variable(view.signal, word);
                } else if role == Role::Variable {
                    self.note_write(&location, word);
                }
                target.width += location.width;
                target.parts.push(location);
                if target.width > WIDEST {
                    let message = format!("an assignment has at most {WIDEST} bits");
                    return Err(Problem::error(code::TOO_LARGE, expr.place, message).into());
                }
                Ok(())
            }
            ExprKind::Slice(expr, low, width) => {
                let whole = self.target(scope, expr, role)?;
                let part = slice_of(&whole, *low, *width).ok_or_else(|| {
                    let message = "the place of a net that is driven must be constant";
                    Problem::error(code::BAD_CONSTANT, expr.place, message)
                })?;
                target.width += part.width;
                target.parts.extend(part.parts);
                Ok(())
            }
            _ => {
                let message = "only signals, their parts, and these in braces can be assigned to";
                Err(Problem::error(code::WRONG_KIND, expr.place, message).into())
            }
        }
    }

    /// A variable of SystemVerilog can have one continuous driver, like a `uwire`.
    fn drive_variable(&mut self, id: SignalId, word: &Word) {
        let signal = &mut self.design.signals[id.index()];
        if signal.net.is_none() {
            signal.net = Some(if signal.is_real { NetKind::Real } else { NetKind::Single });
            self.state.driven.insert(id, word.clone());
        }
    }

    /// Reports the place in the analog half where the variable is set, and returns the other one.
    fn set_twice(&mut self, scope: ScopeId, word: &Word) -> Box<Problem> {
        let name = &word.text;
        let message =
            format!("`{name}` is set here in the digital half and elsewhere in the analog one");
        let found = self.find(scope, name).map(|(owner, _)| owner);
        let place = found.and_then(|owner| self.scope(owner).assigned.get(name).copied());
        if let Some(place) = place {
            let message =
                format!("`{name}` is set here in the analog half and elsewhere in the digital one");
            self.report(Problem::error(code::WRONG_KIND, place, message));
        }
        let help = "a variable belongs to one half; the other one can read it and set its own";
        Problem::error(code::WRONG_KIND, word.place, message).with_help(help).into()
    }

    fn wrong_role(word: &Word, role: Role) -> Box<Problem> {
        let name = &word.text;
        let (message, help) = match role {
            Role::Net => (
                format!("`{name}` is a net, and a procedure cannot assign to it"),
                "declare it as `reg`, or use `assign`",
            ),
            Role::Variable => (
                format!("`{name}` is a variable, and nothing but a procedure can assign to it"),
                "declare it as `wire`",
            ),
            Role::ReadOnly | Role::Analog => (
                format!("`{name}` is an input of its module, which only what is outside can set"),
                "make the port an output, or use the signal that is connected to it",
            ),
        };
        Problem::error(code::WRONG_KIND, word.place, message).with_help(help).into()
    }
}

impl Choice {
    pub(super) fn place(&self) -> Place {
        match self {
            Self::Field(word) => word.place,
            Self::One(index)
            | Self::Range(index, _)
            | Self::Up(index, _)
            | Self::Down(index, _) => index.place,
        }
    }
}

impl Element {
    /// How many bits after the first element the chosen one begins, if there is one.
    pub(crate) fn place(&self, index: &Bits, signed: bool) -> Option<u32> {
        self.of(index.to_i64(signed)?)
    }

    /// The same for a known index.
    pub(crate) fn of(&self, index: i64) -> Option<u32> {
        let distance = if self.falls {
            self.first.checked_sub(index)?
        } else {
            index.checked_sub(self.first)?
        };
        let distance = u32::try_from(distance).ok().filter(|distance| *distance < self.count)?;
        Some(distance * self.stride)
    }
}
