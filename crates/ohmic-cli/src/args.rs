//! The command line as `clap` sees it, and the values it accepts.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use ohmic_base::{Dialect, parse_number};
use ohmic_control::WriteAccess;
use ohmic_session::linear_values;

/// A circuit simulator for SPICE netlists.
#[derive(Debug, Parser)]
#[command(name = "ohmic", version, disable_help_subcommand = true, after_help = EXIT_CODES)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

const EXIT_CODES: &str = "Exit codes: 0 success, 1 simulation failure, 2 usage or netlist error, \
                          3 a limit of a specification is missed, a device exceeds its ratings or \
                          two files differ, 130 interrupted.";

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Run the analyses of a netlist, at every `.step` point.
    Run(RunArgs),
    /// Report errors and warnings in a netlist without simulating it.
    Check(CheckArgs),
    /// Write the netlist of a schematic of KiCad (`.kicad_sch`).
    Netlist(NetlistArgs),
    /// Run a netlist over parameter values, corners or random variations.
    Sweep(SweepArgs),
    /// Check the limits of a specification over corners, other values and random samples.
    Verify(crate::verify::VerifyArgs),
    /// Find values of parameters and elements that keep the limits of a specification.
    Optimize(crate::optimize::OptimizeArgs),
    /// Tell which part matters most for the limits of a specification.
    Rank(crate::rank::RankArgs),
    /// Let one part fail after the other, and tell which limits and ratings notice it.
    Faults(crate::faults::FaultsArgs),
    /// Simulate logic cells and write their delays, energies and constraints as a Liberty file.
    Characterize(crate::liberty::CharacterizeArgs),
    /// Compare a Liberty file with another one, table by table.
    CompareLib(crate::compare_lib::CompareArgs),
    /// Compare a layout, or the netlist of one, with its schematic (LVS).
    Lvs(crate::lvs::LvsArgs),
    /// Find the devices and wires in a layout (GDSII, OASIS) and write their netlist.
    Extract(crate::extract::ExtractArgs),
    /// Write and simulate a netlist in the terminal interface.
    Tui {
        /// Netlist to open. Without one, or if there is no such file, a new
        /// netlist starts; nothing is written until you save.
        deck: Option<PathBuf>,
    },
    /// Open a raw result file in the terminal interface.
    Plot {
        /// Raw file written by `ohmic run` or ngspice.
        raw: PathBuf,
    },
    /// Answer simulation requests over HTTP.
    #[cfg(feature = "server")]
    Serve(crate::serve::ServeArgs),
    /// Print the version.
    Version,
}

/// How results are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Format {
    /// Readable text: operating points, measurements and a summary of the rest.
    Table,
    /// Comma-separated values.
    Csv,
    /// Raw file with binary numbers, as ngspice writes.
    Raw,
    /// Raw file with numbers as text.
    RawAscii,
    /// S-parameters of `.sp` as a Touchstone 1.1 file.
    Touchstone,
    /// Digital signals of `.tran` as a value change dump for waveform viewers.
    Vcd,
}

/// What does the work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum Device {
    /// The CPU.
    Cpu,
    /// A GPU, or an error if there is none.
    Gpu,
    /// Whatever benchmarks have shown to be faster.
    Auto,
}

