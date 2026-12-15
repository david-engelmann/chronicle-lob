from __future__ import annotations

import importlib.util
from pathlib import Path
import struct
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
if importlib.util.find_spec("chronicle_lob") is None:
    sys.path.insert(0, str(ROOT / "python"))

import chronicle_lob  # noqa: E402


def _repack_frame_crc(frame: bytearray) -> bytes:
    header_prefix = bytes(frame[:28])
    payload = bytes(frame[32:])
    crc = chronicle_lob._frame_crc(header_prefix, payload)
    frame[28:32] = struct.pack("<I", crc)
    return bytes(frame)


class ChronicleLobSdkTests(unittest.TestCase):
    def test_version_matches_package(self) -> None:
        self.assertEqual(chronicle_lob.__version__, "1.0.0")
        self.assertEqual(chronicle_lob.version(), chronicle_lob.__version__)

    def test_completions_all_shells_and_invalid_shell(self) -> None:
        default_script = chronicle_lob.completions()
        self.assertIn("chronicle-cli", default_script)
        for shell in ("bash", "zsh", "fish", "powershell", "pwsh"):
            script = chronicle_lob.completions(shell)
            self.assertIn("chronicle-cli", script)
            for subcmd in (
                "replay",
                "verify",
                "repair",
                "snapshot",
                "checkpoint",
                "inspect",
                "bench",
                "completions",
            ):
                self.assertIn(subcmd, script)
        self.assertEqual(
            chronicle_lob.completions("powershell"),
            chronicle_lob.completions("pwsh"),
        )
        with self.assertRaises(chronicle_lob.ChronicleError) as ctx:
            chronicle_lob.completions("tcsh")
        self.assertEqual(ctx.exception.exit_code, 2)

    def test_crc32c_golden_vector(self) -> None:
        self.assertEqual(chronicle_lob.crc32c(b"123456789"), 0xE3069283)
        self.assertEqual(chronicle_lob.crc32c(b""), 0)

    def test_bench_determinism(self) -> None:
        first = chronicle_lob.bench(ops=5_000, seed=42)
        second = chronicle_lob.bench(ops=5_000, seed=42)
        self.assertEqual(first, second)
        self.assertEqual(first.ops, 5_000)
        self.assertEqual(first.applied + first.rejected, 5_000)

    def test_wal_builder_verify_replay_and_checkpoint(self) -> None:
        config = chronicle_lob.BookSpec(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
        )
        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=10, side="bid", price=100, qty=5)
        builder.add(order_id=2, participant=20, side="ask", price=102, qty=4)
        builder.add(order_id=3, participant=30, side="bid", price=102, qty=3)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            wal_path = builder.write(tmp_dir / "session.wal")

            ver = chronicle_lob.verify(wal_path, config=config)
            self.assertTrue(ver.ok)
            self.assertEqual(ver.frames, 3)
            self.assertEqual(ver.last_seq, 3)

            rep = chronicle_lob.replay(wal_path, config=config, seed=7)
            self.assertEqual(rep.seed, 7)
            kinds = [ev.kind for ev in rep.events]
            self.assertEqual(kinds, ["accepted", "accepted", "trade", "filled"])
            self.assertEqual(rep.events[2].fields["price"], 102)
            self.assertEqual(rep.events[2].fields["qty"], 3)

            snap_path = tmp_dir / "book.snapshot"
            cp = chronicle_lob.checkpoint(wal_path, snap_path, config=config)
            self.assertEqual(cp.last_included_seq, 3)
            self.assertEqual(cp.live_orders, 2)
            self.assertTrue(cp.out_path.is_file())
            self.assertTrue(cp.archived_log.is_file())

            archived_frames = chronicle_lob.read_wal_frames(cp.archived_log)
            self.assertEqual(len(archived_frames), 3)
            header = chronicle_lob.read_snapshot_header(cp.out_path)
            self.assertEqual(header.last_included_seq, 3)
            self.assertEqual(header.next_seq, 4)
            self.assertEqual(header.live_order_count, 2)
            self.assertEqual(header.config, config)

    def test_wal_frames_roundtrip_all_command_types(self) -> None:
        self.assertEqual(chronicle_lob.read_wal_frames(b""), ())

        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=10, side="bid", price=100, qty=5)
        builder.add(
            order_id=2,
            participant=20,
            side="ask",
            price=105,
            qty=8,
            order_type="post-only",
            stp="cancel-both",
        )
        builder.add(
            order_id=3,
            participant=30,
            side="bid",
            price=105,
            qty=2,
            order_type="ioc",
            stp="cancel-incoming",
        )
        builder.add(
            order_id=4,
            participant=40,
            side="ask",
            price=100,
            qty=1,
            order_type="fok",
            stp="cancel-resting",
        )
        builder.amend(order_id=1, new_price=99, new_qty=7)
        builder.cancel(order_id=2)
        builder.cancel_by_participant(participant=10)

        raw = builder.to_bytes()
        frames = chronicle_lob.read_wal_frames(raw)
        self.assertEqual(frames, tuple(chronicle_lob.iter_wal_frames(raw)))
        self.assertEqual(len(frames), 7)

        f1, f2, f3, f4, f5, f6, f7 = frames
        self.assertEqual(f1.sequence, 1)
        self.assertEqual(f1.command_type, "add")
        self.assertEqual(f1.order_id, 1)
        self.assertEqual(f1.participant, 10)
        self.assertEqual(f1.side, "bid")
        self.assertEqual(f1.order_type, "limit")
        self.assertIsNone(f1.stp)
        self.assertEqual(f1.price, 100)
        self.assertEqual(f1.qty, 5)
        self.assertEqual(len(f1.payload), 40)

        self.assertEqual(
            (f2.sequence, f2.command_type, f2.side, f2.order_type, f2.stp),
            (2, "add", "ask", "post-only", "cancel-both"),
        )
        self.assertEqual(
            (f3.sequence, f3.order_type, f3.stp),
            (3, "ioc", "cancel-incoming"),
        )
        self.assertEqual(
            (f4.sequence, f4.order_type, f4.stp),
            (4, "fok", "cancel-resting"),
        )

        self.assertEqual(f5.sequence, 5)
        self.assertEqual(f5.command_type, "amend")
        self.assertEqual(f5.order_id, 1)
        self.assertIsNone(f5.participant)
        self.assertIsNone(f5.side)
        self.assertEqual(f5.price, 99)
        self.assertEqual(f5.qty, 7)
        self.assertEqual(len(f5.payload), 32)

        self.assertEqual(f6.sequence, 6)
        self.assertEqual(f6.command_type, "cancel")
        self.assertEqual(f6.order_id, 2)
        self.assertIsNone(f6.participant)
        self.assertIsNone(f6.price)
        self.assertEqual(len(f6.payload), 16)

        self.assertEqual(f7.sequence, 7)
        self.assertEqual(f7.command_type, "mass-cancel")
        self.assertIsNone(f7.order_id)
        self.assertEqual(f7.participant, 10)
        self.assertEqual(len(f7.payload), 16)

        with tempfile.TemporaryDirectory() as tmp:
            wal_path = builder.write(Path(tmp) / "all.wal")
            self.assertEqual(chronicle_lob.read_wal_frames(wal_path), frames)

        post_cp = chronicle_lob.WalBuilder(start_seq=10)
        post_cp.cancel(order_id=99)
        post_cp.cancel_by_participant(participant=3)
        decoded_post = chronicle_lob.read_wal_frames(post_cp.to_bytes())
        self.assertEqual([f.sequence for f in decoded_post], [10, 11])

    def test_wal_decoder_rejects_corruption_and_reports_offsets(self) -> None:
        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=1, side="bid", price=100, qty=10)
        builder.cancel(order_id=1)
        raw = builder.to_bytes()
        # Frame 1 is 72 bytes (32 header + 40 add payload); frame 2 starts at offset 72.
        self.assertEqual(len(raw), 72 + 48)

        # Bad magic at offset 0 and offset 72.
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 0.*bad magic"):
            chronicle_lob.read_wal_frames(b"BAD!" + raw[4:])
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 72.*bad magic"):
            chronicle_lob.read_wal_frames(raw[:72] + b"CSNP" + raw[76:])

        # Bad version at offset 72.
        bad_ver = bytearray(raw)
        struct.pack_into("<H", bad_ver, 72 + 4, 2)
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 72.*version"):
            chronicle_lob.read_wal_frames(bytes(bad_ver))

        # Zero sequence at offset 0.
        zero_seq = bytearray(raw[:72])
        struct.pack_into("<Q", zero_seq, 8, 0)
        with self.assertRaisesRegex(
            chronicle_lob.ChronicleError, r"offset 0.*zero sequence"
        ):
            chronicle_lob.read_wal_frames(_repack_frame_crc(zero_seq))

        # Sequence gap at offset 72 (seq 1 followed by seq 3 with valid CRC).
        gap_builder = chronicle_lob.WalBuilder()
        gap_builder.add(order_id=1, participant=1, side="bid", price=100, qty=10, seq=1)
        gap_builder.cancel(order_id=1, seq=3)
        with self.assertRaisesRegex(
            chronicle_lob.ChronicleError, r"offset 72.*expected 2, found 3"
        ):
            chronicle_lob.read_wal_frames(gap_builder.to_bytes())

        # Unknown command tag at offset 72.
        bad_kind = bytearray(raw)
        bad_kind[72 + 20] = 99
        with self.assertRaisesRegex(
            chronicle_lob.ChronicleError, r"offset 72.*unknown command tag 99"
        ):
            chronicle_lob.read_wal_frames(bytes(bad_kind))

        # Bit-flip in frame 2 payload -> CRC32C mismatch at offset 72.
        bit_flip = bytearray(raw)
        bit_flip[72 + 32] ^= 0x01
        with self.assertRaisesRegex(
            chronicle_lob.ChronicleError, r"offset 72.*CRC32C mismatch"
        ):
            chronicle_lob.read_wal_frames(bytes(bit_flip))

        # Truncated header and truncated payload at offset 0 and offset 72.
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 0"):
            chronicle_lob.read_wal_frames(raw[:12])
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 0"):
            chronicle_lob.read_wal_frames(raw[:50])
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 72"):
            chronicle_lob.read_wal_frames(raw[: 72 + 10])
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"offset 72"):
            chronicle_lob.read_wal_frames(raw[: 72 + 40])

        # Nonzero payload reserved byte with recomputed CRC rejected at offset 0.
        bad_reserved = bytearray(raw[:72])
        bad_reserved[32 + 15] = 1
        with self.assertRaisesRegex(
            chronicle_lob.ChronicleError, r"offset 0.*add\.reserved"
        ):
            chronicle_lob.read_wal_frames(_repack_frame_crc(bad_reserved))

    def test_snapshot_header_roundtrip_and_corruption(self) -> None:
        config = chronicle_lob.BookSpec(
            max_orders=64,
            grid_len=640,
            tick_size=5,
            grid_start_tick=10,
            default_stp="cancel-both",
        )
        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=10, side="bid", price=100, qty=5)
        builder.add(order_id=2, participant=20, side="ask", price=110, qty=4)
        builder.amend(order_id=1, new_price=105, new_qty=6)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            wal_path = builder.write(tmp_dir / "session.wal")
            snap_path = tmp_dir / "session.snap"
            report = chronicle_lob.snapshot(wal_path, snap_path, config=config)
            self.assertEqual(report.last_included_seq, 3)
            self.assertEqual(report.live_orders, 2)

            snap_bytes = snap_path.read_bytes()
            header_from_path = chronicle_lob.read_snapshot_header(snap_path)
            header_from_bytes = chronicle_lob.read_snapshot_header(snap_bytes)
            self.assertEqual(header_from_path, header_from_bytes)
            self.assertEqual(header_from_path.version, 1)
            self.assertEqual(header_from_path.last_included_seq, 3)
            self.assertEqual(header_from_path.next_seq, 4)
            self.assertEqual(header_from_path.live_order_count, 2)
            self.assertEqual(header_from_path.config, config)
            expected_len = 68 + 8 * 64 + 20 * 640 + 56 * 2
            self.assertEqual(header_from_path.byte_len, expected_len)
            self.assertEqual(len(snap_bytes), expected_len)

            # Bit-flip inside body fails trailing snapshot CRC32C.
            body_flip = bytearray(snap_bytes)
            body_flip[80] ^= 0x04
            with self.assertRaisesRegex(
                chronicle_lob.ChronicleError, r"CRC32C mismatch"
            ):
                chronicle_lob.read_snapshot_header(bytes(body_flip))

            # Bit-flip in trailer fails trailing snapshot CRC32C.
            crc_flip = bytearray(snap_bytes)
            crc_flip[-1] ^= 0x80
            with self.assertRaisesRegex(
                chronicle_lob.ChronicleError, r"CRC32C mismatch"
            ):
                chronicle_lob.read_snapshot_header(bytes(crc_flip))

            # Truncation and bad magic fail cleanly.
            with self.assertRaises(chronicle_lob.ChronicleError):
                chronicle_lob.read_snapshot_header(b"")
            with self.assertRaises(chronicle_lob.ChronicleError):
                chronicle_lob.read_snapshot_header(snap_bytes[:40])
            with self.assertRaises(chronicle_lob.ChronicleError):
                chronicle_lob.read_snapshot_header(snap_bytes[:-1])
            with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"bad magic"):
                chronicle_lob.read_snapshot_header(b"CWAL" + snap_bytes[4:])

    def test_inspect_wal_and_snapshot(self) -> None:
        config = chronicle_lob.BookSpec(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
            default_stp="cancel-incoming",
        )
        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=10, side="bid", price=100, qty=5)
        builder.amend(order_id=1, new_price=100, new_qty=7)
        builder.cancel(order_id=1)

        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            wal_path = builder.write(tmp_dir / "session.wal")
            snap_path = tmp_dir / "session.snap"
            chronicle_lob.snapshot(wal_path, snap_path, config=config)

            wal_info = chronicle_lob.inspect(wal_path)
            self.assertEqual(wal_info.kind, "wal")
            self.assertEqual(wal_info.verdict, "ok")
            self.assertEqual(wal_info.frames, 3)
            self.assertEqual(wal_info.first_seq, 1)
            self.assertEqual(wal_info.last_seq, 3)
            self.assertEqual(wal_info.add_count, 1)
            self.assertEqual(wal_info.amend_count, 1)
            self.assertEqual(wal_info.cancel_count, 1)

            snap_info = chronicle_lob.inspect(snap_path)
            self.assertEqual(snap_info.kind, "snapshot")
            self.assertEqual(snap_info.verdict, "ok")
            self.assertEqual(snap_info.last_included_seq, 3)
            self.assertEqual(snap_info.live_orders, 0)
            self.assertEqual(snap_info.config, config)

    def test_repair_and_bench_latency(self) -> None:
        config = chronicle_lob.BookSpec(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
        )
        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=10, side="bid", price=100, qty=5)
        raw = builder.to_bytes()
        with tempfile.TemporaryDirectory() as tmp:
            wal_path = Path(tmp) / "torn.wal"
            wal_path.write_bytes(raw + b"CWAL\x01\x00\x20\x00")
            rep = chronicle_lob.repair(wal_path)
            self.assertTrue(rep.repaired)
            self.assertEqual(rep.discarded_trailing_bytes, 8)
            self.assertEqual(rep.valid_bytes, len(raw))
            self.assertEqual(wal_path.read_bytes(), raw)
            ver = chronicle_lob.verify(wal_path, config=config)
            self.assertEqual(ver.discarded_trailing_bytes, 0)

        lat = chronicle_lob.bench(ops=5_000, seed=7, latency=True)
        self.assertIsNotNone(lat.ops_per_sec)
        self.assertIsNotNone(lat.p50_ns)
        self.assertIsNotNone(lat.p99_ns)
        self.assertIsNotNone(lat.p99_99_ns)

    def test_streaming_scan_wal_depth_and_diff(self) -> None:
        config = chronicle_lob.BookSpec(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
            default_stp="cancel-incoming",
        )
        builder = chronicle_lob.WalBuilder()
        builder.add(order_id=1, participant=10, side="bid", price=100, qty=5)
        builder.add(order_id=2, participant=20, side="bid", price=99, qty=8)
        builder.add(order_id=3, participant=30, side="ask", price=102, qty=4)
        builder.amend(order_id=1, new_price=100, new_qty=9)
        clean_bytes = builder.to_bytes()

        # 1. Clean scan_wal + torn header + torn payload + corrupt tail + CRC mismatch.
        clean_scan = chronicle_lob.scan_wal(clean_bytes)
        self.assertEqual(clean_scan.frame_count, 4)
        self.assertEqual(clean_scan.first_seq, 1)
        self.assertEqual(clean_scan.last_seq, 4)
        self.assertEqual(clean_scan.valid_bytes, len(clean_bytes))
        self.assertEqual(clean_scan.discarded_trailing_bytes, 0)

        # Appending a 10-byte valid frame prefix OR a full header + short payload is a torn tail.
        extra = chronicle_lob.WalBuilder(start_seq=5)
        extra.cancel(order_id=2)
        extra_bytes = extra.to_bytes()
        for cut in (10, 36):
            torn = clean_bytes + extra_bytes[:cut]
            scan = chronicle_lob.scan_wal(torn)
            self.assertEqual(scan.frame_count, 4)
            self.assertEqual(scan.valid_bytes, len(clean_bytes))
            self.assertEqual(scan.discarded_trailing_bytes, cut)
            streamed = list(chronicle_lob.iter_wal_frames(torn, allow_truncated_tail=True))
            self.assertEqual(len(streamed), 4)
            with self.assertRaises(chronicle_lob.ChronicleError):
                chronicle_lob.read_wal_frames(torn)

        # Bad magic in tail raises ChronicleError even with scan_wal / allow_truncated_tail.
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"bad magic"):
            chronicle_lob.scan_wal(clean_bytes + b"BAD\x00\x01")

        # CRC bit-flip inside payload fails cleanly.
        damaged = bytearray(clean_bytes)
        damaged[40] ^= 0x01
        with self.assertRaisesRegex(chronicle_lob.ChronicleError, r"CRC32C mismatch"):
            chronicle_lob.scan_wal(bytes(damaged))

        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            wal_path = builder.write(tmp_dir / "session.wal")

            # Streaming file iteration handles torn tail from disk too.
            torn_path = tmp_dir / "torn.wal"
            torn_path.write_bytes(clean_bytes + extra_bytes[:36])
            self.assertEqual(chronicle_lob.scan_wal(torn_path).discarded_trailing_bytes, 36)
            self.assertEqual(
                len(list(chronicle_lob.iter_wal_frames(torn_path, allow_truncated_tail=True))),
                4,
            )

            # depth() at intermediate sequence vs final vs standalone snapshot.
            mid_depth = chronicle_lob.depth(wal_path, config=config, at_seq=2, levels=5)
            self.assertEqual(mid_depth.seq, 2)
            self.assertEqual(mid_depth.live_orders, 2)
            self.assertEqual(mid_depth.best_bid, (100, 5))
            self.assertIsNone(mid_depth.best_ask)
            self.assertEqual(len(mid_depth.bids), 2)

            end_depth = chronicle_lob.depth(wal_path, config=config)
            self.assertEqual(end_depth.seq, 4)
            self.assertEqual(end_depth.best_bid, (100, 9))
            self.assertEqual(end_depth.best_ask, (102, 4))

            snap_a = tmp_dir / "a.csnp"
            snap_b = tmp_dir / "b.csnp"
            snap_c = tmp_dir / "c.csnp"
            chronicle_lob.snapshot(wal_path, snap_a, config=config)
            snap_b.write_bytes(snap_a.read_bytes())

            # Snapshot depth without --wal.
            snap_depth = chronicle_lob.depth(snapshot_path=snap_a)
            self.assertEqual(snap_depth, end_depth)

            # Build another snapshot with order 1 amended differently for diff().
            builder_c = chronicle_lob.WalBuilder()
            builder_c.add(order_id=1, participant=10, side="bid", price=100, qty=5)
            builder_c.add(order_id=2, participant=20, side="bid", price=99, qty=8)
            builder_c.add(order_id=3, participant=30, side="ask", price=102, qty=4)
            wal_c = builder_c.write(tmp_dir / "c.wal")
            chronicle_lob.snapshot(wal_c, snap_c, config=config)

            same_diff = chronicle_lob.diff(snap_a, snap_b)
            self.assertTrue(same_diff.identical)
            self.assertEqual(same_diff.exit_code, 0)
            self.assertEqual(same_diff.changed_orders, ())

            changed_diff = chronicle_lob.diff(snap_c, snap_a)
            self.assertFalse(changed_diff.identical)
            self.assertEqual(changed_diff.exit_code, 1)
            self.assertEqual(len(changed_diff.changed_orders), 1)
            self.assertEqual(changed_diff.changed_orders[0].order_id, 1)
            self.assertEqual(changed_diff.changed_orders[0].left.qty, 5)
            self.assertEqual(changed_diff.changed_orders[0].right.qty, 9)

    def test_v2_snapshot_and_lifecycle_wal_frames(self) -> None:
        config = chronicle_lob.BookSpec(
            max_orders=64,
            grid_len=640,
            tick_size=1,
            grid_start_tick=1,
        )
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
            stp="cancel-both",
        )
        raw = builder.to_bytes()
        frames = chronicle_lob.read_wal_frames(raw)
        self.assertEqual(len(frames), 5)
        self.assertEqual(frames[0].command_type, "enter-opening-auction")
        self.assertEqual(frames[3].command_type, "uncross-opening-auction")
        self.assertEqual(frames[3].reference_price, 102)
        self.assertEqual(frames[4].command_type, "add-iceberg")
        self.assertEqual(frames[4].order_type, "iceberg")
        self.assertEqual(frames[4].display_qty, 3)

        # CLI replay + v2 snapshot roundtrip (both auction phase & iceberg reserve).
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            wal_path = builder.write(tmp_dir / "lifecycle.wal")
            ver = chronicle_lob.verify(wal_path, config=config)
            self.assertTrue(ver.ok)
            rep = chronicle_lob.replay(wal_path, config=config, seed=11)
            kinds = [ev.kind for ev in rep.events]
            self.assertIn("phase-changed", kinds)
            self.assertIn("auction-uncrossed", kinds)

            snap_iceberg = tmp_dir / "iceberg.csnp"
            chronicle_lob.snapshot(wal_path, snap_iceberg, config=config)
            hdr = chronicle_lob.read_snapshot_header(snap_iceberg)
            self.assertEqual(hdr.version, 2)
            self.assertEqual(hdr.phase, "continuous")
            self.assertEqual(hdr.live_order_count, 1)

            auction_builder = chronicle_lob.WalBuilder()
            auction_builder.enter_opening_auction()
            auction_builder.add(order_id=10, participant=1, side="bid", price=105, qty=5)
            auction_builder.add(order_id=11, participant=2, side="ask", price=100, qty=5)
            auction_wal = auction_builder.write(tmp_dir / "auction.wal")
            snap_auction = tmp_dir / "auction.csnp"
            chronicle_lob.snapshot(auction_wal, snap_auction, config=config)
            hdr_auc = chronicle_lob.read_snapshot_header(snap_auction)
            self.assertEqual(hdr_auc.version, 2)
            self.assertEqual(hdr_auc.phase, "opening-auction")
            self.assertTrue(hdr_auc.split_levels)

            # Corrupt reserved header bytes on CSNP v2 must fail.
            bad_snap = bytearray(snap_auction.read_bytes())
            bad_snap[62] = 1
            with self.assertRaisesRegex(
                chronicle_lob.ChronicleError, r"nonzero header\.reserved"
            ):
                chronicle_lob.read_snapshot_header(bytes(bad_snap))


if __name__ == "__main__":
    unittest.main()
