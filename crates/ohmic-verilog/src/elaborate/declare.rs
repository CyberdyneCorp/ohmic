//! Declarations.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::data::{Data, Typed};
use super::package::Socket;
use super::scope::{Extent, Role, ScopeId, Symbol, View};
use super::wreal::{BITS, NUMBER};
use super::{Elaborator, Value};
use crate::bits::Bits;
use crate::design::{Contents, Fill, Op, SignalId, Target};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{Declaration, Declared, Direction, Expr, Kind, NetKind, Preset, Type, Word};

/// What the declarations of a port say together. A port may be declared as `output` and again as `reg`.
#[derive(Clone, Debug)]
pub(super) struct PortType {
    pub(super) direction: Direction,
    pub(super) kind: Kind,
    pub(super) signed: bool,
    pub(super) vector: Option<Extent>,
    /// The range of a port with several real numbers.
    pub(super) elements: Option<Extent>,
    /// Its discipline, if one is given, and whether that is continuous.
    pub(super) discipline: Option<(Arc<str>, bool)>,
    /// The ranges of an unpacked array.
    pub(super) arrays: Vec<Extent>,
    pub(super) data: Option<Arc<Data>>,
    /// What an input is if nothing is connected.
    pub(super) usual: Option<Expr>,
    /// The interface that it is.
    pub(super) socket: Option<Socket>,
}

impl PortType {
    /// Its type with its arrays.
    pub(super) fn whole(&self) -> Arc<Data> {
        let (vector, arrays, signed) = (self.vector, self.arrays.clone(), self.signed);
        let data = self.data.clone().unwrap_or_else(|| {
            Arc::new(match self.kind {
                Kind::Real | NUMBER => Data::Real,
                _ => Data::Bits { extent: vector, signed, settles: false },
            })
        });
        arrays
            .iter()
            .rev()
            .fold(data, |element, extent| Arc::new(Data::Array { extent: *extent, element }))
    }
}

/// What a signal is declared as.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    pub(super) kind: Kind,
    pub(super) signed: bool,
    pub(super) vector: Option<Extent>,
    pub(super) arrays: Vec<Extent>,
    pub(super) data: Option<Arc<Data>>,
}

impl Shape {
    pub(super) const fn role(&self) -> Role {
        if matches!(self.kind, Kind::Net(_)) { Role::Net } else { Role::Variable }
    }

    fn fill(&self) -> Fill {
        if self.data.as_ref().is_some_and(|data| data.settles()) {
            return Fill::Zero;
        }
        match self.kind {
            Kind::Net(NetKind::Pulled(false) | NetKind::Supply(false))
            | Kind::Event
            | Kind::Real
            | Kind::Net(NetKind::Real) => Fill::Zero,
            Kind::Net(NetKind::Pulled(true) | NetKind::Supply(true)) => Fill::One,
            Kind::Net(NetKind::Stored(_)) => Fill::Unknown,
            Kind::Net(_) => Fill::Open,
            _ => Fill::Unknown,
        }
    }
}

