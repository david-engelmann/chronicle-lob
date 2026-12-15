//! Snapshot encoding, decoding, and the atomic save protocol
//! (ARCHITECTURE.md sections 10.2 to 10.4). A snapshot is a
//! structural dump of the book: header, generations, free list links,
//! level arrays, and live slot records, closed by a domain separated
//! checksum trailer. Saving follows the five step protocol of
//! section 10.3, so a crash at any point leaves either the old
//! snapshot or the new one whole, and a leftover `.tmp` file is never
//! loaded. Decoding validates in the order of section 10.4, with the
//! checksum last, and no partial state escapes a failed load.

use std::collections::BTreeSet;
#[cfg(unix)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use chronicle_core::{
    BookConfig, BookError, LevelState, LiveOrderState, OrderId, ParticipantId, SessionPhase, Side,
    SnapshotState, StpPolicy,
};

use crate::crc::snapshot_crc;
use crate::error::{SnapshotCorruption, WalError};
use crate::frame::{side_from_byte, stp_to_byte};

/// Snapshot magic bytes, ASCII `CSNP`.
pub const MAGIC: [u8; 4] = *b"CSNP";
/// Base snapshot format version.
pub const VERSION: u16 = 1;
/// Extended snapshot format version carrying `SessionPhase`, iceberg reserve/peak,
/// and split bid/ask level sections.
pub const VERSION_V2: u16 = 2;
/// Snapshot header length in bytes.
pub const HEADER_LEN: usize = 64;
/// Checksum trailer length in bytes.
pub const TRAILER_LEN: usize = 4;

/// One step of the atomic save protocol (section 10.3), reported to
/// the fault-injection save hook in order.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveStep {
    /// The snapshot is encoded into the save buffer.
    Encoded,
    /// The `.tmp` file is fully written.
    TmpWritten,
    /// The `.tmp` file is synced to durable storage.
    TmpSynced,
    /// The `.tmp` file is renamed over the target.
    Renamed,
    /// The parent directory step has run. On Unix the directory is
    /// synced, making the rename durable; on other platforms the
    /// step is a no-op by platform definition (section 10.3).
    DirSynced,
}

/// Whether `state` uses only `CSNP` v1 features (continuous phase, single level array, zero iceberg state).
#[must_use]
pub fn is_v1_compatible(state: &SnapshotState) -> bool {
    state.phase == SessionPhase::Continuous
        && state.ask_levels.is_empty()
        && state.levels.iter().all(|l| l.hidden_qty == 0)
        && state
            .live_orders
            .iter()
            .all(|o| o.hidden_qty == 0 && o.peak_qty == 0)
}

/// The exact encoded length of a snapshot of `state`:
/// v1 (`68 + 8 per slot + 20 per level + 56 per live order`) or
/// v2 (`68 + 8 per slot + 28 per level * (1 or 2) + 72 per live order`).
#[must_use]
pub fn encoded_len(state: &SnapshotState) -> usize {
    let slot_bytes = 4 * state.generations.len() + 4 * state.free_links.len();
    if is_v1_compatible(state) {
        68 + slot_bytes + 20 * state.levels.len() + 56 * state.live_orders.len()
    } else {
        let level_bytes = 28 * (state.levels.len() + state.ask_levels.len());
        68 + slot_bytes + level_bytes + 72 * state.live_orders.len()
    }
}

/// Encode `state` into `out`, clearing any previous content. The
/// buffer is reused across calls, like the WAL writer's.
pub fn encode_snapshot(state: &SnapshotState, out: &mut Vec<u8>) {
    let v1 = is_v1_compatible(state);
    let total = encoded_len(state);
    out.clear();
    out.resize(total, 0);
    out[0..4].copy_from_slice(&MAGIC);
    let version = if v1 { VERSION } else { VERSION_V2 };
    out[4..6].copy_from_slice(&version.to_le_bytes());
    out[6..8].copy_from_slice(&64u16.to_le_bytes());
    let last_included_seq = state.next_seq.saturating_sub(1);
    out[8..16].copy_from_slice(&last_included_seq.to_le_bytes());
    out[16..24].copy_from_slice(&state.next_seq.to_le_bytes());
    let live_count = u32::try_from(state.live_orders.len()).unwrap_or(0);
    out[24..28].copy_from_slice(&live_count.to_le_bytes());
    out[28..32].copy_from_slice(&state.config.max_orders.to_le_bytes());
    out[32..40].copy_from_slice(&state.config.tick_size.to_le_bytes());
    out[40..48].copy_from_slice(&state.config.grid_start_tick.to_le_bytes());
    out[48..52].copy_from_slice(&state.config.grid_len.to_le_bytes());
    out[52..56].copy_from_slice(&u32::from(stp_to_byte(state.config.default_stp)).to_le_bytes());
    out[56..60].copy_from_slice(&state.free_list_head.to_le_bytes());
    if !v1 {
        out[60] = match state.phase {
            SessionPhase::Continuous => 0,
            SessionPhase::OpeningAuction => 1,
        };
        out[61] = u8::from(!state.ask_levels.is_empty());
        // Bytes 62..64 stay zero from resize.
    }
    let mut pos = HEADER_LEN;
    for generation in &state.generations {
        out[pos..pos + 4].copy_from_slice(&generation.to_le_bytes());
        pos += 4;
    }
    for link in &state.free_links {
        out[pos..pos + 4].copy_from_slice(&link.to_le_bytes());
        pos += 4;
    }
    let level_stride = if v1 { 20 } else { 28 };
    for level in state.levels.iter().chain(state.ask_levels.iter()) {
        out[pos..pos + 4].copy_from_slice(&level.head.to_le_bytes());
        out[pos + 4..pos + 8].copy_from_slice(&level.tail.to_le_bytes());
        out[pos + 8..pos + 16].copy_from_slice(&level.qty.to_le_bytes());
        if v1 {
            out[pos + 16..pos + 20].copy_from_slice(&level.count.to_le_bytes());
        } else {
            out[pos + 16..pos + 24].copy_from_slice(&level.hidden_qty.to_le_bytes());
            out[pos + 24..pos + 28].copy_from_slice(&level.count.to_le_bytes());
        }
        pos += level_stride;
    }
    let order_stride = if v1 { 56 } else { 72 };
    for order in &state.live_orders {
        out[pos..pos + 4].copy_from_slice(&order.slot.to_le_bytes());
        out[pos + 4..pos + 8].copy_from_slice(&order.generation.to_le_bytes());
        out[pos + 8..pos + 16].copy_from_slice(&order.order_id.0.to_le_bytes());
        out[pos + 16..pos + 20].copy_from_slice(&order.participant.0.to_le_bytes());
        out[pos + 20..pos + 24].copy_from_slice(&order.price_idx.to_le_bytes());
        out[pos + 24..pos + 32].copy_from_slice(&order.qty.to_le_bytes());
        out[pos + 32] = crate::frame::side_to_byte(order.side);
        out[pos + 33] = 1; // live state byte
        out[pos + 40..pos + 44].copy_from_slice(&order.prev.to_le_bytes());
        out[pos + 44..pos + 48].copy_from_slice(&order.next.to_le_bytes());
        if !v1 {
            out[pos + 56..pos + 64].copy_from_slice(&order.hidden_qty.to_le_bytes());
            out[pos + 64..pos + 72].copy_from_slice(&order.peak_qty.to_le_bytes());
        }
        pos += order_stride;
    }
    debug_assert_eq!(pos, total - TRAILER_LEN);
    let crc = snapshot_crc(&out[..total - TRAILER_LEN]);
    out[total - TRAILER_LEN..total].copy_from_slice(&crc.to_le_bytes());
}

