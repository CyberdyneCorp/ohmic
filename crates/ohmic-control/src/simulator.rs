//! What a script needs from the simulator.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ohmic_base::Dialect;
use ohmic_device::ModelCard;
use ohmic_results::{Table, Work};

use crate::lexer::Line;
use crate::pausing::Pausing;
use crate::write_access::WriteAccess;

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
    /// The time at which a transient analysis waits for [`Simulator::resume`].
    pub waits_at: Option<f64>,
    /// Whether the first table goes on with the results of the analysis that waited.
    pub continues: bool,
    /// What the run took.
    pub usage: Usage,
}

/// How much a run took, for `rusage`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    /// The time of its analyses.
    pub seconds: f64,
    /// The work of its transient analyses.
    pub work: Work,
    /// The number of unknowns of the circuit.
    pub equations: usize,
    /// The temperature of the circuit and that of its models, in degrees Celsius.
    pub temperatures: [f64; 2],
}

impl Outcome {
    /// A run that gave nothing but an error.
    #[must_use]
    pub fn failed(error: impl Into<String>) -> Self {
        Self { error: Some(error.into()), ..Self::default() }
    }
}

/// An element of a circuit, for the tables of `show` and `showmod`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceInfo {
    /// Its name with the path of its subcircuit, as in `x1.r2`.
    pub name: String,
    /// Its model.
    pub model: Option<Arc<ModelCard>>,
}

/// What a script can turn on or off with a variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Switch {
    /// `notrnoise`: the noise sources `trnoise` are silent.
    NoNoiseOverTime,
    /// `enable_noisy_r`: resistors whose value is an expression have noise.
    NoisyExpressions,
}

/// A circuit that scripts can simulate and change. Every error is a sentence.
pub trait Simulator {
    /// The title of the circuit.
    fn title(&self) -> String;

    /// The files that the circuit was read from. Scripts cannot overwrite them.
    fn files(&self) -> Vec<PathBuf>;

    /// Adds a file that the script has read by itself.
    fn protect(&mut self, _file: &Path) {}

    /// The netlist, line by line.
    fn listing(&self) -> Vec<String>;

    /// Values that the netlist gives to scripts with `.csparam`.
    fn constants(&mut self) -> Vec<(String, f64)>;

    /// Runs the analyses that the netlist asks for.
    fn run_netlist(&mut self) -> Outcome;

    /// Runs one analysis, written as in a netlist but without the full stop:
    /// `tran 1n 1u`.
    fn analyze(&mut self, statement: &str) -> Outcome;

    /// Chooses where the analyses pause from now on. A simulator that cannot do that runs them to
    /// their end.
    fn pause_at(&mut self, _pausing: Pausing) {}

    /// Measures the currents through these elements in the analyses from now on, for `save i(r1)`.
    /// The results of voltage sources and inductors have theirs anyway.
    fn measure(&mut self, _elements: &[String]) {}

    /// Whether an analysis waits for [`resume`](Self::resume). A change of the circuit can end it.
    fn is_waiting(&self) -> bool {
        false
    }

    /// Goes on with the analysis that paused, and with those after it.
    fn resume(&mut self) -> Outcome {
        Outcome::failed("there is no analysis to go on with")
    }

    /// The bytes of a file with which another process can go on with the analysis that waits.
    fn write_snapshot(&mut self) -> Result<Vec<u8>, String> {
        Err("this simulator does not write snapshots".to_owned())
    }

    /// Reads an analysis of the current circuit from such a file, for [`resume`](Self::resume).
    fn read_snapshot(&mut self, _file: &mut dyn Read) -> Result<(), String> {
        Err("this simulator does not read snapshots".to_owned())
    }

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

    /// Changes all numbers of a model that a file gives. Returns what there is to say about
    /// those without an effect.
    fn alter_model_from(&mut self, _model: &str, _file: &Path) -> Result<Vec<String>, String> {
        Err("this simulator does not take models from files".to_owned())
    }

    /// Turns something on or off for all circuits from now on.
    fn switch(&mut self, _switch: Switch, _is_on: bool) {}

    /// Changes a `.param`. It takes effect at the next [`reset`](Self::reset).
    fn alter_parameter(&mut self, name: &str, value: f64) -> Result<(), String>;

