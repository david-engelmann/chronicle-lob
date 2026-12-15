//! Operator command-line library and entry points for `chronicle-lob-cli`
//! (`docs/ARCHITECTURE.md` section 2.3).
//!
//! CLI usage and subcommands: [`replay`], [`replay_json`], [`verify`],
//! [`repair`], [`snapshot`], [`checkpoint`], [`depth`], [`diff_snapshots`],
//! [`inspect`], [`bench`](fn@bench), and [`write_completions`], summary
//! structures, [`SplitMix64`] workload generator, and [`run_cli`] entry point
//! so embedded callers, tests, and `docs.rs` builds share one verified
//! implementation.
//!
//! Output ordering is fully determined by the input files and `--seed`
//! (or `SIM_SEED`), and `#![forbid(unsafe_code)]` holds across the crate.
//!
//! # Examples
//!
//! ```
//! use std::process::ExitCode;
//! use chronicle_lob_cli::{bench, run_cli};
//!
//! let summary = bench(42, 1_000).expect("bench configuration is valid");
//! assert_eq!(summary.applied + summary.rejected, 1_000);
//!
//! let code = run_cli(["chronicle-cli", "bench", "--ops", "100", "--seed", "42", "--json"]);
//! assert_eq!(code, ExitCode::SUCCESS);
//! ```

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;
use std::time::Instant;

use chronicle_core::{
    Book, BookConfig, CancelReason, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderInfo,
    OrderType, ParticipantId, Side, SnapshotState, StpPolicy,
};
use chronicle_wal::{
    ScannedFrame, WalCommand, WalError, decode_snapshot, load_snapshot, recover_from_reader,
    repair_wal, save_snapshot, scan_reader_with, snapshot_config,
};
use clap::{Arg, ArgMatches, Command};

/// Deterministic `SplitMix64` pseudo-random number generator (`docs/ARCHITECTURE.md` section 11).
///
/// Drives the synthetic [`bench`](fn@bench) command stream from an explicit 64-bit seed
/// without touching ambient randomness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Construct a generator seeded with `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Advance the state by one step and return the next 64-bit word.
    #[must_use]
    pub const fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Summary counters produced by a deterministic [`bench`](fn@bench) run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BenchSummary {
    /// Number of generated commands accepted by the book.
    pub applied: u64,
    /// Number of generated commands rejected by preflight checks.
    pub rejected: u64,
    /// Total [`ExecutionEvent::Trade`] records emitted across accepted commands.
    pub trades: u64,
    /// Resting orders remaining on the book at the end of the run.
    pub live_orders: u32,
    /// Best bid price in quote units at the end of the run, if any.
    pub best_bid: Option<u64>,
    /// Best ask price in quote units at the end of the run, if any.
    pub best_ask: Option<u64>,
}

/// Verification report returned by [`verify`] for a healthy log and optional snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifySummary {
    /// `last_included_seq` from the verified base snapshot, when one was supplied.
    pub snapshot_last_included_seq: Option<u64>,
    /// Live order count in the verified base snapshot, when one was supplied.
    pub snapshot_live_orders: Option<usize>,
    /// Complete valid frames scanned in the write-ahead log.
    pub frames: u64,
    /// Trailing torn bytes discarded at a clean crash boundary.
    pub discarded_trailing_bytes: usize,
    /// Sequence number of the last complete frame, or `0` for an empty log.
    pub last_seq: u64,
}

/// Failure classification returned by [`verify`].
#[derive(Debug)]
pub enum VerifyError {
    /// Unreadable input path or invalid book configuration flags (CLI exit code `2`).
    Usage(String),
    /// Corrupt snapshot, corrupt WAL frame, or sequence gap (CLI exit code `1`).
    Corrupt {
        /// `(last_included_seq, live_orders)` if a base snapshot validated before WAL scanning failed.
        snapshot_ok: Option<(u64, usize)>,
        /// Underlying WAL or snapshot validation error.
        error: WalError,
    },
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(msg) => f.write_str(msg),
            Self::Corrupt { error, .. } => write!(f, "corrupt {error}"),
        }
    }
}

impl std::error::Error for VerifyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Usage(_) => None,
            Self::Corrupt { error, .. } => Some(error),
        }
    }
}

/// Summary returned by [`repair`] after inspecting and truncating a torn WAL tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepairSummary {
    /// Complete valid frames retained in the repaired log.
    pub frames: u64,
    /// Sequence number of the last complete valid frame, or `0` for an empty log.
    pub last_seq: u64,
    /// Byte length of the clean prefix preserved after truncation.
    pub valid_bytes: u64,
    /// Number of torn trailing bytes removed (`0` if the log was already clean).
    pub discarded_trailing_bytes: usize,
    /// Whether the log was modified on disk.
    pub repaired: bool,
}

/// Optional wall-clock latency breakdown emitted when `chronicle-cli bench --latency` is requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BenchLatencyStats {
    /// Mean sustained throughput across the workload in commands per second.
    pub ops_per_sec: u64,
    /// 50th percentile per-command latency in nanoseconds.
    pub p50_ns: u64,
    /// 95th percentile per-command latency in nanoseconds.
    pub p95_ns: u64,
    /// 99th percentile per-command latency in nanoseconds.
    pub p99_ns: u64,
    /// 99.9th percentile per-command latency in nanoseconds.
    pub p99_9_ns: u64,
    /// 99.99th percentile per-command latency in nanoseconds.
    pub p99_99_ns: u64,
}

/// Summary returned by [`depth`] describing L2 top-of-book levels at a sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DepthSummary {
    /// Book sequence reached (`next_seq.saturating_sub(1)`).
    pub seq: u64,
    /// Total resting live orders on the book at `seq`.
    pub live_orders: u32,
    /// Best bid price and total resting quantity at `seq`, if any.
    pub best_bid: Option<(u64, u64)>,
    /// Best ask price and total resting quantity at `seq`, if any.
    pub best_ask: Option<(u64, u64)>,
    /// Aggregated bid levels, best price first.
    pub bids: Vec<DepthLevel>,
    /// Aggregated ask levels, best price first.
    pub asks: Vec<DepthLevel>,
}

/// Pair of differing [`OrderInfo`] states for one live `OrderId` across two snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderDiff {
    /// Identifier of the order present on both sides with differing attributes.
    pub order_id: OrderId,
    /// Order state in the left snapshot.
    pub left: OrderInfo,
    /// Order state in the right snapshot.
    pub right: OrderInfo,
}

/// Structural L3 comparison summary returned by [`diff_snapshots`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffSummary {
    /// `true` iff both snapshots share identical config, sequence, and live orders.
    pub identical: bool,
    /// Whether both snapshots carry equal [`BookConfig`] values.
    pub config_equal: bool,
    /// Covered sequence (`next_seq.saturating_sub(1)`) of the left snapshot.
    pub left_seq: u64,
    /// Covered sequence (`next_seq.saturating_sub(1)`) of the right snapshot.
    pub right_seq: u64,
    /// Number of resting live orders in the left snapshot.
    pub left_live_orders: usize,
    /// Number of resting live orders in the right snapshot.
    pub right_live_orders: usize,
    /// Live orders present only in the left snapshot, sorted by [`OrderId`].
    pub only_in_left: Vec<OrderInfo>,
    /// Live orders present only in the right snapshot, sorted by [`OrderId`].
    pub only_in_right: Vec<OrderInfo>,
    /// Live orders present in both snapshots whose owner, side, price, or qty differ.
    pub changed_orders: Vec<OrderDiff>,
}

/// Summary returned by [`snapshot`] after writing an atomic snapshot file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotSummary {
    /// Highest command sequence covered by the written snapshot.
    pub last_included_seq: u64,
    /// Number of resting live orders persisted in the snapshot.
    pub live_orders: usize,
}

/// Kind-specific metadata reported by [`inspect`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InspectKind {
    /// Decoded metadata for a `CWAL` v1 write-ahead log.
    Wal {
        /// Complete valid frames scanned in the log.
        frames: u64,
        /// Sequence number of the first valid frame, or `None` for an empty log.
        first_seq: Option<u64>,
        /// Sequence number of the last complete frame, or `None` for an empty log.
        last_seq: Option<u64>,
        /// Trailing torn bytes discarded at a clean crash boundary.
        discarded_trailing_bytes: usize,
        /// Count of `Add` command frames.
        add_count: u64,
        /// Count of `Cancel` command frames.
        cancel_count: u64,
        /// Count of `CancelByParticipant` command frames.
        cancel_by_participant_count: u64,
        /// Count of `Amend` command frames.
        amend_count: u64,
    },
    /// Decoded metadata for a `CSNP` v1 snapshot.
    Snapshot {
        /// Format version (`1`).
        version: u16,
        /// Highest sequence covered by the snapshot.
        last_included_seq: u64,
        /// Sequence number the next accepted command will take.
        next_seq: u64,
        /// Resting live order count in the snapshot.
        live_orders: usize,
        /// Embedded [`BookConfig`] validated from the snapshot header.
        config: BookConfig,
    },
}

/// Summary returned by [`inspect`] for a `CWAL` v1 log or `CSNP` v1 snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectSummary {
    /// Inspected file path.
    pub path: PathBuf,
    /// Total file size in bytes on disk.
    pub file_bytes: u64,
    /// Kind-specific decoded fields.
    pub kind: InspectKind,
}

/// Checkpoint summary returned by [`checkpoint`] after verifying the new snapshot and archiving the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckpointSummary {
    /// Highest command sequence covered by the checkpoint snapshot.
    pub last_included_seq: u64,
    /// Number of resting live orders persisted in the checkpoint snapshot.
    pub live_orders: usize,
    /// Destination path where the covered write-ahead log was archived.
    pub archived_log: PathBuf,
}

/// Target shell for deterministic `chronicle-cli` completion script generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shell {
    /// Bourne-again shell (`bash`).
    Bash,
    /// Z shell (`zsh`).
    Zsh,
    /// Friendly interactive shell (`fish`).
    Fish,
    /// `PowerShell` (`powershell` or `pwsh`).
    PowerShell,
}

impl fmt::Display for Shell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bash => f.write_str("bash"),
            Self::Zsh => f.write_str("zsh"),
            Self::Fish => f.write_str("fish"),
            Self::PowerShell => f.write_str("powershell"),
        }
    }
}

/// Error returned when parsing an unsupported shell name into [`Shell`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseShellError(String);

impl fmt::Display for ParseShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "unsupported shell '{}'; expected bash, zsh, fish, or powershell",
            self.0
        )
    }
}

impl std::error::Error for ParseShellError {}

impl FromStr for Shell {
    type Err = ParseShellError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bash" => Ok(Self::Bash),
            "zsh" => Ok(Self::Zsh),
            "fish" => Ok(Self::Fish),
            "powershell" | "pwsh" => Ok(Self::PowerShell),
            _ => Err(ParseShellError(s.to_string())),
        }
    }
}

