# Runnable Examples

Self-contained walkthroughs demonstrating `chronicle-lob` across Rust, the `chronicle_lob` Python SDK, and the `chronicle-cli` operator binary. Continuous integration runs every example on every pull request and push to `main`.

## Top-level SDK and operator drills (`examples/`)

Build the `chronicle-cli` binary once first so the Python SDK and shell drill can invoke it from `target/debug/chronicle-cli`:

```sh
cargo build --locked -p chronicle-lob-cli --bin chronicle-cli
```

| Script | Surface | What it demonstrates |
| --- | --- | --- |
| [`market_session_and_replay.py`](market_session_and_replay.py) | Python SDK (`chronicle_lob`) + `chronicle-cli` | Encodes a multi-participant session (`Limit`, `PostOnly`, `Ioc`, `Amend`, `Cancel`, and `CancelByParticipant`) with `WalBuilder`, verifies `CWAL` v1 frames via `read_wal_frames`, writes an atomic `CSNP` v1 snapshot, validates `read_snapshot_header`, replays deterministic execution events across a snapshot seam, and asserts exact book invariants. |
| [`l3_market_replay.py`](l3_market_replay.py) | Python SDK (`chronicle_lob`) + `chronicle-cli inspect` | Inspects a `CWAL` v1 log and `CSNP` v1 snapshot via `chronicle_lob.inspect`, replays an L3 FIFO session across priority-resetting amends, and asserts exact trade fills. |
| [`lobster_csv_to_cwal.py`](lobster_csv_to_cwal.py) | Python SDK (`chronicle_lob`) + `scan_wal` / `depth` / `diff` | Converts LOBSTER-format CSV order messages into a `CWAL` v1 log with `WalBuilder`, validates frames in bounded memory via `scan_wal`, queries point-in-time `depth(at_seq=...)`, and diffs two `CSNP` v1 snapshots via `diff`. |
| [`crash_recovery_drill.sh`](crash_recovery_drill.sh) | `chronicle-cli` (`sh` + `mktemp -d`) | Simulates an interrupted `CWAL` v1 trailing frame write, verifies clean crash-boundary truncation (`discarded=19`, exit `0`) versus mid-log corruption detection (exit `1`), executes an atomic `checkpoint` with log archiving, replays continuation frames across the checkpoint seam, and runs `bench --json`. |

Run the top-level drills directly:

```sh
python3 examples/market_session_and_replay.py
python3 examples/l3_market_replay.py
python3 examples/lobster_csv_to_cwal.py
sh examples/crash_recovery_drill.sh
```

Each drill asserts its own results and prints one summary line when every check passes. The standard output, captured from a clean clone.

```text
session ok: frames=7 raw_bytes=472 snapshot_bytes=13948 trades=2 post_seam_seq=8
l3 replay ok: frames=8 fills=2 live_orders=3
lobster cwal ok: frames=7 mid_best=1000000x200 final_best_ask=1000200x40 diff_changed=2
crash recovery drill ok: discarded=19 corrupt_exit=1 checkpoint_seq=4 bench_ops=1000
```

## Crate-level Rust examples (`crates/*/examples/`)

The Rust workspace crates also include standalone examples whose `stdout` is diff-checked against pinned `.expected.txt` files in CI:

```sh
# Order types (Limit, IOC, FOK, PostOnly), priority-aware amend, cancel,
# atomic rejections, and all three self-trade prevention policies:
cargo run --locked -p chronicle-core --example book_session

# Live book + WAL append, mid-session snapshot, streaming recovery,
# verified checkpoint archive, and recovery across the checkpoint seam:
cargo run --locked -p chronicle-wal --example wal_recovery

# L3 FIFO queue inspection (Book::orders_at), priority-resetting amend,
# mid-session snapshot, and recovery equivalence:
cargo run --locked -p chronicle-wal --example l3_market_replay
```

The standard output of `book_session`, captured from a clean clone and identical to [`book_session.expected.txt`](../crates/chronicle-core/examples/book_session.expected.txt).

```text
1 accepted order=1
2 accepted order=2
3 trade maker=1 taker=3 price=100 qty=4
3 filled order=3
4 amended order=1 price=99 qty=6
5 cancelled order=2 reason=requested
6 accepted order=4
7 trade maker=4 taker=5 price=105 qty=20
7 filled order=4
7 expired order=5 remaining=5
8 accepted order=6
rejected order=7: post-only order at price 105 would cross the opposite best price 106
9 trade maker=6 taker=8 price=106 qty=5
9 filled order=6
9 filled order=8
rejected order=9: fill-or-kill order requested 50 but only 0 is executable
10 accepted order=10
11 cancelled order=10 reason=self-trade-prevention
11 accepted order=11
12 trade maker=11 taker=12 price=100 qty=4
12 filled order=11
12 accepted order=12
13 self-trade-prevented order=13
14 cancelled order=12 reason=self-trade-prevention
14 self-trade-prevented order=14
summary: live_orders=1
summary: best_bid=99 qty=6
summary: best_ask=none
```

The standard output of `wal_recovery`, identical to [`wal_recovery.expected.txt`](../crates/chronicle-wal/examples/wal_recovery.expected.txt).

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

## Seeded bench from the command line

`chronicle-cli bench` applies a seeded synthetic load to a fresh book and prints a summary. The same seed always gives the same counts and top of book, and a different seed gives a different session.

```sh
cargo build --locked -p chronicle-lob-cli --bin chronicle-cli
./target/debug/chronicle-cli bench --ops 100000 --seed 7 --json
./target/debug/chronicle-cli bench --ops 100000 --seed 7 --json
./target/debug/chronicle-cli bench --ops 100000 --seed 8 --json
```

The standard output, captured from a release build:

```text
{"applied":61214,"best_ask":297,"best_bid":277,"live_orders":620,"ops":100000,"rejected":38786,"seed":7,"trades":35626}
{"applied":61214,"best_ask":297,"best_bid":277,"live_orders":620,"ops":100000,"rejected":38786,"seed":7,"trades":35626}
{"applied":62130,"best_ask":295,"best_bid":292,"live_orders":649,"ops":100000,"rejected":37870,"seed":8,"trades":36151}
```

[docs/DESIGN-NOTES.md](../docs/DESIGN-NOTES.md) runs the same check at one million commands on a release build.
