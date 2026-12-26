//! What a script needs from the simulator.

use std::path::{Path, PathBuf};

use ohmic_results::Table;

use crate::lexer::Line;

/// The results of a run.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// The tables, in the order they were computed. After an error these are
    /// the results up to it.
    pub tables: Vec<Table>,
    /// Why the run stopped early.
    pub error: Option<String>,
    /// Step, start and stop time of the last transient analysis.
    pub transient: Option<[f64; 3]>,
}

impl Outcome {
    /// A run that gave nothing but an error.
    #[must_use]
    pub fn failed(error: impl Into<String>) -> Self {
        Self { error: Some(error.into()), ..Self::default() }
    }
}

/// A circuit that scripts can simulate and change. Every error is a sentence.
pub trait Simulator {
    /// The title of the circuit.
    fn title(&self) -> String;

    /// The files that the circuit was read from. Scripts cannot overwrite them.
    fn files(&self) -> Vec<PathBuf>;

    /// The netlist, line by line.
    fn listing(&self) -> Vec<String>;

    /// Values that the netlist gives to scripts with `.csparam`.
    fn constants(&mut self) -> Vec<(String, f64)>;

    /// Runs the analyses that the netlist asks for.
    fn run_netlist(&mut self) -> Outcome;

    /// Runs one analysis, written as in a netlist but without the full stop:
    /// `tran 1n 1u`.
    fn analyze(&mut self, statement: &str) -> Outcome;

    /// Changes a parameter of a device. Without a parameter its main value
    /// changes. Several values are the numbers of a waveform such as `pulse`.
    fn alter(
        &mut self,
        device: &str,
        parameter: Option<&str>,
        values: &[f64],
    ) -> Result<(), String>;

    /// Changes a parameter of a model.
    fn alter_model(&mut self, model: &str, parameter: &str, value: f64) -> Result<(), String>;

    /// Changes a `.param`. It takes effect at the next [`reset`](Self::reset).
    fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String>;

    /// Changes a parameter in every instance of a subcircuit, at the next
    /// [`reset`](Self::reset).
    fn alter_subcircuit(&mut self, name: &str, parameter: &str, value: f64) -> Result<(), String>;

    /// Changes a simulator option such as `reltol`.
    fn set_option(&mut self, name: &str, value: Option<&str>) -> Result<(), String>;

    /// Builds the circuit again from the netlist, without the changes made by
    /// [`alter`](Self::alter), [`alter_model`](Self::alter_model) and
    /// [`set_option`](Self::set_option).
    fn reset(&mut self) -> Result<(), String>;

    /// A quantity of a device, such as `gm`, at every point of the last
    /// operating point, DC or transient results.
    fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String>;

    /// Takes the warnings about results computed since the last call.
    fn take_warnings(&mut self) -> Vec<String>;

    /// Replaces the circuit by the one in a file. Returns its script.
    fn load(&mut self, path: &Path) -> Result<Vec<Line>, String>;
}

/// Where the output of a script goes.
pub trait Console {
    /// Shows text that ends in a line break or continues on the same line.
    fn output(&mut self, text: &str);

    /// Shows a message about something that failed.
    fn error(&mut self, message: &str);

    /// Shows a message about something that may not be as wanted.
    fn warning(&mut self, message: &str);
}
