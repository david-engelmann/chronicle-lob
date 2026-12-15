//! Opening call auction phase transitions and uniform-price uncrossing.
//!
//! Accumulates resting `Limit` and `Iceberg` orders on separated bid and
//! ask level arrays without matching (`SessionPhase::OpeningAuction`), then
//! solves the uniform clearing price and uncrosses atomically in zero heap
//! allocations before returning the book to `SessionPhase::Continuous`.

use crate::arena::NIL;
use crate::error::BookError;
use crate::events::{EventBuffer, ExecutionEvent};
use crate::types::{OrderId, OrderType, ParticipantId, SessionPhase, Side};

use super::{Book, split_order_qty};

impl Book {
    /// Transition from `Continuous` to `OpeningAuction`.
    ///
    /// # Errors
    ///
    /// Returns [`BookError::InvalidPhase`] when already in `OpeningAuction`, or
    /// [`BookError::EventBufferFull`] if `events` has no free slot.
    pub fn enter_opening_auction(
        &mut self,
        events: &mut EventBuffer<'_>,
    ) -> Result<usize, BookError> {
        if self.phase != SessionPhase::Continuous {
            return Err(BookError::InvalidPhase {
                expected: SessionPhase::Continuous,
                actual: self.phase,
            });
        }
        if events.remaining() < 1 {
            return Err(BookError::EventBufferFull {
                needed: 1,
                available: events.remaining(),
            });
        }
        let seq = self.take_seq()?;
        self.phase = SessionPhase::OpeningAuction;
        events.emit(ExecutionEvent::PhaseChanged {
            seq,
            phase: SessionPhase::OpeningAuction,
        });
        Ok(1)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors add_order parameters during opening auction accumulation"
    )]
    pub(crate) fn execute_add_opening_auction(
        &mut self,
        order_id: OrderId,
        participant: ParticipantId,
        side: Side,
        order_type: OrderType,
        price_idx: u32,
        qty: u64,
        events: &mut EventBuffer<'_>,
    ) -> Result<usize, BookError> {
        if !matches!(order_type, OrderType::Limit | OrderType::Iceberg { .. }) {
            return Err(BookError::OrderTypeNotAllowedInPhase {
                order_type,
                phase: self.phase,
            });
        }
        if events.remaining() < 1 {
            return Err(BookError::EventBufferFull {
                needed: 1,
                available: events.remaining(),
            });
        }
        if self.arena.free_count() == 0 {
            return Err(BookError::CapacityFull {
                max_orders: self.config.max_orders,
            });
        }
        let (vis, hid, peak) = split_order_qty(order_type, qty);
        let lvl = self.side_levels(side);
        if lvl.qty[price_idx as usize].checked_add(vis).is_none()
            || lvl.hidden_qty[price_idx as usize]
                .checked_add(hid)
                .is_none()
        {
            return Err(BookError::ArithmeticOverflow {
                what: "price level quantity",
            });
        }
        let seq = self.take_seq()?;
        self.rest_order_with_reserve(order_id, participant, side, price_idx, vis, hid, peak);
        events.emit(ExecutionEvent::Accepted { seq, order_id });
        Ok(1)
    }

    /// Solve the uniform-price opening call auction and transition back to
    /// `SessionPhase::Continuous` atomically in zero heap allocations.
    ///
    /// Maximizes matched volume (`min(cum_bid, cum_ask)`), breaking ties by
    /// minimum order imbalance (`|cum_bid - cum_ask|`), then closest distance
    /// to `reference_price` when provided, then lowest clearing tick.
    ///
    /// # Errors
    ///
    /// Returns [`BookError::InvalidPhase`] when not in `OpeningAuction`,
    /// [`BookError::ArithmeticOverflow`] if matched volume exceeds `u64`, or
    /// [`BookError::EventBufferFull`] if `events` cannot hold all trades,
    /// fills, `AuctionUncrossed`, and `PhaseChanged`.
    pub fn uncross_opening_auction(
        &mut self,
        reference_price: Option<u64>,
        events: &mut EventBuffer<'_>,
    ) -> Result<usize, BookError> {
        if self.phase != SessionPhase::OpeningAuction {
            return Err(BookError::InvalidPhase {
                expected: SessionPhase::OpeningAuction,
                actual: self.phase,
            });
        }
        let (clearing_price, matched_u128) = self.solve_clearing_price(reference_price);
        let matched_qty =
            u64::try_from(matched_u128).map_err(|_| BookError::ArithmeticOverflow {
                what: "auction matched quantity",
            })?;
        let trade_and_fill_events = self.count_auction_events(matched_u128);
        let needed = trade_and_fill_events + 2;
        if events.remaining() < needed {
            return Err(BookError::EventBufferFull {
                needed,
                available: events.remaining(),
            });
        }
        let seq = self.take_seq()?;
        let written_before = events.written().len();
        if matched_u128 > 0 {
            self.execute_auction_fills(matched_u128, clearing_price, seq, events);
        }
        self.phase = SessionPhase::Continuous;
        events.emit(ExecutionEvent::AuctionUncrossed {
            seq,
            clearing_price,
            matched_qty,
        });
        events.emit(ExecutionEvent::PhaseChanged {
            seq,
            phase: SessionPhase::Continuous,
        });
        Ok(events.written().len() - written_before)
    }

    fn solve_clearing_price(&self, reference_price: Option<u64>) -> (u64, u128) {
        let (Some(best_bid_idx), Some(best_ask_idx)) = (self.bids.highest(), self.asks.lowest())
        else {
            let fallback = reference_price
                .or_else(|| self.best_bid().map(|(p, _)| p))
                .or_else(|| self.best_ask().map(|(p, _)| p))
                .unwrap_or(self.config.grid_start_tick);
            return (fallback, 0);
        };
        if best_bid_idx < best_ask_idx {
            let fallback = reference_price.unwrap_or_else(|| self.price_of_idx(best_bid_idx));
            return (fallback, 0);
        }
        let mut cum_bid = 0u128;
        let mut b_cur = Some(best_bid_idx);
        while let Some(b) = b_cur {
            if b < best_ask_idx {
                break;
            }
            let i = b as usize;
            cum_bid +=
                u128::from(self.bid_levels.qty[i]) + u128::from(self.bid_levels.hidden_qty[i]);
            b_cur = self.bids.highest_below(b);
        }

        let mut cum_ask = 0u128;
        let mut ask_next = Some(best_ask_idx);
        let mut bid_next = self.first_bid_at_or_above(best_ask_idx, best_bid_idx);
        let mut best_tick = best_ask_idx;
        let mut best_matched = 0u128;
        let mut best_imbalance = u128::MAX;
        let mut best_ref_dist = u64::MAX;

        loop {
            let next_tick = match (ask_next, bid_next) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };
            let Some(t) = next_tick else { break };
            if t > best_bid_idx {
                break;
            }
            let i = t as usize;
            let has_ask = ask_next == Some(t);
            let has_bid = bid_next == Some(t);
            if has_ask {
                cum_ask +=
                    u128::from(self.ask_levels.qty[i]) + u128::from(self.ask_levels.hidden_qty[i]);
                ask_next = self.asks.lowest_above(t);
            }
            let matched = cum_bid.min(cum_ask);
            let imbalance = cum_bid.abs_diff(cum_ask);
            let price = self.price_of_idx(t);
            let ref_dist = reference_price.map_or(0, |r| price.abs_diff(r));
            let better = matched > best_matched
                || (matched == best_matched
                    && (imbalance < best_imbalance
                        || (imbalance == best_imbalance
                            && (ref_dist < best_ref_dist
                                || (ref_dist == best_ref_dist && t < best_tick)))));
            if better {
                best_tick = t;
                best_matched = matched;
                best_imbalance = imbalance;
                best_ref_dist = ref_dist;
            }
            if has_bid {
                cum_bid -=
                    u128::from(self.bid_levels.qty[i]) + u128::from(self.bid_levels.hidden_qty[i]);
                bid_next = if t < best_bid_idx {
                    self.next_bid_above(t, best_bid_idx)
                } else {
                    None
                };
            }
        }
        (self.price_of_idx(best_tick), best_matched)
    }

    fn first_bid_at_or_above(&self, min_idx: u32, max_idx: u32) -> Option<u32> {
        let mut cur = self.bids.highest()?;
        let mut prev = None;
        while cur >= min_idx {
            prev = Some(cur);
            if cur == min_idx {
                break;
            }
            let Some(next) = self.bids.highest_below(cur) else {
                break;
            };
            cur = next;
        }
        prev.filter(|&p| p <= max_idx)
    }

    fn next_bid_above(&self, strictly_above: u32, max_idx: u32) -> Option<u32> {
        let mut cur = self.bids.highest()?;
        let mut prev = None;
        while cur > strictly_above {
            prev = Some(cur);
            let Some(next) = self.bids.highest_below(cur) else {
                break;
            };
            cur = next;
        }
        prev.filter(|&p| p <= max_idx)
    }

    fn count_auction_events(&self, mut rem_to_match: u128) -> usize {
        if rem_to_match == 0 {
            return 0;
        }
        let mut bid_idx = self.bids.highest();
        let mut ask_idx = self.asks.lowest();
        let mut bid_slot = bid_idx.map_or(NIL, |i| self.bid_levels.head[i as usize]);
        let mut ask_slot = ask_idx.map_or(NIL, |i| self.ask_levels.head[i as usize]);
        let mut bid_rem = self.slot_total_qty(bid_slot);
        let mut ask_rem = self.slot_total_qty(ask_slot);
        let mut count = 0usize;

        while rem_to_match > 0 {
            let fill = bid_rem.min(ask_rem).min(rem_to_match);
            debug_assert!(fill > 0);
            count += 1; // Trade
            rem_to_match -= fill;
            bid_rem -= fill;
            ask_rem -= fill;
            if bid_rem == 0 {
                count += 1; // Filled bid
                (bid_idx, bid_slot, bid_rem) =
                    self.advance_auction_cursor(Side::Bid, bid_idx, bid_slot);
            }
            if ask_rem == 0 {
                count += 1; // Filled ask
                (ask_idx, ask_slot, ask_rem) =
                    self.advance_auction_cursor(Side::Ask, ask_idx, ask_slot);
            }
        }
        count
    }

    fn execute_auction_fills(
        &mut self,
        mut rem_to_match: u128,
        clearing_price: u64,
        seq: u64,
        events: &mut EventBuffer<'_>,
    ) {
        while rem_to_match > 0 {
            let b_idx = self.bids.highest().expect("crossed bid exists");
            let a_idx = self.asks.lowest().expect("crossed ask exists");
            let b_slot = self.bid_levels.head[b_idx as usize];
            let a_slot = self.ask_levels.head[a_idx as usize];
            let b_id = OrderId(self.arena.order_id[b_slot as usize]);
            let a_id = OrderId(self.arena.order_id[a_slot as usize]);
            let b_tot = self.slot_total_qty(b_slot);
            let a_tot = self.slot_total_qty(a_slot);
            let fill = u64::try_from(b_tot.min(a_tot).min(rem_to_match)).expect("fill fits u64");
            rem_to_match -= u128::from(fill);

            let b_exhausted = self.consume_auction_slot(b_slot, Side::Bid, fill);
            let a_exhausted = self.consume_auction_slot(a_slot, Side::Ask, fill);

            events.emit(ExecutionEvent::Trade {
                seq,
                maker_order_id: a_id,
                taker_order_id: b_id,
                price: clearing_price,
                qty: fill,
            });
            if b_exhausted {
                events.emit(ExecutionEvent::Filled {
                    seq,
                    order_id: b_id,
                });
            }
            if a_exhausted {
                events.emit(ExecutionEvent::Filled {
                    seq,
                    order_id: a_id,
                });
            }
        }
    }

    fn consume_auction_slot(&mut self, slot: u32, side: Side, fill: u64) -> bool {
        let s = slot as usize;
        let idx = self.arena.price_idx[s] as usize;
        let old_vis = self.arena.qty[s];
        let old_hid = self.arena.hidden_qty[s];
        let total = old_vis + old_hid;
        if fill >= total {
            self.detach(slot);
            return true;
        }
        let rem = total - fill;
        let peak = self.arena.peak_qty[s];
        let (new_vis, new_hid) = if peak > 0 {
            let v = rem.min(peak);
            (v, rem - v)
        } else {
            (rem, 0)
        };
        self.arena.qty[s] = new_vis;
        self.arena.hidden_qty[s] = new_hid;
        let lvl = self.side_levels_mut(side);
        lvl.qty[idx] = lvl.qty[idx] - old_vis + new_vis;
        lvl.hidden_qty[idx] = lvl.hidden_qty[idx] - old_hid + new_hid;
        false
    }

    fn slot_total_qty(&self, slot: u32) -> u128 {
        if slot == NIL {
            0
        } else {
            let s = slot as usize;
            u128::from(self.arena.qty[s]) + u128::from(self.arena.hidden_qty[s])
        }
    }

    fn advance_auction_cursor(
        &self,
        side: Side,
        mut level_idx: Option<u32>,
        slot: u32,
    ) -> (Option<u32>, u32, u128) {
        if slot != NIL {
            let next_slot = self.arena.next[slot as usize];
            if next_slot != NIL {
                return (level_idx, next_slot, self.slot_total_qty(next_slot));
            }
        }
        level_idx = match (side, level_idx) {
            (Side::Bid, Some(i)) => self.bids.highest_below(i),
            (Side::Ask, Some(i)) => self.asks.lowest_above(i),
            _ => None,
        };
        let head = level_idx.map_or(NIL, |i| self.side_levels(side).head[i as usize]);
        (level_idx, head, self.slot_total_qty(head))
    }
}
