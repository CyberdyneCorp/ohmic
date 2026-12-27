//! What each path does.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router, middleware};
use futures_util::{Stream, stream};
use ohmic_base::{BusSpec, CancelToken};
use ohmic_results::{Bus, Signal, TableInfo, VcdOptions, analog_columns};
use ohmic_session::{Fourier, FourierOutcome, Harmonic, Measurement};
use serde::{Deserialize, Serialize};

use crate::App;
use crate::encode::{ColumnInfo, Format, Pieces, Selected, dump, pieces};
use crate::error::{ApiError, ApiResult};
use crate::events::{END, Position, Wish, events};
use crate::guard::guard;
use crate::job::{Job, Status, Stop, StoredTable};
use crate::netlist::{Message, Number, Request, Source};
use crate::select::{Window, pick, resolve, saved, split_names};

/// The description of this interface for other programs.
const OPENAPI: &str = include_str!("../openapi.json");
/// How long a netlist may take to check.
const CHECK_TIME: Duration = Duration::from_secs(10);
/// Longest name of a job.
const LONGEST_NAME: usize = 200;

type Shared = State<Arc<App>>;

/// Every path with its handlers. A test compares them with [`OPENAPI`].
fn routes() -> [(&'static str, MethodRouter<Arc<App>>); 11] {
    [
        ("/v1/health", get(health)),
        ("/v1/openapi.json", get(openapi)),
        ("/v1/version", get(version)),
        ("/v1/check", post(check)),
        ("/v1/jobs", get(list).post(submit)),
        ("/v1/jobs/{id}", get(status).delete(remove)),
        ("/v1/jobs/{id}/cancel", post(cancel)),
        ("/v1/jobs/{id}/events", get(follow)),
        ("/v1/jobs/{id}/measurements", get(measurements)),
        ("/v1/jobs/{id}/tables", get(tables)),
        ("/v1/jobs/{id}/tables/{table}", get(table)),
    ]
}

pub(crate) fn router(app: Arc<App>) -> Router {
    let add = |router: Router<Arc<App>>, (path, handlers)| router.route(path, handlers);
    routes()
        .into_iter()
        .fold(Router::new(), add)
        .fallback(|| async { ApiError::not_found("path") })
        .method_not_allowed_fallback(|| async {
            let message = "this path does not take this method";
            ApiError::new(StatusCode::METHOD_NOT_ALLOWED, "method", message)
        })
        .layer(DefaultBodyLimit::max(app.config.limits.body))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        .with_state(app)
}

#[derive(Serialize)]
struct Health {
    status: &'static str,
}

async fn health() -> Json<Health> {
    Json(Health { status: "ok" })
}

async fn openapi() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "application/json")], OPENAPI)
}

#[derive(Serialize)]
struct Version {
    name: &'static str,
    version: &'static str,
    api: &'static str,
    waiting: usize,
    running: usize,
    limits: LimitsInfo,
}

#[derive(Serialize)]
struct LimitsInfo {
    workers: usize,
    queue: usize,
    jobs: usize,
    body_bytes: usize,
    elements: usize,
    unknowns: usize,
    points: usize,
    job_values: usize,
    total_values: usize,
    run_seconds: f64,
    keep_seconds: f64,
    followers: usize,
}

async fn version(State(app): Shared) -> Json<Version> {
    let limits = &app.config.limits;
    let (waiting, running) = app.store.load();
    Json(Version {
        name: "ohmic",
        version: env!("CARGO_PKG_VERSION"),
        api: "v1",
        waiting,
        running,
        limits: LimitsInfo {
            workers: limits.workers,
            queue: limits.queue,
            jobs: limits.jobs,
            body_bytes: limits.body,
            elements: limits.elements,
            unknowns: limits.unknowns,
            points: limits.points,
            job_values: limits.job_values,
            total_values: limits.total_values,
            run_seconds: limits.run_time.as_secs_f64(),
            keep_seconds: limits.keep.as_secs_f64(),
            followers: limits.followers,
        },
    })
}