/// Decode and fully validate a snapshot held in memory.
///
/// Validation follows the order of section 10.4: file size against
/// the header arithmetic, magic, version, header length, sequence
/// consistency, configuration compatibility with `expected`, the
/// structural checks (free list exactness, live record consistency),
/// and finally the trailing checksum.
///
/// # Errors
///
/// Returns [`WalError::CorruptSnapshot`] for any structural or
/// checksum failure and [`WalError::SnapshotConfigMismatch`] when a
/// configuration field differs from `expected`.
pub fn decode_snapshot(bytes: &[u8], expected: &BookConfig) -> Result<SnapshotState, WalError> {
    let header = read_header(bytes)?;
    if let Some(err) = config_mismatch(&header.config, expected) {
        return Err(err);
    }
    let max_orders = header.config.max_orders;
    let grid_len = header.config.grid_len;
    // Body sections, in the fixed order of section 10.2.
    let slots = max_orders as usize;
    let mut pos = HEADER_LEN;
    let mut generations = Vec::with_capacity(slots);
    for _ in 0..max_orders {
        let generation = read_u32(bytes, pos);
        if generation == 0 {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "slot generation",
            }));
        }
        generations.push(generation);
        pos += 4;
    }
    let mut free_links = Vec::with_capacity(slots);
    for _ in 0..max_orders {
        free_links.push(read_u32(bytes, pos));
        pos += 4;
    }
    let levels = decode_levels(bytes, &mut pos, grid_len, max_orders, header.version)?;
    let ask_levels = if header.split_levels {
        decode_levels(bytes, &mut pos, grid_len, max_orders, header.version)?
    } else {
        Vec::new()
    };
    let (live_orders, live_seen) =
        decode_live_records(bytes, &mut pos, &header, &generations, &free_links)?;
    validate_free_list(&header, &generations, &free_links, &live_seen)?;
    validate_level_lists(
        &levels,
        &ask_levels,
        &live_orders,
        max_orders,
        grid_len,
        header.phase,
    )?;
    // The checksum is validated last (section 10.4).
    let actual_len = bytes.len();
    let stored_crc = read_u32(bytes, actual_len - TRAILER_LEN);
    let computed_crc = snapshot_crc(&bytes[..actual_len - TRAILER_LEN]);
    if computed_crc != stored_crc {
        return Err(corrupt(SnapshotCorruption::CrcMismatch {
            expected_crc: computed_crc,
            actual_crc: stored_crc,
        }));
    }
    Ok(SnapshotState {
        config: *expected,
        phase: header.phase,
        next_seq: header.next_seq,
        generations,
        free_list_head: header.free_list_head,
        free_links,
        levels,
        ask_levels,
        live_orders,
    })
}

/// A parsed snapshot header: the version, phase, split-levels flag, next sequence,
/// live count, config, and free list head.
struct SnapshotHeader {
    version: u16,
    phase: SessionPhase,
    split_levels: bool,
    next_seq: u64,
    live_count: u32,
    config: BookConfig,
    free_list_head: u32,
}

fn parse_header_flags(bytes: &[u8], version: u16) -> Result<(SessionPhase, bool), WalError> {
    if version == VERSION {
        if read_u32(bytes, 60) != 0 {
            return Err(corrupt(SnapshotCorruption::NonZeroReserved {
                field: "header.reserved",
            }));
        }
        return Ok((SessionPhase::Continuous, false));
    }
    let phase = match bytes[60] {
        0 => SessionPhase::Continuous,
        1 => SessionPhase::OpeningAuction,
        _ => {
            return Err(corrupt(SnapshotCorruption::InvalidField { field: "phase" }));
        }
    };
    let split_levels = match bytes[61] {
        0 => false,
        1 => true,
        _ => {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "split_levels",
            }));
        }
    };
    if bytes[62..64] != [0u8; 2] {
        return Err(corrupt(SnapshotCorruption::NonZeroReserved {
            field: "header.reserved",
        }));
    }
    Ok((phase, split_levels))
}

fn expected_snapshot_len(
    version: u16,
    split_levels: bool,
    max_orders: u32,
    grid_len: u32,
    live_count: u32,
) -> u64 {
    if version == VERSION {
        68u64 + 8 * u64::from(max_orders) + 20 * u64::from(grid_len) + 56 * u64::from(live_count)
    } else {
        let level_arrays = 1 + u64::from(split_levels);
        68u64
            + 8 * u64::from(max_orders)
            + level_arrays * 28 * u64::from(grid_len)
            + 72 * u64::from(live_count)
    }
}

