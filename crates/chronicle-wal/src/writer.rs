//! The WAL writer (ARCHITECTURE.md section 9.4). Owns its sink and
//! one reused encode buffer sized to the largest frame, and applies
//! the configured sync policy per frame. The sink is a trait so tests
//! can count sync calls without a filesystem (INV-WAL-6).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::error::WalError;
use crate::frame::{WalCommand, encode_frame, encode_frame_append};
use crate::reader::{ScanReport, scan_reader_with};

/// When the writer asks the operating system to make frames durable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncPolicy {
    /// Sync after every frame. The default, and the only policy the
    /// durability claim holds under.
    Always,
    /// Sync only when the caller takes a snapshot or closes.
    OnSnapshot,
    /// Never sync. For tests and benchmarks only.
    Never,
}

/// A byte sink that can be synced to durable storage. Implemented by
/// [`File`] for real logs and by test doubles that count syncs.
pub trait WalSink: Write {
    /// Flush this sink's bytes to durable storage.
    ///
    /// # Errors
    ///
    /// Returns the underlying I/O error.
    fn sync_data(&mut self) -> io::Result<()>;
}

impl WalSink for File {
    fn sync_data(&mut self) -> io::Result<()> {
        Self::sync_data(self)
    }
}

/// Appends frames to one log, in sequence order. The writer does not
/// track sequence numbers itself: the caller passes the sequence the
/// book assigned, which is the frame's authoritative seq.
pub struct WalWriter<S: WalSink> {
    sink: S,
    buffer: Vec<u8>,
    policy: SyncPolicy,
}

impl WalWriter<File> {
    /// Open a log file for appending, creating it when missing.
    /// Existing content is kept: reopening a log to continue it is
    /// the normal crash recovery flow.
    ///
    /// # Errors
    ///
    /// Returns [`WalError::Io`] when the file cannot be opened.
    pub fn open(path: &Path, policy: SyncPolicy) -> Result<Self, WalError> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| WalError::io("open WAL file", e))?;
        Ok(Self::new(file, policy))
    }

    /// Open a log file for appending after truncating any torn trailing
    /// crash bytes past `valid_bytes`, preventing mid-log holes if the
    /// previous process crashed mid-frame write.
    ///
    /// # Errors
    ///
    /// Returns [`WalError::Io`] when opening, inspecting, truncating, or
    /// syncing the file fails, or when the existing file is shorter than
    /// `valid_bytes`.
    pub fn open_at(path: &Path, valid_bytes: u64, policy: SyncPolicy) -> Result<Self, WalError> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| WalError::io("open WAL file for resume", e))?;
        let current_len = file
            .metadata()
            .map_err(|e| WalError::io("stat WAL file for resume", e))?
            .len();
        if current_len < valid_bytes {
            return Err(WalError::io(
                "resume WAL at valid_bytes",
                io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("WAL length {current_len} is shorter than valid_bytes {valid_bytes}"),
                ),
            ));
        }
        if current_len > valid_bytes {
            file.set_len(valid_bytes)
                .map_err(|e| WalError::io("truncate torn WAL tail", e))?;
            file.sync_all()
                .map_err(|e| WalError::io("sync truncated WAL", e))?;
        }
        drop(file);
        Self::open(path, policy)
    }
}

/// Truncate trailing torn bytes past `valid_bytes` and sync the file.
///
/// # Errors
///
/// Returns [`WalError::Io`] if opening, stat'ing, truncating, or
/// syncing `path` fails, or if `path` is shorter than `valid_bytes`.
pub fn truncate_torn_tail(path: &Path, valid_bytes: u64) -> Result<(), WalError> {
    let file = OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|e| WalError::io("open WAL for truncation", e))?;
    let current_len = file
        .metadata()
        .map_err(|e| WalError::io("stat WAL for truncation", e))?
        .len();
    if current_len < valid_bytes {
        return Err(WalError::io(
            "truncate torn WAL tail",
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("WAL length {current_len} is shorter than valid_bytes {valid_bytes}"),
            ),
        ));
    }
    if current_len > valid_bytes {
        file.set_len(valid_bytes)
            .map_err(|e| WalError::io("truncate torn WAL tail", e))?;
        file.sync_all()
            .map_err(|e| WalError::io("sync truncated WAL", e))?;
    }
    Ok(())
}

