# Performance baseline

This file is the one place measured numbers live, per the rule in
docs/INVARIANTS.md (CHECK-DOC-1). The README and the invariant
matrix quote no numbers. Every figure below names its benchmark,
its workload, and the machine class it was measured on, and a
figure is only ever compared against a later run of the same
benchmark on the same machine class.

## Baseline of 2026-11-16

Source: benchmarks workflow run 43933403898, dispatched manually
against main at commit cd05902d, executed on a GitHub-hosted
ubuntu-latest runner. Criterion ran with its default settings.
Each cell gives the median estimate with criterion's confidence
range in brackets.

| Benchmark | Workload | Time | Throughput |
| --- | --- | --- | --- |
| add_cancel_best/add_resting | One resting limit add per iteration on a book holding 12,000 live orders across 240 levels | 123.45 µs [122.99, 123.89] | 8.10 thousand ops/s |
| add_cancel_best/cancel | One cancel per iteration on the same occupied book | 117.82 µs [117.15, 118.40] | 8.49 thousand ops/s |
| add_cancel_best/best_bid_ask | One best bid and best ask lookup pair per iteration on the same occupied book | 11.04 ns [11.02, 11.06] | 90.60 million ops/s |
| match_sweep/sweep_60_levels_600_makers | One incoming order filling 600 resting makers across 60 levels | 38.23 µs [36.35, 39.85] | 15.70 million makers/s |
| depth/depth_100_levels | One depth query returning 100 levels from a book with 200 active levels and ten orders per level | 1.10 µs [1.08, 1.11] | 91.24 million levels/s |
| wal_append/append_add_frame | One 72-byte add frame per append into a discarding sink, encoding and framing only, no storage device | 135.37 ns [135.31, 135.45] | 507.22 MiB/s |
| recovery/recover_5000_frames | Full replay of a 5,000-frame log of add frames (360,000 bytes) into a fresh book | 1.06 ms [1.05, 1.06] | 325.00 MiB/s |

## Reading this baseline

The add and cancel figures come from a batched harness that
rebuilds the occupied book per batch, so they carry more harness
weight than the raw operation cost. They are still the comparison
point for later runs of the same harness, which is the job of a
baseline. The best-price lookup, the sweep, the depth query, the
append, and the recovery figures measure their operations
directly.

## Stream measurement pass of 2026-11-16

Source: benchmarks workflow run 43994370865, dispatched manually
against main at commit 6e1b4ecc, executed on a GitHub-hosted
ubuntu-latest runner. This pass re-measured the add and cancel
benchmarks after switching to a stream harness:
each now measures a stream of 1,000 operations on one pre-built
occupied book instead of single operations in batches that
rebuilt the book per batch. The add and cancel rows below are
per operation, derived from criterion's stream estimates. The
best-price benchmark moved to its own criterion group with its
measurement unchanged. The remaining rows are fresh readings of
unchanged benchmarks from the same run.

| Benchmark | Workload | Time | Throughput |
| --- | --- | --- | --- |
| add_cancel_best/add_resting | Stream of 1,000 resting limit adds on the 12,000-order occupied book, per operation | 41.00 ns [40.81, 41.23] | 24.39 million ops/s |
| add_cancel_best/cancel | Stream of 1,000 cancels of resting orders on the same occupied book, per operation | 23.88 ns [23.70, 24.10] | 41.88 million ops/s |
| best_bid_ask/best_bid_ask | One best bid and best ask lookup pair per iteration on the same occupied book | 7.97 ns [7.96, 7.97] | 125.52 million ops/s |
| match_sweep/sweep_60_levels_600_makers | One incoming order filling 600 resting makers across 60 levels | 40.60 µs [35.88, 44.95] | 14.78 million makers/s |
| depth/depth_100_levels | One depth query returning 100 levels from a book with 200 active levels and ten orders per level | 1.04 µs [0.98, 1.10] | 96.04 million levels/s |
| wal_append/append_add_frame | One 72-byte add frame per append into a discarding sink, encoding and framing only, no storage device | 118.45 ns [117.32, 120.11] | 579.71 MiB/s |
| recovery/recover_5000_frames | Full replay of a 5,000-frame log of add frames (360,000 bytes) into a fresh book | 873.64 µs [873.17, 874.17] | 392.98 MiB/s |

The stream figures supersede the first baseline's add and cancel
rows for comparison purposes: the old rows charged a full book
rebuild to each operation, and the honest per-operation costs
are roughly three orders of magnitude below them. The first
baseline stays above as the historical record of the first
measurement, caveat included. The unchanged benchmarks also
moved between the two runs (recovery reads 392.98 MiB/s here
against 325.00 in the first baseline), which is the run-to-run
variance of shared hosted runners and the reason this file
compares like with like and treats single runs as readings, not
verdicts.

