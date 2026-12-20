# Observer

Nodes are loose thoughts; Observer connects loose thoughts.

Developed by **Somuh**.

A note app that stays on your phone. Press and hold anywhere for the hexagon wheel: New node, Spaces, Find, Undo and history. Observer splits what you say into ideas, finds the people, places and things they mention, and links them. Each space (your life, or a world you are building) is its own canvas.

- **Use it:** open the app link in Safari on iPhone, then Share › Add to Home Screen. It works offline.
- **Privacy:** your nodes are stored only on your device (IndexedDB). Nothing is sent anywhere.
- **Code:** Rust + WebAssembly. `crates/observer-core` is the logic (`cargo test`), `crates/observer-web` draws it.
- **Build:** `./build.sh && python3 bundle.py && python3 pwa.py`, then copy `dist-pwa/*` into the top folder and `docs/` (GitHub Pages serves whichever is set).

## How the code is laid out

| Where | What lives there (one place per concept) |
| --- | --- |
| `crates/observer-core/src/blob.rs` | The zoomed-out shape: aspects melt into one smooth outline (metaball, marching squares, Chaikin) |
| `crates/observer-core/src/space.rs` | Spaces, moments (nodes), aspects that count, links, the still layout, Find, versions, samples; each moment is read once and kept (`MEMO`) |
| `crates/observer-core/src/history.rs` | Undo and redo: steps share one pool of nodes, and saving writes only what changed |
| `crates/observer-core/src/aspects.rs` | Aspect kinds and the first-pass rules that spot names in your words |
| `crates/observer-core/src/sort.rs` | Sentence split and each idea's part (Where, Did, Felt, Thought, To-do) |
| `crates/observer-core/src/slots.rs` | What sits in each wheel slot (main, node and aspect wheels) |
| `crates/observer-core/src/wheel.rs`, `geom.rs` | How the wheel reacts to press, flick, lift; the hexagon's shape |
| `crates/observer-core/src/view.rs` | Pan and zoom |
| `crates/observer-web/src/` | Drawing it in the browser: `lib.rs` (the app), `dom.rs`, `store.rs` (IndexedDB), `icons.rs` + `lucide.rs` (line icons) |
| `web/` | The page and its stylesheet |
| `tests/` | Checks that run against the whole app (see below) |
| `ai-test.html` (and its copy in `docs/`) | The separate hidden page for testing an on-device AI model on a phone; not part of the app |
| `index.html`, `docs/`, `sw.js`, icons | The built app GitHub Pages serves. Built files only: never edit by hand |

## Code rules

1. **One place per concept.** Each idea (a node, an aspect, a wheel slot) has one home in the table above. Logic goes in `observer-core`, never in the web crate, so it can be tested.
2. **Replacing a feature means deleting the old one in the same change.** Old code is not kept "just in case": git history keeps it. No commented-out code, no unused functions, slots, icons, CSS rules or settings.
3. **No leftover scripts.** A script either becomes a maintained check in `tests/` or is not committed. Screenshots and one-off experiments stay out of the repo.
4. **Tests for core logic.** Every rule in `observer-core` has a `cargo test`. A test only for code the app no longer uses is deleted with that code.
5. **Prove it before removing it, and prove nothing changed after.** Before each pull request:
   - `cargo test -p observer-core` passes.
   - `tests/deadcode.sh` prints nothing (no Rust the app doesn't use).
   - `python3 tests/deadcss.py` prints nothing (no CSS that can never match).
   - For a cleanup, run `node tests/smoke.mjs` on the old and new build and compare: the page must be the same at every step.
6. **Old saves keep loading.** Anything stored on a phone (IndexedDB) stays readable: change a saved type only with serde defaults or aliases, and test it.

## Checks

```sh
cargo test -p observer-core                         # logic
tests/deadcode.sh                                   # unused Rust (needs the wasm32 target)
python3 tests/deadcss.py                            # unused CSS
./build.sh && python3 bundle.py
node tests/smoke.mjs dist/observer-rust.html /tmp/after     # 18 steps through the app, screenshots + page text
node tests/smoke.mjs --compare /tmp/before /tmp/after       # same page at every step?
```