/// Scan `path` in bounded memory and truncate any clean torn crash
/// tail so subsequent [`WalWriter::open`] appends cleanly.
///
/// If mid-log corruption or a sequence gap is detected, returns the
/// typed [`WalError`] without mutating `path`.
///
/// # Errors
///
/// Returns [`WalError::Io`] on I/O failures or scan errors on corrupt
/// frames or sequence gaps.
pub fn repair_wal(path: &Path) -> Result<ScanReport, WalError> {
    let file = File::open(path).map_err(|e| WalError::io("open WAL for repair", e))?;
    let report = scan_reader_with(file, |_frame| Ok(()))?;
    if report.discarded_trailing_bytes > 0 {
        truncate_torn_tail(path, report.valid_bytes)?;
    }
    Ok(report)
}

impl<S: WalSink> WalWriter<S> {
    /// Wrap a sink. The encode buffer starts empty and warms to the
    /// largest frame on first use.
    pub const fn new(sink: S, policy: SyncPolicy) -> Self {
        Self {
            sink,
            buffer: Vec::new(),
            policy,
        }
    }

    /// Encode and append one frame at sequence `seq`, then sync when
    /// the policy is [`SyncPolicy::Always`].
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use chronicle_core::{OrderId, OrderType, ParticipantId, Side};
    /// use chronicle_wal::{SyncPolicy, WalCommand, WalSink, WalWriter};
    ///
    /// #[derive(Default)]
    /// struct VecSink {
    ///     bytes: Vec<u8>,
    /// }
    ///
    /// impl io::Write for VecSink {
    ///     fn write(&mut self, data: &[u8]) -> io::Result<usize> {
    ///         self.bytes.extend_from_slice(data);
    ///         Ok(data.len())
    ///     }
    ///
    ///     fn flush(&mut self) -> io::Result<()> {
    ///         Ok(())
    ///     }
    /// }
    ///
    /// impl WalSink for VecSink {
    ///     fn sync_data(&mut self) -> io::Result<()> {
    ///         Ok(())
    ///     }
    /// }
    ///
    /// let mut writer = WalWriter::new(VecSink::default(), SyncPolicy::Never);
    /// let add = WalCommand::Add {
    ///     order_id: OrderId(1),
    ///     participant: ParticipantId(1),
    ///     side: Side::Bid,
    ///     order_type: OrderType::Limit,
    ///     stp: None,
    ///     price: 100,
    ///     qty: 10,
    /// };
    /// writer.append(&add, 1).unwrap();
    /// assert!(!writer.into_inner().bytes.is_empty());
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`WalError::Io`] when the write or the sync fails.
    pub fn append(&mut self, command: &WalCommand, seq: u64) -> Result<(), WalError> {
        encode_frame(command, seq, &mut self.buffer);
        self.sink
            .write_all(&self.buffer)
            .map_err(|e| WalError::io("write WAL frame", e))?;
        if self.policy == SyncPolicy::Always {
            self.sync_now()?;
        }
        Ok(())
    }

    /// Encode and append every `(command, seq)` pair in `frames` in one
    /// buffered `write_all` call, then sync once when the policy is
    /// [`SyncPolicy::Always`]. Returns the number of encoded frames.
    ///
    /// An empty iterator writes and syncs nothing and returns `Ok(0)`.
    ///
    /// # Errors
    ///
    /// Returns [`WalError::Io`] when the batch write or sync fails.
    pub fn append_batch<'a, I>(&mut self, frames: I) -> Result<usize, WalError>
    where
        I: IntoIterator<Item = (&'a WalCommand, u64)>,
    {
        self.buffer.clear();
        let mut count = 0usize;
        for (command, seq) in frames {
            encode_frame_append(command, seq, &mut self.buffer);
            count += 1;
        }
        if count == 0 {
            return Ok(0);
        }
        self.sink
            .write_all(&self.buffer)
            .map_err(|e| WalError::io("write WAL batch", e))?;
        if self.policy == SyncPolicy::Always {
            self.sync_now()?;
        }
        Ok(count)
    }

    /// Sync the sink now. Snapshot save calls this under
    /// [`SyncPolicy::OnSnapshot`]; close paths call it under every
    /// policy except [`SyncPolicy::Never`].
    ///
    /// # Errors
    ///
    /// Returns [`WalError::Io`] when the sync fails.
    pub fn sync_now(&mut self) -> Result<(), WalError> {
        self.sink
            .sync_data()
            .map_err(|e| WalError::io("sync WAL file", e))
    }

    /// Capacity of the reused encode buffer, exposed so tests can
    /// prove it stops growing (INV-ALLOC-3).
    #[must_use]
    pub const fn buffer_capacity(&self) -> usize {
        self.buffer.capacity()
    }

    /// The sink, for inspection in tests.
    pub const fn sink(&self) -> &S {
        &self.sink
    }

    /// Unwrap the writer and return the sink.
    pub fn into_inner(self) -> S {
        self.sink
    }
}

