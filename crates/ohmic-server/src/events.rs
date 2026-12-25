//! Follows a job live, as Server-Sent Events.
//!
//! News only flows from the server to the client, so a plain HTTP answer that
//! never ends is enough: it needs no second protocol, passes ordinary proxies,
//! works with `curl`, and browsers connect again by themselves. Every message
//! names its position, and a client that comes back gets only what it missed.
//!
//! Nothing is queued for a slow client. Each message is made from the stored
//! tables when the client is ready for it, so it costs the server no memory.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::response::sse::Event;
use futures_util::{Stream, stream};
use serde::Serialize;
use tokio::sync::{OwnedSemaphorePermit, watch};

use crate::encode::{ColumnInfo, value};
use crate::job::{Job, Progress, Record};
use crate::select::{resolve, saved};

/// Most numbers in one message.
const NUMBERS: usize = 16 << 10;
/// Pause between looking for news, which collects small steps into one message.
const PAUSE: Duration = Duration::from_millis(50);
/// The position after the last message.
pub(crate) const END: &str = "end";

/// What a client wants to follow.
pub(crate) struct Wish {
    /// Whether to send rows, and not only progress.
    pub(crate) rows: bool,
    /// Signals to send. Empty means those that the netlist saves.
    pub(crate) names: Vec<String>,
}

/// The first table and row that the client has not seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Position {
    table: usize,
    row: usize,
}

impl Position {
    /// Reads the id of the last message that a client got.
    pub(crate) fn after(id: &str) -> Option<Self> {
        let (table, row) = id.split_once('.')?;
        Some(Self { table: table.parse().ok()?, row: row.parse().ok()? })
    }

    fn id(self) -> String {
        format!("{}.{}", self.table, self.row)
    }
}

/// One client.
struct Follower {
    job: Arc<Job>,
    wish: Wish,
    at: Position,
    /// Whether the columns of the table at `at` were described.
    described: bool,
    reported: Option<Progress>,
    news: watch::Receiver<()>,
    closing: watch::Receiver<bool>,
    ended: bool,
    /// Counts this client until it goes.
    _seat: OwnedSemaphorePermit,
}

/// The messages for one client.
pub(crate) fn events(
    job: Arc<Job>,
    wish: Wish,
    at: Position,
    closing: watch::Receiver<bool>,
    seat: OwnedSemaphorePermit,
) -> impl Stream<Item = Result<Event, Infallible>> + Send {
    let follower = Follower {
        news: job.follow(),
        job,
        wish,
        at,
        described: false,
        reported: None,
        closing,
        ended: false,
        _seat: seat,
    };
    stream::unfold(follower, |mut follower| async {
        let event = follower.next().await?;
        Some((Ok(event), follower))
    })
}

impl Follower {
    async fn next(&mut self) -> Option<Event> {
        if self.ended {
            return None;
        }
        loop {
            self.news.mark_unchanged();
            if let Some(event) = self.look() {
                return Some(event);
            }
            tokio::select! {
                _ = self.closing.wait_for(|closing| *closing) => return None,
                changed = self.news.changed() => changed.ok()?,
            }
            tokio::time::sleep(PAUSE).await;
        }
    }

    /// The next message, if there is something to say.
    fn look(&mut self) -> Option<Event> {
        let job = self.job.clone();
        let record = job.read();
        if self.reported.as_ref() != Some(&record.progress) {
            self.reported = Some(record.progress.clone());
            return Some(message("progress", None, &record.progress));
        }
        if self.wish.rows
            && let Some(event) = self.rows(&record)
        {
            return Some(event);
        }
        if !record.state.is_over() {
            return None;
        }
        drop(record);
        self.ended = true;
        Some(message(END, Some(END.to_owned()), &job.status()))
    }

    fn rows(&mut self, record: &Record) -> Option<Event> {
        loop {
            let stored = record.tables.get(self.at.table)?;
            let table = &stored.table;
            let names = if self.wish.names.is_empty() {
                saved(&table.info, &record.saves)
            } else {
                self.wish.names.clone()
            };
            // One list of names serves tables of several analyses.
            let known = |name: &String| resolve(&table.info, std::slice::from_ref(name)).is_ok();
            let known: Vec<String> = names.iter().filter(|name| known(name)).cloned().collect();
            let wanted = names.is_empty() || !known.is_empty();
            let signals = if wanted { resolve(&table.info, &known).ok()? } else { Vec::new() };
            if wanted && !self.described {
                self.described = true;
                let described = Described {
                    table: self.at.table,
                    point: stored.point + 1,
                    analysis: table.info.analysis,
                    complex: table.info.complex,
                    has_scale: table.info.has_scale(),
                    columns: signals.iter().map(ColumnInfo::of).collect(),
                };
                return Some(message("table", Some(self.at.id()), &described));
            }
            let from = self.at.row;
            let room = (NUMBERS / signals.len().max(1)).max(1);
            let to = table.rows().min(from.saturating_add(room));
            if wanted && from < to {
                let part = |signal, imaginary| {
                    (from..to).map(|row| value(table, signal, row, imaginary)).collect()
                };
                let columns = signals.iter().map(|signal| part(signal, false)).collect();
                let imaginary = signals.iter().map(|signal| part(signal, true)).collect();
                let imaginary = table.info.complex.then_some(imaginary);
                self.at.row = to;
                let rows = Rows { table: self.at.table, from, columns, imaginary };
                return Some(message("rows", Some(self.at.id()), &rows));
            }
            if !stored.closed {
                return None;
            }
            self.at = Position { table: self.at.table + 1, row: 0 };
            self.described = false;
        }
    }
}

/// Announces a table before its rows.
#[derive(Serialize)]
struct Described {
    table: usize,
    point: usize,
    analysis: &'static str,
    complex: bool,
    has_scale: bool,
    columns: Vec<ColumnInfo>,
}

/// New rows, column by column.
#[derive(Serialize)]
struct Rows {
    table: usize,
    /// The number of the first row, from zero.
    from: usize,
    columns: Vec<Vec<f64>>,
    /// The imaginary parts, for a complex table.
    #[serde(skip_serializing_if = "Option::is_none")]
    imaginary: Option<Vec<Vec<f64>>>,
}

fn message(name: &str, id: Option<String>, data: &impl Serialize) -> Event {
    let event = Event::default().event(name);
    let event = match id {
        Some(id) => event.id(id),
        None => event,
    };
    // These types hold nothing that JSON cannot express.
    let text = serde_json::to_string(data).unwrap_or_else(|_| "null".to_owned());
    event.data(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_read_back() {
        let at = Position { table: 3, row: 170 };
        assert_eq!(Position::after(&at.id()), Some(at));
        for bad in ["", "3", "3.", ".4", "a.b", "-1.2", "1.2.3"] {
            assert_eq!(Position::after(bad), None, "{bad}");
        }
    }
}
