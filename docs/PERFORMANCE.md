# Performance baseline

This file is the canonical benchmark record for `chronicle-lob`, per
`CHECK-DOC-1` (`docs/INVARIANTS.md`). The headline table in `README.md` cites
exact figures and provenance from the latest pass below. Every figure
names its benchmark, its workload, and the machine class it was measured
on, and a figure is only ever compared against a later run of the same
benchmark on the same machine class.

## Verification pass of 2026-12-28 (v1.0.0, seventh)

Recorded from bench run 52220778884 at ccc3410c
(2026-12-28), the figures read from the criterion
job log. The workload is unchanged from the passes
below (12,000 live orders across 240 active levels).

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (resting limit order) | 29.75 ns | 33.616 Melem/s |
| cancel | 19.82 ns | 50.466 Melem/s |
| best bid and ask | 8.78 ns | 113.94 Melem/s |
| amend | 22.91 ns | 43.640 Melem/s |
| mass cancel, per order (batch of 800) | 52.48 ns | 19.056 Melem/s |
| match sweep (60 levels, 600 makers) | 12.08 us | 49.662 Melem/s |
| depth (100 levels) | 319.46 ns | 313.02 Melem/s |
| WAL append (one add frame) | 32.38 ns | 2.0709 GiB/s |
| recovery (5,000 frames) | 605.21 us | 567.28 MiB/s |
| recovery from reader (5,000 frames) | 282.96 us | 1.1849 GiB/s |
| snapshot encode and decode round trip | 1.50 ms | 603.59 MiB/s |

Each figure is the criterion slope point estimate
for its benchmark, with throughput as criterion
reported it. The mass-cancel per-order figure is
the per-call time (41.98 us) divided by the batch
of 800 orders the benchmark cancels per call, the
batch proven from the per-call time and the
reported throughput. This runner measured faster
than the previous pass on most benchmarks, as
shared runners vary; no verdict is claimed across
passes.

### Verification pass of 2026-12-26 (v1.0.0, sixth)

Recorded from bench run 52033471828 at 2e07681b
(2026-12-26), the figures read from the criterion
job log. The workload is unchanged from the passes
below (12,000 live orders across 240 active levels).

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (resting limit order) | 52.28 ns | 19.127 Melem/s |
| cancel | 37.38 ns | 26.753 Melem/s |
| best bid and ask | 14.06 ns | 71.144 Melem/s |
| amend | 43.01 ns | 23.249 Melem/s |
| mass cancel, per order (batch of 800) | 104.05 ns | 9.6107 Melem/s |
| match sweep (60 levels, 600 makers) | 23.01 us | 26.078 Melem/s |
| depth (100 levels) | 5.70 ns | 175.46 Melem/s |
| WAL append (one add frame) | 59.16 ns | 1.1335 GiB/s |
| recovery (5,000 frames) | 964.21 us | 356.07 MiB/s |
| recovery from reader (5,000 frames) | 551.79 us | 622.20 MiB/s |
| snapshot encode and decode round trip | 2.27 ms | 397.67 MiB/s |

Each figure is the criterion slope point estimate
for its benchmark, with throughput as criterion
reported it. The mass-cancel per-order figure is
the per-call time (83.24 us) divided by the batch
of 800 orders the benchmark cancels per call, the
batch proven from the per-call time and the
reported throughput. This runner measured slower
than the previous pass on most benchmarks, as
shared runners vary; no verdict is claimed across
passes.

### Verification pass of 2026-12-20 (v1.0.0, fifth)

Recorded from bench run `50642217042` at commit `5adc9b7d`
(GitHub-hosted Linux runner, criterion slope point estimates;
per-element figures derived from the reported throughput).

| Benchmark | Time | Throughput |
|---|---|---|
| add (resting) | 40.23 ns | 24.860 Melem/s |
| cancel | 28.13 ns | 35.546 Melem/s |
| best bid/ask | 11.76 ns | 85.003 Melem/s |
| amend (resting) | 32.49 ns | 30.780 Melem/s |
| mass cancel (800 orders) | 64.82 us | 12.342 Melem/s |
| match sweep (60 levels, 600 makers) | 16.93 us | 35.437 Melem/s |
| depth (100 levels) | 388.22 ns | 257.59 Melem/s |
| WAL append (add frame) | 43.27 ns | 1.5497 GiB/s |
| WAL recovery (5,000 frames) | 753.15 us | 455.85 MiB/s |
| WAL recovery from reader (5,000 frames) | 397.61 us | 863.46 MiB/s |
| snapshot encode/decode round trip | 1.88 ms | 480.54 MiB/s |

### Verification pass of 2026-12-20 (v1.0.0, fourth)

Recorded from bench run `50599356412` at commit `f0f4aef4`
(GitHub-hosted Linux runner, criterion slope point estimates;
per-element figures derived from the reported throughput).

