//! Observer in the browser: a blank canvas, the wheel, and notes as dots.
//!
//! The logic lives in `observer-core` (plain Rust, tested with `cargo test`). This crate draws it
//! with the page's own HTML and CSS (style.css, same as the JS prototype), feeds it pointer and key
//! events, and saves to IndexedDB. It compiles to WebAssembly, so it runs in every modern browser,
//! iPhone Safari included.

mod dom;
mod icons;
mod lucide;
mod store;
mod sky;

use dom::*;
use observer_core::geom::{pt, wedge_d, ANG, DIR_NAMES};
use observer_core::gravity;
use observer_core::aspects::{self, AKind, Aspect, Index, State};
use observer_core::days::{self, Layout, Level};
use observer_core::notes::{step_label, Closed, History, Notes, Snap};
use observer_core::sort::{self, Kind};
use observer_core::copy;
use observer_core::profile::{self, QState};
use observer_core::slots::{build_wheel, canvas_slots, group_slots, note_slots_for, Action, Cell, Slots, ViewMode};
use observer_core::view::{View, Viewport, SLIDE_MS};
use observer_core::wheel::{Effect, KeyOut, Phase, Wheel};
use observer_core::{Pt, FEEL};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, HtmlElement, HtmlTextAreaElement, IdbDatabase, KeyboardEvent, PointerEvent, WheelEvent};

/* ---------- one app per page ---------- */

type Job = Box<dyn FnOnce(&mut App)>;
thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static QUEUE: RefCell<VecDeque<Job>> = const { RefCell::new(VecDeque::new()) };
    static VP: std::cell::Cell<Option<Viewport>> = const { std::cell::Cell::new(None) };
}

/// Run `f` on the app. If the app is busy (the browser fired an event in the middle of our own
/// work, e.g. focus() firing focusin), `f` waits and runs right after, instead of crashing.
fn with_app(f: impl FnOnce(&mut App) + 'static) {
    QUEUE.with(|q| q.borrow_mut().push_back(Box::new(f)));
    APP.with(|a| {
        let Ok(mut guard) = a.try_borrow_mut() else { return };
        let Some(app) = guard.as_mut() else { return };
        let mut jobs = 0;
        app.sky_quiet = false;
        while let Some(job) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
            job(app);
            jobs += 1;
        }
        // Whatever happened may have changed what the sky shows: paint it next frame (once).
        // Only a gravity frame that asked for quiet (far out, sub-pixel drift) skips it.
        if !(jobs == 1 && app.sky_quiet) {
            app.queue_sky();
        }
    });
}

/// Bottom sheets sit on the phone keyboard, not behind it: --kb is how much of the page the keyboard
/// (or browser bar) covers at the bottom, --vvh the height still visible.
fn set_keyboard_vars() {
    let Some(vv) = window().visual_viewport() else { return };
    let kb = (inner_h() - vv.height() - vv.offset_top()).max(0.0);
    if let Some(root) = doc().document_element() {
        let root: HtmlElement = root.unchecked_into();
        set_style(&root, "--kb", &format!("{kb:.0}px"));
        set_style(&root, "--vvh", &format!("{:.0}px", vv.height()));
    }
}

/// Lets a bottom sheet (the aspect overview or an open node) be dragged open and closed.
fn wire_sheet(panel: &HtmlElement) {
    // Drag the sheet with a finger (touch events, so we can decide per move whether it scrolls or moves).
    let ty = |e: &Event| {
        let t = js_sys::Reflect::get(e, &"touches".into()).ok().and_then(|l| js_sys::Reflect::get(&l, &0.into()).ok());
        t.and_then(|t| js_sys::Reflect::get(&t, &"clientY".into()).ok()).and_then(|v| v.as_f64())
    };
    on(&panel, "touchstart", false, Some(true), move |e| {
        if closest(&e, "input, textarea, [contenteditable]").is_some() {
            return;
        }
        let handle = closest(&e, ".ov-grab, .ov-head, .ne-bar").is_some();
        if let Some(y) = ty(&e) {
            with_app(move |a| a.sheet_down(y, handle));
        }
    });
    on(&panel, "touchmove", false, Some(false), move |e| {
        let Some(y) = ty(&e) else { return };
        let took = with_app_ret(move |a| a.sheet_move(y)).unwrap_or(false);
        if took {
            e.prevent_default();
        }
    });
    on(&panel, "touchend", false, None, |_| with_app(|a| a.sheet_up()));
    on(&panel, "touchcancel", false, None, |_| with_app(|a| a.sheet_up()));
    // A mouse can drag it too.
    on(&panel, "pointerdown", false, None, |e| {
        let pe: &PointerEvent = e.unchecked_ref();
        if pe.pointer_type() != "mouse" || pe.button() != 0 || closest(&e, "input, textarea, [contenteditable]").is_some() {
            return;
        }
        let handle = closest(&e, ".ov-grab, .ov-head, .ne-bar").is_some();
        let y = client(&e).y;
        with_app(move |a| a.sheet_down(y, handle));
    });
    // A drag that moved the sheet isn't a tap on the button it started on.
    on(&panel, "click", true, None, |e| {
        if with_app_ret(|a| std::mem::take(&mut a.sheet_moved)).unwrap_or(false) {
            e.prevent_default();
            e.stop_propagation();
        }
    });
}

/// Run `f` on the app now and return its answer; None if the app is busy (then nothing runs).
fn with_app_ret<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let Ok(mut guard) = a.try_borrow_mut() else { return None };
        guard.as_mut().map(f)
    })
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    let app = App::new();
    APP.with(|a| *a.borrow_mut() = Some(app));
    wire();
    with_app(|app| app.boot());
}

/* ---------- state ---------- */

#[derive(Clone)]
struct Ctx {
    /// Where the hold started, on the canvas.
    world: Pt,
    /// The note whose wheel this is, if any.
    note: Option<String>,
    /// The group held in, if any (its wheel: new notes and groups land inside it).
    group: Option<String>,
}

/// How a note looks when zoomed in (Markus picks from the numbered mockups; style.css #notes[data-look]).
const NODE_LOOK: &str = "2"; // Markus picked 2: the icon replaces the dot

#[derive(Clone, Copy, PartialEq)]
enum PressPhase {
    Pending,
    Wheel,
    Pan,
}
/// A press on the empty canvas: becomes the wheel (hold still) or a pan (move).
/// A finger or mouse on the aspect overview sheet.
struct SheetDrag {
    start: f64,
    y0: f64,
    /// None = not decided yet; Some(true) = moving the sheet; Some(false) = scrolling its content.
    owned: Option<bool>,
    /// Pressed on the grabber or the title row: always moves the sheet.
    handle: bool,
    trail: Vec<(f64, f64)>,
}

/// Velocity (px/ms) over the last 80 ms of samples.
fn velocity(trail: &[(f64, f64)]) -> f64 {
    let Some(&(t1, y1)) = trail.last() else { return 0.0 };
    let Some(&(t0, y0)) = trail.iter().find(|(t, _)| t1 - t <= 80.0) else { return 0.0 };
    if t1 - t0 < 8.0 { 0.0 } else { (y1 - y0) / (t1 - t0) }
}

struct Press {
    phase: PressPhase,
    start: Pt,
    timer: i32,
    ring_timer: i32,
    view0: View,
}
/// A press on a note's dot: a hold opens the note's wheel.
/// A note being dragged (to group it, ungroup it, or just move it).
struct Drag {
    id: String,
    before: Snap,
    grab: Pt,
    /// Where the press started on screen: a drag that ends this close is a tap after all.
    start: Pt,
}

/// A press on a note that moves more than this (screen px) before the hold time is a drag;
/// one that stays inside it until the hold time opens the note's wheel. Never both.
const DRAG_START: f64 = 6.0;
/// A drag let go within this distance of where it started is treated as a tap (opens the note).
const TAP_SLOP: f64 = 10.0;

struct DotPress {
    id: String,
    start: Pt,
    last: Pt,
    timer: i32,
    pointer_type: String,
    pointer_id: i32,
}

struct App {
    surface: HtmlElement,
    world: HtmlElement,
    notes_layer: HtmlElement,
    wheel_el: HtmlElement,
    hint: HtmlElement,
    toast: HtmlElement,
    live: HtmlElement,
    db: Option<IdbDatabase>,
    reduce_motion: bool,

    view: View,
    anim_gen: u32,
    view_timer: i32,

    wheel: Wheel,
    ctx: Option<Ctx>,
    closed_ctx: Option<Ctx>,
    levels: Vec<HtmlElement>,
    wheel_pointer: Option<i32>,
    return_focus: Option<HtmlElement>,
    press: Option<Press>,
    ring: Option<HtmlElement>,
    /// Fingers down on the canvas, for pinch to zoom.
    touches: HashMap<i32, Pt>,
    /// A pinch: finger distance and midpoint at the start, and the view then.
    pinch: Option<(f64, Pt, View)>,
    /// Last pinch midpoint, to spring the zoom back from past its limits there.
    pinch_mid: Pt,
    pinch_ids: (i32, i32),
    /// A pinch happened in this touch sequence: letting go must not open a node (Markus, Dec 16).
    pinched: bool,
    /// Clicks on dots are ignored until then (just after a pinch or a pan ends).
    no_tap_until: f64,
    /// Move node was picked on this node's wheel: the next drag carries it.
    moving: Option<String>,
    /// The constellation in focus, fixed when you open it (Markus, Dec 16: stepping through it
    /// dropped nodes as Observer re-read them). Cleared when the aspect closes.
    focus_set: Option<(String, Vec<String>)>,
    /// What the zoomed-out shapes were last drawn from (zoom + places); 0 = none drawn.
    hull_sig: std::cell::Cell<u64>,
    /// Colours handed to clusters that have no colour of their own yet, least used first, kept.
    cl_cols: std::cell::RefCell<HashMap<String, &'static str>>,
    /// Where a mouse wheel scroll or zoom is gliding to (Markus, Dec 16: notches felt jarring).
    wheel_to: Option<(u32, View)>,
    /// The Find panel (canvas wheel, down), while open.
    find_panel: Option<HtmlElement>,
    /// The open node is being read, not edited (Markus, Dec 17): the pencil turns editing on.
    reading: bool,
    layer_vars: RefCell<String>,
    inv_k: f64,
    grav_frames: u32,
    fling_on: bool,
    /// Walking an aspect's constellation (Markus, Dec 15): the aspect whose nodes you step through.
    walk: Option<String>,
    walk_switching: bool,
    /// Dots taken off the page (display none) because they're off screen or melted away. With many
    /// nodes, restyling every dot on each zoom step was most of the cost.
    off: std::collections::HashSet<String>,
    cull_queued: bool,
    /// Dots not moved on the page while melted (their nodes moved).
    dots_stale: std::cell::Cell<bool>,
    /// Stars, cluster shapes and bonds, painted on one canvas (Dec 16: 60 fps on phones).
    sky: sky::Sky,
    /// Zoom changes the tap targets' size only once zooming pauses (restyling every node each frame is slow).
    inv_timer: i32,
    /// Set by a gravity frame that needs no repaint.
    sky_quiet: bool,
    /// The zoom the cluster shapes were last worked out for.
    groups_k: std::cell::Cell<f64>,
    /// Recent pointer positions while panning (time ms, screen point), for the fling on release.
    trail: Vec<(f64, Pt)>,
    /// The aspect overview sheet (Markus, Dec 15: drag it open and closed like Apple's sheets).
    /// Offset down from fully open, in px; detent 0 = full, 1 = peek.
    sheet_y: f64,
    sheet_detent: u8,
    sheet_gen: u32,
    sheet_drag: Option<SheetDrag>,
    /// A drag just moved the sheet: swallow the click that may follow on a button.
    sheet_moved: bool,

    notes: Notes,
    dots: HashMap<String, HtmlElement>,
    editor: Option<(HtmlElement, HtmlTextAreaElement)>,
    dot_press: Option<DotPress>,
    drag: Option<Drag>,
    /// The group outlines, drawn behind the notes.
    hulls: Element,
    /// Undo and redo.
    hist: History,
    /// The notes as they were when the open note was opened (one undo step per writing session).
    edit_before: Option<Snap>,
    /// Notes Claude is sorting right now.
    sorting: std::collections::HashSet<String>,
    /// The open note shows what you wrote (true) instead of Observer's items.
    show_original: bool,
    save_timer: i32,
    toast_timer: i32,
    hist_timer: i32,
    /// What kind of step the open note's writing session is ("new-note" or "write").
    edit_kind: &'static str,
    /// Free (where you put things) or Days.
    mode: ViewMode,
    /// The Free view's pan and zoom, to go back to after Days.
    free_view: Option<View>,
    /// The Days layout, when in Days.
    days: Layout,
    days_pos: HashMap<String, Pt>,
    /// The history list, when open.
    hist_panel: Option<HtmlElement>,
    /// Your profile, when open (wheel slot 5): the area shown, the question open, naming yourself.
    prof_panel: Option<HtmlElement>,
    /// The question screen's step (0 = your name, then the questions), or None: your profile.
    prof_step: Option<usize>,
    prof_naming: bool,
    /// The area whose questions you are editing in your profile.
    prof_edit: Option<profile::Area>,
    /// Fibres between nodes that share aspects (drawn in screen space, under the nodes).
    fibres: Element,
    /// The aspect whose overview is open, the view to go back to, and its panel.
    overview: Option<String>,
    /// Gravity (gravity.rs): running, each node's speed between frames, the nodes in order and their links.
    grav_on: bool,
    grav_vel: HashMap<String, (f64, f64)>,
    grav_ids: Vec<String>,
    grav_mass: Vec<f64>,
    /// Nodes that share no aspect with any other: they gather in one soft cloud to the side.
    grav_loose: Vec<bool>,
    grav_groups: Vec<Vec<usize>>,
    grav_anchor: Option<Pt>,
    grav_links: Vec<gravity::Link>,
    /// Each node's biggest aspect: zoomed out, it decides which shape the node melts into.
    grav_main: Vec<Option<String>>,
    grav_calm: u32,
    grav_alpha: f64,
    /// What gravity last worked on (nodes, links, pins): opening or closing a node doesn't change it, so it doesn't stir things up again.
    grav_sig: String,
    /// Make room (Markus, Dec 15: the open card is a physical thing in the space): how far each
    /// neighbour is nudged out from under the open card, in canvas units. Only how they're drawn;
    /// where they really are doesn't change, so it's never a history step.
    room: HashMap<String, Pt>,
    room_gen: u32,
    /// The side the open card took, kept while it stays open so it doesn't hop as you type.
    pre_view: Option<View>,
    ov_panel: Option<HtmlElement>,
    /// Which action is open in the panel: "rename", "merge" or "colour".
    ov_tool: Option<&'static str>,
    /// Claude's summary per aspect, with the nodes' texts it was written from.
    summaries: HashMap<String, (String, String)>,
}

fn is_inside(container: &HtmlElement) -> bool {
    active_element().map(|a| container.contains(Some(&a))).unwrap_or(false)
}

impl App {
    fn new() -> Self {
        let world = by_id("world");
        let notes_layer = create("div");
        notes_layer.set_id("notes");
        let _ = notes_layer.dataset().set("look", NODE_LOOK);
        world.append_child(&notes_layer).unwrap();
        let hulls = doc().create_element_ns(Some("http://www.w3.org/2000/svg"), "svg").unwrap();
        let _ = hulls.set_attribute("id", "hulls");
        let _ = hulls.set_attribute("aria-hidden", "true");
        let _ = notes_layer.append_child(&hulls);
        let fibres = doc().create_element_ns(Some("http://www.w3.org/2000/svg"), "svg").unwrap();
        let _ = fibres.set_attribute("id", "fibres");
        let _ = fibres.set_attribute("aria-hidden", "true");
        let surface = by_id("surface");
        // On top (Markus, Dec 16): whatever is in focus, its constellation or fibres, is drawn above the rest.
        let _ = world.after_with_node_1(&fibres);
        let _ = surface;
        let reduce_motion = reduce_motion();
        let mut wheel = Wheel::new(FEEL);
        wheel.reduce_motion = reduce_motion;
        App {
            surface: by_id("surface"),
            world,
            notes_layer,
            wheel_el: by_id("wheel"),
            hint: by_id("hint"),
            toast: by_id("toast"),
            live: by_id("live"),
            db: None,
            reduce_motion,
            view: View { x: inner_w() / 2.0, y: inner_h() / 2.0, k: 1.0 },
            anim_gen: 0,
            view_timer: 0,
            wheel,
            ctx: None,
            closed_ctx: None,
            levels: Vec::new(),
            wheel_pointer: None,
            return_focus: None,
            press: None,
            ring: None,
            touches: HashMap::new(),
            pinch: None,
            pinch_mid: Pt::new(0.0, 0.0),
            pinch_ids: (-1, -1),
            pinched: false,
            no_tap_until: 0.0,
            moving: None,
            focus_set: None,
            hull_sig: std::cell::Cell::new(0),
            cl_cols: Default::default(),
            wheel_to: None,
            find_panel: None,
            reading: false,
            layer_vars: RefCell::new(String::new()),
            inv_k: 0.0,
            grav_frames: 0,
            fling_on: false,
            walk: None,
            walk_switching: false,
            off: Default::default(),
            cull_queued: false,
            dots_stale: std::cell::Cell::new(false),
            sky: sky::Sky::new(&by_id("world")),
            inv_timer: 0,
            sky_quiet: false,
            groups_k: std::cell::Cell::new(-1.0),
            trail: Vec::new(),
            sheet_y: 0.0,
            sheet_detent: 1,
            sheet_gen: 0,
            sheet_drag: None,
            sheet_moved: false,
            notes: Notes::default(),
            dots: HashMap::new(),
            editor: None,
            dot_press: None,
            drag: None,
            hulls,
            sorting: Default::default(),
            hist: History::default(),
            edit_before: None,
            show_original: false,
            save_timer: 0,
            toast_timer: 0,
            hist_timer: 0,
            edit_kind: "write",
            // Home is the day stream (Markus, Dec 16). ?view=sky opens the sky instead (for tests).
            mode: ViewMode::Days, // one view (Dec 17: the Sky view option was removed)
            free_view: None,
            days: Layout::default(),
            days_pos: HashMap::new(),
            hist_panel: None,
            grav_on: false,
            grav_vel: HashMap::new(),
            grav_ids: Vec::new(),
            grav_mass: Vec::new(),
            grav_loose: Vec::new(),
            grav_groups: Vec::new(),
            grav_anchor: None,
            grav_links: Vec::new(),
            grav_main: Vec::new(),
            grav_calm: 0,
            grav_alpha: 1.0,
            grav_sig: String::new(),
            room: HashMap::new(),
            room_gen: 0,
            prof_panel: None,
            prof_step: None,
            prof_naming: false,
            prof_edit: None,
            fibres,
            overview: None,
            pre_view: None,
            ov_panel: None,
            ov_tool: None,
            summaries: HashMap::new(),
        }
    }

    fn boot(&mut self) {
        let _ = doc().body().unwrap().class_list().add_1("feel");
        self.apply_look();
        self.apply_view(false);
        store::open(|res| {
            with_app(move |app| match res {
                Ok(db) => {
                    let db2 = db.clone();
                    app.db = Some(db);
                    store::get_meta(&db2, "view", |v| with_app(move |app| app.load_view(v)));
                    store::get_meta(&db2, "book", |v| with_app(move |app| app.notes.book = serde_wasm_bindgen::from_value(v).unwrap_or_default()));
                    store::get_meta(&db2, "profile", |v| with_app(move |app| app.notes.profile = serde_wasm_bindgen::from_value(v).unwrap_or_default()));
                    store::get_meta(&db2, "settings", |v| {
                        with_app(move |app| {
                            app.notes.settings = serde_wasm_bindgen::from_value(v).unwrap_or_default();
                            app.apply_settings();
                        })
                    });
                    store::get_meta(&db2, "trash", |v| with_app(move |app| app.notes.trash = serde_wasm_bindgen::from_value(v).unwrap_or_default()));
                    store::get_meta(&db2, "history", |v| {
                        with_app(move |app| {
                            if let Ok(h) = serde_wasm_bindgen::from_value::<History>(v) {
                                app.hist = h;
                            }
                        })
                    });
                    // Groups after notes: tidying needs both (older groups get their spot from their notes).
                    let db3 = db2.clone();
                    store::get_meta(&db2, "notes", move |v| {
                        with_app(move |app| {
                            app.notes.list = serde_wasm_bindgen::from_value(v).unwrap_or_default();
                            store::get_meta(&db3, "groups", |v| {
                                with_app(move |app| {
                                    app.notes.groups = serde_wasm_bindgen::from_value(v).unwrap_or_default();
                                    if app.notes.groups.iter().all(|g| g.x == 0.0 && g.y == 0.0) {
                                        app.notes.tidy_groups();
                                    }
                                    // Groups were removed (Markus, Dec 15): notes leave their groups and stay where they are.
                                    if !app.notes.groups.is_empty() || app.notes.list.iter().any(|n| n.group.is_some()) {
                                        app.notes.groups.clear();
                                        for n in app.notes.list.iter_mut() {
                                            n.group = None;
                                        }
                                        app.persist();
                                    }
                                    let db = app.db.clone();
                                    if let Some(db) = db {
                                        store::get_meta(&db, "mode", |v| {
                                            with_app(move |app| {
                                                let _ = v; // Days view removed (Markus, Dec 15): always the free canvas
                                                app.load_notes();
                                            })
                                        });
                                    }
                                })
                            });
                        })
                    });
                }
                Err(e) => app.show_toast(&format!("Could not open local storage: {e}")),
            })
        });
        // Ask the browser to keep this data. Nothing to do with the answer.
        let _ = window().navigator().storage().persist();
    }

    fn load_view(&mut self, v: JsValue) {
        if let Ok(v) = serde_wasm_bindgen::from_value::<View>(v) {
            if v.is_valid() {
                // The saved view is the sky's; home always opens on today.
                if self.mode == ViewMode::Days {
                    self.free_view = Some(v);
                } else {
                    self.view = v;
                    self.apply_view(false);
                }
            }
        }
    }

    fn load_notes(&mut self) {
        toggle(&self.notes_layer, "days", self.mode == ViewMode::Days);
        self.relayout();
        let ids: Vec<String> = self.notes.list.iter().map(|n| n.id.clone()).collect();
        for id in ids {
            self.dot(&id);
        }
        self.draw_groups();
        self.kick_gravity();
        if self.mode == ViewMode::Days {
            self.view = self.home_view();
            self.apply_view(false);
        }
    }

    /// The fixed look of the wheel (feel mode), as CSS variables, so style.css stays the one place for style.
    fn apply_look(&self) {
        let root: HtmlElement = doc().document_element().unwrap().unchecked_into();
        let s = root.style();
        for (k, v) in [
            ("--w-gap", format!("{}px", FEEL.gap)),
            ("--w-name", "11px".into()),
            ("--w-op", "1".into()),
            ("--w-shadow", "0.18".into()),
            ("--w-dim", "0.7".into()),
            ("--w-anim", format!("{}ms", FEEL.open_ms)),
            ("--w-from", "0.92".into()),
            ("--w-grow", "1.04".into()),
            ("--g-blur", "6px".into()), // see-through hexagon (was 14px)
            ("--g-tint", "30%".into()), // see-through hexagon (was 45%)
            ("--g-sat", "1.8".into()),
            ("--g-rim", "0.55".into()),
        ] {
            let _ = s.set_property(k, &v);
        }
        let _ = root.dataset().set("material", "glass");
        let _ = root.dataset().set("glass", "regular");
        let _ = root.dataset().set("glassControls", "on");
        let _ = self.wheel_el.dataset().set("past", "hide");
    }

    /// Read once and kept until the window or the visible viewport changes: reading it makes the
    /// browser lay out the page first, which with 1,000 nodes cost more than everything else.
    fn viewport() -> Viewport {
        if let Some(v) = VP.with(|c| c.get()) {
            return v;
        }
        let v = match window().visual_viewport() {
            Some(vv) => Viewport { left: vv.offset_left(), top: vv.offset_top(), width: vv.width(), height: vv.height(), page_width: inner_w() },
            None => Viewport { left: 0.0, top: 0.0, width: inner_w(), height: inner_h(), page_width: inner_w() },
        };
        VP.with(|c| c.set(Some(v)));
        v
    }

    fn announce(&self, msg: &str) {
        self.live.set_text_content(Some(msg));
    }

    /// Trash node (slot 4 of a note's wheel): the note leaves the canvas but is kept, and a single
    /// undo button (an icon, no words: the no-text rule) brings it back. Ctrl+Z or Cmd+Z works too.
    fn trash_note(&mut self, id: &str) {
        if self.notes.open.as_deref() == Some(id) {
            if let Some((ed, _)) = self.editor.take() {
                ed.remove();
            }
        }
        let before = self.edit_before.take().unwrap_or_else(|| self.notes.snap());
        if !self.notes.trash(id, js_sys::Date::now()) {
            return;
        }
        self.step(before, "trash");
        self.relayout();
        self.off.remove(id);
        if let Some(b) = self.dots.remove(id) {
            b.remove();
        }
        self.draw_groups();
        self.persist();
        cancel(self.toast_timer);
        self.toast.set_inner_html(&format!(
            r#"<button type="button" class="undo" aria-label="Undo: bring the node back">{}</button>"#,
            icons::ico("undo-2", 20.0)
        ));
        toggle(&self.toast, "on", true);
        toggle(&self.toast, "icon-only", true);
        self.toast_timer = after(6000.0, || with_app(|a| a.hide_toast()));
        self.announce("Node moved to the trash. Undo is at the bottom, or press Control Z.");
    }

