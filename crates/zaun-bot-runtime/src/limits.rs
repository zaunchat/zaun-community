//! Per-bot resource limits (ADR-0019 §2).

use std::time::Duration;

use wasmtime::{StoreLimits, StoreLimitsBuilder};

/// How often the shared engine advances its epoch; CPU deadlines are counted in these ticks.
pub const EPOCH_TICK: Duration = Duration::from_millis(10);

/// What one bot instance may use. The host lowers a manifest's request to the operator's
/// ceiling before building this.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Linear memory and tables, bytes (default 64 MiB).
    pub memory_bytes: usize,
    /// Time one export call may run in the guest, ms (default 500). Time spent waiting on
    /// blocking host calls (engine answers, HTTP, joining voice) does not count.
    pub cpu_ms_per_call: u32,
    /// Wall time one export call may take at all, host waits included, ms (default 30 000;
    /// never below `cpu_ms_per_call`): a bot looping on quick host calls is still stopped.
    pub wall_ms_per_call: u32,
    /// Key-value storage, bytes (0: no storage).
    pub storage_bytes: u64,
    /// Inputs waiting for the bot; beyond it `deliver` reports the bot busy.
    pub queue_len: usize,
    /// HTTP requests (`fetch`, `fetch-stream`) per minute, refilled evenly (default 120);
    /// past it a request fails at once with a `transport` error that says how long to wait.
    pub http_per_minute: u32,
    /// Storage writes per minute, refilled evenly (default 600); past it a write fails with
    /// `RATE_LIMITED` and `retry-after-ms`.
    pub storage_writes_per_minute: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_bytes: 64 << 20,
            cpu_ms_per_call: 500,
            wall_ms_per_call: 30_000,
            storage_bytes: 0,
            queue_len: 256,
            http_per_minute: HTTP_PER_MINUTE,
            storage_writes_per_minute: STORAGE_WRITES_PER_MINUTE,
        }
    }
}

/// HTTP requests per minute a bot gets unless the host says otherwise.
pub const HTTP_PER_MINUTE: u32 = 120;
/// Storage writes per minute a bot gets unless the host says otherwise.
pub const STORAGE_WRITES_PER_MINUTE: u32 = 600;

/// Linear memories per bot: one, so `memory_bytes` bounds the bot's whole memory.
pub const MEMORIES: usize = 1;
/// Tables per bot.
pub const TABLES: usize = 4;
/// Elements per table.
pub const TABLE_ELEMENTS: usize = 1 << 16;

impl Limits {
    /// Each field the smaller of the two.
    #[must_use]
    pub fn min(self, ceiling: Self) -> Self {
        Self {
            memory_bytes: self.memory_bytes.min(ceiling.memory_bytes),
            cpu_ms_per_call: self.cpu_ms_per_call.min(ceiling.cpu_ms_per_call),
            wall_ms_per_call: self.wall_ms_per_call.min(ceiling.wall_ms_per_call),
            storage_bytes: self.storage_bytes.min(ceiling.storage_bytes),
            queue_len: self.queue_len.min(ceiling.queue_len),
            http_per_minute: self.http_per_minute.min(ceiling.http_per_minute),
            storage_writes_per_minute: self
                .storage_writes_per_minute
                .min(ceiling.storage_writes_per_minute),
        }
    }

    /// The epoch ticks until a call's first deadline check (at least one): the smaller of
    /// the CPU and wall limits, so neither is overrun by more than a tick.
    #[must_use]
    pub fn deadline_ticks(self) -> u64 {
        let tick = u64::try_from(EPOCH_TICK.as_millis()).unwrap_or(10).max(1);
        let ms = self.cpu_ms_per_call.min(self.wall_ms_per_call.max(1));
        (u64::from(ms) / tick).max(1)
    }

    /// The wasmtime store limiter. `memory_size` bounds each linear memory, so a store gets
    /// one: the bot's whole memory is its grant. Tables are few and short (a table element is
    /// host memory outside that grant). Every released zaun-bot package, the JavaScript ones
    /// included, runs within these (`tests/packages.rs`).
    #[must_use]
    pub fn store_limits(self) -> StoreLimits {
        StoreLimitsBuilder::new()
            .memory_size(self.memory_bytes)
            .memories(MEMORIES)
            .tables(TABLES)
            .table_elements(TABLE_ELEMENTS)
            .instances(64)
            .trap_on_grow_failure(false)
            .build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_takes_each_smaller_field() {
        let a = Limits {
            memory_bytes: 10,
            cpu_ms_per_call: 900,
            wall_ms_per_call: 5,
            storage_bytes: 5,
            queue_len: 3,
            http_per_minute: 7,
            storage_writes_per_minute: 70,
        };
        let b = Limits {
            memory_bytes: 20,
            cpu_ms_per_call: 100,
            wall_ms_per_call: 9,
            storage_bytes: 1,
            queue_len: 9,
            http_per_minute: 9,
            storage_writes_per_minute: 50,
        };
        assert_eq!(
            a.min(b),
            Limits {
                memory_bytes: 10,
                cpu_ms_per_call: 100,
                wall_ms_per_call: 5,
                storage_bytes: 1,
                queue_len: 3,
                http_per_minute: 7,
                storage_writes_per_minute: 50,
            }
        );
    }

    #[test]
    fn deadline_ticks_round_down_but_never_zero() {
        let l = |ms| Limits {
            cpu_ms_per_call: ms,
            ..Limits::default()
        };
        assert_eq!(l(500).deadline_ticks(), 50);
        assert_eq!(l(15).deadline_ticks(), 1);
        assert_eq!(l(0).deadline_ticks(), 1);
    }
}