/// Read and validate the 64-byte header: the fixed fields, the
/// size arithmetic against the byte length, and the sequence pair.
fn read_header(bytes: &[u8]) -> Result<SnapshotHeader, WalError> {
    let actual_len = bytes.len();
    if actual_len < HEADER_LEN + TRAILER_LEN {
        return Err(corrupt(SnapshotCorruption::SizeMismatch {
            expected: u64::try_from(HEADER_LEN + TRAILER_LEN).unwrap_or(0),
            actual: u64::try_from(actual_len).unwrap_or(0),
        }));
    }
    if bytes[0..4] != MAGIC {
        return Err(corrupt(SnapshotCorruption::BadMagic));
    }
    let version = read_u16(bytes, 4);
    if version != VERSION && version != VERSION_V2 {
        return Err(corrupt(SnapshotCorruption::BadVersion { found: version }));
    }
    let header_len = read_u16(bytes, 6);
    if header_len != 64 {
        return Err(corrupt(SnapshotCorruption::BadHeaderLen {
            found: header_len,
        }));
    }
    let last_included_seq = read_u64(bytes, 8);
    let next_seq = read_u64(bytes, 16);
    let live_count = read_u32(bytes, 24);
    let max_orders = read_u32(bytes, 28);
    let tick_size = read_u64(bytes, 32);
    let grid_start_tick = read_u64(bytes, 40);
    let grid_len = read_u32(bytes, 48);
    let default_stp_raw = read_u32(bytes, 52);
    let free_list_head = read_u32(bytes, 56);
    let (phase, split_levels) = parse_header_flags(bytes, version)?;
    let expected_len =
        expected_snapshot_len(version, split_levels, max_orders, grid_len, live_count);
    if expected_len != u64::try_from(actual_len).unwrap_or(0) {
        return Err(corrupt(SnapshotCorruption::SizeMismatch {
            expected: expected_len,
            actual: u64::try_from(actual_len).unwrap_or(0),
        }));
    }
    if last_included_seq.checked_add(1) != Some(next_seq) {
        return Err(corrupt(SnapshotCorruption::NextSeqMismatch {
            last_included_seq,
            next_seq,
        }));
    }
    let default_stp = match default_stp_raw {
        0 => StpPolicy::CancelIncoming,
        1 => StpPolicy::CancelResting,
        2 => StpPolicy::CancelBoth,
        _ => {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "default_stp",
            }));
        }
    };
    let config = BookConfig {
        max_orders,
        grid_len,
        tick_size,
        grid_start_tick,
        default_stp,
    };
    config.validate().map_err(|err| match err {
        BookError::InvalidConfig { field, .. } => {
            corrupt(SnapshotCorruption::InvalidField { field })
        }
        _ => corrupt(SnapshotCorruption::InvalidField { field: "config" }),
    })?;
    if live_count > max_orders {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live_order_count",
        }));
    }
    Ok(SnapshotHeader {
        version,
        phase,
        split_levels,
        next_seq,
        live_count,
        config,
        free_list_head,
    })
}

/// Decode the level section. Each level's list ends must be NIL
/// or name a slot.
fn decode_levels(
    bytes: &[u8],
    pos: &mut usize,
    grid_len: u32,
    max_orders: u32,
    version: u16,
) -> Result<Vec<LevelState>, WalError> {
    let mut levels = Vec::with_capacity(grid_len as usize);
    let stride = if version == VERSION { 20 } else { 28 };
    for _ in 0..grid_len {
        let head = read_u32(bytes, *pos);
        let tail = read_u32(bytes, *pos + 4);
        if (head != u32::MAX && head >= max_orders) || (tail != u32::MAX && tail >= max_orders) {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "level list end",
            }));
        }
        let (hidden_qty, count) = if version == VERSION {
            (0, read_u32(bytes, *pos + 16))
        } else {
            (read_u64(bytes, *pos + 16), read_u32(bytes, *pos + 24))
        };
        levels.push(LevelState {
            head,
            tail,
            qty: read_u64(bytes, *pos + 8),
            hidden_qty,
            count,
        });
        *pos += stride;
    }
    Ok(levels)
}

/// Decode and validate the live record section, returning the
/// records and which slots they mark live. Records are ascending
/// by slot, each agrees with its slot's persisted generation, and
/// each carries a NIL free link.
fn decode_live_records(
    bytes: &[u8],
    pos: &mut usize,
    header: &SnapshotHeader,
    generations: &[u32],
    free_links: &[u32],
) -> Result<(Vec<LiveOrderState>, Vec<bool>), WalError> {
    let max_orders = header.config.max_orders;
    let mut live_orders = Vec::with_capacity(header.live_count as usize);
    let mut live_seen = vec![false; max_orders as usize];
    let mut seen_order_ids = BTreeSet::new();
    let mut previous_slot: Option<u32> = None;
    let stride = if header.version == VERSION { 56 } else { 72 };
    for _ in 0..header.live_count {
        let rec = decode_one_live_record(
            bytes,
            *pos,
            header,
            generations,
            free_links,
            &mut seen_order_ids,
            previous_slot,
        )?;
        live_seen[rec.slot as usize] = true;
        previous_slot = Some(rec.slot);
        live_orders.push(rec);
        *pos += stride;
    }
    Ok((live_orders, live_seen))
}

fn decode_one_live_record(
    bytes: &[u8],
    at: usize,
    header: &SnapshotHeader,
    generations: &[u32],
    free_links: &[u32],
    seen_order_ids: &mut BTreeSet<u64>,
    previous_slot: Option<u32>,
) -> Result<LiveOrderState, WalError> {
    let max_orders = header.config.max_orders;
    let grid_len = header.config.grid_len;
    let slot = read_u32(bytes, at);
    let generation = read_u32(bytes, at + 4);
    let order_id = read_u64(bytes, at + 8);
    let participant = read_u32(bytes, at + 16);
    let price_idx = read_u32(bytes, at + 20);
    let qty = read_u64(bytes, at + 24);
    let side_byte = bytes[at + 32];
    let state_byte = bytes[at + 33];
    if bytes[at + 34..at + 40] != [0u8; 6] {
        return Err(corrupt(SnapshotCorruption::NonZeroReserved {
            field: "live record padding",
        }));
    }
    let prev = read_u32(bytes, at + 40);
    let next = read_u32(bytes, at + 44);
    if bytes[at + 48..at + 56] != [0u8; 8] {
        return Err(corrupt(SnapshotCorruption::NonZeroReserved {
            field: "live record reserved",
        }));
    }
    if slot >= max_orders {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record slot",
        }));
    }
    if let Some(previous) = previous_slot
        && slot <= previous
    {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record order",
        }));
    }
    if order_id == 0 {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record order_id",
        }));
    }
    if !seen_order_ids.insert(order_id) {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record duplicate order_id",
        }));
    }
    if qty == 0 {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record qty",
        }));
    }
    if (prev != u32::MAX && prev >= max_orders) || (next != u32::MAX && next >= max_orders) {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record neighbour link",
        }));
    }
    if generation != generations[slot as usize] {
        return Err(corrupt(SnapshotCorruption::GenerationMismatch { slot }));
    }
    if free_links[slot as usize] != u32::MAX {
        return Err(corrupt(SnapshotCorruption::LiveSlotLinkNotNil { slot }));
    }
    let side = side_from_byte(side_byte).ok_or_else(|| {
        corrupt(SnapshotCorruption::InvalidField {
            field: "live record side",
        })
    })?;
    if state_byte != 1 {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record state",
        }));
    }
    if price_idx >= grid_len || (header.config.grid_start_tick == 0 && price_idx == 0) {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record price",
        }));
    }
    let (hidden_qty, peak_qty) = if header.version == VERSION {
        (0, 0)
    } else {
        (read_u64(bytes, at + 56), read_u64(bytes, at + 64))
    };
    if peak_qty == 0 && hidden_qty > 0 {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "live record hidden_qty",
        }));
    }
    Ok(LiveOrderState {
        slot,
        generation,
        order_id: OrderId(order_id),
        participant: ParticipantId(participant),
        price_idx,
        qty,
        hidden_qty,
        peak_qty,
        side,
        prev,
        next,
    })
}