const BASH_COMPLETIONS: &str = r#"_chronicle_cli() {
    local cur prev subcmd
    COMPREPLY=()
    cur="${COMP_WORDS[COMP_CWORD]}"
    prev="${COMP_WORDS[COMP_CWORD-1]}"

    case "${prev}" in
        --wal|--snapshot|--out)
            COMPREPLY=( $(compgen -f -- "${cur}") )
            return 0
            ;;
        --default-stp)
            COMPREPLY=( $(compgen -W "cancel-incoming cancel-resting cancel-both" -- "${cur}") )
            return 0
            ;;
        --seed|--ops|--at-seq|--levels|--max-orders|--grid-len|--tick-size|--grid-start-tick)
            return 0
            ;;
    esac

    subcmd=""
    local i=1
    while [[ ${i} -lt ${COMP_CWORD} ]]; do
        case "${COMP_WORDS[i]}" in
            replay|verify|repair|snapshot|checkpoint|depth|diff|inspect|bench|completions)
                subcmd="${COMP_WORDS[i]}"
                break
                ;;
            --seed)
                i=$((i + 2))
                continue
                ;;
        esac
        i=$((i + 1))
    done

    if [[ -z "${subcmd}" ]]; then
        if [[ "${cur}" == -* ]]; then
            COMPREPLY=( $(compgen -W "--seed --help -h --version -V" -- "${cur}") )
        else
            COMPREPLY=( $(compgen -W "replay verify repair snapshot checkpoint depth diff inspect bench completions" -- "${cur}") )
        fi
        return 0
    fi

    case "${subcmd}" in
        replay|verify)
            COMPREPLY=( $(compgen -W "--wal --snapshot --max-orders --grid-len --tick-size --grid-start-tick --default-stp --json --seed --help -h" -- "${cur}") )
            ;;
        repair)
            COMPREPLY=( $(compgen -W "--wal --json --seed --help -h" -- "${cur}") )
            ;;
        snapshot|checkpoint)
            COMPREPLY=( $(compgen -W "--wal --snapshot --out --max-orders --grid-len --tick-size --grid-start-tick --default-stp --json --seed --help -h" -- "${cur}") )
            ;;
        depth)
            COMPREPLY=( $(compgen -W "--wal --snapshot --at-seq --levels --max-orders --grid-len --tick-size --grid-start-tick --default-stp --json --seed --help -h" -- "${cur}") )
            ;;
        diff)
            COMPREPLY=( $(compgen -f -W "--json --seed --help -h" -- "${cur}") )
            ;;
        inspect)
            COMPREPLY=( $(compgen -f -W "--json --seed --help -h" -- "${cur}") )
            ;;
        bench)
            COMPREPLY=( $(compgen -W "--ops --json --latency --seed --help -h" -- "${cur}") )
            ;;
        completions)
            if [[ "${cur}" == -* ]]; then
                COMPREPLY=( $(compgen -W "--seed --help -h" -- "${cur}") )
            else
                COMPREPLY=( $(compgen -W "bash zsh fish powershell pwsh" -- "${cur}") )
            fi
            ;;
    esac
    return 0
}

complete -F _chronicle_cli chronicle-cli
"#;

const ZSH_COMPLETIONS: &str = r#"#compdef chronicle-cli

_chronicle_cli() {
    local line state

    _arguments -C \
        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
        '(-h --help)'{-h,--help}'[Print help]' \
        '(-V --version)'{-V,--version}'[Print version]' \
        '1:subcommand:((replay\:"Apply a write-ahead log and print the event stream" verify\:"Report the sequence and checksum health of a log and snapshot pair" repair\:"Truncate any clean trailing torn crash bytes from a write-ahead log" snapshot\:"Write a snapshot from a write-ahead log and optional base snapshot" checkpoint\:"Write a verified snapshot and archive the log it covers" depth\:"Print L2 bid and ask depth from a snapshot and optional WAL" diff\:"Compare two CSNP v1 snapshots structurally" inspect\:"Inspect headers, sequence bounds, and command counts for a WAL or snapshot" bench\:"Run a seeded synthetic load against a fresh book" completions\:"Write shell completion scripts to standard output"))' \
        '*::arg:->args'

    case "$state" in
        args)
            case "${line[1]}" in
                replay|verify)
                    _arguments \
                        '--wal[Write-ahead log file]:wal:_files' \
                        '--snapshot[Snapshot file supplying the base book and its configuration]:snapshot:_files' \
                        '--max-orders[Arena capacity of the book]:max_orders:' \
                        '--grid-len[Number of price ticks on the grid]:grid_len:' \
                        '--tick-size[Quote units per tick]:tick_size:' \
                        '--grid-start-tick[Tick value of the first grid level]:grid_start_tick:' \
                        '--default-stp[Default self-trade prevention policy]:policy:(cancel-incoming cancel-resting cancel-both)' \
                        '--json[Emit JSON output]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]'
                    ;;
                repair)
                    _arguments \
                        '--wal[Write-ahead log file]:wal:_files' \
                        '--json[Print the summary as JSON]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]'
                    ;;
                snapshot|checkpoint)
                    _arguments \
                        '--wal[Write-ahead log file]:wal:_files' \
                        '--snapshot[Snapshot file supplying the base book and its configuration]:snapshot:_files' \
                        '--out[Snapshot file to write]:out:_files' \
                        '--max-orders[Arena capacity of the book]:max_orders:' \
                        '--grid-len[Number of price ticks on the grid]:grid_len:' \
                        '--tick-size[Quote units per tick]:tick_size:' \
                        '--grid-start-tick[Tick value of the first grid level]:grid_start_tick:' \
                        '--default-stp[Default self-trade prevention policy]:policy:(cancel-incoming cancel-resting cancel-both)' \
                        '--json[Print the summary as JSON]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]'
                    ;;
                depth)
                    _arguments \
                        '--wal[Optional write-ahead log file]:wal:_files' \
                        '--snapshot[Snapshot file supplying the base book and its configuration]:snapshot:_files' \
                        '--at-seq[Reconstruct depth up to sequence N]:seq:' \
                        '--levels[Maximum price levels per side]:levels:' \
                        '--max-orders[Arena capacity of the book]:max_orders:' \
                        '--grid-len[Number of price ticks on the grid]:grid_len:' \
                        '--tick-size[Quote units per tick]:tick_size:' \
                        '--grid-start-tick[Tick value of the first grid level]:grid_start_tick:' \
                        '--default-stp[Default self-trade prevention policy]:policy:(cancel-incoming cancel-resting cancel-both)' \
                        '--json[Print the summary as JSON]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]'
                    ;;
                diff)
                    _arguments \
                        '--json[Print the summary as JSON]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]' \
                        '1:left:_files' \
                        '2:right:_files'
                    ;;
                inspect)
                    _arguments \
                        '--json[Print the summary as JSON]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]' \
                        '1:path:_files'
                    ;;
                bench)
                    _arguments \
                        '--ops[Number of generated commands to apply]:ops:' \
                        '--json[Print the summary as JSON]' \
                        '--latency[Measure per-operation latency percentiles (p50..p99.99)]' \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]'
                    ;;
                completions)
                    _arguments \
                        '--seed[Seed for seeded work; honours SIM_SEED]:seed:' \
                        '(-h --help)'{-h,--help}'[Print help]' \
                        '1:shell:(bash zsh fish powershell pwsh)'
                    ;;
            esac
            ;;
    esac
}

_chronicle_cli "$@"
"#;

const FISH_COMPLETIONS: &str = r#"set -l __chronicle_subcommands replay verify repair snapshot checkpoint depth diff inspect bench completions

complete -c chronicle-cli -f
complete -c chronicle-cli -l seed -r -d 'Seed for seeded work; honours SIM_SEED'
complete -c chronicle-cli -s h -l help -d 'Print help'
complete -c chronicle-cli -s V -l version -d 'Print version'

complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a replay -d 'Apply a write-ahead log and print the event stream'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a verify -d 'Report the sequence and checksum health of a log and snapshot pair'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a repair -d 'Truncate any clean trailing torn crash bytes from a write-ahead log'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a snapshot -d 'Write a snapshot from a write-ahead log and optional base snapshot'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a checkpoint -d 'Write a verified snapshot and archive the log it covers'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a depth -d 'Print L2 bid and ask depth from a snapshot and optional WAL'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a diff -d 'Compare two CSNP v1 snapshots structurally'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a inspect -d 'Inspect headers, sequence bounds, and command counts for a WAL or snapshot'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a bench -d 'Run a seeded synthetic load against a fresh book'
complete -c chronicle-cli -n "not __fish_seen_subcommand_from $__chronicle_subcommands" -a completions -d 'Write shell completion scripts to standard output'

complete -c chronicle-cli -n '__fish_seen_subcommand_from repair' -l wal -r -F -d 'Write-ahead log file'
complete -c chronicle-cli -n '__fish_seen_subcommand_from repair' -l json -d 'Print the summary as JSON'

for sub in replay verify snapshot checkpoint depth
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l wal -r -F -d 'Write-ahead log file'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l snapshot -r -F -d 'Snapshot file supplying the base book and its configuration'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l max-orders -r -d 'Arena capacity of the book'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l grid-len -r -d 'Number of price ticks on the grid'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l tick-size -r -d 'Quote units per tick'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l grid-start-tick -r -d 'Tick value of the first grid level'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l default-stp -r -a 'cancel-incoming cancel-resting cancel-both' -d 'Default self-trade prevention policy'
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l json -d 'Emit JSON output'
end

complete -c chronicle-cli -n '__fish_seen_subcommand_from depth' -l at-seq -r -d 'Reconstruct depth up to sequence N'
complete -c chronicle-cli -n '__fish_seen_subcommand_from depth' -l levels -r -d 'Maximum price levels per side'

for sub in snapshot checkpoint
    complete -c chronicle-cli -n "__fish_seen_subcommand_from $sub" -l out -r -F -d 'Snapshot file to write'
end

complete -c chronicle-cli -n '__fish_seen_subcommand_from diff' -l json -d 'Print the summary as JSON'
complete -c chronicle-cli -n '__fish_seen_subcommand_from diff' -F -d 'Snapshot file'

complete -c chronicle-cli -n '__fish_seen_subcommand_from inspect' -l json -d 'Print the summary as JSON'
complete -c chronicle-cli -n '__fish_seen_subcommand_from inspect' -F -d 'WAL or snapshot file'

complete -c chronicle-cli -n '__fish_seen_subcommand_from bench' -l ops -r -d 'Number of generated commands to apply'
complete -c chronicle-cli -n '__fish_seen_subcommand_from bench' -l json -d 'Print the summary as JSON'
complete -c chronicle-cli -n '__fish_seen_subcommand_from bench' -l latency -d 'Measure per-operation latency percentiles'

complete -c chronicle-cli -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish powershell pwsh' -d 'Target shell'
"#;