## Amend, mass-cancel, and snapshot pass of 2026-11-17

Source: benchmarks workflow run 44148139727, dispatched manually
against main at commit 4bf3ffc0, executed on a GitHub-hosted
ubuntu-latest runner. This pass records the amend, mass-cancel, and snapshot round-trip benchmarks. Figures
are criterion's point estimates with the confidence range in
brackets, per operation where the benchmark counts operations;
the snapshot row reports the mean because criterion produced no
slope fit for that series.

| Benchmark | Workload | Time | Throughput |
| --- | --- | --- | --- |
| amend/amend_resting | Stream of 1,000 price-and-quantity amends against resting orders on the 12,000-order occupied book, per amend | 18.45 ns [18.39, 18.52] | 54.19 million ops/s |
| mass_cancel/cancel_by_participant | One cancel_by_participant call removing one participant's 800 resting orders from the 12,000-order occupied book, per cancelled order | 52.82 ns [51.93, 54.03] | 18.93 million orders/s |
| snapshot/encode_decode_round_trip | One encode and decode round trip of a snapshot state holding 12,000 live orders (947,012 encoded bytes), per round trip | 3.89 ms [3.87, 3.93] | 232.08 MiB/s |

The amend stream amends each target order once, moving its price
60 levels inside the bid band and raising its quantity, so every
amend takes the level-move path and none crosses the spread. The
mass cancel figure is per cancelled order over a single call;
the call as a whole measured 42.25 µs. The snapshot round trip
is the first measurement of the snapshot codec's cost at this
occupancy and stands as its baseline for later comparison.

## Slicing-by-8 CRC32C pass of 2026-11-17

Source: benchmarks workflow run 44153859460 against main at dcf5e176 on a GitHub-hosted ubuntu-latest runner. Replacing the byte-at-a-time CRC32C update in chronicle-wal with slicing-by-8 was verified by a before and after reading of the two surfaces that run the checksum over every byte. The before readings come from run 44148139727 above, from run 44148139727 on the same runner class.

| Benchmark | Before | After |
| --- | --- | --- |
| wal_append, per frame | 91.74 ns | 57.33 ns [57.31, 57.35] |
| wal_append throughput | 748.50 MiB/s | 1,197.73 MiB/s |
| recovery of 5,000 frames | 687.99 µs | 545.66 µs [544.10, 547.48] |
| recovery throughput | 499.02 MiB/s | 629.19 MiB/s |

The append surface runs at 1.60 times its former throughput and the recovery surface at 1.26 times. Checksum values are unchanged. A differential test in the crc module proves the slicing implementation against a bit-at-a-time reference written straight from the polynomial at every input length from 0 to 517 and across six streaming split sizes, and the golden check value and the stored fixtures across the suite stand unmodified.

## Streaming recovery refresh of 2026-11-19

Source: benchmarks workflow run 44601074213, dispatched against
main at commit fbee5f82, executed on a GitHub-hosted ubuntu-latest
runner. This is the first full pass after the streaming scanner, streaming recovery, and checkpoint workflow landed; every surface is
re-measured on the current code. Figures are criterion's slope
estimates with the confidence range in brackets, per operation
where the benchmark counts operations.

| Benchmark | Workload | Time | Throughput |
| --- | --- | --- | --- |
| add_cancel_best/add_resting | Stream of 1,000 resting limit adds on the 12,000-order occupied book, per operation | 34.80 ns [34.43, 35.31] | 28.73 million ops/s |
| add_cancel_best/cancel | Stream of 1,000 cancels of resting orders on the same occupied book, per operation | 18.64 ns [18.61, 18.68] | 53.64 million ops/s |
| best_bid_ask/best_bid_ask | One best bid and best ask lookup pair per iteration on the same occupied book | 5.77 ns [5.75, 5.79] | 173.31 million ops/s |
| amend/amend_resting | Stream of 1,000 price-and-quantity amends against resting orders on the same occupied book, per amend | 22.13 ns [22.09, 22.18] | 45.18 million ops/s |
| mass_cancel/cancel_by_participant | One cancel_by_participant call removing one participant's 800 resting orders from the same occupied book, per cancelled order | 61.70 ns [61.49, 61.99] | 16.21 million orders/s |
| match_sweep/sweep_60_levels_600_makers | One incoming order filling 600 resting makers across 60 levels | 28.15 µs [27.72, 28.50] | 21.31 million makers/s |
| depth/depth_100_levels | One depth query returning 100 levels from a book with 200 active levels and ten orders per level | 1.28 µs [1.17, 1.40] | 78.25 million levels/s |
| wal_append/append_add_frame | One 72-byte add frame per append into a discarding sink, encoding and framing only, no storage device | 29.14 ns [29.13, 29.15] | 2,356.37 MiB/s |
| recovery/recover_5000_frames | Full replay of a 5,000-frame log of add frames (360,000 bytes) into a fresh book | 322.14 µs [321.90, 322.43] | 1,065.90 MiB/s |
| snapshot/encode_decode_round_trip | One encode and decode round trip of a snapshot state holding 12,000 live orders (947,012 encoded bytes), per round trip | 1.23 ms [1.23, 1.23] | 734.82 MiB/s |

