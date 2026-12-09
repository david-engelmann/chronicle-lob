# Interactive 4-Panel X-Ray Order Book & CWAL Playground

Drive a real `chronicle-core::Book` (`grid_len = 8192`, `max_orders = 64`) and `chronicle-wal` compiled to WebAssembly across five presets:

1. **Multi-Level Sweep + L3 FIFO**: populates all three hierarchical bitmap levels (`L2 -> L1 -> L0`), cancels a resting order to thread the SoA LIFO `free_list_head`, and sweeps across FIFO queues.
2. **Self-Trade Prevention (`CancelIncoming` / `CancelResting` / `CancelBoth`)**: switch policies and submit crossing own orders.
3. **Amend Priority Preservation vs Reset**: compare quantity reduction (retains FIFO head) against price change or size increase (moves to level tail).
4. **Atomic Preflight Rejection**: inspect `PostOnlyWouldCross` and `FokInsufficientLiquidity` leaving `seq` and WAL bytes untouched.
5. **Crash Tail vs 1-Bit CRC32C**: drag the Crash-Cut EOF slider to truncate frame 4 mid-write (`discarded=19`, `recover()` clean) or click any byte in the field-colored `CWAL` v1 hex grid to flip 1 bit and trigger `CorruptWalRecord`.

<p>
  <a href="./playground/index.html" target="_blank" rel="noopener">Open full-screen X-Ray workbench</a>
</p>

<iframe
  src="./playground/index.html"
  title="chronicle-lob 4-Panel X-Ray WASM Matching Engine"
  style="width: 100%; height: 1160px; border: 1px solid #30363d; border-radius: 8px; background: #0d1117;">
</iframe>

## Building Locally

```sh
wasm-pack build playground --target web --out-dir pkg --release
bash book/sync-docs.sh
mdbook serve book
```
