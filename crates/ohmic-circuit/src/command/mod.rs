//! Statements that start with a dot, other than definitions.

mod additions;
mod analysis;
mod conversion;
mod currents;
mod envelope;
mod output;
mod periodic;
mod pull;
mod settings;
mod small_signal;
mod step;
mod stress;
mod sweep;

use std::collections::HashMap;
use std::sync::Arc;

use ohmic_base::{Diagnostic, Dialect, Span, Unknown};
use ohmic_device::{AnalysisSpec, Area};
use ohmic_syntax::{Command, Statement, Value};

pub(crate) use additions::Additions;

use stress::AreaDraft;

use crate::args::Flat;
use crate::code;
use crate::derived::Derived;
use crate::elaborate::Elaborator;
use crate::request::{FourierRequest, Save, Step, Sweep};
use crate::scope::ScopeId;

/// What the netlist asks for besides its elements.
#[derive(Default)]
pub(crate) struct Requests {
    pub(crate) title: Option<String>,
    pub(crate) nodesets: Vec<(Unknown, f64)>,
    pub(crate) initial_conditions: Vec<(Unknown, f64)>,
    /// Where the first `.ic` is.
    initial_voltages: Option<Span>,
    pub(crate) analyses: Vec<AnalysisSpec>,
    pub(crate) measures: Vec<(String, Span)>,
    /// `.option autostop`.
    pub(crate) stops_when_measured: bool,
    /// Where `.option savecurrents` is.
    pub(crate) current_option: Option<Span>,
    /// `.option seedinfo` and `acct`.
    pub(crate) shows_seed: bool,
    pub(crate) shows_usage: bool,
    /// How often the rating of a device is reported.
    pub(crate) most_warnings: Option<usize>,
    /// `.losses`, with the time from which and up to which energy counts.
    pub(crate) losses: Option<[Option<f64>; 2]>,
    /// The curves of `.soa`, by the full name of the model, and what is read of them so far.
    pub(crate) areas: HashMap<String, Arc<Area>>,
    area_drafts: HashMap<String, AreaDraft>,
    pub(crate) saves: Vec<Save>,
    /// What saves and `.four` show besides unknowns.
    pub(crate) derived: Vec<Derived>,
    pub(crate) fourier: Vec<FourierRequest>,
    pub(crate) steps: Vec<Step>,
    pub(crate) sweeps: Vec<Sweep>,
    /// `.data` blocks of HSPICE.
    tables: sweep::Tables,
    /// The first `.ac`, whose frequencies `.noise` can take.
    ac: Option<(ScopeId, Arc<Command>)>,
    /// Analyses that `.print` and `.four` rely on, and where they say so.
    needs: Vec<(&'static str, Span)>,
    /// Statements that wait until every node and element is known.
    waiting: Vec<(ScopeId, Arc<Command>)>,
}

/// Statements of SPICE and its relatives that ask for something this program
/// cannot do. Running the rest would leave the request unanswered.
const UNSUPPORTED: [&str; 10] =
    ["fourier", "fft", "mc", "wcase", "data", "alter", "del", "lin", "ako", "savebias"];

/// Statements that only affect how results are shown.
const COSMETIC: [&str; 3] = ["width", "backanno", "wave"];

/// Statements of HSPICE that hide a part of the netlist from its listing.
const LISTING: [&str; 4] = ["protect", "prot", "unprotect", "unprot"];

/// How to keep the statements of a schematic out of its subcircuit.
const ONLY_TOPLEVEL: &str = "move it out of the `.subckt`; if Xschem wrote this netlist, set \
                             `only_toplevel=true` in the code symbol that has the statement";

/// The analyses that a `.meas` can name.
const MEASURED: [&str; 9] = ["op", "dc", "ac", "tran", "noise", "tf", "sens", "pz", "sp"];
/// Those with several tables, whose names begin alike, such as `pssinfo`.
const MEASURED_TABLES: [&str; 11] =
    ["disto", "stb", "pss", "hb", "pnoise", "pac", "pxf", "loadpull", "env", "losses", "ratings"];

/// Whether a `.meas` can start with this word, and its name comes second.
pub(crate) fn is_measured(word: &str) -> bool {
    MEASURED.contains(&word) || MEASURED_TABLES.iter().any(|name| word.starts_with(name))
}

impl Requests {
    /// The statements that wait until every node is known.
    pub(crate) fn waiting(&self) -> &[(ScopeId, Arc<Command>)] {
        &self.waiting
    }
}

impl Elaborator {
    /// Takes note of a statement, or reports that it is not known.
    pub(crate) fn command(&mut self, scope: ScopeId, command: &Command) {
        let name = command.name.text.as_str();
        if self.scopes.dialect == Dialect::Hspice && LISTING.contains(&name) {
            return;
        }
        let is_main = self.scopes[scope].caller.is_none();
        match name {
            "ic" | "nodeset" => {}
            // These were read before the elements.
            "options" | "option" | "opt" | "temp" | "global" | "losses" | "ratings" if is_main => {
                return;
            }
            "op" | "dc" | "tran" | "ac" | "noise" | "meas" | "measure" | "save" | "print"
            | "plot" | "probe" | "four" | "step" | "title" => {}
            "tf" | "sens" | "pz" | "sp" | "disto" | "stb" | "pss" | "hb" | "pnoise"
            | "loadpull" | "pac" | "pxf" | "env" => {}
            "options" | "option" | "opt" | "temp" | "global" | "losses" | "ratings" | "soa" => {}
            "data" if self.scopes.dialect == Dialect::Hspice => {}
            _ if UNSUPPORTED.contains(&name) => {
                let message = format!("`.{name}` is not supported");
                return self.scopes.error(code::UNSUPPORTED_COMMAND, message, command.name.span);
            }
            _ if COSMETIC.contains(&name) => {
                let message = format!("`.{name}` has no effect");
                return self.scopes.warn(code::COMMAND_IGNORED, message, command.name.span);
            }
            _ => {
                let message = format!("there is no statement `.{name}`");
                return self.scopes.error(code::UNKNOWN_COMMAND, message, command.name.span);
            }
        }
        if !is_main && !matches!(name, "ic" | "nodeset" | "save" | "print" | "plot" | "soa") {
            let message = format!("`.{name}` belongs in the main circuit, not in a subcircuit");
            let error = Diagnostic::error(code::BAD_COMMAND, message, command.name.span);
            return self.scopes.reports.push(error.with_help(ONLY_TOPLEVEL));
        }
        self.requests.waiting.push((scope, Arc::new(command.clone())));
    }

