//! A circuit that was read from a netlist. It never changes.

use std::path::PathBuf;
use std::sync::Arc;

use ohmic_base::CancelToken;
use ohmic_session::{Dialect, LoadContext, Loaded, Session, Variation, decode};

use crate::failure::{Failure, Outcome, Status};
use crate::inputs::{Inputs, of_environment};
use crate::messages::{Message, Messages, netlist_error};
use crate::request::{self, Analyses};
use crate::texts::Texts;
use crate::work::Watch;

/// The name in messages of a text without a path.
const NO_PATH: &str = "<netlist>";

/// The codes of warnings that statements such as `.meas` and `.print` name an analysis that is not
/// there. Whoever asks for other analyses knows that.
const WANTS_ANALYSIS: [&str; 2] = ["W0704", "W0901"];

pub(crate) struct Circuit {
    pub(crate) session: Arc<Session>,
    /// Everything said about the netlist so far.
    pub(crate) found: Arc<Vec<Message>>,
    /// The files that it was read from.
    pub(crate) files: Arc<Inputs>,
    pub(crate) texts: Texts,
    /// The values of all `.param` statements, by name.
    pub(crate) parameters: Vec<(String, f64)>,
    pub(crate) analyses: Vec<&'static str>,
}

/// Where a netlist comes from.
pub(crate) enum Source {
    Text(String),
    File(PathBuf),
}

/// How to read it.
#[derive(Default)]
pub(crate) struct Loading {
    pub(crate) path: Option<String>,
    pub(crate) dialect: Option<String>,
    pub(crate) parameters: Vec<(String, f64)>,
    pub(crate) watch: Watch,
}

/// A circuit or the reason for having none, and what there is to say in both cases.
pub(crate) type Made = (Outcome<Circuit>, Messages);

/// A failure without messages about the text.
fn refused(failure: Failure) -> Made {
    (Err(failure), Messages::default())
}

/// Reads and compiles a netlist.
pub(crate) fn load(source: Source, loading: Loading) -> Made {
    try_load(source, loading).unwrap_or_else(refused)
}

fn try_load(source: Source, loading: Loading) -> Outcome<Made> {
    let given = request::parameters(&loading.parameters)?;
    let dialect = loading.dialect.as_deref().map(str::parse::<Dialect>).transpose();
    let dialect = dialect.map_err(Failure::argument)?;
    let cancel = CancelToken::default();
    let files = Arc::new(Inputs::default());
    let context = LoadContext {
        files: Arc::clone(&files) as _,
        dialect,
        cancel: cancel.clone(),
        shows_statistics: false,
        variable: of_environment,
        ..LoadContext::default()
    };
    let path = loading.path.map(PathBuf::from);
    let work = || {
        let (path, text) = match source {
            Source::Text(text) => (path.unwrap_or_else(|| NO_PATH.into()), text),
            Source::File(file) => {
                let bytes = std::fs::read(&file).map_err(|error| {
                    let message = format!("cannot read `{}`: {error}", file.display());
                    Failure::new(Status::File, message)
                })?;
                (file, decode(bytes))
            }
        };
        files.add(&path);
        let (session, loaded) = Session::parse_in(path, text, &given, context);
        Ok(accepted(session, &loaded, &files, &[], &cancel))
    };
    loading.watch.run(&cancel, work)
}

/// The circuit, unless there are errors. Warnings with one of the codes in `quiet` are left out. This
/// reads the expressions of measurements, so it belongs on a thread of ours with its large stack.
fn accepted(
    session: Option<Session>,
    loaded: &Loaded,
    files: &Arc<Inputs>,
    quiet: &[&str],
    cancel: &CancelToken,
) -> Made {
    let mut found = loaded.diagnostics.clone();
    found.extend(session.iter().flat_map(Session::check_measures));
    let mut found = Message::all(&found, &loaded.sources);
    found.retain(|message| message.is_error() || !quiet.contains(&message.code));
    let circuit = match session {
        _ if cancel.check().is_err() => Err(Failure::stopped()),
        Some(session) if !found.iter().any(Message::is_error) => {
            Ok(Circuit::new(session, Arc::new(found.clone()), Arc::clone(files)))
        }
        _ => Err(netlist_error(&found)),
    };
    (circuit, Messages::new(found))
}