/// Walk the persisted free chain exactly (section 10.4): it
/// visits the free slots, each once, never a live slot, and every
/// remaining non-live slot must be a retired slot (generation at
/// the maximum, link NIL), which is how a snapshot tells free
/// from retired when the format carries no per-slot state section.
fn validate_free_list(
    header: &SnapshotHeader,
    generations: &[u32],
    free_links: &[u32],
    live_seen: &[bool],
) -> Result<(), WalError> {
    let max_orders = header.config.max_orders;
    let mut visited = vec![false; max_orders as usize];
    let mut cursor = header.free_list_head;
    while cursor != u32::MAX {
        if cursor >= max_orders {
            return Err(corrupt(SnapshotCorruption::FreeListInvalid {
                reason: "the chain leaves the slot range",
            }));
        }
        if live_seen[cursor as usize] {
            return Err(corrupt(SnapshotCorruption::FreeListInvalid {
                reason: "the chain visits a live slot",
            }));
        }
        if visited[cursor as usize] {
            return Err(corrupt(SnapshotCorruption::FreeListInvalid {
                reason: "the chain cycles",
            }));
        }
        visited[cursor as usize] = true;
        cursor = free_links[cursor as usize];
    }
    for slot in 0..max_orders {
        let s = slot as usize;
        if !live_seen[s] && !visited[s] {
            if generations[s] != u32::MAX {
                return Err(corrupt(SnapshotCorruption::FreeListInvalid {
                    reason: "a free slot is missing from the chain",
                }));
            }
            if free_links[s] != u32::MAX {
                return Err(corrupt(SnapshotCorruption::FreeListInvalid {
                    reason: "a retired slot carries a link",
                }));
            }
        }
    }
    Ok(())
}

/// Walk and validate one non-empty persisted price level list,
/// returning the side of its orders.
fn walk_decoded_level(
    level_idx: u32,
    level: &LevelState,
    live_orders: &[LiveOrderState],
    record_by_slot: &[Option<usize>],
    visited: &mut [bool],
) -> Result<Side, WalError> {
    if level.head == u32::MAX || level.tail == u32::MAX {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "level list end",
        }));
    }
    let mut cursor = level.head;
    let mut expected_prev = u32::MAX;
    let mut walked_count = 0u32;
    let mut walked_qty = 0u64;
    let mut walked_hidden = 0u64;
    let mut level_side: Option<Side> = None;
    while cursor != u32::MAX {
        let Some(rec_idx) = record_by_slot.get(cursor as usize).copied().flatten() else {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "level list slot",
            }));
        };
        if visited[cursor as usize] {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "level list cycle",
            }));
        }
        visited[cursor as usize] = true;
        let record = &live_orders[rec_idx];
        if record.price_idx != level_idx {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "live record price_idx",
            }));
        }
        if record.prev != expected_prev {
            return Err(corrupt(SnapshotCorruption::InvalidField {
                field: "level list prev link",
            }));
        }
        match level_side {
            None => level_side = Some(record.side),
            Some(existing) if existing != record.side => {
                return Err(corrupt(SnapshotCorruption::InvalidField {
                    field: "level mixed sides",
                }));
            }
            Some(_) => {}
        }
        walked_count += 1;
        walked_qty = walked_qty.checked_add(record.qty).ok_or_else(|| {
            corrupt(SnapshotCorruption::InvalidField {
                field: "level qty overflow",
            })
        })?;
        walked_hidden = walked_hidden
            .checked_add(record.hidden_qty)
            .ok_or_else(|| {
                corrupt(SnapshotCorruption::InvalidField {
                    field: "level hidden_qty overflow",
                })
            })?;
        expected_prev = cursor;
        cursor = record.next;
    }
    if level.tail != expected_prev {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "level tail",
        }));
    }
    if level.count != walked_count {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "level count",
        }));
    }
    if level.qty != walked_qty || level.hidden_qty != walked_hidden {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "level qty",
        }));
    }
    Ok(level_side.unwrap_or(Side::Bid))
}

/// Validate per-level doubly-linked lists, aggregates, single-side
/// membership, live-order reachability, and (in `Continuous`) uncrossed bounds.
fn validate_level_lists(
    levels: &[LevelState],
    ask_levels: &[LevelState],
    live_orders: &[LiveOrderState],
    max_orders: u32,
    grid_len: u32,
    phase: SessionPhase,
) -> Result<(), WalError> {
    let slots = max_orders as usize;
    let mut record_by_slot: Vec<Option<usize>> = vec![None; slots];
    for (idx, record) in live_orders.iter().enumerate() {
        record_by_slot[record.slot as usize] = Some(idx);
    }
    let mut visited = vec![false; slots];
    let mut total_walked = 0usize;
    let mut best_bid_idx: Option<u32> = None;
    let mut best_ask_idx: Option<u32> = None;

    if ask_levels.is_empty() {
        for level_idx in 0..grid_len {
            let level = &levels[level_idx as usize];
            if level.count == 0 {
                if level.head != u32::MAX
                    || level.tail != u32::MAX
                    || level.qty != 0
                    || level.hidden_qty != 0
                {
                    return Err(corrupt(SnapshotCorruption::InvalidField {
                        field: "empty level state",
                    }));
                }
                continue;
            }
            let side =
                walk_decoded_level(level_idx, level, live_orders, &record_by_slot, &mut visited)?;
            match side {
                Side::Bid => best_bid_idx = Some(level_idx),
                Side::Ask => {
                    if best_ask_idx.is_none() {
                        best_ask_idx = Some(level_idx);
                    }
                }
            }
            total_walked += level.count as usize;
        }
    } else {
        for (expected_side, slice) in [(Side::Bid, levels), (Side::Ask, ask_levels)] {
            for level_idx in 0..grid_len {
                let level = &slice[level_idx as usize];
                if level.count == 0 {
                    if level.head != u32::MAX
                        || level.tail != u32::MAX
                        || level.qty != 0
                        || level.hidden_qty != 0
                    {
                        return Err(corrupt(SnapshotCorruption::InvalidField {
                            field: "empty level state",
                        }));
                    }
                    continue;
                }
                let side = walk_decoded_level(
                    level_idx,
                    level,
                    live_orders,
                    &record_by_slot,
                    &mut visited,
                )?;
                if side != expected_side {
                    return Err(corrupt(SnapshotCorruption::InvalidField {
                        field: "level mixed sides",
                    }));
                }
                match expected_side {
                    Side::Bid => best_bid_idx = Some(level_idx),
                    Side::Ask => {
                        if best_ask_idx.is_none() {
                            best_ask_idx = Some(level_idx);
                        }
                    }
                }
                total_walked += level.count as usize;
            }
        }
    }

    if total_walked != live_orders.len() {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "orphan live record",
        }));
    }
    if phase == SessionPhase::Continuous
        && let (Some(bid_idx), Some(ask_idx)) = (best_bid_idx, best_ask_idx)
        && bid_idx >= ask_idx
    {
        return Err(corrupt(SnapshotCorruption::InvalidField {
            field: "crossed book",
        }));
    }
    Ok(())
}