The mass cancel call as a whole measured 49.36 µs. The snapshot
row is a slope estimate this time; the 2026-11-17 coverage pass reported the mean
because that run produced no slope fit. Several surfaces read
well above their last recorded figures on this run (the append
surface at about twice its slicing-by-8 reading, recovery at about 1.7
times), while amend and mass cancel read slower than their 2026-11-17
figures. No performance code changed between the slicing-by-8 pass and
this one except the streaming rebuild the recovery path shares,
so per this file's rule the run stands as the new comparison
point for later runs on this machine class, and its movements
are readings, not verdicts about the code.

## Criterion 0.8.2 harness pass of 2026-11-25

Measured on the standard GitHub-hosted ubuntu-latest
runner from bench dispatch run 45601655307 at main
bcc3f1c5, the first full pass under criterion 0.8.2
(upgrading the benchmark harness from 0.5.1).
No engine or WAL code has changed since the 2026-11-19 pass;
the only change under measurement is the harness
itself and its black_box source. Slope estimates,
point estimates as recorded by the harness:

- add (INV-LAT-1): 40.58 ns per operation, a stream
  of 1,000 resting adds on an occupied book.
- cancel (INV-LAT-1): 24.11 ns per operation over
  the same stream shape.
- best_bid_ask (INV-LAT-1): 11.73 ns per call.
- amend (INV-LAT-6): 24.53 ns per amend.
- mass cancel (INV-LAT-7): 73.69 ns per cancelled
  order (58.95 microseconds per 800-order call).
- sweep (INV-LAT-2): 27.33 microseconds for the
  60-level, 600-maker sweep.
- depth (INV-LAT-3): 915.02 ns for 100 levels.
- wal_append (INV-LAT-4): 41.34 ns per frame,
  1,661.25 MiB/s.
- recovery (INV-LAT-4): 422.01 microseconds for
  5,000 frames, 813.54 MiB/s.
- snapshot round trip (INV-LAT-8): 1.22 ms,
  741.78 MiB/s.

Against the 2026-11-19 pass the small operations read slower
(add 34.80, cancel 18.64, best_bid_ask 5.77 ns then)
and depth and the sweep read faster, the same
two-way movement this file has shown between every
pair of passes on shared runners. The pass exists so
the record stands on the current harness, not as
evidence of a performance change: none is claimed.

## 0.3.0 harness and algorithm notes (2026-11-25)

Release 0.3.0 aligns the Criterion suite and core bitmap hierarchy ahead
of the next hosted `bench.yml` dispatch on `ubuntu-latest`:

- `recovery/recover_from_reader_5000_frames` joins `bench_recovery`
  alongside `recovery/recover_5000_frames` (INV-LAT-4), measuring bounded
  8 KiB streaming recovery over the same 5,000-frame (360,000-byte) log.
- `depth/depth_100_levels` now measures `Book::depth` directly on a
  pre-built `&Book` instead of dropping `Book` inside `iter_batched`,
  and `Bitmap::highest_below` and `Bitmap::lowest_above` step through
  the 64-ary summary hierarchy in `O(bitmap depth)` rather than scanning
  leaf words.
- `match_sweep/sweep_60_levels_600_makers` returns `(book, storage)` from
  its `iter_batched` routine so Criterion drops both outside the timed
  window (INV-LAT-2).
- `snapshot/encode_decode_round_trip` hoists its reusable `Vec<u8>`
  outside `b.iter` to measure steady-state encode and decode without
  per-iteration heap allocation, paired with `save_snapshot_with_buffer`
  in `chronicle-wal` (INV-ALLOC-3) and unconditional structural
  validation in both `decode_snapshot` and `Book::from_snapshot_state`
  (INV-SNAP-1).