/// Options of `netlist`.
#[derive(Debug, Args)]
pub(crate) struct NetlistArgs {
    /// First sheet of the schematic, a `.kicad_sch` file.
    pub(crate) schematic: PathBuf,
    /// Write to this file. In another folder than the schematic it names libraries by their whole
    /// path.
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: Option<PathBuf>,
    /// List the nets with the pins of all symbols instead, also of those without a model.
    #[arg(long)]
    pub(crate) nets: bool,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

/// Options that `run` and `sweep` share.
#[derive(Debug, Args)]
pub(crate) struct Common {
    /// Netlist to simulate, or `-` for standard input.
    pub(crate) deck: PathBuf,
    /// Run only these analyses. `op` works for any netlist.
    #[arg(short, long, value_enum, value_delimiter = ',')]
    pub(crate) analysis: Vec<Analysis>,
    /// Write results to this file. The extension `.csv`, `.raw`, `.vcd`
    /// or `.s2p` (with the number of ports) sets the format.
    #[arg(short, long, value_name = "FILE")]
    pub(crate) output: Option<PathBuf>,
    /// Format of the results [default: from the file extension, else table].
    #[arg(short, long, value_enum)]
    pub(crate) format: Option<Format>,
    /// Bits to show as one signal in a VCD file, the highest first: `d[7:0]` or `sum=c,s1,s0`.
    /// `@1.2` at the end gives the voltage between 0 and 1 of analog nodes. The vectors of Verilog
    /// modules are there anyway.
    #[arg(long, value_name = "BITS")]
    pub(crate) bus: Vec<String>,
    /// Put the analog signals into a VCD file too, as real numbers.
    #[arg(long)]
    pub(crate) analog: bool,
    /// Number of threads, for several points or the transistors of a large circuit; 0 uses every
    /// core.
    #[arg(short, long, default_value_t = 0, value_name = "N")]
    pub(crate) jobs: usize,
    /// What solves the operating points: `cpu`, `gpu`, or `auto`, which is the
    /// CPU for now. `gpu` needs `op` as the only analysis [default: auto].
    #[arg(long, value_enum, hide_possible_values = true)]
    pub(crate) device: Option<Device>,
    /// Print a summary in JSON on standard output instead of text.
    #[arg(long)]
    pub(crate) json: bool,
    /// Let the netlist, with its script and its Verilog modules, write files in every folder,
    /// and not only in its own.
    #[arg(long)]
    pub(crate) allow_write: bool,
    #[command(flatten)]
    pub(crate) language: Language,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

impl Common {
    /// Where the netlist may write files. The results that the user asks for stay as they are.
    pub(crate) fn write_access(&self) -> WriteAccess {
        let access = if self.allow_write {
            WriteAccess::anywhere()
        } else {
            WriteAccess::beside(&self.deck)
        };
        access.except(self.output.clone())
    }
}

/// How the netlist is read.
#[derive(Clone, Debug, Default, Args)]
pub(crate) struct Language {
    /// The program that the netlist was written for: `ngspice`, `ngspice-hs`, `hspice`,
    /// `pspice` or `ltspice` [default: `.options dialect=...` of the netlist, `set ngbehavior=...`
    /// of a `.spiceinit`, else ngspice].
    #[arg(short, long, value_name = "PROGRAM")]
    pub(crate) dialect: Option<Dialect>,
    /// The file of ngspice with the dialect, the folders and the models that a design kit
    /// needs [default: `.spiceinit` beside the netlist, if there is one].
    #[arg(long, value_name = "FILE")]
    pub(crate) spiceinit: Option<PathBuf>,
    /// Add a statement at the end of the netlist, such as `--add ".tran 1u 10m"`. Repeat for each
    /// one.
    #[arg(long, value_name = "STATEMENT")]
    pub(crate) add: Vec<String>,
}

impl Language {
    /// These options for a command that repeats a run.
    pub(crate) fn again(&self) -> String {
        let dialect = self.dialect.map(|dialect| format!(" --dialect {}", dialect.name()));
        let file = self.spiceinit.iter().map(|path| path.display().to_string());
        let file = file.map(|path| format!(" --spiceinit {}", quoted(&path)));
        let added = self.add.iter().map(|text| format!(" --add {}", quoted(text)));
        dialect.into_iter().chain(file).chain(added).collect()
    }
}

/// A word for a command line, in quotes if it needs them.
pub(crate) fn quoted(word: &str) -> String {
    let is_plain = !word.contains(|c: char| c.is_whitespace() || "\"'();&|<>*$".contains(c));
    if is_plain { word.to_owned() } else { format!("\"{}\"", word.replace('"', "\\\"")) }
}

/// Options about warnings.
#[derive(Clone, Copy, Debug, Args)]
pub(crate) struct Messages {
    /// Hide warnings, notes and progress. Errors are still shown.
    #[arg(short, long)]
    pub(crate) quiet: bool,
    /// Treat warnings as failures.
    #[arg(long)]
    pub(crate) strict: bool,
}

#[derive(Debug, Args)]
pub(crate) struct RunArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// Replace the value of a top-level `.param`.
    #[arg(short, long, value_name = "NAME=VALUE", value_parser = parse_override)]
    pub(crate) param: Vec<(String, f64)>,
    /// Do not run the `.control` script of the netlist, and let nothing in the netlist
    /// write a file, such as `$dumpfile` of Verilog. Only `--output` writes one.
    #[arg(long, conflicts_with = "allow_write")]
    pub(crate) no_script: bool,
    /// Let the `.control` script start other programs, with `shell`.
    #[arg(long, conflicts_with = "no_script")]
    pub(crate) allow_shell: bool,
}

#[derive(Debug, Args)]
pub(crate) struct CheckArgs {
    /// Netlist to check, or `-` for standard input. Of an IBIS file (`.ibs`) this also lists
    /// the pins and models.
    pub(crate) deck: PathBuf,
    /// Replace the value of a top-level `.param`.
    #[arg(short, long, value_name = "NAME=VALUE", value_parser = parse_override)]
    pub(crate) param: Vec<(String, f64)>,
    #[command(flatten)]
    pub(crate) language: Language,
    #[command(flatten)]
    pub(crate) messages: Messages,
}

#[derive(Debug, Args)]
pub(crate) struct SweepArgs {
    #[command(flatten)]
    pub(crate) common: Common,
    /// Values of a parameter: `r=1k:10k:1k` (start:stop:step) or `r=1k,2k,5k`.
    /// With several, the first varies fastest.
    #[arg(short, long, value_name = "NAME=VALUES", value_parser = parse_axis)]
    pub(crate) param: Vec<Axis>,
    /// A named set of parameter values: `slow:r=1.1k,c=1.1n`. Repeat for each corner.
    #[arg(long, value_name = "NAME:PARAMS", value_parser = parse_corner)]
    pub(crate) corner: Vec<Corner>,
    /// Number of random runs. Needs `--vary`.
    #[arg(long, value_name = "RUNS", requires = "vary",
          value_parser = clap::value_parser!(u32).range(1..))]
    pub(crate) monte_carlo: Option<u32>,
    /// Random spread of a parameter: `r=gauss:5%` (standard deviation) or
    /// `r=uniform:50` (largest distance), in percent of the nominal value or absolute.
    #[arg(long, value_name = "NAME=SHAPE:WIDTH", requires = "monte_carlo",
          value_parser = parse_vary)]
    pub(crate) vary: Vec<Vary>,
    /// Seed of the random runs. The same seed gives the same values.
    #[arg(long, default_value_t = 1)]
    pub(crate) seed: u64,
}