/// Compare a snapshot's configuration against the caller's, field by
/// field, returning the mismatch error for the first field that
/// differs (section 10.4 and INV-SNAP-5). Shared by snapshot decoding
/// and by recovery, which receives an already decoded state.
pub fn config_mismatch(snapshot_config: &BookConfig, book_config: &BookConfig) -> Option<WalError> {
    let fields: [(&'static str, u64, u64); 5] = [
        (
            "max_orders",
            u64::from(snapshot_config.max_orders),
            u64::from(book_config.max_orders),
        ),
        (
            "tick_size",
            snapshot_config.tick_size,
            book_config.tick_size,
        ),
        (
            "grid_start_tick",
            snapshot_config.grid_start_tick,
            book_config.grid_start_tick,
        ),
        (
            "grid_len",
            u64::from(snapshot_config.grid_len),
            u64::from(book_config.grid_len),
        ),
        (
            "default_stp",
            u64::from(stp_to_byte(snapshot_config.default_stp)),
            u64::from(stp_to_byte(book_config.default_stp)),
        ),
    ];
    for (field, snapshot_value, book_value) in fields {
        if snapshot_value != book_value {
            return Some(WalError::SnapshotConfigMismatch {
                field,
                snapshot_value,
                book_value,
            });
        }
    }
    None
}

/// Shorthand for a corruption error.
const fn corrupt(detail: SnapshotCorruption) -> WalError {
    WalError::CorruptSnapshot { detail }
}

/// Little-endian u16 at byte `at`; the caller guarantees the width.
fn read_u16(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(
        bytes[at..at + 2]
            .try_into()
            .expect("caller guarantees two bytes"),
    )
}

/// Little-endian u32 at byte `at`; the caller guarantees the width.
fn read_u32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(
        bytes[at..at + 4]
            .try_into()
            .expect("caller guarantees four bytes"),
    )
}

/// Little-endian u64 at byte `at`; the caller guarantees the width.
fn read_u64(bytes: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(
        bytes[at..at + 8]
            .try_into()
            .expect("caller guarantees eight bytes"),
    )
}

/// The `.tmp` sibling path used by the save protocol.
fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// Save a snapshot atomically (the protocol of section 10.3): encode,
/// write the `.tmp` sibling, sync it, rename it over the target,
/// then run the parent directory step.
///
/// Callers that save repeatedly can reuse one buffer across saves
/// with [`save_snapshot_with_buffer`].
///
/// # Examples
///
/// ```
/// use chronicle_core::{Book, BookConfig, StpPolicy};
/// use chronicle_wal::{load_snapshot, save_snapshot};
///
/// let config = BookConfig {
///     max_orders: 16,
///     grid_len: 640,
///     tick_size: 1,
///     grid_start_tick: 1,
///     default_stp: StpPolicy::CancelIncoming,
/// };
/// let book = Book::new(config).unwrap();
/// let state = book.capture_snapshot_state();
/// let path = std::env::temp_dir().join("chronicle-wal-save-snapshot-doctest.bin");
/// save_snapshot(&path, &state).unwrap();
/// let loaded = load_snapshot(&path, &config).unwrap();
/// assert_eq!(loaded, state);
/// std::fs::remove_file(&path).unwrap();
/// ```
///
/// # Errors
///
/// Returns [`WalError::Io`] when any step fails.
pub fn save_snapshot(path: &Path, state: &SnapshotState) -> Result<(), WalError> {
    let mut buffer = Vec::with_capacity(encoded_len(state));
    save_snapshot_with_buffer(path, state, &mut buffer)
}

/// Save a snapshot atomically using a caller-owned `buffer` that is
/// reused across saves without reallocating once warmed (INV-ALLOC-3).
///
/// # Errors
///
/// Returns [`WalError::Io`] when any filesystem step fails.
pub fn save_snapshot_with_buffer(
    path: &Path,
    state: &SnapshotState,
    buffer: &mut Vec<u8>,
) -> Result<(), WalError> {
    save_snapshot_inner(path, state, buffer, &mut |_| true)
}

/// [`save_snapshot`] with a fault-injection hook called after each
/// protocol step.
///
/// Returning `false` from the hook stops the save at that point,
/// exactly as a crash would: the function returns success with the
/// filesystem left mid-protocol. Recovery tests drive the crash
/// oracle through this hook (INV-SNAP-2); production callers use
/// [`save_snapshot`] or [`save_snapshot_with_buffer`].
///
/// # Errors
///
/// Returns [`WalError::Io`] when any step fails.
#[doc(hidden)]
pub fn save_snapshot_with_hook(
    path: &Path,
    state: &SnapshotState,
    hook: &mut dyn FnMut(SaveStep) -> bool,
) -> Result<(), WalError> {
    let mut buffer = Vec::with_capacity(encoded_len(state));
    save_snapshot_inner(path, state, &mut buffer, hook)
}

