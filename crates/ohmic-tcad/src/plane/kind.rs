//! What the elements with a model in two dimensions differ in.

/// An element by its contacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// `D`: anode and cathode.
    Diode,
    /// `Q`: collector, base and emitter.
    Transistor,
    /// `M`: drain, gate, source and bulk.
    FieldEffect,
}

/// A quantity that the element line of a circuit can be asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Quantity {
    /// The voltage between two contacts.
    Voltage(usize, usize),
    /// The current into a contact.
    Current(usize),
    Power,
    /// The derivative of the current into the first contact by the voltage of the second.
    Conductance(usize, usize),
    /// The same for the charge.
    Capacitance(usize, usize),
}

/// The numbers of contacts in the names of quantities such as `g12`.
const DIGITS: &str = "1234";

impl Kind {
    pub(crate) fn contacts(self) -> usize {
        match self {
            Self::Diode => 2,
            Self::Transistor => 3,
            Self::FieldEffect => 4,
        }
    }

    /// The contact that voltages count from.
    pub(crate) fn origin(self) -> usize {
        match self {
            Self::Diode => 1,
            Self::Transistor | Self::FieldEffect => 2,
        }
    }

    /// The parameters for initial voltages: name, place in the list `ic` and contact.
    pub(crate) fn initial(self) -> &'static [(&'static str, usize, usize)] {
        match self {
            Self::Diode => &[],
            Self::Transistor => &[("icvbe", 0, 1), ("icvce", 1, 0)],
            Self::FieldEffect => &[("icvds", 0, 0), ("icvgs", 1, 1), ("icvbs", 2, 3)],
        }
    }

    /// The quantity of this name.
    pub(crate) fn quantity(self, name: &str) -> Option<Quantity> {
        let known: &[(&str, Quantity)] = match self {
            Self::Diode => &[
                ("vd", Quantity::Voltage(0, 1)),
                ("id", Quantity::Current(0)),
                ("i", Quantity::Current(0)),
                ("c", Quantity::Current(0)),
                ("gd", Quantity::Conductance(0, 0)),
                ("cd", Quantity::Capacitance(0, 0)),
            ],
            Self::Transistor => &[
                ("vbe", Quantity::Voltage(1, 2)),
                ("vce", Quantity::Voltage(0, 2)),
                ("vbc", Quantity::Voltage(1, 0)),
                ("ic", Quantity::Current(0)),
                ("ib", Quantity::Current(1)),
                ("ie", Quantity::Current(2)),
            ],
            Self::FieldEffect => &[
                ("vds", Quantity::Voltage(0, 2)),
                ("vgs", Quantity::Voltage(1, 2)),
                ("vbs", Quantity::Voltage(3, 2)),
                ("id", Quantity::Current(0)),
                ("ig", Quantity::Current(1)),
                ("is", Quantity::Current(2)),
                ("ib", Quantity::Current(3)),
                ("gm", Quantity::Conductance(0, 1)),
                ("gds", Quantity::Conductance(0, 0)),
            ],
        };
        if name == "p" {
            return Some(Quantity::Power);
        }
        if let Some((_, quantity)) = known.iter().find(|(known, _)| *known == name) {
            return Some(*quantity);
        }
        let mut letters = name.chars();
        let kind = letters.next()?;
        let mut place = || DIGITS.find(letters.next()?).filter(|place| *place < self.contacts());
        let (row, column) = (place()?, place()?);
        match (kind, letters.next()) {
            ('g', None) => Some(Quantity::Conductance(row, column)),
            ('c', None) => Some(Quantity::Capacitance(row, column)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_quantities_count_the_contacts() {
        assert_eq!(Kind::FieldEffect.quantity("g41"), Some(Quantity::Conductance(3, 0)));
        assert_eq!(Kind::Transistor.quantity("c13"), Some(Quantity::Capacitance(0, 2)));
        assert_eq!(Kind::Transistor.quantity("c14"), None);
        assert_eq!(Kind::Diode.quantity("g111"), None);
        assert_eq!(Kind::Diode.quantity("gd"), Some(Quantity::Conductance(0, 0)));
        assert_eq!(Kind::Diode.quantity("p"), Some(Quantity::Power));
    }
}
