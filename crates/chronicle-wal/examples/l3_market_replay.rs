//! L3 market replay example demonstrating FIFO price-level queue
//! inspection (`Book::orders_at`), priority-resetting amends, partial fills,
//! and snapshot + WAL recovery equivalence.

use std::fs;
use std::path::PathBuf;

use chronicle_core::{
    Book, BookConfig, DepthLevel, EventBuffer, ExecutionEvent, OrderId, OrderType, ParticipantId,
    Side, StpPolicy,
};
use chronicle_wal::{SyncPolicy, WalCommand, WalWriter, recover_from_files, save_snapshot};

const fn config() -> BookConfig {
    BookConfig {
        max_orders: 64,
        grid_len: 640,
        tick_size: 1,
        grid_start_tick: 1,
        default_stp: StpPolicy::CancelIncoming,
    }
}

const fn limit_add(
    order_id: u64,
    participant: u32,
    side: Side,
    price: u64,
    qty: u64,
) -> WalCommand {
    WalCommand::Add {
        order_id: OrderId(order_id),
        participant: ParticipantId(participant),
        side,
        order_type: OrderType::Limit,
        stp: None,
        price,
        qty,
    }
}

fn format_l3_queue(book: &Book, price: u64) -> String {
    let orders = book.orders_at(price).expect("price inside grid");
    let items: Vec<String> = orders
        .map(|info| format!("{}@{}", info.order_id.0, info.qty))
        .collect();
    if items.is_empty() {
        "empty".to_string()
    } else {
        items.join(",")
    }
}

fn format_bid_depth(book: &Book) -> String {
    let mut levels = [DepthLevel {
        price: 0,
        total_qty: 0,
        order_count: 0,
    }; 4];
    let count = book.depth(Side::Bid, 4, &mut levels);
    let items: Vec<String> = levels[..count]
        .iter()
        .map(|l| format!("{}={}({})", l.price, l.total_qty, l.order_count))
        .collect();
    if items.is_empty() {
        "empty".to_string()
    } else {
        items.join(" ")
    }
}

fn main() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("chronicle-l3-replay-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create l3 replay scratch dir");

    let wal_path = dir.join("l3.wal");
    let snap_path = dir.join("l3.snap");

    let mut book = Book::new(config()).expect("config is valid");
    let file = fs::File::create(&wal_path).expect("create l3.wal");
    let mut writer = WalWriter::new(file, SyncPolicy::Never);
    let mut storage: Vec<ExecutionEvent> = Vec::with_capacity(64);

    let commands = [
        limit_add(1, 10, Side::Bid, 100, 10),
        limit_add(2, 20, Side::Bid, 100, 6),
        limit_add(3, 30, Side::Bid, 100, 4),
        limit_add(4, 40, Side::Ask, 102, 8),
        // Increasing qty loses FIFO queue priority at price 100.
        WalCommand::Amend {
            order_id: OrderId(1),
            new_price: 100,
            new_qty: 12,
        },
        WalCommand::Cancel {
            order_id: OrderId(2),
        },
        WalCommand::Add {
            order_id: OrderId(5),
            participant: ParticipantId(50),
            side: Side::Ask,
            order_type: OrderType::Ioc,
            stp: None,
            price: 100,
            qty: 6,
        },
        WalCommand::Add {
            order_id: OrderId(6),
            participant: ParticipantId(60),
            side: Side::Bid,
            order_type: OrderType::PostOnly,
            stp: None,
            price: 99,
            qty: 5,
        },
    ];

    for (idx, cmd) in commands.iter().enumerate() {
        let seq = (idx as u64) + 1;
        {
            let mut events = EventBuffer::new(&mut storage);
            cmd.apply(&mut book, &mut events).expect("command accepted");
        }
        storage.clear();
        writer.append(cmd, seq).expect("append WAL frame");
        if seq == 5 {
            println!("after-amend-l3-100: {}", format_l3_queue(&book, 100));
            let snap = book.capture_snapshot_state();
            save_snapshot(&snap_path, &snap).expect("save mid-session snapshot");
            println!("snapshot: seq={} orders={}", seq, book.live_order_count());
        }
    }
    drop(writer);

    println!("live-l3-100: {}", format_l3_queue(&book, 100));
    println!("live-depth-bid: {}", format_bid_depth(&book));

    let outcome =
        recover_from_files(config(), Some(&snap_path), &wal_path).expect("recover l3 book");
    println!(
        "recovery: skipped={} applied={} last_seq={}",
        outcome.report.frames_skipped,
        outcome.report.frames_applied,
        outcome.report.last_recovered_seq
    );
    let recovered_l3 = format_l3_queue(&outcome.book, 100);
    let recovered_depth = format_bid_depth(&outcome.book);
    println!("recovered-l3-100: {recovered_l3}");
    println!(
        "match: {}",
        if recovered_l3 == format_l3_queue(&book, 100) && recovered_depth == format_bid_depth(&book)
        {
            "yes"
        } else {
            "no"
        }
    );

    let _ = fs::remove_dir_all(&dir);
}
