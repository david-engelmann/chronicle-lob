//! Head-to-head comparison of `chronicle_core::Book` against a naive
//! heap-allocated `BTreeMap<u64, VecDeque<BenchOrder>>` + `HashMap`
//! book on add/cancel streams, 60-level sweep, and 100-level L2 depth.

#![forbid(unsafe_code)]
#![allow(
    missing_docs,
    reason = "criterion_group! generates the bench entry function without documentation"
)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hint::black_box;

use chronicle_core::{
    Book, BookConfig, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderType, ParticipantId,
    Side, StpPolicy,
};
use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};

#[derive(Clone, Copy)]
struct BenchOrder {
    order_id: u64,
    qty: u64,
}

struct BTreeBook {
    bids: BTreeMap<u64, VecDeque<BenchOrder>>,
    asks: BTreeMap<u64, VecDeque<BenchOrder>>,
    index: HashMap<u64, (Side, u64)>,
}

impl BTreeBook {
    fn new() -> Self {
        Self {
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            index: HashMap::new(),
        }
    }

    fn add_limit(&mut self, order_id: u64, side: Side, price: u64, mut qty: u64) -> u64 {
        let mut trades = 0u64;
        match side {
            Side::Bid => {
                while qty > 0 {
                    let Some((&best_px, _)) = self.asks.first_key_value() else {
                        break;
                    };
                    if best_px > price {
                        break;
                    }
                    let empty = {
                        let queue = self.asks.get_mut(&best_px).expect("level exists");
                        while qty > 0 {
                            let Some(front) = queue.front_mut() else {
                                break;
                            };
                            let fill = qty.min(front.qty);
                            front.qty -= fill;
                            qty -= fill;
                            trades += 1;
                            if front.qty == 0 {
                                let popped = queue.pop_front().expect("front");
                                self.index.remove(&popped.order_id);
                            }
                        }
                        queue.is_empty()
                    };
                    if empty {
                        self.asks.remove(&best_px);
                    }
                }
                if qty > 0 {
                    self.index.insert(order_id, (Side::Bid, price));
                    self.bids
                        .entry(price)
                        .or_default()
                        .push_back(BenchOrder { order_id, qty });
                }
            }
            Side::Ask => {
                while qty > 0 {
                    let Some((&best_px, _)) = self.bids.last_key_value() else {
                        break;
                    };
                    if best_px < price {
                        break;
                    }
                    let empty = {
                        let queue = self.bids.get_mut(&best_px).expect("level exists");
                        while qty > 0 {
                            let Some(front) = queue.front_mut() else {
                                break;
                            };
                            let fill = qty.min(front.qty);
                            front.qty -= fill;
                            qty -= fill;
                            trades += 1;
                            if front.qty == 0 {
                                let popped = queue.pop_front().expect("front");
                                self.index.remove(&popped.order_id);
                            }
                        }
                        queue.is_empty()
                    };
                    if empty {
                        self.bids.remove(&best_px);
                    }
                }
                if qty > 0 {
                    self.index.insert(order_id, (Side::Ask, price));
                    self.asks
                        .entry(price)
                        .or_default()
                        .push_back(BenchOrder { order_id, qty });
                }
            }
        }
        trades
    }

    fn cancel(&mut self, order_id: u64) -> bool {
        let Some((side, price)) = self.index.remove(&order_id) else {
            return false;
        };
        let levels = match side {
            Side::Bid => &mut self.bids,
            Side::Ask => &mut self.asks,
        };
        if let Some(queue) = levels.get_mut(&price) {
            if let Some(pos) = queue.iter().position(|o| o.order_id == order_id) {
                queue.remove(pos);
            }
            if queue.is_empty() {
                levels.remove(&price);
            }
            return true;
        }
        false
    }

    fn depth_bids(&self, max_levels: usize, out: &mut [DepthLevel]) -> usize {
        let mut written = 0usize;
        for (&price, queue) in self.bids.iter().rev().take(max_levels) {
            let total_qty = queue.iter().map(|o| o.qty).sum();
            out[written] = DepthLevel {
                price,
                total_qty,
                order_count: u32::try_from(queue.len()).unwrap_or(u32::MAX),
            };
            written += 1;
        }
        written
    }
}

const STREAM: u64 = 1_000;
const STREAM_FIRST_ID: u64 = 20_000;

const fn chronicle_cfg() -> BookConfig {
    BookConfig {
        max_orders: 32_768,
        grid_len: 640,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    }
}

fn setup_chronicle_occupied() -> (Book, Vec<ExecutionEvent>) {
    let mut book = Book::new(chronicle_cfg()).expect("book");
    let mut storage = Vec::with_capacity(64);
    let mut id = 0u64;
    for level in 0..120u64 {
        for _ in 0..50 {
            id += 1;
            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(id),
                ParticipantId(u32::try_from(level % 16).unwrap_or(0)),
                Side::Bid,
                OrderType::Limit,
                100 + level,
                10,
                None,
                &mut events,
            )
            .expect("bid");
            storage.clear();
        }
        for _ in 0..50 {
            id += 1;
            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(id),
                ParticipantId(u32::try_from(level % 16).unwrap_or(0)),
                Side::Ask,
                OrderType::Limit,
                221 + level,
                10,
                None,
                &mut events,
            )
            .expect("ask");
            storage.clear();
        }
    }
    (book, storage)
}

