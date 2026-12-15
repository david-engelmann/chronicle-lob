//! A deliberately simple reference order book, compiled only under
//! `cfg(test)`, used as the property-test oracle.
//!
//! It favours obviousness over speed: orders sit in a `BTreeMap`, and
//! every match step rescans all orders to find the best maker by
//! (price, arrival). It shares no code with the engine, so a bug in the
//! arena, bitmap, or lookup cannot hide by being made twice. It works
//! in raw price space and assumes its inputs were validated (the
//! generators only produce valid, grid-aligned commands).
//!
//! Milestone 2: the oracle implements the full command set
//! independently: every order type, the three self-trade prevention
//! policies, amend, and cancel-by-participant. Where the engine rejects
//! in preflight (`PostOnly` crossing, `Fok` shortfall, amend crossing), the
//! oracle reports the same rejection through [`OracleReject`] and
//! mutates nothing, so the harness can compare errors as well as event
//! streams.

use std::collections::BTreeMap;

use crate::events::{CancelReason, ExecutionEvent};
use crate::types::{OrderId, OrderType, SessionPhase, Side, StpPolicy};

/// One resting order in the reference book.
#[derive(Clone, Copy, Debug)]
pub struct RefOrder {
    /// Participant that owns the order.
    pub participant: u32,
    /// Side the order rests on.
    pub side: Side,
    /// Raw price.
    pub price: u64,
    /// Remaining visible quantity.
    pub qty: u64,
    /// Remaining hidden reserve quantity (`0` for non-iceberg orders).
    pub hidden_qty: u64,
    /// Replenishment slice peak (`0` for non-iceberg orders).
    pub peak_qty: u64,
    /// Monotonic arrival counter, the FIFO tiebreak.
    pub arrival: u64,
}

/// A preflight rejection the oracle computes independently, mirroring
/// the engine's typed errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OracleReject {
    /// `PostOnly` price would cross the opposite best.
    PostOnlyWouldCross {
        /// The raw opposite best price.
        opposite_best: u64,
    },
    /// `Fok` order cannot fill in full; `available` is the STP-adjusted
    /// executable quantity.
    FokInsufficient {
        /// STP-adjusted executable quantity.
        available: u64,
    },
    /// Amend price would cross the opposite best.
    AmendWouldCross {
        /// The raw opposite best price.
        opposite_best: u64,
    },
    /// Iceberg display quantity must be in `1..=total_qty`.
    InvalidDisplayQuantity {
        /// Supplied display quantity.
        display_qty: u64,
        /// Supplied total quantity.
        total_qty: u64,
    },
    /// Cancel or amend named an order that is not live.
    NotFound,
}

/// The oracle book.
#[derive(Default)]
pub struct ReferenceBook {
    /// Live orders by id.
    pub orders: BTreeMap<u64, RefOrder>,
    /// Current session phase.
    pub phase: SessionPhase,
    /// Next arrival counter value.
    arrival: u64,
    /// Next sequence number, mirroring the engine rule (starts at 1,
    /// one per accepted command).
    next_seq: u64,
}

impl ReferenceBook {
    /// An empty oracle.
    pub fn new() -> Self {
        Self {
            orders: BTreeMap::new(),
            phase: SessionPhase::Continuous,
            arrival: 0,
            next_seq: 1,
        }
    }

    /// True when an order with this id is live.
    pub fn contains(&self, order_id: u64) -> bool {
        self.orders.contains_key(&order_id)
    }

    /// Add a Limit order and return its full event stream. Inputs are
    /// assumed valid and the id unused.
    pub fn add_limit(
        &mut self,
        order_id: u64,
        participant: u32,
        side: Side,
        price: u64,
        qty: u64,
    ) -> Vec<ExecutionEvent> {
        self.add_typed(
            order_id,
            participant,
            side,
            OrderType::Limit,
            price,
            qty,
            StpPolicy::CancelIncoming,
        )
        .expect("a Limit add never rejects in preflight")
    }

