pub mod in_file;
pub mod in_memory;

use std::time::Duration;

use log::debug;
use r2d2::{HandleEvent, Pool};
use r2d2_sqlite::{SqliteConnectionManager, rusqlite::Connection};

use crate::{
    database::{DatabasePool, builder::in_memory::DatabaseInMemory},
    errors::{DatabaseError, Result},
};

#[derive(Clone)]
pub enum JournalMode {
    Delete,
    Truncate,
    Persist,
    Memory,
    Wal,
    Off,
}
pub fn literal_for(journal_mode: &JournalMode) -> String {
    match journal_mode {
        JournalMode::Delete => "DELETE",
        JournalMode::Memory => "MEMORY",
        JournalMode::Persist => "PERSIST",
        JournalMode::Wal => "WAL",
        JournalMode::Off => "OFF",
        JournalMode::Truncate => "TRUNCATE",
    }
    .to_string()
}

/// Value of `PRAGMA synchronous`: how often SQLite waits for the data to reach the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Synchronous {
    /// Never syncs: fastest, but an OS crash or power loss can corrupt the database.
    Off,
    /// Syncs at the critical moments only. With `JournalMode::Wal` it can't corrupt the database,
    /// though a power loss may roll back the latest commits; outside WAL mode it can.
    Normal,
    /// Syncs on every commit. SQLite's default.
    Full,
    /// Like `Full`, also syncing the directory of a deleted rollback journal.
    Extra,
}

pub fn synchronous_literal_for(synchronous: Synchronous) -> &'static str {
    match synchronous {
        Synchronous::Off => "OFF",
        Synchronous::Normal => "NORMAL",
        Synchronous::Full => "FULL",
        Synchronous::Extra => "EXTRA",
    }
}

/// What every connection of a pool is set up with when opened.
#[derive(Clone)]
struct ConnectionSettings {
    foreign_keys: bool,
    journal_mode: JournalMode,
    synchronous: Option<Synchronous>,
    busy_timeout: Duration,
    statement_cache_capacity: Option<usize>,
    cache_size_kib: Option<u32>,
    mmap_size: Option<u64>,
}

impl ConnectionSettings {
    fn apply(&self, conn: &Connection) -> crate::rusqlite::Result<()> {
        if self.foreign_keys {
            conn.execute_batch("PRAGMA foreign_keys = ON;")?
        }
        conn.execute_batch(&format!(
            "PRAGMA journal_mode =  {};",
            literal_for(&self.journal_mode)
        ))?;
        // After the journal mode, as the safe levels depend on it
        if let Some(synchronous) = self.synchronous {
            conn.execute_batch(&format!(
                "PRAGMA synchronous = {};",
                synchronous_literal_for(synchronous)
            ))?;
        }
        if let Some(kib) = self.cache_size_kib {
            conn.execute_batch(&format!("PRAGMA cache_size = -{kib};"))?;
        }
        if let Some(bytes) = self.mmap_size {
            conn.execute_batch(&format!("PRAGMA mmap_size = {bytes};"))?;
        }
        if let Some(capacity) = self.statement_cache_capacity {
            conn.set_prepared_statement_cache_capacity(capacity);
        }

        conn.busy_timeout(self.busy_timeout)
    }
}

/// TypeState marker: a database location has been set.
#[derive(Clone)]
pub struct DatabaseInFile(String);

#[derive(Clone)]
pub struct DatabaseConnectionBuilder<L = DatabaseInMemory> {
    location: L,
    pool_size: u32,
    min_idle: Option<u32>,
    connection_timeout: Duration,
    busy_timeout: Duration,
    foreign_keys: bool,
    journal_mode: JournalMode,
    synchronous: Option<Synchronous>,
    statement_cache_capacity: Option<usize>,
    cache_size_kib: Option<u32>,
    mmap_size: Option<u64>,
    slow_statement_threshold: Option<Duration>,
    /// Initial contents of an in-memory database, as given by `DatabasePool::serialize`.
    #[cfg(feature = "serialize")]
    contents: Option<std::sync::Arc<[u8]>>,
}

