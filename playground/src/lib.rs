#![forbid(unsafe_code)]
#![allow(clippy::missing_errors_doc)]

use std::fmt::Write as _;

use chronicle_core::{
    Book, BookConfig, CancelReason, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderType,
    ParticipantId, Side, StpPolicy,
};
use chronicle_wal::{WalCommand, encode_frame, scan_log};
use wasm_bindgen::prelude::*;

const GRID_START: u64 = 90;
const GRID_LEN: u32 = 128;

fn default_config() -> BookConfig {
    BookConfig {
        max_orders: 256,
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
    }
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

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn decode_hex(input: &str) -> Result<Vec<u8>, String> {
    let filtered: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !filtered.len().is_multiple_of(2) {
        return Err(format!(
            "hex input must have an even number of nibbles (got {})",
            filtered.len()
        ));
    }
    let mut out = Vec::with_capacity(filtered.len() / 2);
    for pair in filtered.as_chunks::<2>().0 {
        let s = std::str::from_utf8(pair).map_err(|e| format!("invalid hex: {e}"))?;
        let byte = u8::from_str_radix(s, 16).map_err(|e| format!("invalid hex byte '{s}': {e}"))?;
        out.push(byte);
    }
    Ok(out)
}

fn bitmap_words(book: &Book) -> ([u64; 2], [u64; 2]) {
    let mut bids = [0u64; 2];
    let mut asks = [0u64; 2];
    for offset in 0..GRID_LEN {
        let price = GRID_START + u64::from(offset);
        if let Ok(Some((side, _))) = book.level_at(price) {
            let word = (offset / 64) as usize;
            let bit = offset % 64;
            match side {
                Side::Bid => bids[word] |= 1u64 << bit,
                Side::Ask => asks[word] |= 1u64 << bit,
            }
        }
    }
    (bids, asks)
}

fn render_depth_side(
    svg: &mut String,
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
        y_lbl = y_start - 10
    );
    if levels.is_empty() {
        let _ = writeln!(
            svg,
            r##"<text x="{x_origin}" y="{y_empty}" fill="#8b949e" font-family="ui-monospace,monospace" font-size="11">(empty)</text>"##,
            y_empty = y_start + 14
        );
        return;
    }
    for (idx, level) in levels.iter().enumerate() {
        let y = y_start + idx * 24;
        let scaled = if max_qty == 0 {
            0
        } else {
            let ratio = level.total_qty.saturating_mul(260) / max_qty.max(1);
            usize::try_from(ratio.clamp(6, 260)).unwrap_or(260)
        };
        let _ = writeln!(
            svg,
            r#"<rect x="{x_origin}" y="{y}" width="{scaled}" height="18" rx="4" fill="{color}" fill-opacity="0.22" stroke="{color}" stroke-opacity="0.8"/>"#
        );
        let _ = writeln!(
            svg,
            r##"<text x="{tx}" y="{ty}" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="11">px={price}  qty={qty}  ord={cnt}</text>"##,
            tx = x_origin + 8,
            ty = y + 13,
            price = level.price,
            qty = level.total_qty,
            cnt = level.order_count
        );
    }
}

fn render_bitmap_grid(svg: &mut String, words: [u64; 2], y: usize, title: &str, fill: &str) {
    let summary_mask = u8::from(words[0] != 0) | (u8::from(words[1] != 0) << 1);
    let _ = writeln!(
        svg,
        r##"<text x="16" y="{y}" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="11" font-weight="700">{title}  L0=0b{summary_mask:02b}  w0=0x{:016x}  w1=0x{:016x}</text>"##,
        words[0], words[1]
    );
    let cell_y = y + 8;
    for offset in 0..128usize {
        let word = offset / 64;
        let bit = offset % 64;
        let active = (words[word] >> bit) & 1 == 1;
        let x = 16 + offset * 6;
        let color = if active { fill } else { "#21262d" };
        let _ = writeln!(
            svg,
            r#"<rect x="{x}" y="{cell_y}" width="5" height="14" rx="1" fill="{color}"><title>px={}</title></rect>"#,
            GRID_START + offset as u64
        );
    }
}

