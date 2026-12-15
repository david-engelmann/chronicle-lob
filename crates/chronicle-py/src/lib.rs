//! Zero-copy PyO3 + Arrow C Data Interface bindings (`chronicle_lob._native`).

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;

use arrow_array::builder::{StringBuilder, UInt32Builder, UInt64Builder};
use arrow_array::{
    Array, RecordBatch, RecordBatchIterator, StringArray, UInt8Array, UInt32Array, UInt64Array,
};
use arrow_schema::{DataType, Field, Schema};
use chronicle_core::{
    Book, BookConfig, CancelReason, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderType,
    ParticipantId, SessionPhase, Side, StpPolicy,
};
use chronicle_wal::{decode_snapshot, scan_reader_with, snapshot_config};
use pyo3::exceptions::{PyIOError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;
use pyo3_arrow::{PyRecordBatch, PyRecordBatchReader};

fn parse_side(raw: &str) -> PyResult<Side> {
    match raw.to_ascii_lowercase().as_str() {
        "bid" | "b" | "buy" => Ok(Side::Bid),
        "ask" | "a" | "sell" => Ok(Side::Ask),
        _ => Err(PyValueError::new_err(format!(
            "side must be 'bid' or 'ask', got {raw:?}"
        ))),
    }
}

fn parse_stp(raw: &str) -> PyResult<StpPolicy> {
    match raw.to_ascii_lowercase().as_str() {
        "cancel-incoming" | "cancel_incoming" => Ok(StpPolicy::CancelIncoming),
        "cancel-resting" | "cancel_resting" => Ok(StpPolicy::CancelResting),
        "cancel-both" | "cancel_both" => Ok(StpPolicy::CancelBoth),
        _ => Err(PyValueError::new_err(format!(
            "unsupported stp policy {raw:?}"
        ))),
    }
}

fn parse_order_type(raw: &str, display_qty: Option<u64>) -> PyResult<OrderType> {
    match raw.to_ascii_lowercase().as_str() {
        "limit" => {
            if display_qty.is_some() {
                return Err(PyValueError::new_err(
                    "display_qty is only valid for order_type='iceberg'",
                ));
            }
            Ok(OrderType::Limit)
        }
        "ioc" => {
            if display_qty.is_some() {
                return Err(PyValueError::new_err(
                    "display_qty is only valid for order_type='iceberg'",
                ));
            }
            Ok(OrderType::Ioc)
        }
        "fok" => {
            if display_qty.is_some() {
                return Err(PyValueError::new_err(
                    "display_qty is only valid for order_type='iceberg'",
                ));
            }
            Ok(OrderType::Fok)
        }
        "post-only" | "post_only" => {
            if display_qty.is_some() {
                return Err(PyValueError::new_err(
                    "display_qty is only valid for order_type='iceberg'",
                ));
            }
            Ok(OrderType::PostOnly)
        }
        "iceberg" => {
            let disp = display_qty
                .ok_or_else(|| PyValueError::new_err("iceberg orders require display_qty > 0"))?;
            Ok(OrderType::Iceberg { display_qty: disp })
        }
        _ => Err(PyValueError::new_err(format!(
            "unsupported order_type {raw:?}"
        ))),
    }
}

fn phase_str(phase: SessionPhase) -> &'static str {
    match phase {
        SessionPhase::Continuous => "continuous",
        SessionPhase::OpeningAuction => "opening-auction",
    }
}

fn reason_str(reason: CancelReason) -> &'static str {
    match reason {
        CancelReason::Requested => "requested",
        CancelReason::ByParticipant => "by-participant",
        CancelReason::SelfTradePrevention => "self-trade-prevention",
    }
}