fn save_snapshot_inner(
    path: &Path,
    state: &SnapshotState,
    buffer: &mut Vec<u8>,
    hook: &mut dyn FnMut(SaveStep) -> bool,
) -> Result<(), WalError> {
    encode_snapshot(state, buffer);
    if !hook(SaveStep::Encoded) {
        return Ok(());
    }
    let tmp = tmp_path(path);
    {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)
            .map_err(|e| WalError::io("open snapshot temp file", e))?;
        file.write_all(buffer)
            .map_err(|e| WalError::io("write snapshot temp file", e))?;
        if !hook(SaveStep::TmpWritten) {
            return Ok(());
        }
        file.sync_all()
            .map_err(|e| WalError::io("sync snapshot temp file", e))?;
    }
    if !hook(SaveStep::TmpSynced) {
        return Ok(());
    }
    std::fs::rename(&tmp, path).map_err(|e| WalError::io("rename snapshot into place", e))?;
    if !hook(SaveStep::Renamed) {
        return Ok(());
    }
    // A bare file name has an empty parent, which names the
    // current directory.
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    sync_parent_directory(parent)?;
    hook(SaveStep::DirSynced);
    Ok(())
}

/// Make the rename durable by syncing the parent directory.
///
/// Unix exposes a directory as a syncable handle, and this step is
/// what makes the rename itself survive a crash (section 10.3).
#[cfg(unix)]
fn sync_parent_directory(parent: &Path) -> Result<(), WalError> {
    let dir = File::open(parent).map_err(|e| WalError::io("open snapshot directory", e))?;
    dir.sync_all()
        .map_err(|e| WalError::io("sync snapshot directory", e))
}

/// The non-Unix form of the parent directory step: a no-op by
/// platform definition. Windows offers no operation that syncs a
/// directory, and opening one as a file fails there, so the
/// rename's durability rests on the filesystem's own metadata
/// journal. That is the per-platform contract of section 10.3.
#[cfg(not(unix))]
fn sync_parent_directory(_parent: &Path) -> Result<(), WalError> {
    Ok(())
}

/// Load and validate the snapshot at `path` for a book configured by
/// `expected`. A leftover `.tmp` sibling is never consulted.
///
/// # Errors
///
/// Returns [`WalError::Io`] when the file cannot be read, and the
/// validation errors of [`decode_snapshot`].
pub fn load_snapshot(path: &Path, expected: &BookConfig) -> Result<SnapshotState, WalError> {
    let bytes = std::fs::read(path).map_err(|e| WalError::io("read snapshot file", e))?;
    decode_snapshot(&bytes, expected)
}

/// Read the book configuration a snapshot was written with.
///
/// The configuration comes from the header alone. This is the
/// bootstrap a caller needs before [`decode_snapshot`], which
/// validates the file against an expected configuration: read the
/// configuration here, then decode against it. Header validation
/// (size arithmetic, magic, version, header length, sequence
/// continuity) runs exactly as in a full decode; the body and the
/// trailing checksum are not examined.
///
/// # Errors
///
/// Returns the header validation errors of [`decode_snapshot`].
pub fn snapshot_config(bytes: &[u8]) -> Result<BookConfig, WalError> {
    Ok(read_header(bytes)?.config)
}

#[cfg(test)]
mod tests {
    use chronicle_core::{
        Book, EventBuffer, LevelState, LiveOrderState, OrderId, OrderType, ParticipantId, Side,
        StpPolicy,
    };

    use super::*;
    use crate::error::SnapshotCorruption;

    fn test_config() -> BookConfig {
        BookConfig {
            max_orders: 16,
            grid_len: 640,
            tick_size: 1,
            grid_start_tick: 1,
            default_stp: StpPolicy::CancelIncoming,
        }
    }

    /// A unique scratch directory under the system temp dir.
    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("chronicle-wal-test-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    fn hand_state() -> SnapshotState {
        let mut levels = vec![
            LevelState {
                head: u32::MAX,
                tail: u32::MAX,
                qty: 0,
                hidden_qty: 0,
                count: 0,
            };
            64
        ];
        levels[5] = LevelState {
            head: 0,
            tail: 0,
            qty: 9,
            hidden_qty: 0,
            count: 1,
        };
        SnapshotState {
            config: BookConfig {
                max_orders: 2,
                grid_len: 64,
                tick_size: 1,
                grid_start_tick: 1,
                default_stp: StpPolicy::CancelResting,
            },
            phase: SessionPhase::Continuous,
            next_seq: 7,
            generations: vec![3, 1],
            free_list_head: 1,
            free_links: vec![u32::MAX, u32::MAX],
            levels,
            ask_levels: Vec::new(),
            live_orders: vec![LiveOrderState {
                slot: 0,
                generation: 3,
                order_id: OrderId(11),
                participant: ParticipantId(4),
                price_idx: 5,
                qty: 9,
                hidden_qty: 0,
                peak_qty: 0,
                side: Side::Bid,
                prev: u32::MAX,
                next: u32::MAX,
            }],
        }
    }

    #[test]
    fn snapshot_layout_golden() {
        // INV-SNAP-1: header fields, body sections, and the trailer
        // land at the exact offsets of section 10.2, and the total
        // size matches the section 10.2 formula.
        let state = hand_state();
        let mut out = Vec::new();
        encode_snapshot(&state, &mut out);
        assert_eq!(out.len(), 68 + 8 * 2 + 20 * 64 + 56);
        assert_eq!(&out[0..4], b"CSNP");
        assert_eq!(&out[4..6], &1u16.to_le_bytes());
        assert_eq!(&out[6..8], &64u16.to_le_bytes());
        assert_eq!(&out[8..16], &6u64.to_le_bytes(), "last_included_seq");
        assert_eq!(&out[16..24], &7u64.to_le_bytes(), "next_seq");
        assert_eq!(&out[24..28], &1u32.to_le_bytes(), "live_order_count");
        assert_eq!(&out[28..32], &2u32.to_le_bytes(), "max_orders");
        assert_eq!(
            &out[52..56],
            &1u32.to_le_bytes(),
            "default_stp cancel resting"
        );
        assert_eq!(&out[56..60], &1u32.to_le_bytes(), "free_list_head");
        assert_eq!(&out[60..64], &[0u8; 4], "reserved");
        // Body: generations, then free links.
        assert_eq!(&out[64..68], &3u32.to_le_bytes());
        assert_eq!(&out[68..72], &1u32.to_le_bytes());
        assert_eq!(&out[72..80], &[0xFFu8; 8], "both links NIL");
        // Level 5 entry starts at 80 + 5 * 20 = 180.
        assert_eq!(&out[180..184], &0u32.to_le_bytes(), "level head");
        assert_eq!(&out[188..196], &9u64.to_le_bytes(), "level qty");
        assert_eq!(&out[196..200], &1u32.to_le_bytes(), "level count");
        // The live record starts at 80 + 64 * 20 = 1360.
        assert_eq!(&out[1360..1364], &0u32.to_le_bytes(), "record slot");
        assert_eq!(&out[1364..1368], &3u32.to_le_bytes(), "record generation");
        assert_eq!(&out[1368..1376], &11u64.to_le_bytes(), "record order id");
        assert_eq!(out[1392], 0, "record side bid");
        assert_eq!(out[1393], 1, "record state live");
        let stored = u32::from_le_bytes([
            out[out.len() - 4],
            out[out.len() - 3],
            out[out.len() - 2],
            out[out.len() - 1],
        ]);
        assert_eq!(stored, snapshot_crc(&out[..out.len() - 4]));
    }

