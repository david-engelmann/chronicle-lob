//! INV-LAT-3 (ARCHITECTURE.md section 13): depth query cost
//! against the number of levels returned, measured on a book with
//! 200 active levels. Throughput is the levels returned per query.

#![forbid(unsafe_code)]
#![allow(
    missing_docs,
    reason = "criterion_group! generates the bench entry function without documentation"
)]

use chronicle_core::{
    Book, BookConfig, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderType, ParticipantId,
    Side, StpPolicy,
};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use std::hint::black_box;

const fn bench_config() -> BookConfig {
    BookConfig {
        max_orders: 8192,
        grid_len: 640,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    }
}

/// A book with 100 bid levels and 100 ask levels, ten orders each.
fn depth_book() -> (Book, Vec<DepthLevel>) {
    let mut book = Book::new(bench_config()).expect("book");
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(64);
    let mut id = 0u64;
    for level in 0..100u64 {
        for _ in 0..10 {
            id += 1;
            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(id),
                ParticipantId(3),
                Side::Bid,
                OrderType::Limit,
                100 + level,
                10,
                None,
                &mut events,
            )
            .expect("setup bid rests");
            storage.clear();
            id += 1;
            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(id),
                ParticipantId(3),
                Side::Ask,
                OrderType::Limit,
                201 + level,
                10,
                None,
                &mut events,
            )
            .expect("setup ask rests");
            storage.clear();
        }
    }
    let mut out: Vec<DepthLevel> = Vec::new();
    out.resize_with(100, || DepthLevel {
        price: 0,
        total_qty: 0,
        order_count: 0,
    });
    (book, out)
}

fn sparse_depth_book(grid_len: u32, stride: u64) -> (Book, Vec<DepthLevel>) {
    let mut book = Book::new(BookConfig {
        max_orders: 1024,
        grid_len,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    })
    .expect("sparse book");
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(64);
    for level in 0..100u64 {
        let mut events = EventBuffer::new(&mut storage);
        book.add_order(
            OrderId(level + 1),
            ParticipantId(3),
            Side::Bid,
            OrderType::Limit,
            1 + level * stride,
            10,
            None,
            &mut events,
        )
        .expect("setup sparse bid rests");
        storage.clear();
    }
    let out = vec![
        DepthLevel {
            price: 0,
            total_qty: 0,
            order_count: 0,
        };
        100
    ];
    (book, out)
}

fn bench_depth(c: &mut Criterion) {
    let (book, mut out) = depth_book();
    let (sparse3, mut out3) = sparse_depth_book(131_072, 1_024);
    let (sparse4, mut out4) = sparse_depth_book(4_194_304, 32_768);
    let mut group = c.benchmark_group("depth");
    group.throughput(Throughput::Elements(100));
    group.bench_function("depth_100_levels", |b| {
        b.iter(|| black_box(book.depth(Side::Bid, 100, black_box(&mut out))));
    });
    group.bench_function("depth_100_levels_sparse_depth3_131k", |b| {
        b.iter(|| black_box(sparse3.depth(Side::Bid, 100, black_box(&mut out3))));
    });
    group.bench_function("depth_100_levels_sparse_depth4_4m", |b| {
        b.iter(|| black_box(sparse4.depth(Side::Bid, 100, black_box(&mut out4))));
    });
    group.finish();
}

criterion_group!(benches, bench_depth);
criterion_main!(benches);