    /// Changes a parameter in every instance of a subcircuit, at the next
    /// [`reset`](Self::reset).
    fn alter_subcircuit(&mut self, name: &str, parameter: &str, value: f64) -> Result<(), String>;

    /// Changes a simulator option such as `reltol`. Returns what there is to say about one that
    /// has no effect.
    fn set_option(&mut self, name: &str, value: Option<&str>) -> Result<Option<String>, String>;

    /// Builds the circuit again from the netlist, without the changes made by
    /// [`alter`](Self::alter), [`alter_model`](Self::alter_model) and
    /// [`set_option`](Self::set_option). Random functions such as `agauss` take
    /// new values.
    fn reset(&mut self) -> Result<(), String>;

    /// Chooses the seed of the random functions. It counts from the next time
    /// that a circuit is built from its netlist.
    fn set_seed(&mut self, seed: u64);

    /// Numbers that the netlist gives: those of the function of a source, such
    /// as `pulse`, or the parameter of a model.
    fn written(&mut self, name: &str, parameter: &str) -> Option<Vec<f64>>;

    /// A quantity of a device, such as `gm`, at every point of the last
    /// operating point, DC or transient results.
    fn device(&mut self, device: &str, quantity: &str) -> Result<Vec<f64>, String>;

    /// Several quantities of several devices at the last point of these results. `None` stands
    /// for one that a device does not have.
    fn device_values(
        &mut self,
        _wanted: &[(String, Vec<String>)],
    ) -> Result<Vec<Vec<Option<f64>>>, String> {
        Err("this simulator does not list the values of devices".to_owned())
    }

    /// All elements of the circuit.
    fn devices(&mut self) -> Result<Vec<DeviceInfo>, String> {
        Err("this simulator does not list its devices".to_owned())
    }

    /// Takes what the models of devices have written since the last call, such as with
    /// `$strobe` in Verilog-A.
    fn take_texts(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Where the files are that models write from now on.
    fn set_directory(&mut self, _directory: &Path) {}

    /// Where models may write files, besides those of the circuits, which stay as they are.
    fn set_write_access(&mut self, _access: &WriteAccess) {}

    /// Takes the warnings about results computed since the last call.
    fn take_warnings(&mut self) -> Vec<String>;

    /// Takes what is good to know about circuits loaded since the last call, such as which
    /// Verilog-A source was read in the place of a compiled model.
    fn take_notes(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Takes the tests in the circuit that have failed, such as assertions. It is asked after
    /// [`Simulator::take_warnings`]. The script then counts as failed, but goes on.
    fn take_failures(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// The dialect of the netlists that are loaded from now on.
    fn set_dialect(&mut self, dialect: Dialect);

    /// Takes the Verilog-A sources of the compiled models in a line with `osdi` or `pre_osdi`
    /// for the netlists that are loaded later. Returns what there is to warn of.
    fn add_models(&mut self, _line: &Line) -> Vec<String> {
        Vec::new()
    }

    /// Reads the circuit in a file, which becomes the current one. Returns its
    /// script.
    fn load(&mut self, path: &Path) -> Result<Vec<Line>, String>;

    /// The same for the text of a netlist. Files that it includes are looked
    /// for beside `path`.
    fn load_text(&mut self, path: &Path, text: String) -> Result<Vec<Line>, String>;

    /// Builds a new circuit from the netlist of the current one, as
    /// [`reset`](Self::reset) does.
    fn copy_circuit(&mut self) -> Result<(), String>;

    /// The titles of all circuits, the newest first, and the place of the
    /// current one.
    fn circuits(&self) -> (Vec<String>, usize);

    /// Makes another circuit the current one, counted from 0 for the newest.
    fn choose_circuit(&mut self, index: usize) -> Result<(), String>;

    /// Removes the current circuit. The newest one of the others takes its place.
    fn remove_circuit(&mut self) -> Result<(), String>;
}

/// Where the output of a script goes.
pub trait Console {
    /// Shows text that ends in a line break or continues on the same line.
    fn output(&mut self, text: &str);

    /// Shows a message about something that failed.
    fn error(&mut self, message: &str);

    /// Shows a message about something that may not be as wanted.
    fn warning(&mut self, message: &str);

    /// Shows something that is good to know but no reason to worry.
    fn note(&mut self, message: &str) {
        self.output(&format!("note: {message}\n"));
    }
}