    /// Carries out the statements that waited for the elements.
    pub(crate) fn check_requests(&mut self) {
        let waiting = std::mem::take(&mut self.requests.waiting);
        self.read_tables(waiting.iter().map(|(scope, command)| (*scope, &**command)));
        self.requests.ac = waiting.iter().find(|(_, command)| command.name.text == "ac").cloned();
        for (scope, command) in waiting {
            // `None` means that an error was reported.
            let _ = match command.name.text.as_str() {
                "ic" | "nodeset" => self.initial_voltages(scope, &command),
                "op" | "dc" | "tran" | "ac" | "noise" => self.analysis(scope, &command),
                "tf" | "sens" | "pz" | "sp" | "disto" | "stb" => self.small_signal(scope, &command),
                "pss" | "hb" | "pnoise" | "pac" | "pxf" | "loadpull" | "env" => {
                    self.periodic(scope, &command)
                }
                "step" => self.step(scope, &command),
                "data" => Some(()),
                "probe" => {
                    self.probe_command(&command);
                    Some(())
                }
                "four" => self.fourier(scope, &command),
                "save" | "print" | "plot" => self.save(scope, &command),
                "soa" => self.operating_area(scope, &command),
                "title" => {
                    self.requests.title = Some(command.text.clone());
                    Some(())
                }
                _ => {
                    self.measure_names(&command.text, command.text_span);
                    self.requests.measures.push((command.text.clone(), command.text_span));
                    Some(())
                }
            };
        }
        self.finish_areas();
        self.check_stress();
        self.save_currents();
        self.save_probes();
        self.check_sweeps();
        self.complete_measures();
        self.warn_of_initial_voltages();
        self.check_needs();
    }

    /// `.probe`. In other programs it says what to write into a file, where everything is here.
    /// KiCad writes that of ngspice, also for models in the language of another program.
    fn probe_command(&mut self, command: &Command) {
        if self.scopes.dialect.is_ngspice() || self.is_from_kicad {
            return self.probe_results(&command.text, command.text_span);
        }
        let message = "`.probe` has no effect";
        self.scopes.warn(code::COMMAND_IGNORED, message, command.name.span);
    }

    /// Adds the analysis that `LTspice` and HSPICE let a `.meas` leave out: the
    /// last one of the netlist.
    fn complete_measures(&mut self) {
        if !matches!(self.scopes.dialect, Dialect::Ltspice | Dialect::Hspice) {
            return;
        }
        let Some(last) = self.requests.analyses.last() else { return };
        for (text, _) in &mut self.requests.measures {
            let first = text.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
            if !is_measured(&first) {
                *text = format!("{} {text}", last.name());
            }
        }
    }