const POWERSHELL_COMPLETIONS: &str = r#"Register-ArgumentCompleter -Native -CommandName 'chronicle-cli' -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $tokens = $commandAst.CommandElements | ForEach-Object { $_.ToString() }
    $prev = if ($tokens.Count -ge 2 -and $wordToComplete -ne '') {
        $tokens[$tokens.Count - 2]
    } elseif ($tokens.Count -ge 1 -and $wordToComplete -eq '') {
        $tokens[$tokens.Count - 1]
    } else {
        ''
    }

    if ($prev -eq '--default-stp') {
        @('cancel-incoming', 'cancel-resting', 'cancel-both') |
            Where-Object { $_ -like "$wordToComplete*" } |
            ForEach-Object { [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterValue', $_) }
        return
    }

    $subcommands = @('replay', 'verify', 'repair', 'snapshot', 'checkpoint', 'depth', 'diff', 'inspect', 'bench', 'completions')
    $subcmd = $null
    for ($i = 1; $i -lt $tokens.Count; $i++) {
        if ($subcommands -contains $tokens[$i] -and $tokens[$i] -ne $wordToComplete) {
            $subcmd = $tokens[$i]
            break
        }
    }

    $candidates = if ($null -eq $subcmd) {
        if ($wordToComplete -like '-*') {
            @('--seed', '--help', '-h', '--version', '-V')
        } else {
            $subcommands
        }
    } else {
        switch ($subcmd) {
            'replay' { @('--wal', '--snapshot', '--max-orders', '--grid-len', '--tick-size', '--grid-start-tick', '--default-stp', '--json', '--seed', '--help', '-h') }
            'verify' { @('--wal', '--snapshot', '--max-orders', '--grid-len', '--tick-size', '--grid-start-tick', '--default-stp', '--json', '--seed', '--help', '-h') }
            'repair' { @('--wal', '--json', '--seed', '--help', '-h') }
            'snapshot' { @('--wal', '--snapshot', '--out', '--max-orders', '--grid-len', '--tick-size', '--grid-start-tick', '--default-stp', '--json', '--seed', '--help', '-h') }
            'checkpoint' { @('--wal', '--snapshot', '--out', '--max-orders', '--grid-len', '--tick-size', '--grid-start-tick', '--default-stp', '--json', '--seed', '--help', '-h') }
            'depth' { @('--wal', '--snapshot', '--at-seq', '--levels', '--max-orders', '--grid-len', '--tick-size', '--grid-start-tick', '--default-stp', '--json', '--seed', '--help', '-h') }
            'diff' { @('--json', '--seed', '--help', '-h') }
            'inspect' { @('--json', '--seed', '--help', '-h') }
            'bench' { @('--ops', '--json', '--latency', '--seed', '--help', '-h') }
            'completions' {
                if ($wordToComplete -like '-*') {
                    @('--seed', '--help', '-h')
                } else {
                    @('bash', 'zsh', 'fish', 'powershell', 'pwsh')
                }
            }
        }
    }

    $candidates |
        Where-Object { $_ -like "$wordToComplete*" } |
        ForEach-Object { [System.Management.Automation.CompletionResult]::new($_, $_, 'ParameterName', $_) }
}
"#;

/// Return the static shell completion script for `shell`.
#[must_use]
pub const fn completions_script(shell: Shell) -> &'static str {
    match shell {
        Shell::Bash => BASH_COMPLETIONS,
        Shell::Zsh => ZSH_COMPLETIONS,
        Shell::Fish => FISH_COMPLETIONS,
        Shell::PowerShell => POWERSHELL_COMPLETIONS,
    }
}

/// Write the deterministic shell completion script for `shell` to `out`.
///
/// # Errors
///
/// Propagates any [`io::Error`] returned while writing or flushing `out`.
pub fn write_completions<W: Write>(shell: Shell, out: &mut W) -> io::Result<()> {
    out.write_all(completions_script(shell).as_bytes())?;
    out.flush()
}

fn json_arg() -> Arg {
    Arg::new("json")
        .long("json")
        .action(clap::ArgAction::SetTrue)
        .help("Emit JSON output")
}

fn repair_subcommand() -> Command {
    Command::new("repair")
        .about("Truncate any clean trailing torn crash bytes from a write-ahead log")
        .arg(wal_arg())
        .arg(json_arg())
}

fn depth_subcommand() -> Command {
    Command::new("depth")
        .about("Print L2 bid and ask depth from a snapshot and optional write-ahead log")
        .arg(optional_wal_arg())
        .arg(snapshot_arg())
        .arg(
            Arg::new("at-seq")
                .long("at-seq")
                .value_name("N")
                .value_parser(clap::value_parser!(u64))
                .help("Reconstruct depth up to sequence N"),
        )
        .arg(
            Arg::new("levels")
                .long("levels")
                .value_name("N")
                .value_parser(clap::value_parser!(usize))
                .default_value("10")
                .help("Maximum price levels per side"),
        )
        .args(config_args())
        .arg(json_arg())
}

fn diff_subcommand() -> Command {
    Command::new("diff")
        .about("Compare two CSNP v1 snapshot files structurally")
        .arg(
            Arg::new("left")
                .value_name("LEFT")
                .value_parser(clap::value_parser!(PathBuf))
                .required(true)
                .help("Left CSNP v1 snapshot file"),
        )
        .arg(
            Arg::new("right")
                .value_name("RIGHT")
                .value_parser(clap::value_parser!(PathBuf))
                .required(true)
                .help("Right CSNP v1 snapshot file"),
        )
        .arg(json_arg())
}

fn bench_subcommand() -> Command {
    Command::new("bench")
        .about("Run a seeded synthetic load against a fresh book")
        .arg(
            Arg::new("ops")
                .long("ops")
                .value_name("N")
                .value_parser(clap::value_parser!(u64))
                .default_value("100000")
                .help("Number of generated commands to apply"),
        )
        .arg(
            Arg::new("json")
                .long("json")
                .action(clap::ArgAction::SetTrue)
                .help("Print the summary as JSON"),
        )
        .arg(
            Arg::new("latency")
                .long("latency")
                .action(clap::ArgAction::SetTrue)
                .help("Measure per-operation latency percentiles (p50..p99.99)"),
        )
}

/// Build the `clap` argument parser for `chronicle-cli`.
///
/// Every subcommand accepts `--seed`, which honours the `SIM_SEED`
/// environment variable (`docs/ARCHITECTURE.md` section 2.3).
#[must_use]
pub fn parser() -> Command {
    let seed = Arg::new("seed")
        .long("seed")
        .value_name("U64")
        .value_parser(clap::value_parser!(u64))
        .env("SIM_SEED")
        .default_value("0")
        .global(true)
        .help("Seed for seeded work; honours SIM_SEED");
    Command::new("chronicle-cli")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Replay, verify, snapshot, checkpoint, and benchmark chronicle books")
        .subcommand_required(true)
        .arg_required_else_help(true)
        .arg(seed)
        .subcommand(
            Command::new("replay")
                .about("Apply a write-ahead log and print the event stream")
                .arg(wal_arg())
                .arg(snapshot_arg())
                .args(config_args())
                .arg(json_arg()),
        )
        .subcommand(
            Command::new("verify")
                .about("Report the sequence and checksum health of a log and snapshot pair")
                .arg(wal_arg())
                .arg(snapshot_arg())
                .args(config_args())
                .arg(json_arg()),
        )
        .subcommand(repair_subcommand())
        .subcommand(
            Command::new("snapshot")
                .about("Write a snapshot from a write-ahead log and optional base snapshot")
                .arg(wal_arg())
                .arg(snapshot_arg())
                .arg(out_arg())
                .args(config_args())
                .arg(json_arg()),
        )
        .subcommand(
            Command::new("checkpoint")
                .about("Write a verified snapshot and archive the log it covers")
                .arg(wal_arg())
                .arg(snapshot_arg())
                .arg(out_arg())
                .args(config_args())
                .arg(json_arg()),
        )
        .subcommand(depth_subcommand())
        .subcommand(diff_subcommand())
        .subcommand(
            Command::new("inspect")
                .about("Inspect headers, sequence bounds, and command counts for a WAL or snapshot")
                .arg(
                    Arg::new("path")
                        .value_name("PATH")
                        .value_parser(clap::value_parser!(PathBuf))
                        .required(true)
                        .help("Write-ahead log (CWAL) or snapshot (CSNP) file"),
                )
                .arg(json_arg()),
        )
        .subcommand(bench_subcommand())
        .subcommand(
            Command::new("completions")
                .about("Write shell completion scripts to standard output")
                .arg(
                    Arg::new("shell")
                        .value_name("SHELL")
                        .required(true)
                        .ignore_case(true)
                        .value_parser(["bash", "zsh", "fish", "powershell", "pwsh"])
                        .help("Target shell (bash, zsh, fish, powershell)"),
                ),
        )
}

fn wal_arg() -> Arg {
    Arg::new("wal")
        .long("wal")
        .value_name("PATH")
        .value_parser(clap::value_parser!(PathBuf))
        .required(true)
        .help("Write-ahead log file")
}

fn optional_wal_arg() -> Arg {
    Arg::new("wal")
        .long("wal")
        .value_name("PATH")
        .value_parser(clap::value_parser!(PathBuf))
        .help("Optional write-ahead log file")
}

fn snapshot_arg() -> Arg {
    Arg::new("snapshot")
        .long("snapshot")
        .value_name("PATH")
        .value_parser(clap::value_parser!(PathBuf))
        .help("Snapshot file supplying the base book and its configuration")
}

fn out_arg() -> Arg {
    Arg::new("out")
        .long("out")
        .value_name("PATH")
        .value_parser(clap::value_parser!(PathBuf))
        .required(true)
        .help("Snapshot file to write")
}

/// The book configuration flags. When `--snapshot` is supplied, the
/// snapshot header carries the configuration instead: the flags
/// conflict with `--snapshot` and are required without one.
fn config_args() -> Vec<Arg> {
    let max_orders = Arg::new("max-orders")
        .long("max-orders")
        .value_name("U32")
        .value_parser(clap::value_parser!(u32))
        .required_unless_present("snapshot")
        .conflicts_with("snapshot")
        .help("Arena capacity of the book");
    let grid_len = Arg::new("grid-len")
        .long("grid-len")
        .value_name("U32")
        .value_parser(clap::value_parser!(u32))
        .required_unless_present("snapshot")
        .conflicts_with("snapshot")
        .help("Number of price ticks on the grid");
    let tick_size = Arg::new("tick-size")
        .long("tick-size")
        .value_name("U64")
        .value_parser(clap::value_parser!(u64))
        .required_unless_present("snapshot")
        .conflicts_with("snapshot")
        .help("Quote units per tick");
    let grid_start_tick = Arg::new("grid-start-tick")
        .long("grid-start-tick")
        .value_name("U64")
        .value_parser(clap::value_parser!(u64))
        .required_unless_present("snapshot")
        .conflicts_with("snapshot")
        .help("Tick value of the first grid level");
    let default_stp = Arg::new("default-stp")
        .long("default-stp")
        .value_name("POLICY")
        .value_parser(["cancel-incoming", "cancel-resting", "cancel-both"])
        .conflicts_with("snapshot")
        .help("Default self-trade prevention policy");
    vec![
        max_orders,
        grid_len,
        tick_size,
        grid_start_tick,
        default_stp,
    ]
}