    /// Undo the last change to the notes (Undo slot, the undo button, Ctrl+Z or Cmd+Z).
    fn undo(&mut self) {
        self.close_note();
        if self.hist.undo(&mut self.notes) {
            self.settle();
            self.redraw_notes();
            self.save_history();
            self.announce("Undone");
        } else {
            self.announce("Nothing to undo");
        }
        self.hide_toast();
    }

    /// Redo (Redo slot, Ctrl+Shift+Z, Cmd+Shift+Z or Ctrl+Y).
    fn redo(&mut self) {
        self.close_note();
        if self.hist.redo(&mut self.notes) {
            self.settle();
            self.redraw_notes();
            self.save_history();
            self.announce("Redone");
        } else {
            self.announce("Nothing to redo");
        }
    }

    /// Brings the dots in line with the notes. Dots that stay keep their element, so with
    /// [`App::settle`] they glide to their new spot.
    /// Settings take effect (none for now: Stars and Days look were removed, Dec 16).
    fn apply_settings(&mut self) {}

    fn redraw_notes(&mut self) {
        self.apply_settings();
        // An open aspect overview stays open (undo, redo) while its aspect still exists.
        let keep = self.overview.clone().and_then(|k| self.notes.book.resolve(&k));
        if self.overview.is_some() && keep.is_none() {
            self.close_overview();
        }
        self.kick_gravity();
        self.queue_cull();
        let gone: Vec<String> = self.dots.keys().filter(|id| self.notes.get(id).is_none()).cloned().collect();
        for id in gone {
            if let Some(b) = self.dots.remove(&id) {
                b.remove();
            }
        }
        self.relayout();
        let ids: Vec<String> = self.notes.list.iter().map(|n| n.id.clone()).collect();
        for id in ids {
            self.dot(&id);
        }
        self.draw_groups();
        if self.prof_panel.is_some() {
            self.prof_naming = false;
            self.render_profile();
        }
        if let Some(k) = keep {
            self.overview = Some(k);
            self.ov_tool = None;
            self.render_overview();
            self.fit_overview();
        }
        self.persist();
    }

    fn hide_toast(&mut self) {
        cancel(self.toast_timer);
        toggle(&self.toast, "on", false);
        toggle(&self.toast, "icon-only", false);
    }

    fn show_toast(&mut self, msg: &str) {
        cancel(self.toast_timer);
        self.toast.set_inner_html(&format!("<span>{}</span>", esc(msg)));
        toggle(&self.toast, "on", true);
        self.toast_timer = after(2400.0, || with_app(|a| toggle(&a.toast, "on", false)));
    }

    /* ---------- view: pan and zoom ---------- */

    fn apply_view(&mut self, save: bool) {
        let v = self.view;
        set_style(&self.world, "transform", &format!("translate({}px,{}px) scale({})", v.x, v.y, v.k));
        if self.inv_k != v.k {
            // Only on zoom: it restyles every dot. With many nodes and no icons showing, wait until
            // zooming pauses (the dots are invisible tap targets; the sky paints them).
            cancel(self.inv_timer);
            if self.dots.len() <= 150 || v.k >= FEEL.label_zoom || self.inv_k == 0.0 {
                self.inv_k = v.k;
                set_style(&self.world, "--inv", &(1.0 / v.k).to_string()); // dots and their editor keep their size at any zoom
            } else {
                self.inv_timer = after(140.0, || {
                    with_app(|a| {
                        a.inv_k = a.view.k;
                        set_style(&a.world, "--inv", &(1.0 / a.view.k).to_string());
                    })
                });
            }
        }
        set_style(&self.surface, "background-position", &format!("{}px {}px", v.x, v.y));
        // The dot grid: 24 px apart, spaced out 5x each time it gets too dense to read as dots.
        let mut grid = 24.0 * v.k;
        while grid < 12.0 {
            grid *= 5.0;
        }
        set_style(&self.surface, "background-size", &format!("{0}px {0}px", grid));
        // Zoomed in far enough, notes show their icon and title. No fade: it just switches.
        toggle(&self.notes_layer, "near", v.k >= FEEL.label_zoom);
        // Days view, zoomed out: days fold into their months (day circles hidden), then months into years.
        toggle(&self.notes_layer, "fold-days", v.k * days::CELL < 22.0);
        self.draw_fibres();
        // A pan only slides the sky; shapes are worked out again only when the zoom changes
        // (gravity redraws them every few frames as nodes drift).
        if self.view.k != self.groups_k.get() || self.mode != ViewMode::Free {
            self.draw_groups();
        } else {
            self.queue_sky();
        }
        self.queue_cull();
        if save && self.mode == ViewMode::Free {
            cancel(self.view_timer);
            self.view_timer = after(500.0, || {
                with_app(|a| {
                    if let (Some(db), Ok(val)) = (&a.db, serde_wasm_bindgen::to_value(&a.view)) {
                        store::set_meta(db, "view", &val);
                    }
                })
            });
        }
    }

    /// Soon (next frame): take off-screen dots off the page and bring back ones that came into view.
    fn queue_cull(&mut self) {
        if self.cull_queued {
            return;
        }
        self.cull_queued = true;
        next_frame(|_| with_app(|a| a.cull()));
    }

    fn cull(&mut self) {
        self.cull_queued = false;
        let few = self.dots.len() <= 200;
        let melted = gravity::melt(self.view.k) >= 0.999 && self.mode == ViewMode::Free;
        let vp = Self::viewport();
        let m = 120.0;
        let (lo, hi) = (self.view.to_world(Pt::new(vp.left - m, vp.top - m)), self.view.to_world(Pt::new(vp.left + vp.width + m, vp.top + vp.height + m)));
        // An aspect in focus: its constellation's nodes stay at every zoom (Markus, Dec 15).
        let focus = self.overview.is_some() || self.walk.is_some();
        let keep = |a: &App, id: &str| a.notes.open.as_deref() == Some(id) || a.drag.as_ref().is_some_and(|d| d.id == id);
        let mut show = Vec::new();
        let mut hide = Vec::new();
        for id in self.dots.keys() {
            let p = self.at(id);
            let lit = focus && self.dots.get(id).is_some_and(|b| b.class_list().contains("in-aspect"));
            if lit && melted {
                set_style(&self.dots[id], "left", &format!("{}px", p.x));
                set_style(&self.dots[id], "top", &format!("{}px", p.y));
            }
            let vis = few || lit || keep(self, id) || (!melted && p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y);
            match (vis, self.off.contains(id)) {
                (true, true) => show.push(id.clone()),
                (false, false) => hide.push(id.clone()),
                _ => {}
            }
        }
        for id in hide {
            if let Some(b) = self.dots.get(&id) {
                set_style(b, "display", "none");
            }
            self.off.insert(id);
        }
        for id in show {
            let p = self.at(&id);
            if let Some(b) = self.dots.get(&id) {
                set_style(b, "left", &format!("{}px", p.x));
                set_style(b, "top", &format!("{}px", p.y));
                set_style(b, "display", "");
            }
            self.off.remove(&id);
        }
    }

    fn animate_view(&mut self, to: View) {
        self.anim_gen += 1;
        if self.reduce_motion {
            self.view = to;
            self.apply_view(true);
            return;
        }
        fn step(gen: u32, from: View, to: View, t0: f64) {
            next_frame(move |_| {
                with_app(move |a| {
                    if a.anim_gen != gen {
                        return; // another slide, a pan or a zoom took over
                    }
                    let t = ((now() - t0) / SLIDE_MS).min(1.0);
                    // Ease out: it slows into place instead of stopping dead (Markus, Dec 15).
                    let e = 1.0 - (1.0 - t).powi(3);
                    a.view = from.lerp(&to, e);
                    a.apply_view(true);
                    if t < 1.0 {
                        step(gen, from, to, t0);
                    }
                })
            });
        }
        step(self.anim_gen, self.view, to, now());
    }

    /// Lets go of a pan with speed: the canvas glides on and slows down, like a scroll view.
    fn fling(&mut self) {
        let xs: Vec<(f64, f64)> = self.trail.iter().map(|(t, p)| (*t, p.x)).collect();
        let ys: Vec<(f64, f64)> = self.trail.iter().map(|(t, p)| (*t, p.y)).collect();
        self.trail.clear();
        let (vx, vy) = (velocity(&xs), velocity(&ys));
        // A finger that stopped before lifting doesn't fling.
        if let Some(&(t, _)) = xs.last() {
            if now() - t > 60.0 {
                return;
            }
        }
        if vx.hypot(vy) < 0.15 {
            return;
        }
        self.anim_gen += 1;
        self.fling_on = true;
        fn step(gen: u32, vx: f64, vy: f64, last: f64) {
            next_frame(move |_| {
                with_app(move |a| {
                    if a.anim_gen != gen {
                        return;
                    }
                    let t = now();
                    let dt = (t - last).clamp(1.0, 34.0);
                    // UIScrollView's normal deceleration: speed x 0.998 per ms.
                    let f = 0.998f64.powf(dt);
                    a.view.x += vx * (1.0 - f) / (1.0 - 0.998) ;
                    a.view.y += vy * (1.0 - f) / (1.0 - 0.998);
                    a.apply_view(true);
                    let (vx, vy) = (vx * f, vy * f);
                    if vx.hypot(vy) > 0.02 {
                        step(gen, vx, vy, t);
                    } else {
                        a.fling_on = false;
                    }
                })
            });
        }
        step(self.anim_gen, vx, vy, now());
    }

    /// After a pinch past the zoom limits, slide back to the limit around the fingers' last point.
    fn spring_zoom_back(&mut self) {
        let (lo_k, hi_k) = (observer_core::view::MIN_ZOOM, observer_core::view::MAX_ZOOM);
        let k = self.view.k;
        if k > hi_k * 1.0001 || k < lo_k * 0.9999 {
            let to = self.view.zoom_at_min(self.pinch_mid, k.clamp(lo_k, hi_k) / k, lo_k);
            self.animate_view(to);
        }
    }

    fn go_home(&mut self) {
        let v = self.home_view();
        self.animate_view(v);
    }

    /// Home: in the day stream, today (the latest day) near the bottom of the screen, readable size.
    fn home_view(&self) -> View {
        let (vw, vh) = (inner_w(), inner_h());
        if self.mode != ViewMode::Days {
            return View { k: 1.0, x: vw / 2.0, y: vh / 2.0 };
        }
        // Horizontal timeline (Dec 17): today's day fills most of a phone's width, at the right.
        let k = (vw * 0.9 / days::DAY_TOTAL).min(vh * 0.8 / (days::DAY_HALF_H * 2.0)).clamp(0.5, 1.4);
        let right = self.days.shapes.last().map_or(0.0, |s| s.x + s.w);
        View { k, x: vw * 0.97 - right * k, y: vh * 0.46 }
    }

    /* ---------- the wheel ---------- */

    #[allow(clippy::too_many_arguments)]
    fn open_wheel(&mut self, p: Pt, slots: &Slots, name: &str, ctx: Ctx, pointer_type: &str, pointer_id: Option<i32>, resting: bool, keyboard: bool) {
        self.close_note();
        self.wheel.center = Self::viewport().wheel_center();
        let (def, warnings) = build_wheel(slots, name, None);
        for w in warnings {
            web_sys::console::warn_1(&w.into());
        }
        self.ctx = Some(ctx);
        self.return_focus = active_element();
        let touch = pointer_type == "touch" || pointer_type == "pen";
        self.wheel.open(p, def, resting, touch, keyboard, now());
        self.wheel_pointer = pointer_id;
        self.run_effects();
    }

    fn open_canvas_wheel(&mut self, p: Pt, pointer_type: &str, pointer_id: Option<i32>, resting: bool, keyboard: bool) {
        // New nodes land at the middle of the screen, under the crosshair (Markus, Dec 15): you pan to aim.
        // On a phone the open node's sheet covers the lower two thirds, so a new node lands in the
        // middle of the space above it: the camera never has to jump to show it (Dec 16).
        let vp = Self::viewport();
        let spot = if vp.width < 900.0 { Pt::new(vp.left + vp.width / 2.0, vp.top + vp.height * 0.2) } else { vp.wheel_center() };
        let world = self.view.to_world(spot);
        // Held inside a group's outline (Free view): that group's wheel.
        // Groups were removed (Markus, Dec 15), so there is no group wheel for now.
        let group: Option<String> = None;
        let slots = if group.is_some() { group_slots() } else { canvas_slots() };
        let name = if group.is_some() { "Group" } else { "" };
        let ctx = Ctx { world, note: None, group };
        self.open_wheel(p, &slots, name, ctx, pointer_type, pointer_id, resting, keyboard);
    }

    fn run_effects(&mut self) {
        loop {
            let fx = self.wheel.take_effects();
            if fx.is_empty() {
                return;
            }
            for e in fx {
                self.effect(e);
            }
        }
    }

    fn effect(&mut self, e: Effect) {
        match e {
            Effect::Opened => {
                self.wheel_el.set_hidden(false);
                toggle(&self.wheel_el, "touch", self.wheel.touch);
                let _ = doc().body().unwrap().class_list().add_1("wheel-open");
                self.hint.set_hidden(true); // shown until the first time the wheel opens
            }
            Effect::Pushed => {
                if let Some(prev) = self.levels.last() {
                    let _ = prev.class_list().add_1("past");
                }
                let el = self.build_level();
                self.wheel_el.append_child(&el).unwrap();
                self.levels.push(el);
            }
            Effect::Popped => {
                if let Some(gone) = self.levels.pop() {
                    // Going back is going forward in reverse.
                    let _ = gone.class_list().remove_1("enter");
                    let _ = gone.class_list().add_1("leaving");
                    after(FEEL.open_ms + 60.0, move || gone.remove());
                }
                if let Some(top) = self.levels.last() {
                    let _ = top.class_list().remove_1("past");
                }
            }
            Effect::Closed { silent } => {
                for el in self.levels.drain(..) {
                    el.remove();
                }
                self.wheel_el.set_hidden(true);
                let _ = self.wheel_el.class_list().remove_2("picked", "names");
                if is_inside(&self.wheel_el) {
                    if let Some(f) = self.return_focus.take() {
                        focus_quietly(&f);
                    }
                }
                self.wheel_pointer = None;
                if !silent {
                    self.announce("Wheel closed");
                    let _ = doc().body().unwrap().class_list().remove_1("wheel-open");
                    self.closed_ctx = self.ctx.take();
                }
            }
            Effect::Render => self.render(),
            Effect::Announce => {
                let msg = self.wheel.announcement();
                self.announce(&msg);
            }
            Effect::ThumbDot(v) => {
                let Some(dot) = self.levels.last().and_then(|l| l.query_selector(".thumb").ok().flatten()) else { return };
                let dot: HtmlElement = dot.unchecked_into();
                match v {
                    None => dot.set_hidden(true),
                    Some(v) => {
                        dot.set_hidden(false);
                        set_style(&dot, "transform", &format!("translate(calc(-50% + {}px), calc(-50% + {}px))", v.x, v.y));
                    }
                }
            }
            Effect::Picked => {
                let _ = self.wheel_el.class_list().add_1("picked");
            }
            Effect::Run { action, delay_ms } => {
                if delay_ms <= 0.0 {
                    let ctx = self.ctx.clone().or_else(|| self.closed_ctx.clone());
                    // Every wheel action closes the wheel once it runs (Markus, Dec 15). With Reduce Motion
                    // there is no confirm delay, so close it here too.
                    if self.wheel.is_open() {
                        self.wheel.close(false);
                        self.run_effects();
                    }
                    self.run(action, ctx);
                } else {
                    after(delay_ms, move || {
                        with_app(move |a| {
                            let ctx = a.ctx.clone();
                            a.wheel.close(false);
                            a.run_effects();
                            a.run(action, ctx);
                        })
                    });
                }
            }
            Effect::Rested => {
                if self.wheel.keyboard || is_inside(&self.wheel_el) {
                    self.focus_slice(1, false);
                }
            }
            Effect::FocusStep(step) => self.focus_slice(step, true),
            Effect::Warn(w) => web_sys::console::warn_1(&w.into()),
        }
    }

    fn run(&mut self, action: Action, ctx: Option<Ctx>) {
        let Some(ctx) = ctx else { return };
        match action {
            Action::NewNote => self.new_note(ctx.world, ctx.group),
            Action::NewGroup => {
                let before = self.notes.snap();
                let at = self.free_spot(ctx.world);
                self.notes.new_group(Self::uid(), at, ctx.group);
                self.step(before, "new-group");
                self.draw_groups();
                self.persist();
                self.announce("New group. Drag notes into it.");
            }
            Action::TrashGroup => {
                let Some(g) = ctx.group else { return };
                let before = self.notes.snap();
                if self.notes.remove_group(&g) {
                    self.step(before, "trash-group");
                    self.draw_groups();
                    self.persist();
                    self.announce("Group removed. Its notes stay.");
                }
            }
            Action::History => self.open_history(),
            Action::Find => self.open_find(),
            Action::Profile => self.open_profile(),
            Action::SetView(m) => self.set_mode(m),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::Copy(part) => {
                let Some(id) = ctx.note else { return };
                let names = self.aspect_names(&id);
                let Some(text) = self.notes.get(&id).and_then(|n| copy::text(n, part, &names)) else { return };
                if let Some(f) = js_sys::Reflect::get(&window(), &"observerCopy".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
                    let _ = f.call1(&JsValue::NULL, &JsValue::from_str(&text));
                }
                self.announce("Copied");
            }
            Action::TrashNote => {
                if let Some(id) = ctx.note {
                    self.trash_note(&id);
                }
            }
            Action::Pin => {
                let Some(id) = ctx.note else { return };
                let before = self.notes.snap();
                let Some(pinned) = self.notes.toggle_pin(&id) else { return };
                self.step(before, if pinned { "pin" } else { "unpin" });
                self.dot(&id);
                self.persist();
                self.announce(if pinned { "Pinned" } else { "Unpinned" });
                self.kick_gravity();
            }
            Action::MoveNote => {
                let Some(id) = ctx.note else { return };
                self.close_note();
                self.moving = Some(id.clone());
                toggle(&self.notes_layer, "moving", true);
                if let Some(b) = self.dots.get(&id) {
                    toggle(b, "to-move", true);
                }
                self.announce("Drag to move the node. Esc cancels.");
            }
            Action::Samples => self.add_samples(),
            Action::Jots => self.add_jots(),
            Action::SetIcon(icon) => {
                let Some(id) = ctx.note else { return };
                let before = self.notes.snap();
                self.notes.set_icon(&id, icon, js_sys::Date::now());
                self.step(before, "icon");
                self.dot(&id);
                self.persist();
            }
        }
    }

