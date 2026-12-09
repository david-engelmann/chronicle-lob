# Interactive WASM Order Book & CWAL Playground

Submit `Limit`, `Ioc`, `Fok`, `PostOnly`, `Amend`, `Cancel`, and `CancelByParticipant` commands to a real `chronicle-core::Book` compiled to WebAssembly, inspect its live 64-ary hierarchical bitmaps in pure-Rust SVG, and flip or truncate bytes in the emitted `CWAL` v1 write-ahead log to test `chronicle_wal::scan_log` CRC32C tamper and crash-tail detection.

<p>
  <a href="./playground/index.html" target="_blank" rel="noopener">Open full-screen playground</a>
</p>

<iframe
  src="./playground/index.html"
  title="chronicle-lob WASM Order Book and CWAL Playground"
  style="width: 100%; height: 820px; border: 1px solid #30363d; border-radius: 8px; background: #0d1117;">
</iframe>

## Building Locally

```sh
wasm-pack build playground --target web --out-dir pkg --no-opt
bash book/sync-docs.sh
mdbook serve book
```
