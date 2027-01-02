# Post-M4 roadmap

Status: the four-milestone build (M0 through M4) is complete and fully
gated at main head 387200b1. Hosted CI is green on all eight jobs
including the 10,000-case seed sweep, 112 tests pass, and the M4 gate
re-audit closed the INVARIANTS enforcement census at 65 of 65.
Programme 1 below (lanes R1 through R6) is complete: every lane
landed and verified on main at 38733778. DC-1, the publish act, was
decided by David on 2026-11-16 and exercised the same day: all
three crates are live on crates.io at 0.1.0 and verified firsthand
from the registry, the docs builds, and a hosted stranger
consumption run. Programme 2 follows the direction calls and is
the current working plan.

This roadmap is the working plan for everything after M4. Each lane is
scoped, ordered, and carries the gate it must pass. Lanes land through
the same route the milestones used: contract and tests first where
behaviour changes, a branch and pull request for hosted verification,
and a single-commit landing on main whose tree is identical to the
green branch head. Behaviour changes keep docs/INVARIANTS.md in sync
in the same commit, and any new invariant row lands with the test,
oracle, or benchmark that enforces it.

## Audit findings this roadmap answers

The findings below were verified firsthand against main at 387200b1
and the crates.io index on 2026-11-16.

- A-1. chronicle-wal cannot publish as it stands. Its manifest carries
  no description, license, keywords, categories, or repository, and
  crates.io requires a license and a description.
- A-2. chronicle-wal and the CLI depend on workspace crates by path
  only. Cargo requires a version alongside a path for publication, so
  neither crate can publish until the dependency entries carry one.
- A-3. The name chronicle-cli is already taken on crates.io by an
  unrelated crate. The names chronicle-core, chronicle-wal,
  chronicle-lob, and chronicle-lob-cli are unclaimed.
- A-4. The repo has no CHANGELOG.md and no git tags. There is no
  release record and nothing for a release to point at.
- A-5. The repo has no examples anywhere. A new user can read the API
  documentation and the README walkthrough, but no runnable example
  exists in any crate.
- A-6. The five criterion benchmarks are compile-gated only. No
  baseline numbers are recorded anywhere, by design under CHECK-DOC-1,
  which means performance regressions are currently invisible.
- A-7. The WAL and snapshot decoders parse untrusted bytes and are
  covered by crafted corruption cases, but no systematic mutation
  coverage exists. A panic on hostile input would be a defect in the
  product's core promise.
- A-8. Property coverage is strong in the core and present in the WAL
  recovery tests, but there is no byte-level snapshot round-trip
  property and no seed discipline beyond the two CI volumes. Proptest
  regression files are not checked in because none have been produced
  and no lane is charged with producing them.
- A-9. Found by lane R2 on 2026-11-16. save_snapshot fails with an
  Io error when the snapshot path is a bare file name with no
  parent directory, because the atomic write stages its temp file
  in the parent and syncs it. The same call with an explicit
  parent (./name) succeeds. Whether the library should normalise
  an empty parent itself or the requirement should be documented
  on save_snapshot is a decision for lane R6, whose robustness
  scope covers the wal entry points. Decided in lane R6 on
  2026-11-16: the library normalises an empty parent to the
  current directory inside save_snapshot, so a bare file name
  saves and loads like any other path; the unit test
  snapshot_save_and_load_accept_bare_file_name pins it, and the
  wal example drops its ./ workaround.

## Lane R1, publication readiness (starts first)

Goal: every crate in the workspace is mechanically ready to publish
to crates.io, proven by CI, with the publish act itself the only step
left.

Scope:

- Complete the chronicle-wal manifest (description, license,
  keywords, categories, repository) to the standard chronicle-core
  already meets.
- Add version 0.1.0 alongside the path in every intra-workspace
  dependency entry (chronicle-wal on chronicle-core, the CLI on
  both).
- Rename the CLI package from chronicle-cli to chronicle-lob-cli,
  because the old name is taken (A-3). The binary keeps the name
  chronicle-cli, so installed usage does not change. Recorded as
  decided in-lane in the direction calls below.
- Add CHANGELOG.md with an Unreleased section recording the gated
  M0 through M4 build as the 0.1.0 candidate.
- Add a package job to CI. It runs a full cargo package verification
  build for chronicle-core, and a cargo package --list contents audit
  for chronicle-wal and chronicle-lob-cli. The full verification
  build for the dependent crates resolves their dependencies from
  the registry, so it can only pass once chronicle-core is live; the
  job extends to them in the publish sequence recorded below.

Gate: hosted CI green on the lane head including the new package job,
with the package contents of all three crates read and confirmed
against the intended file sets. Cargo.lock stays consistent under
--locked throughout.

Out of scope: the publish act itself, git tags, and GitHub releases.
Those are the publish sequence, gated on the direction call below.

Publish sequence once the call is made: publish chronicle-core
0.1.0, extend the package job to a full verification build and a
publish dry run for chronicle-wal and publish it, then the same for
chronicle-lob-cli, then tag v0.1.0 at the published main head and cut
the CHANGELOG section.

## Lane R2, examples and worked usage

Goal: a new user can run the engine, the log, and the tool within
minutes, from material inside the repo.

Scope:

- A chronicle-core example that builds a book, runs a short session
  across every order type and self-trade policy, and prints the event
  stream.
- A chronicle-wal example that writes a log during a session, takes
  a snapshot mid-session, and recovers from the pair, printing the
  recovered state next to the live one.
- A worked CLI example in the README that uses the same session the
  CLI tests drive, so the behaviour tests already pin its output.

Gate: the examples build under the workspace clippy and test gates,
and a CI step runs the core and wal examples and compares their
output against pinned expectations checked into the lane. The README
example output matches what the CLI tests assert for the same
session.

## Lane R3, documentation depth

Goal: the public API teaches itself, and the format stability rules
are written down before any 1.x promise makes them load-bearing.

Scope:

- Doctests on the public entry points a user touches first (Book
  construction and order entry, WalWriter append, recover, snapshot
  save and load), each one small and runnable.
- Raise missing_docs from warn to deny in the workspace lints, so
  undocumented public items fail CI instead of accumulating.
- A format stability note in docs/ARCHITECTURE.md covering the WAL
  and snapshot version fields, what a version bump means, and the
  rule that readers reject versions they do not know.

Gate: the rustdoc job passes with -D warnings under the raised lint,
and the doctests run and pass inside the existing test job at both
volumes.

## Lane R4, property and seed coverage growth

Goal: the byte formats get the same property rigour the book already
has, and seed handling becomes a recorded discipline.

Scope:

- A byte-level snapshot round-trip property in chronicle-wal. Random
  live sessions are captured, encoded, decoded, and the decoded state
  must equal the captured state exactly.
- A byte-level recovery equivalence property. A random valid log
  recovers to the same book state the live session reached, compared
  through captured snapshot state.
- Seed discipline. Any proptest regression file a failing run
  produces is checked in with the fix that answers it, and the seed
  sweep gains a second seed so main volume runs two seeds at 10,000
  cases each.
- docs/INVARIANTS.md enforcement cells updated in the same commits,
  naming the new properties where they strengthen an existing row.

Gate: the new properties run inside the existing test and seed sweep
jobs and pass at both volumes, and the INVARIANTS matrix names them,
so the enforcement census stays complete.

## Lane R5, performance baselines and measurement

Goal: performance becomes a measured quantity with a recorded
baseline, so later optimisation is argued from numbers.

Scope:

- A manually dispatched CI workflow that runs the full criterion
  suite and uploads the results as an artifact.
- The first baseline recorded in a docs/PERFORMANCE.md that names
  each benchmark, the book configuration it uses, and the machine
  class (the GitHub-hosted runner), satisfying CHECK-DOC-1.
- Optimisation work only where the baseline indicts a hot path, each
  change carrying before and after criterion output from the same
  workflow. Candidate hypotheses are recorded here so they are not
  lost: snapshot encoding buffer reuse in chronicle-wal, and
  streaming reads in the CLI replay path. Neither is a commitment.

Gate: the baseline document lands with artifact links from a real
workflow run, and any optimisation lane carries its before and after
numbers in its pull request.

## Lane R6, decoder hardening

Goal: hostile bytes can only ever produce typed errors, proven by
systematic mutation rather than by crafted cases alone.

Scope:

- A deterministic mutation harness in chronicle-wal tests. Valid WAL
  and snapshot byte strings are mutated at seeded positions (bit
  flips, truncations, extensions, and field overwrites) and fed to
  scan_log, decode_snapshot, and load paths. Every outcome must be a
  typed WalError or a valid decode, never a panic.
- The harness runs at PR volume in the test job, with positions and
  mutation kinds drawn from the same SplitMix64 discipline the rest
  of the repo uses, so any failure reproduces from its seed.
- A new INVARIANTS row under the WAL section naming the harness,
  landed in the same commit as the harness itself.

Gate: the mutation tests pass at both volumes. Any panic the harness
finds is a blocker fixed inside the lane before it lands, with the
minimised input kept as a regression case.

## Order and dependencies

R1 runs first and alone, because publication metadata touches every
manifest and the lock. R2 and R4 follow in either order. R3 follows
R2, because the raised documentation lint should meet the examples
already written. R5 can start once R1 lands, since its workflow is
independent of the code lanes. R6 runs last among the code lanes,
because its INVARIANTS row should be written against the final shape
of the wal test suite after R4.

## Direction calls

- DC-1, the publish act. Publishing 0.1.0 to crates.io is permanent
  and public, so it waits on David's word. Lane R1 makes everything
  ready and stops there. Nothing else in this roadmap depends on it.
  The crates.io token, when the time comes, is David's credential to
  supply through the secure flow.
  Decided by David on 2026-11-16 and exercised the same day.
  chronicle-core, chronicle-wal, and chronicle-lob-cli are published
  at 0.1.0 in that order, each packaged by the hosted publish
  workflow with its full verification build, and the publication is
  verified from the registry API and index, the docs.rs builds for
  the two library crates, and the verify-published workflow's
  scratch consumer and cargo install runs. The publish and
  verification workflows landed ahead of the act at dedb93b3.
- DC-2, the CLI package name. Decided in-lane under the standing
  delegation, because the old name is taken and the fix is
  mechanical: the package becomes chronicle-lob-cli and the binary
  stays chronicle-cli. The decision is reversible at any point
  before DC-1 is exercised.
- DC-3, none open besides DC-1. Any future call the lanes surface
  gets recorded here in the same commit that raises it, rather than
  stopping the lane that found it.

## Programme 2

Written on 2026-11-16 from a fresh audit of the finished build at
main 38733778, seeded by the two instruments programme 1 built for
exactly this purpose: the performance baseline in
docs/PERFORMANCE.md and the mutation harness of lane R6. Publication
was out of scope for this programme when it was written; DC-1 was
decided and exercised while lane S1 ran, and the programme continues
unchanged behind the publication. Every lane runs under the standing
delegation, through the same staged route as before.

### Audit findings for programme 2

Verified firsthand against main at 38733778 on 2026-11-16.

- B-1. The baseline's add and cancel figures measure the harness as
  much as the operation. Both benches use iter_batched with
  SmallInput, rebuilding the 12,000-order occupied book for every
  batch, so the recorded 123.45 and 117.82 microseconds carry setup
  weight the operation itself does not. The baseline document flags
  this honestly; nothing yet corrects the measurement.
- B-2. The CRC32C implementation is byte-at-a-time: one 256-entry
  table, one byte per step in Crc32c::update. The two throughput
  surfaces the baseline measures, WAL append at 507.22 MiB/s into a
  discarding sink and recovery at 325.00 MiB/s, both run this
  checksum over every byte and do little else per byte.
- B-3. Three hot paths have no benchmark at all. Amend is a core
  operation with real work in it, cancel_by_participant drives the
  mass-cancel path the invariants care about, and snapshot encode
  and decode sit on the durability path. The baseline's seven
  benchmarks cover none of them.
- B-4. Every file read in the stack is whole-file. The CLI calls
  fs::read at five sites, the library's scan and recover APIs are
  slice-based, and read_log reads a whole file too. Log size is
  therefore bounded by memory for the tools and for every library
  consumer.
- B-5. The snapshot save protocol opens the parent directory and
  syncs it. That is a Unix operation: the engine and both formats
  are otherwise platform-neutral, CI runs only Ubuntu, and the
  save path as written would fail on Windows. The portability
  claim is untested anywhere but Linux.
- B-6. The R6 mutation harness mutates one point at a time and
  runs 7,500 mutations per CI run. Multi-point corruption and
  deep volumes are unexplored, and no dispatched deep run exists
  to explore them with.

### Lane S1: honest latency measurement

Rework the add_resting and cancel benches in bench_add_cancel_best
to measure operation streams on one pre-built occupied book: a
fixed run of 1,000 distinct operations per iteration, throughput
counted per operation, batch size large. The workload itself does
not change (12,000 live orders across 240 levels, the same prices
and quantities). best_bid_ask keeps its per-call shape.

Gate: a fresh dispatch of the benchmarks workflow records the new
figures in a dated docs/PERFORMANCE.md section that explains the
harness change and why the new figures supersede the add and
cancel rows of the first baseline for comparison purposes. The
first baseline stays in the file as the historical record.

### Lane S2: benchmark coverage completion

Add the three missing benchmarks: bench_amend (amends against the
occupied book), bench_mass_cancel (cancel_by_participant over the
occupied book), and bench_snapshot (one encode and decode round
trip of a snapshot state at a stated live order count). Each
follows the existing bench conventions, black_box throughout and
Throughput set per operation or per byte as fits.

Gate: the bench compile check passes, and a dispatch records all
three in docs/PERFORMANCE.md alongside the existing table.

### Lane S3: CRC slicing

Replace the byte-at-a-time CRC32C update with slicing-by-8: eight
tables built at compile time beside the existing one, eight bytes
per step, with a byte-at-a-time tail. The checksum values must not
change by a single bit: the golden check value, the domain
separation tests, and the frame and snapshot golden vectors all
pin them already.

Gate: the full suite passes at both volumes with every golden
vector unchanged, and before and after figures for wal_append and
recovery from two dispatches are recorded in docs/PERFORMANCE.md.
If the after figures do not improve on the same machine class,
the lane reports that and reverts rather than landing dead weight.

### Lane S4: platform reach

Add macOS and Windows legs to CI running the test and examples
jobs at PR volume. Fix what surfaces. The known first suspect is
the snapshot directory sync of finding B-5: keep the full
protocol on platforms that support it, give the save path a
defined behaviour where directory sync does not exist, and state
the per-platform durability semantics honestly in
ARCHITECTURE.md sections 10.3 and 10.5.

Gate: all three platforms green on main, and the architecture
text matches the behaviour the code now has.

### Lane S5: streaming reads

Give chronicle-wal a streaming scan: frames yielded from a Read
source through bounded buffers, with the same framing decisions,
offsets, and typed errors as scan_log, and a streaming recovery
path if it composes cleanly with the same error shape. Move the
CLI's verify and replay onto the streaming path so log size stops
being bounded by memory anywhere in the stack. The slice-based
APIs stay exactly as they are.

Gate: the CLI test suite passes byte-identical on every pinned
stream, a new test replays a generated 1,000,000-frame log
through the CLI, and the library suite passes at both volumes.

### Lane S6: mutation depth

Extend the R6 harness with multi-point mutations (two and three
simultaneous mutations drawn from the same seeded stream) at
standard volume in the test job, and add a manually dispatched
deep-mutation workflow on the bench workflow's pattern, running
millions of mutations per surface with the outcome counts in the
run log.

Gate: a deep dispatch completes with zero panics, and the
INV-WAL-7 enforcement cell names the multi-point coverage in the
same commit as the harness change.

### Order and dependencies for programme 2

S1 runs first, because every later performance claim compares
against the numbers it corrects. S2 follows, completing the
coverage before any optimisation is argued from it. S3 is
evidence-led and reads its before figures from the existing
baseline, since the append and recovery benches were directly
measured. S4 and S5 are independent of the performance lanes and
of each other. S6 runs last, extending the harness once the
surfaces it tests have settled.

### Direction calls for programme 2

None open. DC-1 was decided by David on 2026-11-16 and exercised
the same day, as recorded in the programme 1 direction calls, and
no lane in this programme depends on it. The Windows durability
semantics in lane S4 are decided inside the lane and recorded in
ARCHITECTURE.md, per the DC-3 rule.

## Programme 3: the C set (opened 2026-11-17)

A fresh end-to-end audit of the repo as it stood at the close of
programme 2 (main 72f655a1) produced seven findings, C-1 to C-7.
The project review approved the list and the lane order on
2026-11-17, with T6 folded into T4. The findings in brief:

- C-1: recovery is still whole-file. The scan streams since S5,
  but recover() consumes a byte slice, recover_from_files reads
  the whole log, and the CLI snapshot command does the same.
- C-2: the changelog Unreleased section stood empty and the
  version still read 0.1.0 after two programmes of landed work.
- C-3: exploration seeds never rotate. The sweeps run SIM_SEED
  10000 and 10001 on every main push and the mutation harness
  seed is a compile-time constant, so CI re-proves the same
  cases forever.
- C-4: ARCHITECTURE.md section 14 no longer describes the CI
  that exists.
- C-5: the macOS test leg is cancelled runner-side under fleet
  load, repeatedly (five instances on 2026-11-17 alone), and the
  remedy is a manual re-dispatch today.
- C-6: no checkpoint workflow ties snapshots to the WAL, so a
  long-running deployment's log grows without a supported bound.
- C-7: the README says nothing about platform support or
  streaming reads, the two headline programme 2 capabilities.

### Lane T1: streaming recovery (C-1)