    #[test]
    fn snapshot_encode_decode_roundtrip() {
        let state = hand_state();
        let mut out = Vec::new();
        encode_snapshot(&state, &mut out);
        let decoded = decode_snapshot(&out, &state.config).expect("a written snapshot decodes");
        assert_eq!(decoded, state);
    }

    #[test]
    fn tamper_snapshot_every_header_field() {
        // INV-SNAP-1: flipping any single header byte is a typed
        // error, never a decode and never a panic.
        let state = hand_state();
        let mut out = Vec::new();
        encode_snapshot(&state, &mut out);
        for pos in 0..64 {
            let mut damaged = out.clone();
            damaged[pos] = damaged[pos].wrapping_add(1);
            let err = decode_snapshot(&damaged, &state.config)
                .expect_err(&format!("header byte {pos} flipped"));
            assert!(
                matches!(
                    err,
                    WalError::CorruptSnapshot { .. } | WalError::SnapshotConfigMismatch { .. }
                ),
                "header byte {pos} gave {err:?}"
            );
        }
    }

    #[test]
    fn tamper_snapshot_body_and_trailer() {
        // INV-SNAP-1: body and trailer damage is caught, by the
        // structural checks or by the trailing checksum.
        let state = hand_state();
        let mut out = Vec::new();
        encode_snapshot(&state, &mut out);
        for pos in [64usize, 100, 500, 1365, 1400] {
            let mut damaged = out.clone();
            damaged[pos] = damaged[pos].wrapping_add(1);
            assert!(
                decode_snapshot(&damaged, &state.config).is_err(),
                "body byte {pos} flipped must fail"
            );
        }
        let mut damaged = out.clone();
        let last = damaged.len() - 1;
        damaged[last] = damaged[last].wrapping_add(1);
        let err = decode_snapshot(&damaged, &state.config).expect_err("trailer damaged");
        match err {
            WalError::CorruptSnapshot {
                detail: SnapshotCorruption::CrcMismatch { .. },
            } => {}
            other => panic!("expected a CRC mismatch, got {other:?}"),
        }
    }

