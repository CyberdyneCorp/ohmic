//! Commands that read and write files or start programs.

use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ohmic_results::{Quantity, RawEncoding, RawWriter, read_raw, write_touchstone};
use ohmic_session::replay;

use super::{Done, Flow, Interpreter, MAX_SOURCES};
use crate::lexer::{Line, Place, unquoted};
use crate::number::scientific;
use crate::plot::{Plot, stored_name};
use crate::tree::Script;
use crate::value::Vector;
use crate::variables::Setting;
use crate::{WriteAccess, is_one_of};

/// First line of files that hold a script and no circuit.
const SCRIPT_MARK: &str = "*ng_script";

impl Interpreter<'_> {
    pub(super) fn file_command(&mut self, keyword: &str, text: &str) -> Option<Done> {
        Some(match keyword {
            "write" => self.write_raw(text),
            "wrnodev" => self.write_nodes(text),
            "wrdata" => self.write_data(text),
            "load" => self.load_raw(text),
            "snsave" => self.save_snapshot(text),
            "snload" => self.load_snapshot(text),
            "cd" => self.change_directory(text),
            "getcwd" => {
                let path = std::env::current_dir().unwrap_or_default().join(&self.directory);
                self.print(&format!("Current directory: {}\n", path.display()));
                Ok(())
            }
            "wrs2p" => self.write_two_port(text),
            "listing" => {
                let mut list = String::new();
                for (at, line) in self.simulator.listing().iter().enumerate() {
                    let _ = writeln!(list, "{:>6} : {line}", at + 1);
                }
                self.print(&list);
                Ok(())
            }
            "rusage" => self.show_usage(text),
            "shell" | "system" => self.start(text),
            _ => {
                let first = keyword.strip_prefix('!')?;
                self.start(format!("{first} {text}").trim())
            }
        })
    }

    /// Starts a program, if the user allowed it.
    fn start(&mut self, text: &str) -> Done {
        if !self.permissions.programs {
            return Err(format!(
                "`{text}` was not started: scripts may start programs only with `--allow-shell`"
            ));
        }
        let mut command = std::process::Command::new("sh");
        command.arg("-c").arg(text);
        if !self.directory.as_os_str().is_empty() {
            command.current_dir(&self.directory);
        }
        let output = command.output().map_err(|error| format!("cannot start `{text}`: {error}"))?;
        let code = output.status.code().map_or(-1.0, f64::from);
        self.variables.insert("shellstatus".to_owned(), Setting::Number(code));
        self.print(&String::from_utf8_lossy(&output.stdout));
        let errors = String::from_utf8_lossy(&output.stderr);
        if !errors.trim().is_empty() {
            self.warn(errors.trim());
        }
        if output.status.success() {
            Ok(())
        } else {
            Err(format!("`{text}` ended with {}", output.status))
        }
    }

    /// `wrnodev file`: the last voltages of the current plot as initial conditions for a netlist.
    fn write_nodes(&mut self, text: &str) -> Done {
        let name = unquoted(text);
        if name.is_empty() {
            return Err("name the file to write, as in `wrnodev start.txt`".to_owned());
        }
        let plot = self.plots.current();
        let is_transient = plot.kind.starts_with("Transient Analysis");
        if !is_transient && !plot.kind.starts_with("Operating Point") {
            return Err(format!("`wrnodev` needs `op` or `tran`, not `{}`", plot.kind));
        }
        let last = |vector: &Vector| vector.data.extended(vector.len()).re;
        let time = plot.scale().filter(|_| is_transient).map_or(0.0, last);
        let mut lines = format!("* {}\n* Node voltages at {time} s\n", plot.title);
        // An internal node cannot be named in a netlist.
        let is_node = |vector: &&Vector| {
            vector.quantity == Quantity::Voltage && !vector.name.contains('#') && vector.len() > 0
        };
        for vector in plot.vectors.iter().filter(is_node) {
            let _ = writeln!(lines, ".ic v({}) = {:e}", vector.name, last(vector));
        }
        self.write_text(name, &lines, false)
    }

    /// The place of a file, relative to the present directory.
    pub(super) fn path(&self, name: &str) -> PathBuf {
        self.directory.join(name)
    }

    /// Opens a file for writing, if the script may do so. Files of the netlist stay as they are,
    /// but not those that the script has written itself, as for a circuit in a loop.
    fn create(&mut self, name: &str, append: bool) -> Result<File, String> {
        let path = self.path(name);
        let is_own = is_one_of(&path, &self.written);
        let mut access = self.permissions.writes.clone();
        if !is_own {
            access = access.except(self.simulator.files());
        }
        let file = access.open(&path, append);
        let file = file.map_err(|error| format!("cannot write `{name}`: {error}"))?;
        if !is_own {
            self.written.push(path);
        }
        Ok(file)
    }

    /// Writes the output of a command after `>`.
    pub(super) fn redirect_to(&mut self, name: &str, text: &str, append: bool) -> Done {
        if self.is_set("noclobber") && self.path(name).exists() {
            return Err(format!("`{name}` exists, and `set noclobber` protects it"));
        }
        self.write_text(name, text, append)
    }

    /// Where `set measoutfile` puts the results of `.meas` in the netlist, and which files may be
    /// written. The analyses of the netlist run after the script, so the caller writes them.
    pub fn measure_file(&self) -> Option<(WriteAccess, PathBuf)> {
        let Setting::Text(name) = self.variables.get("measoutfile")? else { return None };
        Some((self.permissions.writes.clone().except(self.simulator.files()), self.path(name)))
    }

    pub(super) fn write_text(&mut self, name: &str, text: &str, append: bool) -> Done {
        let mut file = self.create(name, append)?;
        file.write_all(text.as_bytes()).map_err(|error| format!("cannot write `{name}`: {error}"))
    }

    /// `write file expression ...`: a raw file with the vectors and their
    /// scale. Without vectors it holds the whole plot. Vectors of different
    /// plots stay apart, since they have different scales.
    fn write_raw(&mut self, text: &str) -> Done {
        let (name, rest) = split_name(text);
        let usual = match self.variables.get("rawfile") {
            Some(Setting::Text(name)) => name.clone(),
            _ => "rawspice.raw".to_owned(),
        };
        let name = if name.is_empty() { &usual } else { name };
        let rest = rest.to_ascii_lowercase();
        let mut groups: Vec<(usize, Vec<Vector>)> = Vec::new();
        for vector in self.vectors(if rest.is_empty() { "all" } else { &rest })? {
            let plot = vector.plot.unwrap_or_else(|| self.plots.current_index());
            match groups.iter_mut().find(|(known, _)| *known == plot) {
                Some((_, group)) => group.push(vector),
                None => groups.push((plot, vec![vector])),
            }
        }
        let ascii =
            matches!(self.variables.get("filetype"), Some(Setting::Text(kind)) if kind == "ascii");
        let encoding = if ascii { RawEncoding::Ascii } else { RawEncoding::Binary };
        let mut memory = std::io::Cursor::new(Vec::new());
        let mut writer = RawWriter::new(&mut memory, encoding);
        for (plot, vectors) in groups {
            let plot = self.plots.get(plot).unwrap_or_else(|| self.plots.current());
            let table = plot.table(&with_scale(plot, vectors));
            replay(&table, &mut writer).map_err(|error| error.to_string())?;
        }
        drop(writer);
        let mut file = BufWriter::new(self.create(name, self.is_set("appendwrite"))?);
        file.write_all(memory.get_ref())
            .and_then(|()| file.flush())
            .map_err(|error| format!("cannot write `{name}`: {error}"))?;
        let kind = if ascii { "ASCII" } else { "binary" };
        self.print(&format!("{kind} raw file \"{name}\"\n"));
        Ok(())
    }

    /// `wrdata file expression ...`: columns of numbers, each vector with its
    /// scale in front.
    fn write_data(&mut self, text: &str) -> Done {
        let (name, rest) = split_name(text);
        if rest.is_empty() {
            return Err("expected `wrdata file vector ...`".to_owned());
        }
        let vectors = self.vectors(&rest.to_ascii_lowercase())?;
        let digits = self.count("numdgt").filter(|digits| *digits > 0).unwrap_or(8);
        let layout = DataLayout {
            digits,
            one_scale: self.is_set("wr_singlescale"),
            names: self.is_set("wr_vecnames"),
            is_dense: self.is_set("wr_onespace"),
        };
        let mut columns = Vec::new();
        for vector in vectors {
            let plot = vector.plot.and_then(|plot| self.plots.get(plot));
            let scale = plot.unwrap_or_else(|| self.plots.current()).scale();
            let scale = scale.ok_or("the plot has no scale")?.clone();
            columns.push((scale, vector));
        }
        let text = data_text(&columns, &layout)?;
        self.write_text(name, &text, self.is_set("appendwrite"))
    }

    /// `wrs2p [file]`: the S-parameters of a two-port in the current plot.
    fn write_two_port(&mut self, text: &str) -> Done {
        let (name, rest) = split_name(text);
        if !rest.is_empty() {
            return Err("expected `wrs2p file`".to_owned());
        }
        let name = if name.is_empty() { "s_param.s2p" } else { name };
        let plot = self.plots.current();
        let scale = plot.scale().ok_or("the plot has no scale")?;
        let mut vectors = vec![scale.clone()];
        for wanted in ["s_1_1", "s_1_2", "s_2_1", "s_2_2"] {
            let at = plot.position(wanted).ok_or_else(|| format!("there is no `{wanted}`"))?;
            if plot.vectors[at].len() != scale.len() {
                return Err(format!("`{wanted}` has no value for every frequency"));
            }
            vectors.push(plot.vectors[at].clone());
        }
        // What the values refer to; 50 ohms without it.
        vectors.extend(plot.position("rbase").map(|at| plot.vectors[at].clone()));
        let mut table = plot.table(&vectors);
        table.info.analysis = "sp";
        let mut text = Vec::new();
        write_touchstone(&table, &mut text).map_err(|error| error.to_string())?;
        self.write_text(name, &String::from_utf8_lossy(&text), false)
    }

    /// `load file`: the plots of a raw file.
    fn load_raw(&mut self, text: &str) -> Done {
        let (name, _) = split_name(text);
        let file = File::open(self.path(name));
        let file = file.map_err(|error| format!("cannot read `{name}`: {error}"))?;
        let plots = read_raw(BufReader::new(file))
            .map_err(|error| format!("`{name}` is not a readable raw file: {error}"))?;
        self.simulator.protect(&self.path(name));
        for raw in plots {
            let mut plot = Plot::from_table(raw.table);
            if let Some(date) = raw.date {
                plot.date = date;
            }
            self.plots.add(plot);
        }
        Ok(())
    }

    fn change_directory(&mut self, text: &str) -> Done {
        let path = self.path(unquoted(text));
        if !path.is_dir() {
            return Err(format!("there is no directory `{}`", path.display()));
        }
        self.simulator.set_directory(&path);
        self.directory = path;
        Ok(())
    }

    /// `source file`: a circuit with its script, or a script alone.
    pub(super) fn source(&mut self, text: &str) -> Result<Flow, String> {
        self.check_depth()?;
        let (name, rest) = split_name(text);
        if name.is_empty() || !rest.is_empty() {
            return Err("expected `source file`".to_owned());
        }
        let path = self.source_path(name);
        let content =
            std::fs::read(&path).map_err(|error| format!("cannot read `{name}`: {error}"))?;
        let content = String::from_utf8_lossy(&content);
        let lines = if content.trim_start().starts_with(SCRIPT_MARK) {
            self.simulator.protect(&path);
            numbered(&path, &content)
        } else {
            let lines = self.simulator.load(&path)?;
            self.take_circuit();
            lines
        };
        Ok(self.nested(&Script::parse(&lines)))
    }

    /// `snsave file`: keeps the transient analysis that waits.
    fn save_snapshot(&mut self, text: &str) -> Done {
        let (name, rest) = split_name(text);
        if name.is_empty() || !rest.is_empty() {
            return Err("expected `snsave file`".to_owned());
        }
        let bytes = self.simulator.write_snapshot()?;
        let mut file = self.create(name, false)?;
        file.write_all(&bytes).map_err(|error| format!("cannot write `{name}`: {error}"))
    }

    /// `snload netlist file`: reads a netlist and an analysis of it, for `resume`.
    fn load_snapshot(&mut self, text: &str) -> Done {
        let (netlist, rest) = split_name(text);
        let (name, rest) = split_name(rest);
        if name.is_empty() || !rest.is_empty() {
            return Err("expected `snload netlist file`".to_owned());
        }
        let mut file = File::open(self.path(name))
            .map_err(|error| format!("cannot read `{name}`: {error}"))?;
        let script = self.simulator.load(&self.source_path(netlist))?;
        self.take_circuit();
        if !script.is_empty() {
            self.warn(&format!("the script in `{netlist}` does not run"));
        }
        // What follows is not the rest of a plot that is here.
        self.waiting = None;
        self.prepare_currents();
        self.simulator.read_snapshot(&mut file).map_err(|error| format!("`{name}`: {error}"))?;
        self.simulator.protect(&self.path(name));
        Ok(())
    }

    /// The place of a file for `source`: where its name says, or else in a folder of
    /// `sourcepath`.
    fn source_path(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        if path.exists() {
            return path;
        }
        let folders = self.variables.get("sourcepath").map(Setting::words).unwrap_or_default();
        let mut others = folders.iter().map(|folder| self.path(folder).join(name));
        others.find(|other| other.exists()).unwrap_or(path)
    }

    /// Fails when a script inside others would go too deep, as when a file
    /// sources itself.
    pub(super) fn check_depth(&self) -> Done {
        if self.sources == MAX_SOURCES {
            return Err(format!(
                "scripts start each other with `source` or `circbyline` \
                 more than {MAX_SOURCES} levels deep"
            ));
        }
        Ok(())
    }

    /// Runs the script of a file or a typed circuit. `break` and `goto` in it cannot leave it.
    pub(super) fn nested(&mut self, script: &Script) -> Flow {
        self.sources += 1;
        let loops = std::mem::take(&mut self.loops);
        let labels = std::mem::take(&mut self.labels);
        let flow = self.script(script);
        (self.loops, self.labels) = (loops, labels);
        self.sources -= 1;
        if matches!(flow, Flow::End(_)) { flow } else { Flow::Next }
    }
}

