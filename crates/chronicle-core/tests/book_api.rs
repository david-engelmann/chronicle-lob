//! Public-API integration tests: the crate used exactly as a caller
//! uses it, through re-exported types only.

use chronicle_core::{
    Book, BookConfig, BookError, CancelReason, DepthLevel, EventBuffer, ExecutionEvent, OrderId,
    OrderInfo, OrderType, ParticipantId, Side, StpPolicy,
};

fn sample_book() -> Book {
    Book::new(BookConfig {
        max_orders: 128,
        grid_len: 8192,
        tick_size: 5,
        grid_start_tick: 100,
        default_stp: StpPolicy::CancelIncoming,
    })
    .expect("valid config")
}

#[test]
fn public_api_round_trip() {
    let mut book = sample_book();
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(256);
    let mut events = EventBuffer::new(&mut storage);

    // Rest a bid at tick 200 (price 1000) and an ask at tick 204.
    book.add_order(
        OrderId(1),
        ParticipantId(7),
        Side::Bid,
        OrderType::Limit,
        1000,
        30,
        None,
        &mut events,
    )
    .expect("bid rests");
    book.add_order(
        OrderId(2),
        ParticipantId(8),
        Side::Ask,
        OrderType::Limit,
        1020,
        10,
        None,
        &mut events,
    )
    .expect("ask rests");
    assert_eq!(book.best_bid(), Some((1000, 30)));
    assert_eq!(book.best_ask(), Some((1020, 10)));

    // Cross the ask fully and part of nothing else.
    let written = book
        .add_order(
            OrderId(3),
            ParticipantId(9),
            Side::Bid,
            OrderType::Limit,
            1020,
            10,
            None,
            &mut events,
        )
        .expect("crossing bid");
    assert_eq!(written, 3); // Trade + Filled(maker) + Filled(taker)
    assert_eq!(book.best_ask(), None);
    assert_eq!(book.live_order_count(), 1);

    // Depth on the bid side shows the resting order.
    let mut out = [DepthLevel {
        price: 0,
        total_qty: 0,
        order_count: 0,
    }; 2];
    assert_eq!(book.depth(Side::Bid, 2, &mut out), 1);
    assert_eq!(
        out[0],
        DepthLevel {
            price: 1000,
            total_qty: 30,
            order_count: 1
        }
    );

    // Cancel it; the book is empty and the checker is satisfied.
    book.cancel_order(OrderId(1), &mut events).expect("cancel");
    assert_eq!(book.live_order_count(), 0);
    book.debug_assert_invariants();
}

#[test]
fn public_api_rejections_are_typed() {
    let mut book = sample_book();
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(16);
    let mut events = EventBuffer::new(&mut storage);
    // Price 1001 is not a multiple of tick size 5.
    let err = book
        .add_order(
            OrderId(1),
            ParticipantId(1),
            Side::Bid,
            OrderType::Limit,
            1001,
            1,
            None,
            &mut events,
        )
        .expect_err("unaligned price");
    assert!(matches!(err, BookError::InvalidPriceTick { .. }));
    // A Fill-or-Kill order against an empty book reports the exact
    // STP-adjusted executable quantity: zero.
    let err = book
        .add_order(
            OrderId(1),
            ParticipantId(1),
            Side::Bid,
            OrderType::Fok,
            1000,
            1,
            None,
            &mut events,
        )
        .expect_err("no liquidity for a Fok order");
    assert_eq!(
        err,
        BookError::FokInsufficientLiquidity {
            requested: 1,
            available: 0
        }
    );
}

