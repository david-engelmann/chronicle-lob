//! INV-LAT-4 (ARCHITECTURE.md section 13): WAL append throughput,
//! measured in bytes per second against a discarding sink so the
//! number reflects encoding and framing, not the storage device.
//! Throughput is the frame bytes written per append.

#![forbid(unsafe_code)]
#![allow(
    missing_docs,
    reason = "criterion_group! generates the bench entry function without documentation"
)]

use std::hint::black_box;
use std::io;

use chronicle_core::{OrderId, OrderType, ParticipantId, Side};
use chronicle_wal::{SyncPolicy, WalCommand, WalSink, WalWriter};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};

/// A sink that discards bytes and never allocates.
struct NullSink;

impl io::Write for NullSink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl WalSink for NullSink {
    fn sync_data(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bench_wal_append(c: &mut Criterion) {
    {
        let mut group = c.benchmark_group("wal_append");
        // One Add frame is 32 header bytes plus a 40-byte payload.
        group.throughput(Throughput::Bytes(72));
        group.bench_function("append_add_frame", |b| {
            let mut writer = WalWriter::new(NullSink, SyncPolicy::Never);
            let mut seq = 0u64;
            b.iter(|| {
                seq += 1;
                let command = WalCommand::Add {
                    order_id: OrderId(seq),
                    participant: ParticipantId(1),
                    side: Side::Bid,
                    order_type: OrderType::Limit,
                    stp: None,
                    price: 100,
                    qty: 1,
                };
                black_box(writer.append(black_box(&command), black_box(seq)))
            });
        });
        group.finish();
    }

    let mixed: Vec<WalCommand> = (0..64u64)
        .map(|i| match i % 3 {
            0 => WalCommand::Add {
                order_id: OrderId(i + 1),
                participant: ParticipantId(1),
                side: Side::Bid,
                order_type: OrderType::Limit,
                stp: None,
                price: 100 + (i % 10),
                qty: 5,
            },
            1 => WalCommand::Amend {
                order_id: OrderId(i),
                new_price: 101 + (i % 10),
                new_qty: 7,
            },
            _ => WalCommand::Cancel {
                order_id: OrderId(i - 1),
            },
        })
        .collect();
    let total_bytes: u64 = mixed.iter().map(|c| (32 + c.payload_len()) as u64).sum();
    let mut batch_group = c.benchmark_group("wal_append_batch");
    batch_group.throughput(Throughput::Bytes(total_bytes));
    batch_group.bench_function("append_batch_64_frames", |b| {
        let mut writer = WalWriter::new(NullSink, SyncPolicy::Never);
        let mut seq = 0u64;
        b.iter(|| {
            let start = seq;
            seq += mixed.len() as u64;
            let iter = mixed
                .iter()
                .enumerate()
                .map(|(i, cmd)| (cmd, start + i as u64 + 1));
            black_box(writer.append_batch(iter))
        });
    });
    batch_group.finish();
}

criterion_group!(benches, bench_wal_append);
criterion_main!(benches);