    /// Add an order of any type under an already-resolved STP policy
    /// (the harness resolves the engine's `Option` against the book
    /// default before calling). On an `Err` the oracle has mutated
    /// nothing, including its sequence number.
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "mirrors the engine add_order parameter list and preflight checks"
    )]
    pub fn add_typed(
        &mut self,
        order_id: u64,
        participant: u32,
        side: Side,
        order_type: OrderType,
        price: u64,
        qty: u64,
        stp: StpPolicy,
    ) -> Result<Vec<ExecutionEvent>, OracleReject> {
        if let OrderType::Iceberg { display_qty } = order_type
            && (display_qty == 0 || display_qty > qty)
        {
            return Err(OracleReject::InvalidDisplayQuantity {
                display_qty,
                total_qty: qty,
            });
        }
        if self.phase == SessionPhase::OpeningAuction {
            return Ok(self.add_opening_auction(
                order_id,
                participant,
                side,
                order_type,
                price,
                qty,
            ));
        }
        if order_type == OrderType::PostOnly
            && let Some(best) = self.best(side.opposite())
        {
            let crosses = match side {
                Side::Bid => price >= best.0,
                Side::Ask => price <= best.0,
            };
            if crosses {
                return Err(OracleReject::PostOnlyWouldCross {
                    opposite_best: best.0,
                });
            }
        }
        // Work on a scratch copy so a Fok shortfall mutates nothing,
        // not even the resting orders STP would have cancelled.
        let mut orders = self.orders.clone();
        let mut arrival = self.arrival;
        let seq = self.next_seq;
        let (mut events, remaining, stp_stopped) = if order_type == OrderType::PostOnly {
            (Vec::new(), qty, false)
        } else {
            Self::sweep(
                &mut orders,
                &mut arrival,
                seq,
                order_id,
                participant,
                side,
                price,
                qty,
                stp,
            )
        };
        if order_type == OrderType::Fok && remaining > 0 {
            return Err(OracleReject::FokInsufficient {
                available: qty - remaining,
            });
        }
        self.arrival = arrival;
        self.next_seq += 1;
        if remaining == 0 {
            events.push(ExecutionEvent::Filled {
                seq,
                order_id: OrderId(order_id),
            });
        } else if stp_stopped {
            events.push(ExecutionEvent::SelfTradePrevented {
                seq,
                order_id: OrderId(order_id),
            });
        } else {
            match order_type {
                OrderType::Limit | OrderType::PostOnly | OrderType::Iceberg { .. } => {
                    self.arrival += 1;
                    let (vis, hid, peak) = match order_type {
                        OrderType::Iceberg { display_qty } => {
                            let v = remaining.min(display_qty);
                            (v, remaining - v, display_qty)
                        }
                        _ => (remaining, 0, 0),
                    };
                    orders.insert(
                        order_id,
                        RefOrder {
                            participant,
                            side,
                            price,
                            qty: vis,
                            hidden_qty: hid,
                            peak_qty: peak,
                            arrival: self.arrival,
                        },
                    );
                    events.push(ExecutionEvent::Accepted {
                        seq,
                        order_id: OrderId(order_id),
                    });
                }
                OrderType::Ioc => {
                    events.push(ExecutionEvent::Expired {
                        seq,
                        order_id: OrderId(order_id),
                        remaining_qty: remaining,
                    });
                }
                OrderType::Fok => {
                    unreachable!("a Fok order with a remainder rejected above")
                }
            }
        }
        self.orders = orders;
        Ok(events)
    }

    fn add_opening_auction(
        &mut self,
        order_id: u64,
        participant: u32,
        side: Side,
        order_type: OrderType,
        price: u64,
        qty: u64,
    ) -> Vec<ExecutionEvent> {
        self.arrival += 1;
        let seq = self.next_seq;
        self.next_seq += 1;
        let (vis, hid, peak) = match order_type {
            OrderType::Iceberg { display_qty } => {
                let v = qty.min(display_qty);
                (v, qty - v, display_qty)
            }
            _ => (qty, 0, 0),
        };
        self.orders.insert(
            order_id,
            RefOrder {
                participant,
                side,
                price,
                qty: vis,
                hidden_qty: hid,
                peak_qty: peak,
                arrival: self.arrival,
            },
        );
        vec![ExecutionEvent::Accepted {
            seq,
            order_id: OrderId(order_id),
        }]
    }

    /// The matching sweep over a scratch order map: trades in
    /// price-time order at maker prices, STP applied at own orders.
    /// Returns the sweep events, the taker remainder, and whether STP
    /// stopped the sweep.
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the engine add_order parameter list"
    )]
    fn sweep(
        orders: &mut BTreeMap<u64, RefOrder>,
        arrival: &mut u64,
        seq: u64,
        order_id: u64,
        participant: u32,
        side: Side,
        price: u64,
        qty: u64,
        stp: StpPolicy,
    ) -> (Vec<ExecutionEvent>, u64, bool) {
        let mut events = Vec::new();
        let mut remaining = qty;
        let mut stp_stopped = false;
        while remaining > 0 {
            let Some(maker_id) = Self::best_maker_in(orders, side, price) else {
                break;
            };
            let maker = *orders.get(&maker_id).expect("maker exists");
            if maker.participant == participant {
                match stp {
                    StpPolicy::CancelIncoming => {
                        stp_stopped = true;
                        break;
                    }
                    StpPolicy::CancelResting => {
                        orders.remove(&maker_id);
                        events.push(ExecutionEvent::Cancelled {
                            seq,
                            order_id: OrderId(maker_id),
                            reason: CancelReason::SelfTradePrevention,
                        });
                        continue;
                    }
                    StpPolicy::CancelBoth => {
                        orders.remove(&maker_id);
                        events.push(ExecutionEvent::Cancelled {
                            seq,
                            order_id: OrderId(maker_id),
                            reason: CancelReason::SelfTradePrevention,
                        });
                        stp_stopped = true;
                        break;
                    }
                }
            }
            let trade_qty = remaining.min(maker.qty);
            remaining -= trade_qty;
            events.push(ExecutionEvent::Trade {
                seq,
                maker_order_id: OrderId(maker_id),
                taker_order_id: OrderId(order_id),
                price: maker.price,
                qty: trade_qty,
            });
            if trade_qty == maker.qty {
                if maker.hidden_qty > 0 {
                    let next_vis = maker.hidden_qty.min(maker.peak_qty);
                    let rem_hid = maker.hidden_qty - next_vis;
                    *arrival += 1;
                    let m = orders.get_mut(&maker_id).expect("maker exists");
                    m.qty = next_vis;
                    m.hidden_qty = rem_hid;
                    m.arrival = *arrival;
                    events.push(ExecutionEvent::IcebergReplenished {
                        seq,
                        order_id: OrderId(maker_id),
                        visible_qty: next_vis,
                        hidden_qty: rem_hid,
                    });
                } else {
                    orders.remove(&maker_id);
                    events.push(ExecutionEvent::Filled {
                        seq,
                        order_id: OrderId(maker_id),
                    });
                }
            } else if let Some(m) = orders.get_mut(&maker_id) {
                m.qty -= trade_qty;
            }
        }
        (events, remaining, stp_stopped)
    }

    /// Amend a live order. Inputs are assumed validated. Amending to a
    /// larger quantity or any different price moves the order behind
    /// every order already resting at the target level (a fresh arrival
    /// stamp); a reduction or an identical amend keeps its stamp.
    pub fn amend(
        &mut self,
        order_id: u64,
        new_price: u64,
        new_qty: u64,
    ) -> Result<Vec<ExecutionEvent>, OracleReject> {
        let order = *self.orders.get(&order_id).ok_or(OracleReject::NotFound)?;
        if self.phase == SessionPhase::Continuous
            && let Some(best) = self.best(order.side.opposite())
        {
            let crosses = match order.side {
                Side::Bid => new_price >= best.0,
                Side::Ask => new_price <= best.0,
            };
            if crosses {
                return Err(OracleReject::AmendWouldCross {
                    opposite_best: best.0,
                });
            }
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let entry = self.orders.get_mut(&order_id).expect("checked above");
        let old_total = order.qty + order.hidden_qty;
        let preserve = new_price == order.price && new_qty <= old_total;
        if !preserve {
            self.arrival += 1;
            entry.arrival = self.arrival;
        }
        entry.price = new_price;
        if preserve {
            let vis = new_qty.min(order.qty);
            entry.qty = vis;
            entry.hidden_qty = new_qty - vis;
        } else if entry.peak_qty > 0 {
            let vis = new_qty.min(entry.peak_qty);
            entry.qty = vis;
            entry.hidden_qty = new_qty - vis;
        } else {
            entry.qty = new_qty;
            entry.hidden_qty = 0;
        }
        Ok(vec![ExecutionEvent::Amended {
            seq,
            order_id: OrderId(order_id),
            price: new_price,
            qty: new_qty,
        }])
    }

    /// Cancel every live order of one participant. The command consumes
    /// a sequence number even when nothing is cancelled. The oracle
    /// emits in ascending id order; the engine emits in ascending slot
    /// order, and the harness compares the two as sets (INV-CANCEL-1).
    pub fn cancel_by_participant(&mut self, participant: u32) -> Vec<ExecutionEvent> {
        let seq = self.next_seq;
        self.next_seq += 1;
        let ids: Vec<u64> = self
            .orders
            .iter()
            .filter(|(_, o)| o.participant == participant)
            .map(|(id, _)| *id)
            .collect();
        let mut events = Vec::new();
        for id in ids {
            self.orders.remove(&id);
            events.push(ExecutionEvent::Cancelled {
                seq,
                order_id: OrderId(id),
                reason: CancelReason::ByParticipant,
            });
        }
        events
    }

    /// Cancel a live order, returning its events and its remaining
    /// quantity at cancel time.
    pub fn cancel(&mut self, order_id: u64) -> Option<(Vec<ExecutionEvent>, u64)> {
        let order = self.orders.remove(&order_id)?;
        let seq = self.next_seq;
        self.next_seq += 1;
        Some((
            vec![ExecutionEvent::Cancelled {
                seq,
                order_id: OrderId(order_id),
                reason: CancelReason::Requested,
            }],
            order.qty + order.hidden_qty,
        ))
    }

    /// Find the best maker for an incoming order in an arbitrary order
    /// map: on the opposite side, crossing the limit price, best price
    /// first, then earliest arrival.
    fn best_maker_in(
        orders: &BTreeMap<u64, RefOrder>,
        taker_side: Side,
        taker_price: u64,
    ) -> Option<u64> {
        let mut best: Option<(u64, u64, u64)> = None; // (price key, arrival, id)
        for (id, order) in orders {
            if order.side == taker_side {
                continue;
            }
            let crosses = match taker_side {
                Side::Bid => order.price <= taker_price,
                Side::Ask => order.price >= taker_price,
            };
            if !crosses {
                continue;
            }
            // Price key sorts best first for the taker's perspective:
            // a buyer wants the lowest ask, a seller the highest bid.
            let key = match taker_side {
                Side::Bid => order.price,
                Side::Ask => u64::MAX - order.price,
            };
            let candidate = (key, order.arrival, *id);
            if best.is_none_or(|b| candidate < b) {
                best = Some(candidate);
            }
        }
        best.map(|(_, _, id)| id)
    }

    /// Best price and aggregate quantity for one side, by naive scan.
    pub fn best(&self, side: Side) -> Option<(u64, u64)> {
        let mut prices: Vec<u64> = self
            .orders
            .values()
            .filter(|o| o.side == side)
            .map(|o| o.price)
            .collect();
        prices.sort_unstable();
        let price = match side {
            Side::Bid => prices.last().copied(),
            Side::Ask => prices.first().copied(),
        }?;
        let qty = self
            .orders
            .values()
            .filter(|o| o.side == side && o.price == price)
            .map(|o| o.qty)
            .sum();
        Some((price, qty))
    }

    /// Full depth for one side as (price, total qty, order count),
    /// best price first, by naive grouping.
    pub fn depth(&self, side: Side) -> Vec<(u64, u64, u32)> {
        let mut levels: BTreeMap<u64, (u64, u32)> = BTreeMap::new();
        for order in self.orders.values().filter(|o| o.side == side) {
            let entry = levels.entry(order.price).or_insert((0, 0));
            entry.0 += order.qty;
            entry.1 += 1;
        }
        let mut out: Vec<(u64, u64, u32)> = levels
            .into_iter()
            .map(|(price, (qty, count))| (price, qty, count))
            .collect();
        if side == Side::Bid {
            out.reverse();
        }
        out
    }

    /// Transition from `Continuous` to `OpeningAuction`.
    pub fn enter_opening_auction(&mut self) -> Option<Vec<ExecutionEvent>> {
        if self.phase != SessionPhase::Continuous {
            return None;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.phase = SessionPhase::OpeningAuction;
        Some(vec![ExecutionEvent::PhaseChanged {
            seq,
            phase: SessionPhase::OpeningAuction,
        }])
    }

    fn solve_auction_clearing_price(
        &self,
        reference_price: Option<u64>,
        grid_start_tick: u64,
    ) -> (u64, u128) {
        let best_bid = self.best(Side::Bid).map(|(p, _)| p);
        let best_ask = self.best(Side::Ask).map(|(p, _)| p);
        let (Some(bb), Some(ba)) = (best_bid, best_ask) else {
            let fallback = reference_price
                .or(best_bid)
                .or(best_ask)
                .unwrap_or(grid_start_tick);
            return (fallback, 0);
        };
        if bb < ba {
            let fallback = reference_price.unwrap_or(bb);
            return (fallback, 0);
        }
        let mut candidates: Vec<u64> = self
            .orders
            .values()
            .filter(|o| o.price >= ba && o.price <= bb)
            .map(|o| o.price)
            .collect();
        candidates.sort_unstable();
        candidates.dedup();
        let mut best_price = ba;
        let mut best_matched = 0u128;
        let mut best_imbalance = u128::MAX;
        let mut best_ref_dist = u64::MAX;
        for p in candidates {
            let cum_bid: u128 = self
                .orders
                .values()
                .filter(|o| o.side == Side::Bid && o.price >= p)
                .map(|o| u128::from(o.qty) + u128::from(o.hidden_qty))
                .sum();
            let cum_ask: u128 = self
                .orders
                .values()
                .filter(|o| o.side == Side::Ask && o.price <= p)
                .map(|o| u128::from(o.qty) + u128::from(o.hidden_qty))
                .sum();
            let matched = cum_bid.min(cum_ask);
            let imbalance = cum_bid.abs_diff(cum_ask);
            let ref_dist = reference_price.map_or(0, |r| p.abs_diff(r));
            let better = matched > best_matched
                || (matched == best_matched
                    && (imbalance < best_imbalance
                        || (imbalance == best_imbalance
                            && (ref_dist < best_ref_dist
                                || (ref_dist == best_ref_dist && p < best_price)))));
            if better {
                best_price = p;
                best_matched = matched;
                best_imbalance = imbalance;
                best_ref_dist = ref_dist;
            }
        }
        (best_price, best_matched)
    }

    /// Solve the uniform-price opening call auction and return to `Continuous`.
    #[allow(
        clippy::cast_possible_truncation,
        reason = "test oracle quantities fit u64"
    )]
    pub fn uncross_opening_auction(
        &mut self,
        reference_price: Option<u64>,
        grid_start_tick: u64,
    ) -> Option<Vec<ExecutionEvent>> {
        if self.phase != SessionPhase::OpeningAuction {
            return None;
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        let (clearing_price, matched_total) =
            self.solve_auction_clearing_price(reference_price, grid_start_tick);

        let mut events = Vec::new();
        let mut rem_to_match = matched_total;
        while rem_to_match > 0 {
            let b_id = *self
                .orders
                .iter()
                .filter(|(_, o)| o.side == Side::Bid)
                .max_by(|(_, a), (_, b)| {
                    a.price
                        .cmp(&b.price)
                        .then_with(|| b.arrival.cmp(&a.arrival))
                })
                .expect("crossed bid")
                .0;
            let a_id = *self
                .orders
                .iter()
                .filter(|(_, o)| o.side == Side::Ask)
                .min_by(|(_, a), (_, b)| {
                    a.price
                        .cmp(&b.price)
                        .then_with(|| a.arrival.cmp(&b.arrival))
                })
                .expect("crossed ask")
                .0;
            let b_ord = self.orders[&b_id];
            let a_ord = self.orders[&a_id];
            let b_tot = u128::from(b_ord.qty) + u128::from(b_ord.hidden_qty);
            let a_tot = u128::from(a_ord.qty) + u128::from(a_ord.hidden_qty);
            let fill = b_tot.min(a_tot).min(rem_to_match) as u64;
            rem_to_match -= u128::from(fill);

            let consume = |orders: &mut BTreeMap<u64, RefOrder>, oid: u64, filled: u64| -> bool {
                let ord = *orders.get(&oid).expect("order exists");
                let total = ord.qty + ord.hidden_qty;
                if filled >= total {
                    orders.remove(&oid);
                    true
                } else {
                    let rem = total - filled;
                    let (vis, hid) = if ord.peak_qty > 0 {
                        let v = rem.min(ord.peak_qty);
                        (v, rem - v)
                    } else {
                        (rem, 0)
                    };
                    let mut updated = ord;
                    updated.qty = vis;
                    updated.hidden_qty = hid;
                    orders.insert(oid, updated);
                    false
                }
            };

            let b_done = consume(&mut self.orders, b_id, fill);
            let a_done = consume(&mut self.orders, a_id, fill);
            events.push(ExecutionEvent::Trade {
                seq,
                maker_order_id: OrderId(a_id),
                taker_order_id: OrderId(b_id),
                price: clearing_price,
                qty: fill,
            });
            if b_done {
                events.push(ExecutionEvent::Filled {
                    seq,
                    order_id: OrderId(b_id),
                });
            }
            if a_done {
                events.push(ExecutionEvent::Filled {
                    seq,
                    order_id: OrderId(a_id),
                });
            }
        }

        self.phase = SessionPhase::Continuous;
        events.push(ExecutionEvent::AuctionUncrossed {
            seq,
            clearing_price,
            matched_qty: matched_total as u64,
        });
        events.push(ExecutionEvent::PhaseChanged {
            seq,
            phase: SessionPhase::Continuous,
        });
        Some(events)
    }
}