fn render_book_svg(book: &Book) -> String {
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
        .map(|l| l.total_qty)
        .max()
        .unwrap_or(1);
    let (bid_words, ask_words) = bitmap_words(book);

    let mut svg = String::with_capacity(8192);
    let _ = writeln!(
        svg,
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 310" width="800" height="310">"#
    );
    let _ = writeln!(
        svg,
        r##"<rect x="0" y="0" width="800" height="310" rx="8" fill="#0d1117" stroke="#30363d"/>"##
    );
    let bid_str = book
        .best_bid()
        .map_or_else(|| "none".to_string(), |(p, q)| format!("{p} x {q}"));
    let ask_str = book
        .best_ask()
        .map_or_else(|| "none".to_string(), |(p, q)| format!("{p} x {q}"));
    let spread_str = book
        .spread()
        .map_or_else(|| "none".to_string(), |s| s.to_string());
    let _ = writeln!(
        svg,
        r##"<text x="16" y="24" fill="#c9d1d9" font-family="ui-monospace,monospace" font-size="12" font-weight="700">best_bid={bid_str}   best_ask={ask_str}   spread={spread_str}   live_orders={}   next_seq={}</text>"##,
        book.live_order_count(),
        book.next_seq()
    );
    render_depth_side(
        &mut svg,
        &bid_buf[..bid_n],
        max_qty,
        16,
        62,
        "#34d399",
        "BIDS (6 levels)",
    );
    render_depth_side(
        &mut svg,
        &ask_buf[..ask_n],
        max_qty,
        410,
        62,
        "#f87171",
        "ASKS (6 levels)",
    );
    render_bitmap_grid(
        &mut svg,
        bid_words,
        228,
        "BID 64-ary BITMAP [px 90..217]",
        "#34d399",
    );
    render_bitmap_grid(
        &mut svg,
        ask_words,
        274,
        "ASK 64-ary BITMAP [px 90..217]",
        "#f87171",
    );
    svg.push_str("</svg>");
    svg
}