/// What a netlist asks for, without running it.
#[derive(Serialize)]
struct Checked {
    valid: bool,
    diagnostics: Vec<Message>,
    /// The rest is absent when there are errors.
    #[serde(flatten)]
    circuit: Option<CircuitInfo>,
}

#[derive(Serialize)]
struct CircuitInfo {
    title: String,
    analyses: Vec<&'static str>,
    unknowns: usize,
    points: usize,
}

async fn check(
    State(app): Shared,
    source: Result<Json<Source>, JsonRejection>,
) -> ApiResult<Json<Checked>> {
    let Json(source) = source?;
    let request =
        Request::new(source, app.config.library.as_deref()).map_err(ApiError::bad_request)?;
    let Ok(seat) = app.checks.clone().try_acquire_owned() else {
        return Err(ApiError::busy("too many netlists are being checked; try again later"));
    };
    let limits = app.config.limits;
    let cancel = CancelToken::default();
    let token = cancel.clone();
    let work = tokio::task::spawn_blocking(move || {
        // The seat stays taken for as long as the thread is busy.
        let _seat = seat;
        let compiled = request.compile(&limits, &token);
        let circuit = compiled.session.map(|session| CircuitInfo {
            title: session.deck().circuit.title.clone(),
            analyses: session.analysis_names(),
            unknowns: session.deck().circuit.topology.unknowns.len(),
            points: session.point_count(),
        });
        Checked { valid: circuit.is_some(), diagnostics: compiled.messages, circuit }
    });
    let Ok(outcome) = tokio::time::timeout(CHECK_TIME, work).await else {
        cancel.cancel();
        let message = "checking the netlist takes too long";
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "too_slow", message));
    };
    outcome.map(Json).map_err(|_| ApiError::internal())
}

/// A netlist to simulate.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submission {
    /// For the client's own use.
    #[serde(default)]
    name: Option<String>,
    /// Run only these analyses, such as `tran`. `op` works for any netlist.
    #[serde(default)]
    analyses: Vec<String>,
    // The fields of `Source`: serde cannot find mistakes in a nested one.
    netlist: String,
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    parameters: BTreeMap<String, Number>,
    #[serde(default)]
    dialect: Option<String>,
}

async fn submit(
    State(app): Shared,
    submission: Result<Json<Submission>, JsonRejection>,
) -> ApiResult<Response> {
    let Json(Submission { name, analyses, netlist, files, parameters, dialect }) = submission?;
    let source = Source { netlist, files, parameters, dialect };
    if name.as_ref().is_some_and(|name| name.len() > LONGEST_NAME) {
        return Err(ApiError::bad_request("the name is too long"));
    }
    let request =
        Request::new(source, app.config.library.as_deref()).map_err(ApiError::bad_request)?;
    let analyses = analyses.iter().map(|name| name.trim().to_lowercase()).collect();
    let id = new_id().ok_or_else(ApiError::internal)?;
    let location = format!("/v1/jobs/{id}");
    let job = Arc::new(Job::new(id, name, analyses, request));
    app.store.submit(job.clone())?;
    let headers = [(header::LOCATION, location)];
    Ok((StatusCode::ACCEPTED, headers, Json(job.status())).into_response())
}

/// A name for a job that nobody can guess.
fn new_id() -> Option<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn find(app: &App, id: &str) -> ApiResult<Arc<Job>> {
    app.store.find(id).ok_or_else(|| ApiError::not_found("job; it may have been removed"))
}

#[derive(Serialize)]
struct JobList {
    jobs: Vec<JobEntry>,
}

#[derive(Serialize)]
struct JobEntry {
    id: String,
    name: Option<String>,
    state: crate::job::State,
}

async fn list(State(app): Shared) -> Json<JobList> {
    let entry = |job: Arc<Job>| JobEntry {
        id: job.id.clone(),
        name: job.name.clone(),
        state: job.read().state,
    };
    Json(JobList { jobs: app.store.list().into_iter().map(entry).collect() })
}

