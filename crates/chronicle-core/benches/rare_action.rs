//! Cold-cache / rare-event latency benchmark harness (`docs/PERFORMANCE.md`).
//!
//! Measures `Repeated`, `Periodic`, `Shuffled`, and `RareAction` (99.9% passive
//! add/cancel vs 0.1% multi-level spread-crossing sweep) using a portable
//! LLC-thrash buffer (`#![forbid(unsafe_code)]`) and reports p50/p99/p99.99 ns.

#![forbid(unsafe_code)]
#![allow(missing_docs, reason = "custom harness = false benchmark binary")]

use chronicle_core::{
    Book, BookConfig, EventBuffer, ExecutionEvent, OrderId, OrderType, ParticipantId, Side,
    StpPolicy,
};
use std::hint::black_box;
use std::time::Instant;

const fn bench_config() -> BookConfig {
    BookConfig {
        max_orders: 32_768,
        grid_len: 1024,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    const fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Evict L1/L2/LLC cache lines cleanly in pure safe Rust by streaming through
/// a caller-owned heap buffer larger than typical desktop/server L3 caches.
fn thrash_cache(scratch: &mut [u64], rng: &mut SplitMix64) {
    let step = 8usize; // one 64-byte cache line per touch
    let mut sum = 0u64;
    let start = usize::try_from(rng.next() % 8).expect("mod 8 fits usize");
    let mut i = start;
    while i < scratch.len() {
        let v = scratch[i].wrapping_add(1);
        scratch[i] = v;
        sum ^= v;
        i += step;
    }
    black_box(sum);
}

fn build_deep_book() -> (Book, Vec<ExecutionEvent>) {
    let mut book = Book::new(bench_config()).expect("valid config");
    let mut storage = Vec::with_capacity(2048);
    let mut next_id = 1u64;
    for level in 0..100u64 {
        for _ in 0..20 {
            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(next_id),
                ParticipantId(u32::try_from(level % 8).expect("fits")),
                Side::Bid,
                OrderType::Limit,
                100 + level,
                10,
                None,
                &mut events,
            )
            .expect("bid rests");
            storage.clear();
            next_id += 1;

            let mut events = EventBuffer::new(&mut storage);
            book.add_order(
                OrderId(next_id),
                ParticipantId(u32::try_from((level + 1) % 8).expect("fits")),
                Side::Ask,
                OrderType::Limit,
                220 + level,
                10,
                None,
                &mut events,
            )
            .expect("ask rests");
            storage.clear();
            next_id += 1;
        }
    }
    (book, storage)
}

const fn percentile(sorted: &[u64], num: usize, den: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) * num) / den;
    sorted[idx]
}

fn measure_scenario(name: &str, samples: usize, evict_cache: bool, mode: &str) {
    let (mut book, mut storage) = build_deep_book();
    let mut trash = if evict_cache {
        vec![1u64; 4 * 1024 * 1024] // 32 MiB cache-thrash buffer
    } else {
        Vec::new()
    };
    let mut rng = SplitMix64(0x51A7_C0DE_0000_0001);
    let mut latencies = Vec::with_capacity(samples);
    let mut next_id = 100_000u64;

    for iter in 0..samples {
        if evict_cache {
            thrash_cache(&mut trash, &mut rng);
        }
        let price = match mode {
            "periodic" => 110 + u64::try_from(iter % 16).expect("fits") * 4,
            "shuffled" => 110 + (rng.next() % 80),
            "rare" => {
                if iter % 1000 == 999 {
                    245
                } else {
                    150 + (rng.next() % 30)
                }
            }
            _ => 150,
        };
        let is_rare_sweep = mode == "rare" && iter % 1000 == 999;
        let order_type = if is_rare_sweep {
            OrderType::Ioc
        } else {
            OrderType::Limit
        };
        let qty = if is_rare_sweep { 250 } else { 5 };
        let id = OrderId(next_id);
        next_id += 1;

        let t0 = Instant::now();
        {
            let mut events = EventBuffer::new(&mut storage);
            let _ = book.add_order(
                id,
                ParticipantId(99),
                Side::Bid,
                order_type,
                price,
                qty,
                None,
                &mut events,
            );
        }
        storage.clear();
        if is_rare_sweep {
            // Replenish consumed ask liquidity so rare sweeps stay comparable across samples.
            for lvl in 0..5u64 {
                let mut events = EventBuffer::new(&mut storage);
                let _ = book.add_order(
                    OrderId(next_id),
                    ParticipantId(1),
                    Side::Ask,
                    OrderType::Limit,
                    220 + lvl,
                    50,
                    None,
                    &mut events,
                );
                storage.clear();
                next_id += 1;
            }
        } else {
            let mut events = EventBuffer::new(&mut storage);
            let _ = book.cancel_order(id, &mut events);
            storage.clear();
        }
        let elapsed = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
        latencies.push(elapsed);
        black_box(book.best_bid());
    }

    latencies.sort_unstable();
    let p50 = percentile(&latencies, 50, 100);
    let p99 = percentile(&latencies, 99, 100);
    let p9999 = percentile(&latencies, 9999, 10_000);
    println!("{name}: samples={samples} p50={p50}ns p99={p99}ns p99.99={p9999}ns");
}

fn main() {
    let is_test = std::env::args().any(|a| a == "--test");
    if is_test {
        measure_scenario("Repeated(test)", 16, false, "repeated");
        measure_scenario("Periodic(test)", 16, false, "periodic");
        measure_scenario("Shuffled(test)", 16, false, "shuffled");
        measure_scenario("RareAction(test)", 32, false, "rare");
    } else {
        measure_scenario("Repeated(warm)", 10_000, false, "repeated");
        measure_scenario("Periodic(cold)", 2_000, true, "periodic");
        measure_scenario("Shuffled(cold)", 2_000, true, "shuffled");
        measure_scenario("RareAction(cold)", 2_000, true, "rare");
    }
}