#[wasm_bindgen]
pub struct PlaygroundBook {
    book: Book,
    cwal_bytes: Vec<u8>,
    events: Vec<String>,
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
    #[allow(clippy::missing_panics_doc)]
    pub fn new() -> Self {
        let mut instance = Self {
            book: Book::new(default_config()).expect("playground config is valid"),
            cwal_bytes: Vec::new(),
            events: Vec::new(),
        };
        let initial = [
            WalCommand::Add {
                order_id: OrderId(1),
                participant: ParticipantId(10),
                side: Side::Bid,
                order_type: OrderType::Limit,
                stp: None,
                price: 98,
                qty: 14,
            },
            WalCommand::Add {
                order_id: OrderId(2),
                participant: ParticipantId(10),
                side: Side::Bid,
                order_type: OrderType::Limit,
                stp: None,
                price: 100,
                qty: 9,
            },
            WalCommand::Add {
                order_id: OrderId(3),
                participant: ParticipantId(20),
                side: Side::Ask,
                order_type: OrderType::Limit,
                stp: None,
                price: 102,
                qty: 7,
            },
            WalCommand::Add {
                order_id: OrderId(4),
                participant: ParticipantId(20),
                side: Side::Ask,
                order_type: OrderType::Limit,
                stp: None,
                price: 104,
                qty: 12,
            },
        ];
        for cmd in initial {
            let _ = instance.apply_wal_command(&cmd);
        }
        instance
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn apply_wal_command(&mut self, cmd: &WalCommand) -> Result<(), String> {
        let mut storage = Vec::with_capacity(64);
        let written = {
            let mut buf = EventBuffer::new(&mut storage);
            cmd.apply(&mut self.book, &mut buf)
                .map_err(|e| e.to_string())?
        };
        let assigned_seq = self.book.next_seq().saturating_sub(1);
        let mut frame = Vec::with_capacity(72);
        encode_frame(cmd, assigned_seq, &mut frame);
        self.cwal_bytes.extend_from_slice(&frame);
        for ev in &storage[..written] {
            self.events.push(format_event(ev));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn submit_command(
        &mut self,
        op: &str,
        order_id: u64,
        participant: u32,
        side: &str,
        order_type: &str,
        price: u64,
        qty: u64,
    ) -> String {
        let cmd_res: Result<WalCommand, String> = match op.trim().to_ascii_lowercase().as_str() {
            "add" => Ok(WalCommand::Add {
                order_id: OrderId(order_id),
                participant: ParticipantId(participant),
                side: match parse_side(side) {
                    Ok(s) => s,
                    Err(e) => return self.response_json(false, Some(&e)),
                },
                order_type: match parse_order_type(order_type) {
                    Ok(t) => t,
                    Err(e) => return self.response_json(false, Some(&e)),
                },
                stp: None,
                price,
                qty,
            }),
            "cancel" => Ok(WalCommand::Cancel {
                order_id: OrderId(order_id),
            }),
            "amend" => Ok(WalCommand::Amend {
                order_id: OrderId(order_id),
                new_price: price,
                new_qty: qty,
            }),
            "cancel_by_participant" => Ok(WalCommand::CancelByParticipant {
                participant: ParticipantId(participant),
            }),
            other => Err(format!("unsupported op '{other}'")),
        };
        match cmd_res.and_then(|cmd| self.apply_wal_command(&cmd)) {
            Ok(()) => self.response_json(true, None),
            Err(err) => self.response_json(false, Some(&err)),
        }
    }

    #[must_use]
    pub fn state_json(&self) -> String {
        self.response_json(true, None)
    }

    fn response_json(&self, ok: bool, error: Option<&str>) -> String {
        let svg = render_book_svg(&self.book);
        let tail_start = self.events.len().saturating_sub(12);
        let events_json: Vec<String> = self.events[tail_start..]
            .iter()
            .map(|e| json_escape(e))
            .collect();
        let error_json = error.map_or_else(|| "null".to_string(), json_escape);
        format!(
            r#"{{"ok":{ok},"error":{error_json},"live_orders":{live},"next_seq":{seq},"cwal_bytes":{len},"cwal_hex":{hex},"events":[{evs}],"svg":{svg_json}}}"#,
            live = self.book.live_order_count(),
            seq = self.book.next_seq(),
            len = self.cwal_bytes.len(),
            hex = json_escape(&encode_hex(&self.cwal_bytes)),
            evs = events_json.join(","),
            svg_json = json_escape(&svg),
        )
    }
}

fn render_wal_svg(ok: bool, frames: usize, discarded: usize, detail: &str) -> String {
    let status_fill = if !ok {
        "#f87171"
    } else if discarded > 0 {
        "#f59e0b"
    } else {
        "#34d399"
    };
    let status_text = if !ok {
        "CORRUPT"
    } else if discarded > 0 {
        "OK (TORN TAIL DISCARDED)"
    } else {
        "VERIFIED"
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 72" width="800" height="72"><rect x="0" y="0" width="800" height="72" rx="8" fill="#0d1117" stroke="{status_fill}" stroke-width="1.5"/><circle cx="24" cy="24" r="6" fill="{status_fill}"/><text x="40" y="28" fill="#e6edf3" font-family="ui-monospace,monospace" font-size="12" font-weight="700">{status_text}  frames={frames}  discarded_tail={discarded}</text><text x="20" y="54" fill="#c9d1d9" font-family="ui-monospace,monospace" font-size="11">{detail}</text></svg>"##,
        detail = xml_escape(detail),
    )
}

#[wasm_bindgen]
#[must_use]
pub fn inspect_cwal_hex(hex_input: &str) -> String {
    let bytes = match decode_hex(hex_input) {
        Ok(b) => b,
        Err(err) => {
            let svg = render_wal_svg(false, 0, 0, &err);
            return format!(
                r#"{{"ok":false,"error":{},"frames":0,"discarded":0,"svg":{}}}"#,
                json_escape(&err),
                json_escape(&svg)
            );
        }
    };
    match scan_log(&bytes) {
        Ok(outcome) => {
            let frame_summaries: Vec<String> = outcome
                .frames
                .iter()
                .map(|f| {
                    let kind = match f.command {
                        WalCommand::Add {
                            order_id,
                            side,
                            price,
                            qty,
                            ..
                        } => format!(
                            "add order={} {} px={price} qty={qty}",
                            order_id.0,
                            match side {
                                Side::Bid => "bid",
                                Side::Ask => "ask",
                            }
                        ),
                        WalCommand::Cancel { order_id } => format!("cancel order={}", order_id.0),
                        WalCommand::CancelByParticipant { participant } => {
                            format!("cancel_by_participant p={}", participant.0)
                        }
                        WalCommand::Amend {
                            order_id,
                            new_price,
                            new_qty,
                        } => {
                            format!("amend order={} px={new_price} qty={new_qty}", order_id.0)
                        }
                    };
                    format!(
                        r#"{{"seq":{},"offset":{},"summary":{}}}"#,
                        f.seq,
                        f.offset,
                        json_escape(&kind)
                    )
                })
                .collect();
            let detail = format!(
                "bytes={} complete_frames={} torn_tail_bytes={}",
                bytes.len(),
                outcome.frames.len(),
                outcome.discarded_trailing_bytes
            );
            let svg = render_wal_svg(
                true,
                outcome.frames.len(),
                outcome.discarded_trailing_bytes,
                &detail,
            );
            format!(
                r#"{{"ok":true,"bytes":{},"frames":{},"discarded":{},"decoded":[{}],"svg":{}}}"#,
                bytes.len(),
                outcome.frames.len(),
                outcome.discarded_trailing_bytes,
                frame_summaries.join(","),
                json_escape(&svg)
            )
        }
        Err(err) => {
            let msg = err.to_string();
            let svg = render_wal_svg(false, 0, 0, &msg);
            format!(
                r#"{{"ok":false,"bytes":{},"error":{},"frames":0,"discarded":0,"svg":{}}}"#,
                bytes.len(),
                json_escape(&msg),
                json_escape(&svg)
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_commands_and_wal_tamper_roundtrip() {
        let mut book = PlaygroundBook::new();
        let added = book.submit_command("add", 5, 30, "bid", "limit", 102, 4);
        assert!(added.contains(r#""ok":true"#));
        let clean = inspect_cwal_hex(&encode_hex(&book.cwal_bytes));
        assert!(clean.contains(r#""frames":5"#));
        assert!(clean.contains(r#""discarded":0"#));

        let mut corrupted = book.cwal_bytes.clone();
        corrupted[36] ^= 0x01;
        let failed = inspect_cwal_hex(&encode_hex(&corrupted));
        assert!(failed.contains(r#""ok":false"#));
        assert!(failed.contains("checksum mismatch"));
    }
}
