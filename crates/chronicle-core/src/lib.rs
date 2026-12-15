//! chronicle-core: a single-threaded, deterministic limit order book and
//! matching engine with zero steady-state heap allocation.
//!
//! The design contract is [`docs/ARCHITECTURE.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/ARCHITECTURE.md)
//! in the repository, and the invariants the engine maintains are listed
//! in [`docs/INVARIANTS.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/INVARIANTS.md). The short version:
//!
//! - Orders live in a fixed-capacity struct-of-arrays arena and are
//!   named only by [`OrderId`]. Raw slot handles never leave this crate.
//! - Prices sit on a bounded tick grid. Active levels are tracked by
//!   hierarchical bitmaps, so best bid and best ask cost a few word
//!   reads, independent of how many levels are live.
//! - An open-addressed table with backward-shift deletion maps
//!   [`OrderId`] to arena slots at a load factor of at most 50 percent.
//! - Every mutating command validates and preflights before it mutates,
//!   so every rejection is atomic. Execution events are written into a
//!   caller-owned buffer; a buffer that is too small is a typed error
//!   returned before any state changes.
//!
//! This crate is strictly std-only, forbids unsafe code, reads no clock,
//! and uses no process-seeded randomness. It is the deterministic core
//! that `chronicle-wal` persists and `chronicle-cli` drives.
//!
//! # Example
//!
//! Build a book, rest a bid, read it back, and cancel it. Execution
//! events land in the caller-owned [`EventBuffer`].
//!
//! ```
//! use chronicle_core::{
//!     Book, BookConfig, EventBuffer, ExecutionEvent, OrderId, OrderType,
//!     ParticipantId, Side, StpPolicy,
//! };
//!
//! let mut book = Book::new(BookConfig {
//!     max_orders: 1024,
//!     grid_len: 4096,
//!     tick_size: 1,
//!     grid_start_tick: 1,
//!     default_stp: StpPolicy::CancelIncoming,
//! })?;
//! let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(64);
//! let mut events = EventBuffer::new(&mut storage);
//!
//! book.add_order(
//!     OrderId(1),
//!     ParticipantId(7),
//!     Side::Bid,
//!     OrderType::Limit,
//!     100,
//!     10,
//!     None,
//!     &mut events,
//! )?;
//! assert_eq!(book.get_order(OrderId(1)).map(|o| o.qty), Some(10));
//! events.clear();
//!
//! book.cancel_order(OrderId(1), &mut events)?;
//! assert_eq!(book.live_order_count(), 0);
//! # Ok::<(), chronicle_core::BookError>(())
//! ```
#![forbid(unsafe_code)]

pub(crate) mod arena;
pub(crate) mod bitmap;
pub(crate) mod book;
pub(crate) mod config;
pub(crate) mod error;
pub(crate) mod events;
pub(crate) mod level;
pub(crate) mod lookup;
pub(crate) mod types;

#[cfg(test)]
mod prop_tests;
#[cfg(test)]
mod reference_book;

pub use book::{Book, DepthLevel, OrderInfo, OrdersAt};
pub use config::BookConfig;
pub use error::BookError;
pub use events::{CancelReason, EventBuffer, ExecutionEvent};
pub use types::{
    LevelState, LiveOrderState, OrderId, OrderType, ParticipantId, SessionPhase, Side,
    SnapshotState, StpPolicy,
};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
