pub mod delete;
pub mod insert;
pub mod select;
pub mod update;

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use log::{Level, debug, log_enabled, warn};

use super::types::value::Value;

pub trait QueryBuilder<T> {
    fn new() -> Self;
}

/// Threshold above which statements are warned of as slow, in microseconds; `u64::MAX` when
/// there is none.
static SLOW_STATEMENT_THRESHOLD_US: AtomicU64 = AtomicU64::new(u64::MAX);

/// Sets the process-wide threshold above which statements and commits are warned of as slow.
pub(crate) fn set_slow_statement_threshold(threshold: Duration) {
    let micros = u64::try_from(threshold.as_micros()).unwrap_or(u64::MAX - 1);
    SLOW_STATEMENT_THRESHOLD_US.store(micros.min(u64::MAX - 1), Ordering::Relaxed);
}

fn slow_statement_threshold() -> Option<Duration> {
    match SLOW_STATEMENT_THRESHOLD_US.load(Ordering::Relaxed) {
        u64::MAX => None,
        micros => Some(Duration::from_micros(micros)),
    }
}

/// Warns of `what` if it took `elapsed`, above the slow statement threshold, building the
/// description only then.
pub(crate) fn warn_if_slow(elapsed: Duration, what: impl FnOnce() -> String) {
    if slow_statement_threshold().is_some_and(|threshold| elapsed > threshold) {
        warn!("Slow {} ({:.3} ms)", what(), elapsed.as_secs_f64() * 1e3);
    }
}

/// Whether statements have to be timed: to log their duration, or to warn of the slow ones.
pub(crate) fn timing_enabled() -> bool {
    log_enabled!(Level::Debug) || slow_statement_threshold().is_some()
}

/// `sql` with its `?` placeholders replaced by `params`, as logged.
fn interpolate<'a>(sql: &str, params: impl IntoIterator<Item = &'a Value>) -> String {
    let mut params = params.into_iter();
    let mut sentence = String::with_capacity(sql.len());
    for ch in sql.chars() {
        if ch != '?' {
            sentence.push(ch);
            continue;
        }
        match params.next() {
            Some(Value::Text(text)) => {
                sentence.push('\'');
                sentence.push_str(text);
                sentence.push('\'');
            }
            Some(param) => sentence.push_str(&param.to_sql_str()),
            None => sentence.push('?'),
        }
    }
    sentence
}

/// A statement being run: logs it on start and, on [`finish`](Self::finish), the rows it
/// affected and its duration, warning of it if slow. The interpolation of its parameters is
/// only built when it is logged, since it is O(statement + params), and the statement is only
/// timed when [`timing_enabled`].
pub(crate) struct QueryLog<'a, P> {
    sql: &'a str,
    params: P,
    started: Option<Instant>,
}

impl<'a, P> QueryLog<'a, P>
where
    P: IntoIterator<Item = &'a Value> + Clone,
{
    pub(crate) fn start(sql: &'a str, params: P) -> Self {
        if log_enabled!(Level::Debug) {
            debug!("Running statement \"{}\"", interpolate(sql, params.clone()));
        }
        Self {
            sql,
            params,
            started: timing_enabled().then(Instant::now),
        }
    }

    pub(crate) fn finish(self, rows: usize, action: &str) {
        let Some(started) = self.started else {
            return;
        };
        let elapsed = started.elapsed();
        let s = if rows == 1 { "" } else { "s" };
        debug!(
            "{} {} row{} in {:.3} ms",
            action,
            rows,
            s,
            elapsed.as_secs_f64() * 1e3
        );
        warn_if_slow(elapsed, || {
            format!("statement \"{}\"", interpolate(self.sql, self.params))
        });
    }
}