async fn status(State(app): Shared, Path(id): Path<String>) -> ApiResult<Json<Status>> {
    Ok(Json(find(&app, &id)?.status()))
}

async fn cancel(State(app): Shared, Path(id): Path<String>) -> ApiResult<Response> {
    let job = find(&app, &id)?;
    app.store.cancel(&job, Stop::Client);
    Ok((StatusCode::ACCEPTED, Json(job.status())).into_response())
}

async fn remove(State(app): Shared, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.store.remove(&*find(&app, &id)?);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize)]
struct TableList {
    tables: Vec<TableEntry>,
}

/// A table without its numbers.
#[derive(Serialize)]
struct TableEntry {
    /// The number to ask for.
    table: usize,
    /// The point of the sweep, from 1, and its parameters.
    point: usize,
    parameters: BTreeMap<String, f64>,
    analysis: &'static str,
    complex: bool,
    has_scale: bool,
    rows: usize,
    complete: bool,
    /// Whether rows are still being added.
    running: bool,
    columns: Vec<ColumnInfo>,
    /// The vectors at the pins of Verilog modules.
    buses: Vec<BusInfo>,
}

/// Columns that are the bits of one number.
#[derive(Serialize)]
struct BusInfo {
    name: String,
    /// The columns, the highest bit first.
    bits: Vec<String>,
}

impl BusInfo {
    fn of(bus: &Bus, info: &TableInfo) -> Self {
        let bits = bus.columns.iter().map(|column| info.variables[*column].name.clone());
        Self { name: bus.name.clone(), bits: bits.collect() }
    }
}

async fn tables(State(app): Shared, Path(id): Path<String>) -> ApiResult<Json<TableList>> {
    let job = find(&app, &id)?;
    let record = job.read();
    let entry = |(index, stored): (usize, &StoredTable)| {
        let info = &stored.table.info;
        let variation = record.points.get(stored.point).map(|point| point.variation.values());
        TableEntry {
            table: index,
            point: stored.point + 1,
            parameters: variation.into_iter().flatten().collect(),
            analysis: info.analysis,
            complex: info.complex,
            has_scale: info.has_scale(),
            rows: stored.table.rows(),
            complete: stored.table.complete,
            running: !stored.closed,
            columns: resolve(info, &[]).unwrap_or_default().iter().map(ColumnInfo::of).collect(),
            buses: Bus::known(&record.buses, info)
                .iter()
                .map(|bus| BusInfo::of(bus, info))
                .collect(),
        }
    };
    Ok(Json(TableList { tables: record.tables.iter().enumerate().map(entry).collect() }))
}

/// How a client wants a table.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TableQuery {
    #[serde(default)]
    format: Format,
    /// Signals, separated by commas.
    signals: Option<String>,
    from: Option<f64>,
    to: Option<f64>,
    points: Option<usize>,
    /// Bits to show as one signal in a value change dump, with semicolons between the buses.
    bus: Option<String>,
}

/// Most buses in one request.
const MOST_BUSES: usize = 100;

impl TableQuery {
    /// What a value change dump of the table shows: every digital signal at all times, and the
    /// analog ones that `signals` names.
    fn dump_options(&self, info: &TableInfo, known: &[BusSpec]) -> Result<VcdOptions, String> {
        if self.from.is_some() || self.to.is_some() || self.points.is_some() {
            return Err("`from`, `to` and `points` do not work with `format=vcd`".to_owned());
        }
        let mut buses = Bus::known(known, info);
        let asked: Vec<&str> = self.bus.iter().flat_map(|list| list.split(';')).collect();
        if asked.len() > MOST_BUSES {
            return Err(format!("`bus` can have {MOST_BUSES} buses"));
        }
        for text in asked {
            buses.push(Bus::parse(text, info)?);
        }
        let names = self.signals.as_deref().map(split_names).unwrap_or_default();
        let analog = if names.iter().any(|name| name.eq_ignore_ascii_case("all")) {
            analog_columns(info)
        } else {
            let column = |signal: Signal| {
                let name = &signal.variable.name;
                signal.as_column().ok_or_else(|| {
                    format!("`{name}` is not one signal, and `format=vcd` takes no others")
                })
            };
            let signals = names.iter().map(|name| Signal::resolve(info, name).and_then(column));
            signals.collect::<Result<_, _>>()?
        };
        Ok(VcdOptions { buses, analog, ..VcdOptions::default() })
    }
}

