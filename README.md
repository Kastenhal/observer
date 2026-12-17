# Observer

A note app that stays on your phone. Press and hold anywhere for the hexagon wheel, jot a node, find it again later.

- **Use it:** open the app link in Safari on iPhone, then Share › Add to Home Screen. It works offline.
- **Privacy:** your nodes are stored only on your device (IndexedDB). Nothing is sent anywhere.
- **Code:** Rust + WebAssembly. `crates/observer-core` is the logic (`cargo test`), `crates/observer-web` draws it.
- **Build:** `./build.sh && python3 bundle.py && python3 pwa.py`, then copy `dist-pwa/` into `docs/` (served by GitHub Pages).