| Benchmark | Time | Throughput |
|---|---|---|
| add (resting) | 34.21 ns | 29.229 Melem/s |
| cancel | 22.88 ns | 43.705 Melem/s |
| best bid/ask | 9.85 ns | 101.57 Melem/s |
| amend (resting) | 26.31 ns | 38.001 Melem/s |
| mass cancel (800 orders) | 52.28 us | 15.302 Melem/s |
| match sweep (60 levels, 600 makers) | 13.84 us | 43.343 Melem/s |
| depth (100 levels) | 442.25 ns | 226.11 Melem/s |
| WAL append (add frame) | 30.09 ns | 2.2284 GiB/s |
| WAL recovery (5,000 frames) | 540.59 us | 635.09 MiB/s |
| WAL recovery from reader (5,000 frames) | 316.18 us | 1085.85 MiB/s |
| snapshot encode/decode round trip | 1.94 ms | 464.47 MiB/s |

### Verification pass of 2026-12-19 (v1.0.0, third)

Recorded from bench run `50568781149` at commit `01ec0600`
(GitHub-hosted Linux runner, criterion slope point estimates;
per-element figures derived from the reported throughput).

| Benchmark | Time | Throughput |
|---|---|---|
| add (resting) | 35.57 ns | 28.115 Melem/s |
| cancel | 23.13 ns | 43.228 Melem/s |
| best bid/ask | 9.75 ns | 102.58 Melem/s |
| amend (resting) | 26.72 ns | 37.427 Melem/s |
| mass cancel (800 orders) | 52.17 us | 15.336 Melem/s |
| match sweep (60 levels, 600 makers) | 14.92 us | 40.209 Melem/s |
| depth (100 levels) | 433.43 ns | 230.72 Melem/s |
| WAL append (add frame) | 30.33 ns | 2.2110 GiB/s |
| WAL recovery (5,000 frames) | 520.76 us | 659.28 MiB/s |
| WAL recovery from reader (5,000 frames) | 307.76 us | 1115.54 MiB/s |
| snapshot encode/decode round trip | 2.02 ms | 446.55 MiB/s |

### Verification pass of 2026-12-19 (v1.0.0, second)

Bench workflow run 50537480236 at commit d4367d86db9a.
Criterion slope point estimates on the hosted runner.
Per-element figures derive from the recorded throughput.

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (12,000 live orders across 240 active levels) | 44.46 ns | 22.492 Melem/s |
| cancel | 29.27 ns | 34.162 Melem/s |
| best_bid_ask | 12.91 ns | 77.452 Melem/s |
| amend | 43.18 ns | 23.158 Melem/s |
| mass cancel by participant (800 orders) | 95.33 ns/order | 10.490 Melem/s |
| sweep (60 levels, 600 makers) | 20.69 us | 28.994 Melem/s |
| depth (100 levels) | 577.76 ns | 173.08 Melem/s |
| wal append (one add frame) | 40.33 ns | 1.6626 GiB/s |
| recovery (5,000 frames) | 710.61 us | 483.14 MiB/s |
| recovery from reader (5,000 frames) | 431.04 us | 796.50 MiB/s |
| snapshot encode and decode round trip | 2.68 ms | 337.58 MiB/s |

### Verification pass of 2026-12-19 (v1.0.0)

Bench dispatch run `50499071157` at `f2342c6d` (criterion job `155818182097`)
on a GitHub-hosted `ubuntu-latest` runner, criterion 0.8.2 slope point
estimates, per-element values derived from throughput where the bench
measures a batch (12,000 live orders across 240 active levels):

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (resting) | 38.99 ns | 25.645 Melem/s |
| cancel | 27.55 ns | 36.304 Melem/s |
| best_bid_ask | 11.77 ns | 84.968 Melem/s |
| amend (resting) | 32.18 ns | 31.080 Melem/s |
| mass cancel (800 orders) | 81.14 ns/order (64.91 us/call, batch of 800) | 12.325 Melem/s |
| sweep (60 levels, 600 makers) | 16.85 us | 35.617 Melem/s |
| depth (100 levels) | 389.08 ns | 257.02 Melem/s |
| wal_append (one frame) | 43.55 ns/frame | 1.5397 GiB/s |
| recovery (5,000 frames) | 749.43 us | 458.11 MiB/s |
| recovery from reader (5,000 frames) | 408.17 us | 841.14 MiB/s |
| snapshot round trip (12,000 orders) | 1.87 ms | 483.43 MiB/s |

## Refreshing the baseline

Dispatch the benchmarks workflow (`.github/workflows/bench.yml`) against
the `main` head to be measured, then add a new dated section above with
the run id, commit, and the same table.

---

## Historical baselines (reverse chronological)

### Verification pass of 2026-12-09 (v0.4.0)

Bench dispatch run `48361920871` at `7fe82857` (criterion job `148510495944`)
on a GitHub-hosted `ubuntu-latest` runner, criterion 0.8.2 slope point
estimates, per-element values derived from throughput where the bench
measures a batch (12,000 live orders across 240 active levels):

