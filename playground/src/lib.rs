#![forbid(unsafe_code)]
#![allow(clippy::missing_errors_doc, clippy::missing_panics_doc)]

use std::fmt::Write as _;

use chronicle_core::{
    Book, BookConfig, CancelReason, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderType,
    ParticipantId, Side, SnapshotState, StpPolicy,
};
use chronicle_wal::{WalCommand, encode_frame, encode_snapshot, recover, scan_log};
use wasm_bindgen::prelude::*;

const GRID_START: u64 = 100;
const GRID_LEN: u32 = 8192;
const MAX_ORDERS: u32 = 64;
const FRAME_ADD_LEN: usize = 72;
const FRAME_CANCEL_LEN: usize = 48;
const FRAME_MASS_CANCEL_LEN: usize = 48;
const FRAME_AMEND_LEN: usize = 64;

const fn default_config() -> BookConfig {
    BookConfig {
        max_orders: MAX_ORDERS,
        grid_len: GRID_LEN,
        tick_size: 1,
        grid_start_tick: GRID_START,
        default_stp: StpPolicy::CancelIncoming,
    }
}

fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('"');
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn parse_side(raw: &str) -> Result<Side, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "bid" => Ok(Side::Bid),
        "ask" => Ok(Side::Ask),
        _ => Err(format!("invalid side '{raw}'; expected bid or ask")),
    }
}

fn parse_order_type(raw: &str) -> Result<OrderType, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "limit" => Ok(OrderType::Limit),
        "ioc" => Ok(OrderType::Ioc),
        "fok" => Ok(OrderType::Fok),
        "post-only" | "post_only" => Ok(OrderType::PostOnly),
        _ => Err(format!(
            "invalid order_type '{raw}'; expected limit, ioc, fok, or post-only"
        )),
    }
}

fn parse_stp(raw: &str) -> Result<Option<StpPolicy>, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "default" | "none" => Ok(None),
        "cancel-incoming" | "cancel_incoming" => Ok(Some(StpPolicy::CancelIncoming)),
        "cancel-resting" | "cancel_resting" => Ok(Some(StpPolicy::CancelResting)),
        "cancel-both" | "cancel_both" => Ok(Some(StpPolicy::CancelBoth)),
        _ => Err(format!("invalid stp '{raw}'")),
    }
}

fn format_event(event: &ExecutionEvent) -> String {
    match event {
        ExecutionEvent::Accepted { seq, order_id } => {
            format!("{seq} accepted order={}", order_id.0)
        }
        ExecutionEvent::Trade {
            seq,
            maker_order_id,
            taker_order_id,
            price,
            qty,
        } => format!(
            "{seq} trade maker={} taker={} price={price} qty={qty}",
            maker_order_id.0, taker_order_id.0
        ),
        ExecutionEvent::Filled { seq, order_id } => format!("{seq} filled order={}", order_id.0),
        ExecutionEvent::Cancelled {
            seq,
            order_id,
            reason,
        } => {
            let reason_str = match reason {
                CancelReason::Requested => "requested",
                CancelReason::ByParticipant => "by-participant",
                CancelReason::SelfTradePrevention => "self-trade-prevention",
            };
            format!("{seq} cancelled order={} reason={reason_str}", order_id.0)
        }
        ExecutionEvent::Amended {
            seq,
            order_id,
            price,
            qty,
        } => format!("{seq} amended order={} price={price} qty={qty}", order_id.0),
        ExecutionEvent::Expired {
            seq,
            order_id,
            remaining_qty,
        } => format!(
            "{seq} expired order={} remaining={remaining_qty}",
            order_id.0
        ),
        ExecutionEvent::SelfTradePrevented { seq, order_id } => {
            format!("{seq} self-trade-prevented order={}", order_id.0)
        }
        ExecutionEvent::IcebergReplenished {
            seq,
            order_id,
            visible_qty,
            hidden_qty,
        } => format!(
            "{seq} iceberg-replenished order={} visible={visible_qty} hidden={hidden_qty}",
            order_id.0
        ),
        ExecutionEvent::PhaseChanged { seq, phase } => {
            format!("{seq} phase-changed phase={phase:?}")
        }
        ExecutionEvent::AuctionUncrossed {
            seq,
            clearing_price,
            matched_qty,
        } => format!("{seq} auction-uncrossed price={clearing_price} matched={matched_qty}"),
    }
}