impl Default for DatabaseConnectionBuilder<DatabaseInMemory> {
    fn default() -> Self {
        Self {
            location: DatabaseInMemory,
            pool_size: 1,
            min_idle: None,
            busy_timeout: Duration::from_secs(0),
            connection_timeout: Duration::from_secs(5),
            foreign_keys: false,
            journal_mode: JournalMode::Memory,
            synchronous: None,
            statement_cache_capacity: None,
            cache_size_kib: None,
            mmap_size: None,
            slow_statement_threshold: None,
            #[cfg(feature = "serialize")]
            contents: None,
        }
    }
}

impl<L> DatabaseConnectionBuilder<L> {
    pub fn connection_timeout(mut self, value: Duration) -> Self {
        self.connection_timeout = value;
        self
    }
    pub fn enable_foreign_keys(mut self) -> Self {
        self.foreign_keys = true;
        self
    }
    /// Sets `PRAGMA synchronous` on every connection. Without it, SQLite's default (`FULL`) is
    /// kept.
    pub fn synchronous(mut self, value: Synchronous) -> Self {
        self.synchronous = Some(value);
        self
    }

    /// Sets how many prepared statements each connection keeps cached for reuse. Without it,
    /// rusqlite's default (16) is kept: an application running more distinct statements than
    /// that prepares most of them again on every run.
    pub fn statement_cache_capacity(mut self, value: usize) -> Self {
        self.statement_cache_capacity = Some(value);
        self
    }

    /// Sets the page cache of every connection, in KiB (`PRAGMA cache_size = -value`). Without
    /// it, SQLite's default (2 MiB) is kept.
    pub fn cache_size_kib(mut self, value: u32) -> Self {
        self.cache_size_kib = Some(value);
        self
    }

    /// Sets `PRAGMA mmap_size` on every connection: up to `value` bytes of the database are read
    /// through memory-mapped I/O, straight from the OS page cache and shared by every connection,
    /// instead of copied into each one's page cache. Without it, SQLite's default (usually 0,
    /// off) is kept. An I/O error while reading the mapped file, such as a failing disk, then
    /// crashes the process with `SIGBUS` instead of failing the query.
    pub fn mmap_size(mut self, value: u64) -> Self {
        self.mmap_size = Some(value);
        self
    }

    /// Logs a warning with every statement, and every transaction commit, that takes longer than
    /// `value`. The threshold is process-wide: it is set when the pool is built, and the latest
    /// pool built with one sets it for every pool. Without it, nothing is warned of.
    pub fn slow_statement_threshold(mut self, value: Duration) -> Self {
        self.slow_statement_threshold = Some(value);
        self
    }

    /// What every connection of the pool is set up with when opened.
    fn connection_settings(&self) -> ConnectionSettings {
        ConnectionSettings {
            foreign_keys: self.foreign_keys,
            journal_mode: self.journal_mode.clone(),
            synchronous: self.synchronous,
            busy_timeout: self.busy_timeout,
            statement_cache_capacity: self.statement_cache_capacity,
            cache_size_kib: self.cache_size_kib,
            mmap_size: self.mmap_size,
        }
    }

    fn build_with_manager(
        self,
        name: &str,
        manager: SqliteConnectionManager,
        pool_size: u32,
        min_idle: Option<u32>,
        label: String,
    ) -> Result<DatabasePool> {
        debug!(
            "Creating pool '{}' to '{}' with size: {} and connection timeout: {} ms ...",
            name,
            label,
            pool_size,
            self.connection_timeout.as_millis()
        );

        let pool = Pool::builder()
            .max_size(pool_size)
            .min_idle(min_idle)
            .connection_timeout(self.connection_timeout)
            .event_handler(Box::new(ConnectionLogger {
                conn_name: name.to_string(),
            }))
            .build(manager)
            .map_err(|e| DatabaseError::Connection(label, e))?;
        debug!("Pool '{}' created", name);

        if let Some(threshold) = self.slow_statement_threshold {
            crate::builders::set_slow_statement_threshold(threshold);
        }

        Ok(DatabasePool::new(pool))
    }
}

#[derive(Debug)]
struct ConnectionLogger {
    conn_name: String,
}
impl HandleEvent for ConnectionLogger {
    fn handle_acquire(&self, event: r2d2::event::AcquireEvent) {
        debug!(
            "Acquired connection '{}::{}'...",
            self.conn_name,
            event.connection_id()
        );
    }
    fn handle_release(&self, event: r2d2::event::ReleaseEvent) {
        debug!(
            "Released connection '{}::{}'...",
            self.conn_name,
            event.connection_id()
        );
    }
}
