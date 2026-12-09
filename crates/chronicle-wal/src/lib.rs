//! chronicle-wal: the write-ahead log, snapshots, and recovery for
//! chronicle-core (ARCHITECTURE.md sections 9 and 10).
//!
//! The log persists accepted commands, never events, as CRC32C
//! framed records with a 32 byte header and fixed width payloads.
//! The reader implements the section 9.5 decision table, so a torn
//! tail from a crash is a reported boundary and anything worse is a
//! typed corruption error at an exact offset. Snapshots are a
//! structural dump of the book saved by an atomic rename protocol
//! and validated field by field on load. Recovery rebuilds a book
//! from a snapshot plus the log tail and proves out by state
//! equality with the live run.
//!
//! This crate forbids unsafe code. Its recovery path reads no clock,
//! uses no randomness, and iterates no hash maps, so recovery is as
//! deterministic as the book it rebuilds.
//!
//! The byte layouts and the recovery decision table are specified in
//! [`docs/ARCHITECTURE.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/ARCHITECTURE.md) sections 9 and 10.
//!
//! # Example
//!
//! Log a command to an in-memory sink with [`WalWriter`], scan the bytes
//! back, and rebuild the book with [`recover_from_reader`].
//!
//! ```
//! use std::io::{self, Cursor};
//!
//! use chronicle_core::{BookConfig, OrderId, OrderType, ParticipantId, Side, StpPolicy};
//! use chronicle_wal::{
//!     SyncPolicy, WalCommand, WalSink, WalWriter, recover_from_reader, scan_reader_with,
//! };
//!
//! #[derive(Default)]
//! struct MemorySink(Vec<u8>);
//!
//! impl io::Write for MemorySink {
//!     fn write(&mut self, data: &[u8]) -> io::Result<usize> {
//!         self.0.extend_from_slice(data);
//!         Ok(data.len())
//!     }
//!     fn flush(&mut self) -> io::Result<()> {
//!         Ok(())
//!     }
//! }
//!
//! impl WalSink for MemorySink {
//!     fn sync_data(&mut self) -> io::Result<()> {
//!         Ok(())
//!     }
//! }
//!
//! let config = BookConfig {
//!     max_orders: 64,
//!     grid_len: 640,
//!     tick_size: 1,
//!     grid_start_tick: 1,
//!     default_stp: StpPolicy::CancelIncoming,
//! };
//! let mut writer = WalWriter::new(MemorySink::default(), SyncPolicy::Never);
//! let add = WalCommand::Add {
//!     order_id: OrderId(1),
//!     participant: ParticipantId(1),
//!     side: Side::Bid,
//!     order_type: OrderType::Limit,
//!     stp: None,
//!     price: 100,
//!     qty: 10,
//! };
//! writer.append(&add, 1)?;
//! let wal_bytes = writer.into_inner().0;
//!
//! let report = scan_reader_with(Cursor::new(&wal_bytes), |_frame| Ok(()))?;
//! assert_eq!(report.frame_count, 1);
//!
//! let recovery = recover_from_reader(config, None, Cursor::new(&wal_bytes))?;
//! assert_eq!(recovery.book.best_bid(), Some((100, 10)));
//! # Ok::<(), chronicle_wal::WalError>(())
//! ```
#![forbid(unsafe_code)]

pub(crate) mod crc;
pub(crate) mod error;
pub(crate) mod frame;
pub(crate) mod reader;
pub(crate) mod recover;
pub(crate) mod snapshot;
pub(crate) mod writer;

pub use crc::{Crc32c, crc32c};
pub use error::{SnapshotCorruption, WalCorruption, WalError};
pub use frame::{FrameParse, HEADER_LEN, MAX_PAYLOAD_LEN, WalCommand, encode_frame, parse_frame};
pub use reader::{
    LogScanner, ScanOutcome, ScanReport, ScannedFrame, read_log, scan_log, scan_reader,
    scan_reader_with,
};
pub use recover::{Recovery, RecoveryReport, recover, recover_from_files, recover_from_reader};
#[doc(hidden)]
pub use snapshot::{SaveStep, save_snapshot_with_hook};
pub use snapshot::{
    decode_snapshot, encode_snapshot, encoded_len, load_snapshot, save_snapshot,
    save_snapshot_with_buffer, snapshot_config,
};
pub use writer::{SyncPolicy, WalSink, WalWriter, repair_wal, truncate_torn_tail};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
