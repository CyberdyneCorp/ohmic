//! `ohmic serve`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::Args;
use ohmic_server::{Config, Limits, Server, Token};

use crate::console::Console;
use crate::failure::{Failure, SUCCESS};

/// The environment variable that holds the token. A command-line option would
/// show it to everyone who lists the processes.
const TOKEN_VARIABLE: &str = "OHMIC_TOKEN";

/// Numbers of results in a mebibyte.
const VALUES_PER_MIB: usize = (1 << 20) / size_of::<f64>();

#[derive(Debug, Args)]
#[command(after_help = "The token that clients must send is read from the environment variable \
                        OHMIC_TOKEN or from --token-file.")]
pub(crate) struct ServeArgs {
    /// Address to listen on. Others than this computer need a token.
    #[arg(long, default_value_t = IpAddr::V4(Ipv4Addr::LOCALHOST))]
    host: IpAddr,
    /// Port to listen on. 0 takes any free one.
    #[arg(short, long, default_value_t = 8088)]
    port: u16,
    /// File with the token that clients must send.
    #[arg(long, value_name = "FILE")]
    token_file: Option<PathBuf>,
    /// Let everyone who can reach the address use the server without a token.
    #[arg(long)]
    allow_everyone: bool,
    /// Folder whose files netlists may include.
    #[arg(long, value_name = "FOLDER")]
    library: Option<PathBuf>,
    /// Origin of a web page that may use the server, such as `https://lab.example.com`.
    #[arg(long, value_name = "ORIGIN")]
    allow_origin: Vec<String>,
    /// Jobs that run at the same time. The default is one for each CPU core.
    #[arg(short, long)]
    jobs: Option<usize>,
    /// Jobs that may wait.
    #[arg(long, default_value_t = Limits::default().queue)]
    max_queue: usize,
    /// Seconds that one job may run.
    #[arg(long, default_value_t = Limits::default().run_time.as_secs())]
    max_seconds: u64,
    /// Seconds that results are kept.
    #[arg(long, default_value_t = Limits::default().keep.as_secs())]
    keep_seconds: u64,
    /// Kibibytes of one request.
    #[arg(long, default_value_t = Limits::default().body >> 10)]
    max_request_kib: usize,
    /// Unknowns of one circuit.
    #[arg(long, default_value_t = Limits::default().unknowns)]
    max_unknowns: usize,
    /// Points of one `.step` sweep.
    #[arg(long, default_value_t = Limits::default().points)]
    max_points: usize,
    /// Mebibytes for the results of one job.
    #[arg(long, default_value_t = Limits::default().job_values / VALUES_PER_MIB)]
    max_job_mib: usize,
    /// Mebibytes for the results of all jobs. The oldest make room for new ones.
    #[arg(long, default_value_t = Limits::default().total_values / VALUES_PER_MIB)]
    max_total_mib: usize,
}

impl ServeArgs {
    fn limits(&self) -> Limits {
        let defaults = Limits::default();
        Limits {
            workers: self.jobs.unwrap_or(defaults.workers),
            queue: self.max_queue,
            body: self.max_request_kib.saturating_mul(1 << 10),
            unknowns: self.max_unknowns,
            elements: defaults.elements.max(self.max_unknowns.saturating_mul(2)),
            points: self.max_points,
            job_values: self.max_job_mib.saturating_mul(VALUES_PER_MIB),
            total_values: self.max_total_mib.saturating_mul(VALUES_PER_MIB),
            run_time: Duration::from_secs(self.max_seconds),
            keep: Duration::from_secs(self.keep_seconds),
            ..defaults
        }
    }
}

/// The token from the file or the environment. A variable that is empty or not
/// text is a mistake, not a wish for no protection.
fn token(file: Option<&Path>) -> Result<Option<Token>, Failure> {
    let (place, text) = if let Some(path) = file {
        let place = format!("`{}`", path.display());
        let text = std::fs::read_to_string(path)
            .map_err(|error| Failure::usage(format!("cannot read {place}: {error}")))?;
        (place, text)
    } else if let Some(value) = std::env::var_os(TOKEN_VARIABLE) {
        (TOKEN_VARIABLE.to_owned(), value.into_string().unwrap_or_default())
    } else {
        return Ok(None);
    };
    Token::new(&text).map(Some).map_err(|error| Failure::usage(format!("{place}: {error}")))
}

pub(crate) fn serve(args: &ServeArgs, console: &mut Console) -> Result<u8, Failure> {
    let token = token(args.token_file.as_deref())?;
    let secured = token.is_some();
    let config = Config {
        address: SocketAddr::new(args.host, args.port),
        token,
        open_to_everyone: args.allow_everyone,
        library: args.library.clone(),
        origins: args.allow_origin.clone(),
        limits: args.limits(),
    };
    let server = Server::bind(config)
        .map_err(|error| Failure::usage(format!("cannot start the server: {error}")))?;
    let address = server.address()?;
    let access = match (secured, args.host.is_loopback()) {
        (true, _) => "with a token",
        (false, true) => "from this computer",
        (false, false) => "from everywhere, without a token",
    };
    console.note(&format!("listening on http://{address}, {access}; Ctrl+C stops the server"));
    server.run_until_interrupted()?;
    Ok(SUCCESS)
}
