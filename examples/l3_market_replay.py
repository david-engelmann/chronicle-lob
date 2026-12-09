#!/usr/bin/env python3
"""L3 FIFO market replay walkthrough via chronicle_lob codecs and CLI."""

from __future__ import annotations

import importlib.util
from pathlib import Path
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
if importlib.util.find_spec("chronicle_lob") is None:
    sys.path.insert(0, str(ROOT / "python"))

import chronicle_lob  # noqa: E402


def main() -> None:
    spec = chronicle_lob.BookSpec(
        max_orders=64,
        grid_len=640,
        tick_size=1,
        grid_start_tick=1,
        default_stp="cancel-incoming",
    )

    wal = chronicle_lob.WalBuilder(start_seq=1)
    wal.add(order_id=1, participant=10, side="bid", price=100, qty=10)
    wal.add(order_id=2, participant=20, side="bid", price=100, qty=6)
    wal.add(order_id=3, participant=30, side="bid", price=100, qty=4)
    wal.add(order_id=4, participant=40, side="ask", price=102, qty=8)
    wal.amend(order_id=1, new_price=100, new_qty=12)
    wal.cancel(order_id=2)
    wal.add(order_id=5, participant=50, side="ask", price=100, qty=6, order_type="ioc")
    wal.add(order_id=6, participant=60, side="bid", price=99, qty=5, order_type="post-only")

    with tempfile.TemporaryDirectory(prefix="chronicle-l3-") as tmp:
        tmp_dir = Path(tmp)
        wal_path = wal.write(tmp_dir / "l3.wal")
        snap_path = tmp_dir / "l3.snap"

        wal_info = chronicle_lob.inspect(wal_path)
        assert wal_info.kind == "wal" and wal_info.frames == 8
        assert wal_info.add_count == 6 and wal_info.amend_count == 1 and wal_info.cancel_count == 1

        snap_report = chronicle_lob.snapshot(wal_path, snap_path, config=spec)
        assert snap_report.last_included_seq == 8
        snap_info = chronicle_lob.inspect(snap_path)
        assert snap_info.kind == "snapshot" and snap_info.live_orders == 3

        rep = chronicle_lob.replay(wal_path, config=spec, seed=42)
        fills = [ev for ev in rep.events if ev.kind == "trade"]
        assert [(int(ev.fields["maker"]), int(ev.fields["qty"])) for ev in fills] == [
            (3, 4),
            (1, 2),
        ], f"unexpected L3 FIFO fills: {fills}"

        print(
            f"l3 replay ok: frames={wal_info.frames} fills={len(fills)} "
            f"live_orders={snap_info.live_orders}"
        )


if __name__ == "__main__":
    main()