async fn table(
    State(app): Shared,
    Path((id, number)): Path<(String, usize)>,
    query: Result<Query<TableQuery>, QueryRejection>,
) -> ApiResult<Response> {
    let Query(query) = query?;
    let job = find(&app, &id)?;
    let (stored, saves, buses, title) = {
        let record = job.read();
        let stored = record.tables.get(number).ok_or_else(|| ApiError::not_found("table"))?;
        if !stored.closed {
            let message = "this table is still growing; follow `events` or wait";
            return Err(ApiError::new(StatusCode::CONFLICT, "running", message));
        }
        let mut title = record.title.clone();
        let variation = record.points.get(stored.point).map(|point| &point.variation);
        if let Some(variation) = variation.filter(|variation| !variation.is_nominal()) {
            title += &format!(" [{variation}]");
        }
        (stored.table.clone(), record.saves.clone(), record.buses.clone(), title)
    };
    let format = query.format;
    // Long tables take a moment to search, which must not hold up others.
    let prepared = tokio::task::spawn_blocking(move || -> ApiResult<Box<dyn Pieces>> {
        if format == Format::Vcd {
            let options = query.dump_options(&stored.info, &buses);
            let options = options.map_err(ApiError::bad_request)?;
            return dump(stored, &options).map_err(|e| ApiError::bad_request(e.to_string()));
        }
        if query.bus.is_some() {
            return Err(ApiError::bad_request("`bus` works only with `format=vcd`"));
        }
        let mut names = match &query.signals {
            Some(list) => split_names(list),
            None => saved(&stored.info, &saves),
        };
        if names.iter().any(|name| name.eq_ignore_ascii_case("all")) {
            names.clear();
        }
        let signals = resolve(&stored.info, &names).map_err(ApiError::bad_request)?;
        let window = Window { from: query.from, to: query.to, points: query.points };
        let rows = pick(&stored, &signals, &window);
        Ok(pieces(Selected { table: stored, names, signals, rows, title }, format)?)
    });
    let prepared = prepared.await.map_err(|_| ApiError::internal())??;
    let headers = [(header::CONTENT_TYPE, format.content_type())];
    Ok((headers, Body::from_stream(chunks(prepared))).into_response())
}

/// Makes each piece when the client has taken the one before.
fn chunks(pieces: Box<dyn Pieces>) -> impl Stream<Item = std::io::Result<Vec<u8>>> + Send {
    stream::unfold(Some(pieces), |pieces| async {
        let mut pieces = pieces?;
        match pieces.next() {
            Ok(Some(bytes)) => Some((Ok(bytes), Some(pieces))),
            Ok(None) => None,
            // The connection breaks, so the client sees that something is missing.
            Err(error) => Some((Err(std::io::Error::other(error.to_string())), None)),
        }
    })
}

#[derive(Serialize)]
struct MeasurementList {
    points: Vec<PointResults>,
}

/// What `.meas` and `.four` found at one point.
#[derive(Serialize)]
struct PointResults {
    point: usize,
    parameters: BTreeMap<String, f64>,
    measurements: Vec<MeasurementInfo>,
    fourier: Vec<FourierInfo>,
}

#[derive(Serialize)]
struct MeasurementInfo {
    name: String,
    analysis: &'static str,
    /// Absent when the measurement failed, and `error` says why.
    value: Option<f64>,
    error: Option<String>,
}