fn setup_btree_occupied() -> BTreeBook {
    let mut book = BTreeBook::new();
    let mut id = 0u64;
    for level in 0..120u64 {
        for _ in 0..50 {
            id += 1;
            book.add_limit(id, Side::Bid, 100 + level, 10);
        }
        for _ in 0..50 {
            id += 1;
            book.add_limit(id, Side::Ask, 221 + level, 10);
        }
    }
    book
}

fn setup_chronicle_sweep() -> (Book, Vec<ExecutionEvent>) {
    let mut book = Book::new(chronicle_cfg()).expect("book");
    let mut storage = Vec::with_capacity(4096);
    let mut id = 0u64;
    for level in 0..60u64 {
        for _ in 0..10 {
            id += 1;
            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(id),
                ParticipantId(7),
                Side::Ask,
                OrderType::Limit,
                100 + level,
                10,
                None,
                &mut events,
            )
            .expect("ask");
            storage.clear();
        }
    }
    (book, storage)
}

fn setup_btree_sweep() -> BTreeBook {
    let mut book = BTreeBook::new();
    let mut id = 0u64;
    for level in 0..60u64 {
        for _ in 0..10 {
            id += 1;
            book.add_limit(id, Side::Ask, 100 + level, 10);
        }
    }
    book
}

fn bench_add_cancel_vs_btreemap(c: &mut Criterion) {
    let mut group = c.benchmark_group("vs_btreemap_add_cancel");
    group.throughput(Throughput::Elements(STREAM * 2));
    group.bench_function("chronicle_core", |b| {
        b.iter_batched(
            setup_chronicle_occupied,
            |(mut book, mut storage)| {
                for i in 0..STREAM {
                    let mut events = EventBuffer::new(&mut storage);
                    let _ = black_box(
                        book.add_order(
                            black_box(OrderId(STREAM_FIRST_ID + i)),
                            black_box(ParticipantId(1)),
                            black_box(Side::Bid),
                            black_box(OrderType::Limit),
                            black_box(100 + (i % 120)),
                            black_box(5),
                            black_box(None),
                            &mut events,
                        )
                        .expect("add"),
                    );
                    storage.clear();
                }
                for i in 0..STREAM {
                    let mut events = EventBuffer::new(&mut storage);
                    let _ = black_box(
                        book.cancel_order(black_box(OrderId(STREAM_FIRST_ID + i)), &mut events)
                            .expect("cancel"),
                    );
                    storage.clear();
                }
                (book, storage)
            },
            BatchSize::LargeInput,
        );
    });
    group.bench_function("btreemap_vecdeque", |b| {
        b.iter_batched(
            setup_btree_occupied,
            |mut book| {
                for i in 0..STREAM {
                    black_box(book.add_limit(
                        black_box(STREAM_FIRST_ID + i),
                        black_box(Side::Bid),
                        black_box(100 + (i % 120)),
                        black_box(5),
                    ));
                }
                for i in 0..STREAM {
                    black_box(book.cancel(black_box(STREAM_FIRST_ID + i)));
                }
                book
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn bench_sweep_vs_btreemap(c: &mut Criterion) {
    let mut group = c.benchmark_group("vs_btreemap_sweep_60_levels");
    group.throughput(Throughput::Elements(600));
    group.bench_function("chronicle_core", |b| {
        b.iter_batched(
            setup_chronicle_sweep,
            |(mut book, mut storage)| {
                let mut events = EventBuffer::new(&mut storage);
                let written = book
                    .add_order(
                        black_box(OrderId(900_001)),
                        black_box(ParticipantId(9)),
                        black_box(Side::Bid),
                        black_box(OrderType::Limit),
                        black_box(159),
                        black_box(6000),
                        black_box(None),
                        &mut events,
                    )
                    .expect("sweep");
                black_box(written);
                (book, storage)
            },
            BatchSize::LargeInput,
        );
    });
    group.bench_function("btreemap_vecdeque", |b| {
        b.iter_batched(
            setup_btree_sweep,
            |mut book| {
                black_box(book.add_limit(
                    black_box(900_001),
                    black_box(Side::Bid),
                    black_box(159),
                    black_box(6000),
                ));
                book
            },
            BatchSize::LargeInput,
        );
    });
    group.finish();
}

fn bench_depth_vs_btreemap(c: &mut Criterion) {
    let (chronicle_book, _) = setup_chronicle_occupied();
    let btree_book = setup_btree_occupied();
    let mut out = vec![
        DepthLevel {
            price: 0,
            total_qty: 0,
            order_count: 0,
        };
        100
    ];
    let mut group = c.benchmark_group("vs_btreemap_depth_100");
    group.throughput(Throughput::Elements(100));
    group.bench_function("chronicle_core", |b| {
        b.iter(|| black_box(chronicle_book.depth(Side::Bid, 100, black_box(&mut out))));
    });
    group.bench_function("btreemap_vecdeque", |b| {
        b.iter(|| black_box(btree_book.depth_bids(100, black_box(&mut out))));
    });
    group.finish();
}

criterion_group!(
    benches,
    bench_add_cancel_vs_btreemap,
    bench_sweep_vs_btreemap,
    bench_depth_vs_btreemap
);
criterion_main!(benches);
