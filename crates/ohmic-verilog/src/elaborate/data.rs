//! Types of SystemVerilog with their widths, IEEE 1800-2017, chapters 6 and 7.
//!
//! In the store a value of any type is a row of bits. The first member of a structure and the left
//! element of a packed array are the highest ones, as the standard asks for packed types. An unpacked
//! array begins with its left element at the lowest bit, as a memory of Verilog does.

use std::sync::Arc;

use ohmic_veriloga::{Place, Problem, code};

use super::scope::{Extent, Role, ScopeId, Symbol, View};
use super::wreal::{BITS, NUMBER};
use super::{Elaborator, Value};
use crate::bits::Bits;
use crate::design::SignalId;
use crate::limits::WIDEST;
use crate::number::INTEGER;
use crate::problem::Checked;
use crate::tree::{Enum, Kind, NetKind, Range, Record, Shape, Type, Word};

/// A type.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Data {
    /// Bits with one range at most. `settles` says that they have two states.
    Bits {
        extent: Option<Extent>,
        signed: bool,
        settles: bool,
    },
    Real,
    /// A packed array of something wider than a bit.
    Packed {
        extent: Extent,
        element: Arc<Data>,
        signed: bool,
    },
    Record(Members),
    Enum(Names),
    /// An unpacked array.
    Array {
        extent: Extent,
        element: Arc<Data>,
    },
}

/// A structure or a union.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Members {
    /// Where it is declared, which tells two types apart.
    place: Place,
    pub(crate) is_union: bool,
    pub(crate) is_packed: bool,
    signed: bool,
    pub(crate) fields: Vec<Field>,
    width: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Field {
    pub(crate) name: Arc<str>,
    pub(crate) data: Arc<Data>,
    /// The lowest bit in the whole.
    pub(crate) start: u32,
    /// The value that its declaration gives.
    pub(crate) first: Option<Bits>,
}

/// A name of an enumeration with its value.
pub(crate) type Member = (Arc<str>, Bits);

/// An enumeration.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Names {
    place: Place,
    pub(crate) base: Arc<Data>,
    pub(crate) members: Arc<[Member]>,
}

impl Data {
    pub(crate) const BIT: Self = Self::Bits { extent: None, signed: false, settles: false };

    /// So many bits without a sign.
    pub(crate) fn vector(width: u32, settles: bool) -> Self {
        let extent = Extent { left: i64::from(width) - 1, right: 0 };
        Self::Bits { extent: Some(extent), signed: false, settles }
    }

    /// The number of bits in the store.
    pub(crate) fn width(&self) -> u64 {
        match self {
            Self::Bits { extent, .. } => extent.map_or(1, Extent::count),
            Self::Real => BITS.count(),
            Self::Packed { extent, element, .. } | Self::Array { extent, element } => {
                extent.count().saturating_mul(element.width())
            }
            Self::Record(members) => members.width,
            Self::Enum(names) => names.base.width(),
        }
    }

    pub(crate) fn signed(&self) -> bool {
        match self {
            Self::Bits { signed, .. } | Self::Packed { signed, .. } => *signed,
            Self::Real => true,
            Self::Record(members) => members.signed,
            Self::Enum(names) => names.base.signed(),
            Self::Array { .. } => false,
        }
    }

    /// Whether all of its bits have two states.
    pub(crate) fn settles(&self) -> bool {
        match self {
            Self::Bits { settles, .. } => *settles,
            Self::Real => false,
            Self::Packed { element, .. } | Self::Array { element, .. } => element.settles(),
            Self::Record(members) => members.fields.iter().all(|field| field.data.settles()),
            Self::Enum(names) => names.base.settles(),
        }
    }

    /// Whether it is a single value, and not an unpacked array or structure.
    pub(crate) fn is_single(&self) -> bool {
        match self {
            Self::Array { .. } => false,
            Self::Record(members) => members.is_packed,
            _ => true,
        }
    }

    pub(crate) fn has_real(&self) -> bool {
        match self {
            Self::Real => true,
            Self::Array { element, .. } => element.has_real(),
            Self::Record(members) => members.fields.iter().any(|field| field.data.has_real()),
            _ => false,
        }
    }