/// The vectors with the scale of their plot in front.
fn with_scale(plot: &Plot, mut vectors: Vec<Vector>) -> Vec<Vector> {
    if let Some(scale) = plot.scale().filter(|_| plot.simulated || plot.vectors.len() > 1) {
        // A shorter scale could not describe the values. Shorter vectors repeat their last one.
        if vectors.iter().all(|vector| vector.len() <= scale.len()) {
            let name = |vector: &Vector| {
                let name = stored_name(&vector.name);
                let own = name.strip_prefix(&format!("{}.", plot.id)).map(ToOwned::to_owned);
                own.unwrap_or(name)
            };
            vectors.retain(|vector| name(vector) != scale.name);
            vectors.insert(0, scale.clone());
        }
    }
    vectors
}

/// The lines of a file, without the marks around a script.
fn numbered(path: &Path, content: &str) -> Vec<Line> {
    let file: Rc<str> = path.display().to_string().into();
    let line = |(at, text): (usize, &str)| Line {
        text: text.to_owned(),
        place: Place { file: Rc::clone(&file), line: at + 1 },
    };
    let is_mark = |line: &Line| {
        line.keyword().eq_ignore_ascii_case(".control")
            || line.keyword().eq_ignore_ascii_case(".endc")
    };
    content.lines().enumerate().map(line).filter(|line| !is_mark(line)).collect()
}

