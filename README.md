<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/chronicle-lockup-dark.svg">
    <img alt="chronicle-lob" src="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/chronicle-lockup-light.svg" height="58">
  </picture>
  <p><strong>Single-threaded, deterministic limit order book, Castagnoli CRC32C write-ahead log, and bounded-memory recovery CLI in safe Rust.</strong></p>
  <p>
    <a href="https://github.com/david-engelmann/chronicle-lob/actions/workflows/ci.yml"><img src="https://github.com/david-engelmann/chronicle-lob/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
    <a href="https://crates.io/crates/chronicle-core"><img src="https://img.shields.io/crates/v/chronicle-core?label=chronicle-core" alt="chronicle-core on crates.io"></a>
    <a href="https://crates.io/crates/chronicle-wal"><img src="https://img.shields.io/crates/v/chronicle-wal?label=chronicle-wal" alt="chronicle-wal on crates.io"></a>
    <a href="https://pypi.org/project/chronicle-lob/"><img src="https://img.shields.io/pypi/v/chronicle-lob?label=pypi%20chronicle-lob" alt="chronicle-lob on PyPI"></a>
    <a href="https://docs.rs/chronicle-core"><img src="https://img.shields.io/docsrs/chronicle-core?label=docs.rs" alt="docs.rs"></a>
    <a href="https://github.com/david-engelmann/chronicle-lob/blob/main/LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="MIT OR Apache-2.0"></a>
  </p>
  <p>
    <a href="https://david-engelmann.github.io/chronicle-lob/">Documentation Book</a> ·
    <a href="https://david-engelmann.github.io/chronicle-lob/playground.html">WASM Playground</a> ·
    <a href="https://github.com/david-engelmann/chronicle-lob/blob/main/docs/ARCHITECTURE.md">Architecture</a> ·
    <a href="https://github.com/david-engelmann/chronicle-lob/blob/main/docs/INVARIANTS.md">Invariants</a> ·
    <a href="https://github.com/david-engelmann/chronicle-lob/blob/main/docs/PERFORMANCE.md">Benchmarks</a> ·
    <a href="https://github.com/david-engelmann/chronicle-lob/blob/main/docs/COMPARISON.md">Comparison</a> ·
    <a href="https://github.com/david-engelmann/chronicle-lob/tree/main/examples">Examples</a>
  </p>
</div>

<p align="center">
  <img src="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/money-shot.gif" alt="chronicle-lob live order book state, atomic CSNP checkpointing, CWAL crash recovery, and counting-allocator proof" width="880">
</p>

`chronicle-lob` prices one instrument on an exact integer tick grid with strict price-time (FIFO) priority. Every capacity bound is fixed at `Book::new`, steady-state matching performs **zero heap allocations** (`INV-ALLOC-1`), `chronicle-core` depends only on the Rust standard library with `#![forbid(unsafe_code)]`, and identical command streams produce byte-identical execution events, WAL frames, and snapshots across platforms (`INV-DET-1`).

## A 30-second run from a clone

This run writes five commands to a log as they are applied to a live book, takes a snapshot after the third, recovers the book from the snapshot and the log, then checkpoints and recovers again across the new seam. Every temporary file lives in a scratch directory that the example removes before it exits. The first build compiles the example and its crates, and the run itself then takes under a second.

```sh
git clone https://github.com/david-engelmann/chronicle-lob
cd chronicle-lob
cargo run -q --locked -p chronicle-wal --example wal_recovery
```

