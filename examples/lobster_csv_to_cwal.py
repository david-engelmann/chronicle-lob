#!/usr/bin/env python3
"""Convert a LOBSTER-format CSV message feed into CWAL v1 and query depth/diff."""

from __future__ import annotations

import csv
import importlib.util
import io
from pathlib import Path
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
if importlib.util.find_spec("chronicle_lob") is None:
    sys.path.insert(0, str(ROOT / "python"))

import chronicle_lob  # noqa: E402

# LOBSTER message CSV columns: time,type,order_id,size,price,direction
# type: 1=submit, 2=partial cancel, 3=delete, 4=visible execution
# price: quoted in integer ticks (dollars * 10000); direction: 1=buy, -1=sell
SAMPLE_LOBSTER_CSV = """\
34200.004100,1,1001,200,1000000,1
34200.011200,1,1002,150,999900,1
34200.018500,1,2001,100,1000200,-1
34200.025000,1,2002,300,1000300,-1
34200.032100,2,1001,50,1000000,1
34200.040800,4,2001,60,1000200,-1
34200.051000,3,1002,150,999900,1
"""


def main() -> None:
    # Prices span 999_900..=1_000_300 in 100-unit ticks (`grid_start_tick = 9999`).
    spec = chronicle_lob.BookSpec(
        max_orders=64,
        grid_len=64,
        tick_size=100,
        grid_start_tick=9_999,
        default_stp="cancel-incoming",
    )
    reader = csv.reader(io.StringIO(SAMPLE_LOBSTER_CSV))

    live_orders: dict[int, tuple[int, int, str]] = {}
    builder = chronicle_lob.WalBuilder(start_seq=1)
    next_taker_id = 900_000

    for row in reader:
        _ts, msg_type_s, order_id_s, size_s, price_s, dir_s = row
        msg_type = int(msg_type_s)
        order_id = int(order_id_s)
        size = int(size_s)
        price = int(price_s)
        side = "bid" if int(dir_s) == 1 else "ask"
        participant = 1 + (order_id % 10)

        if msg_type == 1:
            builder.add(
                order_id=order_id,
                participant=participant,
                side=side,
                order_type="limit",
                price=price,
                qty=size,
            )
            live_orders[order_id] = (price, size, side)
        elif msg_type == 2:
            old_price, old_qty, old_side = live_orders[order_id]
            new_qty = old_qty - size
            builder.amend(order_id=order_id, new_price=old_price, new_qty=new_qty)
            live_orders[order_id] = (old_price, new_qty, old_side)
        elif msg_type == 3:
            builder.cancel(order_id=order_id)
            live_orders.pop(order_id, None)
        elif msg_type == 4:
            # Model an incoming visible trade against resting `side` as an IOC aggressor on opposite side.
            aggressor_side = "ask" if side == "bid" else "bid"
            next_taker_id += 1
            builder.add(
                order_id=next_taker_id,
                participant=99,
                side=aggressor_side,
                order_type="ioc",
                price=price,
                qty=size,
            )
            old_price, old_qty, old_side = live_orders[order_id]
            rem = old_qty - size
            if rem > 0:
                live_orders[order_id] = (old_price, rem, old_side)
            else:
                live_orders.pop(order_id, None)

    with tempfile.TemporaryDirectory(prefix="chronicle-lobster-") as tmp:
        tmp_dir = Path(tmp)
        wal_path = builder.write(tmp_dir / "lobster.wal")

        # Pure-Python bounded-memory scan validates CRC32C and sequence continuity.
        scan = chronicle_lob.scan_wal(wal_path)
        assert scan.frame_count == 7 and scan.discarded_trailing_bytes == 0

        # Point-in-time depth before execution/cancel vs final state.
        mid_depth = chronicle_lob.depth(wal_path, config=spec, at_seq=4)
        final_depth = chronicle_lob.depth(wal_path, config=spec)
        assert mid_depth.best_bid == (1_000_000, 200)
        assert final_depth.best_bid == (1_000_000, 150)
        assert final_depth.best_ask == (1_000_200, 40)

        # Snapshot two points and compare structurally with `diff`.
        snap_before = tmp_dir / "before.csnp"
        snap_after = tmp_dir / "after.csnp"
        mid_builder = chronicle_lob.WalBuilder(start_seq=1)
        for frame in list(chronicle_lob.iter_wal_frames(wal_path))[:4]:
            assert frame.order_id is not None and frame.participant is not None
            assert frame.side is not None and frame.price is not None and frame.qty is not None
            mid_builder.add(
                order_id=frame.order_id,
                participant=frame.participant,
                side=frame.side,
                order_type=frame.order_type or "limit",
                stp=frame.stp,
                price=frame.price,
                qty=frame.qty,
            )
        chronicle_lob.snapshot(
            mid_builder.write(tmp_dir / "mid.wal"), snap_before, config=spec
        )
        chronicle_lob.snapshot(wal_path, snap_after, config=spec)

        report = chronicle_lob.diff(snap_before, snap_after)
        assert not report.identical
        assert len(report.only_in_left) == 1 and report.only_in_left[0].order_id == 1002
        assert len(report.changed_orders) == 2

        print(
            f"lobster cwal ok: frames={scan.frame_count} "
            f"mid_best={mid_depth.best_bid[0]}x{mid_depth.best_bid[1]} "
            f"final_best_ask={final_depth.best_ask[0]}x{final_depth.best_ask[1]} "
            f"diff_changed={len(report.changed_orders)}"
        )


if __name__ == "__main__":
    main()