- `add_cancel_best` and `amend` wrap all inputs and outputs in
  `black_box`.

Per CHECK-DOC-1, hosted-runner readings for the updated suite are
recorded only from a dispatched `.github/workflows/bench.yml` run on the
standard `ubuntu-latest` runner class.

## Release 0.3.0 baseline pass of 2026-11-25

Measured on GitHub-hosted `ubuntu-latest` runners
(bench dispatch run 45707524841 at commit
43415ab2), criterion 0.8.2, slope point estimates.
This is the first pass over the post-launch code:
the 0.3.0 launch changed hot paths and reworked
several benchmark measurement windows, so figures
are recorded as measured under the current harness
and are not a performance verdict against the
earlier 2026-11-25 pass; where the windows changed, even
the direction of a difference is not evidence.

| Benchmark | Measured |
| --- | --- |
| add (one resting add, batch of 1,000) | 58.58 ns per operation |
| cancel (one resting order, batch of 1,000) | 35.03 ns per operation |
| best_bid_ask | 14.11 ns per call |
| amend (one resting order, batch of 1,000) | 35.60 ns per amend |
| mass cancel (800 orders of one participant) | 96.82 ns per cancelled order (77.45 us per call) |
| match sweep (60 levels, 600 makers) | 24.04 us per sweep |
| depth (100 levels) | 539.78 ns per call |
| wal append (one Add frame) | 56.98 ns per frame (1,205.02 MiB/s) |
| recovery (5,000 frames) | 560.92 us (612.07 MiB/s) |
| recovery from reader (5,000 frames) | 570.08 us (602.23 MiB/s) |
| snapshot round trip (about 903 KB encoded) | 2.20 ms (410.89 MiB/s) |

The recovery-from-reader line is new in this pass:
the launch added benchmark coverage for the
streaming recovery entry point beside the slice
form, and the two stand within two percent of each
other here.

## Verification pass of 2026-11-27 (8f17d9f4)

Measured on GitHub-hosted `ubuntu-latest` runners
(bench dispatch run 45963423977 at commit
8f17d9f4), criterion 0.8.2, slope point estimates.
No core code changed between this pass and the
0.3.0 baseline pass; the figures are recorded as
measured under the current harness and are not a
performance verdict against any earlier pass,
since runner variance alone moves these numbers.

| Benchmark | Measured |
| --- | --- |
| add (one resting add, batch of 1,000) | 44.02 ns per operation |
| cancel (one resting order, batch of 1,000) | 24.08 ns per operation |
| best_bid_ask | 11.80 ns per call |
| amend (one resting order, batch of 1,000) | 25.49 ns per amend |
| mass cancel (800 orders of one participant) | 75.14 ns per cancelled order (60.11 us per call) |
| match sweep (60 levels, 600 makers) | 18.61 us per sweep |
| depth (100 levels) | 394.68 ns per call |
| wal append (one Add frame) | 41.98 ns per frame (1.5972 GiB/s) |
| recovery (5,000 frames) | 402.74 us (852.47 MiB/s) |
| recovery from reader (5,000 frames) | 435.40 us (788.52 MiB/s) |
| snapshot round trip (about 903 KB encoded) | 1.87 ms (481.98 MiB/s) |

## Verification pass of 2026-11-27 (4f677eed)

Bench dispatch run 46105905131 at 4f677eed,
criterion job 140858460736, slope point estimates:

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (resting) | 42.15 ns | 23.73 Melem/s |
| cancel | 20.90 ns | 47.85 Melem/s |
| best bid and ask | 10.83 ns | 92.33 Melem/s |
| amend (resting) | 24.35 ns | 41.08 Melem/s |
| mass cancel (per order) | 72.22 ns | 13.85 Melem/s |
| sweep (60 levels, 600 makers) | 18.12 us | 33.11 Melem/s |
| depth (100 levels) | 479.33 ns | 208.62 Melem/s |
| WAL append (one frame) | 30.77 ns | 2.1794 GiB/s |
| recovery (5,000 frames) | 359.22 us | 955.75 MiB/s |
| recovery from reader (5,000 frames) | 379.29 us | 905.17 MiB/s |
| snapshot round trip | 2.23 ms | 405.13 MiB/s |

No core code changed since the 8f17d9f4
pass; the figures are recorded as the current
baseline, and no performance verdict is claimed
across passes.

## Verification pass of 2026-11-28