/// The file name at the start of `text`, which may be in quotes, and the rest.
fn split_name(text: &str) -> (&str, &str) {
    let text = text.trim();
    for quote in ['"', '\''] {
        if let Some((name, rest)) = text.strip_prefix(quote).and_then(|text| text.split_once(quote))
        {
            return (name, rest.trim());
        }
    }
    let (name, rest) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
    (name, rest.trim())
}

/// How `wrdata` arranges its columns.
struct DataLayout {
    digits: usize,
    /// Write the scale once instead of in front of every vector.
    one_scale: bool,
    /// Start with a line of names.
    names: bool,
    /// Put one space between columns, which then have no fixed width.
    is_dense: bool,
}

/// The text of a data file. Each vector comes with its scale.
fn data_text(columns: &[(Vector, Vector)], layout: &DataLayout) -> Result<String, String> {
    let DataLayout { digits, one_scale, names, is_dense } = *layout;
    let rows = columns.iter().map(|(scale, _)| scale.len()).max().unwrap_or(0);
    if one_scale && columns.iter().any(|(scale, _)| scale.len() != rows) {
        return Err("with `wr_singlescale` all vectors need scales of one length".to_owned());
    }
    let mut out = String::new();
    let width = digits + 7;
    if names {
        for (at, (scale, vector)) in columns.iter().enumerate() {
            if at == 0 || !one_scale {
                let _ = write!(out, " {:<width$}", scale.name);
            }
            for _ in 0..=usize::from(vector.data.is_complex()) {
                let _ = write!(out, " {:<width$}", vector.name);
            }
        }
        out.push('\n');
    }
    let number = |value: f64| {
        // The place of the sign stays empty for positive numbers.
        let text = scientific(value, digits);
        if text.starts_with('-') { format!("{text} ") } else { format!(" {text} ") }
    };
    for row in 0..rows {
        for (at, (scale, vector)) in columns.iter().enumerate() {
            let is_inside = row < scale.len();
            let mut cells = Vec::new();
            if at == 0 || !one_scale {
                cells.push(scale.data.extended(row).re);
            }
            let value = vector.data.extended(row);
            cells.push(value.re);
            if vector.data.is_complex() {
                cells.push(value.im);
            }
            for cell in cells {
                out.push_str(&if is_inside { number(cell) } else { " ".repeat(digits + 8) });
            }
        }
        out.push('\n');
    }
    if is_dense {
        let dense = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ") + "\n";
        out = out.lines().map(dense).collect();
    }
    Ok(out)
}