struct Hierarchy3 {
    l0: [u64; 128],
    l1: [u64; 2],
    l2: u64,
}

fn build_hierarchy(book: &Book, side_target: Side) -> Hierarchy3 {
    let mut l0 = [0u64; 128];
    for offset in 0..GRID_LEN {
        let price = GRID_START + u64::from(offset);
        if let Ok(Some((side, _))) = book.level_at(price)
            && side == side_target
        {
            let word = (offset / 64) as usize;
            let bit = offset % 64;
            l0[word] |= 1u64 << bit;
        }
    }
    let mut l1 = [0u64; 2];
    for (idx, word) in l0.iter().enumerate() {
        if *word != 0 {
            l1[idx / 64] |= 1u64 << (idx % 64);
        }
    }
    let l2 = u64::from(l1[0] != 0) | (u64::from(l1[1] != 0) << 1);
    Hierarchy3 { l0, l1, l2 }
}

fn best_descent_path(h: &Hierarchy3, is_ask: bool) -> Option<(usize, usize, usize, u64)> {
    if h.l2 == 0 {
        return None;
    }
    let l2_bit = if is_ask {
        h.l2.trailing_zeros() as usize
    } else {
        h.l2.ilog2() as usize
    };
    let l1_word = h.l1[l2_bit];
    let l1_bit = if is_ask {
        l1_word.trailing_zeros() as usize
    } else {
        l1_word.ilog2() as usize
    };
    let l0_idx = l2_bit * 64 + l1_bit;
    let l0_word = h.l0[l0_idx];
    let l0_bit = if is_ask {
        l0_word.trailing_zeros() as usize
    } else {
        l0_word.ilog2() as usize
    };
    let price = GRID_START + u64::try_from(l0_idx * 64 + l0_bit).unwrap_or(0);
    Some((l2_bit, l1_bit, l0_idx, price))
}

#[allow(clippy::too_many_arguments)]
fn render_depth_and_l3_side(
    svg: &mut String,
    book: &Book,
    levels: &[DepthLevel],
    max_qty: u64,
    x_origin: usize,
    y_start: usize,
    color: &str,
    label: &str,
) {
    let _ = writeln!(
        svg,
        r#"<text x="{x_origin}" y="{y_lbl}" fill="{color}" font-family="ui-monospace,monospace" font-size="11" font-weight="700">{label}</text>"#,
        y_lbl = y_start - 8
    );
    if levels.is_empty() {
        let _ = writeln!(
            svg,
            r##"<text x="{x_origin}" y="{y_empty}" fill="#8b949e" font-family="ui-monospace,monospace" font-size="11">(empty)</text>"##,
            y_empty = y_start + 16
        );
        return;
    }
    for (idx, level) in levels.iter().enumerate() {
        let y = y_start + idx * 34;
        let scaled =
            usize::try_from((level.total_qty.saturating_mul(360) / max_qty.max(1)).clamp(10, 360))
                .unwrap_or(360);
        let _ = writeln!(
            svg,
            r##"<rect x="{x_origin}" y="{y}" width="360" height="28" rx="4" fill="#161b22" stroke="#30363d"/>"##
        );
        let _ = writeln!(
            svg,
            r#"<rect x="{x_origin}" y="{y}" width="{scaled}" height="28" rx="4" fill="{color}" fill-opacity="0.18" stroke="{color}" stroke-opacity="0.7"/>"#
        );
        let mut fifo_parts = Vec::new();
        if let Ok(iter) = book.orders_at(level.price) {
            for info in iter.take(4) {
                fifo_parts.push(format!("#{}({})", info.order_id.0, info.qty));
            }
            if level.order_count > 4 {
                fifo_parts.push(format!("+{}", level.order_count - 4));
            }
        }
        let fifo_str = fifo_parts.join(" -> ");
        let _ = writeln!(
            svg,
            r##"<text x="{tx}" y="{ty}" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="10.5" font-weight="700">px={price} qty={qty} [{cnt}]</text>"##,
            tx = x_origin + 8,
            ty = y + 12,
            price = level.price,
            qty = level.total_qty,
            cnt = level.order_count
        );
        let _ = writeln!(
            svg,
            r##"<text x="{tx}" y="{ty}" fill="#b1bac4" font-family="ui-monospace,monospace" font-size="9.5">FIFO: {fifo}</text>"##,
            tx = x_origin + 8,
            ty = y + 24,
            fifo = xml_escape(&fifo_str)
        );
    }
}