/// Extract [`BookConfig`] from validated subcommand matches.
fn config_from_flags(sub: &ArgMatches) -> BookConfig {
    BookConfig {
        max_orders: *sub
            .get_one::<u32>("max-orders")
            .expect("the parser requires max-orders here"),
        grid_len: *sub
            .get_one::<u32>("grid-len")
            .expect("the parser requires grid-len here"),
        tick_size: *sub
            .get_one::<u64>("tick-size")
            .expect("the parser requires tick-size here"),
        grid_start_tick: *sub
            .get_one::<u64>("grid-start-tick")
            .expect("the parser requires grid-start-tick here"),
        default_stp: match sub.get_one::<String>("default-stp").map(String::as_str) {
            Some("cancel-resting") => StpPolicy::CancelResting,
            Some("cancel-both") => StpPolicy::CancelBoth,
            _ => StpPolicy::CancelIncoming,
        },
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("error: {message}");
    ExitCode::from(2)
}

fn corrupt(error: &WalError) -> ExitCode {
    println!("verdict: corrupt {error}");
    ExitCode::from(1)
}

const fn reason_token(reason: CancelReason) -> &'static str {
    match reason {
        CancelReason::Requested => "requested",
        CancelReason::ByParticipant => "by-participant",
        CancelReason::SelfTradePrevention => "self-trade-prevention",
    }
}

/// Format one [`ExecutionEvent`] in the `docs/ARCHITECTURE.md` section 2.3
/// line wire format directly into `out` without allocating an intermediate `String`.
///
/// # Errors
///
/// Propagates any [`io::Error`] returned while writing to `out`.
pub fn write_event(out: &mut impl Write, event: &ExecutionEvent) -> io::Result<()> {
    match event {
        ExecutionEvent::Accepted { seq, order_id } => {
            writeln!(out, "{seq} accepted order={}", order_id.0)
        }
        ExecutionEvent::Trade {
            seq,
            maker_order_id,
            taker_order_id,
            price,
            qty,
        } => writeln!(
            out,
            "{seq} trade maker={} taker={} price={price} qty={qty}",
            maker_order_id.0, taker_order_id.0
        ),
        ExecutionEvent::Filled { seq, order_id } => {
            writeln!(out, "{seq} filled order={}", order_id.0)
        }
        ExecutionEvent::Cancelled {
            seq,
            order_id,
            reason,
        } => writeln!(
            out,
            "{seq} cancelled order={} reason={}",
            order_id.0,
            reason_token(*reason)
        ),
        ExecutionEvent::Amended {
            seq,
            order_id,
            price,
            qty,
        } => writeln!(
            out,
            "{seq} amended order={} price={price} qty={qty}",
            order_id.0
        ),
        ExecutionEvent::Expired {
            seq,
            order_id,
            remaining_qty,
        } => writeln!(
            out,
            "{seq} expired order={} remaining={remaining_qty}",
            order_id.0
        ),
        ExecutionEvent::SelfTradePrevented { seq, order_id } => {
            writeln!(out, "{seq} self-trade-prevented order={}", order_id.0)
        }
        ExecutionEvent::IcebergReplenished {
            seq,
            order_id,
            visible_qty,
            hidden_qty,
        } => writeln!(
            out,
            "{seq} iceberg-replenished order={} visible={visible_qty} hidden={hidden_qty}",
            order_id.0
        ),
        ExecutionEvent::PhaseChanged { seq, phase } => {
            writeln!(out, "{seq} phase-changed phase={phase:?}")
        }
        ExecutionEvent::AuctionUncrossed {
            seq,
            clearing_price,
            matched_qty,
        } => writeln!(
            out,
            "{seq} auction-uncrossed price={clearing_price} matched={matched_qty}"
        ),
    }
}

/// Format one [`ExecutionEvent`] as a single compact NDJSON event line for
/// `chronicle-cli replay --json`.
///
/// # Errors
///
/// Propagates any [`io::Error`] returned while writing to `out`.
pub fn write_event_json(out: &mut impl Write, event: &ExecutionEvent) -> io::Result<()> {
    let val = event_to_json(event);
    serde_json::to_writer(&mut *out, &val).map_err(io::Error::other)?;
    out.write_all(b"\n")
}

fn event_to_json(event: &ExecutionEvent) -> serde_json::Value {
    match event {
        ExecutionEvent::Accepted { seq, order_id } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "accepted",
            "order": order_id.0,
        }),
        ExecutionEvent::Trade {
            seq,
            maker_order_id,
            taker_order_id,
            price,
            qty,
        } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "trade",
            "maker": maker_order_id.0,
            "taker": taker_order_id.0,
            "price": price,
            "qty": qty,
        }),
        ExecutionEvent::Filled { seq, order_id } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "filled",
            "order": order_id.0,
        }),
        ExecutionEvent::Cancelled {
            seq,
            order_id,
            reason,
        } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "cancelled",
            "order": order_id.0,
            "reason": reason_token(*reason),
        }),
        ExecutionEvent::Amended {
            seq,
            order_id,
            price,
            qty,
        } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "amended",
            "order": order_id.0,
            "price": price,
            "qty": qty,
        }),
        ExecutionEvent::Expired {
            seq,
            order_id,
            remaining_qty,
        } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "expired",
            "order": order_id.0,
            "remaining": remaining_qty,
        }),
        ExecutionEvent::SelfTradePrevented { seq, order_id } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "self-trade-prevented",
            "order": order_id.0,
        }),
        ExecutionEvent::IcebergReplenished {
            seq,
            order_id,
            visible_qty,
            hidden_qty,
        } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "iceberg-replenished",
            "order": order_id.0,
            "visible": visible_qty,
            "hidden": hidden_qty,
        }),
        ExecutionEvent::PhaseChanged { seq, phase } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "phase-changed",
            "phase": format!("{phase:?}"),
        }),
        ExecutionEvent::AuctionUncrossed {
            seq,
            clearing_price,
            matched_qty,
        } => serde_json::json!({
            "type": "event",
            "seq": seq,
            "kind": "auction-uncrossed",
            "clearing_price": clearing_price,
            "matched_qty": matched_qty,
        }),
    }
}

/// Streaming sequence continuity check shared by replay and verify:
/// frames at or below `base_seq` are covered by the base snapshot,
/// and the rest must step by exactly one from `base_seq + 1` using
/// checked arithmetic.
struct SequenceChecker {
    base_seq: u64,
    expected: Option<u64>,
}

impl SequenceChecker {
    const fn new(base_seq: u64) -> Self {
        Self {
            base_seq,
            expected: base_seq.checked_add(1),
        }
    }

    const fn check(&mut self, frame: &ScannedFrame) -> Result<(), WalError> {
        if frame.seq <= self.base_seq {
            return Ok(());
        }
        let Some(expected) = self.expected else {
            return Err(WalError::WalSequenceGap {
                expected: u64::MAX,
                found: frame.seq,
                offset: frame.offset,
            });
        };
        if frame.seq != expected {
            return Err(WalError::WalSequenceGap {
                expected,
                found: frame.seq,
                offset: frame.offset,
            });
        }
        self.expected = expected.checked_add(1);
        Ok(())
    }
}

struct Inputs {
    wal_path: PathBuf,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
}

/// Resolve the inputs of a WAL subcommand: the log path, the book
/// configuration, and the decoded base snapshot when `--snapshot` is
/// supplied, reading the snapshot file from disk only once.
fn inputs(sub: &ArgMatches) -> Result<Inputs, String> {
    let wal_path = sub
        .get_one::<PathBuf>("wal")
        .expect("the parser requires --wal")
        .clone();
    let (config, base_snapshot) = match sub.get_one::<PathBuf>("snapshot") {
        Some(path) => {
            let bytes = fs::read(path)
                .map_err(|e| format!("cannot read snapshot {}: {e}", path.display()))?;
            let config = snapshot_config(&bytes).map_err(|e| e.to_string())?;
            let state = decode_snapshot(&bytes, &config).map_err(|e| e.to_string())?;
            (config, Some(state))
        }
        None => (config_from_flags(sub), None),
    };
    Ok(Inputs {
        wal_path,
        config,
        base_snapshot,
    })
}

fn replay_with_format(
    wal_path: &Path,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
    seed: u64,
    json: bool,
    out: &mut impl Write,
) -> Result<(), String> {
    let (mut book, base_seq) = match base_snapshot {
        Some(state) => {
            let base_seq = state
                .next_seq
                .checked_sub(1)
                .ok_or_else(|| "snapshot next_seq must be at least 1".to_string())?;
            let book = Book::from_snapshot_state(state).map_err(|e| e.to_string())?;
            (book, base_seq)
        }
        None => (Book::new(config).map_err(|e| e.to_string())?, 0),
    };
    let file = fs::File::open(wal_path)
        .map_err(|e| format!("cannot read log {}: {e}", wal_path.display()))?;
    // INV-DET-2: the seed banner prints at startup, before any
    // event line, buffered alongside the event stream.
    let banner_res = if json {
        let header = serde_json::json!({ "type": "header", "seed": seed });
        writeln!(out, "{header}")
    } else {
        writeln!(out, "seed={seed}")
    };
    if let Err(err) = banner_res {
        return if err.kind() == io::ErrorKind::BrokenPipe {
            Ok(())
        } else {
            Err(format!("cannot write replay output: {err}"))
        };
    }
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(2 * config.max_orders as usize + 2);
    let mut seq_check = SequenceChecker::new(base_seq);
    let mut frame_rejection: Option<String> = None;
    let scan_res = scan_reader_with(file, |frame| {
        seq_check.check(&frame)?;
        if frame.seq <= base_seq {
            return Ok(());
        }
        let written = {
            let mut events = EventBuffer::new(&mut storage);
            match frame.command.apply(&mut book, &mut events) {
                Ok(written) => written,
                Err(source) => {
                    frame_rejection = Some(format!(
                        "frame at offset {} (seq {}) rejected: {source}",
                        frame.offset, frame.seq
                    ));
                    return Err(WalError::Book {
                        seq: Some(frame.seq),
                        source,
                    });
                }
            }
        };
        for event in &storage[..written] {
            let write_res = if json {
                write_event_json(out, event)
            } else {
                write_event(out, event)
            };
            write_res.map_err(|source| WalError::Io {
                operation: "write replay output",
                source,
            })?;
        }
        storage.clear();
        Ok(())
    });
    match scan_res {
        Ok(_) => match out.flush() {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
            Err(err) => Err(format!("cannot flush replay output: {err}")),
        },
        Err(WalError::Io {
            operation: "write replay output",
            source,
        }) if source.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(frame_rejection.unwrap_or_else(|| err.to_string())),
    }
}