fn events_to_py(py: Python<'_>, events: &[ExecutionEvent]) -> PyResult<Vec<Py<PyAny>>> {
    let mut out = Vec::with_capacity(events.len());
    for event in events {
        let d = PyDict::new(py);
        match *event {
            ExecutionEvent::Accepted { seq, order_id } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "accepted")?;
                d.set_item("order_id", order_id.0)?;
            }
            ExecutionEvent::Trade {
                seq,
                maker_order_id,
                taker_order_id,
                price,
                qty,
            } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "trade")?;
                d.set_item("maker_order_id", maker_order_id.0)?;
                d.set_item("taker_order_id", taker_order_id.0)?;
                d.set_item("price", price)?;
                d.set_item("qty", qty)?;
            }
            ExecutionEvent::Filled { seq, order_id } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "filled")?;
                d.set_item("order_id", order_id.0)?;
            }
            ExecutionEvent::Cancelled {
                seq,
                order_id,
                reason,
            } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "cancelled")?;
                d.set_item("order_id", order_id.0)?;
                d.set_item("reason", reason_str(reason))?;
            }
            ExecutionEvent::Amended {
                seq,
                order_id,
                price,
                qty,
            } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "amended")?;
                d.set_item("order_id", order_id.0)?;
                d.set_item("price", price)?;
                d.set_item("qty", qty)?;
            }
            ExecutionEvent::Expired {
                seq,
                order_id,
                remaining_qty,
            } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "expired")?;
                d.set_item("order_id", order_id.0)?;
                d.set_item("remaining_qty", remaining_qty)?;
            }
            ExecutionEvent::SelfTradePrevented { seq, order_id } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "self-trade-prevented")?;
                d.set_item("order_id", order_id.0)?;
            }
            ExecutionEvent::IcebergReplenished {
                seq,
                order_id,
                visible_qty,
                hidden_qty,
            } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "iceberg-replenished")?;
                d.set_item("order_id", order_id.0)?;
                d.set_item("visible_qty", visible_qty)?;
                d.set_item("hidden_qty", hidden_qty)?;
            }
            ExecutionEvent::PhaseChanged { seq, phase } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "phase-changed")?;
                d.set_item("phase", phase_str(phase))?;
            }
            ExecutionEvent::AuctionUncrossed {
                seq,
                clearing_price,
                matched_qty,
            } => {
                d.set_item("seq", seq)?;
                d.set_item("kind", "auction-uncrossed")?;
                d.set_item("price", clearing_price)?;
                d.set_item("qty", matched_qty)?;
            }
        }
        out.push(d.into_any().unbind());
    }
    Ok(out)
}

fn event_arrow_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("seq", DataType::UInt64, false),
        Field::new("kind", DataType::Utf8, false),
        Field::new("order_id", DataType::UInt64, true),
        Field::new("maker_order_id", DataType::UInt64, true),
        Field::new("taker_order_id", DataType::UInt64, true),
        Field::new("price", DataType::UInt64, true),
        Field::new("qty", DataType::UInt64, true),
        Field::new("visible_qty", DataType::UInt64, true),
        Field::new("hidden_qty", DataType::UInt64, true),
        Field::new("remaining_qty", DataType::UInt64, true),
        Field::new("reason", DataType::Utf8, true),
        Field::new("phase", DataType::Utf8, true),
    ]))
}

struct ArrowEventBuilder {
    seq: UInt64Builder,
    kind: StringBuilder,
    order_id: UInt64Builder,
    maker_order_id: UInt64Builder,
    taker_order_id: UInt64Builder,
    price: UInt64Builder,
    qty: UInt64Builder,
    visible_qty: UInt64Builder,
    hidden_qty: UInt64Builder,
    remaining_qty: UInt64Builder,
    reason: StringBuilder,
    phase: StringBuilder,
}

impl ArrowEventBuilder {
    fn new() -> Self {
        Self {
            seq: UInt64Builder::new(),
            kind: StringBuilder::new(),
            order_id: UInt64Builder::new(),
            maker_order_id: UInt64Builder::new(),
            taker_order_id: UInt64Builder::new(),
            price: UInt64Builder::new(),
            qty: UInt64Builder::new(),
            visible_qty: UInt64Builder::new(),
            hidden_qty: UInt64Builder::new(),
            remaining_qty: UInt64Builder::new(),
            reason: StringBuilder::new(),
            phase: StringBuilder::new(),
        }
    }