fn render_l3_book_svg(book: &Book) -> String {
    let mut bid_buf = [DepthLevel {
        price: 0,
        total_qty: 0,
        order_count: 0,
    }; 6];
    let mut ask_buf = [DepthLevel {
        price: 0,
        total_qty: 0,
        order_count: 0,
    }; 6];
    let bid_n = book.depth(Side::Bid, 6, &mut bid_buf);
    let ask_n = book.depth(Side::Ask, 6, &mut ask_buf);
    let max_qty = bid_buf[..bid_n]
        .iter()
        .chain(ask_buf[..ask_n].iter())
        .map(|lvl| lvl.total_qty)
        .max()
        .unwrap_or(1);
    let rows = bid_n.max(ask_n).max(1);
    let height = 56 + rows * 34 + 26;
    let mut svg = String::with_capacity(4096);
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 {height}" width="800" height="{height}">"#
    );
    let _ = writeln!(
        svg,
        r##"<rect x="0" y="0" width="800" height="{height}" rx="8" fill="#0d1117" stroke="#30363d"/>"##
    );
    let best_b = book
        .best_bid()
        .map_or_else(|| "none".into(), |(p, q)| format!("{p}x{q}"));
    let best_a = book
        .best_ask()
        .map_or_else(|| "none".into(), |(p, q)| format!("{p}x{q}"));
    let _ = writeln!(
        svg,
        r##"<text x="16" y="22" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="11.5" font-weight="700">1. L2/L3 FIFO ORDER BOOK · BEST BID={best_b} · BEST ASK={best_a} · LIVE={}</text>"##,
        book.live_order_count()
    );
    render_depth_and_l3_side(
        &mut svg,
        book,
        &bid_buf[..bid_n],
        max_qty,
        16,
        52,
        "#34d399",
        "BIDS (descending best -> deeper + L3 FIFO head->tail)",
    );
    render_depth_and_l3_side(
        &mut svg,
        book,
        &ask_buf[..ask_n],
        max_qty,
        408,
        52,
        "#f87171",
        "ASKS (ascending best -> deeper + L3 FIFO head->tail)",
    );
    svg.push_str("</svg>");
    svg
}

fn render_bitmap_side(svg: &mut String, h: &Hierarchy3, y: usize, is_ask: bool, color: &str) {
    let side_lbl = if is_ask {
        "ASK (min via trailing_zeros)"
    } else {
        "BID (max via ilog2)"
    };
    let path_str = best_descent_path(h, is_ask).map_or_else(
        || "empty".to_string(),
        |(l2b, l1b, l0i, px)| {
            format!("L2[bit {l2b}] -> L1[{l2b}][bit {l1b}] -> L0[{l0i}] = px {px}")
        },
    );
    let _ = writeln!(
        svg,
        r#"<text x="16" y="{y}" fill="{color}" font-family="ui-monospace,monospace" font-size="11" font-weight="700">{side_lbl}: {path}</text>"#,
        path = xml_escape(&path_str)
    );
    let _ = writeln!(
        svg,
        r##"<text x="16" y="{ly}" fill="#b1bac4" font-family="ui-monospace,monospace" font-size="10">L2 root = 0b{:02b} · L1[0] = 0x{:016x} · L1[1] = 0x{:016x}</text>"##,
        h.l2,
        h.l1[0],
        h.l1[1],
        ly = y + 16
    );
    let cell_y = y + 24;
    for (idx, word) in h.l0.iter().enumerate() {
        let x = 16 + idx * 6;
        let active = *word != 0;
        let fill = if active { color } else { "#21262d" };
        let start_px = GRID_START + u64::try_from(idx * 64).unwrap_or(0);
        let _ = writeln!(
            svg,
            r#"<rect x="{x}" y="{cell_y}" width="5" height="14" rx="1" fill="{fill}"><title>L0[{idx}] px={start_px}..{} mask=0x{word:016x}</title></rect>"#,
            start_px + 63
        );
    }
}

