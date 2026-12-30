//! `.option savecurrents`: the currents of every device, by the names that ngspice gives them.

use ohmic_base::Span;
use ohmic_syntax::{Combine, Expr};

use crate::derived::Derived;
use crate::elaborate::Elaborator;
use crate::scope::ScopeId;

/// The currents of a device whose name starts with `letter`. Voltage sources and those that
/// `E` and `H` make have their current in the results anyway.
const fn currents(letter: char) -> &'static [&'static str] {
    match letter {
        'r' | 'c' | 'l' | 'b' | 'f' | 'g' | 's' | 'w' => &["i"],
        'i' => &["current"],
        'd' => &["id"],
        'q' => &["ic", "ie", "ib", "is"],
        'm' => &["id", "is", "ig", "ib"],
        'j' => &["id", "is", "ig", "igd"],
        _ => &[],
    }
}

/// The name of a device with the letter that ngspice puts in front of a path, as in
/// `m.x1.m1`. A name such as `r1.a` of the main circuit is no path.
fn lettered(name: &str, letter: char) -> String {
    if name.starts_with('x') && name.contains('.') {
        format!("{letter}.{name}")
    } else {
        name.to_owned()
    }
}

impl Elaborator {
    /// Adds the currents to the results, if the netlist asks for them.
    pub(super) fn save_currents(&mut self) {
        let Some(span) = self.requests.current_option else { return };
        let mut devices = Vec::new();
        for draft in &self.drafts {
            let name = &draft.spec.name;
            // Not what Ohmic adds itself.
            if let Some(info) = self.elements.get(name).filter(|_| !name.contains('#')) {
                devices.push((name.clone(), *info));
            }
        }
        for (name, info) in devices {
            for quantity in currents(info.letter) {
                let shown = format!("@{}[{quantity}]", lettered(&name, info.letter));
                let value = if info.letter == 'c' {
                    // The current through one of the copies, for which a source stands in.
                    let one = Expr::current(&name, span);
                    one.combine(Combine::Multiply, &Expr::number(info.copies, span))
                } else {
                    Expr::quantity(&name, quantity, span)
                };
                self.show_current(shown, &value, span);
            }
        }
    }

    fn show_current(&mut self, name: String, value: &Expr, span: Span) {
        // One that is missing is reported when the devices exist.
        let Ok(Some(value)) = self.derived_value(ScopeId::MAIN, value) else { return };
        if !self.requests.derived.iter().any(|known| known.name == name) {
            self.requests.derived.push(Derived {
                name: name.clone(),
                value,
                is_power: false,
                is_of_option: true,
                span,
            });
        }
        self.show(name);
    }
}