    /// Whether an unpacked value of one type can be copied to the other one (6.22.2 and 7.6): the
    /// same structure, or arrays with as many elements of equal types.
    pub(crate) fn fits(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Array { extent, element }, Self::Array { extent: range, element: part }) => {
                extent.count() == range.count() && element.fits(part)
            }
            (Self::Record(a), Self::Record(b)) if !a.is_packed || !b.is_packed => {
                a.place == b.place && a.width == b.width
            }
            (Self::Real, Self::Real) => true,
            (Self::Array { .. } | Self::Real, _) | (_, Self::Array { .. } | Self::Real) => false,
            (a, b) => {
                a.is_single() == b.is_single()
                    && a.width() == b.width()
                    && a.settles() == b.settles()
            }
        }
    }

    /// The value of a variable that nothing has set: that of its declaration, or `x`, or 0 where
    /// there are two states.
    pub(crate) fn first_bits(&self) -> Bits {
        let width = self.width().min(u64::from(WIDEST)) as u32;
        match self {
            Self::Record(members) if !members.is_packed => {
                let mut bits = Bits::zero(width);
                for field in &members.fields {
                    let own = field.first.clone().unwrap_or_else(|| field.data.first_bits());
                    bits.insert(field.start, &own);
                }
                bits
            }
            Self::Array { extent, element } => {
                let part = element.first_bits();
                let mut bits = Bits::zero(width);
                (0..extent.count() as u32).for_each(|at| bits.insert(at * part.width(), &part));
                bits
            }
            Self::Real => Bits::zero(width),
            _ if self.settles() => Bits::zero(width),
            _ => Bits::unknown(width),
        }
    }

    /// Whether [`Data::first_bits`] is neither all `x` nor all 0.
    pub(crate) fn has_own_start(&self) -> bool {
        match self {
            Self::Array { element, .. } => element.has_own_start(),
            // The bits of a packed structure have four states as soon as one member has.
            Self::Record(members) if !members.is_packed => {
                members
                    .fields
                    .iter()
                    .any(|field| field.first.is_some() || field.data.has_own_start())
                    || !self.settles() && members.fields.iter().any(|field| field.data.settles())
            }
            _ => false,
        }
    }

    /// What a message calls it.
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Bits { .. } => "bits",
            Self::Real => "a real number",
            Self::Packed { .. } => "a packed array",
            Self::Record(members) if members.is_union => "a union",
            Self::Record(_) => "a structure",
            Self::Enum(_) => "an enumeration",
            Self::Array { .. } => "an array",
        }
    }
}

impl Members {
    pub(crate) fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|field| *field.name == *name)
    }
}

/// A type as a declaration needs it.
#[derive(Clone, Debug)]
pub(super) struct Typed {
    /// Nothing if the text says nothing.
    pub(super) kind: Option<Kind>,
    pub(super) signed: bool,
    pub(super) vector: Option<Extent>,
    /// The ranges of an array that the type itself is.
    pub(super) arrays: Vec<Extent>,
    /// What the rest is, if it is more than plain bits with four states.
    pub(super) data: Option<Arc<Data>>,
}

