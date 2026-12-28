//! Declarations.

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::scope::{Extent, Role, ScopeId, Symbol, View};
use super::wreal::{BITS, NUMBER};
use super::{Elaborator, Value};
use crate::bits::Bits;
use crate::design::{Fill, Op, SignalId, Target};
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{Declaration, Declared, Direction, Kind, NetKind, Preset, Range, Type, Word};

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
}

/// What a signal is declared as.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    pub(super) kind: Kind,
    pub(super) signed: bool,
    pub(super) vector: Option<Extent>,
    pub(super) arrays: Vec<Extent>,
}

impl Shape {
    pub(super) const fn role(&self) -> Role {
        if matches!(self.kind, Kind::Net(_)) { Role::Net } else { Role::Variable }
    }

    const fn fill(&self) -> Fill {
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
            };
            self.limit_parameter(scope, preset, &value)?;
            self.enter(scope, word, Symbol::Parameter(value))?;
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
        Ok(View {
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
        let kind = &*self.net_type(scope, kind, &declared.name)?;
        let (signed, vector) = self.vector_of(scope, kind)?;
        let arrays = declared.array.iter().map(|range: &Range| self.extent(scope, range));
        let mut arrays = arrays.collect::<Checked<Vec<Extent>>>()?;
        arrays.extend(self.elements_of(scope, kind)?);
        let kind = kind.kind.unwrap_or(Kind::Reg);
        if kind == Kind::Event && !(arrays.is_empty() && declared.value.is_none()) {
            return Err(Problem::unsupported(declared.name.place, "an array of events").into());
        }
        let shape = Shape { kind, signed, vector, arrays };
        if self.scope(scope).assigned.contains_key(&declared.name.text) {
            return self.analog_variable(scope, &shape, declared).map(|()| None);
        }
        let view = self.shaped(&shape, declared.name.place)?;
        let symbol = match kind {
            Kind::Event => Symbol::Event(view.signal),
            _ => Symbol::Signal(view.clone()),
        };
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
        if view.role != Role::Variable || !view.arrays.is_empty() {
            let message = format!("`{}` cannot have a value here", declared.name.text);
            return Err(Problem::error(code::NOT_HERE, value.place, message).into());
        }
        let id = self.for_target(scope, value, self.goal(view))?;
        let target = Self::whole_target(view);
        self.design.setup.push(Op::Assign(Box::new(target), id), value.place);
        Ok(())
    }

    /// All bits of a signal without arrays.
    pub(super) fn whole_target(view: &View) -> Target {
        let part = crate::design::Location {
            signal: view.signal,
            start: view.start,
            elements: Vec::new(),
            vector: view.width(),
            shift: 0,
            select: None,
            width: view.width(),
        };
        Target { width: part.width, parts: vec![part] }
    }

    /// A signal with a value that nothing changes.
    pub(super) fn fixed_signal(&mut self, bits: Bits, place: Place) -> Checked<SignalId> {
        let width = bits.width();
        // It keeps its value between calls of a function.
        let outer = std::mem::take(&mut self.locals);
        let signal = self.signal(u64::from(width), Fill::Unknown, None, place);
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
        if !declared.array.is_empty() {
            return Err(Problem::unsupported(word.place, "an array as a port").into());
        }
        let (signed, vector) = self.vector_of(scope, kind)?;
        let elements = self.elements_of(scope, kind)?;
        let Some(known) = ports.get_mut(&word.text) else {
            let port = PortType {
                direction: direction.unwrap_or(Direction::Input),
                kind: kind.kind.unwrap_or(Kind::Net(NetKind::Wire)),
                signed,
                vector,
                elements,
                discipline: kind.discipline.clone(),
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
        }
        Ok(())
    }
}