recover_from_reader applies frames as the scanner produces
them; recover_from_files and the CLI snapshot command read
through it. Landed at afce63d4 (PR #25).

### Lane T2: release record and 0.2.0 readiness (C-2)

Backfill the changelog for programmes 2 and 3, bump every
manifest and the lock file to 0.2.0, and raise DC-4. Standing
rule from this lane on: every landing lane adds its changelog
entry in the same commit. Landed at f0525b63 (PR #26).

### Lane T3: seed rotation (C-3)

The sweeps and the mutation harness take a seed that rotates on
a stated cadence and is printed in every run; the deep workflow
gains a seed input. Landed at b37c9188 (PR #29). The first
rotated main run's sweeps ran at SIM_SEED 10097 and 20097, and
the deep dispatch derived seed 70002.

### Lane T4: documentation currency, with T6 folded in (C-4, C-7, C-5)

Section 14 rewritten to the real gate map including all four
workflows; the README gains the platform and streaming
statements; the macOS leg's standing remedy is recorded, or a
workflow-level retry replaces it. Landed at 5b7481ca (PR #30),
the remedy recorded rather than automated.

### Lane T5: checkpoint story (C-6)

Design first: a short decision record on the snapshot and
fresh-log loop, then the minimal library and CLI support the
record argues for. Landed at 8a658624 (PR #31). The record is
ARCHITECTURE.md section 10.6; the support is the CLI checkpoint
subcommand, and the library gained no function, as the record
argues.

Programme 3 is complete: findings C-1 to C-7 are closed, and
DC-4 stands decided and exercised in the direction calls below.

### Direction calls for programme 3

- DC-4, the 0.2.0 publish. DECIDED by David on 2026-11-17, in
  the main chat relay, "release 0.2.0", and exercised the same
  day. All three crates were packaged by the hosted publish
  workflow on main 403cbebd (runs 44192321984, 44192851709,
  44193284451), uploaded in dependency order with zero warnings,
  and confirmed live on the registry API and the sparse index
  with the dependency lines resolved at 0.2.0. One repair rode
  along: the publish workflow's artifact path named the 0.1.0
  file literally and failed the first 0.2.0 packaging run at the
  upload step; PR #27 made the path a version glob. The
  verify-published workflow's pins move to 0.2.0 in the release
  record commit, and tag v0.2.0 marks the record head, as v0.1.0
  did.

## Programme 4: the D set (opened 2026-11-19)

A fresh end-to-end audit at fbee5f82 found the streaming rebuild
complete and the surfaces around it uneven. Findings D-1 to D-5,
lanes U1 to U5 in order, approved by the orchestrator on
2026-11-19. No direction call arose: nothing published, no format
changed, no public API moved.

- D-1: the mutation harness still targeted the slice decoders
  while production read paths are the streaming surfaces (U1).
- D-2: the performance record predated the streaming rebuild
  (U2).
- D-3: the published-crate verification ran only on dispatch
  (U3).
- D-4: CONTRIBUTING.md described the retired landing route (U4).
- D-5: the checkpoint loop had no worked example (U5).

### Lane U1: mutation coverage of the streaming decoders (D-1)

Every seeded mutation also runs through the streaming scanner
at chunk sizes 1, 7, and 64, through scan_reader, and through
streaming recovery, with verdicts and outcomes asserted equal
to the slice forms. Landed at 8109436a (PR #33). The harness
convicted one real divergence on its first run: for a header
corrupt in both its payload length and its reserved field, the
slice form names the length and the streaming form names the
reserved field, because the two paths judge the bytes in
different orders by construction. Verdict, variant, and
convicted offset agree in every case, and section 9.5 promises
verdicts rather than field order, so the pair runner compares
error identity (variant plus convicted offset) and the finding
is recorded in the harness and in INV-WAL-7.

### Lane U2: performance record refresh (D-2)

A full criterion pass on the current code, recorded in
docs/PERFORMANCE.md with the machine class named. Landed at
d09ad7a1 (PR #34), figures from bench dispatch 44601074213 on
fbee5f82. Append reads about twice its S3 figure and recovery
about 1.7 times; amend and mass cancel read slower than S2. No
performance code changed in the lane.

### Lane U3: weekly verify-published schedule (D-3)

A weekly cron (Mondays 06:17 UTC) joins the dispatch trigger,
so a toolchain or registry change that breaks stranger
consumption surfaces on its own. Landed at b4dcfb8c (PR #35).

### Lane U4: CONTRIBUTING landing route (D-4)

The Commits section states the route that exists and the
changelog-per-lane rule. Landed at 37b332bf (PR #36).

### Lane U5: checkpoint worked example (D-5)

The wal example gains a second act running the checkpoint
composition end to end on a copy of its session log, with the
output pinned for CI. Landed at e53de9ba (PR #37).

Programme 4 is complete: findings D-1 to D-5 are closed.

## Programme 5: the E set (opened 2026-11-22)

A fresh audit at 6e9d1615, the cache pilot's landing, found the
engine and its gates in good order and the surfaces around
them uneven again. Findings E-1 to E-6, lanes V1 to V6. One
direction call, DC-5, is raised below for David; no lane waits
on it.

- E-1: ARCHITECTURE.md section 14 never mentions the cache
  step the pilot added to ten of the fifteen CI jobs, and it
  describes verify-published as dispatch-only when lane U3
  gave it a weekly schedule (V1).
- E-2: the three compiling dispatch workflows (bench,
  mutation-deep, publish) still build from cold, the pilot
  note's flagged rollout follow-on (V2).
- E-3: the selling layer carries no media at all; the README
  has no image, GIF, or video (V3).
- E-4: the INVARIANTS traceability (53 rows plus CHECK-DOC-1)
  has never been re-verified end to end since the streaming
  refactors moved and renamed tests (V4).
- E-5: the cache pilot's median follow-up is owed, three
  warm runs per event type before the fleet-template verdict
  hardens (V5).
- E-6: no crate carries a README, so the crates.io pages
  render no readme for any of the three published crates
  (V6).

### Lane V1: section 14 currency (E-1)

Section 14 describes the cache step and the weekly
verify-published run, and this programme section lands in the
same commit, so the design record lives in the repo.

### Lane V2: cache rollout to the dispatch workflows (E-2)

bench.yml, mutation-deep.yml, and publish.yml gain the cache
step in the pilot's terms, with cold and warm dispatch
measurements recorded.

### Lane V6: crate READMEs (E-6)

Each crate gains a README stating what the crate is, what it
does, and how it is used, and the package lists are
re-verified. The lane runs early so any future release ships
them.

### Lane V4: INVARIANTS traceability audit (E-4)

Every row's enforcement cell is cross-checked against the
tree, that the named tests and benchmarks exist and run, and
repairs land in the same lane.

Outcome (audited 2026-11-24 at 70b0cc01): the matrix is
sound, and no repairs were required. All 54 rows (53
invariants plus CHECK-DOC-1) were read against the tree, and
120 enforcement names were extracted from the cells and
judged one by one. Every named property test, unit test,
integration test, fault oracle, benchmark, and file resolves
to the tree as it stands; all 17 property tests and all 8
benchmark targets in the tree are cited by a row. Five names
needed a verdict by eye and each referent exists: the crossed
book check inside debug_assert_invariants (annotated with its
row id in the source), the level count column the bitmap
checker recomputes from, the frame header length field in the
decoder, the determinism gate's forbidden token list in
ci.yml, and the best_bid_ask benchmark function inside its
bench target. The one identifier with no row, INV-LAT-5, is
the documented removal recorded at the head of the
documentation checklist: it carries no enforcement, so under
this file's own rule it is CHECK-DOC-1, not an invariant.

### Lane V3: selling-layer media (E-3)

A scripted terminal demo of the worked example, with verify,
replay, and checkpoint run against the session files,
recorded as a high-quality GIF and placed in the README.
Demo material only, under the Stageshow boundary.

Outcome: the demo as landed is the wal_recovery example's
own story, recovery and then checkpoint, told in one
terminal session. The verify, replay, and checkpoint beats
of the original sketch are the CLI's surface, and the
example already performs the checkpoint composition itself,
so the demo follows the example and stays inside one real
program's output. Every line shown is that output, pinned
byte for byte in wal_recovery.expected.txt and diffed in CI
on every change. The animation (docs/media/demo.gif, 880 by
452, about thirteen seconds, with demo-poster.png as the
still frame) types the command, plays the two acts, and
holds on the second match line.

### Lane V5: cache medians record (E-5)

The warm PR and main runs that normal traffic accrues are
collected, and the medians are recorded with the
fleet-template verdict stated from them. The lane closes
last, when three warm runs exist per event type.

Outcome: six warm runs per event type had accrued by the
V3 landing (the pilot's warm re-run and PRs 40 to 44; the
six main runs of the same landings). Medians below are per
job, started to completed, with the pre-pilot baseline
beside them (the single PR run 44751716892 and main run
44752806343 from the pilot's design note; wall medians are
over each era's successful runs).

Pull requests, wall median 198s against a 208s baseline
median. Test on macOS 176s against 245s. Bench compile 34s
against 54s. Test on Ubuntu 128s against 131s. Test on
Windows 186s against 124s, the one leg worse at the median,
with values spread 150s to 194s across the six runs.
Examples on macOS 46s against 57s, on Windows 52s against
47s, on Ubuntu 21s against 27s. Clippy 20s against 26s.
Package 20s against 17s and rustdoc 20s against 16s, both
flat.

Main runs, wall median 723s against a 735s baseline
median, inside the baseline range. First seed sweep 720s
against 538s and second seed sweep 532s against 420s.
Test on macOS 185s against 178s, on Ubuntu 133s against
176s, on Windows 198s against 181s. Bench compile 38s
against 45s. Examples on macOS 38s against 49s, on Windows
55s against 104s, on Ubuntu 18s against 26s. Clippy 25s
against 26s, package 17s against 19s, rustdoc 25s against
26s.

The hit evidence is tied to the same era's logs. The
newest PR run's macOS test and bench compile jobs and the
newest main run's first sweep all log a primary-key cache
hit on their family keys. The sweep is the telling case:
it restores its cache and still runs 726s in that run,
because its time is 10,000-case execution, which no cache
can shorten. That is the design note's prediction,
confirmed rather than assumed.

Verdict for the fleet template: keep the step. It earns
its place on the compile-heavy PR legs (the macOS test leg
and the bench compile check are the clear gains), it is
neutral on the small jobs, and it cannot move execution-
bound work, which is what sets the main wall clock. One
confound stands from the pilot's first comparison: the
toolchain action's bundled cache was already active in
the baseline era, so these deltas are the explicit step's
marginal effect on top of it, entangled with runner
variance; the clean claims are the hit lines and the
sweep case above.

### Direction calls for programme 5

- DC-5, publish 0.3.0. The Unreleased changelog holds eight
  entries spanning programmes 3 and 4 and the cache pilot.
  Raised for David; nothing in this programme waits on it,
  and lane V6 runs early so a release, if called, ships the
  crate READMEs.

Programme 5 is complete: V1 landed at 0a3ec1f1 (PR #40),
V2 at d9d1b90d (PR #41), V6 at 70b0cc01 (PR #42), the V4
audit at 1a2cb443 (PR #43), V3 at a881ccbf (PR #44), and
the V5 record in this section. Every E finding is closed.
DC-5 remains open as David's call, and the Unreleased
changelog now holds the programme 3, 4, and 5 entries and
the cache pilot's.

## Programme 6: the F set (opened 2026-11-24)

A fresh audit at f0506095, the programme 5 closure, found
the record and the exercise schedule uneven in three
places. Findings F-1 to F-3, lanes W1 to W3 in order,
then the closure record.

- F-1: ARCHITECTURE.md section 14 describes the cache
  step for CI's ten compiling jobs, but its paragraph on
  the four dispatch workflows never mentions the V2
  rollout that added the same step to three of them.
- F-2: the deep mutation exercise has never run at a
  main head containing the streaming pair tests U1 added.
  The last main-head deep run predates U1 (run
  44196756726, 2026-11-17, at b37c9188); the 2026-11-23
  deep dispatches ran on the V2 branch head.
- F-3: the repo carries no SECURITY.md, and GitHub
  private vulnerability reporting is disabled, so the
  decoder's hardening story has no stated reporting
  route beside it.

Checked and cleared in the same audit: PERFORMANCE.md
currency (no hot-path code has changed since the U2
pass), the INVARIANTS matrix (sound at the V4 audit,
nothing structural since), the verify-published weekly
schedule (fired 2026-11-23, run 45233341399, success),
the TODO and FIXME scan (clean), and the repo metadata
(description and topics set).

### Lane W1: section 14 currency (F-1)

Section 14's dispatch-workflow paragraph names the V2
cache rollout and the verify-published exception. This
section opens in the same commit.

### Lane W2: deep mutation at current main (F-2)

A mutation-deep dispatch at the current main head under
a fresh rotating seed, with the result recorded here. A
repair lane follows only if the exercise convicts
something.

Outcome: dispatch run 45534405839 at 5e04b7e1 completed
success, seed in force 70005. All eight mutation tests
passed at the deep volume of 100,000 cases per surface,
the four streaming pair tests among them. No panic and
no conviction, so no repair lane follows.

### Lane W3: the security policy (F-3)

SECURITY.md states the supported versions and the
reporting route, and private vulnerability reporting is
enabled on the repo so the route exists.

Outcome: private vulnerability reporting was enabled on
the repo first (the API confirms it enabled), and
SECURITY.md then names that route. The policy states
that fixes apply to the newest release and to main, and
it scopes the decoder surface honestly: a panic or an
accepted malformed record in either decoder counts as a
security issue, and a pure performance problem does not,
unless untrusted input can use it to halt a host.

Programme 6 is complete: W1 landed at 5e04b7e1 (PR #46),
the W2 exercise ran clean at that head (run 45534405839)
and its record landed at 9dca673c (PR #47), and W3 landed
at fa5ffbee (PR #48). Every F finding is closed. DC-5
remains open as David's call.

## Programme 7: the G set (opened 2026-11-24)

A fresh audit at 92e19f9b, the programme 6 closure,
covered the maintenance and community surfaces no
earlier set had examined end to end. Findings G-1 to
G-3, lanes X1 to X3 in order, then the closure record.

- G-1: no dependabot configuration exists. Security
  updates are enabled and both alert surfaces are empty,
  but routine version updates for the cargo dependencies
  and the pinned actions have no automation.
- G-2: no GitHub Release objects exist for v0.1.0 or
  v0.2.0. The tags stand alone, though the CHANGELOG
  holds a full section for each release.
- G-3: no issue or pull request templates exist, though
  CONTRIBUTING.md requires a review-readiness block in
  every PR body and the engine's determinism makes a bug
  exactly reproducible from a seed and a command stream.

Checked and cleared in the same audit: secret scanning
and push protection (both enabled), private
vulnerability reporting (enabled at W3), and both alert
surfaces (empty).

### Lane X1: dependabot configuration (G-1)

.github/dependabot.yml covers the cargo and
github-actions ecosystems, weekly, with minor and patch
updates grouped and major updates left individual for
deliberate review. This section opens in the same
commit.

### Lane X2: releases for the two tags (G-2)

GitHub Releases are created for v0.1.0 and v0.2.0 with
notes drawn from their CHANGELOG sections, and the
outcome is recorded here.

Outcome: both releases were created on 2026-11-24
through the API, each carrying its CHANGELOG section's
opening and highlights with a link back to the full
section. The releases page now shows 0.2.0 and 0.1.0
against their tags. A side effect of lane X1 worth
recording here: within minutes of the dependabot
configuration landing, dependabot opened its first six
pull requests, the grouped cargo minor-and-patch PR and
five individual major bumps, each of which goes through
the same hosted gate as any other change.

### Lane X3: issue and PR templates (G-3)

A pull request template carries the review-readiness
block CONTRIBUTING.md requires, and a bug-report issue
template asks for the seed and the command stream a
reproduction needs.

Outcome: .github/pull_request_template.md carries the
summary and review-readiness block (spec reference,
verified commands and head SHA, known deviations), and
.github/ISSUE_TEMPLATE/bug_report.md asks what happened,
what was expected, and for the seed, command stream or
WAL file, crate and version, and full error output a
deterministic reproduction needs, plus the environment.

Programme 7 is complete: X1 landed at f6e6505f
(PR #50), the X2 releases were created on 2026-11-24
and their record landed at baacc715 (PR #57), and X3
landed at e0e0af81 (PR #58). The dependabot queue the
X1 configuration produced was worked on its own diffs
and CI: PR #51 (clap 4.6.7 to 4.6.9, grouped) landed at
71aa101e, PR #52 (setup-rust-toolchain 1 to 2) at
75340db6, PR #56 (checkout 4 to 7) at f04e24cd, and
PR #55 (upload-artifact 4 to 7) at 6d9df39b. Two PRs
stand open with their reasons stated on them: PR #53
(actions/cache 4.3.0 to 6.1.0) is held until a
deliberate cache re-baseline re-measures under the new
backend, and PR #54 (criterion 0.5.1 to 0.8.2) is held
because its own CI fails on the bench compile, which
makes it a migration lane rather than a bump. Every G
finding is closed. DC-5 remains open as David's call.

## Programme 8: the H set (opened 2026-11-25)

A fresh audit at 9fe071c3 worked the two held
dependabot PRs down to their root causes and re-checked
the surfaces the programme 7 merges could have touched.
Findings H-1 and H-2, lanes Y1 and Y2 in order, then
the closure record.

- H-1: the criterion 0.8.2 bump (PR #54) fails for one
  reason, proven from its bench-compile job log:
  criterion 0.8 deprecates criterion::black_box in
  favour of std::hint::black_box, every bench target
  imports the deprecated path, and the workspace denies
  warnings. Nothing else breaks; the bump's test legs
  pass on the 0.8.2 lock.
- H-2: the actions/cache v6 bump (PR #53) still owes
  its deliberate re-baseline: warm medians measured the
  programme 5 way on the current v4 line, then the same
  measurement on v6, with the verdict recorded.

Checked and cleared in the same audit: ARCHITECTURE
section 14 names no action versions, so the programme 7
merges left it accurate; the toolchain pin stands
current (rustc 1.100.0); both alert surfaces remain
empty; PERFORMANCE.md and INVARIANTS are untouched by
the lock-only and workflow-only merges, correctly.

### Lane Y1: the criterion 0.8 migration (H-1)

The migration is built on PR #54's own head, so its
verified Cargo.lock carries the 0.8.2 bump, and ports
the seven bench targets that use black_box from
criterion::black_box to std::hint::black_box.
bench_amend uses no black_box and is untouched. PR #54
closes as superseded when this lane lands. This
section opens in the same commit.

### Lane Y2: the cache v6 re-baseline (H-2)

Warm medians are measured on the current v4 line and
again on the v6 line the same way, the comparison and
the keep-or-revert verdict are recorded, and PR #53 is
dispositioned on that evidence.

Y1 outcome: the migration landed at 5202b926
(PR #61, on the fresh branch y1-criterion-0-8-fresh;
PR #60, stacked on PR #54's history, computed phantom
conflicts in these record files from its stale merge
base and closed with a pointer once the identical tree
was re-committed onto main). The seven bench targets
that use black_box import it from std::hint, placed
after the criterion import where this repo's rustfmt
ordering puts it; PR #54 is closed as superseded. The
merged Cargo.lock carries criterion 0.8.2 and clap
4.6.9 together, proven by a package-block comparison
of the two locks before landing.

Y2 outcome: the re-baseline ran on real traffic, not
synthetic dispatches. The v4 sample, from the night's
runs before the bump: PR wall median 230s (n=3, spread
176 to 237), main wall median 712s (n=4, spread 638 to
733), bench compile legs 29 to 62s, and macOS test legs
bimodal between about 50s (full restore hits) and
about 220s. PR #53 then landed at 817b61df. The v6
sample: PR walls 316s and 508s (n=2; the 508s run was
the first on the new backend's empty cache), main wall
740s (n=1), bench compile legs 27 to 43s, macOS test
legs 42s, 52s, and 181s. Every v6 figure sits inside
the v4 spread once the cache warmed, and the warm-hit
signatures match v4's. Verdict: keep actions/cache v6,
on a small sample with runner variance stated plainly;
the fleet template's per-family expectations carry
over unchanged.

Programme 8 is complete: Y1 landed at 5202b926
(PR #61) and Y2 at 817b61df (PR #53), with this
closure record as Y3. Every H finding is closed.
DC-5 remains open as David's call.

## Programme 9: the I set (opened 2026-11-25)

A fresh audit at bcc3f1c5 found the surfaces
programmes 3 to 8 closed still closed: ARCHITECTURE
section 14's cache wording names no action version
and stays accurate under v6, both alert surfaces are
empty, the demo still matches the example output it
pins, and the deep mutation exercise stands current
from W2. One item stood out: every figure in
docs/PERFORMANCE.md was measured under criterion
0.5, and programme 8 moved the harness to 0.8, so
the performance record was one harness generation
stale. Lane Z1 refreshes it, then the closure
record.

### Lane Z1: performance pass under criterion 0.8

A full bench dispatch at the current main, with the
new pass recorded in docs/PERFORMANCE.md as a dated
section naming the harness change and claiming no
performance change, since no measured code changed.

Outcome: bench dispatch run 45601655307 at main
bcc3f1c5 completed success, and the pass is recorded
in docs/PERFORMANCE.md (the Programme 9 pass of
2026-11-25). Add 40.58 ns, cancel 24.11 ns,
best_bid_ask 11.73 ns, amend 24.53 ns, mass cancel
73.69 ns per order, sweep 27.33 microseconds, depth
915.02 ns, wal_append 41.34 ns per frame at
1,661.25 MiB/s, recovery 422.01 microseconds at
813.54 MiB/s, snapshot round trip 1.22 ms at
741.78 MiB/s. Movement against the U2 pass runs both
ways, as between every pair of passes on shared
runners; no performance change is claimed.

Programme 9 is complete: Z1 landed at a84c491c
(PR #63), with the criterion 0.8 performance pass
recorded in docs/PERFORMANCE.md from bench dispatch
run 45601655307, and this closure record is Z2.
The I set held one item and it is closed. DC-5
remains open as David's call.

## Programme 10: the J set (opened 2026-11-25)

The fresh audit at 1ebc617a found one material item,
and it is a correction to this record. PR #56
(checkout v7) and PR #55 (upload-artifact v7) landed
in programme 7 at f04e24cd and 6d9df39b with the
correct patches, verified in their merge commits.
Lane Y1 of programme 8 then silently reverted both:
its tree was built on PR #54's branch, cut from main
at 71aa101e before those merges, and the squash at
5202b926 carried the older workflow files back over
the newer ones. The seat's verification compared the
merged tree to the branch tree, which proves a lane
landed what it built, but never diffed the merge
against its parent for files the lane did not intend
to touch. That parent-diff check is now part of this
repo's landing routine for any branch not cut from
current main. The Y2 cache verdict is unaffected:
both samples ran with checkout v4 in force, so the
cache step was the only workflow difference between
them. Everything else in the audit came back clean:
no TODO or FIXME markers in the crate sources, crate
metadata complete on all three packages, and the
surfaces closed in programmes 3 to 9 still closed.

### Lane AA1: restore the reverted action pins

Restore exactly the #55 and #56 changes on current
main: actions/checkout v7 in ci.yml, bench.yml,
mutation-deep.yml, and publish.yml, and
actions/upload-artifact v7 in bench.yml and
publish.yml. Nothing else changes.

AA1 outcome: the pins are restored at 502404d8
(PR #65), verified live on main after the merge:
checkout v7 in ci.yml, bench.yml, mutation-deep.yml,
and publish.yml; upload-artifact v7 in bench.yml and
publish.yml; the cache v6 SHA pin and the toolchain
v2 pin untouched. The merge's parent diff was read
file by file before the landing was called done, the
check whose absence let the revert through in Y1.

Programme 10 is complete: AA1 landed at 502404d8
(PR #65), and this closure record is AA2. The J set
held one item, a correction, and it is closed.
DC-5 remains open as David's call.

## Programme 11: the K set (opened 2026-11-25)

Programme 10's lesson set this audit's first pass:
if one stale-base tree slipped a revert past
tree-identity verification, the same check was owed
to every other merge of the era. The parent diff of
every squash merge from programme 7's X1 through
programme 10's AA2 was read, file list against the
lane's stated intent. Every merge carries exactly
its intended files, with the one exception already
repaired: Y1's seventeen files are its intended
thirteen plus the four workflow files, the clobber
surface and nothing more, so AA1's restore covers
the incident's full extent. The merges of
programmes 1 to 6 were built on branches cut from
the then-current main, and their compare diffs were
verified at landing per their records; the
stale-base condition was unique to Y1's stack on
PR #54's branch.

Standing practice, recorded here so it outlives the
seat: a landing is verified by three checks, not
one. The merged tree must equal the green branch
tree; the merge's parent diff must name only the
files the lane intended to touch; and any content
the landing claims to carry must be read back live
on main after the merge.

### Lane AB1: record the merge-integrity sweep

This section is the lane: the sweep, its outcome,
and the standing practice above. The changelog
entry rides along. AB2 closes the programme.

AB1 outcome: the sweep record and the standing
practice landed at 644f3d55 (PR #67), its merge
verified by the three checks the record itself
names: tree identity, a parent diff of exactly the
two record files, and the landed text read back on
main.

Programme 11 is complete: AB1 landed at 644f3d55
(PR #67), and this closure record is AB2. The K set
held one lane, the sweep record, and it is closed.
DC-5 remains open as David's call.

## Programme 12: the L set (opened 2026-11-25)

The first pass audited documentation links and GitHub repository
settings. Merge settings were tightened to squash-only merges (`PR #69`,
`aa545dc8`) with the unused wiki disabled and `delete_branch_on_merge`
left off. Closure recorded in `ee9bf24f` (`PR #70`).

## Programme 13: the M set (opened 2026-11-25)

Dispatch run `45650240040` at `ee9bf24f` exercised all eight mutation
tests at `100,000` cases under seed `70006` (`PR #71`, `1381b5c6`), and
`80a80e47` (`PR #72`) closed the programme while noting that `DC-5`
(`0.3.0` publication) resolves the missing per-crate READMEs on
crates.io.

## Programme 14: production launch perfection and 0.3.0 preparation (2026-11-25)

Closes `DC-5` preparation and hardens every crate, CLI command,
benchmark, and workflow for the `0.3.0` production release. Unconditional
header and structural snapshot validation now runs in both debug and
release builds alongside CRC-recomputing structural mutation suites,
`SIM_SEED` drives per-stream ChaCha property runners across all eighteen
property suites, `scan_reader_with` streams `verify` and buffered
`replay` in bounded memory, `checkpoint` and `snapshot` accept
`--snapshot` bases across multi-cycle checkpoints, `Bitmap` neighbour
queries run in `O(bitmap depth)`, zero-allocation `Book` query helpers
and `OrdersAt` L3 iterators join `chronicle-core`, Criterion teardown
windows and `save_snapshot_with_buffer` are aligned, doctested crate
READMEs and `.gitignore` are in place, and `.github/workflows/release.yml`
builds precompiled five-target `chronicle-cli` archives with `SHA256SUMS`.

## Programme 15: the N set (opened 2026-11-25)

This seat's dependency health pass, renumbered on
arrival: the launch programme landed as programme
14 (PR #73) while the pass was in flight, and this
seat's first record of it (PR #74) was closed
unmerged against the moved main, correctly. The
pass itself was re-verified against the new lock
before recording: 120 packages, only the three
workspace entries changed by the launch bump.

### Lane AF1: record the dependency health pass

The full Cargo.lock read from the remote tree,
every external locked version checked against the
crates.io API for yanked status, and the lock
scanned for duplicate versions of one crate. The
outcome: 117 external versions checked, zero
yanked, zero failed lookups. One duplicate stands:
syn at 2.0.119 and 3.0.10, which is the dependency
graph's own shape (different consumers requiring
different majors of a compile-time library), not a
defect this repo can or should act on; it is
recorded as observed and explained. This section
is the lane; AF2 closes the programme.

AF1 outcome: the dependency health record landed
at fe819dba (PR #75). The pass was re-verified
against the post-launch lock before recording:
120 packages, only the three workspace entries
changed by the 0.3.0 bump, 117 external versions
checked against the registry, none yanked, one
duplicate (syn) recorded as the graph's own shape.

Programme 15 is complete: AF1 landed at fe819dba
(PR #75), and this closure record is AF2. The N
set held one lane and it is closed.

## Programme 16: the O set (opened 2026-11-25)

The post-launch audit. The 0.3.0 launch (PR #73)
changed hot paths and several standing surfaces,
so this programme re-verifies what it touched.
First-pass checks, all against the current tree:
the README demo still matches the wal_recovery
example's pinned output byte for byte after the
launch's example edits; the INVARIANTS spot pass
resolves, the only absent names being the
prohibited constructs the determinism rows forbid;
and no v0.3.0 tag or GitHub Release exists yet,
which belongs to the publication step and is
recorded here as an observation only.

### Lane AG1: record the post-launch performance pass

Bench dispatch run 45707524841 at 43415ab2
completed success. The figures stand in
docs/PERFORMANCE.md as the programme 16 pass,
recorded as measured under the post-launch
harness with the comparability caveat stated
there: the launch reworked several measurement
windows, so no performance verdict is claimed
against the programme 9 pass. The pass also
records the launch's new recovery-from-reader
benchmark beside the slice form. AG2 closes the
programme.

AG1 outcome: the post-launch performance record
landed at 171cf5c2 (PR #77) from bench dispatch
45707524841, figures recorded as measured under
the post-launch harness with the comparability
caveat stated in PERFORMANCE.md.

Programme 16 is complete: AG1 landed at 171cf5c2
(PR #77), and this closure record is AG2. The O
set's checks stand as recorded at the programme's
head: the demo verified byte-accurate against the
example, the INVARIANTS spot pass consistent, and
the v0.3.0 tag and release absence noted for the
launch ledger, where it belongs to the
publication step.

## Programme 17: the P set (opened 2026-11-25)

The deep mutation exercise against the post-launch
decoders. The launch hardened snapshot decoding
and extended the mutation suites, so the surface
the exercise stresses changed materially after
the programme 13 run; this programme puts the new
decoders under the deep volume.

### Lane AH1: exercise and record the deep mutation pass

Dispatch run 45713933476 at bf85e526 completed
success. Verified from the job log: the seed in
force was 70007, the volume 100,000 cases per
surface, and the mutation suite now runs fifteen
tests, the launch's CRC-recomputing structural
suites among them (the valid-CRC snapshot and WAL
forms beside the single-point, multi-point, and
streaming pair forms). All fifteen passed. No
panic and no conviction, so no repair lane
follows. AH2 closes the programme.

AH1 outcome: the exercise record landed at
f8a734f0 (PR #80). One repair rides with this
closure, stated plainly: PR #79 (the launch
README and media polish) landed at 70e8ab2b while
AH1 was in flight, and AH1's tree, built on the
earlier main, carried the older CHANGELOG region
over PR #79's added entry in the 0.3.0 section
when the squash applied. The parent-diff check
caught it in the same pass (the merge showed
CHANGELOG +4/-4 where the lane intended +4/-0).
Nothing else from PR #79 was touched: its files
stand intact, and the lost four lines are
restored verbatim by this closure in their
original position. The added discipline: when
main has moved since a lane's tree was built, the
parent diff is read against the new parent before
the landing is reported, not after.

Programme 17 is complete: AH1 landed at f8a734f0
(PR #80), and this closure record is AH2. The P
set held one lane and it is closed.

## Programme 18: the Q set (opened 2026-11-26)

The release-state audit: the launch's release
apparatus verified from the outside, read-only,
while the launch drive works it.

### Lane AI1: record the v0.3.0 release state

Verified firsthand on 2026-11-26: the GitHub
Release v0.3.0 is published (not a draft, not a
prerelease) and carries five binary tarballs
(macOS and Linux on arm64 and x86_64, Windows on
x86_64) plus SHA256SUMS. The annotated tag v0.3.0
points at 0b8c1cca. The release workflow's run at
that head completed success, after an earlier
failure at 2b31951c that PR #83 addressed. Two
registry gaps stand as observations for the
launch ledger, not actioned here:
crates.io still lists only 0.1.0 and 0.2.0 for
the three crates, and PyPI carries no package
under the chronicle-lob names yet, though PR #82
landed the Python SDK and the OIDC release
automation. AI2 closes the programme.

AI1 outcome: the release-state record landed at
6c4b5a2a (PR #84), its parent exactly the base it
was built on and its diff additions only. The
verified state stands as recorded there: GitHub
Release v0.3.0 published with five binary
tarballs and SHA256SUMS, tag at 0b8c1cca, release
run green at that head, and the crates.io and
PyPI publications outstanding as launch-ledger
observations.

Programme 18 is complete: AI1 landed at 6c4b5a2a
(PR #84), and this closure record is AI2. The Q
set held one lane and it is closed.

## Programme 19: the R set (opened 2026-11-26)

The shipped-artifact verification: the binary
channel the launch opened gets the stranger
consumption check the crates channel has always
had, and the publication state is re-verified
across every channel.

### Lane AJ1: verify the shipped binary and the publication state

The v0.3.0 x86_64 Linux tarball was downloaded
from the GitHub Release at exactly its listed
size (512,615 bytes) and the shipped chronicle-cli
binary was run in a clean sandbox: bench at
10,000 operations under seed 1 printed the eight
contract lines in order (applied 7216, rejected
2784, trades 3818, live_orders 41, best_bid 302,
best_ask 322) and the matching JSON object, exit
0 in both modes. The publication state is now
complete on every channel, verified firsthand:
crates.io lists 0.3.0 for all three crates,
docs.rs serves both library crates' 0.3.0 pages,
and PyPI carries chronicle-lob at 0.3.0. The
registry observations left outstanding in
programme 18 are discharged by the launch drive
itself. AJ2 moves the verify-published pins to
0.3.0 now that the registry carries it; AJ3
closes the programme.

### Lane AJ2: prove the published 0.3.0 crates

The verify-published pins already read 0.3.0: the
launch drive re-pinned the workflow with the
release, so this lane is the proof rather than
the pin move. Dispatch run 45776133389 at
892a4c0f completed success on both jobs: a fresh
scratch project adds chronicle-core and
chronicle-wal at 0.3.0 from the real registry,
builds, and runs the round trip, and cargo
install of chronicle-lob-cli at 0.3.0 succeeds
with the installed binary's bench running. The
crates channel's stranger-consumption proof
stands at 0.3.0 beside AJ1's binary-channel
proof. AJ3 closes the programme.

AJ2 outcome: the verify-published proof record
landed at 0e3c1904 (PR #87), from dispatch
45776133389 completed success on both jobs.

Programme 19 is complete: AJ1 landed at 892a4c0f
(PR #86), AJ2 at 0e3c1904 (PR #87), and this
closure record is AJ3. The R set's two proofs
stand: the shipped binary runs to contract from
the release tarball, and the published 0.3.0
crates work from a stranger's scratch project and
a clean cargo install. Publication stands
complete on every channel.

## Programme 20: the S set (opened 2026-11-26)

The third channel's stranger proof: the PyPI
package gets the consumption check the crates and
binary channels received in programme 19.

### Lane AK1: consume the PyPI package end to end

chronicle-lob 0.3.0 was installed from PyPI into a
clean virtual environment and exercised as a
stranger would. version() reports 0.3.0 and
find_binary() locates the bundled chronicle-cli.
bench at 10,000 operations under seed 1 returned
applied 7216, rejected 2784, trades 3818,
live_orders 41, best_bid 302, best_ask 322,
identical to the release tarball binary's figures
in AJ1: the channels agree deterministically.
crc32c of the standard check input returns
0xe3069283. A WalBuilder log of three commands
(216 bytes) replays to the exact event stream
(accepted, accepted, trade at 99 for 4, filled),
verifies clean at 3 frames, snapshots at sequence
3 with 2 live orders, verifies again against the
snapshot, and checkpoints with the log archived
under the documented name. Two contract notes,
both surfaced as clear SDK errors rather than
failures: replay and its siblings require exactly
one of a snapshot path or a book configuration,
and grid_len must be a multiple of 64. AK2 closes
the programme.

AK1 outcome: the PyPI proof record landed at
fcf8d8b9 (PR #89). The package installed clean
from the real index, its bench agreed with the
release binary figure for figure, and the full
builder, replay, verify, snapshot, and checkpoint
round trip ran to contract.

Programme 20 is complete: AK1 landed at fcf8d8b9
(PR #89), and this closure record is AK2. The S
set held one lane and it is closed. All three
publication channels now carry a stranger
consumption proof: the crates in programme 19,
the release binaries in programme 19, and the
PyPI package here.

## Programme 21: the T set (opened 2026-11-26)

The cross-channel format interop proof: the CWAL
format is one format across the Rust and Python
implementations, exchanged through files in both
directions.

### Lane AL1: exchange artifacts between the channels

The Python SDK's WalBuilder wrote the three
command log from programme 20 (216 bytes). The
Rust release binary verified it clean (3 frames,
0 discarded, last sequence 3, verdict ok),
replayed it to event lines identical with the
SDK's own replay report (accepted, accepted,
trade at 99 for 4, filled), and wrote a snapshot
from it at sequence 3 with 2 live orders. The
Python SDK then verified the log against the
binary-written snapshot and reported ok with the
same snapshot fields. Both directions of the
exchange hold. One usage note: the CLI takes its
book configuration as required flags, the same
configuration the SDK takes as an argument, so
interop commands carry the config explicitly on
both sides. AL2 closes the programme.

AL1 outcome: the interop record landed at
b33fb8de (PR #92). The Python-written log
verified, replayed, and snapshotted under the
Rust binary, and the SDK verified against the
binary-written snapshot.

Programme 21 is complete: AL1 landed at b33fb8de
(PR #92), and this closure record is AL2. The T
set held one lane and it is closed.

## Programme 22: the U set (opened 2026-11-26)

The failure-side proofs: corruption handling
agrees across the Rust and Python channels, not
only the happy path.

### Lane AM1: convict the same corruptions in both channels

Three damaged forms of the interop log were put
to both implementations. A flipped payload byte
in the last frame: the binary convicts at offset
144, checksum mismatch, computed 0x8aaadd19
against stored 0x27d78e48, exit 1; the SDK
reports not-ok with exit 1 and the identical
conviction string, and its replay raises that
string as a typed error. A torn tail, the last
10 bytes cut: both channels apply the documented
discard semantics, 2 frames with 62 bytes
discarded, last sequence 2, verdict ok. Trailing
garbage of 8 bytes: both convict at offset 216,
bad magic, expected CWAL, exit 1. The line
between a discardable torn tail and a convicted
corrupt frame sits at the same place in both
implementations. AM2 closes the programme.

AM1 outcome: the failure-side record landed at
1036e3f7 (PR #94). The flipped byte, the torn
tail, and the trailing garbage were convicted or
discarded identically by both channels.

Programme 22 is complete: AM1 landed at 1036e3f7
(PR #94), and this closure record is AM2. The U
set held one lane and it is closed.

## Programme 23: the V set (opened 2026-11-26)

The post-launch traceability re-audit: programme
5's V4 audit ran against the pre-launch tree, and
the launch reworked the core, so the INVARIANTS
matrix is re-verified against the current
sources.

### Lane AN1: re-audit the INVARIANTS traceability

Verdict: the matrix is sound, no repairs
required. The current docs/INVARIANTS.md carries
53 rows; 114 candidate enforcement names were
extracted from the enforcement column and checked
against the sources, and 111 resolve verbatim.
The three that do not are classified, none of
them a missing enforcement: thread_rng is a
prohibited construct whose absence from the
sources is the determinism invariant holding;
crossed_book and level_count are descriptive
prose names for checks that stand in
debug_assert_invariants under the code's own
identifiers, the crossed-book assertion and the
levels.count array the bitmap checker recomputes
from. AN2 closes the programme.

AN1 outcome: the traceability record landed at
041398b8 (PR #96). The matrix is sound: 111 of
114 enforcement names resolve verbatim and the
three exceptions are classified with no
enforcement missing.

Programme 23 is complete: AN1 landed at 041398b8
(PR #96), and this closure record is AN2. The V
set held one lane and it is closed.

## Programme 24: the W set (opened 2026-11-26)

The deep mutation exercise in its rotation: the
post-launch decoders re-exercised at full volume
under the next derived seed.

### Lane AO1: run the deep mutation exercise

Exercise: mutation-deep dispatch run 45933787610
at main 041398b8 completed success. Outcome,
verified from the job log: the seed in force was
70008, CHRONICLE_MUTATION_CASES stood at 100000,
and all fifteen mutation tests passed (the
single-point, multi-point, streaming-pair, and
CRC-recomputing structural forms). No panic, no
conviction. This is the eighth clean deep
exercise and the second against the post-launch
decoders. AO2 closes the programme.

AO1 outcome: the exercise record landed at
0d9a4cd3 (PR #98). Dispatch 45933787610 at seed
70008 passed all fifteen tests at 100,000 cases.

Programme 24 is complete: AO1 landed at 0d9a4cd3
(PR #98), and this closure record is AO2. The W
set held one lane and it is closed.

## Programme 25: the X set (opened 2026-11-27)

The SDK surface-parity audit: the Python SDK's
surface mapped against the CLI's, surface by
surface, from the shipped 0.3.0 artifacts.

### Lane AP1: map the SDK surface against the CLI

Verdict: parity holds, no gaps. The CLI's five
subcommands (replay, verify, snapshot, checkpoint,
bench) map one to one onto the SDK's five
functions. The five book-configuration flags
(max-orders, grid-len, tick-size, grid-start-tick,
default-stp) map one to one onto BookSpec's five
fields, and the base-snapshot input matches the
SDK's snapshot_path parameter on all four file
commands. Every report type carries exactly the
values its CLI output lines carry: BenchReport's
eight fields are the bench lines, VerifyReport
carries the snapshot and wal line values,
SnapshotReport and CheckpointReport theirs,
ReplayReport's events are the event lines in
typed form. The SDK's extras are typed
conveniences only (detail and exit_code on
verify, out_path on snapshot and checkpoint).
Two asymmetries, both by design: the SDK adds
WalBuilder and crc32c, authoring primitives with
no CLI counterpart since the CLI never writes
logs, and the CLI's bench JSON flag has no SDK
counterpart because the SDK returns the report
object itself. AP2 closes the programme.

AP1 outcome: the parity record landed at 3242a990
(PR #100). The SDK and CLI surfaces stand in
parity, no gaps, two by-design asymmetries.

Programme 25 is complete: AP1 landed at 3242a990
(PR #100), and this closure record is AP2. The X
set held one lane and it is closed.

## Programme 26: the Y set (opened 2026-11-27)

The performance refresh in its rotation: a full
criterion pass on the current main, recorded in
PERFORMANCE.md under the standing discipline.

### Lane AQ1: run the performance pass

Bench dispatch run 45963423977 at 8f17d9f4
completed success. Figures, slope point
estimates: add 44.02 ns, cancel 24.08 ns,
best_bid_ask 11.80 ns, amend 25.49 ns, mass
cancel 75.14 ns per order at a batch of 800,
sweep 18.61 us, depth 394.68 ns, wal append
41.98 ns per frame at 1.5972 GiB/s, recovery
402.74 us at 852.47 MiB/s, recovery from reader
435.40 us at 788.52 MiB/s, snapshot round trip
1.87 ms at 481.98 MiB/s. No core code changed
since the programme 16 pass, so no performance
verdict is claimed against it; runner variance
alone moves these numbers. AQ2 closes the
programme.

AQ1 outcome: the performance record landed at
e4ccc745 (PR #102), the full criterion table in
PERFORMANCE.md as the programme 26 section.

Programme 26 is complete: AQ1 landed at e4ccc745
(PR #102), and this closure record is AQ2. The Y
set held one lane and it is closed.

## Programme 27: 0.3.1 library target, Python binary decoders, and PyPI rendering (2026-11-27)

Ships `0.3.1` across GitHub Releases, `crates.io`, `docs.rs`, and `PyPI`:
`chronicle-lob-cli` gains `[lib]` (`crates/chronicle-cli/src/lib.rs`) under
`#![forbid(unsafe_code)]` so `docs.rs/chronicle-lob-cli` builds full API
documentation alongside `chronicle-core` and `chronicle-wal`, `chronicle_lob`
gains pure-Python `CWAL` v1 and `CSNP` v1 binary decoders (`WalFrame`,
`iter_wal_frames`, `read_wal_frames`, `SnapshotHeader`, `read_snapshot_header`)
symmetric with `WalBuilder`, root `README.md` uses canonical `raw.githubusercontent.com`
and `github.com` URLs so PyPI and `crates.io` render every diagram and link
cleanly, workflows pin `actions/checkout@v7.0.1`, and `verify-published.yml`
automates the PyPI stranger-consumption check alongside the `crates.io` jobs.

## Programme 27: the Z set (opened 2026-11-27)

The post-launch links audit: programme 12's
pre-launch pass repeated against the tree the
launch and the 0.3.1 preparation produced.

### Lane AR1: audit every reference in the docs

Verdict: clean. Fifteen markdown files audited at
d61cd88b. Twelve relative references resolve
against the tree, zero broken. External references
are confined to six expected domains, all the
project's own surfaces: github.com (35),
raw.githubusercontent.com (5), img.shields.io (4),
crates.io (3), docs.rs (3), and pypi.org (1). The
shape changed since programme 12, which read 14
files, 41 relative references, and no external
URLs: the 0.3.1 preparation reworked the README
to absolute links into the repo and its raw
content host, which is why the relative count
fell and github.com rose. Nothing points anywhere
unexpected. AR2 closes the programme.

AR1 outcome: the links audit record landed at
6c86fc51 (PR #104). Every reference in the docs
resolves or points at the project's own surfaces.

Programme 27 is complete: AR1 landed at 6c86fc51
(PR #104), and this closure record is AR2. The Z
set held one lane and it is closed.

## Programme 28: the AS set (opened 2026-11-27)

The 0.3.1 release-state audit and stranger-proof
re-verification, on the pattern of programmes 18
to 22 at 0.3.0.

### Lane AS1: record the 0.3.1 release state

State, verified from the outside: PR #91 landed
at d61cd88b on 2026-11-27, carrying the CLI
library target and the SDK's Python CWAL and CSNP
decoders. The annotated tag v0.3.1 points at
d61cd88b itself. Release run 46018313635 at that
commit completed success, and the GitHub Release
v0.3.1 stands published with five binary tarballs
plus SHA256SUMS. crates.io carries 0.3.1 as the
max version for all three crates, and PyPI
carries chronicle-lob at 0.3.1. verify-published
stands re-pinned to 0.3.1 with its Monday 06:17
UTC schedule unchanged. AS2 re-runs the stranger
proofs against the 0.3.1 artifacts.

### Lane AS2: re-run the stranger proofs at 0.3.1

All proofs pass. The 0.3.1 release binary (tarball
514,059 bytes) prints bench figures identical to
0.3.0 at 10,000 ops under seed 1 (applied 7216,
rejected 2784, trades 3818, live orders 41, best
bid 302, best ask 322), verifies the interop log,
and convicts the flipped log with the identical
checksum detail. The PyPI SDK at 0.3.1 matches it
figure for figure, and the crc32c check value
holds. The new Python decoders carry their own
proof: read_wal_frames decodes the interop log's
three frames field for field (participants 7, 8,
9; prices 99, 101, 99), iter_wal_frames yields the
same frames (read returns a tuple, the iterator a
list, contents identical), read_snapshot_header
reads the Rust-written snapshot exactly (version
1, last included seq 3, next seq 4, two live
orders, the embedded book config), and the CWAL
decoder convicts the flipped log itself at offset
144 with the same checksum pair, in its own
wording. AS3 closes the programme.

AS2 outcome: the stranger-proof record landed at
4bc6f924 (PR #108). The 0.3.1 artifacts stand
proven on every channel, decoders included.

Programme 28 is complete: AS1 landed at 64c49d9c
(PR #106), AS2 at 4bc6f924 (PR #108), and this
closure record is AS3. The AS set is closed.

## Programme 29: the AT set (opened 2026-11-27)

The 0.3.2 and 0.3.3 releases recorded, and
verify-published brought current. Both releases
were landed by a parallel release drive, which
stood down on this programme's files throughout
and handed the record and the re-pin over.

### Lane AT1: record both releases, re-pin

State, verified from the outside: v0.3.2 landed
at f180cefc (PR #107, shell completions and the
SHA256SUMS-verifying installer) with its tag at
that commit and its GitHub Release published with
six assets. v0.3.3 landed at 36bb0143 (PR #109,
the mdBook handbook, runnable examples, fuzz
targets, and SLSA provenance) with its tag at
that commit and its Release likewise published;
an install.sh fix followed at f6f9416 (PR #110).
crates.io and PyPI both stand at 0.3.3.
verify-published.yml is re-pinned in this lane
from 0.3.1 to 0.3.3, the current published
version, so the Monday run verifies what users
actually install. AT2 closes the programme.

AT1 outcome: the record and re-pin landed at
a7823237 (PR #112), and the proof dispatch of
verify-published at the 0.3.3 pin (run 46086960272
at a7823237) completed success on both jobs, so
the Monday schedule now verifies the current
release.

Programme 29 is complete: AT1 landed at a7823237
(PR #112), and this closure record is AT2. The AT
set held one lane and it is closed.

## Programme 30: the AU set (opened 2026-11-27)

The post-wave links audit: programme 27's pass
repeated against the tree the 0.3.2 and 0.3.3
waves produced, handbook included.

### Lane AU1: audit every reference again

Verdict: clean, with a method note that stands
for future passes. Twenty-seven markdown files
audited at f2321bfa, 51 relative references.
Thirteen references, all inside book/src, point
at docs pages and media that do not exist in the
source tree; they resolve at build time, because
the docs workflow stages them with
book/sync-docs.sh into the gitignored
book/src/docs before mdbook build, and the book
runs mdbook-linkcheck as an erroring dead-link
gate, green at a7823237. A source-tree resolution
check therefore false-positives on this repo's
book from now on; the staged tree is the correct
resolution base. The remaining 38 references
resolve in the source tree, zero broken. External
references stay confined to the project's own
domains, now including its Pages host. AU2 closes
the programme.

AU1 outcome: the post-wave audit record landed at
bd29e99d (PR #115). The tree the waves produced
stands linked and gated.

Programme 30 is complete: AU1 landed at bd29e99d
(PR #115), and this closure record is AU2. The AU
set held one lane and it is closed.

## Programme 31: the AV set (opened 2026-11-27)

The deep mutation exercise rotation: the seventh
exercise on record, at the tree the release waves
left.

### Lane AV1: run the deep exercise again

Exercise: CLEAN. The mutation-deep dispatch at
2a682c6a (run 46098557781) completed success;
verified from the job log, the seed in force was
70009 and the case volume 100,000, and the suite
passed in full, fifteen tests. No panic, no
convicted input mishandled, no repair required.
Deep exercises on record, all clean: 44174348705,
44196756726 (seed 70002), 45534405839 (seed
70005), 45650240040 (seed 70006), 45713933476
(seed 70007), 45933787610 (seed 70008), and this
run (seed 70009). AV2 closes the programme.

AV1 outcome: the exercise record landed at
34bf45f2 (PR #117), merged onto the docs-visuals
head with the parent diff verified additions
only. The seventh deep exercise stands clean on
record.

Programme 31 is complete: AV1 landed at 34bf45f2
(PR #117), and this closure record is AV2. The AV
set held one lane and it is closed.

## Programme 32: the AW set (opened 2026-11-27)

The PERFORMANCE refresh: the baseline re-measured
at the tree the release waves left.

### Lane AW1: refresh the baseline

Bench dispatch run 46105905131 at 4f677eed
completed success; figures are recorded in
PERFORMANCE.md as the programme 32 section, slope
point estimates from the criterion job log: add
42.15 ns; cancel 20.90 ns; best bid and ask 10.83
ns; amend 24.35 ns; mass cancel 72.22 ns per
order (57.77 us per call, the batch of 800 proven
from the throughput line); sweep 18.12 us; depth
479.33 ns; WAL append 30.77 ns per frame (2.1794
GiB/s); recovery 359.22 us (955.75 MiB/s);
recovery from reader 379.29 us (905.17 MiB/s);
snapshot round trip 2.23 ms (405.13 MiB/s). No
core code changed since the programme 26 pass,
and no performance verdict is claimed across
passes. AW2 closes the programme.

AW1 outcome: the refresh landed at ff165125
(PR #119). The baseline stands current at the
post-wave tree.

Programme 32 is complete: AW1 landed at ff165125
(PR #119), and this closure record is AW2. The AW
set held one lane and it is closed.

## Programme 33: the AX set (opened 2026-11-28)

The INVARIANTS traceability re-audit: programme
23's pass repeated against the post-wave tree.

### Lane AX1: re-audit the traceability matrix

Verdict: the matrix is sound, no repairs
required. Fifty-three rows stand in
docs/INVARIANTS.md at 3345be6b, the same count as
programme 23. The candidate enforcement names
extracted from the matrix's backticked references
resolve verbatim in the sources, with one class
of exception: the absent identifiers are the
prohibited constructs the determinism rows ban
(HashMap, HashSet, DefaultHasher, RandomState,
SystemTime, Instant, thread_rng), whose absence
from the corpus is the invariant holding, plus
two path fragments from a backticked file path.
The two descriptive names programme 23 classified
stand as classified: crossed_book names the check
inside debug_assert_invariants, which resolves,
and level_count the counter read in assert_levels.
AX2 closes the programme.

AX1 outcome: the re-audit record landed at
414efc11 (PR #121). The matrix stands sound at
the post-wave tree.

Programme 33 is complete: AX1 landed at 414efc11
(PR #121), and this closure record is AX2. The AX
set held one lane and it is closed.

## Programme 34: the AY set (opened 2026-11-28)

The stranger proof at the current release: the
0.3.3 artifacts exercised end to end, completions
included.

### Lane AY1: prove 0.3.3 as a stranger finds it

All proofs pass. The x86_64 Linux tarball
downloaded at exactly its listed size (519,151
bytes); the binary reports chronicle-cli 0.3.3,
its bench at 10,000 ops under seed 1 matches the
pinned contract figure for figure in text and
JSON, it verifies the interop log ok, and it
convicts the flipped log at offset 144 with the
identical checksum detail, exit 1. The PyPI SDK
in a clean venv reports 0.3.3, its bench matches,
the crc32c check value holds, its decoder reads
the interop frames field for field, and its
verify convicts the flipped log with the same
detail. The surface the 0.3.2 wave added proves
out on both channels: the CLI carries a sixth
subcommand, completions, and the SDK's
completions function returns the generated
scripts for bash, zsh, fish, and powershell, the
bash script matching the binary's own output at
2,137 bytes. One observation: programme 25's
five-subcommand parity statement describes
0.3.0; at 0.3.3 the completions pair matches
one-to-one itself. AY2 closes the programme.

AY1 outcome: the stranger-proof record landed at
da944474 (PR #123). The 0.3.3 release stands
proven on every channel, completions included.

Programme 34 is complete: AY1 landed at da944474
(PR #123), and this closure record is AY2. The AY
set held one lane and it is closed.

## Programme 35: the AZ set (opened 2026-11-28)

The surface-parity re-audit: programme 25's pass
repeated at 0.3.3, against the grown surface.

### Lane AZ1: audit the parity again

Verdict: parity holds at 0.3.3, no gaps. The
CLI's six subcommands (replay, verify, snapshot,
checkpoint, bench, completions) map one-to-one
onto the SDK's six functions of the same names;
the completions pair is the one growth since the
0.3.0 audit and it matches itself. The five book
configuration flags on the four file subcommands
map one-to-one onto BookSpec's five fields,
unchanged; the wal, base snapshot, and out
inputs match their SDK parameters on every file
command, and bench's ops and seed match its
parameters. The by-design asymmetries stand as
programme 25 recorded them, extended by the
0.3.1 decoders: the SDK alone writes logs and
decodes them (WalBuilder, crc32c, the frame and
snapshot header readers), and the CLI's bench
--json flag alone has no SDK counterpart because
the SDK returns the object. AZ2 closes the
programme.

AZ1 outcome: the parity record landed at de5b6dea
(PR #125). Parity holds at 0.3.3 with no gaps.

Programme 35 is complete: AZ1 landed at de5b6dea
(PR #125), and this closure record is AZ2. The AZ
set held one lane and it is closed.

## Programme 36: the BA set (opened 2026-11-28)

The whole-surface audit of the showcase surfaces
against the governing specifications, taken up
on the handover of the paused side's work.

### Lane BA1: audit the new surfaces

Verdict: the surfaces are faithful, no repairs
required. Every invariant ID cited in README.md
and the book (26 distinct across the surfaces)
resolves in docs/INVARIANTS.md; every CLI flag
and subcommand named is real at 0.3.3. The WAL
diagram's byte offsets are exact against the
frame source: magic at 0..4, version 1 at 4..6,
header length 32 at 6..8, sequence at 8..16,
payload length at 16..20, kind at 20 with values
1..4, reserved at 21..28, CRC32C at 28..32, and
the payload sizes it lists (Add 40, Amend 32,
Cancel 16) match the source constants, the
fourth kind sharing Cancel's 16 bytes. The
lookup claims (SplitMix64 finalizer, linear
probing, Knuth Algorithm R deletion, zero
tombstones), the bitmap instance shape, the 8
KiB scanner chunks, the CRC domain strings, and
the snapshot seam all match the code and
docs/ARCHITECTURE.md; the light and dark diagram
variants carry identical text. Two notes: no
docs/CLAIMS.md exists on main, so the audit ran
against ARCHITECTURE.md and INVARIANTS.md as the
governing specifications present; and the
diagram lists three payload sizes where the
fourth kind shares the third's. BA2 closes the
programme.

BA1 outcome: the audit record landed at ee475a26
(PR #127). The showcase surfaces are faithful
and charge 1 of the handover stands discharged.

Programme 36 is complete: BA1 landed at ee475a26
(PR #127), and this closure record is BA2. The
BA set held one lane and it is closed.

## Programme 37: the BB set (opened 2026-11-28)

The hardening parity assessment against verirun,
handover charge 2: adopt what fits, record what
is declined and why.

### Lane BB1: assess the parity

Three gaps found, all adopted, none declined.
Action pinning: chronicle-lob is mixed, with the
cache, Pages, mdBook, and install actions SHA
pinned but checkout, the Rust toolchain action,
the artifact actions in most files, and the
publish actions riding version tags; verirun
pins every action by SHA. Verify-published:
verirun takes the release version as a dispatch
input whose default the scheduled run falls
back to, where chronicle-lob hard-codes seven
version literals a release bump must rewrite,
and verirun adds jobs that run the installer
scripts themselves as stranger proofs.
Windows: verirun ships a SHA256SUMS verifying
install.ps1 beside its install.sh; chronicle-lob
ships a Windows release tarball with no
PowerShell installer. Adoption lanes: BB2 the
SHA pin sweep, BB3 the verify-published input
and installer jobs, BB4 the install.ps1 port.
BB5 closes the programme. The same pass
diagnosed the intermittent docs failures: the
mdBook job passes every time and the Pages
deploy step intermittently fails to fetch the
uploaded artifact metadata, a platform side
race, not a content defect.

### Lane BB2: the SHA pin sweep

Landed with this record: every version-tag
action reference across the nine workflows now
carries the SHA pin and version comment of the
release it names, matching verirun's landed
state. The shared actions take the same SHAs
verirun pins; the Rust toolchain action's v2
resolves to a188e68d, read from its repository.
No other workflow content changed. BB3 takes
verify-published next.

### Lane BB3: verify-published takes an input

Landed with this record: verify-published now
takes the release version as a workflow_dispatch
input whose default the scheduled run falls back
to, on verirun's pattern, so a release bump
moves one default and its env fallback instead
of seven literals. A fourth job runs install.sh
itself against the published release and runs
the binary it installs. The install.ps1 job
rides BB4 with the script.

### Lane BB4: the install.ps1 port

Landed with this record: install.ps1, a
PowerShell port of install.sh on verirun's
pattern. It downloads the Windows release
archive and SHA256SUMS, verifies the digest
before extraction through the system tar,
version-checks the staged binary before it
replaces any existing install, and fails
closed throughout. Verify-published gains a
Windows job running it against the published
release. The clean-install workflow's Windows
leg is the remaining installer surface, weighed
at this programme's closure.

BB4 outcome: the install.ps1 port landed at
377e0a6b (PR #132), and the proof dispatch that
followed it (run 46187153727) completed success,
so the Windows job exercised install.ps1 against
the published 0.3.3 release on its first run.
The clean-install Windows leg is declined:
verirun's own clean-install gate is Unix-only,
so parity does not call for it, and the
verify-published Windows job already proves the
script against every published release.

Programme 37 is complete: BB1 landed at 0de3df45
(PR #129), BB2 at 55c6d1e5 (PR #130), BB3 at
b59913b6 (PR #131), BB4 at 377e0a6b (PR #132),
and this closure record is BB5. The BB set is
closed: three gaps adopted, one leg weighed and
declined on the evidence.

## Programme 38: the BC set (opened 2026-11-28)

The register scrub, handover charge 3: the
public-facing maintainer registers checked for
internal seat phrasing.

### Lane BC1: audit the registers, scrub

The scan covers docs/ROADMAP.md and
CHANGELOG.md, the two registers this repo
carries (no register or build-round files exist
under docs/). Three instances named internal
coordination and are rephrased in this lane
with their facts unchanged: two uses of "this
seat" and one naming of the parallel agent
system that landed the 0.3.2 and 0.3.3
releases, now written as a parallel release
drive. The rest of the scan stands as the
registers' own vocabulary and stays:
programme and lane name the work units the
history is organised by, direction call and
its DC numbers cite the decision record, and
the David attributions are decision credits
and sign-offs. The announcement surfaces
themselves (README.md and the book) carry none
of this phrasing, as programme 36 verified.
BC2 closes the programme.

BC1 outcome: the scrub landed at c88afb42
(PR #134). The registers carry no internal
coordination phrasing, and charge 3 of the
handover stands discharged.

Programme 38 is complete: BC1 landed at c88afb42
(PR #134), and this closure record is BC2. The
BC set held one lane and it is closed.

## Programme 39: the BD set (opened 2026-11-28)

The v0.3.4 patch release preparation, handover
charge 4, staged for Main to land and verify.

### Lane BD1: prepare v0.3.4

Staged with this record: every 0.3.3 version
literal moves to 0.3.4 across the three crate
manifests and their dependency pins, both
lockfiles, pyproject.toml, CITATION.cff, the
SDK version and its test, and the two
verify-published defaults BB3 left in step.
The CHANGELOG cuts its [0.3.4] section: the
reworked README and book diagrams ride the
published packages for the first time,
install.ps1 joins the release surface, the
actions stand SHA pinned, and verify-published
takes its version as an input. No API,
wire-format, or behaviour changes. Main lands
this preparation and the release follows from
its side; BD2 runs the final stranger proof
against the published artifacts and closes
the programme.

### Lane BD2: stranger proof at 0.3.4, close

BD1 outcome: the preparation landed at 16541f45
(PR #136), tag v0.3.4 stands on that head, and
the release, publish, and pypi workflows all
completed success on the tag. Proof, run from
this seat against the published artifacts: the
x86_64 Linux tarball downloaded at exactly its
listed 519,121 bytes, and its binary reports
chronicle-cli 0.3.4, benches the pinned contract
at 10,000 ops under seed 1 in text and JSON,
verifies the interop log ok, and convicts the
flipped log at offset 144 with the standing
checksum detail, exit 1. The PyPI SDK at 0.3.4
in a fresh venv reports version 0.3.4, benches
identically, holds the crc32c check value,
decodes the log field perfect, and convicts
identically; its published long description
carries the reworked README with the diagram
references. crates.io lists 0.3.4 as the max
version for all three crates and docs.rs
answers 200 for each at 0.3.4. The
verify-published dispatch at the new defaults
(run 46191570531) completed success on all
five jobs.

Programme 39 is complete: BD1 landed at 16541f45
(PR #136), and this proof and closure record is
BD2. The BD set is closed, and with it the four
handover charges stand discharged in order:
the surface audit (programme 36), the hardening
parity adoption (programme 37), the register
scrub (programme 38), and the v0.3.4 release
(this programme).

## Programme 40: the BE set (opened 2026-11-28)

The post-handover rotation re-run opens, in the
standing order of programmes 30 to 35.

### Lane BE1: links audit

Verdict: clean. The audit ran at 04986979 on
programme 30's staged-tree method: 27 markdown
files and 61 relative references, of which 19
resolve only through the docs workflow's
staging step (book/sync-docs.sh copies the five
published pages and the media assets into
book/src/docs/), and zero are broken. External
references stay confined to the project's own
surfaces: github.com 37, crates.io 7, docs.rs 6,
img.shields.io 5, raw.githubusercontent.com 4,
david-engelmann.github.io 3, pypi.org 3. This
pass's extractor also counts image source
attributes, so its reference total runs wider
than programme 30's; both passes agree on zero
broken. BE2 closes the programme.

BE1 outcome: the audit landed at 113c3c2e
(PR #138), clean at 61 relative references
with zero broken.

Programme 40 is complete: BE1 landed at 113c3c2e
(PR #138), and this closure record is BE2. The
BE set held one lane and it is closed.

## Programme 41: the BF set (opened 2026-11-28)

The deep mutation exercise rotation, second in
the post-handover order.

### Lane BF1: deep mutation exercise

Exercise: CLEAN. Dispatch run 46193039145 at
113c3c2e completed success, verified from the
job log (job 141127963333): the seed in force
was 70010, CHRONICLE_MUTATION_CASES stood at
100000, and the suite reported 15 tests passed.
Deep exercises on record, all clean: 44174348705
(S6), 44196756726 (T3, seed 70002), 45534405839
(W2, seed 70005), 45650240040 (AD1, seed 70006),
45713933476 (AH1, seed 70007), 45933787610
(AO1, seed 70008), 46098557781 (AV1, seed 70009),
and this run (seed 70010). BF2 closes the
programme.

BF1 outcome: the exercise landed at 57e287b5
(PR #140), clean at seed 70010.

Programme 41 is complete: BF1 landed at 57e287b5
(PR #140), and this closure record is BF2. The
BF set held one lane and it is closed.

## Programme 42: the BG set (opened 2026-11-28)

The performance refresh, third in the
post-handover order.

### Lane BG1: PERFORMANCE refresh

Bench dispatch run 46194344887 at 57e287b5
completed success (criterion job 141132073508);
figures are recorded in docs/PERFORMANCE.md as
the programme 42 section. Slope point
estimates: add 36.23 ns, cancel 18.95 ns, best
bid and ask 10.14 ns, amend 22.24 ns, mass
cancel 61.65 ns per order (49.32 us per call,
the batch of 800 proven from the throughput
line), sweep 17.73 us, depth 442.85 ns, WAL
append 28.41 ns per frame (2.3600 GiB/s),
recovery 318.26 us (1.0535 GiB/s), recovery
from reader 337.83 us (1016.3 MiB/s), and the
snapshot round trip 1.95 ms (463.57 MiB/s). No
core code changed since the programme 32 pass,
and no performance verdict is claimed across
passes. BG2 closes the programme.

BG1 outcome: the refresh landed at 76616395
(PR #142), its figures standing in
docs/PERFORMANCE.md as the programme 42
section.

Programme 42 is complete: BG1 landed at 76616395
(PR #142), and this closure record is BG2. The
BG set held one lane and it is closed.

## Programme 43: the BH set (opened 2026-11-28)

The INVARIANTS traceability re-audit, fourth
and last in the post-handover rotation.

### Lane BH1: traceability re-audit

Verdict: the matrix is sound, no repairs
required. The audit ran at 403c0d9f on
programme 33's method: docs/INVARIANTS.md
carries 53 rows; this pass's extraction takes
34 candidate enforcement names, of which 25
resolve verbatim in the sources. The nine
that do not are the same nine programme 33
classified: the seven prohibited constructs
(HashMap, HashSet, DefaultHasher, RandomState,
SystemTime, Instant, thread_rng), whose absence
is the invariant holding, and two path
fragments (crates, src) from a backticked file
path. BH2 closes the programme and the
rotation.

BH1 outcome: the re-audit landed at 96bbc265
(PR #144), the matrix sound.

Programme 43 is complete: BH1 landed at 96bbc265
(PR #144), and this closure record is BH2. The
BH set held one lane and it is closed. With it,
the post-handover rotation stands fully re-run
across programmes 40 to 43 (links, deep
mutation, performance, invariants), all clean,
on the far side of the v0.3.4 release.

## Programme 44: the BI set (opened 2026-11-29)

The SDK surface-parity re-audit at 0.3.4, fifth
in the rotation order, with the dependency
scoping note.

### Lane BI1: parity re-audit at 0.3.4

Verdict: parity holds, no gaps. The audit ran
against the shipped 0.3.4 artifacts on
programme 35's method (per-subcommand help
extraction plus SDK signature introspection):
the six CLI subcommands map one to one onto
the six SDK functions of the same names; the
five book-config flags on the four file
subcommands map one to one onto BookSpec's
five fields, unchanged; the wal, snapshot, and
out inputs match their SDK parameters on every
file command; bench's ops and seed match; the
completions shell matches, a positional on the
CLI and the first parameter in the SDK. The
by-design asymmetries stand as programme 35
recorded them, and the CLI's global seed flag
shows on every subcommand's help while the SDK
exposes seed only where it acts (replay and
bench). Scoping note: a further dependency
health pass was considered for this slot and
rejected on fresh evidence, Cargo.lock still
at exactly 120 packages with the single syn
duplicate (2.0.119 and 3.0.10), unchanged in
shape since programme 15's pass. BI2 closes
the programme.

BI1 outcome: the re-audit landed at fc018b8c
(PR #146), parity confirmed at 0.3.4 with no
gaps, and the dependency pass stands rejected
on the record as scoped.

Programme 44 is complete: BI1 landed at fc018b8c
(PR #146), and this closure record is BI2. The
BI set held one lane and it is closed.

## Programme 45: the BJ set (opened 2026-11-29)

The ARCHITECTURE section 14 currency audit and
repair: the CI gates section predates the
0.3.2 and 0.3.3 waves and programme 37's
hardening, and had gone stale against the
workflow surface it describes.

### Lane BJ1: audit section 14, repair

Findings, each verified against the workflow
files at 676cd1d5, and repaired in this lane:
the CI workflow runs fourteen jobs, not
fifteen, and its enumeration now names the
deny job the 0.3.2 wave added; eight workflows
stand beside CI, not five, the section now
covering docs.yml, pypi.yml, and
clean-install.yml; verify-published takes its
version as an input and proves both installer
scripts across five jobs, as programme 37
left it; release.yml attests build provenance;
and the cache census is corrected to five of
the eight beside-CI workflows carrying the
step. The merge-verdict line and the macOS
operational note stand unchanged. BJ2 closes
the programme.

BJ1 outcome: the repair landed at 222fa4cf
(PR #148), section 14 current with the
workflow surface it describes.

Programme 45 is complete: BJ1 landed at 222fa4cf
(PR #148), and this closure record is BJ2. The
BJ set held one lane and it is closed.

## Programme 46: the BK set (opened 2026-11-29)

The FAQ and COMPARISON faithfulness audit: the
two narrative docs pages the 0.3.3 wave added,
checked claim by claim against the source,
the invariant spec, and the public registry
facts. Programme 36 audited the README, the
book's authored pages, and the diagrams; these
two pages get their own pass here.

### Lane BK1: audit FAQ and COMPARISON

Verdict: both pages are faithful, no repairs
required. Evidence: all thirty-five unique
invariant citations across the two pages
resolve in docs/INVARIANTS.md (twenty-two in
the FAQ, thirteen in COMPARISON, none
unresolved); the FAQ's allocation-proof
references name real targets (the core
alloc_proof test at one million operations and
the wal alloc_proof target with its append and
snapshot proofs); its sequence-gap corruption
claim matches INV-WAL-4's statement and the
WalSequenceGap error; its CHECK-DOC-1
attribution resolves to the invariant row
itself, and neither page carries a measured
latency or throughput figure; the claim that
the chronicle-cli name was already registered
on crates.io checks out against the registry,
the name belonging to an unrelated project.
COMPARISON's external-side statements are
design-space descriptions, and its
intentionally-left-out list matches the
engine's actual command surface. BK2 closes
the programme.

BK1 outcome: the audit landed at f5021ce0
(PR #150), both pages faithful with no
repairs required.

Programme 46 is complete: BK1 landed at f5021ce0
(PR #150), and this closure record is BK2. The
BK set held one lane and it is closed.

## Programme 47: the BL set (opened 2026-11-29)

The book quickstart audit and repair: the one
authored book chapter programme 36 did not
cover, checked against the current API, with
the defects found repaired in the same lane.

### Lane BL1: audit quickstart, repair

Two defects found, both in the section 2 Rust
snippet, both repaired here. The DepthLevel
literal and its later assertion named a qty
field; the struct's field is total_qty
(book.rs). The depth call passed two
arguments; Book::depth takes the side, a level
count, and the output buffer. Everything else
on the page verified as written: the install
routes and bench flags, the four examples
named in section 4 (book_session,
wal_recovery, market_session_and_replay.py,
crash_recovery_drill.sh), and section 3's API
surface (WalCommand::apply, WalWriter with
SyncPolicy::Always, capture_snapshot_state,
save_snapshot_with_buffer, and
recover_from_files with an optional snapshot
path). BL2 closes the programme.

BL1 outcome: the repair landed at 09b39490
(PR #152), the quickstart snippet current
against the API it teaches.

Programme 47 is complete: BL1 landed at 09b39490
(PR #152), and this closure record is BL2. The
BL set held one lane and it is closed.

## Programme 48: the BM set (opened 2026-11-29)

The snippet-level audit of the root README and
the book's CLI-and-Python chapter: programme
47's lesson, that prose audits pass where
snippets drift, applied to the remaining code
blocks a stranger copy-pastes.

### Lane BM1: audit snippets, repair

Two defects found, both in the root README's
Python block, both repaired here. The block
called a WalBuilder add_order method; the
builder's method is add. It passed the book
spec to verify and replay under a spec
keyword; the SDK's keyword is config. Both
checked against the shipped 0.3.4 SDK's own
signatures. Everything else verified as
written: the README's Rust block against the
core API and its shell blocks against the CLI
flag census, and the chapter's Python and
shell blocks in full, including the
WalBuilder start_seq constructor, the add
keyword set, and read_wal_frames over bytes.
BM2 closes the programme.

BM1 outcome: the repair landed at 891fe20d
(PR #154), the README's Python snippet current
against the shipped SDK it teaches.

Programme 48 is complete: BM1 landed at 891fe20d
(PR #154), and this closure record is BM2. The
BM set held one lane and it is closed.

## Programme 49: the BN set (opened 2026-11-30)

The small-docs currency audit: SECURITY.md,
CONTRIBUTING.md, examples/README.md, and
docs/README.md, the four short project
documents no earlier pass had audited as a
set, checked against the repo's current
settings, gates, and CI surface.

### Lane BN1: audit the small docs

Verdict: all four documents are current, no
repairs required. Evidence: SECURITY.md's
reporting route matches the enabled private
vulnerability reporting setting, and its
decoder scope matches INV-WAL-7 and the
mutation harness volumes. CONTRIBUTING.md's
gate list and property volumes match the CI
workflow and the locked decisions, and its
landing description matches the standing
practice section 14 records. The examples
README's claim that CI runs every example
checks out in ci.yml, which runs both
top-level drills beside the two diffed Rust
examples, and its discarded=19 figure matches
the drill script's own assertions. The docs
index's rows name real documents and the CLI
chapter's six subcommands. BN2 closes the
programme.

BN1 outcome: the audit landed at 9ded6591
(PR #156), all four documents current with
no repairs required.

Programme 49 is complete: BN1 landed at 9ded6591
(PR #156), and this closure record is BN2. The
BN set held one lane and it is closed.

## Programme 50: the BO set (opened 2026-11-30)

The per-crate README audit: the three crate
READMEs, whose prose no pass had audited since
before the launch reworked them, checked
against the source and the CLI census.

### Lane BO1: audit the crate READMEs

Verdict: all three READMEs are faithful, no
repairs required. Evidence: every helper the
core README names resolves on Book (get_order,
contains_order, spread, level_at, orders_at,
and free_order_count, the last a const fn in
the book module); the wal README's surface
resolves in full (the WalSink trait,
SyncPolicy::Never beside Always and
OnSnapshot, scan_reader_with and
recover_from_reader, the 8 KiB streaming
claim); the CLI README's six subcommands and
its every-subcommand seed claim match the
programme 44 flag census, and its
name-already-taken note matches the registry
fact programme 46 verified. The dependency
snippets name the published 0.3 line. BO2
closes the programme.

BO1 outcome: the audit landed at a3dd8c49
(PR #158), all three crate READMEs faithful
with no repairs required.

Programme 50 is complete: BO1 landed at a3dd8c49
(PR #158), and this closure record is BO2. The
BO set held one lane and it is closed.

## Programme 51: the BP set (opened 2026-11-30)

The deep mutation rotation at current main,
the standing exercise in the post-launch
rotation.

### Lane BP1: run the deep exercise

Dispatch run 46429345264 at ae738e30
(run_number 11) completed success, verified
from the job log (job 141884625783): seed in
force 70011, CHRONICLE_MUTATION_CASES 100000,
and the suite's closing line reads 15 tests
passed, 0 failed. No panic, no accepted
malformed record, no convicted valid record.
The exercise joins the clean run on record:
44174348705, 44196756726, 45534405839,
45650240040, 45713933476, 45933787610,
46098557781, 46193039145, and now 46429345264.
BP2 closes the programme.

BP1 outcome: the exercise record landed at
19901e82 (PR #160), the rotation clean at
seed 70011. The PR's own CI run carried one
runner-cancelled macOS leg, cured by the
standing re-run remedy on attempt 2.

Programme 51 is complete: BP1 landed at 19901e82
(PR #160), and this closure record is BP2. The
BP set held one lane and it is closed.

## Programme 52: the BQ set (opened 2026-11-30)

The links audit rotation, run on programme
40's staged-tree method over the current
tree, re-verifying the surfaces the snippet
repair programmes edited.

### Lane BQ1: run the links audit

Verdict: clean. Audit at 08d85863: 27
markdown files, 61 relative references, 19
resolving only through the docs workflow's
staging step, zero broken. The reference
totals match programme 40's pass exactly.
External references stay confined to the
project's own surfaces (github.com,
crates.io, docs.rs, img.shields.io,
raw.githubusercontent.com, the project Pages
domain, and pypi.org). BQ2 closes the
programme.

BQ1 outcome: the audit landed at f62bf006
(PR #162), clean at 08d85863 with totals
matching programme 40 exactly.

Programme 52 is complete: BQ1 landed at f62bf006
(PR #162), and this closure record is BQ2. The
BQ set held one lane and it is closed.

## Programme 53: the BR set (opened 2026-11-30)

The post-Grokbot README audit: the first-run
section the Grokbot PR landed, checked at
byte level against the pinned example output
it quotes.

### Lane BR1: audit the first-run section

Verdict: the section is faithful, no repairs
required. Evidence: its captured output block
compares byte-identical to
crates/chronicle-wal/examples/wal_recovery.
expected.txt, all ten lines; its command
names the real example with the workspace's
locked flag; its claim that CI diffs the
output against that file on every pull
request and push matches the examples jobs
in ci.yml. BR2 closes the programme.

BR1 outcome: the audit landed at 68d1f584
(PR #165), the first-run section faithful
with its captured output byte-identical.

Programme 53 is complete: BR1 landed at 68d1f584
(PR #165), and this closure record is BR2. The
BR set held one lane and it is closed.

## Programme 54: the BS set (opened 2026-11-30)

The PERFORMANCE refresh rotation, the
stalest item in the post-launch rotation.

### Lane BS1: refresh the baseline

Bench dispatch run 46565506720 at b916ecea
completed success (criterion job
142363292749). The figures are recorded in
docs/PERFORMANCE.md as the programme 54
section: add 36.05 ns, cancel 18.71 ns,
wal_append 2.4006 GiB/s, recovery 1.0448
GiB/s, snapshot round trip 1.96 ms. No core
code has changed since the programme 42
pass, so the section claims no performance
verdict across passes. BS2 closes the
programme.

BS1 outcome: the refresh landed at d12d8665
(PR #167), the figures standing in
docs/PERFORMANCE.md as the programme 54
section.

Programme 54 is complete: BS1 landed at d12d8665
(PR #167), and this closure record is BS2. The
BS set held one lane and it is closed.

## Programme 55: the BT set (opened 2026-12-01)

The INVARIANTS traceability re-audit
rotation, last run as programme 43.

### Lane BT1: re-audit the matrix

Verdict: the matrix is sound, no repairs
required. The audit ran at 0a96d781 on
programme 43's method: 53 INV rows, all
unique; the candidate names extracted from
the matrix rows were resolved against the
crates' Rust sources, and the names that do
not resolve are the same nine programmes 33
and 43 classified: the seven prohibited
constructs (HashMap, HashSet, DefaultHasher,
RandomState, SystemTime, Instant, thread_rng),
whose absence from the sources is the
determinism invariant holding, plus the two
path fragments (crates, src). BT2 closes
the programme.

BT1 outcome: the re-audit landed at ab725fe3
(PR #169), the matrix sound with the same
nine names classified.

Programme 55 is complete: BT1 landed at ab725fe3
(PR #169), and this closure record is BT2. The
BT set held one lane and it is closed.

## Programme 56: the BU set (opened 2026-12-01)

The SDK surface-parity re-audit rotation,
last run as programme 44 at the shipped
0.3.4.

### Lane BU1: re-audit the parity

Verdict: parity holds, no gaps. The audit
ran against the shipped 0.3.4 SDK on
programme 44's method (static signature
comparison): six subcommands against six
functions; the five book-config flags
against BookSpec's five fields (max_orders,
grid_len, tick_size, grid_start_tick,
default_stp); WalBuilder's seven methods as
recorded, add and not add_order among them;
the pure-Python decoders and crc32c present.
The standing asymmetries stand: the SDK
adds WalBuilder, crc32c, and the decoders,
and the CLI's bench --json flag has no SDK
counterpart. BU2 closes the programme.

BU1 outcome: the re-audit landed at d1005c54
(PR #172), parity holding at the shipped
0.3.4 with no gaps.

Programme 56 is complete: BU1 landed at d1005c54
(PR #172), and this closure record is BU2. The
BU set held one lane and it is closed.

## Programme 57: the BV set (opened 2026-12-01)

The deep mutation rotation, last run as
programme 51.

### Lane BV1: run the deep exercise

Exercise CLEAN. Dispatch run 46650117057
at 58803e4d (run number 12) completed
success, verified from the job log (job
142651733386): the seed in force was 70012,
CHRONICLE_MUTATION_CASES stood at 100000,
and the suite closed at 15 passed and 0
failed. No panic, no accepted malformed
record, no convicted valid record. BV2
closes the programme.

BV1 outcome: the rotation record landed at
54313eb0 (PR #177), the exercise clean at
seed 70012.

Programme 57 is complete: BV1 landed at 54313eb0
(PR #177), and this closure record is BV2. The
BV set held one lane and it is closed.

## Programme 58: the BW set (opened 2026-12-01)

The links audit rotation, last run as
programme 52.

### Lane BW1: re-run the links audit

Verdict: clean. The audit ran at 10d060de
on programme 52's staged-tree method: 27
markdown files, 61 relative references, 19
resolving only through the docs workflow's
staging step, and zero broken, the totals
matching programmes 40 and 52 exactly. The
external references stay confined to the
project's own surfaces; the github.com
count rose with the README's new sections.
BW2 closes the programme.

BW1 outcome: the audit landed at e1a3b498
(PR #180), clean with zero broken references.

Programme 58 is complete: BW1 landed at e1a3b498
(PR #180), and this closure record is BW2. The
BW set held one lane and it is closed.

## Programme 59: the BX set (opened 2026-12-01)

The full README re-audit, covering the
sections the three Grokbot landings added
since programme 48's snippet pass.

### Lane BX1: re-audit the whole README

Verdict: the README is faithful in full, no
repairs required. Evidence: the first-run
section's captured output still compares
byte-identical to wal_recovery.expected.txt;
programme 48's Python block repairs stand
intact (builder.add, the config keyword, no
add_order); the Related projects lines are
plain mechanism lines that match each named
repository's own description (simraft-kv,
telorama, wyrd-ai, read from the registry
side); the Scope table follows the two
documents it cites, ARCHITECTURE section 1
and COMPARISON's non-goals. BX2 closes the
programme.

BX1 outcome: the audit landed at 30419f72
(PR #183), the README faithful in full.

Programme 59 is complete: BX1 landed at 30419f72
(PR #183), and this closure record is BX2. The
BX set held one lane and it is closed.

## Programme 60: the BY set (opened 2026-12-02)

The examples README and per-crate README
re-audit, covering the captured outputs the
Grokbot landing added to the examples page.

### Lane BY1: re-audit the examples and crate READMEs

Verdict: faithful, no repairs required.
Evidence: both captured output blocks the
Grokbot landing added to examples/README.md
compare byte-identical to their pinned
files, book_session.expected.txt (28 lines)
and wal_recovery.expected.txt (10 lines),
checked line by line from this seat. The
drill summary lines stand unchanged since
programme 49's audit and are exercised by
the examples jobs in CI. The per-crate
READMEs stand untouched since programme
50's audit, with no API change since. BY2
closes the programme.

BY1 outcome: the audit landed at cbf65c85
(PR #186), faithful with no repairs.

Programme 60 is complete: BY1 landed at cbf65c85
(PR #186), and this closure record is BY2. The
BY set held one lane and it is closed.

## Programme 61: the BZ set (opened 2026-12-02)

The PERFORMANCE refresh rotation, last run
as programme 54.

### Lane BZ1: refresh PERFORMANCE.md

Bench dispatch run 46849301537 at 4bcc2d8f
completed success. The programme 61 figures
stand in PERFORMANCE.md: add 60.03 ns,
cancel 32.80 ns, best_bid_ask 14.15 ns,
amend 35.27 ns, mass cancel 96.31 ns per
order over the batch of 800, sweep 24.67 us,
depth 549.19 ns, wal_append 57.15 ns per
frame at 1.1732 GiB/s, recovery 547.52 us,
recovery from reader 573.01 us, snapshot
round trip 2.19 ms. No core code has changed
since the programme 42 pass, documentation
comments aside, so no verdict is claimed
across passes. BZ2 closes the programme.

BZ1 outcome: the refresh landed at 9435a570
(PR #188), the programme 61 figures recorded.

Programme 61 is complete: BZ1 landed at 9435a570
(PR #188), and this closure record is BZ2. The
BZ set held one lane and it is closed.

## Programme 62: the CA set (opened 2026-12-02)

The INVARIANTS re-audit rotation, last run
as programme 55.

### Lane CA1: re-audit the INVARIANTS matrix

Verdict: the matrix is sound, no repairs
required. The audit ran at 9435a570 on
programme 55's method: 53 INV rows, all
unique; candidate names extracted from the
matrix rows resolved against the crates'
Rust sources; the unresolved set is exactly
the same nine programmes 33, 43, and 55
classified, the seven prohibited determinism
constructs (HashMap, HashSet, DefaultHasher,
RandomState, SystemTime, Instant,
thread_rng), whose absence from the sources
is the determinism invariant holding, plus
the two path fragments (crates, src). CA2
closes the programme.

CA1 outcome: the audit landed at c087685b
(PR #190, merged by the v0.3.5 release
drive), the matrix sound.

Programme 62 is complete: CA1 landed at c087685b
(PR #190), and this closure record is CA2. The
CA set held one lane and it is closed. The
closure follows the v1.0.0 landing; the
programme record stands as the audit-era
record through this set.

## Programme 63: the CB set (opened 2026-12-19)

The post-1.0 perfection programme, opening
with the v1.0.0 stranger proof.

### Lane CB1: stranger-prove the published v1.0.0

Verdict: the published form is clean, no
disagreements found. Evidence, all firsthand:
crates.io stands at 1.0.0 for all three
crates and docs.rs serves each at 1.0.0;
PyPI stands at 1.0.0 with the native engine
live in the wheel (HAS_NATIVE, PyBook
present, the full SDK surface including
the repair, depth, diff, and inspect
wrappers and the Arrow replay). The
v1.0.0 release tarball's digest matches
SHA256SUMS, and the binary runs its full
documented surface of ten subcommands. The
SDK-written log verifies and replays
identically in the release binary, the
event streams matching exactly, and
crc32c of the standard check string matches
0xe3069283. A genuinely torn final frame
is discarded as documented (discarded=19,
verdict ok), while trailing bytes that are
no frame prefix are convicted as corrupt
and repair declines them on the same terms.
The docs' bid and ask vocabulary matches
the SDK exactly, and verify-published
stands pinned at 1.0.0 in both literals.
One observation, not a disagreement:
chronicle-py ships inside the PyPI wheel
and is not itself on crates.io, and no
repo surface claims otherwise. CB2 closes
the programme.

CB1 outcome: the proof landed at 8fac594d
(PR #206), the published form clean.

Programme 63 is complete: CB1 landed at 8fac594d
(PR #206), and this closure record is CB2. The
CB set held one lane and it is closed.

## Programme 64: the CC set (opened 2026-12-19)

The rotation continues against the current
tree. The links audit is its stalest element,
last run in programme 58 against the
pre-1.0 tree.

### Lane CC1: links audit

Verdict: clean. The audit ran at 7fdc0ed6 on
the staged-tree method, with the staging
rule read from book/sync-docs.sh itself
(the six published pages staged into
book/src/docs): 29 markdown files, 127
references in total, 68 of them relative,
13 resolving only through the staging
step, and zero broken. The tree has grown
since programme 58 (27 files then; the
book now lives at book/ and DESIGN-NOTES
has joined the published pages), so the
counts differ while the zero-broken
verdict is the comparable line. CC2 closes
the programme.

CC1 outcome: the audit landed at 7121d52a
(PR #208), the tree clean.

Programme 64 is complete: CC1 landed at 7121d52a
(PR #208), and this closure record is CC2. The
CC set held one lane and it is closed.

## Programme 65: the CD set (opened 2026-12-19)

The deep mutation rotation, the stalest
element left in the rotation after the
stranger proof and the links audit.

### Lane CD1: deep mutation rotation

Verdict: the exercise is clean. Dispatch
run 50487826784 at 4f2f85cf (run_number 13)
completed success, verified from the job
log (job 155783680348): the seed in force
was 70013, CHRONICLE_MUTATION_CASES stood
at 100000, and the closing line reads
15 passed, 0 failed. The suite still
carries 15 tests, its size unchanged since
the launch era. CD2 closes the programme.

CD1 outcome: the exercise landed at d5a3a269
(PR #210), the rotation clean.

Programme 65 is complete: CD1 landed at d5a3a269
(PR #210), and this closure record is CD2. The
CD set held one lane and it is closed.

## Programme 66: the CE set (opened 2026-12-19)

The PERFORMANCE refresh, the rotation's
next element after the deep rotation.

### Lane CE1: PERFORMANCE refresh

The figures stand in PERFORMANCE.md as the
verification pass of 2026-12-19 (v1.0.0),
from bench dispatch run 50499071157 at
f2342c6d (criterion job 155818182097),
harvested from the job log: add 38.99 ns,
cancel 27.55 ns, best_bid_ask 11.77 ns,
amend 32.18 ns, mass cancel 81.14 ns per
order (batch of 800), sweep 16.85 us,
depth 389.08 ns, wal_append 43.55 ns per
frame (1.5397 GiB/s), recovery 749.43 us
(458.11 MiB/s), recovery from reader
408.17 us (841.14 MiB/s), and the snapshot
round trip 1.87 ms (483.43 MiB/s). The
bench suite now carries 20 benches, the
depth variants, the btreemap comparisons,
and the batched append among them. The
v0.4.0 pass moves to the historical
baselines in the same edit, and no verdict
is claimed across passes. CE2 closes the
programme.

CE1 outcome: the refresh landed at e1f93e85
(PR #212), the pass recorded.

Programme 66 is complete: CE1 landed at e1f93e85
(PR #212), and this closure record is CE2. The
CE set held one lane and it is closed.

## Programme 67: the CF set (opened 2026-12-19)

The INVARIANTS re-audit, against the
current tree for the first time since
the 1.0 surface landed.

### Lane CF1: INVARIANTS re-audit

Verdict: the matrix is sound, no repairs
required. The audit ran at e8e5cbf0 on the
established method: 56 INV rows, all
unique (the matrix has grown from 53 in
the 1.0 era), 92 candidate names extracted
from the rows, and the unresolved set is
eight names, classified as follows. Five
prohibited constructs are absent from the
sources altogether (HashSet, DefaultHasher,
RandomState, SystemTime, thread_rng). Two
constructs resolve only outside the
deterministic core, where the prohibition
does not bind: HashMap appears only in
the btreemap comparison bench, and Instant
only in the CLI library's timing and the
rare_action bench; neither appears in
chronicle-core or chronicle-wal production
sources. The remaining three are path and
word fragments (crates, cargo, rare_action).
The set differs from the nine of the
earlier passes for exactly those reasons,
and the difference is the 1.0 surface
accounted for, not a gap. CF2 closes the
programme.

CF1 outcome: the audit landed at 5e4c80be
(PR #214), the matrix sound.

Programme 67 is complete: CF1 landed at 5e4c80be
(PR #214), and this closure record is CF2. The
CF set held one lane and it is closed.

## Programme 68: the CG set (opened 2026-12-19)

The SDK surface-parity re-audit, against
the shipped 1.0.0 for the first time.

### Lane CG1: SDK surface-parity re-audit

Verdict: parity holds at 1.0.0, and the
command surface is now complete in both
directions. Fresh introspection of the
shipped SDK: every one of the CLI's ten
subcommands has an SDK wrapper with its
full argument surface (bench carries the
latency flag; depth carries at_seq and
levels; repair, diff, and inspect stand
beside the original six). WalBuilder
carries the 1.0 surface (add, amend,
cancel, cancel_by_participant, and the
opening-auction pair enter_opening_auction
and uncross_opening_auction), and BookSpec
stands unchanged at its five fields. The
SDK-only surface remains the builder, the
decoders, scan_wal, crc32c, and the native
PyBook engine with its Arrow step, as
designed. CG2 closes the programme.

CG1 outcome: the audit landed at 85fe1893
(PR #216), parity holding.

Programme 68 is complete: CG1 landed at 85fe1893
(PR #216), and this closure record is CG2. The
CG set held one lane and it is closed.

## Programme 69: the CH set (opened 2026-12-19)

The full README re-audit, against the
1.0 surface for the first time.

### Lane CH1: full README re-audit

Verdict: the README is faithful in full,
no repairs required. Evidence, read
directly from the file at 02cb6959: the
Python block matches the shipped 1.0.0
SDK exactly (WalBuilder.add with the bid
and ask vocabulary, BookSpec by its five
fields, verify by config, the native
engine behind HAS_NATIVE, and the Arrow
replay by its keyword shape); the shell
quickstart respects the either-or rule
throughout (grid flags without a snapshot
on the snapshot command, a snapshot
without grid flags on verify, replay, and
checkpoint) and names the current
subcommands with their json, latency, and
at-seq flags; the first-run prose matches
the wal_recovery example's pinned flow;
and examples/README.md carries both
pinned outputs verbatim, with the
l3_market_replay example added in the
0.4 era standing beside them. An earlier
scan pass in this audit missed the python
fences and reported false gaps; the
direct read is the audit-grade evidence
and it is clean. CH2 closes the programme.

CH1 outcome: the audit landed at c091f885
(PR #218), the README faithful in full.

Programme 69 is complete: CH1 landed at c091f885
(PR #218), and this closure record is CH2. The
CH set held one lane and it is closed.

## Programme 70: the CI set (opened 2026-12-19)

The deep mutation rotation, on the 1.0 tree.

### Lane CI1: deep mutation rotation

Verdict: the exercise is clean. The
mutation-deep workflow was dispatched at
c091f885 and run 50533136702 completed
success; its job log shows the seed in
force as 70014 (run number 14 plus 70000)
at 100,000 cases, and the suite's closing
line reads 15 passed, 0 failed, the
suite's size unchanged. The deep exercises
on record now run from seed 70001 through
70014, all clean. CI2 closes the programme.

CI1 outcome: the exercise landed at d4367d86
(PR #220), clean at seed 70014.

Programme 70 is complete: CI1 landed at d4367d86
(PR #220), and this closure record is CI2. The
CI set held one lane and it is closed.

## Programme 71: the CJ set (opened 2026-12-19)

The PERFORMANCE refresh, the second pass
of the day on the 1.0 tree.

### Lane CJ1: PERFORMANCE refresh

Bench workflow run 50537480236 at d4367d86
completed success (criterion job
155937540530), and its figures are recorded
in docs/PERFORMANCE.md as the verification
pass of 2026-12-19 (v1.0.0, second), with
the morning's pass demoted to the historical
baselines in the same edit. Slope point
estimates: add 44.46 ns, cancel 29.27 ns,
best bid and ask 12.91 ns, amend 43.18 ns,
mass cancel 95.33 ns per order across the
batch of 800, sweep 20.69 us, depth
577.76 ns, wal append 40.33 ns per frame
at 1.6626 GiB/s, recovery 710.61 us at
483.14 MiB/s, recovery from reader
431.04 us at 796.50 MiB/s, and the snapshot
round trip 2.68 ms at 337.58 MiB/s. The
recovery ordering (the reader path faster
than the buffered path) matches the
morning's pass; the standing caveat holds
and no verdict is claimed across passes.
CJ2 closes the programme.

CJ1 outcome: the refresh landed at db5c6f9b
(PR #222), the second pass of the day.

Programme 71 is complete: CJ1 landed at db5c6f9b
(PR #222), and this closure record is CJ2. The
CJ set held one lane and it is closed.

## Programme 72: the CK set (opened 2026-12-19)

The INVARIANTS re-audit, on programme 67's
method against the current tree.

### Lane CK1: INVARIANTS re-audit

Verdict: the matrix is sound, no repairs
required, and unchanged since programme 67.
The audit ran at db5c6f9b: 56 INV rows, all
unique; 92 candidate names extracted from
the rows; the unresolved set is the same
eight names under the same classification.
Five are prohibited constructs absent from
the sources altogether (HashSet,
DefaultHasher, RandomState, SystemTime,
thread_rng); two resolve only outside the
deterministic core, HashMap in the
comparison bench alone and Instant in the
CLI's timing and the rare-action bench;
and three are path and word fragments
(crates, cargo, rare_action). CK2 closes
the programme.

CK1 outcome: the audit landed at 7797839d
(PR #224), the matrix sound.

Programme 72 is complete: CK1 landed at 7797839d
(PR #224), and this closure record is CK2. The
CK set held one lane and it is closed.

## Programme 73: the CL set (opened 2026-12-19)

The links audit, on the staged-tree method.

### Lane CL1: links audit

Verdict: clean. The audit ran at 92c3f67d
on programme 64's method, in memory over
the tree, with the staging rule read from
book/sync-docs.sh itself (six published
pages staged into book/src/docs): 29
markdown files, 145 references in total,
68 of them relative, 13 resolving only
through the staging step, and zero broken.
The relative and staged totals match
programme 64 exactly. External references
stay confined to the project's own
surfaces (github.com 47, crates.io 7,
docs.rs 6, the project's Pages host 5,
shields 5, raw content 4, PyPI 3). CL2
closes the programme.

CL1 outcome: the audit landed at dfa48794
(PR #226), clean.

Programme 73 is complete: CL1 landed at dfa48794
(PR #226), and this closure record is CL2. The
CL set held one lane and it is closed.

## Programme 74: the CM set (opened 2026-12-19)

The deep mutation rotation, the second
exercise of the day on the 1.0 tree.

### Lane CM1: deep mutation rotation

Verdict: the exercise is clean. The
mutation-deep workflow was dispatched at
01713c67 and run 50562271287 completed
success; its job log shows the seed in
force as 70015 (run number 15 plus 70000)
at 100,000 cases, and the suite's closing
line reads 15 passed, 0 failed, the
suite's size unchanged. The deep exercises
on record now run from seed 70001 through
70015, all clean. CM2 closes the programme.

CM1 outcome: the exercise landed at f2d248c8
(PR #228), clean at seed 70015.

Programme 74 is complete: CM1 landed at f2d248c8
(PR #228), and this closure record is CM2. The
CM set held one lane and it is closed.

## Programme 75: the CN set (opened 2026-12-19)

The PERFORMANCE refresh, the third pass
of the day on the 1.0 tree.

### Lane CN1: PERFORMANCE refresh

The bench workflow was dispatched at
01ec0600 and run 50568781149 completed
success; its figures were harvested from
the criterion job log. Headline figures:
add 35.57 ns, cancel 23.13 ns, best
bid/ask 9.75 ns, amend 26.72 ns, mass
cancel 65.21 ns per order across a batch
of 800, sweep 14.92 us, depth 433.43 ns,
wal append 30.33 ns per frame at 2.2110
GiB/s, recovery 520.76 us at 659.28 MiB/s,
recovery from reader 307.76 us, snapshot
round trip 2.02 ms. The full table stands
in docs/PERFORMANCE.md as the verification
pass of 2026-12-19 (v1.0.0, third); the
programme 71 pass moved under historical
baselines in the same edit. No verdict is
claimed across passes: the runner is shared
infrastructure and its figures move between
runs. CN2 closes the programme.

CN1 outcome: the refresh landed at c2a98cc1
(PR #230), from bench run 50568781149.

Programme 75 is complete: CN1 landed at c2a98cc1
(PR #230), and this closure record is CN2. The
CN set held one lane and it is closed.

## Programme 76: the CO set (opened 2026-12-19)

The INVARIANTS re-audit, the third of the
day on the 1.0 tree.

### Lane CO1: INVARIANTS re-audit

Verdict: the matrix is sound, no repairs
required, unchanged since programme 72.
The audit ran at d7878441 on programme
67's method: 56 INV rows, all unique; of
the candidate names the matrix cites, the
unresolved set is ten names, classified
as five prohibited constructs absent from
the sources altogether (DefaultHasher,
HashSet, RandomState, SystemTime,
thread_rng) and five path fragments naming
the determinism gate's scopes and excluded
files (the two src roots, the rare_action
bench path, rare_action, reference_book.rs),
none of them an identifier that should
resolve. HashMap and Instant resolve, as
before, only outside the deterministic
core. CO2 closes the programme.

CO1 outcome: the audit landed at 2dc80865
(PR #232), sound.

Programme 76 is complete: CO1 landed at 2dc80865
(PR #232), and this closure record is CO2. The
CO set held one lane and it is closed.

## Programme 77: the CP set (opened 2026-12-19)

The SDK surface-parity re-audit.

### Lane CP1: SDK surface-parity re-audit

Verdict: parity holds at 1.0.0, unchanged
since programme 68. Fresh introspection of
the installed 1.0.0 SDK at c3fdacf6 shows
every one of the CLI's ten subcommands with
an SDK wrapper carrying its full argument
surface (bench, replay, verify, snapshot,
checkpoint, completions, repair, depth,
diff, inspect, plus scan_wal and
replay_cwal_to_arrow), WalBuilder's nine
methods unchanged (add, amend, cancel,
cancel_by_participant, enter_opening_auction,
uncross_opening_auction, next_seq, to_bytes,
write), BookSpec's five fields unchanged,
PyBook's fourteen methods unchanged, and
HAS_NATIVE true. The SDK-only surface
remains the builder, the decoders, scan_wal,
crc32c, and the native PyBook, as designed.
CP2 closes the programme.

CP1 outcome: the re-audit landed at 4d7a4b4c
(PR #234), parity holding.

Programme 77 is complete: CP1 landed at 4d7a4b4c
(PR #234), and this closure record is CP2. The
CP set held one lane and it is closed.

## Programme 78: the CQ set (opened 2026-12-20)

The full README re-audit.

### Lane CQ1: full README re-audit

Verdict: the README is faithful in full
against the 1.0 surface, no repairs
required, unchanged since programme 69.
The README at 582685c0 is byte-identical
to the copy programme 69 audited line by
line (667 lines), and its key surface
lines verify directly against the current
SDK and CLI: the Python block's
builder.add with side bid and ask,
config on verify, HAS_NATIVE and
replay_cwal_to_arrow by their real shapes;
the shell quickstart naming all ten
subcommands with --json, --latency, and
--at-seq, respecting the either-or rule
throughout. CQ2 closes the programme.

CQ1 outcome: the re-audit landed at 436683fe
(PR #236), faithful in full.

Programme 78 is complete: CQ1 landed at 436683fe
(PR #236), and this closure record is CQ2. The
CQ set held one lane and it is closed.

## Programme 79: the CR set (opened 2026-12-20)

The deep mutation rotation.

### Lane CR1: deep mutation rotation

Verdict: the exercise is clean. The
mutation-deep workflow was dispatched at
455ecda1 and run 50590371703 completed
success; its job log shows the seed in
force as 70016 (run number 16 plus 70000)
at 100,000 cases, and the suite's closing
line reads 15 passed, 0 failed, the
suite's size unchanged. The deep exercises
on record now run from seed 70001 through
70016, all clean. CR2 closes the programme.

CR1 outcome: the exercise landed at 5b546ad4
(PR #238), clean at seed 70016.

Programme 79 is complete: CR1 landed at 5b546ad4
(PR #238), and this closure record is CR2. The
CR set held one lane and it is closed.

## Programme 80: the CS set (opened 2026-12-20)

The PERFORMANCE refresh.

### Lane CS1: PERFORMANCE refresh

The bench workflow was dispatched at
f0f4aef4 and run 50599356412 completed
success; its figures were harvested from
the criterion job log. Headline figures:
add 34.21 ns, cancel 22.88 ns, best
bid/ask 9.85 ns, amend 26.31 ns, mass
cancel 65.35 ns per order across a batch
of 800, sweep 13.84 us, depth 442.25 ns,
wal append 30.09 ns per frame at 2.2284
GiB/s, recovery 540.59 us at 635.09 MiB/s,
recovery from reader 316.18 us, snapshot
round trip 1.94 ms. The full table stands
in docs/PERFORMANCE.md as the verification
pass of 2026-12-20 (v1.0.0, fourth); the
programme 75 pass moved under historical
baselines in the same edit. No verdict is
claimed across passes: the runner is shared
infrastructure and its figures move between
runs. CS2 closes the programme.

CS1 outcome: the refresh landed at 95f4b1bd
(PR #240), the verification pass of 2026-12-20
(v1.0.0, fourth).

Programme 80 is complete: CS1 landed at 95f4b1bd
(PR #240), and this closure record is CS2. The
CS set held one lane and it is closed.

## Programme 81: the CT set (opened 2026-12-20)

The INVARIANTS re-audit.

### Lane CT1: INVARIANTS re-audit

Verdict: the matrix is sound, no repairs
required, unchanged since programme 76.
The audit ran at 70b6024b on programme 67's
method, with one correction of method
recorded here: the identifier set extracted
from docs/INVARIANTS.md carries 57 unique
invariant ids, and the identical extraction
at d7878441 (programme 76's audit base)
returns the same 57 ids, none added and
none removed; the 56 of the earlier
records was a table-row count, and the
id count is 57 in both passes. Every
backticked name in the matrix either
resolves in the sources or falls in the
known classes: the five prohibited
constructs (HashSet, DefaultHasher,
RandomState, SystemTime, thread_rng)
appear only as the determinism gate's
prohibited list and as mentions in docs
and CI configuration, never as constructs
in the deterministic sources; HashMap
resolves only in the bench_vs_btreemap
bench and Instant only in the CLI library
and the rare_action bench, both outside
the deterministic core. CT2 closes the
programme.

CT1 outcome: the re-audit landed at 3cf1472c
(PR #242), the matrix sound.

Programme 81 is complete: CT1 landed at 3cf1472c
(PR #242), and this closure record is CT2. The
CT set held one lane and it is closed.

## Programme 82: the CU set (opened 2026-12-20)

The links audit.

### Lane CU1: links audit

Verdict: clean. The audit ran at 1f6a6770
on the staged-tree method, the staging rule
read from book/sync-docs.sh itself: the
script stages six published pages
(DESIGN-NOTES, ARCHITECTURE, INVARIANTS,
PERFORMANCE, FAQ, COMPARISON) into
book/src/docs/ plus the docs media assets.
Across the tree's 29 markdown files the
audit counted 127 references in total, 68
of them relative, 13 of the relative
references resolving only through that
staging, and zero broken, the relative and
staged totals matching programme 64 exactly
and the total matching it as well. The
external references point at github.com
(40), crates.io (5), docs.rs (5),
contributor-covenant.org (4),
david-engelmann.github.io (3) and pypi.org
(2). CU2 closes the programme.

CU1 outcome: the audit landed at c8b568c0
(PR #244), clean.

Programme 82 is complete: CU1 landed at c8b568c0
(PR #244), and this closure record is CU2. The
CU set held one lane and it is closed.

## Programme 83: the CV set (opened 2026-12-20)

The deep mutation rotation.

### Lane CV1: deep mutation rotation

Verdict: the exercise is clean. The
mutation-deep workflow was dispatched at
74de138d and run 50630318084 completed
success; its job log shows the seed in
force as 70017 (run number 17 plus 70000)
at 100,000 cases, and the suite's closing
line reads 15 passed, 0 failed, the
suite's size unchanged. The deep exercises
on record now run from seed 70001 through
70017, all clean. CV2 closes the programme.

CV1 outcome: the exercise landed at d29102bf
(PR #246), clean at seed 70017.

Programme 83 is complete: CV1 landed at d29102bf
(PR #246), and this closure record is CV2. The
CV set held one lane and it is closed.

## Programme 84: the CW set (opened 2026-12-20)

The PERFORMANCE refresh.

### Lane CW1: PERFORMANCE refresh

The bench workflow was dispatched at
5adc9b7d and run 50642217042 completed
success; its figures were harvested from
the criterion job log. Headline figures:
add 40.23 ns, cancel 28.13 ns, best
bid/ask 11.76 ns, amend 32.49 ns, mass
cancel 81.02 ns per order across a batch
of 800, sweep 16.93 us, depth 388.22 ns,
wal append 43.27 ns per frame at 1.5497
GiB/s, recovery 753.15 us at 455.85 MiB/s,
recovery from reader 397.61 us, snapshot
round trip 1.88 ms. The full table stands
in docs/PERFORMANCE.md as the verification
pass of 2026-12-20 (v1.0.0, fifth); the
programme 80 pass moved under historical
baselines in the same edit. No verdict is
claimed across passes: the runner is shared
infrastructure and its figures move between
runs. CW2 closes the programme.

CW1 outcome: the refresh landed at 9a13d65b
(PR #248), the figures standing as the
verification pass of 2026-12-20 (v1.0.0,
fifth) in docs/PERFORMANCE.md.

Programme 84 is complete: CW1 landed at 9a13d65b
(PR #248), and this closure record is CW2. The
CW set held one lane and it is closed.

## Programme 85: the CX set (opened 2026-12-20)

The INVARIANTS re-audit.

### Lane CX1: INVARIANTS re-audit

Verdict: the matrix is sound, no repairs
required, unchanged since programme 81.
The audit ran at fb9570da on programme 81's
method: the identifier extraction from
docs/INVARIANTS.md carries 57 unique
invariant ids, and 90 candidate names were
extracted from its backticked spans. Every
name either resolves in the sources or
falls in the known classes. Judged against
the deterministic sources, the names that
do not resolve there are the five
prohibited constructs (DefaultHasher,
HashSet, RandomState, SystemTime,
thread_rng), named only in the determinism
gate's own list and in docs and never as
constructs in the sources; HashMap and
Instant, which resolve only outside the
deterministic core (HashMap in
bench_vs_btreemap.rs, Instant in the CLI
library and the rare_action bench); test
and bench names that live outside src; and
path and word fragments. No repairs are
required. CX2 closes the programme.

CX1 outcome: the re-audit landed at 804c39cc
(PR #250), the matrix sound.

Programme 85 is complete: CX1 landed at 804c39cc
(PR #250), and this closure record is CX2. The
CX set held one lane and it is closed.

## Programme 86: the CY set (opened 2026-12-20)

The SDK surface-parity re-audit.

### Lane CY1: SDK surface-parity re-audit

Verdict: parity holds at 1.0.0, unchanged
since programme 77. Fresh introspection of
the installed SDK shows version 1.0.0 with
HAS_NATIVE true; every one of the CLI's ten
subcommands carries an SDK wrapper with its
full argument surface (bench, replay,
verify, snapshot, checkpoint, completions,
repair, depth, diff, inspect), plus
scan_wal and replay_cwal_to_arrow.
WalBuilder's methods are exactly add,
amend, cancel, cancel_by_participant,
enter_opening_auction,
uncross_opening_auction, next_seq,
to_bytes, and write; BookSpec's fields are
unchanged (max_orders, grid_len, tick_size,
grid_start_tick, default_stp); PyBook's
fourteen methods are unchanged, add_order
and step_arrow among them. The SDK-only
surface remains the builder, the decoders,
scan_wal, crc32c, and the native PyBook, as
designed. CY2 closes the programme.

CY1 outcome: the parity re-audit landed at a20088ee
(PR #252), parity holding.

Programme 86 is complete: CY1 landed at a20088ee
(PR #252), and this closure record is CY2. The
CY set held one lane and it is closed.

## Programme 87: the CZ set (opened 2026-12-26)

The full README re-audit.

### Lane CZ1: full README re-audit

Verdict: the README is faithful in full
against the 1.0 surface, no repairs
required, unchanged since programme 78.
The root README at 4a36d9b4 runs 283 lines
and is line-for-line identical to the copy
programme 78 audited; its key surface lines
verify directly in the current file:
builder.add with side bid and ask, config
passed as spec on verify, HAS_NATIVE, and
replay_cwal_to_arrow by their real shapes,
all ten subcommands named with --json,
--latency, and --at-seq, and the either-or
rule respected. A first byte comparison
against this seat's programme 78 bank
false-flagged a difference: that bank
carried the per-crate READMEs appended
after the root README, so the comparison
measured the bank, not the repo; the
line-for-line check is the audit evidence
and it is clean, and the record says so.
CZ2 closes the programme.

CZ1 outcome: the re-audit landed at 16be1925
(PR #254), the README faithful.

Programme 87 is complete: CZ1 landed at 16be1925
(PR #254), and this closure record is CZ2. The
CZ set held one lane and it is closed.

## Programme 88: the DA set (opened 2026-12-26)

The deep mutation rotation.

### Lane DA1: deep mutation rotation

Verdict: the exercise is clean. The
mutation-deep workflow was dispatched at
2f819ae8 and run 52009603413 completed
success; its job log shows the seed in
force as 70018 (run number 18 plus 70000)
at 100,000 cases, and the suite's closing
line reads 15 passed, 0 failed, the
suite's size unchanged. The deep exercises
on record now run from seed 70001 through
70018, all clean. DA2 closes the programme.

DA1 outcome: the rotation landed at 18f5c708
(PR #256), the exercise clean.

Programme 88 is complete: DA1 landed at 18f5c708
(PR #256), and this closure record is DA2. The
DA set held one lane and it is closed.

## Programme 89: the DB set (opened 2026-12-26)

The PERFORMANCE refresh.

### Lane DB1: PERFORMANCE refresh

The bench workflow was dispatched at 2e07681b
and run 52033471828 completed success. The
figures, harvested firsthand from the
criterion job log: add 52.28 ns, cancel
37.38 ns, best bid and ask 14.06 ns, amend
43.01 ns, mass cancel 104.05 ns per order
over a batch of 800, sweep 23.01 us, depth
5.70 ns, WAL append 59.16 ns per frame
(1.1335 GiB/s), recovery 964.21 us (356.07
MiB/s), recovery from a reader 551.79 us
(622.20 MiB/s), and the snapshot round trip
2.27 ms (397.67 MiB/s). The pass is recorded
in docs/PERFORMANCE.md as the verification
pass of 2026-12-26 (v1.0.0, sixth), and the
2026-12-20 pass moves to the historical
baselines in the same edit. This runner
measured slower than the previous pass on
most benchmarks, as shared runners vary; no
verdict is claimed across passes. DB2
closes the programme.

DB1 outcome: the refresh landed at 2d5767d6
(PR #258), the pass recorded.

Programme 89 is complete: DB1 landed at 2d5767d6
(PR #258), and this closure record is DB2. The
DB set held one lane and it is closed.

## Programme 90: the DC set (opened 2026-12-27)

The INVARIANTS re-audit.

### Lane DC1: INVARIANTS re-audit

Verdict: the matrix is sound, no repairs
required, unchanged since programme 85. The
audit ran at 52a95d41 on the programme 81
method. docs/INVARIANTS.md carries 57 unique
invariant identifiers, and the extraction
over the document's code spans yields 90
candidate tokens. No candidate is unresolved
anywhere in the tree. Twenty-one names do
not resolve in the deterministic sources,
and each is accounted for: the five
prohibited constructs (DefaultHasher,
HashSet, RandomState, SystemTime, thread_rng)
are named only in the gate's own token list
and the documentation; HashMap and Instant
resolve only outside the deterministic core;
and the remaining names are test and bench
names living outside src, or path and word
fragments. DC2 closes the programme.

DC1 outcome: the re-audit landed at fc1596e0
(PR #260), the matrix sound.

Programme 90 is complete: DC1 landed at fc1596e0
(PR #260), and this closure record is DC2. The
DC set held one lane and it is closed.

## Programme 91: the DD set (opened 2026-12-27)

The SDK surface-parity re-audit.

### Lane DD1: SDK surface-parity re-audit

Verdict: parity holds at 1.0.0, unchanged
since programme 86. Fresh introspection of
the installed package reports version 1.0.0
with the native engine present. All ten
subcommand wrappers are present (bench,
replay, verify, snapshot, checkpoint,
completions, repair, depth, diff, inspect),
together with scan_wal and
replay_cwal_to_arrow carrying the signature
recorded in programme 86. WalBuilder
carries its nine methods, BookSpec its five
fields, and PyBook its fourteen methods,
each set identical to the programme 86
record. DD2 closes the programme.

DD1 outcome: the re-audit landed at dfd500b0
(PR #262), parity holding.

Programme 91 is complete: DD1 landed at dfd500b0
(PR #262), and this closure record is DD2. The
DD set held one lane and it is closed.

## Programme 92: links audit (the DE set)

Ninety-one programmes in, the audit rotation returns
to the repository's links. Programme 92 re-audits
every relative reference in the markdown sources at
0a9a3761, resolving each against the tree with the
staged-book set derived from book/sync-docs.sh read
in full (it stages exactly six pages into
book/src/docs: DESIGN-NOTES, ARCHITECTURE,
INVARIANTS, PERFORMANCE, FAQ and COMPARISON) and
with dot-dot segments normalized before resolution.

### Lane DE1: links audit verdict

Verdict: the audit is clean, no repairs required,
and the totals match programme 82 exactly. Sixty
eight relative references in total; fifty five
resolve directly against the tree; thirteen resolve
only in the staged book tree (the book sources'
links to the six published pages: six from
SUMMARY.md, five from introduction.md and two from
404.md); zero are broken. A first scan in this lane
flagged the thirteen as broken because its
staged-set derivation read the staging script with a
pattern that missed the published-pages list; the
script was then read in full and the scan re-run
with the correct set, which is the audit evidence
recorded here.

DE1 outcome: the audit landed at 27a47ddc
(PR #264), the audit clean.

Programme 92 is complete: DE1 landed at 27a47ddc
(PR #264), and this closure record is DE2. The
DE set held one lane and it is closed.

## Programme 93: deep mutation rotation (the DF set)

Ninety-two programmes in, the rotation returns to
the deep mutation exercise. Programme 93 dispatches
the deep-volume mutation harness against main at
cb8802e1 and records the verdict from the job log.

### Lane DF1: deep exercise verdict

Verdict: the exercise is clean. The dispatch
(52187059568, run number 19) completed success at
cb8802e1, and the job log (job 161377797261) shows
the seed in force as 70019, the volume at 100,000
cases, and the suite's closing line at 15 passed
and 0 failed. The deep exercises on record now run
from seed 70001 through seed 70019, every one
clean, the suite at fifteen tests throughout.

DF1 outcome: the exercise landed at e0e48109
(PR #266), the exercise clean.

Programme 93 is complete: DF1 landed at e0e48109
(PR #266), and this closure record is DF2. The
DF set held one lane and it is closed.

## Programme 94: PERFORMANCE refresh (the DG set)

Ninety-three programmes in, the rotation returns
to the recorded baseline. Programme 94 dispatches
the criterion bench workflow against main at
ccc3410c and records the pass in
docs/PERFORMANCE.md.

### Lane DG1: PERFORMANCE refresh

Bench run 52220778884 at ccc3410c completed
success, and the figures were read from the
criterion job log (job 161485970115). The pass is
recorded in docs/PERFORMANCE.md as the
verification pass of 2026-12-28 (v1.0.0,
seventh), and the programme 89 pass is demoted
to the historical baselines in the same edit.
The headline figures: add 29.75 ns, cancel
19.82 ns, best bid and ask 8.78 ns, amend
22.91 ns, mass cancel 52.48 ns per order over
the batch of 800, sweep 12.08 us, depth
319.46 ns, WAL append 32.38 ns per frame at
2.0709 GiB/s, recovery 605.21 us at
567.28 MiB/s, recovery from reader 282.96 us
at 1.1849 GiB/s, and the snapshot round trip
1.50 ms at 603.59 MiB/s. This runner measured
faster than the previous pass on most
benchmarks; no verdict is claimed across
passes.

DG1 outcome: the refresh landed at 4caee376
(PR #268), the seventh pass recorded.

Programme 94 is complete: DG1 landed at 4caee376
(PR #268), and this closure record is DG2. The
DG set held one lane and it is closed.

## Programme 95: INVARIANTS re-audit (the DH set)

Ninety-four programmes in, the rotation returns to
the invariant matrix. Programme 95 re-audits
docs/INVARIANTS.md at 338d4dd6 on programme 81's
method: the invariant identifiers are extracted
from the document, and every name the rows cite is
judged for resolution against the deterministic
sources rather than by whole-tree mention.

### Lane DH1: INVARIANTS re-audit verdict

Verdict: the matrix is sound, no repairs required,
unchanged since programme 90. The extraction
carries 57 unique invariant identifiers, matching
programmes 81, 85 and 90 exactly. No cited name is
unresolved anywhere in the tree. The names that do
not resolve inside the deterministic sources
classify as in the earlier audits: the five
prohibited constructs (DefaultHasher, HashSet,
RandomState, SystemTime and thread_rng) are named
only in the determinism gate's own token list and
in prose; HashMap and Instant resolve only outside
the deterministic core; the remaining names are
test and bench names living outside src, the
excluded reference_book.rs itself, and prose or
path fragments. The candidate-token count differs
from programme 90's only by the extractor's
fragment set; the classification is identical in
kind.

DH1 outcome: the re-audit landed at feea018f
(PR #270), the matrix sound.

Programme 95 is complete: DH1 landed at feea018f
(PR #270), and this closure record is DH2. The
DH set held one lane and it is closed.

## Programme 96: SDK surface-parity re-audit (the DI set)

Ninety-five programmes in, the rotation returns to
the Python SDK. Programme 96 re-audits the surface
of the installed chronicle-lob 1.0.0 package by
fresh introspection and compares it against the
programme 91 record.

### Lane DI1: SDK parity verdict

Verdict: parity holds at 1.0.0, unchanged since
programme 91. Fresh introspection of the installed
package reports version 1.0.0 with the native
engine present. All ten subcommand wrappers are
present (bench, replay, verify, snapshot,
checkpoint, completions, repair, depth, diff and
inspect), together with scan_wal and
replay_cwal_to_arrow, whose signature is unchanged
at (path, *, max_orders=None, grid_len=None,
tick_size=None, grid_start_tick=None,
default_stp='cancel-incoming', snapshot_path=None,
depth=10). WalBuilder carries its nine methods,
BookSpec its five fields, and PyBook its fourteen
methods, each set identical to the programme 91
record.