/// The analyses that can be chosen by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "lower")]
pub(crate) enum Analysis {
    /// Operating point.
    Op,
    /// DC sweep.
    Dc,
    /// Transient.
    Tran,
    /// Small-signal frequency response.
    Ac,
    /// Noise.
    Noise,
    /// Transfer function at DC.
    Tf,
    /// Sensitivity.
    Sens,
    /// Poles and zeros.
    Pz,
    /// S-parameters.
    Sp,
    /// Distortion.
    Disto,
    /// Loop gain with its margins.
    Stb,
    /// Periodic steady state by shooting.
    Pss,
    /// Harmonic balance.
    Hb,
    /// Noise around a periodic steady state.
    Pnoise,
    /// Small signals around a periodic steady state.
    Pac,
    /// Transfer of small signals from every source around a periodic steady state.
    Pxf,
    /// Load-pull and source-pull.
    Loadpull,
    /// Envelopes of modulated signals.
    Env,
}

impl Analysis {
    /// The name used by `AnalysisSpec`.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Op => "op",
            Self::Dc => "dc",
            Self::Tran => "tran",
            Self::Ac => "ac",
            Self::Noise => "noise",
            Self::Tf => "tf",
            Self::Sens => "sens",
            Self::Pz => "pz",
            Self::Sp => "sp",
            Self::Disto => "disto",
            Self::Stb => "stb",
            Self::Pss => "pss",
            Self::Hb => "hb",
            Self::Pnoise => "pnoise",
            Self::Pac => "pac",
            Self::Pxf => "pxf",
            Self::Loadpull => "loadpull",
            Self::Env => "env",
        }
    }
}

