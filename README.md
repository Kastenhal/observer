# Observer

Nodes are loose thoughts; Observer connects loose thoughts.

A note app that stays on your phone. Press and hold anywhere for the hexagon wheel: New node, Spaces, Find, Undo and history. Observer splits what you say into ideas, finds the people, places and things they mention, and links them. Each space (your life, or a world you are building) is its own canvas.

- **Logic:** `crates/observer-core/src/space.rs` (spaces, moments, aspects, links, the still layout, Find, versions, undo) and `wheel.rs` / `slots.rs` (the wheel and what sits in each slot).

- **Use it:** open the app link in Safari on iPhone, then Share › Add to Home Screen. It works offline.
- **Privacy:** your nodes are stored only on your device (IndexedDB). Nothing is sent anywhere.
- **Code:** Rust + WebAssembly. `crates/observer-core` is the logic (`cargo test`), `crates/observer-web` draws it.
- **Build:** `./build.sh && python3 bundle.py && python3 pwa.py`, then copy `dist-pwa/*` into the top folder and `docs/` (GitHub Pages serves whichever is set).