#[derive(Serialize)]
struct FourierInfo {
    signal: String,
    fundamental: f64,
    dc: Option<f64>,
    thd_percent: Option<f64>,
    harmonics: Vec<HarmonicInfo>,
    error: Option<String>,
}

#[derive(Serialize)]
struct HarmonicInfo {
    frequency: f64,
    magnitude: f64,
    phase: f64,
}

async fn measurements(
    State(app): Shared,
    Path(id): Path<String>,
) -> ApiResult<Json<MeasurementList>> {
    let job = find(&app, &id)?;
    let record = job.read();
    let points = record.points.iter().enumerate().map(|(index, point)| PointResults {
        point: index + 1,
        parameters: point.variation.values().collect(),
        measurements: point.measurements.iter().map(measurement).collect(),
        fourier: point.fourier.iter().map(fourier).collect(),
    });
    Ok(Json(MeasurementList { points: points.collect() }))
}

fn measurement((analysis, found): &(&'static str, Measurement)) -> MeasurementInfo {
    MeasurementInfo {
        name: found.name.clone(),
        analysis,
        value: found.value.as_ref().ok().copied(),
        error: found.value.as_ref().err().map(ToString::to_string),
    }
}

fn fourier(found: &FourierOutcome) -> FourierInfo {
    let result = found.result.as_ref();
    let harmonic = |harmonic: &Harmonic| HarmonicInfo {
        frequency: harmonic.frequency,
        magnitude: harmonic.magnitude,
        phase: harmonic.phase,
    };
    FourierInfo {
        signal: found.signal.clone(),
        fundamental: found.frequency,
        dc: result.ok().map(|four| four.dc),
        thd_percent: result.ok().and_then(Fourier::total_harmonic_distortion),
        harmonics: result.map_or(&[][..], |four| &four.harmonics).iter().map(harmonic).collect(),
        error: result.err().cloned(),
    }
}

/// What a client wants to follow.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct FollowQuery {
    signals: Option<String>,
    rows: Option<bool>,
}

async fn follow(
    State(app): Shared,
    Path(id): Path<String>,
    query: Result<Query<FollowQuery>, QueryRejection>,
    headers: HeaderMap,
) -> ApiResult<Response> {
    let Query(query) = query?;
    let job = find(&app, &id)?;
    let last = headers.get("last-event-id").and_then(|id| id.to_str().ok());
    // This answer tells a browser not to connect again.
    if last == Some(END) {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    let at = last.and_then(Position::after).unwrap_or_default();
    let Ok(seat) = app.seats.clone().try_acquire_owned() else {
        return Err(ApiError::busy("too many clients follow jobs; ask for the status instead"));
    };
    let names = query.signals.as_deref().map(split_names).unwrap_or_default();
    let wish = Wish { rows: query.rows.unwrap_or(true), names };
    let events = events(job, wish, at, app.closing.subscribe(), seat);
    Ok(sse(events).into_response())
}

fn sse(
    events: impl Stream<Item = Result<axum::response::sse::Event, Infallible>> + Send + 'static,
) -> impl IntoResponse {
    // Proxies such as nginx would otherwise hold events back.
    let headers = [("x-accel-buffering", "no")];
    (headers, Sse::new(events).keep_alive(KeepAlive::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_description_has_every_path() {
        let description: serde_json::Value = serde_json::from_str(OPENAPI).unwrap();
        let mut described: Vec<&String> =
            description["paths"].as_object().unwrap().keys().collect();
        let mut routes = routes().map(|(path, _)| path);
        described.sort();
        routes.sort_unstable();
        assert_eq!(described, routes);
        assert_eq!(description["info"]["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn ids_are_long_and_differ() {
        let ids = [new_id().unwrap(), new_id().unwrap()];
        assert!(ids[0] != ids[1] && ids.iter().all(|id| id.len() == 32));
    }
}