    fn push(&mut self, event: &ExecutionEvent) {
        match *event {
            ExecutionEvent::Accepted { seq, order_id } => {
                self.push_row(
                    seq,
                    "accepted",
                    Some(order_id.0),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
            }
            ExecutionEvent::Trade {
                seq,
                maker_order_id,
                taker_order_id,
                price,
                qty,
            } => {
                self.push_row(
                    seq,
                    "trade",
                    None,
                    Some(maker_order_id.0),
                    Some(taker_order_id.0),
                    Some(price),
                    Some(qty),
                    None,
                    None,
                    None,
                    None,
                    None,
                );
            }
            ExecutionEvent::Filled { seq, order_id } => {
                self.push_row(
                    seq,
                    "filled",
                    Some(order_id.0),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
            }
            ExecutionEvent::Cancelled {
                seq,
                order_id,
                reason,
            } => {
                self.push_row(
                    seq,
                    "cancelled",
                    Some(order_id.0),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(reason_str(reason)),
                    None,
                );
            }
            ExecutionEvent::Amended {
                seq,
                order_id,
                price,
                qty,
            } => {
                self.push_row(
                    seq,
                    "amended",
                    Some(order_id.0),
                    None,
                    None,
                    Some(price),
                    Some(qty),
                    None,
                    None,
                    None,
                    None,
                    None,
                );
            }
            ExecutionEvent::Expired {
                seq,
                order_id,
                remaining_qty,
            } => {
                self.push_row(
                    seq,
                    "expired",
                    Some(order_id.0),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(remaining_qty),
                    None,
                    None,
                );
            }
            ExecutionEvent::SelfTradePrevented { seq, order_id } => {
                self.push_row(
                    seq,
                    "self-trade-prevented",
                    Some(order_id.0),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                );
            }
            ExecutionEvent::IcebergReplenished {
                seq,
                order_id,
                visible_qty,
                hidden_qty,
            } => {
                self.push_row(
                    seq,
                    "iceberg-replenished",
                    Some(order_id.0),
                    None,
                    None,
                    None,
                    None,
                    Some(visible_qty),
                    Some(hidden_qty),
                    None,
                    None,
                    None,
                );
            }
            ExecutionEvent::PhaseChanged { seq, phase } => {
                self.push_row(
                    seq,
                    "phase-changed",
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(phase_str(phase)),
                );
            }
            ExecutionEvent::AuctionUncrossed {
                seq,
                clearing_price,
                matched_qty,
            } => {
                self.push_row(
                    seq,
                    "auction-uncrossed",
                    None,
                    None,
                    None,
                    Some(clearing_price),
                    Some(matched_qty),
                    None,
                    None,
                    None,
                    None,
                    None,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push_row(
        &mut self,
        seq: u64,
        kind: &str,
        order_id: Option<u64>,
        maker_order_id: Option<u64>,
        taker_order_id: Option<u64>,
        price: Option<u64>,
        qty: Option<u64>,
        visible_qty: Option<u64>,
        hidden_qty: Option<u64>,
        remaining_qty: Option<u64>,
        reason: Option<&str>,
        phase: Option<&str>,
    ) {
        self.seq.append_value(seq);
        self.kind.append_value(kind);
        self.order_id.append_option(order_id);
        self.maker_order_id.append_option(maker_order_id);
        self.taker_order_id.append_option(taker_order_id);
        self.price.append_option(price);
        self.qty.append_option(qty);
        self.visible_qty.append_option(visible_qty);
        self.hidden_qty.append_option(hidden_qty);
        self.remaining_qty.append_option(remaining_qty);
        self.reason.append_option(reason);
        self.phase.append_option(phase);
    }

    fn finish_reader(mut self) -> PyResult<PyRecordBatchReader> {
        let schema = event_arrow_schema();
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(self.seq.finish()),
                Arc::new(self.kind.finish()),
                Arc::new(self.order_id.finish()),
                Arc::new(self.maker_order_id.finish()),
                Arc::new(self.taker_order_id.finish()),
                Arc::new(self.price.finish()),
                Arc::new(self.qty.finish()),
                Arc::new(self.visible_qty.finish()),
                Arc::new(self.hidden_qty.finish()),
                Arc::new(self.remaining_qty.finish()),
                Arc::new(self.reason.finish()),
                Arc::new(self.phase.finish()),
            ],
        )
        .map_err(|e| PyValueError::new_err(format!("failed to build Arrow event batch: {e}")))?;
        let iter = RecordBatchIterator::new(vec![Ok(batch)], schema);
        Ok(PyRecordBatchReader::new(Box::new(iter)))
    }
}

fn l2_arrow_schema() -> Arc<Schema> {
    Arc::new(Schema::new(vec![
        Field::new("seq", DataType::UInt64, false),
        Field::new("side", DataType::Utf8, false),
        Field::new("level", DataType::UInt32, false),
        Field::new("price", DataType::UInt64, false),
        Field::new("qty", DataType::UInt64, false),
        Field::new("order_count", DataType::UInt32, false),
    ]))
}

struct ArrowL2Builder {
    seq: UInt64Builder,
    side: StringBuilder,
    level: UInt32Builder,
    price: UInt64Builder,
    qty: UInt64Builder,
    order_count: UInt32Builder,
}

impl ArrowL2Builder {
    fn new() -> Self {
        Self {
            seq: UInt64Builder::new(),
            side: StringBuilder::new(),
            level: UInt32Builder::new(),
            price: UInt64Builder::new(),
            qty: UInt64Builder::new(),
            order_count: UInt32Builder::new(),
        }
    }

    fn capture_book(&mut self, book: &Book, seq: u64, depth: usize, scratch: &mut Vec<DepthLevel>) {
        if scratch.len() < depth {
            scratch.resize(
                depth,
                DepthLevel {
                    price: 0,
                    total_qty: 0,
                    order_count: 0,
                },
            );
        }
        for (side, side_label) in [(Side::Bid, "bid"), (Side::Ask, "ask")] {
            let n = book.depth(side, depth, scratch);
            for (idx, lvl) in scratch[..n].iter().enumerate() {
                self.seq.append_value(seq);
                self.side.append_value(side_label);
                self.level
                    .append_value(u32::try_from(idx).unwrap_or(u32::MAX));
                self.price.append_value(lvl.price);
                self.qty.append_value(lvl.total_qty);
                self.order_count.append_value(lvl.order_count);
            }
        }
    }

    fn finish_reader(mut self) -> PyResult<PyRecordBatchReader> {
        let schema = l2_arrow_schema();
        let batch = RecordBatch::try_new(
            schema.clone(),
            vec![
                Arc::new(self.seq.finish()),
                Arc::new(self.side.finish()),
                Arc::new(self.level.finish()),
                Arc::new(self.price.finish()),
                Arc::new(self.qty.finish()),
                Arc::new(self.order_count.finish()),
            ],
        )
        .map_err(|e| PyValueError::new_err(format!("failed to build Arrow L2 batch: {e}")))?;
        let iter = RecordBatchIterator::new(vec![Ok(batch)], schema);
        Ok(PyRecordBatchReader::new(Box::new(iter)))
    }
}

enum ActionCol<'a> {
    Utf8(&'a StringArray),
    U8(&'a UInt8Array),
}

enum StrOrU8Col<'a> {
    Utf8(&'a StringArray),
    U8(&'a UInt8Array),
}

fn col_u64<'a>(batch: &'a RecordBatch, name: &str) -> PyResult<Option<&'a UInt64Array>> {
    let Some(arr) = batch.column_by_name(name) else {
        return Ok(None);
    };
    let typed = arr
        .as_any()
        .downcast_ref::<UInt64Array>()
        .ok_or_else(|| PyValueError::new_err(format!("column {name:?} must be uint64")))?;
    Ok(Some(typed))
}

fn col_u32<'a>(batch: &'a RecordBatch, name: &str) -> PyResult<Option<&'a UInt32Array>> {
    let Some(arr) = batch.column_by_name(name) else {
        return Ok(None);
    };
    let typed = arr
        .as_any()
        .downcast_ref::<UInt32Array>()
        .ok_or_else(|| PyValueError::new_err(format!("column {name:?} must be uint32")))?;
    Ok(Some(typed))
}

fn col_str_or_u8<'a>(batch: &'a RecordBatch, name: &str) -> PyResult<Option<StrOrU8Col<'a>>> {
    let Some(arr) = batch.column_by_name(name) else {
        return Ok(None);
    };
    if let Some(s) = arr.as_any().downcast_ref::<StringArray>() {
        return Ok(Some(StrOrU8Col::Utf8(s)));
    }
    if let Some(u) = arr.as_any().downcast_ref::<UInt8Array>() {
        return Ok(Some(StrOrU8Col::U8(u)));
    }
    Err(PyValueError::new_err(format!(
        "column {name:?} must be string or uint8"
    )))
}