    #[test]
    fn fault_snapshot_crash_at_each_step() {
        // INV-SNAP-2: interrupting the save protocol between any two
        // steps leaves a loadable snapshot: the old one before the
        // rename, the new one after it, always whole.
        let dir = scratch("crash-steps");
        let path = dir.join("book.csnp");
        let config = test_config();
        let old_state = Book::new(config).expect("book").capture_snapshot_state();
        save_snapshot(&path, &old_state).expect("initial save");
        let mut new_book = Book::new(config).expect("book");
        {
            let mut storage = Vec::with_capacity(16);
            let mut events = EventBuffer::new(&mut storage);
            new_book
                .add_order(
                    OrderId(1),
                    ParticipantId(1),
                    Side::Bid,
                    OrderType::Limit,
                    100,
                    5,
                    None,
                    &mut events,
                )
                .expect("add");
        }
        let new_state = new_book.capture_snapshot_state();
        for stop in [
            SaveStep::Encoded,
            SaveStep::TmpWritten,
            SaveStep::TmpSynced,
            SaveStep::Renamed,
            SaveStep::DirSynced,
        ] {
            save_snapshot(&path, &old_state).expect("reset to the old snapshot");
            save_snapshot_with_hook(&path, &new_state, &mut |step| step != stop)
                .expect("interrupted save is not an error");
            let loaded = load_snapshot(&path, &config).expect("load after interruption");
            let expected = if matches!(stop, SaveStep::Renamed | SaveStep::DirSynced) {
                &new_state
            } else {
                &old_state
            };
            assert_eq!(&loaded, expected, "interrupted after {stop:?}");
        }
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn snapshot_loader_ignores_tmp_file() {
        // INV-SNAP-2: a leftover .tmp is never loaded, however valid
        // or invalid its content.
        let dir = scratch("tmp-ignore");
        let path = dir.join("book.csnp");
        let config = test_config();
        let state = Book::new(config).expect("book").capture_snapshot_state();
        save_snapshot(&path, &state).expect("save");
        let mut tmp_name = path.as_os_str().to_owned();
        tmp_name.push(".tmp");
        std::fs::write(&tmp_name, b"garbage, not a snapshot").expect("plant tmp file");
        let loaded = load_snapshot(&path, &config).expect("the real snapshot loads");
        assert_eq!(loaded, state);
        // With no target at all, a lone .tmp does not become a load.
        std::fs::remove_file(&path).expect("remove target");
        let err = load_snapshot(&path, &config).expect_err("no target, only a tmp");
        assert!(matches!(err, WalError::Io { .. }), "got {err:?}");
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn snapshot_save_and_load_accept_bare_file_name() {
        // A bare file name has an
        // empty parent, which names the current directory. Save
        // normalises it instead of failing to open the parent, and
        // the round trip works exactly as with an explicit parent.
        let state = hand_state();
        let path = PathBuf::from(format!(
            "chronicle-wal-bare-name-{}.snapshot",
            std::process::id()
        ));
        save_snapshot(&path, &state).expect("save under a bare file name");
        let loaded = load_snapshot(&path, &state.config).expect("load under a bare file name");
        assert_eq!(loaded, state);
        std::fs::remove_file(&path).expect("remove the bare-name snapshot");
    }

    #[test]
    fn snapshot_config_mismatch_names_field() {
        // INV-SNAP-5: each configuration field, varied in turn, is
        // named by the mismatch error together with both values.
        let state = hand_state();
        let mut out = Vec::new();
        encode_snapshot(&state, &mut out);
        let cases: [(&str, BookConfig); 5] = [
            (
                "max_orders",
                BookConfig {
                    max_orders: 4,
                    ..state.config
                },
            ),
            (
                "tick_size",
                BookConfig {
                    tick_size: 2,
                    ..state.config
                },
            ),
            (
                "grid_start_tick",
                BookConfig {
                    grid_start_tick: 9,
                    ..state.config
                },
            ),
            (
                "grid_len",
                BookConfig {
                    grid_len: 128,
                    ..state.config
                },
            ),
            (
                "default_stp",
                BookConfig {
                    default_stp: StpPolicy::CancelBoth,
                    ..state.config
                },
            ),
        ];
        for (field, expected_config) in cases {
            let err =
                decode_snapshot(&out, &expected_config).expect_err(&format!("{field} differs"));
            match err {
                WalError::SnapshotConfigMismatch { field: named, .. } => {
                    assert_eq!(named, field);
                }
                other => panic!("expected a config mismatch on {field}, got {other:?}"),
            }
        }
    }

    #[test]
    fn snapshot_restore_preserves_generations() {
        // INV-SNAP-4: generations survive the round trip exactly, so
        // a stale pre-snapshot handle stays rejected and the restored
        // book allocates and emits exactly like the original.
        let config = test_config();
        let mut book = Book::new(config).expect("book");
        let run = |book: &mut Book,
                   f: &dyn Fn(
            &mut Book,
            &mut EventBuffer<'_>,
        ) -> Result<usize, chronicle_core::BookError>| {
            let mut storage = Vec::with_capacity(64);
            let mut events = EventBuffer::new(&mut storage);
            f(book, &mut events).expect("command");
        };
        run(&mut book, &|b, e| {
            b.add_order(
                OrderId(1),
                ParticipantId(1),
                Side::Bid,
                OrderType::Limit,
                100,
                5,
                None,
                e,
            )
        });
        run(&mut book, &|b, e| b.cancel_order(OrderId(1), e));
        run(&mut book, &|b, e| {
            b.add_order(
                OrderId(2),
                ParticipantId(1),
                Side::Bid,
                OrderType::Limit,
                100,
                5,
                None,
                e,
            )
        });
        let state = book.capture_snapshot_state();
        assert_eq!(state.live_orders[0].generation, 2, "slot 0 was reused once");
        let mut bytes = Vec::new();
        encode_snapshot(&state, &mut bytes);
        let decoded = decode_snapshot(&bytes, &config).expect("decode");
        let mut restored = Book::from_snapshot_state(decoded).expect("restore");
        assert_eq!(restored.capture_snapshot_state(), state);
        // Both books take the same next commands identically.
        let script = |book: &mut Book| -> SnapshotState {
            let mut storage = Vec::with_capacity(64);
            {
                let mut events = EventBuffer::new(&mut storage);
                book.add_order(
                    OrderId(3),
                    ParticipantId(2),
                    Side::Ask,
                    OrderType::Limit,
                    101,
                    5,
                    None,
                    &mut events,
                )
                .expect("add");
            }
            book.capture_snapshot_state()
        };
        assert_eq!(script(&mut restored), script(&mut book));
    }

    #[test]
    fn snapshot_save_reuses_buffer() {
        // INV-ALLOC-3 (snapshot half): save_snapshot_with_buffer
        // warms its buffer to the encoded snapshot size and reuses
        // it across saves without growing.
        let dir = scratch("buffer-reuse");
        let path = dir.join("book.csnp");
        let state = hand_state();
        let mut buffer = Vec::new();
        save_snapshot_with_buffer(&path, &state, &mut buffer).expect("warm save");
        let warmed = buffer.capacity();
        assert!(warmed >= encoded_len(&state));
        for _ in 0..20 {
            save_snapshot_with_buffer(&path, &state, &mut buffer).expect("steady save");
            assert_eq!(buffer.capacity(), warmed);
        }
        let loaded = load_snapshot(&path, &state.config).expect("load");
        assert_eq!(loaded, state);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn encode_snapshot_zero_next_seq_never_panics() {
        let mut state = hand_state();
        state.next_seq = 0;
        let mut out = Vec::new();
        encode_snapshot(&state, &mut out);
        let err = decode_snapshot(&out, &state.config).expect_err("next_seq 0 must fail decode");
        assert!(matches!(
            err,
            WalError::CorruptSnapshot {
                detail: SnapshotCorruption::NextSeqMismatch {
                    last_included_seq: 0,
                    next_seq: 0
                }
            }
        ));
    }

    #[test]
    fn snapshot_v1_backcompat_and_v2_roundtrip() {
        let config = BookConfig {
            max_orders: 16,
            grid_len: 64,
            tick_size: 1,
            grid_start_tick: 1,
            default_stp: StpPolicy::CancelIncoming,
        };
        // Continuous non-iceberg book encodes as CSNP v1 for backwards compatibility.
        let mut book_v1 = Book::new(config).expect("book");
        let mut storage = Vec::with_capacity(64);
        {
            let mut ev = EventBuffer::new(&mut storage);
            book_v1
                .add_order(
                    OrderId(1),
                    ParticipantId(1),
                    Side::Bid,
                    OrderType::Limit,
                    10,
                    5,
                    None,
                    &mut ev,
                )
                .expect("add");
        }
        let mut bytes_v1 = Vec::new();
        encode_snapshot(&book_v1.capture_snapshot_state(), &mut bytes_v1);
        assert_eq!(u16::from_le_bytes([bytes_v1[4], bytes_v1[5]]), VERSION);
        let restored_v1 = Book::from_snapshot_state(decode_snapshot(&bytes_v1, &config).unwrap())
            .expect("restore v1");
        assert_eq!(
            restored_v1.capture_snapshot_state(),
            book_v1.capture_snapshot_state()
        );

        // OpeningAuction + crossed quotes + Iceberg reserve encodes as CSNP v2 and round-trips.
        let mut book_v2 = Book::new(config).expect("book");
        storage.clear();
        {
            let mut ev = EventBuffer::new(&mut storage);
            book_v2.enter_opening_auction(&mut ev).expect("enter");
            ev.clear();
            book_v2
                .add_order(
                    OrderId(2),
                    ParticipantId(1),
                    Side::Bid,
                    OrderType::Iceberg { display_qty: 4 },
                    15,
                    11,
                    None,
                    &mut ev,
                )
                .expect("bid iceberg");
            ev.clear();
            book_v2
                .add_order(
                    OrderId(3),
                    ParticipantId(2),
                    Side::Ask,
                    OrderType::Limit,
                    12,
                    6,
                    None,
                    &mut ev,
                )
                .expect("crossed ask");
        }
        let state_v2 = book_v2.capture_snapshot_state();
        let mut bytes_v2 = Vec::new();
        encode_snapshot(&state_v2, &mut bytes_v2);
        assert_eq!(u16::from_le_bytes([bytes_v2[4], bytes_v2[5]]), VERSION_V2);
        let restored_v2 = Book::from_snapshot_state(decode_snapshot(&bytes_v2, &config).unwrap())
            .expect("restore v2");
        assert_eq!(restored_v2.capture_snapshot_state(), state_v2);
    }
}