/// A parameter and the values it takes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Axis {
    pub(crate) name: String,
    pub(crate) values: Vec<f64>,
}

/// A named set of parameter values.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Corner {
    pub(crate) name: String,
    pub(crate) parameters: Vec<(String, f64)>,
}

/// The random spread of a parameter.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Vary {
    pub(crate) name: String,
    pub(crate) gaussian: bool,
    pub(crate) width: f64,
    /// Whether `width` is a fraction of the nominal value.
    pub(crate) relative: bool,
}

fn split_name(text: &str) -> Result<(String, &str), String> {
    match text.split_once('=') {
        Some((name, rest)) if !name.trim().is_empty() => Ok((name.trim().to_lowercase(), rest)),
        _ => Err("expected NAME=VALUE".to_owned()),
    }
}

fn number(text: &str) -> Result<f64, String> {
    parse_number(text.trim()).ok_or_else(|| format!("`{text}` is not a number"))
}

pub(crate) fn parse_override(text: &str) -> Result<(String, f64), String> {
    let (name, value) = split_name(text)?;
    Ok((name, number(value)?))
}

fn parse_axis(text: &str) -> Result<Axis, String> {
    let (name, values) = split_name(text)?;
    let values = if values.contains(':') {
        let limits = values.split(':').map(number).collect::<Result<Vec<f64>, _>>()?;
        let [start, stop, step] = limits[..] else {
            return Err("a range is written start:stop:step".to_owned());
        };
        linear_values(start, stop, step).map_err(|error| error.to_string())?
    } else {
        values.split(',').map(number).collect::<Result<_, _>>()?
    };
    Ok(Axis { name, values })
}

fn parse_corner(text: &str) -> Result<Corner, String> {
    let Some((name, parameters)) = text.split_once(':').filter(|(name, _)| !name.is_empty()) else {
        return Err("expected NAME:PARAM=VALUE,...".to_owned());
    };
    let parameters = parameters.split(',').map(parse_override).collect::<Result<_, _>>()?;
    Ok(Corner { name: name.to_owned(), parameters })
}

fn parse_vary(text: &str) -> Result<Vary, String> {
    let (name, spread) = split_name(text)?;
    let (shape, width) = spread
        .split_once(':')
        .ok_or_else(|| "expected NAME=gauss:WIDTH or NAME=uniform:WIDTH".to_owned())?;
    let gaussian = match shape {
        "gauss" => true,
        "uniform" => false,
        _ => return Err(format!("`{shape}` is not a distribution; use gauss or uniform")),
    };
    let (width, relative) = match width.strip_suffix('%') {
        Some(percent) => (number(percent)? / 100.0, true),
        None => (number(width)?, false),
    };
    if width < 0.0 {
        return Err("a width cannot be negative".to_owned());
    }
    Ok(Vary { name, gaussian, width, relative })
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn overrides_and_axes_use_spice_numbers() {
        assert_eq!(parse_override("Rload=4.7k"), Ok(("rload".to_owned(), 4700.0)));
        assert_eq!(parse_axis("r=1k:2k:0.5k").unwrap().values, [1000.0, 1500.0, 2000.0]);
        assert_eq!(parse_axis("r=1k, 2meg").unwrap().values, [1e3, 2e6]);
        for bad in ["r", "=1", "r=", "r=1:2", "r=1:2:-1", "r=1,,2", "r=1:2:3:4"] {
            assert!(parse_axis(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn corners_and_spreads() {
        let corner = parse_corner("slow:r=1.1k,C=1n").unwrap();
        assert_eq!(corner.name, "slow");
        assert_eq!(corner.parameters, [("r".to_owned(), 1100.0), ("c".to_owned(), 1e-9)]);
        assert!(parse_corner("r=1").is_err());
        let vary = parse_vary("r=gauss:5%").unwrap();
        assert!(vary.gaussian && vary.relative && vary.width == 0.05);
        let vary = parse_vary("r=uniform:50").unwrap();
        assert!(!vary.gaussian && !vary.relative && vary.width == 50.0);
        for bad in ["r=5%", "r=cauchy:1", "r=gauss:-1", "r=gauss:x"] {
            assert!(parse_vary(bad).is_err(), "{bad}");
        }
    }
}