fn require_u64(col: Option<&UInt64Array>, row: usize, field: &str) -> PyResult<u64> {
    let arr = col.ok_or_else(|| PyValueError::new_err(format!("missing column {field:?}")))?;
    if arr.is_null(row) {
        return Err(PyValueError::new_err(format!(
            "null value in required {field:?} at row {row}"
        )));
    }
    Ok(arr.value(row))
}

fn opt_u64(col: Option<&UInt64Array>, row: usize) -> Option<u64> {
    col.and_then(|a| (!a.is_null(row)).then(|| a.value(row)))
}

fn require_u32(col: Option<&UInt32Array>, row: usize, field: &str) -> PyResult<u32> {
    let arr = col.ok_or_else(|| PyValueError::new_err(format!("missing column {field:?}")))?;
    if arr.is_null(row) {
        return Err(PyValueError::new_err(format!(
            "null value in required {field:?} at row {row}"
        )));
    }
    Ok(arr.value(row))
}

fn step_batch(
    book: &mut Book,
    events: &mut Vec<ExecutionEvent>,
    batch: &RecordBatch,
    out: &mut ArrowEventBuilder,
) -> PyResult<()> {
    let action_arr = batch
        .column_by_name("action")
        .ok_or_else(|| PyValueError::new_err("missing required 'action' column"))?;
    let action_col = if let Some(s) = action_arr.as_any().downcast_ref::<StringArray>() {
        ActionCol::Utf8(s)
    } else if let Some(u) = action_arr.as_any().downcast_ref::<UInt8Array>() {
        ActionCol::U8(u)
    } else {
        return Err(PyValueError::new_err(
            "'action' column must be utf8 string or uint8",
        ));
    };

    let order_id_col = col_u64(batch, "order_id")?;
    let participant_col = col_u32(batch, "participant")?;
    let side_col = col_str_or_u8(batch, "side")?;
    let order_type_col = col_str_or_u8(batch, "order_type")?;
    let price_col = col_u64(batch, "price")?;
    let qty_col = col_u64(batch, "qty")?;
    let display_col = col_u64(batch, "display_qty")?;
    let stp_col = col_str_or_u8(batch, "stp")?;

    for row in 0..batch.num_rows() {
        events.clear();
        let written = match &action_col {
            ActionCol::Utf8(arr) => {
                if arr.is_null(row) {
                    return Err(PyValueError::new_err(format!("null 'action' at row {row}")));
                }
                let kind_tag = match arr.value(row).to_ascii_lowercase().as_str() {
                    "add" => 1u8,
                    "cancel" => 2u8,
                    "mass-cancel"
                    | "mass_cancel"
                    | "cancel-by-participant"
                    | "cancel_by_participant" => 3u8,
                    "amend" | "modify" | "replace" => 4u8,
                    "add-iceberg" | "add_iceberg" => 5u8,
                    "enter-auction"
                    | "enter_auction"
                    | "enter-opening-auction"
                    | "enter_opening_auction" => 6u8,
                    "uncross" | "uncross-opening-auction" | "uncross_opening_auction" => 7u8,
                    other => {
                        return Err(PyValueError::new_err(format!(
                            "unknown action {other:?} at row {row}"
                        )));
                    }
                };
                exec_arrow_row(
                    book,
                    events,
                    row,
                    kind_tag,
                    order_id_col,
                    participant_col,
                    &side_col,
                    &order_type_col,
                    price_col,
                    qty_col,
                    display_col,
                    &stp_col,
                )?
            }
            ActionCol::U8(arr) => {
                if arr.is_null(row) {
                    return Err(PyValueError::new_err(format!("null 'action' at row {row}")));
                }
                exec_arrow_row(
                    book,
                    events,
                    row,
                    arr.value(row),
                    order_id_col,
                    participant_col,
                    &side_col,
                    &order_type_col,
                    price_col,
                    qty_col,
                    display_col,
                    &stp_col,
                )?
            }
        };
        for ev in &events[..written] {
            out.push(ev);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn exec_arrow_row(
    book: &mut Book,
    events: &mut Vec<ExecutionEvent>,
    row: usize,
    kind: u8,
    order_id_col: Option<&UInt64Array>,
    participant_col: Option<&UInt32Array>,
    side_col: &Option<StrOrU8Col<'_>>,
    order_type_col: &Option<StrOrU8Col<'_>>,
    price_col: Option<&UInt64Array>,
    qty_col: Option<&UInt64Array>,
    display_col: Option<&UInt64Array>,
    stp_col: &Option<StrOrU8Col<'_>>,
) -> PyResult<usize> {
    let mut buf = EventBuffer::new(events);
    let res = match kind {
        1 | 5 => {
            let oid = OrderId(require_u64(order_id_col, row, "order_id")?);
            let participant = ParticipantId(require_u32(participant_col, row, "participant")?);
            let side = match side_col {
                Some(StrOrU8Col::Utf8(a)) if !a.is_null(row) => parse_side(a.value(row))?,
                Some(StrOrU8Col::U8(a)) if !a.is_null(row) => match a.value(row) {
                    0 => Side::Bid,
                    1 => Side::Ask,
                    v => {
                        return Err(PyValueError::new_err(format!(
                            "invalid side byte {v} at row {row}"
                        )));
                    }
                },
                _ => return Err(PyValueError::new_err(format!("missing side at row {row}"))),
            };
            let display = opt_u64(display_col, row);
            let order_type = if kind == 5 {
                let d = display.ok_or_else(|| {
                    PyValueError::new_err(format!("add-iceberg requires display_qty at row {row}"))
                })?;
                OrderType::Iceberg { display_qty: d }
            } else {
                match order_type_col {
                    None => {
                        if let Some(d) = display {
                            OrderType::Iceberg { display_qty: d }
                        } else {
                            OrderType::Limit
                        }
                    }
                    Some(StrOrU8Col::Utf8(a)) => {
                        if a.is_null(row) {
                            OrderType::Limit
                        } else {
                            parse_order_type(a.value(row), display)?
                        }
                    }
                    Some(StrOrU8Col::U8(a)) => {
                        if a.is_null(row) {
                            OrderType::Limit
                        } else {
                            match a.value(row) {
                                0 => OrderType::Limit,
                                1 => OrderType::Ioc,
                                2 => OrderType::Fok,
                                3 => OrderType::PostOnly,
                                4 => OrderType::Iceberg {
                                    display_qty: display.ok_or_else(|| {
                                        PyValueError::new_err(format!(
                                            "iceberg order requires display_qty at row {row}"
                                        ))
                                    })?,
                                },
                                v => {
                                    return Err(PyValueError::new_err(format!(
                                        "invalid order_type byte {v} at row {row}"
                                    )));
                                }
                            }
                        }
                    }
                }
            };
            let stp = match stp_col {
                None => None,
                Some(StrOrU8Col::Utf8(a)) if a.is_null(row) => None,
                Some(StrOrU8Col::Utf8(a)) => Some(parse_stp(a.value(row))?),
                Some(StrOrU8Col::U8(a)) if a.is_null(row) || a.value(row) == 255 => None,
                Some(StrOrU8Col::U8(a)) => Some(match a.value(row) {
                    0 => StpPolicy::CancelIncoming,
                    1 => StpPolicy::CancelResting,
                    2 => StpPolicy::CancelBoth,
                    v => {
                        return Err(PyValueError::new_err(format!(
                            "invalid stp byte {v} at row {row}"
                        )));
                    }
                }),
            };
            let price = require_u64(price_col, row, "price")?;
            let qty = require_u64(qty_col, row, "qty")?;
            book.add_order(
                oid,
                participant,
                side,
                order_type,
                price,
                qty,
                stp,
                &mut buf,
            )
        }
        2 => {
            let oid = OrderId(require_u64(order_id_col, row, "order_id")?);
            book.cancel_order(oid, &mut buf)
        }
        3 => {
            let p = ParticipantId(require_u32(participant_col, row, "participant")?);
            book.cancel_by_participant(p, &mut buf)
        }
        4 => {
            let oid = OrderId(require_u64(order_id_col, row, "order_id")?);
            let new_price = require_u64(price_col, row, "price")?;
            let new_qty = require_u64(qty_col, row, "qty")?;
            book.amend_order(oid, new_price, new_qty, &mut buf)
        }
        6 => book.enter_opening_auction(&mut buf),
        7 => book.uncross_opening_auction(opt_u64(price_col, row), &mut buf),
        v => {
            return Err(PyValueError::new_err(format!(
                "unknown action code {v} at row {row}"
            )));
        }
    };
    res.map_err(|e| PyValueError::new_err(format!("row {row}: {e}")))
}

#[pyclass(name = "PyBook")]
struct PyBook {
    book: Book,
    events: Vec<ExecutionEvent>,
    depth_buf: Vec<DepthLevel>,
}

#[pymethods]
impl PyBook {
    #[new]
    #[pyo3(signature = (max_orders, grid_len, tick_size, grid_start_tick, default_stp="cancel-incoming"))]
    fn new(
        max_orders: u32,
        grid_len: u32,
        tick_size: u64,
        grid_start_tick: u64,
        default_stp: &str,
    ) -> PyResult<Self> {
        let cfg = BookConfig {
            max_orders,
            grid_len,
            tick_size,
            grid_start_tick,
            default_stp: parse_stp(default_stp)?,
        };
        let book = Book::new(cfg).map_err(|e| PyValueError::new_err(e.to_string()))?;
        let cap = (2usize * max_orders as usize).saturating_add(16).max(256);
        Ok(Self {
            book,
            events: Vec::with_capacity(cap),
            depth_buf: Vec::with_capacity(64),
        })
    }

    #[pyo3(signature = (order_id, participant, side, price, qty, order_type="limit", stp=None, display_qty=None))]
    #[allow(clippy::too_many_arguments)]
    fn add_order(
        &mut self,
        py: Python<'_>,
        order_id: u64,
        participant: u32,
        side: &str,
        price: u64,
        qty: u64,
        order_type: &str,
        stp: Option<&str>,
        display_qty: Option<u64>,
    ) -> PyResult<Vec<Py<PyAny>>> {
        let s = parse_side(side)?;
        let ot = parse_order_type(order_type, display_qty)?;
        let policy = stp.map(parse_stp).transpose()?;
        self.events.clear();
        let written = {
            let mut buf = EventBuffer::new(&mut self.events);
            self.book
                .add_order(
                    OrderId(order_id),
                    ParticipantId(participant),
                    s,
                    ot,
                    price,
                    qty,
                    policy,
                    &mut buf,
                )
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        };
        events_to_py(py, &self.events[..written])
    }

    fn cancel_order(&mut self, py: Python<'_>, order_id: u64) -> PyResult<Vec<Py<PyAny>>> {
        self.events.clear();
        let written = {
            let mut buf = EventBuffer::new(&mut self.events);
            self.book
                .cancel_order(OrderId(order_id), &mut buf)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        };
        events_to_py(py, &self.events[..written])
    }

    fn cancel_by_participant(
        &mut self,
        py: Python<'_>,
        participant: u32,
    ) -> PyResult<Vec<Py<PyAny>>> {
        self.events.clear();
        let written = {
            let mut buf = EventBuffer::new(&mut self.events);
            self.book
                .cancel_by_participant(ParticipantId(participant), &mut buf)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        };
        events_to_py(py, &self.events[..written])
    }

    fn amend_order(
        &mut self,
        py: Python<'_>,
        order_id: u64,
        new_price: u64,
        new_qty: u64,
    ) -> PyResult<Vec<Py<PyAny>>> {
        self.events.clear();
        let written = {
            let mut buf = EventBuffer::new(&mut self.events);
            self.book
                .amend_order(OrderId(order_id), new_price, new_qty, &mut buf)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        };
        events_to_py(py, &self.events[..written])
    }

    fn enter_opening_auction(&mut self, py: Python<'_>) -> PyResult<Vec<Py<PyAny>>> {
        self.events.clear();
        let written = {
            let mut buf = EventBuffer::new(&mut self.events);
            self.book
                .enter_opening_auction(&mut buf)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        };
        events_to_py(py, &self.events[..written])
    }

    #[pyo3(signature = (reference_price=None))]
    fn uncross_opening_auction(
        &mut self,
        py: Python<'_>,
        reference_price: Option<u64>,
    ) -> PyResult<Vec<Py<PyAny>>> {
        self.events.clear();
        let written = {
            let mut buf = EventBuffer::new(&mut self.events);
            self.book
                .uncross_opening_auction(reference_price, &mut buf)
                .map_err(|e| PyValueError::new_err(e.to_string()))?
        };
        events_to_py(py, &self.events[..written])
    }

    fn best_bid(&self) -> Option<(u64, u64)> {
        self.book.best_bid()
    }

    fn best_ask(&self) -> Option<(u64, u64)> {
        self.book.best_ask()
    }

    fn spread(&self) -> Option<u64> {
        self.book.spread()
    }

    fn live_order_count(&self) -> u32 {
        self.book.live_order_count()
    }

    fn next_seq(&self) -> u64 {
        self.book.next_seq()
    }

    fn phase(&self) -> &'static str {
        phase_str(self.book.phase())
    }

    #[pyo3(signature = (side, max_levels=10))]
    fn depth(&mut self, side: &str, max_levels: usize) -> PyResult<Vec<(u64, u64, u32)>> {
        let s = parse_side(side)?;
        if self.depth_buf.len() < max_levels {
            self.depth_buf.resize(
                max_levels,
                DepthLevel {
                    price: 0,
                    total_qty: 0,
                    order_count: 0,
                },
            );
        }
        let n = self.book.depth(s, max_levels, &mut self.depth_buf);
        Ok(self.depth_buf[..n]
            .iter()
            .map(|lvl| (lvl.price, lvl.total_qty, lvl.order_count))
            .collect())
    }

    fn step_arrow(&mut self, data: &Bound<'_, PyAny>) -> PyResult<PyRecordBatchReader> {
        let mut builder = ArrowEventBuilder::new();
        if let Ok(rb) = data.extract::<PyRecordBatch>() {
            step_batch(&mut self.book, &mut self.events, rb.as_ref(), &mut builder)?;
        } else {
            let py_reader = data.extract::<PyRecordBatchReader>()?;
            let reader = py_reader
                .into_reader()
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            for item in reader {
                let batch = item.map_err(|e| PyValueError::new_err(e.to_string()))?;
                step_batch(&mut self.book, &mut self.events, &batch, &mut builder)?;
            }
        }
        builder.finish_reader()
    }
}

#[pyfunction]
#[pyo3(signature = (path, *, max_orders=None, grid_len=None, tick_size=None, grid_start_tick=None, default_stp="cancel-incoming", snapshot_path=None, depth=10))]
#[allow(clippy::too_many_arguments)]
fn replay_cwal_to_arrow(
    py: Python<'_>,
    path: &str,
    max_orders: Option<u32>,
    grid_len: Option<u32>,
    tick_size: Option<u64>,
    grid_start_tick: Option<u64>,
    default_stp: &str,
    snapshot_path: Option<&str>,
    depth: usize,
) -> PyResult<Py<PyAny>> {
    let any_grid = max_orders.is_some()
        || grid_len.is_some()
        || tick_size.is_some()
        || grid_start_tick.is_some();
    let (mut book, min_seq, max_ord) = match snapshot_path {
        Some(snap) => {
            if any_grid {
                return Err(PyValueError::new_err(
                    "pass either snapshot_path or explicit grid flags, not both",
                ));
            }
            let snap_bytes =
                std::fs::read(Path::new(snap)).map_err(|e| PyIOError::new_err(e.to_string()))?;
            let cfg =
                snapshot_config(&snap_bytes).map_err(|e| PyIOError::new_err(e.to_string()))?;
            let state = decode_snapshot(&snap_bytes, &cfg)
                .map_err(|e| PyIOError::new_err(e.to_string()))?;
            let seq = state.next_seq;
            let max_ord = cfg.max_orders;
            let book = Book::from_snapshot_state(state)
                .map_err(|e| PyValueError::new_err(e.to_string()))?;
            (book, seq, max_ord)
        }
        None => {
            let max_ord = max_orders.ok_or_else(|| {
                PyValueError::new_err("max_orders is required when snapshot_path is None")
            })?;
            let cfg = BookConfig {
                max_orders: max_ord,
                grid_len: grid_len.ok_or_else(|| {
                    PyValueError::new_err("grid_len is required when snapshot_path is None")
                })?,
                tick_size: tick_size.ok_or_else(|| {
                    PyValueError::new_err("tick_size is required when snapshot_path is None")
                })?,
                grid_start_tick: grid_start_tick.ok_or_else(|| {
                    PyValueError::new_err("grid_start_tick is required when snapshot_path is None")
                })?,
                default_stp: parse_stp(default_stp)?,
            };
            let book = Book::new(cfg).map_err(|e| PyValueError::new_err(e.to_string()))?;
            (book, 1, max_ord)
        }
    };

    let wal_file = File::open(path).map_err(|e| PyIOError::new_err(e.to_string()))?;
    let reader = BufReader::new(wal_file);

    let mut events_buf =
        Vec::with_capacity((2usize * max_ord as usize).saturating_add(16).max(256));
    let mut depth_buf = Vec::with_capacity(depth);
    let mut event_builder = ArrowEventBuilder::new();
    let mut l2_builder = ArrowL2Builder::new();
    let mut replay_err: Option<String> = None;

    scan_reader_with(reader, |frame| {
        if replay_err.is_some() || frame.seq < min_seq {
            return Ok(());
        }
        events_buf.clear();
        let mut eb = EventBuffer::new(&mut events_buf);
        match frame.command.apply(&mut book, &mut eb) {
            Ok(written) => {
                for ev in &events_buf[..written] {
                    event_builder.push(ev);
                }
                if depth > 0 {
                    l2_builder.capture_book(&book, frame.seq, depth, &mut depth_buf);
                }
            }
            Err(err) => {
                replay_err = Some(format!("seq {}: {err}", frame.seq));
            }
        }
        Ok(())
    })
    .map_err(|e| PyValueError::new_err(e.to_string()))?;

    if let Some(msg) = replay_err {
        return Err(PyValueError::new_err(msg));
    }

    let result = PyDict::new(py);
    result.set_item("events", event_builder.finish_reader()?)?;
    result.set_item("l2", l2_builder.finish_reader()?)?;
    Ok(result.into_any().unbind())
}

#[pyfunction]
fn run_cli(argv: Vec<String>) -> u8 {
    chronicle_lob_cli::run_cli_code(argv)
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyBook>()?;
    m.add_function(wrap_pyfunction!(replay_cwal_to_arrow, m)?)?;
    m.add_function(wrap_pyfunction!(run_cli, m)?)?;
    Ok(())
}