/// Stream `wal_path` through a book initialised from `base_snapshot` (or a
/// fresh `config` book) and write `seed={seed}` followed by formatted execution
/// events to `out`.
///
/// Broken pipes on `out` terminate the stream cleanly without reporting an
/// error so downstream filters such as `head` exit with status `0`.
///
/// # Errors
///
/// Returns an error description if the book configuration or snapshot is
/// invalid, `wal_path` cannot be opened, a WAL frame is corrupt or out of
/// sequence, a command is rejected by the book, or writing to `out` fails with
/// an error other than [`io::ErrorKind::BrokenPipe`].
pub fn replay(
    wal_path: &Path,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
    seed: u64,
    out: &mut impl Write,
) -> Result<(), String> {
    replay_with_format(wal_path, config, base_snapshot, seed, false, out)
}

/// Stream `wal_path` as newline-delimited JSON (`header` object followed by
/// one `event` object per emitted execution event).
///
/// # Errors
///
/// Returns an error description under the same conditions as [`replay`].
pub fn replay_json(
    wal_path: &Path,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
    seed: u64,
    out: &mut impl Write,
) -> Result<(), String> {
    replay_with_format(wal_path, config, base_snapshot, seed, true, out)
}

fn run_replay(sub: &ArgMatches) -> ExitCode {
    let seed = *sub.get_one::<u64>("seed").expect("seed has a default");
    let json = sub.get_flag("json");
    let resolved = match inputs(sub) {
        Ok(inputs) => inputs,
        Err(message) => return fail(&message),
    };
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    let res = if json {
        replay_json(
            &resolved.wal_path,
            resolved.config,
            resolved.base_snapshot,
            seed,
            &mut out,
        )
    } else {
        replay(
            &resolved.wal_path,
            resolved.config,
            resolved.base_snapshot,
            seed,
            &mut out,
        )
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => fail(&message),
    }
}

/// Verify sequence continuity and Castagnoli CRC32C checksums of `wal_path`
/// and an optional `snapshot_path` in bounded memory.
///
/// When `snapshot_path` is `None`, `config` is validated before scanning
/// `wal_path`.
///
/// # Errors
///
/// Returns [`VerifyError::Usage`] if an input file cannot be opened or
/// `config` is missing or invalid, and [`VerifyError::Corrupt`] if either the
/// snapshot or the write-ahead log fails structural, checksum, or sequence
/// validation.
pub fn verify(
    wal_path: &Path,
    snapshot_path: Option<&Path>,
    config: Option<BookConfig>,
) -> Result<VerifySummary, VerifyError> {
    let (base_seq, snapshot_ok) = if let Some(path) = snapshot_path {
        let bytes = fs::read(path).map_err(|e| {
            VerifyError::Usage(format!("cannot read snapshot {}: {e}", path.display()))
        })?;
        let snap_cfg = snapshot_config(&bytes).map_err(|error| VerifyError::Corrupt {
            snapshot_ok: None,
            error,
        })?;
        let state = decode_snapshot(&bytes, &snap_cfg).map_err(|error| VerifyError::Corrupt {
            snapshot_ok: None,
            error,
        })?;
        let covered_seq = state.next_seq.saturating_sub(1);
        (covered_seq, Some((covered_seq, state.live_orders.len())))
    } else {
        let cfg = config.ok_or_else(|| {
            VerifyError::Usage("either snapshot_path or config must be supplied".to_string())
        })?;
        cfg.validate()
            .map_err(|e| VerifyError::Usage(e.to_string()))?;
        (0u64, None)
    };
    let file = fs::File::open(wal_path)
        .map_err(|e| VerifyError::Usage(format!("cannot read log {}: {e}", wal_path.display())))?;
    let mut seq_check = SequenceChecker::new(base_seq);
    match scan_reader_with(file, |frame| seq_check.check(&frame)) {
        Ok(report) => Ok(VerifySummary {
            snapshot_last_included_seq: snapshot_ok.map(|(seq, _)| seq),
            snapshot_live_orders: snapshot_ok.map(|(_, live)| live),
            frames: report.frame_count,
            discarded_trailing_bytes: report.discarded_trailing_bytes,
            last_seq: report.last_seq.unwrap_or(0),
        }),
        Err(error) => Err(VerifyError::Corrupt { snapshot_ok, error }),
    }
}

/// Truncate any clean trailing torn crash bytes from `wal_path` so subsequent appends succeed cleanly.
///
/// Leaves clean files unchanged and refuses to modify logs containing mid-log corruption or sequence gaps.
///
/// # Errors
///
/// Returns [`VerifyError::Usage`] if `wal_path` cannot be opened or truncated, and
/// [`VerifyError::Corrupt`] if mid-log corruption or a sequence gap is detected.
pub fn repair(wal_path: &Path) -> Result<RepairSummary, VerifyError> {
    if !wal_path.exists() {
        return Err(VerifyError::Usage(format!(
            "cannot read log {}: no such file",
            wal_path.display()
        )));
    }
    match repair_wal(wal_path) {
        Ok(report) => Ok(RepairSummary {
            frames: report.frame_count,
            last_seq: report.last_seq.unwrap_or(0),
            valid_bytes: report.valid_bytes,
            discarded_trailing_bytes: report.discarded_trailing_bytes,
            repaired: report.discarded_trailing_bytes > 0,
        }),
        Err(WalError::Io { operation, source }) => {
            Err(VerifyError::Usage(format!("cannot {operation}: {source}")))
        }
        Err(error) => Err(VerifyError::Corrupt {
            snapshot_ok: None,
            error,
        }),
    }
}

fn run_repair(sub: &ArgMatches) -> ExitCode {
    let wal_path = sub
        .get_one::<PathBuf>("wal")
        .expect("the parser requires --wal");
    let json = sub.get_flag("json");
    match repair(wal_path) {
        Ok(summary) => {
            if json {
                let value = serde_json::json!({
                    "verdict": "ok",
                    "repaired": summary.repaired,
                    "frames": summary.frames,
                    "last_seq": summary.last_seq,
                    "valid_bytes": summary.valid_bytes,
                    "discarded_trailing_bytes": summary.discarded_trailing_bytes,
                });
                println!("{value}");
            } else {
                println!(
                    "wal: ok repaired={} frames={} discarded={} valid_bytes={} last_seq={}",
                    summary.repaired,
                    summary.frames,
                    summary.discarded_trailing_bytes,
                    summary.valid_bytes,
                    summary.last_seq
                );
                println!("verdict: ok");
            }
            ExitCode::SUCCESS
        }
        Err(VerifyError::Usage(message)) => fail(&message),
        Err(VerifyError::Corrupt { error, .. }) => corrupt(&error),
    }
}

fn run_verify(sub: &ArgMatches) -> ExitCode {
    let wal_path = sub
        .get_one::<PathBuf>("wal")
        .expect("the parser requires --wal");
    let json = sub.get_flag("json");
    let snapshot_path = sub.get_one::<PathBuf>("snapshot").map(PathBuf::as_path);
    let config = if snapshot_path.is_none() {
        Some(config_from_flags(sub))
    } else {
        None
    };
    match verify(wal_path, snapshot_path, config) {
        Ok(summary) => {
            if json {
                let value = serde_json::json!({
                    "verdict": "ok",
                    "frames": summary.frames,
                    "discarded_trailing_bytes": summary.discarded_trailing_bytes,
                    "last_seq": summary.last_seq,
                    "snapshot_last_included_seq": summary.snapshot_last_included_seq,
                    "snapshot_live_orders": summary.snapshot_live_orders,
                });
                println!("{value}");
            } else {
                if let (Some(seq), Some(live)) = (
                    summary.snapshot_last_included_seq,
                    summary.snapshot_live_orders,
                ) {
                    println!("snapshot: ok last_included_seq={seq} live_orders={live}");
                }
                println!(
                    "wal: ok frames={} discarded={} last_seq={}",
                    summary.frames, summary.discarded_trailing_bytes, summary.last_seq
                );
                println!("verdict: ok");
            }
            ExitCode::SUCCESS
        }
        Err(VerifyError::Usage(message)) => fail(&message),
        Err(VerifyError::Corrupt { snapshot_ok, error }) => {
            if json {
                let value = serde_json::json!({
                    "verdict": "corrupt",
                    "error": error.to_string(),
                    "snapshot_last_included_seq": snapshot_ok.map(|(seq, _)| seq),
                    "snapshot_live_orders": snapshot_ok.map(|(_, live)| live),
                });
                println!("{value}");
                ExitCode::from(1)
            } else {
                if let Some((seq, live)) = snapshot_ok {
                    println!("snapshot: ok last_included_seq={seq} live_orders={live}");
                }
                corrupt(&error)
            }
        }
    }
}

/// Recover a book from `wal_path` (and optional `base_snapshot`) and write an
/// atomic snapshot to `out_path`.
///
/// # Errors
///
/// Returns an error description if `wal_path` cannot be opened, recovery
/// fails, or saving `out_path` fails.
pub fn snapshot(
    wal_path: &Path,
    out_path: &Path,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
) -> Result<SnapshotSummary, String> {
    let file = fs::File::open(wal_path)
        .map_err(|e| format!("cannot read log {}: {e}", wal_path.display()))?;
    let recovery = recover_from_reader(config, base_snapshot, file).map_err(|e| e.to_string())?;
    let state = recovery.book.capture_snapshot_state();
    save_snapshot(out_path, &state).map_err(|e| e.to_string())?;
    Ok(SnapshotSummary {
        last_included_seq: state.next_seq.saturating_sub(1),
        live_orders: state.live_orders.len(),
    })
}

fn run_snapshot(sub: &ArgMatches) -> ExitCode {
    let json = sub.get_flag("json");
    let resolved = match inputs(sub) {
        Ok(inputs) => inputs,
        Err(message) => return fail(&message),
    };
    let out_path = sub
        .get_one::<PathBuf>("out")
        .expect("the parser requires --out");
    match snapshot(
        &resolved.wal_path,
        out_path,
        resolved.config,
        resolved.base_snapshot,
    ) {
        Ok(summary) => {
            if json {
                let value = serde_json::json!({
                    "verdict": "ok",
                    "out": out_path.display().to_string(),
                    "last_included_seq": summary.last_included_seq,
                    "live_orders": summary.live_orders,
                });
                println!("{value}");
            } else {
                println!(
                    "snapshot: written last_included_seq={} live_orders={}",
                    summary.last_included_seq, summary.live_orders
                );
            }
            ExitCode::SUCCESS
        }
        Err(message) => fail(&message),
    }
}

/// Compute the archive path `<wal>.archive-<last_included_seq>` for a
/// checkpointed write-ahead log so successive checkpoints archive under
/// distinct names.
#[must_use]
pub fn archive_path_for(wal_path: &Path, last_included_seq: u64) -> PathBuf {
    let mut name = wal_path.as_os_str().to_os_string();
    name.push(format!(".archive-{last_included_seq}"));
    PathBuf::from(name)
}