    /// `PSpice` and HSPICE hold the voltages of `.ic` in every operating point,
    /// but here only a transient analysis does.
    fn warn_of_initial_voltages(&mut self) {
        let holds = matches!(self.scopes.dialect, Dialect::Pspice | Dialect::Hspice);
        let is_other = |analysis: &&AnalysisSpec| {
            !matches!(analysis.name(), "tran" | "dc" | "disto" | "pss" | "pnoise")
        };
        let analyses = &self.requests.analyses;
        // Without a statement the operating point is computed.
        let other = if analyses.is_empty() {
            "op"
        } else if let Some(other) = analyses.iter().find(is_other) {
            other.name()
        } else {
            return;
        };
        if let Some(span) = self.requests.initial_voltages.filter(|_| holds) {
            let message = format!("`.ic` only acts in `.tran`, and not in `.{other}` as it should");
            self.scopes.warn(code::COMMAND_IGNORED, message, span);
        }
    }

    /// `.ic v(a)=1 v(b)=2` and `.nodeset` with the same form.
    fn initial_voltages(&mut self, scope: ScopeId, command: &Command) -> Option<()> {
        let flat = Flat::new(&command.args);
        if flat.assigned.is_empty() || flat.positional.len() > 0 {
            return self.bad_command(command, "v(node)=value ...");
        }
        let is_altered = self.scopes.changes.alteration > 0;
        for (key, values) in flat.assigned {
            let ("v", [node], [value]) = (key.name.text.as_str(), &key.arguments[..], values)
            else {
                return self.bad_command(command, "v(node)=value ...");
            };
            let Some(value) = self.scopes.number(scope, value) else { continue };
            match self.locate(scope, &node.text) {
                Ok(Unknown::GROUND) => {
                    if value != 0.0 {
                        let message = "ground is always at 0 V";
                        self.scopes.error(code::BAD_VALUE, message, node.span);
                    }
                }
                Ok(unknown) => {
                    let known = if command.name.text == "ic" {
                        self.requests.initial_voltages.get_or_insert(command.name.span);
                        &mut self.requests.initial_conditions
                    } else {
                        &mut self.requests.nodesets
                    };
                    let count = known.len();
                    known.retain(|(node, _)| *node != unknown);
                    let is_repeated = known.len() < count;
                    known.push((unknown, value));
                    if is_repeated && !is_altered {
                        let message =
                            format!("`v({})` is given again; the last value counts", node.text);
                        self.scopes.warn(code::REPEATED_PARAMETER, message, node.span);
                    }
                }
                Err(_) => {
                    let message = format!("there is no node `{}`; this has no effect", node.text);
                    self.scopes.warn(code::UNKNOWN_INITIAL_NODE, message, node.span);
                }
            }
        }
        Some(())
    }

    /// Step and stop time of the first `.tran`, or else of the first `.env`. Waveform defaults use
    /// them.
    pub(crate) fn transient_times(
        &mut self,
        scope: ScopeId,
        active: &[&Statement],
    ) -> Option<(f64, f64)> {
        let commands = active.iter().filter_map(|statement| match statement {
            Statement::Command(command) if command.name.text == "tran" => Some(command),
            _ => None,
        });
        let found =
            commands.into_iter().find_map(|command| match self.transient(scope, command)? {
                AnalysisSpec::Tran { step, stop, .. } => Some((step, stop)),
                _ => None,
            });
        found.or_else(|| {
            let commands = active.iter().filter_map(|statement| match statement {
                Statement::Command(command) if command.name.text == "env" => Some(command),
                _ => None,
            });
            commands.into_iter().find_map(|command| self.envelope_times(scope, command))
        })
    }

    /// Reports the same as [`bad_command`](Self::bad_command), for any kind of answer.
    fn refuse<T>(&mut self, command: &Command, usage: &str) -> Option<T> {
        self.bad_command(command, usage)?;
        None
    }

    /// Reports a statement that does not have its expected form.
    fn bad_command(&mut self, command: &Command, usage: &str) -> Option<()> {
        let name = &command.name.text;
        let message = format!("expected `.{name} {usage}`");
        self.scopes.error(code::BAD_COMMAND, message, command.name.span);
        None
    }

    /// Reports arguments that are left over.
    fn no_more(&mut self, flat: &Flat<'_>) -> Option<()> {
        let value = flat.positional.peek(0).map(Value::span);
        let assigned = flat.assigned.first().map(|(key, _)| key.name.span);
        let Some(span) = value.or(assigned) else { return Some(()) };
        self.scopes.error(code::TRAILING_TEXT, "this argument is not expected", span);
        None
    }
}
