# Design notes

This page is the short version of why chronicle-lob is built the way it is and what it has been measured to do. The full statement is [ARCHITECTURE.md](ARCHITECTURE.md), the invariant catalog is [INVARIANTS.md](INVARIANTS.md), and recorded latency baselines live in [PERFORMANCE.md](PERFORMANCE.md).

## The problem

A matching engine has to give the same answer every time it sees the same commands, and it has to come back with exactly the same book after a crash. Most order book code gets one of these wrong in small ways. Floating point prices drift, hash map iteration order leaks into event order, heap allocation adds latency spikes in the hot path, and recovery code assumes the last write finished.

## Why it matters now

Backtests, replay based audits and simulated venues all depend on an engine that reproduces a session exactly. When an engine cannot replay a log into the same book, every downstream comparison has to allow for noise, and a real bug looks like noise.

## The mechanism

1. **An exact integer tick grid.** Prices are tick indexes on a fixed grid set at `Book::new`, so there is no floating point anywhere in matching.
2. **Strict price time priority.** Each price level is a FIFO queue, and a 64 ary hierarchical bitmap finds the best bid and ask without scanning.
3. **Fixed capacity.** Every bound is set at construction, so steady state matching performs no heap allocation (`INV-ALLOC-1`).
4. **No hidden nondeterminism.** The core uses no clock, no OS randomness and no hash map iteration order, so the same commands give byte identical events across processes (`INV-DET-1`).
5. **A CRC32C write ahead log and atomic snapshots.** Every command is framed into a `CWAL` v1 log with a checksum. A `CSNP` v1 snapshot captures the book, and recovery streams the log tail after the snapshot in bounded memory. A torn last frame is reported as a crash boundary and discarded, while corruption in the middle of the log is an error.

## Measured results

Each result below comes from the command shown beside it, run on main at `f8695350` with the pinned 1.100.0 toolchain on one Apple M3 Max under other load.

### The recovered book matches the live book

```sh
cargo run -q --locked -p chronicle-wal --example wal_recovery
```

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

Both `match: yes` lines compare a book rebuilt from a snapshot and the log tail with the book that never stopped, once before a checkpoint and once after it. The output is identical to [`wal_recovery.expected.txt`](../crates/chronicle-wal/examples/wal_recovery.expected.txt).

### A torn write is a crash boundary and corruption is an error

```sh
cargo build --locked -p chronicle-lob-cli --bin chronicle-cli
sh examples/crash_recovery_drill.sh
```

```text
crash recovery drill ok: discarded=19 corrupt_exit=1 checkpoint_seq=4 bench_ops=1000
```

The drill cuts the last frame short and `chronicle-cli verify` reports 19 discarded bytes with exit 0. It then flips one byte inside a complete frame and verify exits 1. It checkpoints, replays across the checkpoint seam and runs a short bench.

### A seeded load gives the same result every run

```sh
cargo build --locked --release -p chronicle-lob-cli --bin chronicle-cli
for i in 1 2 3; do ./target/release/chronicle-cli bench --ops 1000000 --seed 7 --json; done
```

```text
{"applied":719054,"best_ask":302,"best_bid":297,"live_orders":17,"ops":1000000,"rejected":280946,"seed":7,"trades":376623}
{"applied":719054,"best_ask":302,"best_bid":297,"live_orders":17,"ops":1000000,"rejected":280946,"seed":7,"trades":376623}
{"applied":719054,"best_ask":302,"best_bid":297,"live_orders":17,"ops":1000000,"rejected":280946,"seed":7,"trades":376623}
```

One million generated commands produce the same applied, rejected and trade counts and the same top of book on every run. Under `/usr/bin/time -p` the three runs took 3.70 s, 3.96 s and 4.61 s of wall time and about 3.0 s of user time each.

### Steady state matching allocates nothing

```sh
cargo test --locked --release -p chronicle-core --test alloc_proof alloc_zero_steady_state_1m_ops
```

```text
running 1 test
test alloc_zero_steady_state_1m_ops ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.18s
```

The test fills the book once, then counts allocations with a thread local counting allocator over one million mixed operations and asserts the count does not change.

## Talking points

- Why an integer tick grid and fixed capacity are worth the loss of flexibility.
- How a 64 ary bitmap keeps best price lookup constant time without a tree.
- Why a torn last frame is a normal crash boundary while a bad frame in the middle is not.
- How snapshots plus a log tail keep recovery memory bounded no matter how long the log grows.
