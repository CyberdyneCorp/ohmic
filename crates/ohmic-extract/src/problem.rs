//! Messages about a place in a layout.

use ohmic_base::Severity;

use crate::layout::Point;

/// What is wrong with a layout, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// Whether the netlist can still be used.
    pub severity: Severity,
    /// What is wrong, in one sentence.
    pub message: String,
    /// Where, in micrometres.
    pub place: Option<[f64; 2]>,
}

impl Problem {
    /// The place is in units of the file until [`in_micrometres`](Self::in_micrometres).
    pub(crate) fn error(message: impl Into<String>, place: Option<Point>) -> Self {
        Self::new(Severity::Error, message.into(), place)
    }

    pub(crate) fn warning(message: impl Into<String>, place: Option<Point>) -> Self {
        Self::new(Severity::Warning, message.into(), place)
    }

    fn new(severity: Severity, message: String, place: Option<Point>) -> Self {
        Self { severity, message, place: place.map(|at| at.map(|value| value as f64)) }
    }

    pub(crate) fn in_micrometres(mut self, unit: f64) -> Self {
        self.place = self.place.map(|at| at.map(|value| value * unit * 1e6));
        self
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some([x, y]) = self.place {
            write!(f, "at ({x:.3}, {y:.3}) um: ")?;
        }
        f.write_str(&self.message)
    }
}