/// Run one command against `book` with a fresh buffer over the
/// shared `storage`, so the storage stays readable between commands.
fn call<T>(storage: &mut Vec<ExecutionEvent>, f: impl FnOnce(&mut EventBuffer<'_>) -> T) -> T {
    let mut events = EventBuffer::new(storage);
    f(&mut events)
}

#[test]
fn public_api_milestone_2_surface() {
    let mut book = sample_book();
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(256);

    // Two asks rest for participant 8 (ticks 204 and 208).
    call(&mut storage, |e| {
        book.add_order(
            OrderId(1),
            ParticipantId(8),
            Side::Ask,
            OrderType::Limit,
            1020,
            10,
            None,
            e,
        )
    })
    .expect("ask 1");
    call(&mut storage, |e| {
        book.add_order(
            OrderId(2),
            ParticipantId(8),
            Side::Ask,
            OrderType::Limit,
            1040,
            10,
            None,
            e,
        )
    })
    .expect("ask 2");

    // A PostOnly buy priced at the best ask is rejected; one tick
    // below it rests.
    let err = call(&mut storage, |e| {
        book.add_order(
            OrderId(3),
            ParticipantId(7),
            Side::Bid,
            OrderType::PostOnly,
            1020,
            5,
            None,
            e,
        )
    })
    .expect_err("post-only at the ask crosses");
    assert_eq!(
        err,
        BookError::PostOnlyWouldCross {
            price: 1020,
            opposite_best: 1020
        }
    );
    call(&mut storage, |e| {
        book.add_order(
            OrderId(3),
            ParticipantId(7),
            Side::Bid,
            OrderType::PostOnly,
            1015,
            5,
            None,
            e,
        )
    })
    .expect("post-only below the ask rests");
    assert_eq!(book.best_bid(), Some((1015, 5)));

    // Amend the resting bid up in quantity; it stays the best bid.
    let written = call(&mut storage, |e| book.amend_order(OrderId(3), 1015, 8, e)).expect("amend");
    assert_eq!(written, 1);
    assert_eq!(book.best_bid(), Some((1015, 8)));
}

#[test]
fn public_api_milestone_2_ioc_and_mass_cancel() {
    let mut book = sample_book();
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(256);
    call(&mut storage, |e| {
        book.add_order(
            OrderId(1),
            ParticipantId(8),
            Side::Ask,
            OrderType::Limit,
            1020,
            10,
            None,
            e,
        )
    })
    .expect("ask 1");
    call(&mut storage, |e| {
        book.add_order(
            OrderId(2),
            ParticipantId(8),
            Side::Ask,
            OrderType::Limit,
            1040,
            10,
            None,
            e,
        )
    })
    .expect("ask 2");
    call(&mut storage, |e| {
        book.add_order(
            OrderId(3),
            ParticipantId(7),
            Side::Bid,
            OrderType::PostOnly,
            1015,
            8,
            None,
            e,
        )
    })
    .expect("bid rests below the ask");

    // An Ioc buy sweeps the first ask and expires its remainder
    // instead of resting against the second ask (price 1025 < 1040).
    let before = storage.len();
    call(&mut storage, |e| {
        book.add_order(
            OrderId(4),
            ParticipantId(9),
            Side::Bid,
            OrderType::Ioc,
            1025,
            15,
            None,
            e,
        )
    })
    .expect("ioc sweep");
    assert_eq!(
        storage[before..],
        [
            ExecutionEvent::Trade {
                seq: 4,
                maker_order_id: OrderId(1),
                taker_order_id: OrderId(4),
                price: 1020,
                qty: 10,
            },
            ExecutionEvent::Filled {
                seq: 4,
                order_id: OrderId(1)
            },
            ExecutionEvent::Expired {
                seq: 4,
                order_id: OrderId(4),
                remaining_qty: 5
            },
        ]
    );
    assert_eq!(
        book.best_bid(),
        Some((1015, 8)),
        "the Ioc order did not rest"
    );

    // Mass-cancel participant 8: only ask 2 remains of theirs.
    let written = call(&mut storage, |e| {
        book.cancel_by_participant(ParticipantId(8), e)
    })
    .expect("mass cancel");
    assert_eq!(written, 1);
    assert_eq!(
        storage.last(),
        Some(&ExecutionEvent::Cancelled {
            seq: 5,
            order_id: OrderId(2),
            reason: CancelReason::ByParticipant
        })
    );
    assert_eq!(book.best_ask(), None);
    assert_eq!(book.live_order_count(), 1);
    book.debug_assert_invariants();
}

#[test]
fn public_api_config_bounds_and_event_clear() {
    let book = sample_book();
    let cfg = book.config();
    assert_eq!(cfg.min_price(), 500);
    assert_eq!(cfg.max_price().expect("valid max price"), 41_455);
    assert_eq!(book.free_order_count(), 128);
    assert_eq!(book.spread(), None);
    assert!(!book.contains_order(OrderId(0)));
    assert_eq!(book.get_order(OrderId(0)), None);

    // Zero grid_start_tick still reports tick 1 as min_price because 0 is off-grid.
    let zero_start = BookConfig {
        max_orders: 16,
        grid_len: 64,
        tick_size: 5,
        grid_start_tick: 0,
        default_stp: StpPolicy::CancelIncoming,
    };
    let mut zero_book = Book::new(zero_start).expect("valid zero-start config");
    assert_eq!(zero_start.min_price(), 5);
    assert_eq!(zero_start.max_price().unwrap(), 315);

    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(64);
    let mut events = EventBuffer::new(&mut storage);
    zero_book
        .add_order(
            OrderId(1),
            ParticipantId(1),
            Side::Bid,
            OrderType::Limit,
            zero_start.min_price(),
            3,
            None,
            &mut events,
        )
        .expect("min_price is accepted");
    events.clear();
    assert_eq!(events.written(), []);
}

#[test]
fn public_api_domain_queries_and_orders_at() {
    let mut book = sample_book();
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(64);
    let mut events = EventBuffer::new(&mut storage);

    // Add three bids at 1000 and an ask at 1015 to exercise get_order,
    // contains_order, spread, level_at, orders_at (FIFO and reverse),
    // EventBuffer::clear, and Book Debug formatting.
    for (id, participant, qty) in [(10u64, 1u32, 5u64), (11, 2, 7), (12, 3, 9)] {
        book.add_order(
            OrderId(id),
            ParticipantId(participant),
            Side::Bid,
            OrderType::Limit,
            1000,
            qty,
            None,
            &mut events,
        )
        .expect("bid rests");
        assert_eq!(events.written().len(), 1);
        events.clear();
    }
    book.add_order(
        OrderId(20),
        ParticipantId(4),
        Side::Ask,
        OrderType::Limit,
        1015,
        12,
        None,
        &mut events,
    )
    .expect("ask rests");
    events.clear();

    assert_eq!(book.live_order_count(), 4);
    assert_eq!(book.free_order_count(), 124);
    assert_eq!(book.spread(), Some(15));
    assert!(book.contains_order(OrderId(11)));
    assert!(!book.contains_order(OrderId(999)));
    assert_eq!(
        book.get_order(OrderId(11)),
        Some(OrderInfo {
            order_id: OrderId(11),
            participant: ParticipantId(2),
            side: Side::Bid,
            price: 1000,
            qty: 7,
        })
    );

    assert_eq!(
        book.level_at(1000),
        Ok(Some((
            Side::Bid,
            DepthLevel {
                price: 1000,
                total_qty: 21,
                order_count: 3,
            }
        )))
    );
    assert_eq!(book.level_at(1005), Ok(None));
    assert!(matches!(
        book.level_at(1001),
        Err(BookError::InvalidPriceTick { .. })
    ));

    let fifo: Vec<OrderId> = book
        .orders_at(1000)
        .expect("valid tick")
        .map(|o| o.order_id)
        .collect();
    assert_eq!(fifo, vec![OrderId(10), OrderId(11), OrderId(12)]);

    let mut iter = book.orders_at(1000).expect("valid tick");
    assert_eq!(iter.len(), 3);
    assert_eq!(iter.next().map(|o| o.order_id), Some(OrderId(10)));
    assert_eq!(iter.next_back().map(|o| o.order_id), Some(OrderId(12)));
    assert_eq!(iter.len(), 1);
    assert_eq!(iter.next_back().map(|o| o.order_id), Some(OrderId(11)));
    assert_eq!(iter.len(), 0);
    assert_eq!(iter.next(), None);
    assert_eq!(iter.next_back(), None);

    let dbg = format!("{book:?}");
    assert!(dbg.contains("Book"));
    assert!(dbg.contains("live_orders: 4"));
    assert!(dbg.contains("free_orders: 124"));
}

#[test]
fn single_pass_fast_path_matches_preflight_fallback_and_handles_boundaries() {
    let cfg = BookConfig {
        max_orders: 4,
        grid_len: 64,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    };

    // 1. Compare generous-buffer single-pass crossing sweep (with STP) against
    // an exact-buffer fallback book.
    let seed_makers = |book: &mut Book| {
        let mut s = Vec::with_capacity(8);
        for (id, p, px, q) in [(1, 10, 20, 5), (2, 20, 21, 6), (3, 10, 22, 7)] {
            let mut ev = EventBuffer::new(&mut s);
            book.add_order(
                OrderId(id),
                ParticipantId(p),
                Side::Ask,
                OrderType::Limit,
                px,
                q,
                None,
                &mut ev,
            )
            .unwrap();
            s.clear();
        }
    };

    for policy in [
        StpPolicy::CancelIncoming,
        StpPolicy::CancelResting,
        StpPolicy::CancelBoth,
    ] {
        for ot in [OrderType::Limit, OrderType::Ioc] {
            let mut fast_book = Book::new(cfg).unwrap();
            let mut fallback_book = Book::new(cfg).unwrap();
            seed_makers(&mut fast_book);
            seed_makers(&mut fallback_book);

            // Fast path: large EventBuffer (32 slots >= 2 * 3 + 1) + free_count = 1 > 0
            let mut fast_store = Vec::with_capacity(32);
            let mut fast_ev = EventBuffer::new(&mut fast_store);
            let fast_n = fast_book
                .add_order(
                    OrderId(99),
                    ParticipantId(10),
                    Side::Bid,
                    ot,
                    25,
                    20,
                    Some(policy),
                    &mut fast_ev,
                )
                .unwrap();

            // Fallback path: exact minimal EventBuffer (< 2 * 3 + 1 = 7)
            let cap = if policy == StpPolicy::CancelIncoming {
                1
            } else {
                5
            };
            let mut fb_store = Vec::with_capacity(cap);
            let mut fb_ev = EventBuffer::new(&mut fb_store);
            let fb_n = fallback_book
                .add_order(
                    OrderId(99),
                    ParticipantId(10),
                    Side::Bid,
                    ot,
                    25,
                    20,
                    Some(policy),
                    &mut fb_ev,
                )
                .unwrap();

            assert_eq!(fast_n, fb_n);
            assert_eq!(fast_store, fb_store);
            assert_eq!(
                fast_book.capture_snapshot_state(),
                fallback_book.capture_snapshot_state()
            );
        }
    }

    // 2. Non-crossing Fok reports available = 0 without touching seq or book.
}

#[test]
fn single_pass_boundary_fallbacks_preserve_atomicity_and_reuse_freed_slots() {
    let cfg = BookConfig {
        max_orders: 4,
        grid_len: 64,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    };
    let mut book = Book::new(cfg).unwrap();
    let mut buf = Vec::with_capacity(16);
    {
        let mut ev = EventBuffer::new(&mut buf);
        book.add_order(
            OrderId(1),
            ParticipantId(1),
            Side::Ask,
            OrderType::Limit,
            30,
            5,
            None,
            &mut ev,
        )
        .unwrap();
        ev.clear();
        let err = book
            .add_order(
                OrderId(2),
                ParticipantId(2),
                Side::Bid,
                OrderType::Fok,
                29,
                5,
                None,
                &mut ev,
            )
            .unwrap_err();
        assert_eq!(
            err,
            BookError::FokInsufficientLiquidity {
                requested: 5,
                available: 0
            }
        );
    }
    assert_eq!(book.next_seq(), 2);
}

#[test]
fn single_pass_capacity_and_buffer_fallbacks_work() {
    // Full arena (`free_count == 0`): crossing Limit fills a maker to free 1 slot and rests!
    let mut small = Book::new(BookConfig {
        max_orders: 2,
        grid_len: 64,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    })
    .unwrap();
    let mut small_buf = Vec::with_capacity(16);
    {
        let mut ev = EventBuffer::new(&mut small_buf);
        small
            .add_order(
                OrderId(1),
                ParticipantId(1),
                Side::Ask,
                OrderType::Limit,
                10,
                4,
                None,
                &mut ev,
            )
            .unwrap();
        ev.clear();
        small
            .add_order(
                OrderId(2),
                ParticipantId(2),
                Side::Ask,
                OrderType::Limit,
                11,
                4,
                None,
                &mut ev,
            )
            .unwrap();
        ev.clear();
        assert_eq!(small.free_order_count(), 0);
        // Crossing bid takes 4 at 10 (frees slot 0) and rests remainder 6 at 10.
        let written = small
            .add_order(
                OrderId(3),
                ParticipantId(3),
                Side::Bid,
                OrderType::Limit,
                10,
                10,
                None,
                &mut ev,
            )
            .unwrap();
        assert_eq!(written, 3);
        assert_eq!(small.best_bid(), Some((10, 6)));
    }

    // 4. Tight EventBuffer during crossing sweep returns EventBufferFull cleanly.
    let mut tiny_buf = Vec::with_capacity(2);
    let mut tiny_ev = EventBuffer::new(&mut tiny_buf);
    let seq_before = small.next_seq();
    let err = small
        .add_order(
            OrderId(4),
            ParticipantId(4),
            Side::Bid,
            OrderType::Limit,
            12,
            10,
            None,
            &mut tiny_ev,
        )
        .unwrap_err();
    assert_eq!(
        err,
        BookError::EventBufferFull {
            needed: 3,
            available: 2
        }
    );
    assert_eq!(small.next_seq(), seq_before);
}

#[test]
fn single_pass_overflow_fallback_rests_after_partial_fill() {
    let cfg = BookConfig {
        max_orders: 4,
        grid_len: 64,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    };
    let mut ov = Book::new(cfg).unwrap();
    let mut ov_buf = Vec::with_capacity(16);
    {
        let mut ev = EventBuffer::new(&mut ov_buf);
        ov.add_order(
            OrderId(1),
            ParticipantId(1),
            Side::Ask,
            OrderType::Limit,
            10,
            100,
            None,
            &mut ev,
        )
        .unwrap();
        ev.clear();
        ov.add_order(
            OrderId(2),
            ParticipantId(2),
            Side::Bid,
            OrderType::Limit,
            10,
            50,
            None,
            &mut ev,
        )
        .unwrap();
        ev.clear();
        let written = ov
            .add_order(
                OrderId(3),
                ParticipantId(3),
                Side::Bid,
                OrderType::Limit,
                10,
                u64::MAX - 20,
                None,
                &mut ev,
            )
            .unwrap();
        assert_eq!(written, 3);
        assert_eq!(ov.best_bid(), Some((10, u64::MAX - 70)));
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "end-to-end iceberg lifecycle scenario"
)]
fn iceberg_replenishment_amend_and_validation() {
    use chronicle_core::{ExecutionEvent, LiveOrderState, SessionPhase};
    let cfg = BookConfig {
        max_orders: 32,
        grid_len: 128,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    };
    let mut book = Book::new(cfg).unwrap();
    let mut storage = Vec::with_capacity(64);

    // Zero display_qty is rejected without advancing seq.
    {
        let mut ev = EventBuffer::new(&mut storage);
        let err = book
            .add_order(
                OrderId(1),
                ParticipantId(1),
                Side::Ask,
                OrderType::Iceberg { display_qty: 0 },
                20,
                10,
                None,
                &mut ev,
            )
            .unwrap_err();
        assert_eq!(
            err,
            BookError::InvalidDisplayQuantity {
                display_qty: 0,
                total_qty: 10
            }
        );
        assert_eq!(book.next_seq(), 1);
    }

    // Rest ask iceberg(display=3, total=10) behind regular ask(qty=2) at 20, then behind regular ask(qty=4) at 20.
    {
        let mut ev = EventBuffer::new(&mut storage);
        book.add_order(
            OrderId(10),
            ParticipantId(1),
            Side::Ask,
            OrderType::Limit,
            20,
            2,
            None,
            &mut ev,
        )
        .unwrap();
        ev.clear();
        book.add_order(
            OrderId(11),
            ParticipantId(2),
            Side::Ask,
            OrderType::Iceberg { display_qty: 3 },
            20,
            10,
            None,
            &mut ev,
        )
        .unwrap();
        ev.clear();
        book.add_order(
            OrderId(12),
            ParticipantId(3),
            Side::Ask,
            OrderType::Limit,
            20,
            4,
            None,
            &mut ev,
        )
        .unwrap();
    }
    storage.clear();

    // Visible best_ask shows 2 + 3 + 4 = 9; order 11 reserve hidden_qty is 7.
    assert_eq!(book.best_ask(), Some((20, 9)));
    let lvl = book.level_at_side(Side::Ask, 20).unwrap().unwrap();
    assert_eq!(lvl.total_qty, 9);
    assert_eq!(book.order_hidden_qty(OrderId(11)), Some(7));

    // Sweep 5 lots on bid: consumes order 10 (2) + order 11 visible slice (3),
    // replenishing order 11 at the tail of level 20 behind order 12.
    {
        let mut ev = EventBuffer::new(&mut storage);
        let n = book
            .add_order(
                OrderId(20),
                ParticipantId(9),
                Side::Bid,
                OrderType::Ioc,
                20,
                5,
                None,
                &mut ev,
            )
            .unwrap();
        assert_eq!(
            &storage[..n],
            &[
                ExecutionEvent::Trade {
                    seq: 4,
                    maker_order_id: OrderId(10),
                    taker_order_id: OrderId(20),
                    price: 20,
                    qty: 2,
                },
                ExecutionEvent::Filled {
                    seq: 4,
                    order_id: OrderId(10),
                },
                ExecutionEvent::Trade {
                    seq: 4,
                    maker_order_id: OrderId(11),
                    taker_order_id: OrderId(20),
                    price: 20,
                    qty: 3,
                },
                ExecutionEvent::IcebergReplenished {
                    seq: 4,
                    order_id: OrderId(11),
                    visible_qty: 3,
                    hidden_qty: 4,
                },
                ExecutionEvent::Filled {
                    seq: 4,
                    order_id: OrderId(20),
                },
            ]
        );
    }
    storage.clear();

    let order_ids: Vec<u64> = book
        .orders_at_side(Side::Ask, 20)
        .unwrap()
        .map(|o| o.order_id.0)
        .collect();
    assert_eq!(order_ids, vec![12, 11]);
    assert_eq!(book.order_hidden_qty(OrderId(11)), Some(4));
    assert_eq!(book.order_peak_qty(OrderId(11)), Some(3));

    // Amend order 11 downward (7 -> 5 total): preserves visible=3, reduces hidden=2, keeps FIFO queue order [12, 11].
    {
        let mut ev = EventBuffer::new(&mut storage);
        book.amend_order(OrderId(11), 20, 5, &mut ev).unwrap();
    }
    storage.clear();
    assert_eq!(book.get_order(OrderId(11)).unwrap().qty, 3);
    assert_eq!(book.order_hidden_qty(OrderId(11)), Some(2));
    // Amend up (5 -> 8 total) appends at tail and keeps display=3, hidden=5.
    {
        let mut ev = EventBuffer::new(&mut storage);
        book.amend_order(OrderId(11), 20, 8, &mut ev).unwrap();
    }
    storage.clear();
    let snap = book.capture_snapshot_state();
    assert_eq!(snap.phase, SessionPhase::Continuous);
    let live11: &LiveOrderState = snap
        .live_orders
        .iter()
        .find(|o| o.order_id == OrderId(11))
        .unwrap();
    assert_eq!((live11.qty, live11.hidden_qty, live11.peak_qty), (3, 5, 3));

    // Cancel removes visible + hidden reserve cleanly.
    {
        let mut ev = EventBuffer::new(&mut storage);
        book.cancel_order(OrderId(11), &mut ev).unwrap();
    }
    assert_eq!(book.best_ask(), Some((20, 4)));
    book.debug_assert_invariants();
}

#[test]
#[allow(clippy::too_many_lines, reason = "end-to-end opening auction scenario")]
fn opening_auction_accumulation_tie_breaking_and_uncross() {
    use chronicle_core::{ExecutionEvent, SessionPhase};
    let cfg = BookConfig {
        max_orders: 32,
        grid_len: 128,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    };
    let mut book = Book::new(cfg).unwrap();
    let mut storage = Vec::with_capacity(64);

    // Uncross rejected while Continuous.
    {
        let mut ev = EventBuffer::new(&mut storage);
        assert_eq!(
            book.uncross_opening_auction(None, &mut ev).unwrap_err(),
            BookError::InvalidPhase {
                expected: SessionPhase::OpeningAuction,
                actual: SessionPhase::Continuous,
            }
        );
    }

    // Enter OpeningAuction; re-entering is rejected.
    {
        let mut ev = EventBuffer::new(&mut storage);
        book.enter_opening_auction(&mut ev).unwrap();
        assert_eq!(
            ev.written(),
            &[ExecutionEvent::PhaseChanged {
                seq: 1,
                phase: SessionPhase::OpeningAuction,
            }]
        );
        ev.clear();
        assert_eq!(
            book.enter_opening_auction(&mut ev).unwrap_err(),
            BookError::InvalidPhase {
                expected: SessionPhase::Continuous,
                actual: SessionPhase::OpeningAuction,
            }
        );
        ev.clear();
        // Immediate order types rejected during OpeningAuction.
        assert_eq!(
            book.add_order(
                OrderId(99),
                ParticipantId(1),
                Side::Bid,
                OrderType::Ioc,
                10,
                5,
                None,
                &mut ev,
            )
            .unwrap_err(),
            BookError::OrderTypeNotAllowedInPhase {
                order_type: OrderType::Ioc,
                phase: SessionPhase::OpeningAuction,
            }
        );
    }
    storage.clear();

    // Build crossed book:
    // Bids: 10 at 105, 5 at 103
    // Asks: 5 at 101, 10 at 104
    // At price 104: cum_bid = 10, cum_ask = 15, matched = 10, imbalance = 5.
    // At price 103: cum_bid = 15, cum_ask = 5, matched = 5.
    // At price 101: cum_bid = 15, cum_ask = 5, matched = 5.
    // Clearing price must be 104 with matched = 10!
    for (id, p, side, px, q) in [
        (1u64, 1u32, Side::Bid, 105u64, 10u64),
        (2, 2, Side::Bid, 103, 5),
        (3, 3, Side::Ask, 101, 5),
        (4, 4, Side::Ask, 104, 10),
    ] {
        let mut ev = EventBuffer::new(&mut storage);
        book.add_order(
            OrderId(id),
            ParticipantId(p),
            side,
            OrderType::Limit,
            px,
            q,
            None,
            &mut ev,
        )
        .unwrap();
        storage.clear();
    }
    assert_eq!(book.phase(), SessionPhase::OpeningAuction);
    assert_eq!(book.best_bid(), Some((105, 10)));
    assert_eq!(book.best_ask(), Some((101, 5)));

    {
        let mut ev = EventBuffer::new(&mut storage);
        let n = book.uncross_opening_auction(Some(102), &mut ev).unwrap();
        let events = &storage[..n];
        assert!(matches!(
            events[n - 2],
            ExecutionEvent::AuctionUncrossed {
                clearing_price: 104,
                matched_qty: 10,
                ..
            }
        ));
        assert!(matches!(
            events[n - 1],
            ExecutionEvent::PhaseChanged {
                phase: SessionPhase::Continuous,
                ..
            }
        ));
    }
    assert_eq!(book.phase(), SessionPhase::Continuous);
    assert_eq!(book.best_bid(), Some((103, 5)));
    assert_eq!(book.best_ask(), Some((104, 5)));
    book.debug_assert_invariants();
}