Bench dispatch run 46194344887 at 57e287b5,
criterion job 141132073508, slope point estimates:

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (resting) | 36.23 ns | 27.60 Melem/s |
| cancel | 18.95 ns | 52.77 Melem/s |
| best bid and ask | 10.14 ns | 98.64 Melem/s |
| amend (resting) | 22.24 ns | 44.97 Melem/s |
| mass cancel (per order) | 61.65 ns | 16.22 Melem/s |
| sweep (60 levels, 600 makers) | 17.73 us | 33.84 Melem/s |
| depth (100 levels) | 442.85 ns | 225.81 Melem/s |
| WAL append (one frame) | 28.41 ns | 2.3600 GiB/s |
| recovery (5,000 frames) | 318.26 us | 1.0535 GiB/s |
| recovery from reader (5,000 frames) | 337.83 us | 1016.3 MiB/s |
| snapshot round trip | 1.95 ms | 463.57 MiB/s |

No core code changed since the 2026-11-27
passes; the figures are recorded as the current
baseline, and no performance verdict is claimed
across passes.

## Verification pass of 2026-11-30

Bench dispatch run 46565506720 at b916ecea
(criterion job 142363292749), slope point
estimates, per-element values derived from
throughput where the bench measures a batch.

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add | 36.05 ns | 27.741 Melem/s |
| cancel | 18.71 ns | 53.456 Melem/s |
| best_bid_ask | 10.13 ns | 98.751 Melem/s |
| amend | 22.14 ns | 45.163 Melem/s |
| mass cancel | 62.28 ns/order (49.82 us/call, batch of 800) | 16.058 Melem/s |
| sweep | 18.46 us | 32.498 Melem/s |
| depth | 442.71 ns | 225.88 Melem/s |
| wal_append | 27.93 ns/frame | 2.4006 GiB/s |
| recovery | 320.90 us | 1.0448 GiB/s |
| recovery from reader | 336.28 us | 1021.0 MiB/s |
| snapshot round trip | 1.96 ms | 460.08 MiB/s |

No core code has changed since the
2026-11-28 pass, so no performance verdict
is claimed across passes; the figures stand
as the current runner's record.

## Verification pass of 2026-12-02

Bench dispatch run 46849301537 at 4bcc2d8f
(criterion job 143349560347), slope point
estimates, per-element values derived from
throughput where the bench measures a batch.

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add | 60.03 ns | 16.659 Melem/s |
| cancel | 32.80 ns | 30.490 Melem/s |
| best_bid_ask | 14.15 ns | 70.650 Melem/s |
| amend | 35.27 ns | 28.351 Melem/s |
| mass cancel | 96.31 ns/order (77.05 us/call, batch of 800) | 10.383 Melem/s |
| sweep | 24.67 us | 24.322 Melem/s |
| depth | 549.19 ns | 182.09 Melem/s |
| wal_append | 57.15 ns/frame | 1.1732 GiB/s |
| recovery | 547.52 us | 627.05 MiB/s |
| recovery from reader | 573.01 us | 599.16 MiB/s |
| snapshot round trip | 2.19 ms | 411.71 MiB/s |

No core code has changed since the
2026-11-28 pass, documentation comments
aside, so no performance verdict is claimed
across passes; the figures stand as the
current runner's record.

## Verification pass of 2026-12-09 (v0.4.0)

Bench dispatch run 48361920871 at 7fe82857
(criterion job 148510495944), slope point
estimates, per-element values derived from
throughput where the bench measures a batch.

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add | 44.48 ns | 22.480 Melem/s |
| cancel | 24.04 ns | 41.598 Melem/s |
| best_bid_ask | 11.75 ns | 85.141 Melem/s |
| amend | 26.24 ns | 38.115 Melem/s |
| mass cancel | 74.47 ns/order (59.58 us/call, batch of 800) | 13.429 Melem/s |
| sweep | 18.00 us | 33.327 Melem/s |
| depth | 391.61 ns | 255.36 Melem/s |
| wal_append | 42.53 ns/frame | 1.5765 GiB/s |
| recovery | 402.23 us | 853.55 MiB/s |
| recovery from reader | 421.29 us | 814.94 MiB/s |
| snapshot round trip | 1.84 ms | 489.77 MiB/s |

No core matching-engine code changed since the
2026-12-02 pass; the figures stand as the v0.4.0
runner record on ubuntu-latest.

## Refreshing the baseline

Dispatch the benchmarks workflow (.github/workflows/bench.yml)
against the main head to be measured, then update this file in a
new dated section with the new run id, the commit, and the same
table. An optimisation lands only with before and after figures
from runs on this machine class.
