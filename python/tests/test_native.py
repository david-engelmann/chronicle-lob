from __future__ import annotations

import importlib.util
import os
from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
if importlib.util.find_spec("chronicle_lob") is None:
    sys.path.insert(0, str(ROOT / "python"))

import chronicle_lob  # noqa: E402

REQUIRE_NATIVE = os.environ.get("CHRONICLE_REQUIRE_NATIVE") == "1"


@unittest.skipUnless(
    chronicle_lob.HAS_NATIVE or REQUIRE_NATIVE,
    "chronicle_lob._native extension not built (set CHRONICLE_REQUIRE_NATIVE=1 to require)",
)
class ChronicleNativeArrowTests(unittest.TestCase):
    def test_native_present_and_cli_version(self) -> None:
        self.assertTrue(chronicle_lob.HAS_NATIVE)
        from chronicle_lob import _native

        code = _native.run_cli(["chronicle-cli", "--version"])
        self.assertEqual(code, 0)

    def test_pybook_iceberg_and_opening_auction(self) -> None:
        book = chronicle_lob.PyBook(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
        )
        ev_enter = book.enter_opening_auction()
        self.assertEqual(book.phase(), "opening-auction")
        self.assertEqual(ev_enter[0]["kind"], "phase-changed")

        book.add_order(
            order_id=1,
            participant=10,
            side="bid",
            price=105,
            qty=10,
            order_type="iceberg",
            display_qty=4,
        )
        book.add_order(
            order_id=2,
            participant=20,
            side="ask",
            price=100,
            qty=6,
            order_type="limit",
        )
        ev_uncross = book.uncross_opening_auction(reference_price=102)
        self.assertEqual(book.phase(), "continuous")
        self.assertEqual(ev_uncross[-2]["kind"], "auction-uncrossed")
        self.assertEqual(ev_uncross[-2]["qty"], 6)
        self.assertEqual(book.best_bid(), (105, 4))
        self.assertIsNone(book.best_ask())
        self.assertEqual(book.live_order_count(), 1)

    def test_step_arrow_and_replay_cwal_to_arrow_pycapsule(self) -> None:
        try:
            import pyarrow as pa
        except ImportError as exc:
            if REQUIRE_NATIVE:
                raise AssertionError(
                    "pyarrow is required when CHRONICLE_REQUIRE_NATIVE=1"
                ) from exc
            self.skipTest("pyarrow not installed")

        book = chronicle_lob.PyBook(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
        )
        mbo_batch = pa.record_batch(
            [
                pa.array(["add", "add", "add", "amend"], type=pa.string()),
                pa.array([1, 2, 3, 2], type=pa.uint64()),
                pa.array([10, 20, 30, 20], type=pa.uint32()),
                pa.array(["bid", "ask", "bid", "ask"], type=pa.string()),
                pa.array(["limit", "iceberg", "ioc", "limit"], type=pa.string()),
                pa.array([100, 102, 102, 103], type=pa.uint64()),
                pa.array([5, 8, 3, 5], type=pa.uint64()),
                pa.array([None, 4, None, None], type=pa.uint64()),
            ],
            names=[
                "action",
                "order_id",
                "participant",
                "side",
                "order_type",
                "price",
                "qty",
                "display_qty",
            ],
        )
        stream = book.step_arrow(mbo_batch)
        self.assertTrue(hasattr(stream, "__arrow_c_stream__"))
        events_table = pa.RecordBatchReader.from_stream(stream).read_all()
        kinds = events_table.column("kind").to_pylist()
        self.assertEqual(kinds, ["accepted", "accepted", "trade", "filled", "amended"])

        builder = chronicle_lob.WalBuilder()
        builder.enter_opening_auction()
        builder.add(order_id=1, participant=10, side="bid", price=105, qty=4)
        builder.add(order_id=2, participant=20, side="ask", price=100, qty=4)
        builder.uncross_opening_auction(reference_price=102)
        builder.add(
            order_id=3,
            participant=30,
            side="bid",
            price=101,
            qty=10,
            order_type="iceberg",
            display_qty=3,
        )

        with tempfile.TemporaryDirectory() as tmp:
            wal_path = builder.write(Path(tmp) / "arrow.wal")
            out = chronicle_lob.replay_cwal_to_arrow(
                str(wal_path),
                max_orders=64,
                grid_len=640,
                tick_size=1,
                grid_start_tick=1,
                depth=10,
            )
            self.assertTrue(hasattr(out["events"], "__arrow_c_stream__"))
            self.assertTrue(hasattr(out["l2"], "__arrow_c_stream__"))
            replay_events = pa.RecordBatchReader.from_stream(out["events"]).read_all()
            replay_l2 = pa.RecordBatchReader.from_stream(out["l2"]).read_all()
            self.assertIn("auction-uncrossed", replay_events.column("kind").to_pylist())
            self.assertGreater(replay_l2.num_rows, 0)


if __name__ == "__main__":
    unittest.main()