impl Circuit {
    fn new(session: Session, found: Arc<Vec<Message>>, files: Arc<Inputs>) -> Self {
        let deck = session.deck();
        let values = deck.parameters.iter().map(|(name, value)| (name.clone(), *value));
        let mut parameters: Vec<(String, f64)> = values.collect();
        parameters.sort_by(|a, b| a.0.cmp(&b.0));
        let analyses = session.analysis_names();
        Self {
            found,
            files,
            texts: Texts::default(),
            parameters,
            analyses,
            session: Arc::new(session),
        }
    }

    /// This circuit with other values.
    pub(crate) fn with_values(&self, values: &[(String, f64)]) -> Made {
        request::point(values)
            .and_then(|values| self.changed(&values, None, &Watch::default()))
            .unwrap_or_else(refused)
    }

    /// This circuit with these analyses in place of those of the netlist.
    pub(crate) fn with_analyses(&self, statements: &str) -> Made {
        let statements = match Analyses::new(Some(statements)) {
            Ok(Analyses::Written(statements)) => statements,
            Ok(Analyses::Named(names)) if names.iter().all(|name| name == "op") => {
                vec![".op".to_owned()]
            }
            Ok(Analyses::Named(names)) => {
                return refused(Failure::argument(format!(
                    "`{}` needs its arguments here, as in `tran 1u 1m`",
                    names.join("`, `")
                )));
            }
            Err(failure) => return refused(failure),
        };
        self.written(&statements, &Watch::default()).unwrap_or_else(refused)
    }

    fn written(&self, statements: &[String], watch: &Watch) -> Outcome<Made> {
        let (circuit, mut messages) =
            self.changed(&Variation::default(), Some(statements), watch)?;
        if !self.session.deck().alterations.is_empty() {
            let text = "the `.alter` blocks have no effect on analyses that are not in the netlist";
            messages.list.push(Message::of_result(text.to_owned()));
        }
        Ok((circuit, messages))
    }

    fn changed(
        &self,
        values: &Variation,
        statements: Option<&[String]>,
        watch: &Watch,
    ) -> Outcome<Made> {
        // `op` is an analysis of every netlist, so this looks at the names of parameters alone.
        self.session.check_request(std::slice::from_ref(values), &["op".to_owned()])?;
        let cancel = CancelToken::default();
        let session = &self.session;
        let alter = |mut session: Session| {
            values.devices.iter().try_for_each(|setting| session.alter(setting))?;
            Ok(session)
        };
        if values.parameters.is_empty() && statements.is_none() {
            let session = watch.run(&cancel, || Ok(alter(Session::clone(session))?))?;
            let circuit = Self::new(session, Arc::clone(&self.found), Arc::clone(&self.files));
            return Ok((Ok(circuit), Messages::new(self.found.to_vec())));
        }
        let is_error =
            |found: &ohmic_base::Diagnostic| found.severity == ohmic_base::Severity::Error;
        let quiet = if statements.is_some() { &WANTS_ANALYSIS[..] } else { &[] };
        watch.run(&cancel, || {
            let (session, loaded) = session.reload(&values.parameters, statements, &cancel);
            let session = match session.and_then(alter) {
                // Not the text, but the change of a device.
                Err(error) if !loaded.diagnostics.iter().any(is_error) => return Err(error.into()),
                session => session.ok(),
            };
            Ok(accepted(session, &loaded, &self.files, quiet, &cancel))
        })
    }

    /// What to run: a session, the names of its analyses, where none means all, and what is new to
    /// say about the netlist.
    pub(crate) fn chosen(&self, analyses: Option<&str>, watch: &Watch) -> Outcome<Chosen> {
        match Analyses::new(analyses)? {
            Analyses::Named(names) => {
                Ok(Chosen { session: Arc::clone(&self.session), names, found: Vec::new() })
            }
            Analyses::Written(statements) => {
                let (circuit, messages) = self.written(&statements, watch)?;
                let mut found = messages.list;
                found.retain(|message| !self.found.contains(message));
                Ok(Chosen { session: circuit?.session, names: Vec::new(), found })
            }
        }
    }
}

/// See [`Circuit::chosen`].
pub(crate) struct Chosen {
    pub(crate) session: Arc<Session>,
    pub(crate) names: Vec<String>,
    pub(crate) found: Vec<Message>,
}