| Benchmark | Time | Throughput |
| --- | --- | --- |
| add (resting) | 44.48 ns | 22.480 Melem/s |
| cancel | 24.04 ns | 41.598 Melem/s |
| best_bid_ask | 11.75 ns | 85.141 Melem/s |
| amend (resting) | 26.24 ns | 38.115 Melem/s |
| mass cancel (800 orders) | 74.47 ns/order (59.58 us/call, batch of 800) | 13.429 Melem/s |
| sweep (60 levels, 600 makers) | 18.00 us | 33.327 Melem/s |
| depth (100 levels) | 391.61 ns | 255.36 Melem/s |
| wal_append (one frame) | 42.53 ns/frame | 1.5765 GiB/s |
| recovery (5,000 frames) | 402.23 us | 853.55 MiB/s |
| recovery from reader (5,000 frames) | 421.29 us | 814.94 MiB/s |
| snapshot round trip (12,000 orders) | 1.84 ms | 489.77 MiB/s |

### Verification pass of 2026-12-02

Bench dispatch run 46849301537 at `4bcc2d8f` (criterion job `143349560347`) on `ubuntu-latest`, slope point estimates:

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

### Verification pass of 2026-11-30

Bench dispatch run 46565506720 at `b916ecea` (criterion job `142363292749`) on `ubuntu-latest`, slope point estimates:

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

### Verification pass of 2026-11-28

Bench dispatch run 46194344887 at `57e287b5` (criterion job `141132073508`) on `ubuntu-latest`, slope point estimates:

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

### Verification pass of 2026-11-27 (4f677eed)

Bench dispatch run 46105905131 at `4f677eed` (criterion job `140858460736`) on `ubuntu-latest`, slope point estimates:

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

### Verification pass of 2026-11-27 (8f17d9f4)

Bench dispatch run 45963423977 at commit `8f17d9f4` on `ubuntu-latest`, criterion 0.8.2 slope point estimates:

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

### Release 0.3.0 baseline pass of 2026-11-25

Bench dispatch run 45707524841 at commit `43415ab2` on `ubuntu-latest`, criterion 0.8.2 slope point estimates (first pass after adding streaming `recover_from_reader` and `black_box` harness alignment):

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

### Criterion 0.8.2 harness pass of 2026-11-25

Bench dispatch run 45601655307 at `bcc3f1c5` on `ubuntu-latest` (first pass under criterion 0.8.2): add 40.58 ns, cancel 24.11 ns, best_bid_ask 11.73 ns, amend 24.53 ns, mass cancel 73.69 ns/order (58.95 us/call), sweep 27.33 us, depth 915.02 ns, wal_append 41.34 ns (1,661.25 MiB/s), recovery 422.01 us (813.54 MiB/s), snapshot round trip 1.22 ms (741.78 MiB/s).

### Streaming recovery refresh of 2026-11-19

Bench dispatch run 44601074213 at commit `fbee5f82` on `ubuntu-latest`: add 34.80 ns, cancel 18.64 ns, best_bid_ask 5.77 ns, amend 22.13 ns, mass cancel 61.70 ns/order (49.36 us/call), sweep 28.15 us, depth 1.28 us, wal_append 29.14 ns (2,356.37 MiB/s), recovery 322.14 us (1,065.90 MiB/s), snapshot round trip 1.23 ms (734.82 MiB/s).

### Slicing-by-8 CRC32C pass of 2026-11-17

Bench dispatch run 44153859460 at `dcf5e176` on `ubuntu-latest`: wal_append 57.33 ns/frame (1,197.73 MiB/s vs 748.50 MiB/s before), recovery 545.66 us (629.19 MiB/s vs 499.02 MiB/s before).

### Amend, mass-cancel, and snapshot pass of 2026-11-17

Bench dispatch run 44148139727 at commit `4bf3ffc0` on `ubuntu-latest`: amend 18.45 ns (54.19M ops/s), mass cancel 52.82 ns/order (42.25 us total for 800 orders), snapshot round trip 3.89 ms mean (232.08 MiB/s).

### Stream measurement pass of 2026-11-16

Bench dispatch run 43994370865 at commit `6e1b4ecc` on `ubuntu-latest`: add 41.00 ns (24.39M ops/s), cancel 23.88 ns (41.88M ops/s), best_bid_ask 7.97 ns, sweep 40.60 us, depth 1.04 us, wal_append 118.45 ns (579.71 MiB/s), recovery 873.64 us (392.98 MiB/s).

### Baseline of 2026-11-16 (superseded batched-rebuild harness)

Bench dispatch run 43933403898 at commit `cd05902d` on `ubuntu-latest`: add 123.45 us and cancel 117.82 us (these initial numbers charged a full 12,000-order book rebuild inside each batch iteration and were superseded the same day by the stream harness above), best_bid_ask 11.04 ns, sweep 38.23 us, depth 1.10 us, wal_append 135.37 ns (507.22 MiB/s), recovery 1.06 ms (325.00 MiB/s).