fn render_bitmap_svg(book: &Book) -> String {
    let bid_h = build_hierarchy(book, Side::Bid);
    let ask_h = build_hierarchy(book, Side::Ask);
    let mut svg = String::with_capacity(4096);
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 170" width="800" height="170">"#
    );
    let _ = writeln!(
        svg,
        r##"<rect x="0" y="0" width="800" height="170" rx="8" fill="#0d1117" stroke="#30363d"/>"##
    );
    let _ = writeln!(
        svg,
        r##"<text x="16" y="22" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="11.5" font-weight="700">2. 64-ARY 3-LEVEL HIERARCHICAL BITMAPS (grid_len=8192 = 128 L0 words across px {GRID_START}..{})</text>"##,
        GRID_START + u64::from(GRID_LEN) - 1
    );
    render_bitmap_side(&mut svg, &bid_h, 44, false, "#34d399");
    render_bitmap_side(&mut svg, &ask_h, 108, true, "#f87171");
    svg.push_str("</svg>");
    svg
}

#[allow(clippy::too_many_lines)]
fn render_arena_svg(snap: &SnapshotState) -> String {
    let shown_slots = 24usize;
    let mut live_by_slot: [Option<usize>; 24] = [None; 24];
    for (i, lo) in snap.live_orders.iter().enumerate() {
        if (lo.slot as usize) < shown_slots {
            live_by_slot[lo.slot as usize] = Some(i);
        }
    }
    let mut free_chain = Vec::new();
    let mut cur = snap.free_list_head;
    while cur != u32::MAX && free_chain.len() < 8 {
        free_chain.push(cur.to_string());
        cur = *snap.free_links.get(cur as usize).unwrap_or(&u32::MAX);
    }
    if cur != u32::MAX {
        free_chain.push("...".to_string());
    }
    let head_str = if snap.free_list_head == u32::MAX {
        "NIL (full)".to_string()
    } else {
        format!(
            "slot {} -> [{}]",
            snap.free_list_head,
            free_chain.join(" -> ")
        )
    };
    let mut svg = String::with_capacity(4096);
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 198" width="800" height="198">"#
    );
    let _ = writeln!(
        svg,
        r##"<rect x="0" y="0" width="800" height="198" rx="8" fill="#0d1117" stroke="#30363d"/>"##
    );
    let _ = writeln!(
        svg,
        r##"<text x="16" y="22" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="11.5" font-weight="700">3. SOA ARENA (slots 0..23 of {MAX_ORDERS}) · LIFO free_list_head: {head}</text>"##,
        head = xml_escape(&head_str)
    );
    for (slot, maybe_idx) in live_by_slot.iter().enumerate().take(shown_slots) {
        let col = slot % 6;
        let row = slot / 6;
        let x = 16 + col * 129;
        let y = 36 + row * 38;
        let slot_gen = snap.generations.get(slot).copied().unwrap_or(1);
        if let Some(lo_idx) = *maybe_idx {
            let lo = &snap.live_orders[lo_idx];
            let stroke = if lo.side == Side::Bid {
                "#34d399"
            } else {
                "#f87171"
            };
            let next_str = if lo.next == u32::MAX {
                "NIL".to_string()
            } else {
                format!("s{}", lo.next)
            };
            let _ = writeln!(
                svg,
                r##"<rect x="{x}" y="{y}" width="122" height="32" rx="4" fill="#161b22" stroke="{stroke}"/>"##
            );
            let _ = writeln!(
                svg,
                r##"<text x="{tx}" y="{ty}" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="10" font-weight="700">s{slot}:g{slot_gen} #{id}</text>"##,
                tx = x + 6,
                ty = y + 13,
                id = lo.order_id.0
            );
            let _ = writeln!(
                svg,
                r##"<text x="{tx}" y="{ty}" fill="#8b949e" font-family="ui-monospace,monospace" font-size="9.5">q={} nxt={next_str}</text>"##,
                lo.qty,
                tx = x + 6,
                ty = y + 26
            );
        } else {
            let link = snap.free_links.get(slot).copied().unwrap_or(u32::MAX);
            let link_str = if link == u32::MAX {
                "NIL".to_string()
            } else {
                format!("s{link}")
            };
            let _ = writeln!(
                svg,
                r##"<rect x="{x}" y="{y}" width="122" height="32" rx="4" fill="#010409" stroke="#30363d" stroke-dasharray="3 2"/>"##
            );
            let _ = writeln!(
                svg,
                r##"<text x="{tx}" y="{ty}" fill="#8b949e" font-family="ui-monospace,monospace" font-size="10">s{slot}:g{slot_gen} FREE</text>"##,
                tx = x + 6,
                ty = y + 13
            );
            let _ = writeln!(
                svg,
                r##"<text x="{tx}" y="{ty}" fill="#9da7b3" font-family="ui-monospace,monospace" font-size="9.5">free_next={link_str}</text>"##,
                tx = x + 6,
                ty = y + 26
            );
        }
    }
    svg.push_str("</svg>");
    svg
}