/// Write a verified checkpoint snapshot to `out_path` and archive `wal_path`.
///
/// Recovers a book from `wal_path` (and optional `base_snapshot`), writes an
/// atomic snapshot to `out_path`, verifies the snapshot by decoding it back
/// from disk, and renames `wal_path` to its covered archive path. Because
/// `base_snapshot` is already held in memory, `out_path` may safely point to
/// the same file that supplied `base_snapshot`.
///
/// # Errors
///
/// Returns an error description if recovery, snapshot persistence, reload
/// verification, or log archiving fails. The live log is left untouched until
/// reload verification succeeds (`docs/ARCHITECTURE.md` section 10.6).
pub fn checkpoint(
    wal_path: &Path,
    out_path: &Path,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
) -> Result<CheckpointSummary, String> {
    let file = fs::File::open(wal_path)
        .map_err(|e| format!("cannot read log {}: {e}", wal_path.display()))?;
    let recovery = recover_from_reader(config, base_snapshot, file).map_err(|e| e.to_string())?;
    let state = recovery.book.capture_snapshot_state();
    let last_included_seq = state.next_seq.saturating_sub(1);
    save_snapshot(out_path, &state).map_err(|e| e.to_string())?;
    // Verify before archiving (ARCHITECTURE.md section 10.6): the
    // snapshot on disk must load and name the sequence the log
    // reached. Until this passes, the log stays where it is.
    let loaded = load_snapshot(out_path, &config).map_err(|e| e.to_string())?;
    if loaded.next_seq != state.next_seq {
        return Err(format!(
            "checkpoint verification failed: the snapshot names next_seq {} but the log reached {}",
            loaded.next_seq, state.next_seq
        ));
    }
    let archive_path = archive_path_for(wal_path, last_included_seq);
    if archive_path.exists() {
        fs::remove_file(&archive_path).map_err(|e| {
            format!(
                "cannot replace archived log {}: {e}",
                archive_path.display()
            )
        })?;
    }
    fs::rename(wal_path, &archive_path)
        .map_err(|e| format!("cannot archive log {}: {e}", wal_path.display()))?;
    Ok(CheckpointSummary {
        last_included_seq,
        live_orders: state.live_orders.len(),
        archived_log: archive_path,
    })
}

fn run_checkpoint(sub: &ArgMatches) -> ExitCode {
    // `inputs` reads and decodes the optional `--snapshot` completely
    // in memory before opening the WAL or writing `--out`, so `--snapshot
    // foo.snap --out foo.snap` updates in place safely through
    // `save_snapshot`'s atomic `.tmp` write, fsync, and rename.
    let json = sub.get_flag("json");
    let resolved = match inputs(sub) {
        Ok(inputs) => inputs,
        Err(message) => return fail(&message),
    };
    let out_path = sub
        .get_one::<PathBuf>("out")
        .expect("the parser requires --out");
    match checkpoint(
        &resolved.wal_path,
        out_path,
        resolved.config,
        resolved.base_snapshot,
    ) {
        Ok(summary) => {
            if json {
                let value = serde_json::json!({
                    "verdict": "ok",
                    "out": out_path.display().to_string(),
                    "last_included_seq": summary.last_included_seq,
                    "live_orders": summary.live_orders,
                    "archived_log": summary.archived_log.display().to_string(),
                });
                println!("{value}");
            } else {
                println!(
                    "checkpoint: written last_included_seq={} live_orders={} archived_log={}",
                    summary.last_included_seq,
                    summary.live_orders,
                    summary.archived_log.display()
                );
            }
            ExitCode::SUCCESS
        }
        Err(message) => fail(&message),
    }
}

/// Reconstruct L2 bid and ask depth up to `max_levels` from an optional WAL
/// and optional base snapshot, optionally stopping after sequence `at_seq`.
///
/// Either `wal_path` or `base_snapshot` must be supplied.
///
/// # Errors
///
/// Returns an error description if inputs are missing or invalid, a WAL frame is
/// corrupt or rejected, or `at_seq` falls outside the recoverable range.
pub fn depth(
    wal_path: Option<&Path>,
    config: BookConfig,
    base_snapshot: Option<SnapshotState>,
    at_seq: Option<u64>,
    max_levels: usize,
) -> Result<DepthSummary, String> {
    if wal_path.is_none() && base_snapshot.is_none() {
        return Err("either --wal or --snapshot must be supplied".to_string());
    }
    let (mut book, base_seq) = match base_snapshot {
        Some(state) => {
            let base_seq = state
                .next_seq
                .checked_sub(1)
                .ok_or_else(|| "snapshot next_seq must be at least 1".to_string())?;
            let book = Book::from_snapshot_state(state).map_err(|e| e.to_string())?;
            (book, base_seq)
        }
        None => (Book::new(config).map_err(|e| e.to_string())?, 0),
    };
    let Some(path) = wal_path else {
        if let Some(target) = at_seq
            && target != base_seq
        {
            return Err(format!(
                "snapshot sits at seq {base_seq}; --at-seq {target} requires --wal"
            ));
        }
        return Ok(collect_depth_summary(&book, base_seq, max_levels));
    };
    if let Some(target) = at_seq
        && target < base_seq
    {
        return Err(format!(
            "--at-seq {target} precedes base snapshot last_included_seq {base_seq}"
        ));
    }
    let file =
        fs::File::open(path).map_err(|e| format!("cannot read log {}: {e}", path.display()))?;
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(2 * config.max_orders as usize + 2);
    let mut seq_check = SequenceChecker::new(base_seq);
    let mut frame_rejection: Option<String> = None;
    let mut reached_seq = base_seq;
    let scan_res = scan_reader_with(file, |frame| {
        seq_check.check(&frame)?;
        if frame.seq <= base_seq {
            return Ok(());
        }
        if at_seq.is_some_and(|target| frame.seq > target) {
            return Ok(());
        }
        let mut events = EventBuffer::new(&mut storage);
        if let Err(source) = frame.command.apply(&mut book, &mut events) {
            frame_rejection = Some(format!(
                "frame at offset {} (seq {}) rejected: {source}",
                frame.offset, frame.seq
            ));
            return Err(WalError::Book {
                seq: Some(frame.seq),
                source,
            });
        }
        storage.clear();
        reached_seq = frame.seq;
        Ok(())
    });
    if let Err(err) = scan_res {
        return Err(frame_rejection.unwrap_or_else(|| err.to_string()));
    }
    if let Some(target) = at_seq
        && reached_seq < target
    {
        return Err(format!(
            "--at-seq {target} exceeds log last_seq {reached_seq}"
        ));
    }
    Ok(collect_depth_summary(&book, reached_seq, max_levels))
}

fn collect_depth_summary(book: &Book, seq: u64, max_levels: usize) -> DepthSummary {
    let template = DepthLevel {
        price: 0,
        total_qty: 0,
        order_count: 0,
    };
    let mut bids = vec![template; max_levels];
    let bid_count = book.depth(Side::Bid, max_levels, &mut bids);
    bids.truncate(bid_count);
    let mut asks = vec![template; max_levels];
    let ask_count = book.depth(Side::Ask, max_levels, &mut asks);
    asks.truncate(ask_count);
    DepthSummary {
        seq,
        live_orders: book.live_order_count(),
        best_bid: book.best_bid(),
        best_ask: book.best_ask(),
        bids,
        asks,
    }
}

fn depth_level_json(level: DepthLevel) -> serde_json::Value {
    serde_json::json!({
        "price": level.price,
        "qty": level.total_qty,
        "orders": level.order_count,
    })
}

fn best_side_json(best: Option<(u64, u64)>) -> serde_json::Value {
    best.map_or(
        serde_json::Value::Null,
        |(price, qty)| serde_json::json!({ "price": price, "qty": qty }),
    )
}

fn best_side_token(best: Option<(u64, u64)>) -> String {
    best.map_or_else(
        || "none".to_string(),
        |(price, qty)| format!("{price}@{qty}"),
    )
}