    /// Draw the top wheel: glass panes, slices, icons, the thumb dot and the name tag.
    fn build_level(&self) -> HtmlElement {
        let w = &self.wheel;
        let f = w.top().expect("a wheel to draw");
        let (big_r, r, c) = (w.size(), w.hole(), w.outer());
        let bx = (c + 90.0) * 2.0;
        let half = bx / 2.0;
        let inset = FEEL.gap / 2.0;
        // The slice you point at grows a little and lifts outward in its own direction (style.css).
        let lift = |i: usize, extra: f64| {
            let k = 2.0 + extra * 4.0 / 100.0;
            format!("--dx:{:.1}px;--dy:{:.1}px", ANG[i].to_radians().cos() * k, ANG[i].to_radians().sin() * k)
        };
        let el = create("div");
        el.set_class_name(if self.reduce_motion { "lvl" } else { "lvl enter" });
        set_style(&el, "width", &format!("{bx}px"));
        set_style(&el, "height", &format!("{bx}px"));

        // Glass: each slice gets a pane behind it that blurs what is underneath, cut to its shape.
        let mut panes = String::new();
        let mut svg = format!(r#"<svg viewBox="{} {} {bx} {bx}" width="{bx}" height="{bx}" aria-hidden="true">"#, -half, -half);
        let mut html = String::new();
        for (i, cell) in f.def.cells.iter().enumerate() {
            let shape = wedge_d(i, big_r, r, inset, 0.0, 0.0);
            let pane = |cls: &str| {
                format!(r#"<div class="{cls}" data-i="{i}" style="{};clip-path:path('{}')"></div>"#, lift(i, 0.0), wedge_d(i, big_r, r, inset, half, half))
            };
            match cell {
                // No button: an empty slot can't be focused or picked.
                Cell::Empty => svg += &format!(r#"<path class="w empty" data-i="{i}" style="{}" d="{shape}"/>"#, lift(i, 0.0)),
                Cell::Back => {
                    panes += &pane("gl back");
                    svg += &format!(r#"<path class="w back" data-i="{i}" style="{}" d="{shape}"/>"#, lift(i, 0.0));
                }
                Cell::Action { icon, .. } | Cell::Group { icon, .. } => {
                    let grp = if matches!(cell, Cell::Group { .. }) { " grp" } else { "" };
                    panes += &pane("gl");
                    svg += &format!(r#"<path class="w{grp}" data-i="{i}" style="{}" d="{shape}"/>"#, lift(i, 0.0));
                    let d_icon = r + (big_r - r) * FEEL.icon_pos / 100.0;
                    let p = pt(Pt::new(half, half), ANG[i], d_icon);
                    let size = FEEL.icon_size + if w.touch { 4.0 } else { 0.0 };
                    html += &format!(
                        r#"<button type="button" role="menuitem" class="ic" data-i="{i}" style="{};left:{}px;top:{}px">{}</button>"#,
                        lift(i, d_icon),
                        p.x.round(),
                        p.y.round(),
                        icons::ico(icon, size)
                    );
                    let dq = r + (big_r - r) * 0.84;
                    let q = pt(Pt::new(half, half), ANG[i], dq);
                    let wide = (2.0 * dq * 30f64.to_radians().tan() - 10.0).max(60.0);
                    html += &format!(r#"<span class="nm" data-n="{i}" style="left:{}px;top:{}px;width:{:.0}px"></span>"#, q.x, q.y, wide);
                }
            }
        }
        if let Some(b) = f.back() {
            let p = pt(Pt::new(half, half), ANG[b], (big_r + r) / 2.0 + 2.0);
            html += &format!(
                r#"<button type="button" role="menuitem" class="ic back" data-back="1" aria-label="Back" style="left:{}px;top:{}px">{}</button>"#,
                p.x,
                p.y,
                icons::ico("Back", 18.0)
            );
        }
        // The middle is glass too, so the wheel reads as one object.
        let hub = (r - inset - 1.0).max(4.0);
        panes += &format!(r#"<div class="gl hub" style="clip-path:circle({hub}px at 50% 50%)"></div>"#);
        svg += &format!(r#"<circle class="hub" r="{hub}"/></svg>"#);
        html += r#"<span class="thumb" hidden aria-hidden="true"></span><span class="tag" aria-hidden="true"></span>"#;
        el.set_inner_html(&(panes + &svg + &html));
        el
    }

    fn render(&self) {
        let w = &self.wheel;
        let (Some(f), Some(el)) = (w.top(), self.levels.last()) else { return };
        let bx = el.offset_width() as f64;
        set_style(el, "left", &format!("{}px", (w.center.x - bx / 2.0).round()));
        set_style(el, "top", &format!("{}px", (w.center.y - bx / 2.0).round()));
        let layer = &self.wheel_el;
        toggle(layer, "names", false);
        toggle(layer, "no-names", true); // no text in the slices (Markus, Dec 15); the tag above stays
        toggle(layer, "resting", w.phase == Phase::Resting);
        let all = |sel: &str| -> Vec<Element> {
            let Ok(list) = el.query_selector_all(sel) else { return Vec::new() };
            (0..list.length()).filter_map(|k| list.item(k).and_then(|n| n.dyn_into::<Element>().ok())).collect()
        };
        let idx = |n: &Element, attr: &str| n.get_attribute(attr).and_then(|v| v.parse::<usize>().ok());
        for b in all("button.ic[data-i]") {
            if let Some(i) = idx(&b, "data-i") {
                let c = &f.def.cells[i];
                let label = if c.label().is_empty() { "Slice" } else { c.label() };
                let more = if matches!(c, Cell::Group { .. }) { ", opens a wheel" } else { "" };
                let _ = b.set_attribute("aria-label", &format!("{label}{more}, {}", DIR_NAMES[i]));
            }
        }
        for n in all("[data-i]") {
            toggle(&n, "lit", w.lit.is_some() && idx(&n, "data-i") == w.lit);
        }
        for n in all("[data-n]") {
            if let Some(i) = idx(&n, "data-n") {
                n.set_text_content(Some(f.def.cells[i].label()));
                toggle(&n, "lit", Some(i) == w.lit);
            }
        }
        // The name tag sits just outside the slice you point at (Markus picked 3, Dec 15); hidden when nothing is pointed.
        if let Some(tag) = el.query_selector(".tag").ok().flatten() {
            let tag: HtmlElement = tag.unchecked_into();
            let (text, dim) = w.tag();
            match w.lit {
                Some(i) if !dim => {
                    let half = el.offset_width() as f64 / 2.0;
                    let p = pt(Pt::new(half, half), ANG[i], w.outer() * 30f64.to_radians().cos() + 10.0);
                    tag.set_text_content(Some(&text));
                    set_style(&tag, "left", &format!("{:.1}px", p.x));
                    set_style(&tag, "top", &format!("{:.1}px", p.y));
                    let _ = tag.dataset().set("side", ["up", "right", "right", "down", "left", "left"][i]);
                    tag.set_hidden(false);
                }
                _ => tag.set_hidden(true),
            }
        }
        let crumb: Vec<String> = w.stack.iter().skip(1).map(|l| l.def.name.clone()).collect();
        if let Some(c) = layer.query_selector(".crumb").ok().flatten() {
            c.set_text_content(Some(&crumb.join(" › ")));
        }
        if let Some(h) = layer.query_selector(".whint").ok().flatten() {
            h.set_text_content(Some(match (w.phase == Phase::Resting, w.touch) {
                (true, true) => "Flick again anywhere, or tap a slice. Tap outside to close.",
                (true, false) => "Click a slice, or press and slide. Click outside or press Esc to close.",
                _ => "Flick toward a slice and lift. Back to the middle cancels.",
            }));
        }
    }

    /// Keyboard and screen readers: move focus around the slices in clock order.
    fn focus_slice(&self, step: i32, from_active: bool) {
        let Some(el) = self.levels.last() else { return };
        let Ok(list) = el.query_selector_all("button.ic") else { return };
        let back = self.wheel.top().and_then(|f| f.back()).unwrap_or(0);
        let mut order: Vec<(usize, HtmlElement)> = (0..list.length())
            .filter_map(|k| list.item(k).and_then(|n| n.dyn_into::<HtmlElement>().ok()))
            .map(|b| (b.get_attribute("data-i").and_then(|v| v.parse().ok()).unwrap_or(back), b))
            .collect();
        if order.is_empty() {
            return;
        }
        order.sort_by_key(|(i, _)| *i);
        let active = if from_active { active_element() } else { None };
        let at = active.and_then(|a| order.iter().position(|(_, b)| *b == a)).map(|p| p as i32).unwrap_or(-1);
        let n = order.len() as i32;
        let next = ((at + step) % n + n) % n;
        focus_quietly(&order[next as usize].1);
    }

    /* ---------- pointer input on the canvas ---------- */

    fn show_ring(&mut self, p: Pt, ms: f64) {
        let ring = create("div");
        ring.set_class_name("holdring");
        set_style(&ring, "left", &format!("{}px", p.x));
        set_style(&ring, "top", &format!("{}px", p.y));
        set_style(&ring, "animation-duration", &format!("{ms}ms"));
        let _ = doc().body().unwrap().append_child(&ring);
        self.ring = Some(ring);
    }
    fn hide_ring(&mut self) {
        if let Some(r) = self.ring.take() {
            r.remove();
        }
    }

    fn surface_down(&mut self, e: &PointerEvent) {
        // Middle mouse button: pan from anywhere, even on top of a node (Markus, Dec 15).
        if e.button() == 1 && !self.wheel.is_open() && closest(e, "[data-nohold]").is_none() {
            e.prevent_default();
            self.anim_gen += 1;
            self.fling_on = false;
            self.trail.clear();
            self.cancel_dot_press();
            let _ = self.surface.set_pointer_capture(e.pointer_id());
            self.press = Some(Press { phase: PressPhase::Pan, start: client(e), timer: 0, ring_timer: 0, view0: self.view });
            toggle(&self.surface, "panning", true);
            return;
        }
        // Move node picked: this press picks the node up; it follows until you let go.
        if let Some(id) = self.moving.clone() {
            if !self.wheel.is_open() && e.button() == 0 && closest(e, "[data-nohold]").is_none() {
                e.prevent_default();
                self.cancel_dot_press();
                let _ = self.surface.set_pointer_capture(e.pointer_id());
                self.start_drag(&id, client(e));
                return;
            }
        }
        if self.wheel.is_open() || closest(e, "input,textarea,button,audio,a,select,[data-nohold]").is_some() {
            return;
        }
        let p = client(e);
        self.anim_gen += 1; // a finger down stops a fling or slide, like a scroll view
        self.trail.clear();
        // Catching a gliding canvas only stops it (like iOS): no hold, no tap. Moving from there pans.
        let caught = std::mem::take(&mut self.fling_on) && self.touches.is_empty();
        if caught {
            if e.pointer_type() == "touch" {
                self.touches.insert(e.pointer_id(), p); // still counts, so a second finger pinches
            }
            e.prevent_default();
            let _ = self.surface.set_pointer_capture(e.pointer_id());
            self.press = Some(Press { phase: PressPhase::Pan, start: p, timer: 0, ring_timer: 0, view0: self.view });
            return;
        }
        // Two fingers on the canvas: pinch to zoom, never the wheel.
        if e.pointer_type() == "touch" {
            self.touches.insert(e.pointer_id(), p);
            if self.touches.len() >= 2 {
                e.prevent_default();
                if let Some(pr) = self.press.take() {
                    cancel(pr.timer);
                    cancel(pr.ring_timer);
                }
                self.hide_ring();
                toggle(&self.surface, "panning", false);
                self.anim_gen += 1;
                // The two fingers of the pinch: this one and the one already down (never a stale one).
                let me = e.pointer_id();
                let other = self.touches.keys().copied().filter(|&k| k != me).max().unwrap_or(me);
                self.touches.retain(|k, _| *k == me || *k == other);
                self.pinch_ids = (me, other);
                self.pinched = true;
                let pts: Vec<Pt> = [me, other].iter().filter_map(|k| self.touches.get(k)).copied().collect();
                if pts.len() < 2 {
                    return;
                }
                self.pinch = Some(((pts[0] - pts[1]).len().max(1.0), (pts[0] + pts[1]) * 0.5, self.view));
                return;
            }
        }
        if let (Some(a), Some(body)) = (active_element(), doc().body()) {
            if a != body {
                let _ = a.blur();
            }
        }
        e.prevent_default();
        let _ = self.surface.set_pointer_capture(e.pointer_id());
        let (ptype, pid) = (e.pointer_type(), e.pointer_id());
        // Right click never opens the wheel: it closes an open one, and will get its own job later (Markus, Dec 15).
        if e.button() != 0 {
            return;
        }
        let hold = FEEL.hold_ms;
        let quiet = (hold / 3.0).min(120.0);
        let ring_timer = after(quiet, move || with_app(move |a| a.show_ring(p, hold - quiet)));
        let timer = after(hold, move || {
            with_app(move |a| {
                a.hide_ring();
                if let Some(pr) = a.press.as_mut() {
                    pr.phase = PressPhase::Wheel;
                }
                a.open_canvas_wheel(p, &ptype, Some(pid), false, false);
            })
        });
        self.press = Some(Press { phase: PressPhase::Pending, start: p, timer, ring_timer, view0: self.view });
    }

    fn pointer_move(&mut self, e: &PointerEvent) {
        let p = client(e);
        // The wheel.
        if self.wheel.phase == Phase::Gesture && self.wheel_pointer.is_none_or(|id| id == e.pointer_id()) {
            self.wheel.pointer_move(p, now());
            self.run_effects();
        }
        // Pinch to zoom: the canvas point under the fingers' midpoint stays under it.
        if self.touches.contains_key(&e.pointer_id()) {
            self.touches.insert(e.pointer_id(), p);
            if let Some((d0, mid0, v0)) = self.pinch {
                let pts: Vec<Pt> = [self.pinch_ids.0, self.pinch_ids.1].iter().filter_map(|k| self.touches.get(k)).copied().collect();
                if pts.len() == 2 {
                    let (d, mid) = ((pts[0] - pts[1]).len(), (pts[0] + pts[1]) * 0.5);
                    // Past the zoom limits it gives a little, then springs back on release (like Photos).
                    let (lo_k, hi_k) = (observer_core::view::MIN_ZOOM, observer_core::view::MAX_ZOOM);
                    let raw = v0.k * d / d0;
                    let k = if raw > hi_k { hi_k * (raw / hi_k).powf(0.12) } else if raw < lo_k { lo_k * (raw / lo_k).powf(0.12) } else { raw };
                    self.pinch_mid = mid;
                    let w = v0.to_world(mid0);
                    self.view = View { k, x: mid.x - w.x * k, y: mid.y - w.y * k };
                    self.apply_view(true);
                }
                return;
            }
        }
        // A press on a dot that moves is not a hold: it drags the note.
        if let Some(dp) = self.dot_press.as_mut() {
            dp.last = p;
            if (p - dp.start).len() > DRAG_START {
                let id = dp.id.clone();
                let start = dp.start;
                self.cancel_dot_press();
                // Panning wins (Markus, Dec 15: hard to move around when nodes fill the screen): a drag
                // that starts on a node pans the canvas. Only the open node can be dragged to a new spot.
                // Since Dec 16 a node moves only through Move node on its wheel; a drag always pans.
                if let Some(b) = self.dots.get(&id) {
                    let _ = b.dataset().set("held", "1");
                }
                self.press = Some(Press { phase: PressPhase::Pan, start, timer: 0, ring_timer: 0, view0: self.view });
                self.anim_gen += 1;
                toggle(&self.surface, "panning", true);
            }
        }
        if self.drag.is_some() {
            self.drag_to(p);
            return;
        }
        // A press on the canvas that moves pans.
        let Some(pr) = self.press.as_mut() else { return };
        if pr.phase == PressPhase::Pending && (p - pr.start).len() > FEEL.hold_move {
            cancel(pr.timer);
            cancel(pr.ring_timer);
            pr.phase = PressPhase::Pan;
            pr.view0 = self.view;
            self.anim_gen += 1; // stop any slide in progress
            toggle(&self.surface, "panning", true);
            self.hide_ring();
        }
        if let Some(pr) = self.press.as_ref() {
            if pr.phase == PressPhase::Pan {
                self.view.x = pr.view0.x + p.x - pr.start.x;
                self.view.y = pr.view0.y + p.y - pr.start.y;
                let t = now();
                self.trail.push((t, p));
                self.trail.retain(|(t0, _)| t - t0 < 120.0);
                self.apply_view(true);
            }
        }
    }

    fn pointer_up(&mut self, e: &PointerEvent, cancelled: bool) {
        if cancelled {
            self.wheel.cancel();
            self.run_effects();
        } else if self.wheel.phase == Phase::Gesture && self.wheel_pointer.is_none_or(|id| id == e.pointer_id()) {
            self.wheel.pointer_move(client(e), now()); // a fast flick can lift before the last move arrives
            self.wheel.release(now());
            self.run_effects();
        }
        self.touches.remove(&e.pointer_id());
        let mut resume: Option<Pt> = None;
        let pinch_finger = e.pointer_id() == self.pinch_ids.0 || e.pointer_id() == self.pinch_ids.1;
        if (self.touches.len() < 2 || pinch_finger) && self.pinch.take().is_some() {
            let other = if e.pointer_id() == self.pinch_ids.0 { self.pinch_ids.1 } else { self.pinch_ids.0 };
            self.touches.retain(|k, _| *k == other);
            self.spring_zoom_back();
            // One finger still down after a pinch keeps panning from where it is (set up below).
            resume = self.touches.values().next().copied();
        }
        self.cancel_dot_press();
        if self.drag.is_some() {
            self.end_drag(client(e));
        }
        if let Some(pr) = self.press.take() {
            cancel(pr.timer);
            cancel(pr.ring_timer);
            if pr.phase == PressPhase::Pan {
                self.no_tap_until = js_sys::Date::now() + 250.0;
            }
            if pr.phase == PressPhase::Pan && !cancelled && self.touches.is_empty() {
                self.fling();
            }
            // A tap inside a group's outline zooms in to fit the group.
            if pr.phase == PressPhase::Pending && !cancelled && !self.wheel.is_open() {
                self.tap_canvas(pr.start);
            }
        }
        self.hide_ring();
        if self.pinched && self.touches.is_empty() {
            self.pinched = false;
            self.no_tap_until = js_sys::Date::now() + 400.0;
        }
        toggle(&self.surface, "panning", false);
        if let Some(q) = resume {
            self.press = Some(Press { phase: PressPhase::Pan, start: q, timer: 0, ring_timer: 0, view0: self.view });
            self.trail.clear();
            toggle(&self.surface, "panning", true);
        }
    }

    fn wheel_layer_down(&mut self, e: &PointerEvent) {
        if self.wheel.phase != Phase::Resting {
            return;
        }
        e.prevent_default();
        self.wheel.center = Self::viewport().wheel_center();
        if self.wheel.press_resting(client(e), e.pointer_type() != "mouse") {
            self.wheel_pointer = Some(e.pointer_id());
            let _ = self.wheel_el.set_pointer_capture(e.pointer_id());
            self.run_effects();
        }
    }

    fn zoom(&mut self, e: &WheelEvent) {
        if self.wheel.is_open() {
            return;
        }
        e.prevent_default();
        let unit = if e.delta_mode() == 1 { 32.0 } else { 1.0 };
        let (dx, dy) = (e.delta_x() * unit, e.delta_y() * unit);
        // A mouse wheel moves in big notches; a trackpad in small, smooth steps. Notches take
        // smaller steps and glide there, so scrolling and zooming never jump (Markus, Dec 16).
        let notch = dy.abs() >= 40.0 || dx.abs() >= 40.0;
        let base = match self.wheel_to {
            Some((g, to)) if notch && g == self.anim_gen => to,
            _ => self.view,
        };
        // The day stream scrolls (back through your days); pinch or Ctrl zooms. The sky zooms.
        let to = if self.mode == ViewMode::Days && !e.ctrl_key() {
            let s = if notch { 0.45 } else { 1.0 };
            // The timeline runs sideways: an up/down wheel moves along it (down = later days).
            View { x: base.x - (dx + dy) * s, y: base.y, k: base.k }
        } else {
            let rate = match (e.ctrl_key(), notch) {
                (true, false) => 0.01, // trackpad pinch
                (true, true) => 0.003,
                (false, true) => 0.001,
                (false, false) => 0.0015,
            };
            base.zoom_at_min(client(e), (-dy * rate).exp(), observer_core::view::MIN_ZOOM)
        };
        self.anim_gen += 1;
        if !notch || self.reduce_motion {
            self.wheel_to = None;
            self.view = to;
            self.apply_view(true);
            return;
        }
        let glide = self.wheel_to.is_some_and(|(g, _)| g + 1 == self.anim_gen);
        self.wheel_to = Some((self.anim_gen, to));
        if glide {
            return; // the running glide picks up the new target
        }
        fn step() {
            next_frame(move |_| {
                with_app(move |a| {
                    let Some((g, to)) = a.wheel_to else { return };
                    if a.anim_gen != g {
                        return;
                    }
                    let v = a.view;
                    // Glide a third of the way each frame: quick, then settles.
                    let k = (v.k.ln() + (to.k.ln() - v.k.ln()) * 0.3).exp();
                    let mut n = View { x: v.x + (to.x - v.x) * 0.3, y: v.y + (to.y - v.y) * 0.3, k };
                    // Zooming keeps the pointer's spot still: same ratio for x, y as for k.
                    if (to.k - v.k).abs() > 1e-9 {
                        let t = (k - v.k) / (to.k - v.k);
                        n.x = v.x + (to.x - v.x) * t;
                        n.y = v.y + (to.y - v.y) * t;
                    }
                    let done = (to.x - n.x).abs() < 0.5 && (to.y - n.y).abs() < 0.5 && (to.k / n.k - 1.0).abs() < 1e-3;
                    a.view = if done { to } else { n };
                    a.apply_view(true);
                    if done {
                        a.wheel_to = None;
                    } else {
                        step();
                    }
                })
            });
        }
        step();
    }

    fn key(&mut self, e: &KeyboardEvent) {
        match self.wheel.key(&e.key(), e.shift_key(), is_inside(&self.wheel_el), now()) {
            KeyOut::Handled { prevent } => {
                if prevent {
                    e.prevent_default();
                }
                self.run_effects();
                return;
            }
            KeyOut::Ignored => {}
        }
        let typing = closest(e, "input,textarea,[contenteditable]");
        let k = e.key();
        if k == "Escape" {
            if let Some(t) = typing {
                let _ = t.unchecked_into::<HtmlElement>().blur();
            }
            return;
        }
        if typing.is_some() {
            return;
        }
        if (e.ctrl_key() || e.meta_key()) && (k.eq_ignore_ascii_case("z") || k.eq_ignore_ascii_case("y")) {
            e.prevent_default();
            if k.eq_ignore_ascii_case("y") || e.shift_key() {
                self.redo();
            } else {
                self.undo();
            }
            return;
        }
        if k == " " || k == "Enter" {
            e.prevent_default();
            self.open_canvas_wheel(Pt::new(inner_w() / 2.0, inner_h() / 2.0), "mouse", None, true, true);
        } else if k == "Home" || k.eq_ignore_ascii_case("h") {
            e.prevent_default();
            self.go_home();
        }
    }

    /* ---------- notes as dots ---------- */

    fn uid() -> String {
        let t: String = js_sys::Number::from(js_sys::Date::now()).to_string_with_radix(36).map(String::from).unwrap_or_default();
        let r: String = js_sys::Number::from(js_sys::Math::random()).to_string_with_radix(36).map(String::from).unwrap_or_default();
        t + r.get(2..7).unwrap_or("00000")
    }

    fn dot(&mut self, id: &str) -> Option<HtmlElement> {
        let n = self.notes.get(id)?.clone();
        let b = match self.dots.get(id) {
            Some(b) => b.clone(),
            None => {
                let b = create("button");
                let _ = b.set_attribute("type", "button");
                b.set_class_name("note-dot");
                let _ = b.dataset().set("id", id);
                let id1 = id.to_string();
                on(&b, "click", false, None, move |_| {
                    let id = id1.clone();
                    with_app(move |a| a.dot_click(&id))
                });
                let id2 = id.to_string();
                on(&b, "pointerdown", false, None, move |e| {
                    let (id, e) = (id2.clone(), e.unchecked_into::<PointerEvent>());
                    with_app(move |a| a.dot_down(&e, &id))
                });
                let _ = self.notes_layer.append_child(&b);
                self.dots.insert(id.to_string(), b.clone());
                b
            }
        };
        let at = self.at(&n.id);
        set_style(&b, "left", &format!("{}px", at.x));
        set_style(&b, "top", &format!("{}px", at.y));
        let opts = js_sys::Object::new();
        for (k, v) in [("month", "short"), ("day", "numeric"), ("hour", "numeric"), ("minute", "2-digit")] {
            let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into());
        }
        let lang = window().navigator().language().unwrap_or_else(|| "en".into());
        let when: String = js_sys::Date::new(&JsValue::from_f64(n.created)).to_locale_string(&lang, &opts).into();
        let title = n.title().to_string();
        let label = if title.is_empty() { format!("Node from {when}") } else { format!("{title}, node from {when}") };
        let _ = b.set_attribute("aria-label", &label);
        // The icon, shown when zoomed in (style.css). Inside the button, so pressing them is pressing the note.
        // Observer picks an icon from the words (on this device) until you pick one; its picks look quieter (style.css).
        let shown = n.shown_icon().filter(|(i, _)| lucide::path(i).is_some());
        let icon = shown.map(|(i, _)| i);
        toggle(&b, "has-icon", icon.is_some());
        toggle(&b, "auto-icon", shown.is_some_and(|(_, auto)| auto));
        if icon.is_none() {
            b.set_inner_html("");
        } else {
            let ico = icon.map(|i| icons::ico(i, 16.0)).unwrap_or_default();
            // No text on the canvas unless a note is open (Markus): the title lives in the aria-label only.
            b.set_inner_html(&format!(r#"<span class="lbl" aria-hidden="true"><i>{ico}</i></span>"#));
        }
        toggle(&b, "open", self.notes.open.as_deref() == Some(id));
        toggle(&b, "pinned", n.pinned);
        Some(b)
    }

    /// Slot 1: a new note where the hold started.
    fn new_note(&mut self, at: Pt, group: Option<String>) {
        self.close_note();
        self.edit_before = Some(self.notes.snap());
        self.edit_kind = "new-note";
        let id = Self::uid();
        // In Days the note goes to today by itself; its Free spot is beside the newest note.
        let at = if self.mode == ViewMode::Days {
            self.notes.list.iter().max_by(|a, b| a.created.total_cmp(&b.created)).map(|n| Pt::new(n.x + 40.0, n.y)).unwrap_or(Pt::ZERO)
        } else {
            at
        };
        // Never on top of another note: it settles just beside it.
        let at = self.free_spot(at);
        self.notes.create(id.clone(), at.x, at.y, js_sys::Date::now());
        if let Some(n) = self.notes.get_mut(&id) {
            n.group = group;
        }
        self.relayout();
        self.dot(&id);
        self.open_editor(&id);
        self.ask_place(&id);
    }

    /// Where a new node was made (Dec 17), if the phone allows it. Asked once per node, kept on
    /// this device, never changed afterwards.
    fn ask_place(&mut self, id: &str) {
        let win: JsValue = window().into();
        let Some(f) = js_sys::Reflect::get(&win, &"observerPlace".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
        let Ok(p) = f.call0(&JsValue::NULL) else { return };
        let Some(then) = js_sys::Reflect::get(&p, &"then".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
        let id1 = id.to_string();
        let done = Closure::once_into_js(move |v: JsValue| {
            if !js_sys::Array::is_array(&v) {
                return;
            }
            let a = js_sys::Array::from(&v);
            let (Some(lat), Some(lon)) = (a.get(0).as_f64(), a.get(1).as_f64()) else { return };
            let acc = a.get(2).as_f64().unwrap_or(0.0);
            with_app(move |app| {
                if app.notes.set_place(&id1, observer_core::notes::Place { lat, lon, acc }) {
                    app.persist();
                    if app.notes.open.as_deref() == Some(id1.as_str()) {
                        app.show_place(&id1);
                    }
                }
            });
        });
        let _ = then.call1(&p, &done);
    }

    /// The open node's place line: a pin and rough coordinates; tapping it opens Maps (only then
    /// does the place leave the phone).
    fn show_place(&self, id: &str) {
        let Some((ed, _)) = self.editor.as_ref() else { return };
        let Some(pl) = self.notes.get(id).and_then(|n| n.place.clone()) else { return };
        let Some(tm) = ed.query_selector(".ne-time").ok().flatten() else { return };
        if let Some(old) = ed.query_selector(".ne-place").ok().flatten() {
            old.remove();
        }
        let a = create("a");
        a.set_class_name("ne-place");
        let _ = a.set_attribute("href", &format!("https://maps.apple.com/?ll={:.5},{:.5}&q=Here", pl.lat, pl.lon));
        let _ = a.set_attribute("target", "_blank");
        let _ = a.set_attribute("rel", "noopener");
        let _ = a.set_attribute("aria-label", "Where this node was made, open in Maps");
        a.set_inner_html(&format!("{}<span>{:.3}°, {:.3}°</span>", icons::ico("map-pin", 14.0), pl.lat, pl.lon));
        let _ = tm.after_with_node_1(&a);
    }

    /* ---------- find ---------- */

    /// Find (canvas wheel, down; Dec 17): type, and every node with those words shows, newest first.
    fn open_find(&mut self) {
        self.close_note();
        self.close_history();
        if self.find_panel.is_some() {
            return self.focus_find();
        }
        let panel = create("div");
        panel.set_id("find");
        let _ = panel.set_attribute("role", "dialog");
        let _ = panel.set_attribute("aria-label", "Find");
        let _ = panel.dataset().set("nohold", "1");
        panel.set_inner_html(&format!(
            r#"<div class="fh"><i aria-hidden="true">{}</i><input type="search" enterkeyhint="search" placeholder="Find" aria-label="Find nodes" autocomplete="off" autocorrect="off" spellcheck="false"><button type="button" class="hx" aria-label="Close">{}</button></div><div class="fl" role="list"></div>"#,
            icons::ico("search", 18.0),
            icons::ico("x", 18.0)
        ));
        on(&panel, "click", false, None, |e| {
            if closest(&e, ".hx").is_some() {
                with_app(|a| a.close_find());
                return;
            }
            let Some(b) = closest(&e, "[data-id]") else { return };
            let id = b.get_attribute("data-id").unwrap_or_default();
            with_app(move |a| a.find_open(&id));
        });
        on(&panel, "input", false, None, |_| with_app(|a| a.render_find()));
        on(&panel, "keydown", false, None, |e| {
            let k: &KeyboardEvent = e.unchecked_ref();
            if k.key() == "Escape" {
                with_app(|a| a.close_find());
            } else if k.key() == "Enter" {
                // Enter opens the first result.
                with_app(|a| {
                    let first = a.find_panel.as_ref().and_then(|p| p.query_selector("[data-id]").ok().flatten()).and_then(|b| b.get_attribute("data-id"));
                    if let Some(id) = first {
                        a.find_open(&id);
                    }
                });
            }
        });
        let _ = doc().body().unwrap().append_child(&panel);
        self.find_panel = Some(panel);
        self.render_find();
        self.focus_find();
    }

    fn focus_find(&self) {
        if let Some(i) = self.find_panel.as_ref().and_then(|p| p.query_selector("input").ok().flatten()) {
            let _ = i.unchecked_into::<HtmlElement>().focus();
        }
    }

    fn close_find(&mut self) {
        if let Some(p) = self.find_panel.take() {
            p.remove();
        }
    }

    fn render_find(&mut self) {
        let Some(panel) = self.find_panel.clone() else { return };
        let q = panel.query_selector("input").ok().flatten().map(|i| i.unchecked_into::<web_sys::HtmlInputElement>().value()).unwrap_or_default();
        let ix = self.index();
        let names: HashMap<String, String> = ix
            .by_node
            .iter()
            .map(|(id, keys)| (id.clone(), keys.iter().map(|k| self.notes.book.get(k).map(|e| e.name.clone()).unwrap_or_else(|| k.clone())).collect::<Vec<_>>().join(" ")))
            .collect();
        let found = observer_core::notes::search(&self.notes.list, &q, |n| names.get(&n.id).cloned().unwrap_or_default());
        let list = panel.query_selector(".fl").ok().flatten().unwrap();
        let now = js_sys::Date::now();
        let mut html = String::new();
        if q.trim().is_empty() {
            html = String::new();
        } else if found.is_empty() {
            html += r#"<p class="fnone">Nothing with those words</p>"#;
        } else {
            for n in found.iter().take(60) {
                let title = n.text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
                html += &format!(
                    r#"<button type="button" class="hrow" role="listitem" data-id="{}"><span>{}</span><time>{}</time></button>"#,
                    esc(&n.id),
                    esc(title),
                    esc(&ago(now, n.created))
                );
            }
        }
        list.set_inner_html(&html);
        let _ = panel.dataset().set("count", &found.len().to_string());
        self.announce(&if q.trim().is_empty() { String::new() } else { format!("{} found", found.len()) });
    }

    /// Opens a found node: the canvas glides to it and its sheet opens.
    fn find_open(&mut self, id: &str) {
        self.close_find();
        if self.notes.get(id).is_none() {
            return;
        }
        let p = self.at(id);
        let (vw, vh) = (inner_w(), inner_h());
        let k = self.view.k.max(0.9);
        // Above the sheet: a third of the way down.
        self.animate_view(View { k, x: vw / 2.0 - p.x * k, y: vh * 0.3 - p.y * k });
        self.close_note();
        self.notes.open = Some(id.to_string());
        self.open_editor(id);
    }

    fn dot_click(&mut self, id: &str) {
        let Some(b) = self.dots.get(id).cloned() else { return };
        // Letting go after a pinch or a pan never opens a node; neither does a second finger of a pinch.
        if self.pinched || js_sys::Date::now() < self.no_tap_until || self.moving.is_some() {
            b.dataset().delete("held");
            return;
        }
        if b.dataset().get("held").is_some() {
            b.dataset().delete("held"); // that press was a hold: the note's wheel opened instead
            return;
        }
        // A point of the open constellation: open that node; the constellation stays where it is.
        if let Some(key) = self.overview.clone().or_else(|| self.walk.clone()) {
            let ids = self.walk_ids(&key);
            if ids.iter().any(|x| x == id) {
                return self.walk_to(&key, id);
            }
        }
        // Tapping the open node again leaves it open (a double tap used to open, then close it).
        if self.notes.open.as_deref() == Some(id) {
            return;
        }
        self.close_note();
        self.notes.open = Some(id.to_string());
        self.open_editor(id);
    }

    /// An aspect's nodes in constellation order (the line drawn through them).
    /// The nodes of the constellation in focus: read once when it opens, then kept as they are,
    /// so opening, re-reading or stepping through its nodes never changes what belongs to it.
    fn focus_ids(&mut self, key: &str) -> Vec<String> {
        if let Some((k, ids)) = &self.focus_set {
            if k == key {
                return ids.clone();
            }
        }
        let ix = self.index();
        let mut ids = ix.nodes_of.get(key).cloned().unwrap_or_default();
        ids.sort();
        ids.retain(|id| self.notes.get(id).is_some());
        self.focus_set = Some((key.to_string(), ids.clone()));
        ids
    }

    fn walk_ids(&mut self, key: &str) -> Vec<String> {
        let mut ids = self.focus_ids(key);
        ids.retain(|id| self.notes.get(id).is_some());
        let world: Vec<Pt> = ids.iter().map(|id| self.at(id) - self.room.get(id).copied().unwrap_or(Pt::ZERO)).collect();
        aspects::shortest_path(&world).into_iter().map(|i| ids[i].clone()).collect()
    }

    /// Opens a node of the constellation, keeping the constellation and the view as they are.
    fn walk_to(&mut self, key: &str, id: &str) {
        if self.overview.is_some() {
            // Put the overview away without undoing the focus or the view.
            self.overview = None;
            self.ov_tool = None;
            if let Some(p) = self.ov_panel.take() {
                p.remove();
            }
            self.sheet_gen += 1;
            self.sheet_drag = None;
        }
        self.walk_switching = true;
        self.close_note();
        self.walk_switching = false;
        self.walk = Some(key.to_string());
        self.notes.open = Some(id.to_string());
        self.open_editor(id);
    }

    /// Previous / next node along the constellation (wraps around).
    fn walk_step(&mut self, dir: i32) {
        let (Some(key), Some(id)) = (self.walk.clone(), self.notes.open.clone()) else { return };
        let ids = self.walk_ids(&key);
        let Some(i) = ids.iter().position(|x| *x == id) else { return };
        let n = ids.len() as i32;
        let j = ((i as i32 + dir) % n + n) % n;
        let next = ids[j as usize].clone();
        self.walk_to(&key, &next);
    }

    fn open_editor(&mut self, id: &str) {
        if self.edit_before.is_none() {
            self.edit_before = Some(self.notes.snap());
            self.edit_kind = "write";
        }
        // A note written before items existed gets sorted now.
        if let Some(text) = self.notes.sort_here(id) {
            self.persist();
            self.ask_claude(id, text);
        }
        let Some(n) = self.notes.get(id).cloned() else { return };
        self.dot(id);
        // Markus, Dec 15: the open node is a sheet from the bottom (like an aspect's overview),
        // not a card in the space; nodes no longer move aside for it.
        let ed = create("div");
        ed.set_class_name("note-ed");
        let _ = ed.set_attribute("role", "dialog");
        let _ = ed.dataset().set("nohold", "1");
        ed.set_inner_html(concat!(
            r#"<div class="ov-grab" aria-hidden="true"></div>"#,
            r#"<time class="ne-time"></time>"#,
            r#"<div class="ne-items" role="list" aria-label="Aspects Observer pulled out of this node"></div>"#,
            r#"<textarea rows="1" enterkeyhint="done" placeholder="Write anything" aria-label="Node"></textarea>"#,
            r#"<div class="ne-asp" role="group" aria-label="Aspects this node shares: pick one to see only its fibres"></div>"#,
            r#"<div class="ne-bar"><button type="button" class="ne-tog"></button><span class="ne-by"></span><button type="button" class="ne-edit" aria-label="Edit this node"></button></div>"#
        ));
        // Walking a constellation: back to it, or step to the previous / next node along it.
        if let Some(key) = self.walk.clone() {
            let name = self.notes.book.get(&key).map(|e| e.name.clone()).unwrap_or(key.clone());
            let bar = create("div");
            bar.set_class_name("ne-walk");
            bar.set_inner_html(&format!(
                r#"<button type="button" class="nw-back" data-walk="back" aria-label="Back to {name}">{back}<i style="background:{c}"></i><span>{name}</span></button><button type="button" class="nw-step" data-walk="prev" aria-label="Previous node">{prev}</button><button type="button" class="nw-step" data-walk="next" aria-label="Next node">{next}</button>"#,
                name = esc(&name),
                c = self.colour(&key),
                back = icons::ico("chevron-left", 18.0),
                prev = icons::ico("chevron-left", 20.0),
                next = icons::ico("chevron-right", 20.0),
            ));
            if let Some(g) = ed.query_selector(".ov-grab").ok().flatten() {
                let _ = g.after_with_node_1(&bar);
            }
        }
        // When it was made (Markus, Dec 15: "when you made it is very important"). Set once at
        // creation and never editable.
        if let Some(tm) = ed.query_selector(".ne-time").ok().flatten() {
            let d = js_sys::Date::new(&JsValue::from_f64(n.created));
            let _ = tm.set_attribute("datetime", &String::from(d.to_iso_string()));
            let opts = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&opts, &"dateStyle".into(), &"full".into());
            let _ = js_sys::Reflect::set(&opts, &"timeStyle".into(), &"short".into());
            tm.set_text_content(Some(&String::from(d.to_locale_string("default", &opts))));
        }
        let place_after = n.place.is_some();
        let t: HtmlTextAreaElement = ed.query_selector("textarea").unwrap().unwrap().unchecked_into();
        t.set_value(&n.text);
        let id1 = id.to_string();
        on(&t, "input", false, None, move |_| {
            let id = id1.clone();
            with_app(move |a| a.note_input(&id))
        });
        // Items: edit in place, remove with ×, and the toggle between them and your original words.
        let id2 = id.to_string();
        on(&ed, "input", false, None, move |e| {
            let Some(el) = closest(&e, "[data-i]") else { return };
            let (id, el) = (id2.clone(), el.unchecked_into::<HtmlElement>());
            with_app(move |a| a.item_input(&id, &el))
        });
        on(&ed, "keydown", false, None, |e| {
            let k: &KeyboardEvent = e.unchecked_ref();
            if k.key() == "Enter" && closest(&e, "[data-i]").is_some() {
                e.prevent_default(); // an item is one line
            }
        });
        let id3 = id.to_string();
        on(&ed, "click", false, None, move |e| {
            let id = id3.clone();
            if let Some(w) = closest(&e, "[data-walk]") {
                match w.get_attribute("data-walk").as_deref() {
                    Some("prev") => with_app(|a| a.walk_step(-1)),
                    Some("next") => with_app(|a| a.walk_step(1)),
                    _ => with_app(|a| a.close_note()),
                }
            } else if let Some(x) = closest(&e, "[data-x]") {
                let i: usize = x.get_attribute("data-x").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
                with_app(move |a| a.item_remove(&id, i));
            } else if closest(&e, ".ne-tog").is_some() {
                with_app(move |a| a.toggle_original(&id));
            } else if closest(&e, ".ne-edit").is_some() {
                with_app(|a| a.start_editing());
            } else if let Some(c) = closest(&e, "[data-asp]") {
                let key = c.get_attribute("data-asp").unwrap_or_default();
                with_app(move |a| a.open_overview(&key));
            }
        });
        wire_sheet(&ed);
        let _ = doc().body().unwrap().append_child(&ed);
        self.editor = Some((ed.clone(), t.clone()));
        if place_after {
            self.show_place(id);
        }
        // Observer's items first when there are any; a new note opens straight to writing.
        self.show_original = n.items.is_empty();
        // A node that already has words opens to be read; the pencil edits it. A new one opens ready to write.
        self.reading = !n.text.trim().is_empty();
        self.draw_groups(); // its day's line shows
        t.set_read_only(self.reading);
        toggle(&ed, "reading", self.reading);
        if let Some(b) = ed.query_selector(".ne-edit").ok().flatten() {
            b.set_inner_html(&icons::ico("pencil", 18.0));
        }
        self.render_items(id);
        if self.show_original {
            fit(&t);
        }
        // It rises from below, fully open; the canvas makes sure the node and its connections show above it.
        self.sheet_detent = 0;
        let h = self.sheet_h();
        self.sheet_set(h + 24.0);
        self.sheet_spring(0.0, false);
        self.fit_note();
        if self.show_original && !self.reading {
            // This runs inside the release that picked the slot, so a phone keyboard opens.
            focus_quietly(&t);
            let len = t.value().encode_utf16().count() as u32;
            let _ = t.set_selection_range(len, len);
        }
    }

    /// The pencil: the open node becomes editable, and the cursor goes to the end of your words.
    fn start_editing(&mut self) {
        let Some((ed, t)) = self.editor.clone() else { return };
        let Some(id) = self.notes.open.clone() else { return };
        self.reading = false;
        t.set_read_only(false);
        toggle(&ed, "reading", false);
        if !self.show_original {
            self.toggle_original(&id); // edit your own words, not Observer's sorted version
        }
        self.render_items(&id);
        let _ = t.focus();
        let len = t.value().encode_utf16().count() as u32;
        let _ = t.set_selection_range(len, len);
        self.announce("Editing");
    }

    /// Keeps the open node's sheet at its resting height as its content grows or shrinks.
    fn place_editor(&mut self) {
        if self.editor.is_none() || self.sheet_drag.is_some() {
            return;
        }
        let t = self.sheet_target();
        if (self.sheet_y - t).abs() > 0.5 && self.sheet_y < self.sheet_h() {
            self.sheet_set(t);
        }
    }

    /// Glides the make-room nudges to `to` (empty: everyone back home).
    fn room_to(&mut self, to: HashMap<String, Pt>) {
        self.room_gen += 1;
        let from = self.room.clone();
        let mut ids: Vec<String> = from.keys().chain(to.keys()).cloned().collect();
        ids.sort();
        ids.dedup();
        if ids.is_empty() {
            return;
        }
        let frame = move |a: &mut App, t: f64, from: &HashMap<String, Pt>, to: &HashMap<String, Pt>, ids: &[String]| {
            let e = 1.0 - (1.0 - t).powi(3);
            for id in ids {
                let (p, q) = (from.get(id).copied().unwrap_or(Pt::ZERO), to.get(id).copied().unwrap_or(Pt::ZERO));
                let now = p + (q - p) * e;
                if t >= 1.0 && q == Pt::ZERO {
                    a.room.remove(id);
                } else {
                    a.room.insert(id.clone(), now);
                }
                let at = a.at(id);
                if let Some(b) = a.dots.get(id) {
                    set_style(b, "left", &format!("{:.1}px", at.x));
                    set_style(b, "top", &format!("{:.1}px", at.y));
                }
            }
            a.draw_fibres();
        };
        if self.reduce_motion {
            frame(self, 1.0, &from, &to, &ids);
            return;
        }
        fn go(gen: u32, t0: f64, from: HashMap<String, Pt>, to: HashMap<String, Pt>, ids: Vec<String>, frame: impl Fn(&mut App, f64, &HashMap<String, Pt>, &HashMap<String, Pt>, &[String]) + 'static + Copy) {
            next_frame(move |_| {
                with_app(move |a| {
                    if a.room_gen != gen {
                        return;
                    }
                    let t = ((now() - t0) / 320.0).min(1.0);
                    frame(a, t, &from, &to, &ids);
                    if t < 1.0 {
                        go(gen, t0, from, to, ids, frame);
                    } else if a.room.is_empty() {
                        a.kick_gravity();
                    }
                })
            });
        }
        go(self.room_gen, now(), from, to, ids, frame);
    }

    /// Fills the open note: Observer's items grouped by kind, or your original words.
    fn render_items(&mut self, id: &str) {
        let Some((ed, t)) = self.editor.clone() else { return };
        if self.notes.open.as_deref() != Some(id) {
            return;
        }
        let Some(n) = self.notes.get(id) else { return };
        let mut html = String::new();
        for kind in Kind::ORDER {
            let rows: String = n
                .items
                .iter()
                .enumerate()
                .filter(|(_, it)| it.kind == kind)
                .map(|(i, it)| {
                    let who = if it.yours { "yours" } else { "obs" };
                    let text = esc(&it.text);
                    format!(
                        r#"<div class="nit {who}" role="listitem"><span class="nt" contenteditable="{ce}" spellcheck="true" data-i="{i}" aria-label="{h}: {text}">{text}</span><button type="button" class="nx" data-x="{i}" aria-label="Remove {text}">{x}</button></div>"#,
                        ce = if self.reading { "false" } else { "plaintext-only" },
                        h = kind.heading(),
                        x = icons::ico("x", 16.0)
                    )
                })
                .collect();
            if !rows.is_empty() {
                html += &format!(r#"<div class="ng"><div class="ngh">{}</div>{rows}</div>"#, kind.heading());
            }
        }
        let has_items = !n.items.is_empty();
        let by = if self.sorting.contains(id) {
            "Observer is sorting this with Claude…"
        } else {
            match n.sorted_by.as_deref() {
                Some("claude") => "Sorted by Observer with Claude",
                Some(_) if has_items => "Sorted by Observer on this device",
                _ => "",
            }
        };
        if let Some(el) = ed.query_selector(".ne-items").ok().flatten() {
            el.set_inner_html(&html);
        }
        if let Some(b) = ed.query_selector(".ne-tog").ok().flatten() {
            b.set_text_content(Some(if self.show_original { "Aspects" } else { "Original" }));
            let _ = b.set_attribute("aria-pressed", if self.show_original { "true" } else { "false" });
        }
        if let Some(b) = ed.query_selector(".ne-by").ok().flatten() {
            b.set_text_content(Some(by));
        }
        self.render_aspects(id);
        toggle(&ed, "orig", self.show_original || !has_items);
        toggle(&ed, "plain", !has_items && !self.sorting.contains(id));
        if self.show_original {
            fit(&t);
        }
        self.place_editor();
    }

    fn toggle_original(&mut self, id: &str) {
        self.show_original = !self.show_original;
        self.render_items(id);
        if let Some((_, t)) = self.editor.clone() {
            if self.show_original && !self.reading {
                focus_quietly(&t);
            }
        }
    }

    fn item_input(&mut self, id: &str, el: &HtmlElement) {
        let Some(i) = el.get_attribute("data-i").and_then(|v| v.parse::<usize>().ok()) else { return };
        let text = el.text_content().unwrap_or_default();
        self.notes.edit_item(id, i, text.trim(), js_sys::Date::now());
        if let Some(row) = el.parent_element() {
            row.set_class_name("nit yours"); // your words now
        }
        cancel(self.save_timer);
        self.save_timer = after(250.0, || with_app(|a| a.persist()));
    }

    fn item_remove(&mut self, id: &str, i: usize) {
        self.notes.remove_item(id, i, js_sys::Date::now());
        self.render_items(id);
        self.persist();
        self.announce("Item removed");
    }

    /// Asks Claude for a better split. Only the published prototype may ask, and the viewer asks
    /// you once before the first time; anywhere else the on-device split stays.
    fn ask_claude(&mut self, id: &str, text: String) {
        let win: JsValue = window().into();
        let Some(f) = js_sys::Reflect::get(&win, &"observerSort".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
        let Ok(p) = f.call1(&JsValue::NULL, &JsValue::from_str(&text)) else { return };
        let Some(then) = js_sys::Reflect::get(&p, &"then".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
        self.sorting.insert(id.to_string());
        let id1 = id.to_string();
        let done = Closure::once_into_js(move |v: JsValue| with_app(move |a| a.claude_sorted(&id1, &text, v)));
        let _ = then.call1(&p, &done);
    }

    fn claude_sorted(&mut self, id: &str, from: &str, v: JsValue) {
        self.sorting.remove(id);
        let all: Vec<(String, String)> = js_sys::Array::is_array(&v)
            .then(|| {
                js_sys::Array::from(&v)
                    .iter()
                    .filter_map(|pair| {
                        let pair = js_sys::Array::from(&pair);
                        Some((pair.get(0).as_string()?, pair.get(1).as_string()?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let (asp, raw): (Vec<_>, Vec<_>) = all.into_iter().partition(|(k, _)| k.starts_with('@'));
        let asp: Vec<(String, String)> = asp.into_iter().map(|(k, n)| (k[1..].to_string(), n)).collect();
        if let Some(items) = sort::from_claude(&raw) {
            if self.notes.set_items(id, from, items, "claude") {
                let found = aspects::from_claude(&asp);
                if !found.is_empty() {
                    self.notes.set_found(id, from, found);
                }
                self.persist();
            }
        }
        self.render_items(id);
    }

    fn note_input(&mut self, id: &str) {
        let Some((_, t)) = self.editor.as_ref() else { return };
        let text = t.value();
        fit(t);
        self.notes.write(id, &text, js_sys::Date::now());
        self.render_aspects(id);
        self.place_editor();
        self.dot(id);
        cancel(self.save_timer);
        self.save_timer = after(250.0, || with_app(|a| a.persist()));
    }

    fn close_note(&mut self) {
        let back_to = if self.editor.is_some() && !self.walk_switching { self.walk.take() } else { None };
        self.close_note_only();
        // Leaving a node you walked to brings its constellation's overview back.
        if let Some(key) = back_to {
            if self.notes.book.resolve(&key).is_some() {
                self.open_overview(&key);
            }
        }
    }

    fn close_note_only(&mut self) {
        if let Some((ed, _)) = self.editor.take() {
            ed.remove();
            self.sheet_gen += 1;
            self.sheet_drag = None;
            self.room_to(HashMap::new());
        }
        if self.overview.is_none() {
            self.fibres.set_inner_html("");
        }
        let before = self.edit_before.take();
        match self.notes.close() {
            Closed::Nothing => return,
            Closed::Removed(id) => {
                if let Some(b) = self.dots.remove(&id) {
                    b.remove();
                }
                self.announce("Empty node removed");
            }
            Closed::Kept(id) => {
                self.dot(&id);
                // Observer skims what you wrote: a rough split right away, Claude's when it answers.
                if let Some(text) = self.notes.sort_here(&id) {
                    self.ask_claude(&id, text);
                }
            }
        }
        // One undo step for the whole writing session, if it changed anything.
        if let Some(b) = before {
            let kind = self.edit_kind;
            self.step(b, kind);
        }
        self.relayout();
        self.redraw_notes();
        self.draw_groups(); // the open node's day line goes away
        cancel(self.save_timer);
        self.persist();
    }

    fn persist(&mut self) {
        self.save_timer = 0;
        if let (Some(db), Ok(val)) = (&self.db, serde_wasm_bindgen::to_value(&self.notes.list)) {
            store::set_meta(db, "notes", &val);
        }
        if let (Some(db), Ok(val)) = (&self.db, serde_wasm_bindgen::to_value(&self.notes.trash)) {
            store::set_meta(db, "trash", &val);
        }
        if let (Some(db), Ok(val)) = (&self.db, serde_wasm_bindgen::to_value(&self.notes.groups)) {
            store::set_meta(db, "groups", &val);
        }
        if let (Some(db), Ok(val)) = (&self.db, serde_wasm_bindgen::to_value(&self.notes.book)) {
            store::set_meta(db, "book", &val);
        }
        if let (Some(db), Ok(val)) = (&self.db, serde::Serialize::serialize(&self.notes.profile, &serde_wasm_bindgen::Serializer::json_compatible())) {
            store::set_meta(db, "profile", &val);
        }
        if let (Some(db), Ok(val)) = (&self.db, serde::Serialize::serialize(&self.notes.settings, &serde_wasm_bindgen::Serializer::json_compatible())) {
            store::set_meta(db, "settings", &val);
        }
    }

    /// Press and hold on a dot: the view slides over to the note and its own wheel opens around it.
    /// No visual effects for now (Markus, Dec 15): effects get designed together later.
    fn dot_down(&mut self, e: &PointerEvent, id: &str) {
        if let Some(b) = self.dots.get(id) {
            b.dataset().delete("held");
        }
        if self.moving.is_some() {
            return; // the canvas picks up the node being moved
        }
        if e.button() > 0 || self.wheel.is_open() {
            return;
        }
        self.cancel_dot_press();
        let id1 = id.to_string();
        let timer = after(FEEL.hold_ms, move || with_app(move |a| a.dot_held(&id1)));
        let p = client(e);
        self.dot_press = Some(DotPress { id: id.to_string(), start: p, last: p, timer, pointer_type: e.pointer_type(), pointer_id: e.pointer_id() });
    }

    fn dot_held(&mut self, id: &str) {
        let Some(dp) = self.dot_press.take() else { return };
        if dp.id != id {
            return;
        }
        if let Some(b) = self.dots.get(id) {
            let _ = b.dataset().set("held", "1");
        }
        self.close_note();
        let Some(n) = self.notes.get(id).cloned() else { return };
        let at = self.at(&n.id);
        self.animate_view(View::focus_on(at, &Self::viewport()));
        let ctx = Ctx { world: at, note: Some(id.to_string()), group: n.group.clone() };
        // Copy only offers the parts this node has (Markus, Dec 15).
        let names = self.aspect_names(&n.id);
        let slots = note_slots_for(|part| copy::text(&n, part, &names).is_some(), n.pinned);
        self.open_wheel(dp.last, &slots, "Node", ctx, &dp.pointer_type, Some(dp.pointer_id), false, false);
    }

    /* ---------- groups ---------- */

    /// Draws the outlines behind the notes: groups in Free view, days, months and years in Days.
    /// Paints the sky next frame (once, however often it's asked).
    fn queue_sky(&self) {
        if self.sky.queued.get() {
            return;
        }
        self.sky.queued.set(true);
        next_frame(|_| with_app(|a| a.render_sky()));
    }

    /// Paints everything on the canvas: shapes and bonds (world units, from draw_groups), then a
    /// star per node at its live spot (screen px). The page's dot buttons stay invisible.
    fn render_sky(&mut self) {
        self.sky.queued.set(false);
        let (w, h, dpr) = self.sky.fit();
        let v = self.view;
        let k = v.k;
        let focus = self.overview.is_some() || self.walk.is_some();
        // Shapes, bonds, centre dots. In focus they step back behind the constellation.
        self.sky.paint_shapes(k, v.x, v.y, w, h, dpr, if focus { 0.3 } else { 1.0 });
        // Stars (Markus, Dec 16): a core and a soft glow, both bigger for more connected nodes, and
        // smaller as you zoom out; Flare adds thin rays. Same look at every zoom, no swap.
        let melt = gravity::melt(k);
        let ds = (k / 0.8).clamp(0.4, 1.0);
        let flare = false;
        let near = k >= FEEL.label_zoom;
        let lit: Option<std::collections::HashSet<&str>> =
            if focus { self.focus_set.as_ref().map(|(_, ids)| ids.iter().map(|s| s.as_str()).collect()) } else { None };
        let by_grav = self.grav_ids.len() == self.notes.list.len();
        let m = 24.0;
        let open = self.notes.open.as_deref();
        let moving = self.moving.as_deref();
        let mut stars: Vec<sky::Star> = Vec::with_capacity(self.notes.list.len());
        for (i, n) in self.notes.list.iter().enumerate() {
            let p = self.at(&n.id);
            let (x, y) = (v.x + p.x * k, v.y + p.y * k);
            if x < -m || y < -m || x > w + m || y > h + m {
                continue;
            }
            let mass = if by_grav && self.grav_ids[i] == n.id { self.grav_mass.get(i).copied().unwrap_or(1.0) } else { 1.0 };
            let heavy = mass >= 3.0;
            let r = 4.0 * ds * (1.0 - melt) + (if heavy { 1.7 } else { 1.1 }) * melt;
            // Zoomed in, a node with an icon shows its icon instead (the page draws it).
            let iconed = near && n.shown_icon().is_some_and(|(ic, _)| lucide::path(ic).is_some());
            let ring = if open == Some(n.id.as_str()) {
                1
            } else if moving == Some(n.id.as_str()) {
                3
            } else if n.pinned && melt < 1.0 {
                2
            } else {
                0
            };
            if iconed && ring == 0 {
                continue;
            }
            let dim = lit.as_ref().is_some_and(|l| !l.contains(n.id.as_str()));
            let rays = if flare && (heavy || melt < 0.5) { 12.0 * ds * (1.0 - melt) + 7.0 * melt } else { 0.0 };
            stars.push(sky::Star { x, y, r, alpha: if dim { 0.2 } else { 1.0 } , rays, ring, hidden: iconed });
        }
        self.sky.draw_stars(&stars, w, h, dpr, melt, flare);
    }

    /// Works out the cluster shapes, bonds and centre dots for the sky (Days: the day outlines, svg).
    fn draw_groups(&self) {
        let k = self.view.k;
        self.groups_k.set(k);
        self.queue_sky();
        let mut svg = String::new();
        if self.mode == ViewMode::Days {
            // The day stream: a hairline above each day and its date (Today, Yesterday, then the
            // weekday and date). The date is the one text on the canvas: without it you can't scroll by day.
            let today = local_day(js_sys::Date::now());
            let show = days::DAY_TOTAL * k >= 110.0;
            toggle(&self.notes_layer, "melted", false);
            if self.hull_sig.get() != 0 {
                self.hull_sig.set(0);
                self.sky.set_ops(Vec::new());
            }
            let lang = window().navigator().language().unwrap_or_else(|| "en".into());
            let (ty, _, _) = days::civil(today);
            // Each day's nodes in the order made (the layout lists them that way, day by day).
            let mut day_pts: HashMap<i64, Vec<Pt>> = HashMap::new();
            for (id, p) in &self.days.pos {
                if let Some(n) = self.notes.get(id) {
                    day_pts.entry(local_day(n.created).min(today)).or_default().push(*p);
                }
            }
            // Daylight behind each day (Markus, Dec 17): a soft wash from night through warm
            // morning, bright noon and dusk, lined up with the hours the nodes sit at. Each day
            // starts and ends in night, so days meet without an edge. It shows only up close: zoomed
            // out it fades away, so many days never turn into stripes.
            let day_px = days::DAY_TOTAL * k;
            let light = ((day_px - 150.0) / 120.0).clamp(0.0, 1.0);
            if light > 0.0 {
                let at = |f: f64| (days::DAY_MARGIN / 2.0 + f * days::DAY_W) / days::DAY_TOTAL;
                svg += &format!(r#"<defs><linearGradient id="daylight" x1="0" y1="0" x2="1" y2="0"><stop offset="0" style="stop-color:var(--night);stop-opacity:.5"/><stop offset="{:.3}" style="stop-color:var(--night);stop-opacity:.5"/><stop offset="{:.3}" style="stop-color:var(--dawn);stop-opacity:.55"/><stop offset="{:.3}" style="stop-color:var(--noon);stop-opacity:0"/><stop offset="{:.3}" style="stop-color:var(--dusk);stop-opacity:.5"/><stop offset="1" style="stop-color:var(--night);stop-opacity:.5"/></linearGradient></defs>"#, at(0.0), at(0.25), at(0.5), at(0.78));
                svg += &format!(r#"<g class="day-lights" opacity="{light:.2}">"#);
                for sh in &self.days.shapes {
                    svg += &format!(r#"<rect class="day-light" x="{:.1}" y="-6000" width="{:.1}" height="12000" fill="url(#daylight)"/>"#, sh.x - 0.5, sh.w + 1.0);
                }
                svg += "</g>";
            }
            // The timeline: one quiet line through every day, left to right (Dec 17).
            if let (Some(f), Some(l)) = (self.days.shapes.first(), self.days.shapes.last()) {
                svg += &format!(r#"<path class="day-spine" d="M{:.1} 0H{:.1}" stroke-width="{:.3}"/>"#, f.x + 8.0, l.x + l.w, 1.0 / k);
            }
            let open_day = self.notes.open.as_deref().and_then(|id| self.notes.get(id)).map(|n| local_day(n.created).min(today));
            for sh in &self.days.shapes {
                let pts = day_pts.get(&sh.key).cloned().unwrap_or_default();
                // A small mark on the line where each day starts; its date sits just above, to the right.
                svg += &format!(r#"<circle class="day-mark" cx="{:.1}" cy="0" r="{:.2}" stroke-width="{:.3}"/>"#, sh.x + 8.0, 3.5 / k.max(0.5), 1.2 / k);
                let label_at = (sh.x + 8.0 + 9.0 / k.max(0.5), -8.0 / k);
                // A day's line shows only while one of its nodes is open (principle 14).
                if pts.len() >= 2 && open_day == Some(sh.key) {
                    let d: String = pts.iter().enumerate().map(|(i, p)| format!("{}{:.1} {:.1}", if i == 0 { "M" } else { "L" }, p.x, p.y)).collect();
                    svg += &format!(r#"<path class="day-link" d="{d}" stroke-width="{:.3}"/>"#, 1.2 / k);
                }
                if !show {
                    continue;
                }
                let label = match today - sh.key {
                    0 => "Today".to_string(),
                    1 => "Yesterday".to_string(),
                    _ => {
                        let (y, m, d) = days::civil(sh.key);
                        let opts = js_sys::Object::new();
                        let mut parts = vec![("weekday", "short"), ("month", "short"), ("day", "numeric")];
                        if y != ty {
                            parts.push(("year", "numeric"));
                        }
                        for (key, val) in parts {
                            let _ = js_sys::Reflect::set(&opts, &key.into(), &val.into());
                        }
                        let date = js_sys::Date::new_with_year_month_day(y as u32, m as i32 - 1, d as i32);
                        String::from(date.to_locale_date_string(&lang, &opts))
                    }
                };
                svg += &format!(r#"<text class="day-name" x="{:.1}" y="{:.1}" font-size="{:.2}">{}</text>"#, label_at.0, label_at.1, 13.0 / k, esc(&label));
            }
            self.hulls.set_inner_html(&svg);
            return;
        }
        if self.hulls.child_element_count() > 0 {
            self.hulls.set_inner_html(""); // the day stream's lines and dates
        }
        // Zoomed out, nodes melt into the shape of their cluster (Markus picked 1, Dec 15).
        let melt = gravity::melt(k);
        if melt < 0.6 && self.dots_stale.get() {
            self.dots_stale.set(false);
            for (id, el) in &self.dots {
                let p = self.at(id);
                set_style(el, "left", &format!("{}px", p.x));
                set_style(el, "top", &format!("{}px", p.y));
            }
        }
        let unify = gravity::unify(k);
        toggle(&self.notes_layer, "melted", melt > 0.5);
        // Outlines fade only when you're very close; the threads between aspects show at every zoom (Markus, Dec 16).
        let ol = gravity::outline(k);
        // Same zoom and nothing moved (a pan): the shapes are already right. Skip the work.
        let pts: Vec<Pt> = self.grav_ids.iter().map(|id| self.at(id)).collect();
        let sig = pts.iter().enumerate().fold(k.to_bits() ^ pts.len() as u64, |h, (i, q)| {
            h.rotate_left(5) ^ (q.x.to_bits().wrapping_mul(31 + i as u64)) ^ q.y.to_bits().rotate_left(17)
        }) | 1;
        if sig == self.hull_sig.get() {
            return;
        }
        self.hull_sig.set(sig);
        let th = self.sky.theme();
        let ink = rgba_of(th.ink, 1.0);
        // Outlines stay as you zoom in, a little quieter while the stars are full size.
        // Each aspect group stays its own coloured shape all the way out, so it can be told apart and tapped.
        let shape_a = ol * (0.7 + 0.3 * melt);
        let bond_a = 1.0;
        let mut ops: Vec<sky::Op> = Vec::new();
        let hull_d = |h: &[Pt], d: &mut String| {
            *d += &format!("M{:.1} {:.1}", h[0].x, h[0].y);
            for q in &h[1..] {
                *d += &format!("L{:.1} {:.1}", q.x, q.y);
            }
            *d += if h.len() > 2 { "Z" } else { "" };
            if h.len() == 1 {
                *d += &format!("L{:.2} {:.1}", h[0].x + 0.01, h[0].y);
            }
        };
        {
            // Clusters by aspect (Dec 16, no flicker). A member that strayed far from its cluster shows
            // as a star on its own until it's pulled back, so a shape never stretches across the sky.
            let mut all: Vec<Vec<usize>> = Vec::new();
            for g in self.grav_groups.iter().filter(|g| g.iter().all(|&i| i < pts.len())) {
                if g.len() < 2 || self.grav_loose.get(g[0]).copied().unwrap_or(false) {
                    all.push(g.clone());
                    continue;
                }
                let mut xs: Vec<f64> = g.iter().map(|&i| pts[i].x).collect();
                let mut ys: Vec<f64> = g.iter().map(|&i| pts[i].y).collect();
                xs.sort_by(f64::total_cmp);
                ys.sort_by(f64::total_cmp);
                let mid = Pt::new(xs[xs.len() / 2], ys[ys.len() / 2]);
                let far = gravity::CLUSTER_REACH * (1.5 + (g.len() as f64).sqrt() * 0.4);
                let (near, out): (Vec<usize>, Vec<usize>) = g.iter().partition(|&&i| (pts[i] - mid).len() <= far);
                if !near.is_empty() {
                    all.push(near);
                }
                all.extend(out.into_iter().map(|i| vec![i]));
            }
            // One level at a time: far out only the big shapes; smaller ones come in as you zoom in.
            // The loose cloud always shows. A node on its own is just its star.
            let min_n = ((0.6 / k).ceil() as usize).max(2);
            let is_cloud = |g: &Vec<usize>| self.grav_loose.get(g[0]).copied().unwrap_or(false);
            let groups: Vec<Vec<usize>> = all.into_iter().filter(|g| (g.len() >= 2 && g.len() >= min_n) || (is_cloud(g) && !g.is_empty())).collect();
            let centre = |g: &Vec<usize>| g.iter().fold(Pt::ZERO, |c, &i| c + pts[i]) * (1.0 / g.len() as f64);
            // Shapes of the same size and colour share one path. Each cluster in the colour of what it's about.
            let mut by_size: std::collections::BTreeMap<(usize, &'static str), String> = Default::default();
            let tint = |g: &Vec<usize>| self.grav_main.get(g[0]).cloned().flatten().map_or(aspects::PALETTE[0], |key| self.cluster_colour(&key));
            let hulls: Vec<Vec<Pt>> = groups.iter().map(|g| observer_core::groups::hull(&g.iter().map(|&i| pts[i]).collect::<Vec<_>>())).collect();
            for (g, h) in groups.iter().zip(&hulls) {
                if is_cloud(g) {
                    // drawn below as its own circle
                } else {
                    hull_d(h, by_size.entry((((g.len() as f64).sqrt() * 2.0).round() as usize, tint(g))).or_default());
                }
            }
            // For tests: how many pieces the cloud and the cluster shapes are in.
            let ds = self.sky.layer.dataset();
            let _ = ds.set("shapes", &by_size.values().map(|d| d.matches('M').count()).sum::<usize>().to_string());
            let _ = ds.set("cores", &groups.iter().filter(|g| !is_cloud(g)).count().to_string());
            // Biggest first, so they sit underneath and smaller shapes show on top: groups within groups.
            for ((size, c), d) in by_size.iter().rev() {
                let n = (*size as f64 / 2.0).powi(2).round() as usize;
                let sw = 2.0 * gravity::shape_pad(n, k);
                let (edge, fill) = (th.mix(sky::hex(c), 0.7), th.mix(sky::hex(c), 0.24));
                ops.extend(sky::Op::new(d, Some(edge.clone()), Some(edge), sw + 2.0 / k, shape_a));
                ops.extend(sky::Op::new(d, Some(fill.clone()), Some(fill), sw, shape_a));
            }
            // Bonds go point to point, centre dot to centre dot (Markus, Dec 16); never through a third shape.
            let pad_of = |g: &Vec<usize>| gravity::shape_pad(g.len(), k) + 3.0 / k;
            let boxes: Vec<(Pt, Pt)> = hulls
                .iter()
                .zip(&groups)
                .map(|(h, g)| {
                    let pad = pad_of(g);
                    let lo = h.iter().fold(Pt::new(f64::MAX, f64::MAX), |a, q| Pt::new(a.x.min(q.x), a.y.min(q.y)));
                    let hi = h.iter().fold(Pt::new(f64::MIN, f64::MIN), |a, q| Pt::new(a.x.max(q.x), a.y.max(q.y)));
                    (Pt::new(lo.x - pad, lo.y - pad), Pt::new(hi.x + pad, hi.y + pad))
                })
                .collect();
            let mut bond_d: std::collections::BTreeMap<usize, String> = Default::default();
            for (a, b, n) in gravity::strongest_bonds(&gravity::bonds(&groups, &self.grav_links)) {
                if is_cloud(&groups[a]) || is_cloud(&groups[b]) {
                    continue;
                }
                let (p, q) = (centre(&groups[a]), centre(&groups[b]));
                let (slo, shi) = (Pt::new(p.x.min(q.x), p.y.min(q.y)), Pt::new(p.x.max(q.x), p.y.max(q.y)));
                let crosses = (0..groups.len()).filter(|&g| g != a && g != b).filter(|&g| {
                    let (lo, hi) = boxes[g];
                    lo.x <= shi.x && hi.x >= slo.x && lo.y <= shi.y && hi.y >= slo.y
                }).any(|g| {
                    (1..10).any(|i| observer_core::groups::dist_to_hull(p + (q - p) * (i as f64 / 10.0), &hulls[g]) < pad_of(&groups[g]))
                });
                if crosses {
                    continue;
                }
                *bond_d.entry(((n as f64).sqrt() * 2.0).round() as usize).or_default() += &format!("M{:.0} {:.0}L{:.0} {:.0}", p.x, p.y, q.x, q.y);
            }
            for (size, d) in &bond_d {
                ops.extend(sky::Op::new(d, None, Some(ink.clone()), (1.0 + *size as f64 / 2.0 * 0.5) / k, bond_a * 0.4));
            }
            // A dot at each cluster's centre, on top: the points the bonds join.
            let mut cores: std::collections::BTreeMap<&'static str, String> = Default::default();
            for g in groups.iter().filter(|g| !is_cloud(g)) {
                let q = centre(g);
                *cores.entry(tint(g)).or_default() += &format!("M{:.1} {:.1}l0.01 0", q.x, q.y);
            }
            for (c, d) in &cores {
                ops.extend(sky::Op::new(d, None, Some(rgba_of(sky::hex(c), 1.0)), 7.0 / k, bond_a));
            }
        }
        // Farthest out, it's all one thing: one shape around everything, underneath the rest.
        // Loose ideas (no shared aspect) sit in their own circle beside everything else (Markus,
        // Dec 16), at every zoom, never inside the one big shape.
        let loose: Vec<Pt> = pts.iter().enumerate().filter(|(i, _)| self.grav_loose.get(*i).copied().unwrap_or(false)).map(|(_, p)| *p).collect();
        let mut cloud_ops: Vec<sky::Op> = Vec::new();
        if loose.len() >= 2 {
            let c = loose.iter().fold(Pt::ZERO, |a, p| a + *p) * (1.0 / loose.len() as f64);
            let r = loose.iter().map(|p| (*p - c).len()).fold(0.0, f64::max) + gravity::shape_pad(loose.len(), k);
            let d = format!("M{:.1} {:.1}a{r:.1} {r:.1} 0 1 0 {:.1} 0a{r:.1} {r:.1} 0 1 0 {:.1} 0Z", c.x - r, c.y, 2.0 * r, -2.0 * r);
            cloud_ops.extend(sky::Op::new(&d, Some(th.mix(th.ink, 0.04)), Some(th.mix(th.ink, 0.16)), 1.5 / k, ol));
        }
        let _ = self.sky.layer.dataset().set("cloud", if cloud_ops.is_empty() { "0" } else { "1" });
        cloud_ops.append(&mut ops);
        ops = cloud_ops;
        // Farthest out, everything connected is one thing: one shape around it, underneath the rest.
        let tied: Vec<Pt> = pts.iter().enumerate().filter(|(i, _)| !self.grav_loose.get(*i).copied().unwrap_or(false)).map(|(_, p)| *p).collect();
        if unify > 0.0 && !tied.is_empty() {
            let pts = tied;
            let h = observer_core::groups::hull(&pts);
            let mut d = String::new();
            hull_d(&h, &mut d);
            // Its rim stays close (capped in the world), so it never swallows the ideas' circle.
            let ww = 2.0 * ((8.0 + (pts.len() as f64).sqrt() * 2.5) / k).min(120.0);
            let (edge, fill) = (th.mix(th.ink, 0.12), th.mix(th.ink, 0.04));
            let mut whole: Vec<sky::Op> = Vec::new();
            whole.extend(sky::Op::new(&d, Some(edge.clone()), Some(edge), ww + 2.0 / k, unify));
            whole.extend(sky::Op::new(&d, Some(fill.clone()), Some(fill), ww, unify));
            whole.append(&mut ops);
            ops = whole;
        }
        self.sky.set_ops(ops);
    }

    /* ---------- views: Free and Days ---------- */

    /// Where a note shows: its own spot in Free view, its day in Days view.
    fn at(&self, id: &str) -> Pt {
        if self.mode == ViewMode::Days {
            if let Some(p) = self.days_pos.get(id) {
                return *p;
            }
        }
        let off = self.room.get(id).copied().unwrap_or(Pt::ZERO);
        self.notes.get(id).map(|n| Pt::new(n.x, n.y) + off).unwrap_or(Pt::ZERO)
    }

    /// Works out the Days layout again (nothing is stored; your Free placement is never touched).
    fn relayout(&mut self) {
        if self.mode != ViewMode::Days {
            return;
        }
        // Trashed nodes keep their spot (principle 14: nothing moves after it lands), so a day
        // never closes up and the days after it never slide.
        let list: Vec<(String, i64, f64, f64)> =
            self.notes.list.iter().chain(self.notes.trash.iter()).map(|n| (n.id.clone(), local_day(n.created), n.created, local_hour(n.created))).collect();
        self.days = days::stream_look(&list, local_day(js_sys::Date::now()));
        self.days_pos = self.days.pos.iter().cloned().collect();
    }

    /// Settle, don't simulate (Markus, Dec 15): when notes get a new spot, they glide there once
    /// and stop. Nothing moves on its own. Skipped when the system asks for reduced motion.
    fn settle(&self) {
        if self.reduce_motion {
            return;
        }
        toggle(&self.notes_layer, "settle", true);
        let layer = self.notes_layer.clone();
        after(460.0, move || toggle(&layer, "settle", false));
    }

    fn set_mode(&mut self, m: ViewMode) {
        self.close_note();
        if m == self.mode {
            return;
        }
        if self.mode == ViewMode::Free {
            self.free_view = Some(self.view);
        }
        self.mode = m;
        if let Some(db) = &self.db {
            store::set_meta(db, "mode", &JsValue::from_str(if m == ViewMode::Days { "days" } else { "free" }));
        }
        toggle(&self.notes_layer, "days", m == ViewMode::Days);
        self.settle();
        self.redraw_notes();
        match m {
            ViewMode::Days => {
                self.go_home();
                self.announce("Days: today on the right, earlier days to the left");
            }
            ViewMode::Free => {
                let v = self.free_view.unwrap_or(View { k: 0.5, x: inner_w() / 2.0, y: inner_h() / 2.0 });
                self.animate_view(v);
                self.announce("Sky: every node as a star");
            }
        }
    }

    /// A spot near `p` that isn't on top of another note (30 px apart on screen). Free view only.
    fn free_spot(&self, p: Pt) -> Pt {
        self.nudge(p, None)
    }

    fn nudge(&self, p: Pt, skip: Option<&str>) -> Pt {
        let k = self.view.k;
        let mut at = p;
        for _ in 0..8 {
            let near = self.notes.list.iter().filter(|n| Some(n.id.as_str()) != skip).map(|n| Pt::new(n.x, n.y)).find(|q| (*q - at).len() * k < 28.0);
            let Some(q) = near else { break };
            let v = at - q;
            let dir = if v.len() < 0.01 { Pt::new(1.0, 0.0) } else { v * (1.0 / v.len()) };
            at = q + dir * (30.0 / k);
        }
        at
    }

    /* ---------- aspects and fibres ---------- */

    /// Which aspects count and where (learning new ones as Observer's suggestions).
    fn index(&mut self) -> Index {
        let nodes: Vec<(String, Vec<Aspect>)> = self.notes.list.iter().map(|n| (n.id.clone(), n.aspects())).collect();
        let (ix, changed) = self.notes.book.index(&nodes);
        if changed {
            if let (Some(db), Ok(val)) = (&self.db, serde_wasm_bindgen::to_value(&self.notes.book)) {
                store::set_meta(db, "book", &val);
            }
        }
        ix
    }

    fn colour(&self, key: &str) -> &'static str {
        self.notes.book.colour(key)
    }

    /// A cluster's colour: its aspect's colour, or a steady pick from the palette by name.
    fn cluster_colour(&self, key: &str) -> &'static str {
        if self.notes.book.entries.contains_key(key) {
            return self.colour(key);
        }
        let mut m = self.cl_cols.borrow_mut();
        if let Some(c) = m.get(key) {
            return c;
        }
        // Least used colour first (book colours count too), so groups side by side rarely share one.
        let mut used = vec![0usize; aspects::PALETTE.len()];
        for c in m.values().copied().chain(self.notes.book.entries.keys().map(|k| self.colour(k))) {
            if let Some(i) = aspects::PALETTE.iter().position(|p| *p == c) {
                used[i] += 1;
            }
        }
        let h = key.bytes().fold(5381u32, |h, b| h.wrapping_mul(33) ^ b as u32) as usize;
        let n = aspects::PALETTE.len();
        let i = (0..n).map(|j| (h + j) % n).min_by_key(|&i| used[i]).unwrap();
        m.insert(key.to_string(), aspects::PALETTE[i]);
        aspects::PALETTE[i]
    }

    /// The aspects of a node as they show on its chips.
    fn aspect_names(&mut self, id: &str) -> Vec<String> {
        let ix = self.index();
        ix.by_node.get(id).cloned().unwrap_or_default().iter().map(|k| self.aspect_name(k)).collect()
    }

    fn aspect_name(&self, key: &str) -> String {
        self.notes.book.get(key).map(|e| e.name.clone()).unwrap_or_else(|| key.to_string())
    }

    /// The open node's aspects (ones that came back, or that you kept), as chips. Observer's
    /// suggestions are in its quiet gold; ones you kept are ink. A thin line under each is its
    /// fibre's colour. Tap one for its overview.
    fn render_aspects(&mut self, id: &str) {
        let ix = self.index();
        let keys = ix.by_node.get(id).cloned().unwrap_or_default();
        let html: String = keys
            .iter()
            .map(|k| {
                let sug = self.notes.book.get(k).is_some_and(|e| e.state == State::Suggested);
                format!(
                    r#"<button type="button" class="asp{s}" data-asp="{k}" style="--fibre:{c}" aria-label="{n}{t}: open its overview">{n}</button>"#,
                    s = if sug { " sug" } else { "" },
                    t = if sug { ", suggested by Observer" } else { "" },
                    k = esc(k),
                    c = self.colour(k),
                    n = esc(&self.aspect_name(k))
                )
            })
            .collect();
        if let Some((ed, _)) = self.editor.as_ref() {
            if let Some(el) = ed.query_selector(".ne-asp").ok().flatten() {
                el.set_inner_html(&html);
            }
        }
        self.draw_fibres();
    }

    /// Fibres. With an aspect's overview open: one constellation line through its nodes, oldest to
    /// newest. With a node open: a straight line to each node sharing an aspect, one per aspect, in
    /// that aspect's colour, at most 12. Off-screen ends are cut at the edge with a small dot.
    fn draw_fibres(&mut self) {
        let v = self.view;
        let scr = |p: Pt| Pt::new(v.x + p.x * v.k, v.y + p.y * v.k);
        if let Some(key) = self.overview.clone().or_else(|| self.walk.clone()) {
            let mut ids = self.focus_ids(&key);
            ids.retain(|id| self.notes.get(id).is_some());
            // The lit dots are exactly the line's points, each where its node really is (Markus's
            // screenshot, Dec 16: lit dots sat off the line).
            let set: std::collections::HashSet<&String> = ids.iter().collect();
            for (id, b) in &self.dots {
                let on = set.contains(id);
                if b.class_list().contains("in-aspect") != on {
                    toggle(b, "in-aspect", on);
                }
                if on {
                    let q = self.at(id);
                    set_style(b, "left", &format!("{}px", q.x));
                    set_style(b, "top", &format!("{}px", q.y));
                    if self.off.contains(id) {
                        set_style(b, "display", "");
                    }
                }
            }
            for id in &ids {
                self.off.remove(id);
            }
            // The shortest line through its nodes (not by date: no time for now, Markus Dec 15).
            let world: Vec<Pt> = ids.iter().map(|id| self.at(id)).collect();
            let scr_pts: Vec<Pt> = aspects::shortest_path(&world).into_iter().map(|i| scr(world[i])).collect();
            let pts: Vec<String> = scr_pts.iter().map(|p| format!("{:.1},{:.1}", p.x, p.y)).collect();
            let c = self.colour(&key);
            let mut svg = format!(r#"<polyline class="constellation" points="{}" stroke="{c}"/>"#, pts.join(" "));
            for p in &scr_pts {
                svg += &format!(r#"<circle class="star" cx="{:.1}" cy="{:.1}" r="4.5" fill="{c}"/>"#, p.x, p.y);
            }
            self.fibres.set_inner_html(&svg);
            return;
        }
        let Some(id) = self.notes.open.clone() else {
            self.fibres.set_inner_html("");
            return;
        };
        let ix = self.index();
        let nodes: Vec<(String, Pt, Vec<Aspect>)> = self
            .notes
            .list
            .iter()
            .map(|n| {
                let keys = ix.by_node.get(&n.id).cloned().unwrap_or_default();
                (n.id.clone(), self.at(&n.id), keys.into_iter().map(|key| Aspect { name: key.clone(), key, kind: AKind::Person }).collect())
            })
            .collect();
        let list = aspects::fibres(&nodes, &id, None, 12);
        let a = scr(self.at(&id));
        let (w, h, m) = (inner_w(), inner_h(), 12.0);
        let mut per: HashMap<String, usize> = HashMap::new();
        let mut svg = String::new();
        for f in &list {
            let b = scr(self.at(&f.to));
            let count = list.iter().filter(|g| g.to == f.to).count();
            let i = per.entry(f.to.clone()).or_insert(0);
            let off = (*i as f64 - (count as f64 - 1.0) / 2.0) * 4.0;
            *i += 1;
            let d = b - a;
            let len = d.len().max(0.001);
            let n = Pt::new(-d.y / len, d.x / len) * off;
            let (s0, mut e) = (a + n, b + n);
            let inside = |p: Pt| p.x >= m && p.x <= w - m && p.y >= m && p.y <= h - m;
            let mut edge = false;
            if !inside(e) {
                let mut t: f64 = 1.0;
                if e.x < m { t = t.min((m - s0.x) / (e.x - s0.x)); }
                if e.x > w - m { t = t.min((w - m - s0.x) / (e.x - s0.x)); }
                if e.y < m { t = t.min((m - s0.y) / (e.y - s0.y)); }
                if e.y > h - m { t = t.min((h - m - s0.y) / (e.y - s0.y)); }
                e = s0 + (e - s0) * t.clamp(0.0, 1.0);
                edge = true;
            }
            let c = self.colour(&f.key);
            svg += &format!(r#"<line x1="{:.1}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="{c}"/>"#, s0.x, s0.y, e.x, e.y);
            if edge {
                svg += &format!(r#"<circle class="edge" cx="{:.1}" cy="{:.1}" r="4" fill="{c}"/>"#, e.x, e.y);
            }
        }
        self.fibres.set_inner_html(&svg);
    }

    /* ---------- aspect overview (Markus picked 1: everything at once) ---------- */

    /// Tap an aspect: the canvas zooms to fit its nodes, the rest fade, one fibre threads its nodes
    /// oldest to newest (the constellation), and a panel tells you about it: a bottom sheet on a
    /// phone, a wide panel along the bottom on a computer.
    fn open_overview(&mut self, key: &str) {
        let first = self.overview.is_none();
        self.close_note();
        if first && self.pre_view.is_none() {
            self.pre_view = Some(self.view);
        }
        self.overview = Some(key.to_string());
        self.ov_tool = None;
        if self.ov_panel.is_none() {
            let panel = create("section");
            panel.set_id("aspect");
            let _ = panel.set_attribute("role", "dialog");
            let _ = panel.dataset().set("nohold", "1");
            on(&panel, "click", false, None, |e| {
                let el = closest(&e, "[data-do]");
                let Some(el) = el else { return };
                let what = el.get_attribute("data-do").unwrap_or_default();
                let arg = el.get_attribute("data-arg").unwrap_or_default();
                with_app(move |a| a.overview_action(&what, &arg));
            });
            on(&panel, "keydown", false, None, |e| {
                let k: &KeyboardEvent = e.unchecked_ref();
                if k.key() == "Enter" && closest(&e, "input").is_some() {
                    e.prevent_default();
                    with_app(|a| a.overview_action("rename-save", ""));
                }
            });
            wire_sheet(&panel);
            let _ = doc().body().unwrap().append_child(&panel);
            self.ov_panel = Some(panel);
            self.sheet_detent = 1;
            self.render_overview();
            // It rises from below to its peek height, at the same time as the canvas fits the constellation above it.
            let h = self.sheet_h();
            self.sheet_set(h + 24.0);
            self.sheet_spring(0.0, false);
            self.fit_overview();
            if let Some(b) = self.ov_panel.as_ref().and_then(|p| p.query_selector(".ov-x").ok().flatten()) {
                focus_quietly(&b.unchecked_into());
            }
            return;
        }
        self.render_overview();
        self.fit_overview();
        if let Some(b) = self.ov_panel.as_ref().and_then(|p| p.query_selector(".ov-x").ok().flatten()) {
            focus_quietly(&b.unchecked_into());
        }
    }

    fn close_overview(&mut self) {
        if self.overview.take().is_none() {
            return;
        }
        self.walk = None;
        self.focus_set = None;
        self.sheet_gen += 1;
        self.sheet_drag = None;
        if let Some(p) = self.ov_panel.take() {
            p.remove();
        }
        self.ov_tool = None;
        toggle(&self.notes_layer, "aspect-focus", false);
        for b in self.dots.values() {
            toggle(b, "in-aspect", false);
        }
        self.fibres.set_inner_html("");
        if let Some(v) = self.pre_view.take() {
            self.animate_view(v);
        }
    }

    /* ---------- the overview sheet: drag it, it snaps with your speed ---------- */

    /// The bottom sheet on screen: the aspect overview or the open node (never both).
    fn sheet_el(&self) -> Option<HtmlElement> {
        self.ov_panel.clone().or_else(|| self.editor.as_ref().map(|(e, _)| e.clone()))
    }
    fn close_sheet(&mut self) {
        if self.overview.is_some() {
            self.close_overview();
        } else {
            self.close_note();
        }
    }
    fn fit_sheet(&mut self) {
        if self.overview.is_some() {
            self.fit_overview();
        } else {
            self.fit_note();
        }
    }

    /// Fits the open node and the nodes it shares aspects with into the space above its sheet.
    /// Never zooms in; moves only when something would be hidden.
    fn fit_note(&mut self) {
        if self.walk.is_some() {
            return; // walking a constellation: it stays still
        }
        let Some(id) = self.notes.open.clone() else { return };
        let ix = self.index();
        let mine = ix.by_node.get(&id).cloned().unwrap_or_default();
        let mut pts: Vec<Pt> = vec![self.at(&id)];
        for k in &mine {
            for o in ix.nodes_of.get(k).into_iter().flatten() {
                pts.push(self.at(o));
            }
        }
        let (lo, hi) = pts.iter().fold((pts[0], pts[0]), |(l, h), q| (Pt::new(l.x.min(q.x), l.y.min(q.y)), Pt::new(h.x.max(q.x), h.y.max(q.y))));
        let (vw, top) = (inner_w(), self.sheet_top_at(self.sheet_target()));
        let m = 40.0;
        let v = self.view;
        let scr = |p: Pt| Pt::new(v.x + p.x * v.k, v.y + p.y * v.k);
        let (a, b) = (scr(lo), scr(hi));
        if a.x >= m && a.y >= m && b.x <= vw - m && b.y <= top - m {
            return; // all in view already
        }
        let free_h = (top - 8.0).max(120.0);
        let k = ((vw - 2.0 * m) / (hi.x - lo.x).max(1.0)).min((free_h - 2.0 * m) / (hi.y - lo.y).max(1.0)).min(v.k).clamp(0.02, 3.0);
        let c = (lo + hi) * 0.5;
        self.animate_view(View { k, x: vw / 2.0 - c.x * k, y: free_h / 2.0 - c.y * k });
    }

    fn sheet_h(&self) -> f64 {
        self.sheet_el().as_ref().map(|p| p.offset_height() as f64).unwrap_or(0.0)
    }
    /// How far down the peek detent sits: about 42% of the screen shows, or all of it if it's shorter.
    fn sheet_peek(&self) -> f64 {
        (self.sheet_h() - (inner_h() * 0.42).max(240.0)).max(0.0)
    }
    fn sheet_target(&self) -> f64 {
        if self.sheet_detent == 0 { 0.0 } else { self.sheet_peek() }
    }
    fn sheet_set(&mut self, y: f64) {
        self.sheet_y = y;
        if let Some(p) = self.sheet_el().as_ref() {
            set_style(p, "transform", &format!("translateY({y:.1}px)"));
            toggle(p, "full", y < 1.0);
        }
    }
    /// Where the sheet's top edge is (screen y) when it sits at `y`.
    fn sheet_top_at(&self, y: f64) -> f64 {
        let top = self.sheet_el().as_ref().map(|p| p.get_bounding_client_rect().top()).unwrap_or(inner_h());
        top - self.sheet_y + y
    }

    fn sheet_down(&mut self, y: f64, handle: bool) {
        self.sheet_gen += 1; // catch it mid-motion: it stays under the finger
        self.sheet_moved = false;
        self.sheet_drag = Some(SheetDrag { start: y, y0: self.sheet_y, owned: None, handle, trail: vec![(now(), y)] });
    }

    /// Returns true when the sheet took this move (so the page must not scroll).
    fn sheet_move(&mut self, y: f64) -> bool {
        let full = self.sheet_y < 1.0;
        let scroll_top = self.sheet_el().as_ref().map(|p| p.scroll_top()).unwrap_or(0) as f64;
        let h = self.sheet_h();
        let Some(d) = self.sheet_drag.as_mut() else { return false };
        let dy = y - d.start;
        if d.owned.is_none() {
            if dy.abs() < 4.0 {
                return !full; // not decided yet; never let the page scroll a partly open sheet
            }
            d.owned = Some(d.handle || !full || (scroll_top <= 0.0 && dy > 0.0));
        }
        if d.owned != Some(true) {
            return false;
        }
        let t = now();
        d.trail.push((t, y));
        d.trail.retain(|(t0, _)| t - t0 < 120.0);
        let raw = d.y0 + dy;
        // Above fully open it gives a little, like a rubber band.
        let y = if raw < 0.0 { -(1.0 - 1.0 / (-raw * 0.55 / h.max(1.0) + 1.0)) * h * 0.2 } else { raw };
        self.sheet_moved = true;
        self.sheet_set(y);
        true
    }

    fn sheet_up(&mut self) {
        let Some(d) = self.sheet_drag.take() else { return };
        if d.owned != Some(true) {
            return;
        }
        // px per ms, down is positive; a finger that paused before lifting has no speed.
        let v = if d.trail.last().is_some_and(|(t, _)| now() - t < 60.0) { velocity(&d.trail) } else { 0.0 };
        let (y, peek, h) = (self.sheet_y, self.sheet_peek(), self.sheet_h());
        // Where it would coast to: Apple projects the release speed forward (about 0.2 s).
        let proj = y + v * 200.0;
        let close_at = peek + (h - peek) * 0.45;
        if proj > close_at || (v > 0.6 && y > peek - 8.0) {
            self.sheet_spring(v, true);
            return;
        }
        self.sheet_detent = if (proj - 0.0).abs() < (proj - peek).abs() { 0 } else { 1 };
        self.sheet_spring(v, false);
        self.fit_sheet();
    }

    /// Springs the sheet to its detent (or off the bottom to close), starting at the finger's speed.
    fn sheet_spring(&mut self, v0: f64, closing: bool) {
        self.sheet_gen += 1;
        if self.reduce_motion {
            if closing {
                self.close_sheet();
            } else {
                let t = self.sheet_target();
                self.sheet_set(t);
            }
            return;
        }
        fn step(gen: u32, v: f64, last: f64, closing: bool) {
            next_frame(move |_| {
                with_app(move |a| {
                    if a.sheet_gen != gen || a.sheet_el().is_none() {
                        return;
                    }
                    let t = now();
                    let target = if closing { a.sheet_h() + 24.0 } else { a.sheet_target() };
                    // A spring with Apple's sheet feel: 0.4 s response, barely any bounce.
                    let w = std::f64::consts::TAU / 400.0; // per ms
                    let z = if closing { 1.0 } else { 0.86 };
                    let (mut x, mut v) = (a.sheet_y, v);
                    let mut left = (t - last).clamp(1.0, 34.0);
                    while left > 0.0 {
                        let h = left.min(4.0);
                        let acc = -w * w * (x - target) - 2.0 * z * w * v;
                        v += acc * h;
                        x += v * h;
                        left -= h;
                    }
                    if (x - target).abs() < 0.5 && v.abs() < 0.02 {
                        if closing {
                            a.close_sheet();
                        } else {
                            a.sheet_set(target);
                        }
                        return;
                    }
                    a.sheet_set(x);
                    step(gen, v, t, closing);
                })
            });
        }
        step(self.sheet_gen, v0, now(), closing);
    }

    /// Fits the aspect's nodes into the space the panel leaves free.
    fn fit_overview(&mut self) {
        let Some(key) = self.overview.clone() else { return };
        let ids = self.focus_ids(&key);
        toggle(&self.notes_layer, "aspect-focus", true);
        for (id, b) in &self.dots {
            toggle(b, "in-aspect", ids.contains(id));
        }
        if ids.is_empty() {
            self.draw_fibres();
            return;
        }
        // Where the nodes rest, without the room an open card made (it's easing back right now).
        let pts: Vec<Pt> = ids.iter().map(|id| self.at(id) - self.room.get(id).copied().unwrap_or(Pt::ZERO)).collect();
        let (mut lo, mut hi) = (pts[0], pts[0]);
        for q in &pts {
            lo = Pt::new(lo.x.min(q.x), lo.y.min(q.y));
            hi = Pt::new(hi.x.max(q.x), hi.y.max(q.y));
        }
        let (vw, vh) = (inner_w(), inner_h());
        // Where the sheet is going, not where it is mid-motion, so the constellation never ends up under it.
        let top_of_panel = if self.ov_panel.is_some() { self.sheet_top_at(self.sheet_target()) } else { vh };
        let (m, free_h) = (40.0, (top_of_panel - 8.0).max(120.0));
        let k = ((vw - 2.0 * m) / (hi.x - lo.x).max(1.0)).min((free_h - 2.0 * m) / (hi.y - lo.y).max(1.0)).clamp(0.02, 2.0);
        let c = (lo + hi) * 0.5;
        self.animate_view(View { k, x: vw / 2.0 - c.x * k, y: free_h / 2.0 - c.y * k });
        self.draw_fibres();
    }

    fn render_overview(&mut self) {
        let Some(key) = self.overview.clone() else { return };
        let ix = self.index();
        let Some(e) = self.notes.book.get(&key).cloned() else { return };
        let mut ids = ix.nodes_of.get(&key).cloned().unwrap_or_default();
        ids.sort();
        // No dates, counts or "how often" here for now (Markus, Dec 15). Kept in research/dropped/days-view-rust.
        let c = self.colour(&key);
        // Often with: aspects sharing the most nodes with this one.
        let mut with: Vec<(usize, String)> = ix
            .nodes_of
            .iter()
            .filter(|(k, _)| **k != key)
            .map(|(k, v)| (v.iter().filter(|id| ids.contains(id)).count(), k.clone()))
            .filter(|(n, _)| *n > 0)
            .collect();
        with.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let with_html: String = with
            .iter()
            .take(4)
            .map(|(_, k)| format!(r#"<button type="button" class="asp" data-do="open" data-arg="{k}" style="--fibre:{c}">{n}</button>"#, k = esc(k), c = self.colour(k), n = esc(&self.aspect_name(k))))
            .collect();
        // Observer's summary: Claude's when it has one for these nodes, else a plain line from the facts.
        let texts: Vec<String> = ids.iter().take(12).filter_map(|id| self.notes.get(id)).map(|n| n.text.clone()).collect();
        let sig = texts.join("\u{1}");
        let summary = match self.summaries.get(&key) {
            Some((s, t)) if *s == sig => t.clone(),
            _ => {
                self.ask_summary(&key, &e.name, e.kind.label(), texts, sig);
                match with.first() {
                    Some((_, k)) => format!("{} shows up together with {}.", e.name, self.aspect_name(k)),
                    None => format!("{} is a {} in your nodes.", e.name, e.kind.label().to_lowercase()),
                }
            }
        };
        let suggested = e.state == State::Suggested;
        let tool = match self.ov_tool {
            Some("rename") => format!(
                r#"<div class="ov-tool"><input type="text" class="ov-in" value="{}" aria-label="New name" enterkeyhint="done"><button type="button" class="ov-btn pri" data-do="rename-save">Save</button></div>"#,
                esc(&e.name)
            ),
            Some("merge") => {
                let others: String = ix
                    .nodes_of
                    .keys()
                    .filter(|k| **k != key)
                    .map(|k| format!(r#"<button type="button" class="asp" data-do="merge-into" data-arg="{k}" style="--fibre:{c}">{n}</button>"#, k = esc(k), c = self.colour(k), n = esc(&self.aspect_name(k))))
                    .collect();
                format!(r#"<div class="ov-tool col"><div class="ov-h">Merge {} into</div><div class="ov-chips">{}</div></div>"#, esc(&e.name), if others.is_empty() { "<span class=\"ov-none\">No other aspects yet</span>".to_string() } else { others })
            }
            Some("colour") => {
                let sw: String = aspects::PALETTE
                    .iter()
                    .enumerate()
                    .map(|(i, p)| format!(r#"<button type="button" class="ov-sw" data-do="colour-set" data-arg="{i}" style="background:{p}" aria-label="Colour {}"{}></button>"#, i + 1, if e.colour % aspects::PALETTE.len() == i { r#" aria-pressed="true""# } else { "" }))
                    .collect();
                format!(r#"<div class="ov-tool"><div class="ov-sws">{sw}</div></div>"#)
            }
            _ => String::new(),
        };
        let act = |what: &str, icon: &str, label: &str| {
            let on = self.ov_tool == Some(match what { "rename" => "rename", "merge" => "merge", "colour" => "colour", _ => "" });
            format!(r#"<button type="button" class="ov-act" data-do="{what}" aria-pressed="{on}">{}<span>{label}</span></button>"#, icons::ico(icon, 20.0))
        };
        let html = format!(
            r#"<div class="ov-grab" aria-hidden="true"></div>
<div class="ov-a">
  <div class="ov-head"><div class="ov-title"><h2>{name}<i style="background:{c}"></i></h2><div class="ov-meta">{kico}<span>{kind}</span></div></div><button type="button" class="ov-x" data-do="close" aria-label="Close">{x}</button></div>
  {sug}
  <p class="ov-sum">{spark}<span>{summary}</span></p>
</div>
<div class="ov-c"><div class="ov-h">Together with</div><div class="ov-chips">{with}</div></div>
<div class="ov-d"><div class="ov-acts">{a1}{a2}{a3}{a4}</div>{tool}</div>"#,
            name = esc(&e.name),
            kico = icons::ico(e.kind.icon(), 14.0),
            kind = e.kind.label(),
            x = icons::ico("x", 18.0),
            sug = if suggested {
                format!(r#"<div class="ov-sug">{}<span>Observer suggested this aspect</span><button type="button" class="ov-btn" data-do="keep">Keep</button></div>"#, icons::ico("sparkles", 14.0))
            } else {
                String::new()
            },
            spark = icons::ico("sparkles", 16.0),
            summary = esc(&summary),
            with = if with_html.is_empty() { r#"<span class="ov-none">Nothing yet</span>"#.to_string() } else { with_html },
            a1 = act("rename", "pen-line", "Rename"),
            a2 = act("merge", "merge", "Merge"),
            a3 = act("colour", "palette", "Colour"),
            a4 = act("remove", "trash-2", "Remove"),
        );
        if let Some(p) = self.ov_panel.as_ref() {
            let _ = p.set_attribute("aria-label", &format!("Aspect: {}", e.name));
            p.set_inner_html(&html);
            if self.ov_tool == Some("rename") {
                if let Some(i) = p.query_selector(".ov-in").ok().flatten() {
                    let i: web_sys::HtmlInputElement = i.unchecked_into();
                    focus_quietly(&i);
                    i.select();
                }
            }
        }
    }

    fn ask_summary(&mut self, key: &str, name: &str, kind: &str, texts: Vec<String>, sig: String) {
        let win: JsValue = window().into();
        let Some(f) = js_sys::Reflect::get(&win, &"observerSummary".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
        // Mark it asked, so a redraw doesn't ask again while waiting.
        let fallback = self.summaries.get(key).map(|(_, t)| t.clone());
        self.summaries.insert(key.to_string(), (sig.clone(), fallback.unwrap_or_default()));
        let arr = js_sys::Array::new();
        for t in &texts {
            arr.push(&JsValue::from_str(t));
        }
        let Ok(p) = f.call3(&JsValue::NULL, &JsValue::from_str(name), &JsValue::from_str(&kind.to_lowercase()), &arr) else { return };
        let Some(then) = js_sys::Reflect::get(&p, &"then".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) else { return };
        let key1 = key.to_string();
        let done = Closure::once_into_js(move |v: JsValue| {
            with_app(move |a| {
                match v.as_string() {
                    Some(t) if !t.trim().is_empty() => {
                        a.summaries.insert(key1.clone(), (sig, t));
                        if a.overview.as_deref() == Some(key1.as_str()) {
                            a.render_overview();
                        }
                    }
                    _ => {
                        a.summaries.remove(&key1); // no answer: keep Observer's own line
                        a.summaries.insert(key1.clone(), (String::from("\u{0}none"), String::new()));
                    }
                }
            })
        });
        let _ = then.call1(&p, &done);
    }

    /// The panel's buttons. Every change to an aspect is one undo step.
    fn overview_action(&mut self, what: &str, arg: &str) {
        let Some(key) = self.overview.clone() else { return };
        let tool = |t: &'static str, cur: Option<&'static str>| if cur == Some(t) { None } else { Some(t) };
        match what {
            "close" => return self.close_overview(),
            "open" => return self.open_overview(arg),
            "rename" => self.ov_tool = tool("rename", self.ov_tool),
            "merge" => self.ov_tool = tool("merge", self.ov_tool),
            "colour" => self.ov_tool = tool("colour", self.ov_tool),
            _ => {
                let before = self.notes.snap();
                let mut reopen: Option<String> = None;
                match what {
                    "keep" => self.notes.book.keep(&key),
                    "rename-save" => {
                        let v = self.ov_panel.as_ref().and_then(|p| p.query_selector(".ov-in").ok().flatten()).map(|i| i.unchecked_into::<web_sys::HtmlInputElement>().value()).unwrap_or_default();
                        self.notes.book.rename(&key, &v);
                        self.ov_tool = None;
                    }
                    "colour-set" => {
                        self.notes.book.recolour(&key, arg.parse().unwrap_or(0));
                    }
                    "merge-into" => {
                        self.notes.book.merge(&key, arg);
                        reopen = Some(arg.to_string());
                    }
                    "remove" => self.notes.book.remove(&key),
                    _ => return,
                }
                self.step(before, "aspect");
                self.persist();
                if what == "remove" {
                    self.announce("Aspect removed. Undo brings it back.");
                    return self.close_overview();
                }
                if let Some(k) = reopen {
                    self.announce("Merged");
                    return self.open_overview(&k);
                }
            }
        }
        self.render_overview();
        self.draw_fibres();
    }

    /* ---------- gravity ---------- */

    /// Starts gravity (or picks it up again with fresh links) after anything changed. Shared aspects
    /// pull nodes together; it drifts, glides to rest, then saves. Reduce Motion: jump to rest.
    fn kick_gravity(&mut self) {
        self.kick_gravity_with(false);
    }

    /// `force`: you moved something by hand, so the others answer even if no link changed.
    fn kick_gravity_with(&mut self, force: bool) {
        let ix = self.index();
        let list: Vec<(String, f64)> = self.notes.list.iter().map(|n| (n.id.clone(), 1.0 + ix.by_node.get(&n.id).map_or(0, |v| v.len()) as f64)).collect();
        let keys: Vec<Vec<String>> = list.iter().map(|(id, _)| ix.by_node.get(id).cloned().unwrap_or_default()).collect();
        self.grav_links = gravity::links_from(&keys);
        self.grav_main = keys
            .iter()
            .map(|ks| ks.iter().max_by_key(|k| (ix.nodes_of.get(*k).map_or(0, |v| v.len()), std::cmp::Reverse((*k).clone()))).cloned())
            .collect();
        // Nodes mostly about the same thing hold together tighter, so clusters (and their shapes
        // when zoomed out) separate cleanly.
        for l in &mut self.grav_links {
            if self.grav_main[l.a].is_some() && self.grav_main[l.a] == self.grav_main[l.b] {
                l.w *= 4.0;
            }
        }
        // Loose nodes (no shared aspect) all count as one kind, so they cluster into the cloud.
        let mut tied = vec![false; keys.len()];
        for l in &self.grav_links {
            tied[l.a] = true;
            tied[l.b] = true;
        }
        self.grav_loose = tied.iter().map(|t| !t).collect();
        for (m, l) in self.grav_main.iter_mut().zip(&self.grav_loose) {
            if *l {
                *m = Some("\u{0}loose".into());
            }
        }
        self.grav_groups.clear();
        self.grav_mass = list.iter().map(|(_, m)| *m).collect();
        self.grav_ids = list.into_iter().map(|(id, _)| id).collect();
        let pins: Vec<&str> = self.notes.list.iter().filter(|n| n.pinned).map(|n| n.id.as_str()).collect();
        let sig = format!("{:?}|{:?}|{:?}", self.grav_ids, self.grav_links.iter().map(|l| (l.a, l.b, l.w as u32)).collect::<Vec<_>>(), pins);
        if !force && sig == self.grav_sig {
            return; // nothing new to answer to: leave it at rest (or let it finish)
        }
        self.grav_sig = sig;
        self.grav_calm = 0;
        self.grav_alpha = 1.0;
        // The day stream never moves: gravity runs only in the sky (picked up when you switch).
        if self.mode == ViewMode::Days {
            self.grav_sig.clear();
            return;
        }
        if self.grav_links.is_empty() && self.reduce_motion {
            return;
        }
        if self.reduce_motion {
            if self.gravity_paused() {
                return; // picked up again when whatever is open closes (it redraws, which kicks)
            }
            let mut bodies = self.bodies();
            gravity::settle_islands(&mut bodies, &self.grav_links, &self.grav_main, &self.grav_loose, 3000);
            self.apply_bodies(&bodies);
            self.persist();
            return;
        }
        if !self.grav_on {
            self.grav_on = true;
            next_frame(|_| with_app(|a| a.gravity_frame()));
        }
    }

    /// Something is open or held: nodes hold still so nothing moves under you.
    fn gravity_paused(&self) -> bool {
        self.drag.is_some() || self.notes.open.is_some() || !self.room.is_empty() || self.wheel.is_open() || self.overview.is_some() || self.walk.is_some() || self.hist_panel.is_some() || self.prof_panel.is_some()
    }

    /// The nodes as gravity sees them. Pinned nodes and nodes off screen pull, but don't move.
    fn bodies(&self) -> Vec<gravity::Body> {
        let vp = Self::viewport();
        let (lo, hi) = (self.view.to_world(Pt::new(vp.left - 60.0, vp.top - 60.0)), self.view.to_world(Pt::new(vp.left + vp.width + 60.0, vp.top + vp.height + 60.0)));
        self.grav_ids
            .iter()
            .zip(&self.grav_mass)
            .enumerate()
            .map(|(i, (id, &m))| match self.notes.get(id) {
                Some(n) => {
                    let held = self.notes.open.as_deref() == Some(id.as_str()) || self.drag.as_ref().is_some_and(|d| &d.id == id);
                    // Loose nodes keep heading for their cloud even off screen.
                    let loose = self.grav_loose.get(i).copied().unwrap_or(false);
                    // Zooming and panning never change what moves (Markus, Dec 16): only held or pinned nodes stay put.
                    let _ = (loose, lo, hi);
                    let off = held;
                    let mut b = gravity::Body::new(n.x, n.y, m, n.pinned || off);
                    if let Some(&(vx, vy)) = self.grav_vel.get(id) {
                        (b.vx, b.vy) = (vx, vy);
                    }
                    b
                }
                None => gravity::Body::new(0.0, 0.0, 1.0, true),
            })
            .collect()
    }

    fn apply_bodies(&mut self, bodies: &[gravity::Body]) {
        self.apply_bodies_only(bodies);
        if self.overview.is_some() || self.walk.is_some() || self.notes.open.is_some() {
            self.draw_fibres();
        }
    }

    fn apply_bodies_only(&mut self, bodies: &[gravity::Body]) {
        // The sky paints the nodes every frame; the invisible tap targets follow every 10th frame
        // (or always when few). Zoomed far out they wait until you zoom in.
        let hidden = (gravity::melt(self.view.k) >= 0.6 || (self.grav_ids.len() > 60 && self.grav_frames % 10 != 0)) && self.drag.is_none();
        for (id, b) in self.grav_ids.clone().iter().zip(bodies) {
            if b.fixed {
                self.grav_vel.remove(id);
                continue;
            }
            self.grav_vel.insert(id.clone(), (b.vx, b.vy));
            let (x, y) = ((b.x * 10.0).round() / 10.0, (b.y * 10.0).round() / 10.0);
            let Some(n) = self.notes.get_mut(id) else { continue };
            if n.x == x && n.y == y {
                continue;
            }
            (n.x, n.y) = (x, y);
            // Observer's moves aren't yours: keep open "before" snapshots in step, so closing a node
            // or ending a drag doesn't record gravity's drift as a change of yours.
            for snap in [self.edit_before.as_mut(), self.drag.as_mut().map(|d| &mut d.before)].into_iter().flatten() {
                snap.move_node(id, x, y);
            }
            // Fully melted, dots are invisible: skip touching the page; they catch up when you zoom in.
            if hidden {
                self.dots_stale.set(true);
            } else if self.off.contains(id) {
                // off the page: it gets its place when it comes back
            } else if let Some(el) = self.dots.get(id) {
                set_style(el, "left", &format!("{x}px"));
                set_style(el, "top", &format!("{y}px"));
            }
        }
    }

    fn gravity_frame(&mut self) {
        if self.mode == ViewMode::Days {
            self.grav_on = false;
            return;
        }
        if self.gravity_paused() {
            // Ease to a stop instead of freezing (Markus: "too sudden"): forces off, they coast
            // and slow down over a few frames. Then look again shortly; it carries on once closed.
            if !self.grav_vel.is_empty() && !self.reduce_motion {
                let mut bodies = self.bodies();
                let fastest = gravity::step(&mut bodies, &[], 0.0);
                self.apply_bodies(&bodies);
                if fastest > gravity::REST_SPEED {
                    next_frame(|_| with_app(|a| a.gravity_frame()));
                    return;
                }
                self.grav_vel.clear();
            }
            after(300.0, || with_app(|a| a.gravity_frame()));
            return;
        }
        let mut bodies = self.bodies();
        // Clusters keep their distance, like islands, and loose nodes drift to their cloud.
        // Clusters are by aspect (stable, worked out when links change); the cloud's spot moves slowly.
        if self.grav_groups.is_empty() {
            self.grav_groups = gravity::groups_by_key(&self.grav_main);
        }
        if self.grav_frames % 30 == 0 || self.grav_anchor.is_none() {
            self.grav_anchor = gravity::loose_anchor(&bodies, &self.grav_loose);
        }
        if !self.reduce_motion {
            gravity::drift(&mut bodies, js_sys::Date::now());
        }
        let fastest = gravity::step(&mut bodies, &self.grav_links, self.grav_alpha);
        let shifted = gravity::islands(&mut bodies, &self.grav_groups, &self.grav_loose, self.grav_anchor, self.grav_alpha);
        let fastest = fastest.max(shifted);
        self.apply_bodies(&bodies);
        // Zoomed all the way out, drift is under a pixel: every third frame is plenty there.
        if gravity::melt(self.view.k) >= 0.99 && self.grav_frames % 3 != 0 && self.drag.is_none() {
            self.sky_quiet = true;
        } else {
            self.queue_sky();
        }
        // Shapes follow the moving nodes; with many nodes, every third frame is plenty (they move slowly).
        self.grav_frames += 1;
        if gravity::outline(self.view.k) > 0.0 && (self.grav_ids.len() < 80 || self.grav_frames % 5 == 0) {
            self.draw_groups();
        }
        if self.grav_frames % 10 == 0 {
            self.queue_cull();
        }
        self.grav_alpha *= gravity::COOLING;
        // Never still (Markus, Dec 16): it keeps gently moving like Obsidian's graph. Reduce Motion
        // still lets it come to rest. Saved now and then while it moves, never as a history step.
        if !self.reduce_motion {
            self.grav_alpha = self.grav_alpha.max(gravity::ALIVE);
            if self.grav_frames % 300 == 0 {
                self.persist();
            }
            next_frame(|_| with_app(|a| a.gravity_frame()));
            return;
        }
        self.grav_calm = if gravity::at_rest(fastest, self.grav_alpha) { self.grav_calm + 1 } else { 0 };
        if self.grav_calm >= 3 {
            self.grav_on = false;
            self.grav_vel.clear();
            self.persist(); // where it rested; not a history step (Observer moved it, not you)
            return;
        }
        next_frame(|_| with_app(|a| a.gravity_frame()));
    }

    /// Sample nodes (canvas wheel slot 3): about 30 nodes around the middle of the screen, one undo step.
    fn add_samples(&mut self) {
        let before = self.notes.snap();
        let vp = Self::viewport();
        let centre = self.view.to_world(Pt::new(vp.left + vp.width / 2.0, vp.top + vp.height / 2.0));
        let n = self.notes.add_samples(std::iter::repeat_with(Self::uid), centre, js_sys::Date::now());
        self.step(before, "samples");
        // Zoom out so they all fit (they spread about 450 px around the middle).
        let k = (vp.width.min(vp.height) / 800.0).clamp(0.2, 1.0);
        let to = View { k, x: vp.left + vp.width / 2.0 - centre.x * k, y: vp.top + vp.height / 2.0 - centre.y * k };
        self.redraw_notes();
        if self.mode == ViewMode::Days {
            self.go_home();
        } else {
            self.animate_view(to);
        }
        self.persist();
        self.announce(&format!("{n} sample nodes added. Undo takes them away."));
    }

    /// Stress test: 400 one-line jots in one undo step, zoomed out to see them all.
    fn add_jots(&mut self) {
        let before = self.notes.snap();
        let vp = Self::viewport();
        let centre = self.view.to_world(Pt::new(vp.left + vp.width / 2.0, vp.top + vp.height / 2.0));
        let n = self.notes.add_jots(std::iter::repeat_with(Self::uid), 400, centre, js_sys::Date::now());
        self.step(before, "jots");
        let k = (vp.width.min(vp.height) / 1800.0).clamp(observer_core::view::MIN_ZOOM, 1.0);
        let to = View { k, x: vp.left + vp.width / 2.0 - centre.x * k, y: vp.top + vp.height / 2.0 - centre.y * k };
        self.redraw_notes();
        if self.mode == ViewMode::Days {
            self.go_home();
        } else {
            self.animate_view(to);
        }
        self.persist();
        self.announce(&format!("{n} nodes added. Undo takes them away."));
    }

    /* ---------- history ---------- */

    /// Records one step (if it changed anything) and saves the history.
    fn step(&mut self, before: Snap, what: &str) {
        if before == self.notes.snap() {
            return;
        }
        self.hist.record(before, what, js_sys::Date::now());
        self.save_history();
    }

    fn save_history(&mut self) {
        cancel(self.hist_timer);
        self.hist_timer = after(600.0, || {
            with_app(|a| {
                a.hist_timer = 0;
                if let (Some(db), Ok(val)) = (&a.db, serde_wasm_bindgen::to_value(&a.hist)) {
                    store::set_meta(db, "history", &val);
                }
            })
        });
        if self.hist_panel.is_some() {
            self.render_history();
        }
    }

    /// The history list (slot 4 on the canvas wheel): every change, newest first. Tap one to go
    /// back to just after it; steps after it stay, dimmed, until you change something new.

    /* ---------- your profile (wheel slot 5) ---------- */

    /// Your profile (Markus picked look 4, Dec 15). Until you say you're done, it is one question at
    /// a time and almost nothing else: your name first, then the questions of six areas. Area icons on
    /// top fill their ring as you answer and jump to that area; Back goes to the last question, Skip
    /// leaves one for later. "Done for now" (or the last answer) shows your profile; tap any answer
    /// to change it, and edit each area's questions (reword, add, remove). On this device only;
    /// every change is undoable.
    fn open_profile(&mut self) {
        self.close_note();
        self.close_overview();
        self.close_history();
        if self.prof_panel.is_none() {
            let panel = create("section");
            panel.set_id("profile");
            let _ = panel.set_attribute("role", "dialog");
            let _ = panel.set_attribute("aria-modal", "true");
            let _ = panel.set_attribute("aria-label", "Your profile");
            let _ = panel.dataset().set("nohold", "1");
            on(&panel, "click", false, None, |e| {
                let t: Element = e.target().unwrap().unchecked_into();
                if t.id() == "profile" {
                    with_app(|a| a.close_profile()); // the dimmed canvas around the card
                    return;
                }
                if let Some(b) = closest(&e, "[data-do]") {
                    let what = b.get_attribute("data-do").unwrap_or_default();
                    let arg = b.get_attribute("data-arg").unwrap_or_default();
                    with_app(move |a| a.profile_do(&what, &arg));
                } else if let Some(b) = closest(&e, "[data-step]") {
                    let n: usize = b.get_attribute("data-step").and_then(|v| v.parse().ok()).unwrap_or(0);
                    with_app(move |a| a.profile_go(Some(n)));
                }
            });
            on(&panel, "keydown", false, None, |e| {
                let k: KeyboardEvent = e.clone().unchecked_into();
                if k.key() != "Enter" {
                    return;
                }
                if closest(&e, ".pf-in").is_some() {
                    e.prevent_default();
                    with_app(|a| a.profile_do("name-save", ""));
                } else if let Some(i) = closest(&e, ".pf-new") {
                    e.prevent_default();
                    let area = i.get_attribute("data-arg").unwrap_or_default();
                    with_app(move |a| a.profile_do("q-add", &area));
                } else if closest(&e, ".pf-qedit").is_some() {
                    e.prevent_default();
                    let el: HtmlElement = e.target().unwrap().unchecked_into();
                    let _ = el.blur(); // saves (focusout)
                } else if closest(&e, ".pf-qin").is_some() && (k.ctrl_key() || k.meta_key() || closest(&e, "input").is_some()) {
                    e.prevent_default();
                    with_app(|a| a.profile_do("next", ""));
                }
            });
            on(&panel, "focusout", false, None, |e| {
                if closest(&e, ".pf-in").is_some() {
                    with_app(|a| {
                        if a.prof_naming {
                            a.profile_do("name-save", "");
                        }
                    });
                } else if let Some(i) = closest(&e, ".pf-qedit") {
                    let id = i.get_attribute("data-arg").unwrap_or_default();
                    let v = js_sys::Reflect::get(&i, &"value".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
                    with_app(move |a| a.reword_question(&id, &v));
                }
            });
            let _ = doc().body().unwrap().append_child(&panel);
            self.prof_panel = Some(panel);
        }
        self.notes.profile.ensure_questions();
        let p = &self.notes.profile;
        self.prof_step = if p.done {
            None
        } else if p.name.is_empty() {
            Some(0)
        } else {
            p.first_open().map(|i| i + 1).or(if p.total() > 0 { Some(1) } else { None })
        };
        self.prof_naming = false;
        self.prof_edit = None;
        self.render_profile();
    }

    fn close_profile(&mut self) {
        self.save_profile_step();
        if let Some(p) = self.prof_panel.take() {
            p.remove();
        }
        self.prof_naming = false;
        self.prof_step = None;
        self.prof_edit = None;
    }

    /// Keeps what you typed on the question screen (moving on, going back, jumping, closing).
    fn save_profile_step(&mut self) {
        let (Some(panel), Some(step)) = (self.prof_panel.clone(), self.prof_step) else { return };
        let Some(el) = panel.query_selector(".pf-qin").ok().flatten() else { return };
        let v = js_sys::Reflect::get(&el, &"value".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
        let before = self.notes.snap();
        if step == 0 {
            if !v.trim().is_empty() {
                self.notes.profile.set_name(&v);
            }
        } else if let Some(id) = self.notes.profile.questions.get(step - 1).map(|q| q.id.clone()) {
            if !(v.trim().is_empty() && self.notes.profile.state(&id) == QState::Skipped) {
                self.notes.profile.set_answer(&id, &v);
            }
        }
        self.step(before, "profile");
        self.persist();
    }

    /// Show a question (Some(step)) or your profile (None), keeping what you typed.
    fn profile_go(&mut self, to: Option<usize>) {
        self.save_profile_step();
        let last = self.notes.profile.total();
        self.prof_step = to.map(|n| n.min(last));
        self.prof_naming = false;
        self.render_profile();
    }

    fn finish_profile(&mut self) {
        self.save_profile_step();
        let before = self.notes.snap();
        self.notes.profile.done = true;
        self.step(before, "profile");
        self.persist();
        self.prof_step = None;
        self.render_profile();
    }

    fn reword_question(&mut self, id: &str, text: &str) {
        let before = self.notes.snap();
        self.notes.profile.reword(id, text);
        self.step(before, "profile");
        self.persist();
    }

    fn profile_do(&mut self, what: &str, arg: &str) {
        let Some(panel) = self.prof_panel.clone() else { return };
        let last = self.notes.profile.total();
        match what {
            "close" => self.close_profile(),
            "back" => {
                if let Some(n) = self.prof_step {
                    self.profile_go(Some(n.saturating_sub(1)));
                }
            }
            "next" => match self.prof_step {
                Some(n) if n >= last => self.finish_profile(),
                Some(n) => self.profile_go(Some(n + 1)),
                None => {}
            },
            "skip" => {
                let Some(n) = self.prof_step else { return };
                if n >= 1 {
                    if let Some(id) = self.notes.profile.questions.get(n - 1).map(|q| q.id.clone()) {
                        if self.notes.profile.state(&id) != QState::Answered {
                            let before = self.notes.snap();
                            self.notes.profile.skip(&id);
                            self.step(before, "profile");
                            self.persist();
                        }
                    }
                }
                if n >= last {
                    self.finish_profile();
                } else {
                    self.prof_step = Some(n + 1);
                    self.render_profile();
                }
            }
            "finish" => self.finish_profile(),
            "more" => {
                let n = self.notes.profile.first_open().map(|i| i + 1).unwrap_or(1);
                self.profile_go(Some(n));
            }
            "area" => {
                // Jump to that area: its first open question, else its first.
                let Some(area) = profile::Area::parse(arg) else { return };
                let p = &self.notes.profile;
                let idx: Vec<usize> = p.questions.iter().enumerate().filter(|(_, q)| q.area() == area).map(|(i, _)| i).collect();
                let Some(first) = idx.first().copied() else { return };
                let n = idx.iter().copied().find(|i| p.state(&p.questions[*i].id) == QState::Open).unwrap_or(first);
                self.profile_go(Some(n + 1));
            }
            "edit" => {
                let area = profile::Area::parse(arg);
                self.prof_edit = if self.prof_edit == area { None } else { area };
                self.render_profile();
            }
            "q-add" => {
                let Some(area) = profile::Area::parse(arg) else { return };
                let Some(i) = panel.query_selector(&format!(r#".pf-new[data-arg="{}"]"#, area.key())).ok().flatten() else { return };
                let v = js_sys::Reflect::get(&i, &"value".into()).ok().and_then(|v| v.as_string()).unwrap_or_default();
                let before = self.notes.snap();
                if self.notes.profile.add(area, &format!("q{}", Self::uid()), &v).is_some() {
                    self.step(before, "profile");
                    self.persist();
                }
                self.render_profile();
                if let Some(i) = panel.query_selector(&format!(r#".pf-new[data-arg="{}"]"#, area.key())).ok().flatten() {
                    focus_quietly(&i.unchecked_into());
                }
            }
            "q-remove" => {
                let before = self.notes.snap();
                self.notes.profile.remove(arg);
                self.step(before, "profile");
                self.persist();
                self.announce("Question removed. Its answer is kept.");
                self.render_profile();
            }
            "name" => {
                self.prof_naming = true;
                self.render_profile();
                if let Some(i) = panel.query_selector(".pf-in").ok().flatten() {
                    let i: web_sys::HtmlInputElement = i.unchecked_into();
                    focus_quietly(&i);
                    i.select();
                }
            }
            "name-save" => {
                let Some(i) = panel.query_selector(".pf-in").ok().flatten() else { return };
                let v = i.unchecked_into::<web_sys::HtmlInputElement>().value();
                self.prof_naming = false;
                let before = self.notes.snap();
                self.notes.profile.set_name(&v);
                self.step(before, "profile");
                self.persist();
                self.render_profile();
            }
            _ => {}
        }
    }

    /// An area's icon in a ring that fills as you answer its questions.
    fn area_ring(&self, area: profile::Area, size: f64, on: bool) -> String {
        let p = &self.notes.profile;
        let n = p.in_area(area).len();
        let done = p.answered(area);
        let r = size / 2.0 - 2.5;
        let c = std::f64::consts::TAU * r;
        let frac = if n == 0 { 0.0 } else { done as f64 / n as f64 };
        format!(
            r#"<svg class="pf-ring{}" width="{size}" height="{size}" viewBox="0 0 {size} {size}" aria-hidden="true"><circle class="bg" cx="{h}" cy="{h}" r="{r:.1}"/><circle class="fg"{} cx="{h}" cy="{h}" r="{r:.1}" stroke-dasharray="{:.1} {c:.1}" transform="rotate(-90 {h} {h})"/><g transform="translate({o},{o})">{}</g></svg>"#,
            if on { " on" } else { "" },
            if frac > 0.0 { "" } else { r#" visibility="hidden""# },
            c * frac,
            icons::ico(area.icon(), size * 0.42),
            h = size / 2.0,
            o = size * 0.29,
        )
    }

    fn render_profile(&mut self) {
        let Some(panel) = self.prof_panel.clone() else { return };
        self.notes.profile.ensure_questions();
        let last = self.notes.profile.total();
        if self.prof_step.is_some_and(|s| s > last) {
            self.prof_step = Some(last);
        }
        let p = &self.notes.profile;
        let html = match self.prof_step {
            Some(step) => {
                // One question, almost nothing else. On top: the six areas, each ring filling as you answer.
                let cur_area = if step == 0 { None } else { p.questions.get(step - 1).map(|q| q.area()) };
                let mut rings = String::new();
                for a in profile::Area::ALL {
                    let n = p.in_area(a).len();
                    let on = cur_area == Some(a);
                    rings += &format!(
                        r#"<button type="button" class="pf-areab" data-do="area" data-arg="{}" aria-label="{}, {} of {} answered"{}{}>{}</button>"#,
                        a.key(),
                        a.name(),
                        p.answered(a),
                        n,
                        if on { r#" aria-current="step""# } else { "" },
                        if n == 0 { " disabled" } else { "" },
                        self.area_ring(a, 38.0, on)
                    );
                }
                let (ico, label, text, input) = if step == 0 {
                    ("user", "You".to_string(), "What should Observer call you?".to_string(), format!(r#"<input type="text" class="pf-qin" value="{}" aria-labelledby="pf-qt" placeholder="Your name" autocomplete="off" spellcheck="false" enterkeyhint="next">"#, esc(&p.name)))
                } else {
                    let q = &p.questions[step - 1];
                    let (a, n, of) = p.place(&q.id).unwrap_or((q.area(), 0, 1));
                    (a.icon(), format!("{} · {} of {}", a.name(), n + 1, of), q.text.clone(), format!(r#"<textarea class="pf-qin" rows="4" aria-labelledby="pf-qt" placeholder="In your own words">{}</textarea>"#, esc(p.answer(&q.id))))
                };
                format!(
                    r#"<div class="pf-card pf-flow"><div class="pf-bar"><button type="button" class="pf-x" data-do="back" aria-label="Back"{back}>{chev}</button><div class="pf-dots" role="group" aria-label="Areas">{rings}</div><button type="button" class="pf-x" data-do="close" aria-label="Close">{x}</button></div>
<div class="pf-one"><div class="pf-ico">{qico}</div><div class="pf-h">{label}</div><h2 class="pf-big" id="pf-qt">{text}</h2>{input}<div class="pf-row2"><button type="button" class="pf-btn" data-do="skip">{skip_i}Skip</button><button type="button" class="pf-btn pri" data-do="next">{next_i}{next}</button></div>
<button type="button" class="pf-link" data-do="finish">Done for now</button><div class="pf-priv">{lock}Your words. Stays on this device.</div></div></div>"#,
                    back = if step == 0 { " disabled" } else { "" },
                    chev = icons::ico("chevron-left", 20.0),
                    x = icons::ico("x", 18.0),
                    qico = icons::ico(ico, 32.0),
                    label = esc(&label),
                    text = esc(&text),
                    skip_i = icons::ico("skip-forward", 16.0),
                    next_i = icons::ico("check", 16.0),
                    next = if step >= last { "Finish" } else { "Next" },
                    lock = icons::ico("lock", 14.0),
                )
            }
            None => {
                // Your profile: your name, then every area with your answers. Tap one to change it;
                // the pencil edits that area's questions.
                let name_html = if self.prof_naming {
                    format!(r#"<input type="text" class="pf-in" value="{}" aria-label="Your name" placeholder="Your name" autocomplete="off" spellcheck="false" enterkeyhint="done">"#, esc(&p.name))
                } else {
                    let shown = if p.name.is_empty() { r#"<span class="pf-text empty">Your name</span>"#.to_string() } else { format!(r#"<span class="pf-text">{}</span>"#, esc(&p.name)) };
                    format!(r#"<button type="button" class="pf-name" data-do="name" aria-label="Your name: {}. Change it"><span class="pf-scroll">{shown}</span></button>"#, esc(if p.name.is_empty() { "not set" } else { &p.name }))
                };
                let mut areas = String::new();
                for a in profile::Area::ALL {
                    let editing = self.prof_edit == Some(a);
                    areas += &format!(
                        r#"<div class="pf-area-b{}"><div class="pf-ah">{}<b>{}</b></div>"#,
                        if editing { " editing" } else { "" },
                        self.area_ring(a, 30.0, false),
                        a.name(),
                    );
                    for q in p.in_area(a) {
                        let step = p.questions.iter().position(|x| x.id == q.id).unwrap_or(0) + 1;
                        if editing {
                            areas += &format!(
                                r#"<div class="pf-editrow"><input type="text" class="pf-qedit" data-arg="{id}" value="{t}" aria-label="Question"><button type="button" class="pf-del" data-do="q-remove" data-arg="{id}" aria-label="Remove this question">{}</button></div>"#,
                                icons::ico("trash-2", 18.0),
                                id = esc(&q.id),
                                t = esc(&q.text)
                            );
                        } else {
                            let (cls, ans) = match p.state(&q.id) {
                                QState::Answered => ("", esc(p.answer(&q.id))),
                                QState::Skipped => (" none", "Skipped".to_string()),
                                QState::Open => (" none", "Not answered".to_string()),
                            };
                            areas += &format!(r#"<button type="button" class="pf-ansrow{cls}" data-step="{step}"><span class="pf-qs">{}</span><span class="pf-a">{ans}</span></button>"#, esc(&q.text));
                        }
                    }
                    if editing {
                        areas += &format!(
                            r#"<div class="pf-editrow"><input type="text" class="pf-new" data-arg="{k}" placeholder="Add a question" aria-label="New {n} question" enterkeyhint="done"><button type="button" class="pf-del add" data-do="q-add" data-arg="{k}" aria-label="Add">{}</button></div>"#,
                            icons::ico("circle-plus", 18.0),
                            k = a.key(),
                            n = a.name()
                        );
                    }
                    areas += "</div>";
                }
                let left = p.questions.iter().filter(|q| p.state(&q.id) != QState::Answered).count();
                format!(
                    r#"<div class="pf-card"><div class="pf-top"><div class="pf-who"><div class="pf-h">Profile</div>{name_html}<div class="pf-sub">{done} of {last} answered</div></div><button type="button" class="pf-x" data-do="close" aria-label="Close">{x}</button></div>
<div class="pf-areas">{areas}</div>{more}<div class="pf-priv">{lock}Your words. Stays on this device.</div></div>"#,
                    done = p.total_answered(),
                    x = icons::ico("x", 18.0),
                    more = if left > 0 { format!(r#"<button type="button" class="pf-btn" data-do="more">{}Answer the other {left}</button>"#, icons::ico("chevron-right", 16.0)) } else { String::new() },
                    lock = icons::ico("lock", 14.0),
                )
            }
        };
        panel.set_inner_html(&html);
        if self.prof_step.is_some() {
            if let Some(t) = panel.query_selector(".pf-qin").ok().flatten() {
                focus_quietly(&t.unchecked_into());
            }
            return;
        }
        // A name too long for its place glides side to side (with Reduce Motion it wraps instead).
        if let Some(sc) = panel.query_selector(".pf-scroll").ok().flatten() {
            if let Some(t) = sc.query_selector(".pf-text").ok().flatten() {
                let over = t.scroll_width() as f64 - sc.client_width() as f64;
                if over > 1.0 {
                    let b: HtmlElement = panel.query_selector(".pf-name").ok().flatten().unwrap().unchecked_into();
                    if self.reduce_motion {
                        toggle(&b, "wrap", true);
                    } else {
                        toggle(&b, "long", true);
                        set_style(&b, "--pf-shift", &format!("{:.0}px", -over));
                        set_style(&b, "--pf-dur", &format!("{:.1}s", 2.0 + over / 40.0));
                    }
                }
            }
        }
        if self.prof_edit.is_none() {
            if let Some(b) = panel.query_selector(".pf-x").ok().flatten() {
                focus_quietly(&b.unchecked_into());
            }
        }
    }

    fn open_history(&mut self) {
        self.close_history();
        let panel = create("div");
        panel.set_id("history");
        let _ = panel.set_attribute("role", "dialog");
        let _ = panel.set_attribute("aria-label", "History");
        let _ = panel.dataset().set("nohold", "1");
        on(&panel, "click", false, None, |e| {
            if closest(&e, ".hx").is_some() {
                with_app(|a| a.close_history());
                return;
            }
            let Some(b) = closest(&e, "[data-to]") else { return };
            let to: usize = b.get_attribute("data-to").and_then(|v| v.parse().ok()).unwrap_or(0);
            with_app(move |a| a.jump_to(to));
        });
        let _ = doc().body().unwrap().append_child(&panel);
        self.hist_panel = Some(panel);
        self.render_history();
        if let Some(b) = self.hist_panel.as_ref().and_then(|p| p.query_selector("[aria-current]").ok().flatten()) {
            focus_quietly(&b.unchecked_into());
        }
    }

    fn close_history(&mut self) {
        if let Some(p) = self.hist_panel.take() {
            p.remove();
        }
    }

    fn render_history(&self) {
        let Some(panel) = self.hist_panel.as_ref() else { return };
        let now = js_sys::Date::now();
        let pos = self.hist.position();
        let entries = self.hist.entries();
        let mut html = format!(
            r#"<div class="hh"><span>History</span><button type="button" class="hx" aria-label="Close">{}</button></div><div class="hl">"#,
            icons::ico("x", 18.0)
        );
        // Newest first. Row i is "just after step i"; row 0 is before any of them.
        for (i, (what, at, done)) in entries.iter().enumerate().rev() {
            let to = i + 1;
            let (ico, words) = step_label(what);
            let cur = if to == pos { r#" aria-current="step""# } else { "" };
            html += &format!(
                r#"<button type="button" class="hrow{}" data-to="{to}"{cur}><i>{}</i><span>{}</span><time>{}</time></button>"#,
                if *done { "" } else { " undone" },
                icons::ico(ico, 18.0),
                esc(words),
                esc(&ago(now, *at))
            );
        }
        let cur = if pos == 0 { r#" aria-current="step""# } else { "" };
        html += &format!(
            r#"<button type="button" class="hrow start{}" data-to="0"{cur}><i>{}</i><span>{}</span><time></time></button></div>"#,
            "",
            icons::ico("history", 18.0),
            if entries.is_empty() { "Nothing yet" } else { "Before all of these" }
        );
        panel.set_inner_html(&html);
    }

    fn jump_to(&mut self, to: usize) {
        self.close_note();
        if self.hist.jump(to, &mut self.notes) {
            self.settle();
            self.redraw_notes();
            self.save_history();
            self.announce("History: went to that step");
        }
        self.render_history();
        if let Some(b) = self.hist_panel.as_ref().and_then(|p| p.query_selector("[aria-current]").ok().flatten()) {
            focus_quietly(&b.unchecked_into());
        }
    }

    fn start_drag(&mut self, id: &str, start: Pt) {
        let Some(n) = self.notes.get(id) else { return };
        let grab = self.view.to_world(start) - Pt::new(n.x, n.y);
        if let Some(b) = self.dots.get(id) {
            let _ = b.dataset().set("held", "1"); // so letting go doesn't open it
            toggle(b, "dragging", true);
        }
        self.close_note();
        self.drag = Some(Drag { id: id.to_string(), before: self.notes.snap(), grab, start });
        self.kick_gravity_with(true);
    }

    fn drag_to(&mut self, p: Pt) {
        let Some(d) = self.drag.as_ref() else { return };
        let (id, w) = (d.id.clone(), self.view.to_world(p) - d.grab);
        if let Some(n) = self.notes.get_mut(&id) {
            n.x = w.x;
            n.y = w.y;
        }
        if let Some(b) = self.dots.get(&id) {
            set_style(b, "left", &format!("{}px", w.x));
            set_style(b, "top", &format!("{}px", w.y));
        }
        self.draw_groups();
        self.queue_sky();
    }

    /// Lets go of a dragged note: onto a note makes a group, inside an outline joins it, outside leaves.
    fn end_drag(&mut self, p: Pt) {
        let Some(d) = self.drag.take() else { return };
        if let Some(b) = self.dots.get(&d.id) {
            toggle(b, "dragging", false);
        }
        self.moving = None;
        toggle(&self.notes_layer, "moving", false);
        if let Some(b) = self.dots.get(&d.id) {
            toggle(b, "to-move", false);
        }
        // Barely moved: a tap. Leave it where it was; moving is over.
        if (p - d.start).len() < TAP_SLOP {
            self.notes.restore(d.before);
            self.dot(&d.id);
            self.draw_groups();
            self.no_tap_until = js_sys::Date::now() + 250.0;
            return;
        }
        let at = self.view.to_world(p) - d.grab;
        let k = self.view.k;
        // Groups were removed (Markus, Dec 15): a drag only moves the note.
        let _on_note: Option<String> = self
            .notes
            .list
            .iter()
            .filter(|n| n.id != d.id)
            .map(|n| (n.id.clone(), (Pt::new(n.x, n.y) - at).len() * k))
            .filter(|(_, dist)| *dist <= 14.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id);
        // Which outline it was let go in, before any nudge.
        let (on_note, in_group): (Option<String>, Option<String>) = (None, None);
        // Never on top of another note: slide over until there's room (30 px on screen).
        let at = self.nudge(at, Some(&d.id));
        self.notes.drop_note(&d.id, at, on_note.as_deref(), in_group, Self::uid(), js_sys::Date::now());
        // Where you put it, it stays: Observer's gravity won't pull it away (Unpin lets it go again).
        if let Some(n) = self.notes.get_mut(&d.id) {
            n.pinned = true;
        }
        self.no_tap_until = js_sys::Date::now() + 250.0;
        let what = if on_note.is_some() { "group" } else { "move" };
        self.step(d.before, what);
        self.dot(&d.id);
        self.draw_groups();
        self.persist();
        self.kick_gravity_with(true);
        if on_note.is_some() {
        }
    }

    /// A tap inside an outline zooms to fit it: a group in Free view; a day, month or year in Days.
    fn tap_canvas(&mut self, p: Pt) {
        let w = self.view.to_world(p);
        let (lo, hi) = if self.mode == ViewMode::Days {
            let Some(sh) = self.days.shape_at(w) else { return };
            (Pt::new(sh.x, sh.y), Pt::new(sh.x + sh.w, sh.y + sh.h))
        } else {
            // A tap on an aspect's shape selects it, at any zoom (Markus, Dec 16): its overview opens.
            let pts: Vec<Pt> = self.grav_ids.iter().map(|id| self.at(id)).collect();
            let k = self.view.k;
            let Some(g) = self.grav_groups.clone().into_iter().filter(|g| g.iter().all(|&i| i < pts.len())).find(|g| {
                let reach = gravity::shape_pad(g.len(), k) + 8.0 / k;
                let h = observer_core::groups::hull(&g.iter().map(|&i| pts[i]).collect::<Vec<_>>());
                observer_core::groups::dist_to_hull(w, &h) <= reach
            }) else {
                return;
            };
            if !self.grav_loose.get(g[0]).copied().unwrap_or(false) {
                if let Some(key) = self.grav_main.get(g[0]).cloned().flatten() {
                    self.open_overview(&key);
                    return;
                }
            }
            let (mut lo, mut hi) = (pts[g[0]], pts[g[0]]);
            for &i in &g {
                lo = Pt::new(lo.x.min(pts[i].x), lo.y.min(pts[i].y));
                hi = Pt::new(hi.x.max(pts[i].x), hi.y.max(pts[i].y));
            }
            lo = lo - Pt::new(60.0, 60.0);
            hi = hi + Pt::new(60.0, 60.0);
            (lo, hi)
        };
        let (vw, vh) = (inner_w(), inner_h());
        let pad = if self.mode == ViewMode::Days { 40.0 } else { 140.0 };
        let mut nk = ((vw - pad) / (hi.x - lo.x).max(1.0)).min((vh - pad - 80.0) / (hi.y - lo.y).max(1.0)).clamp(observer_core::view::MIN_ZOOM, 2.5);
        if self.mode != ViewMode::Days {
            nk = nk.max(gravity::MELT_FROM + 0.08).min(1.2); // far enough in that the nodes are back
        }
        let c = (lo + hi) * 0.5;
        self.animate_view(View { k: nk, x: vw / 2.0 - c.x * nk, y: vh / 2.0 - c.y * nk });
    }

    fn cancel_dot_press(&mut self) {
        if let Some(dp) = self.dot_press.take() {
            cancel(dp.timer);
        }
    }
}

/// The local calendar day of a time (days since 1970), in this device's time zone.
/// The hour of the day (0..24, with minutes as a fraction) in local time.
fn local_hour(ms: f64) -> f64 {
    let off = js_sys::Date::new(&JsValue::from_f64(ms)).get_timezone_offset();
    (ms - off * 60_000.0).rem_euclid(86_400_000.0) / 3_600_000.0
}

fn local_day(ms: f64) -> i64 {
    let off = js_sys::Date::new(&JsValue::from_f64(ms)).get_timezone_offset(); // minutes, west is positive
    ((ms - off * 60_000.0) / 86_400_000.0).floor() as i64
}

/// "Just now", "5 min ago", "3 h ago", or the date.
fn ago(now: f64, at: f64) -> String {
    let s = ((now - at) / 1000.0).max(0.0);
    if s < 60.0 {
        "Just now".into()
    } else if s < 3600.0 {
        format!("{} min ago", (s / 60.0).floor())
    } else if s < 86_400.0 {
        format!("{} h ago", (s / 3600.0).floor())
    } else {
        let lang = window().navigator().language().unwrap_or_else(|| "en".into());
        let opts = js_sys::Object::new();
        for (k, v) in [("month", "short"), ("day", "numeric")] {
            let _ = js_sys::Reflect::set(&opts, &k.into(), &v.into());
        }
        js_sys::Date::new(&JsValue::from_f64(at)).to_locale_string(&lang, &opts).into()
    }
}

fn fit(t: &HtmlTextAreaElement) {
    set_style(t, "height", "auto");
    set_style(t, "height", &format!("{}px", t.scroll_height()));
}

/* ---------- wiring events ---------- */

fn pe(e: Event) -> PointerEvent {
    e.unchecked_into()
}

fn wire() {
    let win: web_sys::EventTarget = window().unchecked_into();
    // Middle button pans the canvas: stop the browser's own autoscroll circle.
    on(&win, "mousedown", true, Some(false), |e| {
        let m: &web_sys::MouseEvent = e.unchecked_ref();
        if m.button() == 1 && closest(&e, "#aspect, .note-ed, #history").is_none() {
            e.prevent_default();
        }
    });
    // The overview sheet follows a mouse dragging it anywhere on the page.
    on(&win, "pointermove", false, None, |e| {
        let pe: &PointerEvent = e.unchecked_ref();
        if pe.pointer_type() != "mouse" {
            return;
        }
        let y = client(&e).y;
        if with_app_ret(move |a| a.sheet_move(y)).unwrap_or(false) {
            e.prevent_default();
        }
    });
    on(&win, "pointerup", false, None, |e| {
        let pe: &PointerEvent = e.unchecked_ref();
        if pe.pointer_type() == "mouse" {
            with_app(|a| a.sheet_up());
        }
    });
    let surface = by_id("surface");
    let layer = by_id("wheel");

    // Close the open note when you press anywhere outside it (the press still does what it would).
    on(&win, "pointerdown", true, None, |e| {
        if closest(&e, "#history").is_none() {
            with_app(|a| a.close_history());
        }
        // The aspect window stays until you close it yourself (Markus, Dec 15): ×, Esc or a swipe down.
        if closest(&e, ".note-ed, .note-dot").is_none() {
            with_app(|a| {
                if a.notes.open.is_some() {
                    a.close_note();
                }
            });
        }
    });
    // Esc closes the open note before anything else sees the key.
    on(&win, "keydown", true, None, |e| {
        let k: KeyboardEvent = e.clone().unchecked_into();
        if k.key() == "Escape" {
            with_app(move |a| {
                if a.moving.is_some() && a.drag.is_none() {
                    e.prevent_default();
                    e.stop_propagation();
                    let id = a.moving.take().unwrap_or_default();
                    toggle(&a.notes_layer, "moving", false);
                    if let Some(b) = a.dots.get(&id) {
                        toggle(b, "to-move", false);
                    }
                    a.announce("Move cancelled");
                } else if a.prof_panel.is_some() {
                    e.prevent_default();
                    e.stop_propagation();
                    if a.prof_naming {
                        a.prof_naming = false;
                        a.render_profile();
                    } else if a.prof_edit.is_some() {
                        a.prof_edit = None;
                        a.render_profile();
                    } else {
                        a.close_profile();
                    }
                } else if a.hist_panel.is_some() {
                    e.prevent_default();
                    e.stop_propagation();
                    a.close_history();
                } else if a.overview.is_some() {
                    e.prevent_default();
                    e.stop_propagation();
                    a.close_overview();
                } else if a.notes.open.is_some() {
                    e.prevent_default();
                    e.stop_propagation();
                    a.close_note();
                }
            });
        }
    });

    // Right click on an open wheel closes it (Markus, Dec 15), wherever you click. It runs first and
    // stops the press there, so the same click doesn't open a new wheel. The browser menu stays off.
    on(&win, "pointerdown", true, None, |e| {
        let p = pe(e.clone());
        if p.button() == 2 {
            with_app(move |a| {
                if a.wheel.is_open() {
                    e.prevent_default();
                    e.stop_propagation();
                    a.wheel.close(false);
                    a.run_effects();
                }
            });
        }
    });
    // A right click while another button is held arrives as a pointermove with button 2 (chorded press).
    on(&win, "pointermove", true, None, |e| {
        let p = pe(e.clone());
        if p.button() == 2 && p.buttons() & 2 != 0 {
            with_app(move |a| {
                if a.wheel.is_open() {
                    e.prevent_default();
                    e.stop_propagation();
                    a.wheel.close(false);
                    a.run_effects();
                }
            });
        }
    });
    on(&surface, "pointerdown", false, None, |e| with_app(move |a| a.surface_down(&pe(e))));
    on(&win, "pointermove", false, None, |e| with_app(move |a| a.pointer_move(&pe(e))));
    on(&win, "pointerup", false, None, |e| with_app(move |a| a.pointer_up(&pe(e), false)));
    on(&win, "pointercancel", false, None, |e| with_app(move |a| a.pointer_up(&pe(e), true)));
    on(&win, "contextmenu", false, None, |e| {
        if closest(&e, "input,textarea").is_none() {
            e.prevent_default();
        }
    });
    on(&surface, "wheel", false, Some(false), |e| with_app(move |a| a.zoom(e.unchecked_ref())));
    on(&win, "keydown", false, None, |e| with_app(move |a| a.key(e.unchecked_ref())));
    let toast = by_id("toast");
    on(&toast, "click", false, None, |e| {
        if closest(&e, "button.undo").is_some() {
            with_app(|a| a.undo());
        }
    });

    // On an open wheel.
    on(&layer, "pointerdown", false, None, |e| with_app(move |a| a.wheel_layer_down(&pe(e))));
    on(&layer, "pointermove", false, None, |e| {
        let e = pe(e);
        if e.pointer_type() == "mouse" {
            with_app(move |a| {
                a.wheel.hover(client(&e));
                a.run_effects();
            });
        }
    });
    on(&layer, "focusin", false, None, |e| {
        let i = closest(&e, "button.ic[data-i]").and_then(|b| b.get_attribute("data-i")).and_then(|v| v.parse().ok());
        with_app(move |a| {
            a.wheel.focused(i);
            a.run_effects();
        });
    });
    on(&layer, "click", false, None, |e| {
        let Some(b) = closest(&e, "button") else { return };
        with_app(move |a| {
            if a.wheel.phase != Phase::Resting {
                return; // pointers go through the slice hit-test, not these buttons
            }
            let i = if b.has_attribute("data-back") {
                a.wheel.top().and_then(|f| f.back())
            } else {
                a.wheel.keyboard = true;
                b.get_attribute("data-i").and_then(|v| v.parse().ok())
            };
            if let Some(i) = i {
                a.wheel.choose(i, now());
                a.run_effects();
            }
        });
    });

    let relayout = |_| {
        VP.with(|c| c.set(None));
        set_keyboard_vars();
        with_app(|a| {
            place_aim();
            if a.wheel.is_open() {
                a.wheel.center = App::viewport().wheel_center();
                a.render();
            }
        })
    };
    on(&win, "resize", false, None, relayout);
    place_aim();
    if let Some(vv) = window().visual_viewport() {
        on(&vv, "resize", false, None, relayout);
        on(&vv, "scroll", false, None, |_| {
            VP.with(|c| c.set(None));
            set_keyboard_vars();
        });
    }
    on(&win, "beforeunload", false, None, |_| {
        with_app(|a| {
            if a.save_timer != 0 {
                cancel(a.save_timer);
                a.persist();
            }
            if a.hist_timer != 0 {
                cancel(a.hist_timer);
                if let (Some(db), Ok(val)) = (&a.db, serde_wasm_bindgen::to_value(&a.hist)) {
                    store::set_meta(db, "history", &val);
                }
            }
        })
    });
}

/// The crosshair sits where the wheel opens and where new nodes land (Markus, Dec 15).
fn place_aim() {
    if let Some(el) = doc().get_element_by_id("aim") {
        let c = App::viewport().wheel_center();
        let el: HtmlElement = el.unchecked_into();
        set_style(&el, "left", &format!("{}px", c.x));
        set_style(&el, "top", &format!("{}px", c.y));
    }
}

fn rgba_of(c: [f64; 3], a: f64) -> String {
    sky::rgba(c, a)
}