fn cwal_frame_len(kind: u8) -> usize {
    match kind {
        1 => FRAME_ADD_LEN,
        2 => FRAME_CANCEL_LEN,
        3 => FRAME_MASS_CANCEL_LEN,
        4 => FRAME_AMEND_LEN,
        _ => 32,
    }
}

fn tagged_cwal_bytes_json(bytes: &[u8]) -> String {
    let mut parts = Vec::with_capacity(bytes.len());
    let mut pos = 0usize;
    let mut frame_idx = 0usize;
    while pos < bytes.len() {
        let remaining = bytes.len() - pos;
        let payload_len = bytes
            .get(pos + 16..pos + 20)
            .and_then(|s| <[u8; 4]>::try_from(s).ok())
            .map(|arr| u32::from_le_bytes(arr) as usize)
            .filter(|&len| len <= 4096);
        let kind = bytes.get(pos + 20).copied().unwrap_or(1);
        let expected_len = payload_len.map_or_else(|| cwal_frame_len(kind), |l| 32 + l);
        let take = remaining.min(expected_len);
        for rel in 0..take {
            let field = match rel {
                0..=3 => "magic",
                4..=5 => "ver",
                6..=7 => "hdr",
                8..=15 => "seq",
                16..=19 => "len",
                20 => "kind",
                21..=27 => "rsv",
                28..=31 => "crc",
                _ => "pay",
            };
            parts.push(format!(
                r#"{{"off":{},"b":{},"f":"{field}","fi":{frame_idx}}}"#,
                pos + rel,
                bytes[pos + rel]
            ));
        }
        pos += take;
        frame_idx += 1;
    }
    format!("[{}]", parts.join(","))
}

#[wasm_bindgen]
#[must_use]
pub fn get_presets_json() -> String {
    r#"[
      {"id":"sweep-fifo","title":"1. Multi-Level Sweep + L3 FIFO","summary":"Rests L3 FIFO queues at px=110 and upper bitmap ticks px=4250/8200 so all 3 bitmap levels (L2 -> L1 -> L0) are active, cancels one order to populate the SoA LIFO free list, and sweeps across asks."},
      {"id":"stp-policies","title":"2. Self-Trade Prevention (STP)","summary":"Participant 7 rests asks at px=120..121 and Participant 9 rests at px=122. P7 sends Bid Limit px=122 qty=12 under CancelResting, cancelling own resting orders instead of self-trading."},
      {"id":"amend-priority","title":"3. Amend Priority vs Reset","summary":"Three bids rest FIFO at px=110 (#1 qty=10, #2 qty=8, #3 qty=6). Amending #1 down to qty=5 keeps HEAD; amending #2 up to qty=12 resets #2 to TAIL."},
      {"id":"atomic-preflight","title":"4. Atomic Preflight Rejection","summary":"Attempts a crossing PostOnly order and an undersized FOK order against a resting book. Both return typed rejections with zero WAL append and zero seq increment."},
      {"id":"crash-vs-corrupt","title":"5. Crash Tail vs 1-Bit CRC32C","summary":"Builds a 4-frame CWAL log and sets Crash-Cut EOF inside frame 4 to show clean torn-tail recovery (discarded=19, clean tail truncation to seq=3) vs clicking a byte for CRC32C failure."}
    ]"#
    .to_string()
}

#[wasm_bindgen]
pub struct PlaygroundBook {
    book: Book,
    cwal_bytes: Vec<u8>,
    event_storage: Vec<ExecutionEvent>,
    last_command_log: Vec<String>,
    last_error: Option<String>,
    next_seq: u64,
    next_order_id: u64,
    active_preset: String,
    default_cut_offset: usize,
}

