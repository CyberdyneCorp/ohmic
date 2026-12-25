//! A simulation server: check netlists, run jobs and fetch results over HTTP.
//!
//! [`Server::bind`] opens the address and [`Server::run`] answers until it is
//! told to stop. Simulations run on threads of their own, so a long one never
//! keeps the server from answering.
//!
//! A netlist from the network is not trusted. It reads no files but those sent
//! with it and those in one folder that the operator names, it runs no scripts
//! and loads no compiled models, and its size and run time are limited. The
//! guide page `docs/guide/server.md` describes the interface.

mod api;
mod config;
mod encode;
mod error;
mod events;
mod files;
mod guard;
mod job;
mod netlist;
mod select;
mod store;
mod worker;

use std::future::Future;
use std::io::{Error, ErrorKind, Result};
use std::net::SocketAddr;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, watch};

pub use config::{Config, Limits, Token};
use store::Store;

/// Deeply nested netlists need more than the usual 2 MiB.
const STACK: usize = 16 << 20;
/// How often old results and slow jobs are looked for.
const TIDY_INTERVAL: Duration = Duration::from_millis(200);
/// How long simulations and downloads may take to end when the server stops.
const FAREWELL: Duration = Duration::from_secs(5);

/// What every request can use.
pub(crate) struct App {
    pub(crate) config: Config,
    pub(crate) store: Arc<Store>,
    /// Netlists that may be checked at the same time.
    pub(crate) checks: Arc<Semaphore>,
    /// Clients that may follow jobs at the same time.
    pub(crate) seats: Arc<Semaphore>,
    /// Becomes true when the server stops.
    pub(crate) closing: watch::Sender<bool>,
}

/// A server that has its address but does not answer yet.
pub struct Server {
    runtime: Runtime,
    listener: TcpListener,
    app: Arc<App>,
}

impl Server {
    /// Checks the settings and opens the address.
    pub fn bind(mut config: Config) -> Result<Self> {
        config.check().map_err(|message| Error::new(ErrorKind::InvalidInput, message))?;
        if let Some(library) = &mut config.library {
            // Links are refused inside the folder, but the folder may be one.
            *library = library.canonicalize()?;
            if !library.is_dir() {
                return Err(Error::new(ErrorKind::NotADirectory, "the library is not a folder"));
            }
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(config.limits.workers + 8)
            .thread_stack_size(STACK)
            .thread_name("ohmic-http")
            .enable_all()
            .build()?;
        let listener = runtime.block_on(TcpListener::bind(config.address))?;
        let app = App {
            store: Arc::new(Store::new(config.limits)),
            checks: Arc::new(Semaphore::new(config.limits.workers)),
            seats: Arc::new(Semaphore::new(config.limits.followers)),
            closing: watch::Sender::new(false),
            config,
        };
        Ok(Self { runtime, listener, app: Arc::new(app) })
    }

    /// The address in use, which tells the port when any free one was asked for.
    pub fn address(&self) -> Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Answers requests until `stop` is ready. Jobs still running are then
    /// cancelled and connections closed, within a few seconds.
    pub fn run(self, stop: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        let Self { runtime, listener, app } = self;
        let workers = start_workers(&app.store)?;
        let result = runtime.block_on(answer(listener, app.clone(), stop));
        app.store.close();
        let deadline = Instant::now() + FAREWELL;
        for worker in workers {
            while !worker.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            // One that does not end in time ends with the program.
            if worker.is_finished() {
                drop(worker.join());
            }
        }
        runtime.shutdown_background();
        result
    }

    /// Like [`run`](Self::run), until Ctrl+C or a request to terminate. A second
    /// Ctrl+C ends the program at once.
    pub fn run_until_interrupted(self) -> Result<()> {
        self.run(async {
            interrupted().await;
            tokio::spawn(async {
                interrupted().await;
                std::process::exit(130);
            });
        })
    }
}

fn start_workers(store: &Arc<Store>) -> Result<Vec<JoinHandle<()>>> {
    let start = |number: usize| {
        let store = store.clone();
        std::thread::Builder::new()
            .name(format!("ohmic-job-{number}"))
            .stack_size(STACK)
            .spawn(move || worker::work(&store))
    };
    (1..=store.limits.workers).map(start).collect()
}

async fn answer(
    listener: TcpListener,
    app: Arc<App>,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<()> {
    let tidying = app.clone();
    tokio::spawn(async move {
        let mut clock = tokio::time::interval(TIDY_INTERVAL);
        loop {
            clock.tick().await;
            tidying.store.tidy();
        }
    });
    let closing = app.clone();
    let stopping = async move {
        stop.await;
        // Followers would keep their connections open for ever.
        closing.store.close();
        closing.closing.send_replace(true);
    };
    let mut closed = app.closing.subscribe();
    let serving = axum::serve(listener, api::router(app)).with_graceful_shutdown(stopping);
    tokio::select! {
        result = serving.into_future() => result,
        () = async move {
            let _ = closed.wait_for(|closed| *closed).await;
            tokio::time::sleep(FAREWELL).await;
        } => Ok(()),
    }
}

/// Waits for Ctrl+C, or on Unix also for the signal of a service manager.
async fn interrupted() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