fn run_depth(sub: &ArgMatches) -> ExitCode {
    let json = sub.get_flag("json");
    let at_seq = sub.get_one::<u64>("at-seq").copied();
    let max_levels = *sub.get_one::<usize>("levels").unwrap_or(&10);
    let wal_path = sub.get_one::<PathBuf>("wal").map(PathBuf::as_path);
    let snap_path = sub.get_one::<PathBuf>("snapshot").map(PathBuf::as_path);
    if wal_path.is_none() && snap_path.is_none() {
        return fail("either --wal or --snapshot must be supplied");
    }
    let (config, base_snapshot) = match snap_path {
        Some(path) => {
            let bytes = match fs::read(path) {
                Ok(b) => b,
                Err(e) => return fail(&format!("cannot read snapshot {}: {e}", path.display())),
            };
            let config = match snapshot_config(&bytes) {
                Ok(c) => c,
                Err(e) => return fail(&e.to_string()),
            };
            let state = match decode_snapshot(&bytes, &config) {
                Ok(s) => s,
                Err(e) => return fail(&e.to_string()),
            };
            (config, Some(state))
        }
        None => (config_from_flags(sub), None),
    };
    match depth(wal_path, config, base_snapshot, at_seq, max_levels) {
        Ok(summary) => {
            if json {
                let bids: Vec<serde_json::Value> =
                    summary.bids.iter().copied().map(depth_level_json).collect();
                let asks: Vec<serde_json::Value> =
                    summary.asks.iter().copied().map(depth_level_json).collect();
                let value = serde_json::json!({
                    "verdict": "ok",
                    "seq": summary.seq,
                    "live_orders": summary.live_orders,
                    "best_bid": best_side_json(summary.best_bid),
                    "best_ask": best_side_json(summary.best_ask),
                    "bids": bids,
                    "asks": asks,
                });
                println!("{value}");
            } else {
                println!(
                    "book: seq={} live_orders={} best_bid={} best_ask={}",
                    summary.seq,
                    summary.live_orders,
                    best_side_token(summary.best_bid),
                    best_side_token(summary.best_ask),
                );
                for lvl in &summary.bids {
                    println!(
                        "bid price={} qty={} orders={}",
                        lvl.price, lvl.total_qty, lvl.order_count
                    );
                }
                for lvl in &summary.asks {
                    println!(
                        "ask price={} qty={} orders={}",
                        lvl.price, lvl.total_qty, lvl.order_count
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(message) => fail(&message),
    }
}

const fn side_token(side: Side) -> &'static str {
    match side {
        Side::Bid => "bid",
        Side::Ask => "ask",
    }
}

fn load_snapshot_for_diff(
    path: &Path,
) -> Result<(BookConfig, u64, BTreeMap<u64, OrderInfo>), String> {
    let bytes =
        fs::read(path).map_err(|e| format!("cannot read snapshot {}: {e}", path.display()))?;
    let config = snapshot_config(&bytes).map_err(|e| e.to_string())?;
    let state = decode_snapshot(&bytes, &config).map_err(|e| e.to_string())?;
    let covered_seq = state.next_seq.saturating_sub(1);
    let map = state
        .live_orders
        .iter()
        .map(|o| {
            (
                o.order_id.0,
                OrderInfo {
                    order_id: o.order_id,
                    participant: o.participant,
                    side: o.side,
                    price: config.grid_start_tick + u64::from(o.price_idx) * config.tick_size,
                    qty: o.qty,
                },
            )
        })
        .collect();
    let _book = Book::from_snapshot_state(state).map_err(|e| e.to_string())?;
    Ok((config, covered_seq, map))
}

fn order_info_json(info: OrderInfo) -> serde_json::Value {
    serde_json::json!({
        "order_id": info.order_id.0,
        "participant": info.participant.0,
        "side": side_token(info.side),
        "price": info.price,
        "qty": info.qty,
    })
}

/// Structurally compare two validated `CSNP` v1 snapshot files by config,
/// covered sequence, and sorted live resting orders.
///
/// # Errors
///
/// Returns an error description if either file cannot be read, fails CRC32C or
/// header validation, or fails internal book invariant validation.
pub fn diff_snapshots(left_path: &Path, right_path: &Path) -> Result<DiffSummary, String> {
    let (left_cfg, left_seq, left_map) = load_snapshot_for_diff(left_path)?;
    let (right_cfg, right_seq, right_map) = load_snapshot_for_diff(right_path)?;
    let config_equal = left_cfg == right_cfg;
    let mut only_in_left = Vec::new();
    let mut only_in_right = Vec::new();
    let mut changed_orders = Vec::new();
    for (&id, &left_info) in &left_map {
        match right_map.get(&id) {
            None => only_in_left.push(left_info),
            Some(&right_info) if right_info != left_info => {
                changed_orders.push(OrderDiff {
                    order_id: OrderId(id),
                    left: left_info,
                    right: right_info,
                });
            }
            Some(_) => {}
        }
    }
    for (&id, &right_info) in &right_map {
        if !left_map.contains_key(&id) {
            only_in_right.push(right_info);
        }
    }
    let identical = config_equal
        && left_seq == right_seq
        && only_in_left.is_empty()
        && only_in_right.is_empty()
        && changed_orders.is_empty();
    Ok(DiffSummary {
        identical,
        config_equal,
        left_seq,
        right_seq,
        left_live_orders: left_map.len(),
        right_live_orders: right_map.len(),
        only_in_left,
        only_in_right,
        changed_orders,
    })
}

fn run_diff(sub: &ArgMatches) -> ExitCode {
    let left = sub
        .get_one::<PathBuf>("left")
        .expect("the parser requires LEFT");
    let right = sub
        .get_one::<PathBuf>("right")
        .expect("the parser requires RIGHT");
    let json = sub.get_flag("json");
    match diff_snapshots(left, right) {
        Ok(summary) => {
            if json {
                let only_left: Vec<serde_json::Value> = summary
                    .only_in_left
                    .iter()
                    .copied()
                    .map(order_info_json)
                    .collect();
                let only_right: Vec<serde_json::Value> = summary
                    .only_in_right
                    .iter()
                    .copied()
                    .map(order_info_json)
                    .collect();
                let changed: Vec<serde_json::Value> = summary
                    .changed_orders
                    .iter()
                    .map(|d| {
                        serde_json::json!({
                            "order_id": d.order_id.0,
                            "left": order_info_json(d.left),
                            "right": order_info_json(d.right),
                        })
                    })
                    .collect();
                let value = serde_json::json!({
                    "verdict": if summary.identical { "identical" } else { "different" },
                    "identical": summary.identical,
                    "config_equal": summary.config_equal,
                    "left_seq": summary.left_seq,
                    "right_seq": summary.right_seq,
                    "left_live_orders": summary.left_live_orders,
                    "right_live_orders": summary.right_live_orders,
                    "only_in_left": only_left,
                    "only_in_right": only_right,
                    "changed_orders": changed,
                });
                println!("{value}");
            } else {
                println!(
                    "diff: config_equal={} left_seq={} right_seq={} left_live={} right_live={} only_left={} only_right={} changed={}",
                    summary.config_equal,
                    summary.left_seq,
                    summary.right_seq,
                    summary.left_live_orders,
                    summary.right_live_orders,
                    summary.only_in_left.len(),
                    summary.only_in_right.len(),
                    summary.changed_orders.len(),
                );
                for o in &summary.only_in_left {
                    println!(
                        "only-left order={} side={} price={} qty={}",
                        o.order_id.0,
                        side_token(o.side),
                        o.price,
                        o.qty
                    );
                }
                for o in &summary.only_in_right {
                    println!(
                        "only-right order={} side={} price={} qty={}",
                        o.order_id.0,
                        side_token(o.side),
                        o.price,
                        o.qty
                    );
                }
                for d in &summary.changed_orders {
                    println!(
                        "changed order={} left={}@{} right={}@{}",
                        d.order_id.0, d.left.qty, d.left.price, d.right.qty, d.right.price
                    );
                }
                println!(
                    "verdict: {}",
                    if summary.identical {
                        "identical"
                    } else {
                        "different"
                    }
                );
            }
            if summary.identical {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(message) => fail(&message),
    }
}

/// Fixed [`BookConfig`] used by [`bench`](fn@bench): large enough (`65,536` slots, `6,400`
/// ticks) that the 5,000-order synthetic ID space keeps thousands of orders live.
#[must_use]
pub const fn bench_config() -> BookConfig {
    BookConfig {
        max_orders: 65_536,
        grid_len: 6400,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    }
}

const fn percentile_ns(sorted: &[u64], num: usize, den: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = sorted.len().saturating_sub(1).saturating_mul(num) / den;
    sorted[idx]
}

#[allow(
    clippy::too_many_lines,
    reason = "single workload loop with optional latency timing"
)]
fn run_bench_workload(
    seed: u64,
    ops: u64,
    collect_latency: bool,
) -> Result<(BenchSummary, Option<BenchLatencyStats>), String> {
    let mut book = Book::new(bench_config()).map_err(|e| e.to_string())?;
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(32_768);
    let mut rng = SplitMix64::new(seed);
    let mut samples: Vec<u64> = if collect_latency {
        Vec::with_capacity(usize::try_from(ops).unwrap_or(0))
    } else {
        Vec::new()
    };
    let total_start = collect_latency.then(Instant::now);
    let mut summary = BenchSummary {
        applied: 0,
        rejected: 0,
        trades: 0,
        live_orders: 0,
        best_bid: None,
        best_ask: None,
    };
    for _ in 0..ops {
        let r = rng.next_u64();
        let slot = r % 1000;
        let participant = ParticipantId(u32::try_from((r >> 24) % 8).unwrap_or(0));
        let order_id = OrderId(1 + (r >> 32) % 5000);
        let side = if (r >> 8).is_multiple_of(2) {
            Side::Bid
        } else {
            Side::Ask
        };
        let price = 250 + (r >> 9) % 100;
        let qty = 1 + (r >> 17) % 25;
        let mut events = EventBuffer::new(&mut storage);
        let op_start = collect_latency.then(Instant::now);
        let result = if slot < 700 {
            let order_type = if slot < 550 {
                OrderType::Limit
            } else if slot < 650 {
                OrderType::Ioc
            } else if (r >> 11).is_multiple_of(2) {
                OrderType::Fok
            } else {
                OrderType::PostOnly
            };
            book.add_order(
                order_id,
                participant,
                side,
                order_type,
                price,
                qty,
                None,
                &mut events,
            )
        } else if slot < 860 {
            book.cancel_order(order_id, &mut events)
        } else if slot < 949 {
            book.amend_order(order_id, price, qty, &mut events)
        } else if slot == 949 {
            book.cancel_by_participant(participant, &mut events)
        } else {
            book.add_order(
                order_id,
                participant,
                Side::Bid,
                OrderType::Limit,
                100,
                0,
                None,
                &mut events,
            )
        };
        if let Some(t0) = op_start {
            samples.push(u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX));
        }
        match result {
            Ok(written) => {
                summary.applied += 1;
                summary.trades += storage[..written]
                    .iter()
                    .filter(|event| matches!(event, ExecutionEvent::Trade { .. }))
                    .count() as u64;
            }
            Err(_) => summary.rejected += 1,
        }
        storage.clear();
    }
    summary.live_orders = book.live_order_count();
    summary.best_bid = book.best_bid().map(|(price, _)| price);
    summary.best_ask = book.best_ask().map(|(price, _)| price);
    let latency = total_start.map(|t0| {
        let total_ns = u64::try_from(t0.elapsed().as_nanos())
            .unwrap_or(u64::MAX)
            .max(1);
        samples.sort_unstable();
        BenchLatencyStats {
            ops_per_sec: ops.saturating_mul(1_000_000_000) / total_ns,
            p50_ns: percentile_ns(&samples, 1, 2),
            p95_ns: percentile_ns(&samples, 95, 100),
            p99_ns: percentile_ns(&samples, 99, 100),
            p99_9_ns: percentile_ns(&samples, 999, 1000),
            p99_99_ns: percentile_ns(&samples, 9999, 10000),
        }
    });
    Ok((summary, latency))
}

/// Execute `ops` deterministic synthetic commands seeded with `seed` against a
/// fresh [`bench_config`] book.
///
/// Generates a reproducible mix of `Limit`, `Ioc`, `Fok`, and `PostOnly` adds,
/// cancels, amends, participant mass cancels (`0.1%`), and zero-quantity rejections
/// over a 5,000-order ID space using [`SplitMix64`].
///
/// # Errors
///
/// Returns an error description only if constructing the benchmark book fails.
pub fn bench(seed: u64, ops: u64) -> Result<BenchSummary, String> {
    run_bench_workload(seed, ops, false).map(|(summary, _)| summary)
}

/// Execute [`bench`](fn@bench) while recording wall-clock per-operation latency
/// percentiles (`p50`, `p95`, `p99`, `p99.9`, `p99.99`) and sustained throughput.
///
/// # Errors
///
/// Returns an error description only if constructing the benchmark book fails.
pub fn bench_with_latency(
    seed: u64,
    ops: u64,
) -> Result<(BenchSummary, BenchLatencyStats), String> {
    let (summary, latency) = run_bench_workload(seed, ops, true)?;
    Ok((
        summary,
        latency.ok_or_else(|| "missing latency breakdown".to_string())?,
    ))
}

fn price_or_none(price: Option<u64>) -> String {
    price.map_or_else(|| "none".to_string(), |price| price.to_string())
}

fn print_bench(
    seed: u64,
    ops: u64,
    summary: &BenchSummary,
    latency: Option<BenchLatencyStats>,
    json: bool,
) {
    if json {
        let mut obj = serde_json::json!({
            "seed": seed,
            "ops": ops,
            "applied": summary.applied,
            "rejected": summary.rejected,
            "trades": summary.trades,
            "live_orders": summary.live_orders,
            "best_bid": summary.best_bid,
            "best_ask": summary.best_ask,
        });
        if let Some(lat) = latency
            && let Some(map) = obj.as_object_mut()
        {
            map.insert("ops_per_sec".into(), serde_json::json!(lat.ops_per_sec));
            map.insert("p50_ns".into(), serde_json::json!(lat.p50_ns));
            map.insert("p95_ns".into(), serde_json::json!(lat.p95_ns));
            map.insert("p99_ns".into(), serde_json::json!(lat.p99_ns));
            map.insert("p99_9_ns".into(), serde_json::json!(lat.p99_9_ns));
            map.insert("p99_99_ns".into(), serde_json::json!(lat.p99_99_ns));
        }
        println!("{obj}");
    } else {
        println!("seed={seed}");
        println!("ops={ops}");
        println!("applied={}", summary.applied);
        println!("rejected={}", summary.rejected);
        println!("trades={}", summary.trades);
        println!("live_orders={}", summary.live_orders);
        println!("best_bid={}", price_or_none(summary.best_bid));
        println!("best_ask={}", price_or_none(summary.best_ask));
        if let Some(lat) = latency {
            println!("ops_per_sec={}", lat.ops_per_sec);
            println!("p50_ns={}", lat.p50_ns);
            println!("p95_ns={}", lat.p95_ns);
            println!("p99_ns={}", lat.p99_ns);
            println!("p99_9_ns={}", lat.p99_9_ns);
            println!("p99_99_ns={}", lat.p99_99_ns);
        }
    }
}

const fn stp_token(stp: StpPolicy) -> &'static str {
    match stp {
        StpPolicy::CancelIncoming => "cancel-incoming",
        StpPolicy::CancelResting => "cancel-resting",
        StpPolicy::CancelBoth => "cancel-both",
    }
}

/// Inspect a single `CWAL` v1 write-ahead log or `CSNP` v1 snapshot file.
///
/// WAL files are scanned in ~8 KiB of streaming buffer space without knowing
/// book configuration upfront. Snapshot files validate header bounds and
/// trailing Castagnoli CRC32C against the embedded [`BookConfig`].
///
/// # Errors
///
/// Returns [`VerifyError::Usage`] when `path` cannot be opened or stat'd,
/// and [`VerifyError::Corrupt`] when headers, CRC32C checksums, sequences,
/// or snapshot state fail validation.
pub fn inspect(path: &Path) -> Result<InspectSummary, VerifyError> {
    let mut header_probe = [0u8; 4];
    let mut file = fs::File::open(path)
        .map_err(|e| VerifyError::Usage(format!("cannot read {}: {e}", path.display())))?;
    let file_bytes = file
        .metadata()
        .map_err(|e| VerifyError::Usage(format!("cannot stat {}: {e}", path.display())))?
        .len();
    let probe_len = file
        .read(&mut header_probe)
        .map_err(|e| VerifyError::Usage(format!("cannot read {}: {e}", path.display())))?;
    if probe_len == 4 && header_probe == *b"CSNP" {
        let bytes = fs::read(path)
            .map_err(|e| VerifyError::Usage(format!("cannot read {}: {e}", path.display())))?;
        let config = snapshot_config(&bytes).map_err(|error| VerifyError::Corrupt {
            snapshot_ok: None,
            error,
        })?;
        let state = decode_snapshot(&bytes, &config).map_err(|error| VerifyError::Corrupt {
            snapshot_ok: None,
            error,
        })?;
        return Ok(InspectSummary {
            path: path.to_path_buf(),
            file_bytes,
            kind: InspectKind::Snapshot {
                version: 1,
                last_included_seq: state.next_seq.saturating_sub(1),
                next_seq: state.next_seq,
                live_orders: state.live_orders.len(),
                config,
            },
        });
    }
    drop(file);
    let stream = fs::File::open(path)
        .map_err(|e| VerifyError::Usage(format!("cannot read {}: {e}", path.display())))?;
    let mut first_seq: Option<u64> = None;
    let mut add_count = 0u64;
    let mut cancel_count = 0u64;
    let mut cancel_by_participant_count = 0u64;
    let mut amend_count = 0u64;
    match scan_reader_with(stream, |frame| {
        if first_seq.is_none() {
            first_seq = Some(frame.seq);
        }
        match frame.command {
            WalCommand::Add { .. } => add_count += 1,
            WalCommand::Cancel { .. } => cancel_count += 1,
            WalCommand::CancelByParticipant { .. } => cancel_by_participant_count += 1,
            WalCommand::Amend { .. } => amend_count += 1,
            WalCommand::EnterOpeningAuction | WalCommand::UncrossOpeningAuction { .. } => {}
        }
        Ok(())
    }) {
        Ok(report) => Ok(InspectSummary {
            path: path.to_path_buf(),
            file_bytes,
            kind: InspectKind::Wal {
                frames: report.frame_count,
                first_seq,
                last_seq: report.last_seq,
                discarded_trailing_bytes: report.discarded_trailing_bytes,
                add_count,
                cancel_count,
                cancel_by_participant_count,
                amend_count,
            },
        }),
        Err(error) => Err(VerifyError::Corrupt {
            snapshot_ok: None,
            error,
        }),
    }
}

fn print_inspect(summary: &InspectSummary, json: bool) {
    match &summary.kind {
        InspectKind::Wal {
            frames,
            first_seq,
            last_seq,
            discarded_trailing_bytes,
            add_count,
            cancel_count,
            cancel_by_participant_count,
            amend_count,
        } => {
            if json {
                let value = serde_json::json!({
                    "kind": "wal",
                    "verdict": "ok",
                    "path": summary.path.display().to_string(),
                    "bytes": summary.file_bytes,
                    "frames": frames,
                    "first_seq": first_seq,
                    "last_seq": last_seq,
                    "discarded_trailing_bytes": discarded_trailing_bytes,
                    "add_count": add_count,
                    "cancel_count": cancel_count,
                    "cancel_by_participant_count": cancel_by_participant_count,
                    "amend_count": amend_count,
                });
                println!("{value}");
            } else {
                println!(
                    "kind: wal bytes={} frames={frames} first_seq={} last_seq={} discarded={discarded_trailing_bytes} add={add_count} cancel={cancel_count} cancel_by_participant={cancel_by_participant_count} amend={amend_count}",
                    summary.file_bytes,
                    price_or_none(*first_seq),
                    price_or_none(*last_seq),
                );
                println!("verdict: ok");
            }
        }
        InspectKind::Snapshot {
            version,
            last_included_seq,
            next_seq,
            live_orders,
            config,
        } => {
            if json {
                let value = serde_json::json!({
                    "kind": "snapshot",
                    "verdict": "ok",
                    "path": summary.path.display().to_string(),
                    "bytes": summary.file_bytes,
                    "version": version,
                    "last_included_seq": last_included_seq,
                    "next_seq": next_seq,
                    "live_orders": live_orders,
                    "config": {
                        "max_orders": config.max_orders,
                        "grid_len": config.grid_len,
                        "tick_size": config.tick_size,
                        "grid_start_tick": config.grid_start_tick,
                        "default_stp": stp_token(config.default_stp),
                    },
                });
                println!("{value}");
            } else {
                println!(
                    "kind: snapshot version={version} bytes={} last_included_seq={last_included_seq} next_seq={next_seq} live_orders={live_orders} max_orders={} grid_len={} tick_size={} grid_start_tick={} default_stp={}",
                    summary.file_bytes,
                    config.max_orders,
                    config.grid_len,
                    config.tick_size,
                    config.grid_start_tick,
                    stp_token(config.default_stp),
                );
                println!("verdict: ok");
            }
        }
    }
}

fn run_inspect(sub: &ArgMatches) -> ExitCode {
    let path = sub
        .get_one::<PathBuf>("path")
        .expect("the parser requires PATH");
    let json = sub.get_flag("json");
    match inspect(path) {
        Ok(summary) => {
            print_inspect(&summary, json);
            ExitCode::SUCCESS
        }
        Err(VerifyError::Usage(message)) => fail(&message),
        Err(VerifyError::Corrupt { error, .. }) => corrupt(&error),
    }
}

fn run_bench(sub: &ArgMatches) -> ExitCode {
    let seed = *sub.get_one::<u64>("seed").expect("seed has a default");
    let ops = *sub.get_one::<u64>("ops").expect("ops has a default");
    let json = sub.get_flag("json");
    let collect_latency = sub.get_flag("latency");
    if collect_latency {
        match bench_with_latency(seed, ops) {
            Ok((summary, lat)) => {
                print_bench(seed, ops, &summary, Some(lat), json);
                ExitCode::SUCCESS
            }
            Err(message) => fail(&message),
        }
    } else {
        match bench(seed, ops) {
            Ok(summary) => {
                print_bench(seed, ops, &summary, None, json);
                ExitCode::SUCCESS
            }
            Err(message) => fail(&message),
        }
    }
}

fn run_completions(sub: &ArgMatches) -> ExitCode {
    let raw = sub
        .get_one::<String>("shell")
        .expect("the parser requires SHELL");
    let Ok(shell) = raw.parse::<Shell>() else {
        return fail(&format!(
            "unsupported shell '{raw}'; expected bash, zsh, fish, or powershell"
        ));
    };
    let stdout = io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    match write_completions(shell, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(err) => fail(&format!("cannot write completions: {err}")),
    }
}

/// Parse `args` (including `argv[0]`) and execute the selected `chronicle-cli`
/// subcommand, returning its numeric POSIX exit code without calling
/// `std::process::exit`.
pub fn run_cli_code<I, T>(args: I) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let matches = match parser().try_get_matches_from(args) {
        Ok(matches) => matches,
        Err(err) => {
            let _ = err.print();
            return u8::try_from(err.exit_code()).unwrap_or(2);
        }
    };
    let code = match matches.subcommand() {
        Some(("replay", sub)) => run_replay(sub),
        Some(("verify", sub)) => run_verify(sub),
        Some(("repair", sub)) => run_repair(sub),
        Some(("snapshot", sub)) => run_snapshot(sub),
        Some(("checkpoint", sub)) => run_checkpoint(sub),
        Some(("depth", sub)) => run_depth(sub),
        Some(("diff", sub)) => run_diff(sub),
        Some(("inspect", sub)) => run_inspect(sub),
        Some(("bench", sub)) => run_bench(sub),
        Some(("completions", sub)) => run_completions(sub),
        _ => ExitCode::from(2),
    };
    if code == ExitCode::SUCCESS {
        0
    } else if code == ExitCode::from(1) {
        1
    } else {
        2
    }
}

/// Parse `args` (including `argv[0]`) and execute the selected `chronicle-cli`
/// subcommand, returning its process [`ExitCode`] without calling
/// `std::process::exit`.
pub fn run_cli<I, T>(args: I) -> ExitCode
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    ExitCode::from(run_cli_code(args))
}

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