impl Elaborator<'_> {
    /// What a type of a declaration means.
    pub(super) fn typed(&mut self, scope: ScopeId, kind: &Type) -> Checked<Typed> {
        if kind.shape.is_none() {
            let (signed, vector) = self.vector_of(scope, kind)?;
            return Ok(Typed { kind: kind.kind, signed, vector, arrays: Vec::new(), data: None });
        }
        let mut data = self.data(scope, kind)?;
        let mut arrays = Vec::new();
        while let Data::Array { extent, element } = &*data {
            arrays.push(*extent);
            data = element.clone();
        }
        let is_net = matches!(kind.kind, Some(Kind::Net(_)));
        let signed = data.signed();
        let (kind, vector, data) = match &*data {
            Data::Real => (Some(if is_net { NUMBER } else { Kind::Real }), Some(BITS), None),
            Data::Bits { extent, settles, .. } => {
                (kind.kind, *extent, settles.then(|| data.clone()))
            }
            data_kind => {
                let width = Self::checked_data_width(data_kind, Place::START)?;
                let extent = Extent { left: i64::from(width) - 1, right: 0 };
                (kind.kind, Some(extent), Some(data.clone()))
            }
        };
        Ok(Typed { kind, signed, vector, arrays, data })
    }

    fn checked_data_width(data: &Data, place: Place) -> Checked<u32> {
        let width = data.width();
        u32::try_from(width).ok().filter(|width| *width <= WIDEST).ok_or_else(|| {
            let message = format!("a value has at most {WIDEST} bits, and this type has {width}");
            Problem::error(code::TOO_LARGE, place, message).into()
        })
    }

    /// A type in full.
    pub(super) fn data(&mut self, scope: ScopeId, kind: &Type) -> Checked<Arc<Data>> {
        let Some((shape, ranges)) = &kind.shape else {
            if kind.kind == Some(Kind::Real) || kind.kind == Some(Kind::Net(NetKind::Real)) {
                return Ok(Arc::new(Data::Real));
            }
            let (signed, extent) = self.vector_of(scope, kind)?;
            return Ok(Arc::new(Data::Bits { extent, signed, settles: false }));
        };
        let place = ranges.first().map(|range| range.left.place);
        let mut data = match shape {
            Shape::Bits { width, is_two_state } => {
                return self.bits_type(scope, *width, *is_two_state, kind.signed, ranges);
            }
            Shape::Named(word) => self.named_type(scope, word)?,
            Shape::Record(record) => self.record(scope, record, kind.signed)?,
            Shape::Enum(list) => self.enumeration(scope, list)?,
            Shape::Of(value) => self.type_of(scope, value)?,
            Shape::Interface(name, _) => {
                let place = name.as_ref().map_or(Place::START, |name| name.place);
                let what = "an interface anywhere but among the ports of a module";
                return Err(Problem::unsupported(place, what).into());
            }
        };
        if let Some(place) = place
            && (!data.is_single() || *data == Data::Real)
        {
            let message = format!("{} cannot be the element of a packed array", data.name());
            return Err(Problem::error(code::WRONG_TYPE, place, message).into());
        }
        for range in ranges.iter().rev() {
            data = self.packed(scope, range, data, false)?;
        }
        Ok(data)
    }

    fn packed(
        &mut self,
        scope: ScopeId,
        range: &Range,
        element: Arc<Data>,
        signed: bool,
    ) -> Checked<Arc<Data>> {
        let extent = self.extent(scope, range)?;
        let data = match &*element {
            Data::Bits { extent: None, settles, .. } => {
                Data::Bits { extent: Some(extent), signed, settles: *settles }
            }
            _ => Data::Packed { extent, element, signed },
        };
        Self::checked_data_width(&data, range.left.place)?;
        Ok(Arc::new(data))
    }

    fn bits_type(
        &mut self,
        scope: ScopeId,
        width: Option<u32>,
        settles: bool,
        signed: bool,
        ranges: &[Range],
    ) -> Checked<Arc<Data>> {
        let extent = width.map(|width| Extent { left: i64::from(width) - 1, right: 0 });
        let mut data = Arc::new(Data::Bits { extent, signed, settles });
        for (at, range) in ranges.iter().enumerate().rev() {
            // The sign belongs to the whole.
            data = self.packed(scope, range, data, signed && at == 0)?;
        }
        Ok(data)
    }

    fn named_type(&mut self, scope: ScopeId, word: &Word) -> Checked<Arc<Data>> {
        match self.find(scope, &word.text) {
            Some((_, Symbol::Type(data))) => Ok(data.clone()),
            Some(_) => Err(Self::wrong_kind(word.place, &word.text, "a type")),
            None => {
                let message = format!("there is no type `{}` here", word.text);
                Err(Problem::error(code::UNKNOWN_NAME, word.place, message)
                    .with_help("a type is declared before it is used, or comes from an `import`")
                    .into())
            }
        }
    }

    fn record(&mut self, scope: ScopeId, record: &Arc<Record>, signed: bool) -> Checked<Arc<Data>> {
        let mut fields: Vec<Field> = Vec::new();
        for (kind, names) in &record.members {
            let data = self.data(scope, kind)?;
            for declared in names {
                let word = &declared.name;
                if fields.iter().any(|field| field.name == word.text) {
                    let message = format!("the member `{}` is declared twice", word.text);
                    return Err(Problem::error(code::NAME_TAKEN, word.place, message).into());
                }
                let data = self.arrayed(scope, &declared.array, data.clone())?;
                if record.is_packed && (!data.is_single() || *data == Data::Real) {
                    let message = format!("a packed structure cannot have {}", data.name());
                    return Err(Problem::error(code::WRONG_TYPE, word.place, message).into());
                }
                if data.has_real() {
                    let what = "a real number in a structure";
                    return Err(Problem::unsupported(word.place, what)
                        .with_help("a variable of its own, or an array of them, can have one")
                        .into());
                }
                let first = match &declared.value {
                    Some(value) => {
                        let id = self.for_data(scope, value, &data)?;
                        Some(self.value_of(id, value.place)?)
                    }
                    None => None,
                };
                fields.push(Field { name: word.text.clone(), data, start: 0, first });
            }
        }
        let widths = fields.iter().map(|field| field.data.width());
        let width = if record.is_union {
            let widest = widths.clone().max().unwrap_or(1);
            if record.is_packed && widths.clone().any(|width| width != widest) {
                let message = "all members of a packed union have the same number of bits";
                return Err(Problem::error(code::WRONG_TYPE, record.place, message).into());
            }
            widest
        } else {
            widths.fold(0, u64::saturating_add)
        };
        let Ok(mut start) = u32::try_from(width) else {
            let message = "this structure has too many bits";
            return Err(Problem::error(code::TOO_LARGE, record.place, message).into());
        };
        for field in fields.iter_mut().filter(|_| !record.is_union) {
            start -= field.data.width() as u32;
            field.start = start;
        }
        let (place, is_union, is_packed) = (record.place, record.is_union, record.is_packed);
        Ok(Arc::new(Data::Record(Members { place, is_union, is_packed, signed, fields, width })))
    }

    /// An unpacked array of `data`.
    pub(super) fn arrayed(
        &mut self,
        scope: ScopeId,
        ranges: &[Range],
        mut data: Arc<Data>,
    ) -> Checked<Arc<Data>> {
        for range in ranges.iter().rev() {
            data = Arc::new(Data::Array { extent: self.extent(scope, range)?, element: data });
        }
        Ok(data)
    }

    /// An enumeration, whose names are entered where it is declared.
    fn enumeration(&mut self, scope: ScopeId, list: &Arc<Enum>) -> Checked<Arc<Data>> {
        if let Some(known) = self.state.enums.get(&(scope, list.place)) {
            return Ok(known.clone());
        }
        let base = match &list.base {
            Some(base) => self.data(scope, base)?,
            None => {
                let extent = Some(Extent { left: i64::from(INTEGER) - 1, right: 0 });
                Arc::new(Data::Bits { extent, signed: true, settles: true })
            }
        };
        if !matches!(*base, Data::Bits { .. }) {
            let message = format!("an enumeration counts with bits, not with {}", base.name());
            return Err(Problem::error(code::WRONG_TYPE, list.place, message).into());
        }
        let width = base.width() as u32;
        let mut members: Vec<(Word, Bits)> = Vec::new();
        for member in &list.members {
            let mut next = match &member.value {
                Some(value) => Some(self.enum_value(scope, value, &base)?),
                None => None,
            };
            for name in self.enum_names(scope, member)? {
                let place = name.place;
                let value = match (next.take(), members.last()) {
                    (Some(value), _) => value,
                    (None, None) => Bits::zero(width),
                    (None, Some((_, last))) => Self::next_value(last, base.signed(), &name)?,
                };
                self.count(1, place)?;
                if members.iter().any(|(_, known)| *known == value) {
                    let message = format!(
                        "`{}` has the value of another name in this enumeration",
                        name.text
                    );
                    return Err(Problem::error(code::BAD_VALUE, place, message)
                        .with_help("give the enumeration more bits, or the name another value")
                        .into());
                }
                // The values that follow can use the name.
                let symbol = Symbol::Parameter(Value::Bits(value.clone(), base.signed()));
                self.enter(scope, &name, symbol)?;
                members.push((name, value));
            }
        }
        let values = members.iter().map(|(name, value)| (name.text.clone(), value.clone()));
        let names = Names { place: list.place, base: base.clone(), members: values.collect() };
        let data = Arc::new(Data::Enum(names));
        self.state.enums.insert((scope, list.place), data.clone());
        for (name, _) in members {
            self.scopes[scope.0].kinds.insert(name.text, data.clone());
        }
        Ok(data)
    }

    fn enum_value(
        &mut self,
        scope: ScopeId,
        value: &crate::tree::Expr,
        base: &Arc<Data>,
    ) -> Checked<Bits> {
        let id = self.alone(scope, value)?;
        let own = self.value_of(id, value.place)?;
        if base.settles() && !own.is_known() {
            let message = "an enumeration of a type with two states has no `x` and no `z`";
            return Err(Problem::error(code::BAD_VALUE, value.place, message).into());
        }
        // Only bits that repeat the sign may go.
        let cut = own.resized(base.width() as u32, false);
        if ![false, true].iter().any(|signed| cut.resized(own.width(), *signed) == own) {
            let message = format!("this value does not fit into the {} bits", base.width());
            return Err(Problem::error(code::BAD_VALUE, value.place, message)
                .with_help("give the enumeration more bits")
                .into());
        }
        let id = self.for_data(scope, value, base)?;
        self.value_of(id, value.place)
    }

    /// The value of a name without one: that of the name before it, and one more.
    fn next_value(last: &Bits, signed: bool, name: &Word) -> Checked<Bits> {
        let width = last.width();
        let next = last.clone().plus(&Bits::number(width, 1), false);
        let is_over = if signed {
            next.is_negative() && !last.is_negative()
        } else {
            next == Bits::zero(width)
        };
        let message = match (last.is_known(), is_over) {
            (true, false) => return Ok(next),
            (true, true) => {
                format!("the enumeration has too few bits for the value of `{}`", name.text)
            }
            (false, _) => {
                format!("`{}` needs a value, as the one before has `x` or `z`", name.text)
            }
        };
        Err(Problem::error(code::BAD_VALUE, name.place, message).into())
    }

    /// The names that one member stands for: `A[3]` for `A0`, `A1` and `A2`.
    fn enum_names(
        &mut self,
        scope: ScopeId,
        member: &crate::tree::EnumMember,
    ) -> Checked<Vec<Word>> {
        let word = &member.name;
        let Some((first, last)) = &member.range else { return Ok(vec![word.clone()]) };
        let first_value = self.whole_constant(scope, first)?;
        let (from, to) = match last {
            Some(last) => (first_value, self.whole_constant(scope, last)?),
            None => (0, first_value - 1),
        };
        if from < 0 || to < 0 || from.abs_diff(to) > u64::from(WIDEST) {
            let message = "the numbers of these names are not negative, and there is one at least";
            return Err(Problem::error(code::BAD_CONSTANT, first.place, message).into());
        }
        let step = if from <= to { 1 } else { -1 };
        let count = from.abs_diff(to) as i64;
        let numbers = (0..=count).map(|at| from + step * at);
        let name =
            |number| Word { text: format!("{}{number}", word.text).into(), place: word.place };
        Ok(numbers.map(name).collect())
    }

    /// The type of what a view shows, with its arrays.
    pub(super) fn data_of_view(&self, view: &View) -> Arc<Data> {
        let mut data = match &view.data {
            Some(data) => data.clone(),
            None if self.is_real(view.signal) => Arc::new(Data::Real),
            None => {
                let (extent, signed) = (view.vector, view.signed);
                Arc::new(Data::Bits { extent, signed, settles: false })
            }
        };
        for extent in view.arrays.iter().rev() {
            data = Arc::new(Data::Array { extent: *extent, element: data });
        }
        data
    }

    /// A part of a signal of a type, as a view of its own.
    pub(super) fn view_as(signal: SignalId, start: u32, data: &Arc<Data>, role: Role) -> View {
        let mut rest = data.clone();
        let mut arrays = Vec::new();
        while let Data::Array { extent, element } = &*rest {
            arrays.push(*extent);
            rest = element.clone();
        }
        let vector = match &*rest {
            Data::Bits { extent, .. } => *extent,
            other => Some(Extent { left: other.width() as i64 - 1, right: 0 }),
        };
        let is_plain = matches!(*rest, Data::Real | Data::Bits { settles: false, .. });
        let signed = rest.signed();
        View { signal, start, vector, arrays, signed, role, data: (!is_plain).then_some(rest) }
    }

    /// The members of an enumeration, if a type is one.
    pub(super) fn names_of(data: &Data) -> Option<&Names> {
        match data {
            Data::Enum(names) => Some(names),
            _ => None,
        }
    }

    /// The word for messages about a type that does not fit.
    pub(super) fn wrong_type(place: Place, found: &Data, wanted: &Data) -> Box<Problem> {
        let message = if found.name() == wanted.name() {
            format!("this is {}, but not of the type that belongs here", found.name())
        } else {
            format!("this is {}, and {} belongs here", found.name(), wanted.name())
        };
        Problem::error(code::WRONG_TYPE, place, message).into()
    }
}