The output, captured from a clean clone. CI diffs it against [`wal_recovery.expected.txt`](https://github.com/david-engelmann/chronicle-lob/blob/main/crates/chronicle-wal/examples/wal_recovery.expected.txt) on every pull request and every push to main.

```text
wrote: session.wal session.snapshot
snapshot: last_included_seq=3 live_orders=2
recovery: frames_skipped=3 frames_applied=2 discarded=0 last_recovered_seq=5
recovered: live_orders=1 best_bid=99 best_ask=none
live: live_orders=1 best_bid=99 best_ask=none
match: yes
checkpoint: last_included_seq=5 live_orders=1 archived=session-checkpoint.wal.archive-5
continued: live_orders=2 best_bid=99 best_ask=none
recovered-after-checkpoint: live_orders=2 best_bid=99 best_ask=none
match: yes
```

Each `match: yes` line compares the recovered book with the book that never stopped. Both say yes, so a book rebuilt from a snapshot and the log tail equals the live book, before the checkpoint and after it. [`examples/`](https://github.com/david-engelmann/chronicle-lob/tree/main/examples) holds the crash drill and the Python SDK session.

---

## Scope

One `Book` prices one instrument on one tick grid. The table below lists what the workspace ships and what it leaves to other layers, following [`docs/ARCHITECTURE.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/ARCHITECTURE.md) section 1 and the non-goals in [`docs/COMPARISON.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/COMPARISON.md).

| In scope | Left to other layers |
| --- | --- |
| Price-time (FIFO) matching on an exact integer tick grid, with `Limit`, `Ioc`, `Fok`, `PostOnly` and `Iceberg { display_qty }` orders | Network sockets and exchange gateways such as FIX, SBE, OUCH or ITCH |
| Continuous matching and `OpeningAuction` uniform-price clearing phase transitions | Several instruments in one book, routing, and cross-margin risk |
| Self-trade prevention with `CancelIncoming`, `CancelResting` and `CancelBoth` | Several instruments in one book, routing, and cross-margin risk |
| Add, amend, cancel and cancel-by-participant commands that apply atomically or not at all | Internal threads, async runtimes and wall-clock timers, so the caller expires orders with explicit `cancel_order` calls |
| A `CWAL` v1 write-ahead log (kinds `1..=7`), atomic `CSNP` v1/v2 snapshots and bounded-memory crash recovery | Persistence formats other than `CWAL` v1 and `CSNP` v1/v2 |
| CRC32C checks that catch torn writes and accidental corruption | Cryptographic signing or encryption, which belong at the storage or archive layer |
| The `chronicle-cli` operator tool and the `chronicle_lob` Python SDK (`PyBook`, zero-copy Arrow PyCapsule engine, plus pure-Python codecs) | Market data distribution |

---

## Embed in Rust

```toml
[dependencies]
chronicle-core = "1.0"
chronicle-wal = "1.0" # optional: CWAL v1 log, CSNP v1/v2 snapshots, and 8 KiB streaming recovery
```

```rust
use chronicle_core::{
    Book, BookConfig, EventBuffer, ExecutionEvent, OrderId, OrderType, ParticipantId, Side,
    StpPolicy,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut book = Book::new(BookConfig {
        max_orders: 65_536,
        grid_len: 4_096, // multiple of 64 in 64..=4_194_304
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    })?;

    // Allocate caller-owned event scratch once; reuse across every command on the hot path.
    let mut scratch: Vec<ExecutionEvent> = Vec::with_capacity(64);

    {
        let mut events = EventBuffer::new(&mut scratch);
        book.add_order(
            OrderId(1), ParticipantId(10), Side::Ask, OrderType::PostOnly, 101, 15, None, &mut events,
        )?;
    }
    scratch.clear();

    {
        let mut events = EventBuffer::new(&mut scratch);
        let written = book.add_order(
            OrderId(2), ParticipantId(20), Side::Bid, OrderType::Ioc, 101, 6, None, &mut events,
        )?;
        assert_eq!(written, 2); // ExecutionEvent::Trade + ExecutionEvent::Filled
    }
    scratch.clear();

    assert_eq!(book.best_ask(), Some((101, 9)));
    Ok(())
}
```

### Install the CLI or Python SDK

```sh
# Precompiled Linux / macOS binary verified against SHA256SUMS
curl -fsSL https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/install.sh | sh

# Precompiled Windows archive in PowerShell, verified against SHA256SUMS
irm https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/install.ps1 | iex

# Cargo / cargo-binstall
cargo install chronicle-lob-cli

# Python 3.10+ SDK + bundled chronicle-cli wheel
pip install chronicle-lob
```

---

## Memory Layout, Bitmaps, Lookup Table, and SoA Arena

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/book-memory-layout-dark.svg">
    <img alt="Internal memory layout of chronicle-core::Book showing the 64-ary active-tick bitmap hierarchy, open-addressed SplitMix64 lookup table, and preallocated struct-of-arrays order arena" src="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/book-memory-layout-light.svg" width="920">
  </picture>
</p>

Rather than storing price levels in a `BTreeMap<Price, VecDeque<Order>>` that allocates nodes and chases pointers on bursts, `chronicle-core::Book` pairs three preallocated structures with an atomic preflight.

1. **64-ary hierarchical active-tick bitmaps (`bitmap.rs`).** Separate bid and ask hierarchies summarize active grid indices in 64-bit words up to a single root `u64` (depth `<= 4` for `grid_len <= 2^22`). Best ask (`trailing_zeros`), best bid (`ilog2`), and L2 neighbour walks (`lowest_above` / `highest_below`) complete in `O(bitmap depth)` word operations regardless of grid sparsity (`INV-BITMAP-1`).
2. **Open-addressed `OrderId` lookup with Knuth Algorithm R (`lookup.rs`).** A fixed power-of-two table (`capacity >= 2 * max_orders`, load factor `<= 50%`) hashes `OrderId` via a fixed `SplitMix64` finalizer and deletes entries by backward shift rather than tombstones, so lookup never degrades across long cancel/add churn (`INV-LOOKUP-1..3`). Every slot dereference checks `lookup.gen == arena.generation[slot]` (`INV-ARENA-3`) to eliminate stale-handle ABA bugs without `unsafe`.
3. **Struct-of-arrays order arena (`arena.rs`).** Parallel `Vec` columns (`qty`, `next`, `side`, `state`, `prev`, `order_id`, `participant`, `price_idx`, `generation`) are sized once to `max_orders`. During an incoming sweep, only the hot columns (`qty`, `next`, `side`) stream through 64-byte cache lines. Released slots are zeroed before re-entering the intrusive LIFO free list (`INV-ARENA-2`).
4. **Three-phase atomic preflight (`book.rs`).** Every mutating command (`add_order`, `amend_order`, `cancel_order`, `cancel_by_participant`) validates tick alignment, capacity, STP-adjusted `Fok` executable quantity (`INV-ORD-1`), `PostOnly` crossing (`INV-ORD-2`), and worst-case `EventBuffer` headroom before mutating state. Any error leaves the book and `seq` bit-identical (`INV-ORD-4`, `INV-EVENT-1`). Quantity reductions via `amend_order` preserve FIFO queue priority (`INV-AMEND-1`). Price changes or size increases move to the level tail (`INV-AMEND-2`).

---

## Wire Format (`CWAL` v1) & Bounded-Memory Recovery (`CSNP` v1/v2)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/wal-recovery-layout-dark.svg">
    <img alt="CWAL v1 binary frame byte offsets, Castagnoli CRC32C domain separation, and bounded 8 KiB CSNP snapshot plus WAL crash-recovery seam" src="https://raw.githubusercontent.com/david-engelmann/chronicle-lob/main/docs/media/wal-recovery-layout-light.svg" width="920">
  </picture>
</p>

`chronicle-wal` persists accepted commands (never rejected attempts or derived events) and structural book snapshots.

- **Domain-separated Castagnoli CRC32C.** Every `CWAL` v1 frame hashes `"chronicle-wal/v1\0" || header[0..28] || payload`, and every `CSNP` v1/v2 snapshot hashes `"chronicle-snapshot/v1\0" || header_and_body`, preventing cross-file or cross-version validation collisions (`INV-WAL-3`).
- **Verbatim structural snapshots.** Continuous non-iceberg books write `CSNP` v1 (`VERSION = 1`), and books in `OpeningAuction` or holding `Iceberg` reserves write `CSNP` v2 (`VERSION = 2`), persisting slot generations, `free_list_head`, every free-slot LIFO link, separated bid/ask level headers, and live arena records via `.tmp -> sync_all -> rename -> parent dir sync` (`INV-SNAP-2`). Because exact slot assignment and LIFO free-list order are preserved, post-restore mass cancels (`cancel_by_participant`) emit identical event ordering to an uninterrupted process (`INV-SNAP-3`).
- **Sharp crash-boundary vs corruption rules.** `scan_reader_with` and `recover_from_reader` stream multi-gigabyte logs in ~8 KiB of buffer space. A truncated trailing frame whose present fixed bytes match a valid `CWAL` v1 header prefix is classified as a clean crash tail (`discarded=N`, exit `0`). A wrong fixed byte, nonzero reserved field, CRC mismatch, or sequence gap fails with a typed `CorruptWalRecord` or `WalSequenceGap` carrying the exact byte offset (`INV-WAL-2`, exit `1`).

### Operator CLI & Zero-Copy Arrow + Pure-Python SDK

```sh
# Verify a snapshot + WAL seam in ~8 KiB RAM (exit 0 healthy, 1 corrupt, 2 usage/IO)
chronicle-cli verify --wal session.wal --snapshot session.snap

# Truncate any clean trailing torn crash bytes before resuming appends (exit 0 healthy/repaired)
chronicle-cli repair --wal session.wal --json

# Inspect headers, sequence bounds, and command counts for a WAL or snapshot
chronicle-cli inspect session.wal --json

# Reconstruct point-in-time L2 depth at seq 100 or directly from a snapshot
chronicle-cli depth --wal session.wal --snapshot session.snap --at-seq 100 --json
chronicle-cli depth --snapshot session.snap --json

# Structurally compare two CSNP snapshots (exit 0 identical, 1 different, 2 usage/corrupt)
chronicle-cli diff before.snap after.snap --json

# Replay deterministic execution events (text or streaming NDJSON)
chronicle-cli replay --wal session.wal --snapshot session.snap --json

# Roll an atomic checkpoint snapshot and archive the covered WAL segment
chronicle-cli checkpoint --wal session.wal --snapshot session.snap --out session.snap

# Run a seeded synthetic workload (optional --latency adds p50..p99.99 and ops/sec)
chronicle-cli bench --ops 100000 --seed 42 --json
chronicle-cli bench --ops 100000 --seed 42 --latency --json
```

The `chronicle_lob` Python package pairs the compiled `chronicle_lob._native` PyO3 + Arrow C Data Interface engine (`PyBook`, vectorized `step_arrow`, and `replay_cwal_to_arrow` returning `__arrow_c_stream__` PyCapsules) with zero-dependency pure-Python `CWAL`/`CSNP` codecs and typed CLI wrappers.

```python
from pathlib import Path
import chronicle_lob as cl

spec = cl.BookSpec(max_orders=4096, grid_len=1024, tick_size=1, grid_start_tick=1)
wal = Path("session.wal")

builder = cl.WalBuilder()
builder.add(order_id=1, participant=7, side="bid", order_type="limit", price=99, qty=10)
builder.add(order_id=2, participant=8, side="ask", order_type="ioc", price=99, qty=4)
builder.write(wal)

frames = cl.read_wal_frames(wal)          # verifies "chronicle-wal/v1\0" CRC32C in pure Python
verdict = cl.verify(wal, config=spec)       # drives chronicle-cli verify
assert verdict.ok and len(frames) == 2

if cl.HAS_NATIVE:
    import pyarrow as pa
    arrow_out = cl.replay_cwal_to_arrow(str(wal), max_orders=4096, grid_len=1024, tick_size=1, grid_start_tick=1)
    events_tbl = pa.RecordBatchReader.from_stream(arrow_out["events"]).read_all()
    assert events_tbl.num_rows == 3
```

---

## Verification & Differential Oracles

Every guarantee in [`docs/INVARIANTS.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/INVARIANTS.md) is enforced in CI on Linux, macOS, and Windows.

- **Steady-state zero-allocation proof (`alloc_proof.rs`).** A counting global allocator runs `1,000,000` mixed adds, matches, amends, cancels, depth snapshots, and `EventBuffer` drains after `Book::new` and asserts `0` allocations and `0` bytes (`INV-ALLOC-1..3`).
- **Dual-seed differential `ReferenceBook` sweeps.** `10,000 x 2` seeded `proptest` command sequences compare `chronicle-core::Book` event-for-event and level-for-level against an independent `BTreeMap` + `VecDeque` oracle (`INV-BOOK-1..4`).
- **Crash-tail & byte-flip fault matrix.** Exhaustive truncation and byte-corruption tests exercise every row of the `CWAL` v1 and `CSNP` v1 disambiguation tables (`INV-WAL-2`, `INV-SNAP-1`), complemented by standalone `cargo-fuzz` targets under [`fuzz/`](https://github.com/david-engelmann/chronicle-lob/tree/main/fuzz).
- **Source determinism scan (`INV-DET-1`).** CI scans `chronicle-core` and `chronicle-wal` source text to forbid `SystemTime`, `Instant`, `thread_rng`, `RandomState`, `DefaultHasher`, `HashMap`, and `HashSet`.

### Measured Latency & Throughput (v0.4.0)

Recorded on GitHub-hosted `ubuntu-latest` (Criterion 0.8.2 slope estimates, `workflow run 48361920871`, commit `7fe82857`; 12,000-order, 240-level occupied book; full provenance and history in [`docs/PERFORMANCE.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/PERFORMANCE.md), per `CHECK-DOC-1`):

| Benchmark | Workload & book config | Median / Slope | Throughput |
| --- | --- | --- | --- |
| `add_cancel_best/add_resting` | 1,000 resting limit adds on 12,000-order book | `44.48 ns` / op | `22.48 Melem/s` |
| `add_cancel_best/cancel` | 1,000 cancels on 12,000-order book | `24.04 ns` / op | `41.60 Melem/s` |
| `best_bid_ask/best_bid_ask` | Best bid and ask lookup on occupied book | `11.75 ns` / call | `85.14 Melem/s` |
| `amend/amend_resting` | 1,000 price/qty amends on 12,000-order book | `26.24 ns` / amend | `38.12 Melem/s` |
| `match_sweep/sweep_60_levels_600_makers` | Single incoming order filling 600 makers across 60 levels | `18.00 us` / sweep | `33.33 Melem/s` |
| `wal_append/append_add_frame` | 72-byte `CWAL` v1 add frame into discarding sink | `42.53 ns` / frame | `1.58 GiB/s` |
| `recovery/recover_from_reader_5000_frames` | Bounded 8 KiB streaming recovery of 5,000 frames (360 KB) | `421.29 us` | `814.94 MiB/s` |

---

## Workspace Crates & Reference Docs

| Package | Registry | Scope |
| --- | --- | --- |
| [`chronicle-core`](https://github.com/david-engelmann/chronicle-lob/blob/main/crates/chronicle-core/README.md) | [crates.io](https://crates.io/crates/chronicle-core) · [docs.rs](https://docs.rs/chronicle-core) | Zero-dependency matching engine, 64-ary bitmaps, SoA arena, and `EventBuffer` (`#![forbid(unsafe_code)]`). |
| [`chronicle-wal`](https://github.com/david-engelmann/chronicle-lob/blob/main/crates/chronicle-wal/README.md) | [crates.io](https://crates.io/crates/chronicle-wal) · [docs.rs](https://docs.rs/chronicle-wal) | `CWAL` v1 writer/scanner, atomic `CSNP` v1 snapshots, and ~8 KiB streaming crash recovery (`std` only). |
| [`chronicle-lob-cli`](https://github.com/david-engelmann/chronicle-lob/blob/main/crates/chronicle-cli/README.md) | [crates.io](https://crates.io/crates/chronicle-lob-cli) · [docs.rs](https://docs.rs/chronicle-lob-cli) | `chronicle-cli` binary (`verify`, `repair`, `replay`, `snapshot`, `checkpoint`, `depth`, `diff`, `inspect`, `bench`, `completions`) with `--json` across commands. |
| [`chronicle-lob`](https://pypi.org/project/chronicle-lob/) | [PyPI](https://pypi.org/project/chronicle-lob/) | Compiled PyO3 + Arrow C Data Interface engine (`PyBook`, `step_arrow`, `replay_cwal_to_arrow`), pure-Python `CWAL`/`CSNP` codecs, and typed `chronicle-cli` SDK. |

- **Specifications.** [`docs/ARCHITECTURE.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/ARCHITECTURE.md) · [`docs/INVARIANTS.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/INVARIANTS.md) · [`docs/PERFORMANCE.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/PERFORMANCE.md)
- **Guides & Context.** [Published Documentation Book](https://david-engelmann.github.io/chronicle-lob/) · [Interactive WASM Playground](https://david-engelmann.github.io/chronicle-lob/playground.html) · [`docs/DESIGN-NOTES.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/DESIGN-NOTES.md) · [`docs/COMPARISON.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/COMPARISON.md) · [`docs/FAQ.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/docs/FAQ.md) · [`examples/`](https://github.com/david-engelmann/chronicle-lob/tree/main/examples) · [`AGENTS.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/AGENTS.md)
- **Project Policies.** [`SECURITY.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/SECURITY.md) · [`CONTRIBUTING.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/CONTRIBUTING.md) · [`CHANGELOG.md`](https://github.com/david-engelmann/chronicle-lob/blob/main/CHANGELOG.md)

## Related projects

Other open source repositories by the same author.

- [simraft-kv](https://github.com/david-engelmann/simraft-kv) is a sans-I/O Raft replicated key-value store with deterministic simulation testing.
- [verirun](https://github.com/david-engelmann/verirun) is a hermetic task-DAG runner, crash-safe content-addressed store, and Merkle manifest verifier.
- [perishables](https://github.com/david-engelmann/perishables) is a zero-dependency point-in-time trust auditor for knowledge bundles and analytics semantic layers.
- [telorama](https://github.com/david-engelmann/telorama) renders validated OpenTelemetry scene specs into deterministic diagrams.
- [wyrd-ai](https://github.com/david-engelmann/wyrd-ai) is a Rust-first benchmark for data poisoning across pre-training, post-training, knowledge bases, and graphs.

## License

Licensed under either of [Apache License, Version 2.0](https://github.com/david-engelmann/chronicle-lob/blob/main/LICENSE-APACHE) or [MIT License](https://github.com/david-engelmann/chronicle-lob/blob/main/LICENSE-MIT), at your option.