impl Default for PlaygroundBook {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl PlaygroundBook {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new() -> Self {
        let book = Book::new(default_config()).expect("fixed config valid");
        let mut engine = Self {
            book,
            cwal_bytes: Vec::new(),
            event_storage: Vec::with_capacity(256),
            last_command_log: Vec::new(),
            last_error: None,
            next_seq: 1,
            next_order_id: 1,
            active_preset: String::new(),
            default_cut_offset: 0,
        };
        let _ = engine.load_preset("sweep-fifo");
        engine
    }

    pub fn load_preset(&mut self, preset_id: &str) -> String {
        self.book = Book::new(default_config()).expect("fixed config valid");
        self.cwal_bytes.clear();
        self.last_command_log.clear();
        self.last_error = None;
        self.next_seq = 1;
        self.next_order_id = 1;
        self.active_preset = preset_id.to_string();
        self.default_cut_offset = 0;

        match preset_id {
            "stp-policies" => {
                self.seed_add(1, 7, Side::Ask, OrderType::Limit, None, 120, 5);
                self.seed_add(2, 7, Side::Ask, OrderType::Limit, None, 121, 5);
                self.seed_add(3, 9, Side::Ask, OrderType::Limit, None, 122, 8);
                let _ = self.apply_cmd(WalCommand::Add {
                    order_id: OrderId(4),
                    participant: ParticipantId(7),
                    side: Side::Bid,
                    order_type: OrderType::Limit,
                    stp: Some(StpPolicy::CancelResting),
                    price: 122,
                    qty: 12,
                });
                self.next_order_id = 5;
            }
            "amend-priority" => {
                self.seed_add(1, 10, Side::Bid, OrderType::Limit, None, 110, 10);
                self.seed_add(2, 20, Side::Bid, OrderType::Limit, None, 110, 8);
                self.seed_add(3, 30, Side::Bid, OrderType::Limit, None, 110, 6);
                let _ = self.apply_cmd(WalCommand::Amend {
                    order_id: OrderId(1),
                    new_price: 110,
                    new_qty: 5,
                });
                let _ = self.apply_cmd(WalCommand::Amend {
                    order_id: OrderId(2),
                    new_price: 110,
                    new_qty: 12,
                });
                self.next_order_id = 4;
            }
            "atomic-preflight" => {
                self.seed_add(1, 10, Side::Bid, OrderType::Limit, None, 105, 5);
                self.seed_add(2, 20, Side::Ask, OrderType::Limit, None, 110, 4);
                let res = self.apply_cmd(WalCommand::Add {
                    order_id: OrderId(3),
                    participant: ParticipantId(30),
                    side: Side::Bid,
                    order_type: OrderType::PostOnly,
                    stp: None,
                    price: 110,
                    qty: 3,
                });
                if let Err(err) = res {
                    self.last_error = Some(format!(
                        "PostOnly rejected atomically (seq stayed at {}): {err}",
                        self.next_seq - 1
                    ));
                }
                self.next_order_id = 3;
            }
            "crash-vs-corrupt" => {
                self.seed_add(1, 10, Side::Bid, OrderType::Limit, None, 105, 10);
                self.seed_add(2, 20, Side::Ask, OrderType::Limit, None, 108, 7);
                self.seed_add(3, 30, Side::Bid, OrderType::Limit, None, 108, 4);
                let _ = self.apply_cmd(WalCommand::Amend {
                    order_id: OrderId(1),
                    new_price: 106,
                    new_qty: 12,
                });
                self.next_order_id = 4;
                // Truncate mid-frame-4 (seq 4 header + 19 bytes -> 216 + 19 = 235).
                self.default_cut_offset = 235.min(self.cwal_bytes.len());
            }
            _ => {
                self.active_preset = "sweep-fifo".to_string();
                self.seed_add(1, 10, Side::Bid, OrderType::Limit, None, 106, 9);
                self.seed_add(2, 10, Side::Bid, OrderType::Limit, None, 104, 6);
                self.seed_add(3, 20, Side::Ask, OrderType::Limit, None, 110, 5);
                self.seed_add(4, 21, Side::Ask, OrderType::Limit, None, 110, 4);
                self.seed_add(5, 22, Side::Ask, OrderType::Limit, None, 114, 7);
                self.seed_add(6, 23, Side::Ask, OrderType::Limit, None, 4250, 3);
                self.seed_add(7, 24, Side::Ask, OrderType::Limit, None, 8200, 2);
                let _ = self.apply_cmd(WalCommand::Cancel {
                    order_id: OrderId(2),
                });
                self.seed_add(8, 30, Side::Bid, OrderType::Ioc, None, 110, 6);
                self.next_order_id = 9;
            }
        }
        if self.default_cut_offset == 0 {
            self.default_cut_offset = self.cwal_bytes.len();
        }
        self.render_state(self.default_cut_offset, -1)
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_add(
        &mut self,
        order_id: u64,
        participant: u32,
        side: Side,
        order_type: OrderType,
        stp: Option<StpPolicy>,
        price: u64,
        qty: u64,
    ) {
        let _ = self.apply_cmd(WalCommand::Add {
            order_id: OrderId(order_id),
            participant: ParticipantId(participant),
            side,
            order_type,
            stp,
            price,
            qty,
        });
    }

    fn apply_cmd(&mut self, cmd: WalCommand) -> Result<(), String> {
        let mut events = EventBuffer::new(&mut self.event_storage);
        match cmd.apply(&mut self.book, &mut events) {
            Ok(written) => {
                let mut frame = Vec::new();
                encode_frame(&cmd, self.next_seq, &mut frame);
                self.cwal_bytes.extend_from_slice(&frame);
                for ev in &self.event_storage[..written] {
                    self.last_command_log.push(format_event(ev));
                }
                self.event_storage.clear();
                self.next_seq += 1;
                Ok(())
            }
            Err(err) => {
                self.event_storage.clear();
                Err(err.to_string())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_command(
        &mut self,
        action: &str,
        order_id: u64,
        participant: u32,
        side: &str,
        order_type: &str,
        stp: &str,
        price: u64,
        qty: u64,
    ) -> String {
        let cmd = match action.trim().to_ascii_lowercase().as_str() {
            "add" => {
                let s = match parse_side(side) {
                    Ok(v) => v,
                    Err(e) => return self.render_error_state(&e),
                };
                let ot = match parse_order_type(order_type) {
                    Ok(v) => v,
                    Err(e) => return self.render_error_state(&e),
                };
                let sp = match parse_stp(stp) {
                    Ok(v) => v,
                    Err(e) => return self.render_error_state(&e),
                };
                WalCommand::Add {
                    order_id: OrderId(order_id),
                    participant: ParticipantId(participant),
                    side: s,
                    order_type: ot,
                    stp: sp,
                    price,
                    qty,
                }
            }
            "cancel" => WalCommand::Cancel {
                order_id: OrderId(order_id),
            },
            "amend" => WalCommand::Amend {
                order_id: OrderId(order_id),
                new_price: price,
                new_qty: qty,
            },
            "cancel_by_participant" | "mass-cancel" => WalCommand::CancelByParticipant {
                participant: ParticipantId(participant),
            },
            other => {
                return self.render_error_state(&format!("unsupported action '{other}'"));
            }
        };

        self.last_error = None;
        match self.apply_cmd(cmd) {
            Ok(()) => {
                if action.trim().eq_ignore_ascii_case("add") && order_id >= self.next_order_id {
                    self.next_order_id = order_id + 1;
                }
                self.default_cut_offset = self.cwal_bytes.len();
                self.render_state(self.cwal_bytes.len(), -1)
            }
            Err(err) => self.render_error_state(&err),
        }
    }

    #[must_use]
    pub fn inspect_wal_at(&self, cut_len: usize, flip_byte_idx: i32) -> String {
        self.render_state(cut_len, flip_byte_idx)
    }

    pub fn reset(&mut self) -> String {
        let p = self.active_preset.clone();
        self.load_preset(&p)
    }

    fn render_error_state(&mut self, err: &str) -> String {
        self.last_error = Some(err.to_string());
        self.last_command_log.push(format!("REJECTED: {err}"));
        self.render_state(self.cwal_bytes.len(), -1)
    }

    #[allow(clippy::too_many_lines)]
    fn render_state(&self, cut_len: usize, flip_byte_idx: i32) -> String {
        let snap = self.book.capture_snapshot_state();
        let mut live_csnp = Vec::new();
        encode_snapshot(&snap, &mut live_csnp);

        let bounded_cut = cut_len.min(self.cwal_bytes.len());
        let mut slice = self.cwal_bytes[..bounded_cut].to_vec();
        if let Ok(idx) = usize::try_from(flip_byte_idx)
            && let Some(b) = slice.get_mut(idx)
        {
            *b ^= 0x01;
        }

        let wal_eval = match (scan_log(&slice), recover(default_config(), None, &slice)) {
            (Ok(scan), Ok(rec)) => {
                let mut rec_csnp = Vec::new();
                encode_snapshot(&rec.book.capture_snapshot_state(), &mut rec_csnp);
                let exact_match = rec_csnp == live_csnp;
                format!(
                    r#"{{"ok":true,"frames":{},"valid_bytes":{},"discarded":{},"last_recovered_seq":{},"recovered_live_orders":{},"exact_match":{exact_match}}}"#,
                    scan.frames.len(),
                    scan.valid_bytes,
                    scan.discarded_trailing_bytes,
                    rec.report.last_recovered_seq,
                    rec.book.live_order_count()
                )
            }
            (Err(e), _) | (_, Err(e)) => {
                format!(r#"{{"ok":false,"error":{}}}"#, json_escape(&e.to_string()))
            }
        };

        let log_json: Vec<String> = self
            .last_command_log
            .iter()
            .rev()
            .take(18)
            .rev()
            .map(|l| json_escape(l))
            .collect();

        let ok = self.last_error.is_none();
        let err_json = self
            .last_error
            .as_deref()
            .map_or_else(|| "null".to_string(), json_escape);

        format!(
            r#"{{"ok":{ok},"preset":{},"error":{err_json},"seq":{},"next_order_id":{},"live_orders":{},"csnp_bytes":{},"cwal_bytes":{},"cut_len":{bounded_cut},"flip_idx":{flip_byte_idx},"cwal_tagged":{},"wal_eval":{wal_eval},"events":[{}],"svg_book":{},"svg_bitmap":{},"svg_arena":{}}}"#,
            json_escape(&self.active_preset),
            self.next_seq.saturating_sub(1),
            self.next_order_id,
            self.book.live_order_count(),
            live_csnp.len(),
            self.cwal_bytes.len(),
            tagged_cwal_bytes_json(&slice),
            log_json.join(","),
            json_escape(&render_l3_book_svg(&self.book)),
            json_escape(&render_bitmap_svg(&self.book)),
            json_escape(&render_arena_svg(&snap)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_five_presets_and_xray_invariants_hold() {
        let mut eng = PlaygroundBook::new();
        for preset in [
            "sweep-fifo",
            "stp-policies",
            "amend-priority",
            "atomic-preflight",
            "crash-vs-corrupt",
        ] {
            let res = eng.load_preset(preset);
            assert!(res.contains(&format!(r#""preset":"{preset}""#)), "{res}");
            assert!(res.contains("64-ARY 3-LEVEL HIERARCHICAL BITMAPS"), "{res}");
            assert!(res.contains("SOA ARENA"), "{res}");
        }

        // Sweep preset populates all 3 bitmap hierarchy levels (L2 = 0b11 for asks across 110 & 8200).
        let sweep = eng.load_preset("sweep-fifo");
        assert!(sweep.contains(r#""exact_match":true"#), "{sweep}");
        assert!(sweep.contains("L2 root = 0b11"), "{sweep}");
        assert!(sweep.contains("L2[bit 0]"), "{sweep}");

        // Crash-cut vs CRC32C flip test.
        let cut = eng.inspect_wal_at(235, -1);
        assert!(cut.contains(r#""discarded":19"#), "{cut}");
        assert!(cut.contains(r#""valid_bytes":216"#), "{cut}");
        assert!(cut.contains(r#""exact_match":false"#), "{cut}");

        let full = eng.inspect_wal_at(eng.cwal_bytes.len(), -1);
        assert!(full.contains(r#""exact_match":true"#), "{full}");

        let flipped = eng.inspect_wal_at(eng.cwal_bytes.len(), 36);
        assert!(flipped.contains(r#""ok":false"#), "{flipped}");
        assert!(flipped.contains("checksum mismatch"), "{flipped}");
    }
}