#[cfg(test)]
mod tests {
    use chronicle_core::{OrderId, ParticipantId, Side};

    use super::*;
    use crate::frame::encode_frame;

    /// A sink that records its bytes and counts its syncs.
    #[derive(Default)]
    struct CountingSink {
        bytes: Vec<u8>,
        writes: usize,
        syncs: usize,
    }

    impl Write for CountingSink {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            self.bytes.extend_from_slice(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl WalSink for CountingSink {
        fn sync_data(&mut self) -> io::Result<()> {
            self.syncs += 1;
            Ok(())
        }
    }

    fn add(seq: u64) -> WalCommand {
        WalCommand::Add {
            order_id: OrderId(seq),
            participant: ParticipantId(1),
            side: Side::Bid,
            order_type: chronicle_core::OrderType::Limit,
            stp: None,
            price: 100,
            qty: 1,
        }
    }

    #[test]
    fn wal_writer_sync_policy_always_calls_sync() {
        // INV-WAL-6: one sync per append under Always, none under
        // Never, none under OnSnapshot until asked.
        let mut always = WalWriter::new(CountingSink::default(), SyncPolicy::Always);
        for seq in 1..=3 {
            always.append(&add(seq), seq).expect("append");
        }
        assert_eq!(always.sink().syncs, 3);

        let mut never = WalWriter::new(CountingSink::default(), SyncPolicy::Never);
        for seq in 1..=3 {
            never.append(&add(seq), seq).expect("append");
        }
        assert_eq!(never.sink().syncs, 0);

        let mut on_snapshot = WalWriter::new(CountingSink::default(), SyncPolicy::OnSnapshot);
        for seq in 1..=3 {
            on_snapshot.append(&add(seq), seq).expect("append");
        }
        assert_eq!(on_snapshot.sink().syncs, 0);
        on_snapshot.sync_now().expect("sync");
        assert_eq!(on_snapshot.sink().syncs, 1);

        // The bytes on the sink are exactly the encoded frames.
        let mut expected = Vec::new();
        let mut frame = Vec::new();
        for seq in 1..=3 {
            encode_frame(&add(seq), seq, &mut frame);
            expected.extend_from_slice(&frame);
        }
        assert_eq!(always.sink().bytes, expected);
    }

    #[test]
    fn wal_append_reuses_buffer() {
        // INV-ALLOC-3 (Milestone 3 half): after the buffer warms to
        // the largest frame, 10,000 appends never grow it.
        let mut writer = WalWriter::new(CountingSink::default(), SyncPolicy::Never);
        writer
            .append(&add(1), 1)
            .expect("warm up with the largest kind");
        let warmed = writer.buffer_capacity();
        assert!(warmed >= 72, "an add frame is 72 bytes");
        for seq in 2..=10_000u64 {
            writer.append(&add(seq), seq).expect("append");
        }
        assert_eq!(writer.buffer_capacity(), warmed);
        assert_eq!(writer.sink().bytes.len(), 72 * 10_000);
    }

    #[test]
    fn open_at_and_repair_wal_handle_torn_tail_and_preserve_corrupt_files() {
        let dir = std::env::temp_dir().join(format!("chronicle-wal-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let wal_path = dir.join("session.wal");
        {
            let mut w = WalWriter::open(&wal_path, SyncPolicy::Always).expect("open wal");
            w.append(&add(1), 1).expect("append 1");
            w.append(&add(2), 2).expect("append 2");
        }
        // Append a torn 15-byte prefix of frame 3.
        let mut torn_frame = Vec::new();
        encode_frame(&add(3), 3, &mut torn_frame);
        {
            let mut f = OpenOptions::new()
                .append(true)
                .open(&wal_path)
                .expect("open append");
            f.write_all(&torn_frame[..15]).expect("write torn tail");
            f.sync_all().expect("sync torn tail");
        }

        let cfg = chronicle_core::BookConfig {
            max_orders: 16,
            grid_len: 640,
            tick_size: 1,
            grid_start_tick: 1,
            default_stp: chronicle_core::StpPolicy::CancelIncoming,
        };
        let initial = crate::recover_from_files(cfg, None, &wal_path).expect("recover torn");
        assert_eq!(initial.report.discarded_trailing_bytes, 15);
        assert_eq!(initial.report.valid_bytes, 144);
        assert_eq!(initial.report.last_recovered_seq, 2);

        // Resume at valid_bytes and append frame 3 cleanly.
        {
            let mut resumed =
                WalWriter::open_at(&wal_path, initial.report.valid_bytes, SyncPolicy::Always)
                    .expect("open_at");
            resumed.append(&add(3), 3).expect("append 3");
        }
        let clean = crate::recover_from_files(cfg, None, &wal_path).expect("recover resumed");
        assert_eq!(clean.report.discarded_trailing_bytes, 0);
        assert_eq!(clean.report.frames_applied, 3);
        assert_eq!(clean.report.last_recovered_seq, 3);
        assert_eq!(clean.report.valid_bytes, 216);

        // Corrupt a mid-log byte and assert repair_wal refuses and leaves file intact.
        let mut damaged = std::fs::read(&wal_path).expect("read clean");
        damaged[50] ^= 0x40;
        std::fs::write(&wal_path, &damaged).expect("write damaged");
        let err = repair_wal(&wal_path).expect_err("mid-log corruption must error");
        assert!(matches!(err, WalError::CorruptWalRecord { .. }), "{err:?}");
        assert_eq!(std::fs::read(&wal_path).expect("reread"), damaged);

        // Now test repair_wal on a healthy torn file.
        let repair_path = dir.join("repair.wal");
        let mut truncated = damaged[..144].to_vec();
        // Rebuild clean 2 frames and append 19 torn bytes.
        truncated.clear();
        encode_frame(&add(1), 1, &mut truncated);
        let mut f2 = Vec::new();
        encode_frame(&add(2), 2, &mut f2);
        truncated.extend_from_slice(&f2);
        truncated.extend_from_slice(&torn_frame[..19]);
        std::fs::write(&repair_path, &truncated).expect("write torn");
        let report = repair_wal(&repair_path).expect("repair_wal");
        assert_eq!(report.discarded_trailing_bytes, 19);
        assert_eq!(report.valid_bytes, 144);
        assert_eq!(std::fs::metadata(&repair_path).expect("meta").len(), 144);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_batch_writes_and_syncs_once_and_recovers_identically() {
        let mut batched = WalWriter::new(CountingSink::default(), SyncPolicy::Always);
        let empty: [(&WalCommand, u64); 0] = [];
        assert_eq!(batched.append_batch(empty).expect("empty batch"), 0);
        assert_eq!(batched.sink().writes, 0);
        assert_eq!(batched.sink().syncs, 0);

        let c1 = add(1);
        let c2 = add(2);
        let c3 = WalCommand::Amend {
            order_id: OrderId(1),
            new_price: 101,
            new_qty: 5,
        };
        let c4 = WalCommand::Cancel {
            order_id: OrderId(2),
        };
        let count = batched
            .append_batch([(&c1, 1), (&c2, 2), (&c3, 3), (&c4, 4)])
            .expect("append_batch");
        assert_eq!(count, 4);
        assert_eq!(batched.sink().writes, 1);
        assert_eq!(batched.sink().syncs, 1);

        let mut sequential = WalWriter::new(CountingSink::default(), SyncPolicy::Always);
        sequential.append(&c1, 1).expect("seq 1");
        sequential.append(&c2, 2).expect("seq 2");
        sequential.append(&c3, 3).expect("seq 3");
        sequential.append(&c4, 4).expect("seq 4");
        assert_eq!(batched.sink().bytes, sequential.sink().bytes);

        let cfg = chronicle_core::BookConfig {
            max_orders: 16,
            grid_len: 640,
            tick_size: 1,
            grid_start_tick: 1,
            default_stp: chronicle_core::StpPolicy::CancelIncoming,
        };
        let rec_batch =
            crate::recover_from_reader(cfg, None, std::io::Cursor::new(&batched.sink().bytes))
                .expect("recover batch");
        let rec_seq =
            crate::recover_from_reader(cfg, None, std::io::Cursor::new(&sequential.sink().bytes))
                .expect("recover seq");
        assert_eq!(
            rec_batch.book.capture_snapshot_state(),
            rec_seq.book.capture_snapshot_state()
        );
        assert_eq!(rec_batch.book.best_bid(), Some((101, 5)));
    }
}