impl Elaborator<'_> {
    /// The vector and sign of a type; `integer` and `time` have fixed ones.
    pub(super) fn vector_of(
        &mut self,
        scope: ScopeId,
        kind: &Type,
    ) -> Checked<(bool, Option<Extent>)> {
        Ok(match kind.kind {
            Some(Kind::Integer) => (true, Some(Extent { left: i64::from(INTEGER) - 1, right: 0 })),
            Some(Kind::Real | NUMBER) => (true, Some(BITS)),
            Some(Kind::Time) => (false, Some(Extent { left: 63, right: 0 })),
            _ => (kind.signed, self.vector_extent(scope, kind.range.as_ref())?),
        })
    }

    pub(super) fn parameters(
        &mut self,
        scope: ScopeId,
        kind: &Type,
        values: &[Preset],
        mut given: impl FnMut(&Word) -> Option<Value>,
    ) -> Checked<()> {
        if self.around.is_system {
            return self.typed_parameters(scope, kind, values, given);
        }
        let (signed, vector) = self.vector_of(scope, kind)?;
        let has_type = vector.is_some() || kind.signed || kind.kind.is_some();
        for preset in values {
            let Preset { name: word, value: expr, .. } = preset;
            let value = match given(word) {
                Some(value) => {
                    self.scopes[scope.0].given.insert(word.text.clone());
                    value
                }
                None => self.value(scope, expr)?,
            };
            let value = match value {
                value if !has_type => value,
                Value::Bits(bits, own) if kind.kind == Some(Kind::Real) => {
                    Value::Real(bits.settled().to_f64(own).unwrap_or(0.0))
                }
                Value::Real(value) if kind.kind == Some(Kind::Real) => Value::Real(value),
                Value::Bits(bits, own) => {
                    let width = vector.map_or(bits.width(), |vector| vector.count() as u32);
                    Value::Bits(bits.resized(width, own), signed)
                }
                Value::Real(value) => {
                    let width = vector.map_or(INTEGER, |vector| vector.count() as u32);
                    Value::Bits(Bits::from_f64(width, value), signed)
                }
                Value::Type(_) => value,
            };
            self.limit_parameter(scope, preset, &value)?;
            self.enter(scope, word, Symbol::Parameter(value))?;
        }
        Ok(())
    }

    /// The parameters of SystemVerilog, which can have any type.
    fn typed_parameters(
        &mut self,
        scope: ScopeId,
        kind: &Type,
        values: &[Preset],
        mut given: impl FnMut(&Word) -> Option<Value>,
    ) -> Checked<()> {
        let is_open = kind.kind.is_none() && kind.range.is_none() && kind.shape.is_none();
        let data = if is_open && !kind.signed { None } else { Some(self.data(scope, kind)?) };
        // `parameter signed P = 1` has a sign and the width of its value.
        let data = data.filter(|_| !(is_open && kind.signed));
        for Preset { name: word, value: expr, .. } in values {
            let given = given(word);
            if given.is_some() {
                self.scopes[scope.0].given.insert(word.text.clone());
            }
            let value = match (given, &data) {
                (Some(Value::Type(_)), _) => {
                    return Err(Self::wrong_kind(word.place, &word.text, "a type"));
                }
                (Some(Value::Real(value)), Some(data)) if **data != Data::Real => {
                    Value::Bits(Bits::from_f64(data.width() as u32, value), data.signed())
                }
                (Some(Value::Bits(bits, signed)), Some(data)) if **data == Data::Real => {
                    Value::Real(bits.settled().to_f64(signed).unwrap_or(0.0))
                }
                (Some(Value::Bits(bits, _)), Some(data)) if **data == Data::Text => {
                    let text = crate::machine::text_of(&bits);
                    let number = self.design.texts.enter(&text);
                    Value::Bits(Bits::number(data.width() as u32, number), false)
                }
                (Some(_), Some(data)) if data.is_pooled() => {
                    let what = format!("{} as a parameter", data.name());
                    return Err(Problem::unsupported(word.place, what).into());
                }
                (Some(Value::Bits(bits, own)), Some(data)) => {
                    let bits = bits.resized(data.width() as u32, own);
                    let bits = if data.settles() { bits.settled() } else { bits };
                    Value::Bits(bits, data.signed())
                }
                (Some(value), _) => value,
                (None, _) if matches!(expr.kind, crate::tree::ExprKind::Argument(None, None)) => {
                    let message = format!("the parameter `{}` needs a value here", word.text);
                    return Err(Problem::error(code::SYNTAX, word.place, message).into());
                }
                (None, Some(data)) => {
                    let id = self.for_data(scope, expr, data)?;
                    let bits = self.value_of(id, expr.place)?;
                    let bits = self.lasting(data, bits, expr.place)?;
                    if **data == Data::Real {
                        Value::Real(bits.to_real())
                    } else {
                        Value::Bits(bits, data.signed())
                    }
                }
                (None, None) => match self.value(scope, expr)? {
                    Value::Type(_) => {
                        return Err(Self::wrong_kind(expr.place, &word.text, "a type"));
                    }
                    value => value,
                },
            };
            let value = match value {
                Value::Bits(bits, signed) => Value::Bits(bits, signed || is_open && kind.signed),
                value => value,
            };
            self.enter(scope, word, Symbol::Parameter(value))?;
            let data = match &data {
                Some(data) => Some(data.clone()),
                // A constant of an enumeration keeps its type.
                None => self.kind_of(scope, expr)?.filter(|data| Self::names_of(data).is_some()),
            };
            if let Some(data) = data {
                self.scopes[scope.0].kinds.insert(word.text.clone(), data);
            }
        }
        Ok(())
    }

    /// Creates a signal of a shape.
    pub(super) fn shaped(&mut self, shape: &Shape, place: Place) -> Checked<View> {
        let width = shape.vector.unwrap_or(Extent::BIT).count();
        let count =
            shape.arrays.iter().try_fold(1_u64, |all, array| all.checked_mul(array.count()));
        let width = count.and_then(|count| count.checked_mul(width)).unwrap_or(u64::MAX);
        let net = match shape.kind {
            Kind::Net(kind) => Some(kind),
            _ => None,
        };
        let signal = self.signal(width, shape.fill(), net, place)?;
        self.design.signals[signal.index()].is_real = matches!(shape.kind, Kind::Real | NUMBER);
        if let Some(data) = &shape.data {
            if data.is_pooled() {
                let whole = shape.arrays.iter().rev().fold(data.clone(), |element, extent| {
                    Arc::new(Data::Array { extent: *extent, element })
                });
                self.design.pooled.push((signal, whole));
            }
            self.design.signals[signal.index()].settles = data.settles();
            if data.has_own_start() {
                let (part, bits) = (data.width() as u32, data.first_bits());
                let count = width as u32 / part;
                self.count(count as usize, place)?;
                let words = (0..count).map(|at| (at * part, bits.clone())).collect();
                self.design.setup.push(Op::Load(Arc::new(Contents { signal, words })), place);
            }
        }
        Ok(View {
            data: shape.data.clone(),
            signal,
            start: 0,
            vector: shape.vector,
            arrays: shape.arrays.clone(),
            signed: shape.signed,
            role: shape.role(),
        })
    }

    /// Declares a name with its own signal, unless it belongs to analog code.
    pub(super) fn declare(
        &mut self,
        scope: ScopeId,
        kind: &Type,
        declared: &Declared,
    ) -> Checked<Option<View>> {
        let is_constant = kind.is_constant;
        let kind = &*self.net_type(scope, kind, &declared.name)?;
        let own = declared.array.len();
        let typed = self.declared_type(scope, kind, &declared.array)?;
        let (signed, vector, data) = (typed.signed, typed.vector, typed.data);
        let mut arrays = typed.arrays;
        if let Some(elements) = self.elements_of(scope, kind)? {
            arrays.insert(own.min(arrays.len()), elements);
        }
        let kind = typed.kind.unwrap_or(Kind::Reg);
        if kind == Kind::Event && !(arrays.is_empty() && declared.value.is_none()) {
            return Err(Problem::unsupported(declared.name.place, "an array of events").into());
        }
        if matches!(kind, Kind::Net(_)) && data.as_ref().is_some_and(|data| data.settles()) {
            let message = "a net needs a type with four states, such as `logic` or `integer`";
            return Err(Problem::error(code::WRONG_TYPE, declared.name.place, message).into());
        }
        let shape = Shape { kind, signed, vector, arrays, data };
        if self.scope(scope).assigned.contains_key(&declared.name.text) {
            return self.analog_variable(scope, &shape, declared).map(|()| None);
        }
        let view = self.shaped(&shape, declared.name.place)?;
        let symbol = match kind {
            Kind::Event => Symbol::Event(view.signal),
            _ => Symbol::Signal(view.clone()),
        };
        if is_constant {
            if declared.value.is_none() {
                let message = format!("the constant `{}` needs a value", declared.name.text);
                return Err(Problem::error(code::SYNTAX, declared.name.place, message).into());
            }
            self.state.constants.insert(view.signal);
        }
        self.enter(scope, &declared.name, symbol)?;
        Ok(Some(view))
    }

    /// Gives a variable the value of its declaration, before all processes.
    pub(super) fn initial_value(
        &mut self,
        scope: ScopeId,
        view: &View,
        declared: &Declared,
    ) -> Checked<()> {
        let Some(value) = &declared.value else { return Ok(()) };
        if self.around.is_system {
            let id = self.for_data(scope, value, &self.data_of_view(view))?;
            let target = Self::whole_target(view);
            self.state.started.push((view.signal, declared.name.clone()));
            self.design.setup.push(Op::Assign(Box::new(target), id), value.place);
            return Ok(());
        }
        if view.role != Role::Variable || !view.arrays.is_empty() {
            let message = format!("`{}` cannot have a value here", declared.name.text);
            return Err(Problem::error(code::NOT_HERE, value.place, message).into());
        }
        let id = self.for_target(scope, value, self.goal(view))?;
        let target = Self::whole_target(view);
        self.design.setup.push(Op::Assign(Box::new(target), id), value.place);
        Ok(())
    }

    /// All bits that a view shows.
    pub(super) fn whole_target(view: &View) -> Target {
        let part = crate::design::Location {
            signal: view.signal,
            start: view.start,
            elements: Vec::new(),
            vector: view.all_bits(),
            shift: 0,
            select: None,
            width: view.all_bits(),
            hops: Vec::new(),
        };
        let is_text = view.arrays.is_empty() && view.data.as_deref() == Some(&Data::Text);
        Target { width: part.width, parts: vec![part], is_text }
    }

    /// A signal with a value that nothing changes.
    pub(super) fn fixed_signal(&mut self, bits: Bits, place: Place) -> Checked<SignalId> {
        let width = bits.width();
        // It keeps its value between calls of a function.
        let outer = std::mem::take(&mut self.locals);
        let signal = self.apart(|this| this.signal(u64::from(width), Fill::Unknown, None, place));
        self.locals = outer;
        let signal = signal?;
        let value = self.constant(bits, false, place)?;
        let view = View {
            signal,
            start: 0,
            vector: Some(Extent { left: i64::from(width) - 1, right: 0 }),
            arrays: Vec::new(),
            signed: false,
            role: Role::Variable,
            data: None,
        };
        self.design.setup.push(Op::Assign(Box::new(Self::whole_target(&view)), value), place);
        Ok(signal)
    }

    /// Joins all declarations of every port.
    pub(super) fn port_types<'d>(
        &mut self,
        scope: ScopeId,
        declarations: impl Iterator<Item = &'d Declaration>,
    ) -> HashMap<Arc<str>, PortType> {
        let mut ports: HashMap<Arc<str>, PortType> = HashMap::new();
        for declaration in declarations {
            let Declaration::Signals { direction, kind, names, .. } = declaration else { continue };
            for declared in names {
                if direction.is_none() && !ports.contains_key(&declared.name.text) {
                    continue;
                }
                let result = self.join_port(scope, *direction, kind, declared, &mut ports);
                self.check(result);
            }
        }
        ports
    }

    fn join_port(
        &mut self,
        scope: ScopeId,
        direction: Option<Direction>,
        kind: &Type,
        declared: &Declared,
        ports: &mut HashMap<Arc<str>, PortType>,
    ) -> Checked<()> {
        let word = &declared.name;
        if !declared.array.is_empty() && !self.around.is_system {
            return Err(Problem::unsupported(word.place, "an array as a port").into());
        }
        if let Some(socket) = self.socket(scope, kind) {
            if !declared.array.is_empty() {
                let what = "an array of interfaces as a port";
                return Err(Problem::unsupported(word.place, what).into());
            }
            let (kind, signed, vector) = (Kind::Reg, false, None);
            let port = PortType {
                direction: Direction::Inout,
                kind,
                signed,
                vector,
                elements: None,
                discipline: None,
                arrays: Vec::new(),
                data: None,
                usual: None,
                socket: Some(socket),
            };
            ports.insert(word.text.clone(), port);
            return Ok(());
        }
        let Typed { kind: base, signed, vector, arrays, data } =
            self.declared_type(scope, kind, &declared.array)?;
        let elements = self.elements_of(scope, kind)?;
        let Some(known) = ports.get_mut(&word.text) else {
            let port = PortType {
                direction: direction.unwrap_or(Direction::Input),
                kind: base.unwrap_or(Kind::Net(NetKind::Wire)),
                signed,
                vector,
                elements,
                discipline: kind.discipline.clone(),
                arrays,
                data,
                usual: declared.value.clone().filter(|_| direction == Some(Direction::Input)),
                socket: None,
            };
            ports.insert(word.text.clone(), port);
            return Ok(());
        };
        if direction.is_some() {
            let message = format!("the port `{}` is declared twice", word.text);
            return Err(Problem::error(code::NAME_TAKEN, word.place, message).into());
        }
        let range = if kind.kind == Some(NUMBER) { elements } else { vector };
        let before = if known.kind == NUMBER { known.elements } else { known.vector };
        if range != before && !matches!(kind.kind, Some(Kind::Integer | Kind::Time | Kind::Real)) {
            let message = format!("the two declarations of `{}` have different ranges", word.text);
            return Err(Problem::error(code::WRONG_KIND, word.place, message).into());
        }
        known.discipline = kind.discipline.clone().or(known.discipline.take());
        // A discipline alone leaves a real number what it is.
        if kind.kind.is_some() || known.kind != NUMBER {
            known.kind = kind.kind.unwrap_or(known.kind);
            known.signed |= signed;
            (known.vector, known.elements) = (vector, elements);
            (known.arrays, known.data) = (arrays, data);
        }
        Ok(())
    }
}
