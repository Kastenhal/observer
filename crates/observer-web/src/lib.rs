//! Observer in the browser, as workshopped with Markus on Dec 18.
//!
//! "Nodes are loose thoughts; Observer connects loose thoughts."
//!
//! One blank canvas per space. Hold anywhere for the hexagon wheel: New node, Spaces, Find, and
//! Undo and history (two slots free on purpose). Hold a node for its own wheel: Connections, How does
//! this fit (worlds), Link, Trash, Pin. Tap a node to open it as a bottom sheet; tap an aspect node to
//! light up everything that mentions it.
//!
//! The logic lives in `observer-core` (space.rs: spaces, moments, aspects, links, the still layout,
//! Find, versions, undo; wheel.rs: the wheel). This crate draws it with plain HTML, CSS and SVG, feeds it
//! pointer and key events, and saves to IndexedDB on this device only.
//!
//! The pre-workshop prototype (day stream, gravity, groups, profile) is kept in
//! research/dropped/pre-workshop-rust in the project files, and in git history.

mod dom;
mod icons;
mod lucide;
mod store;

use dom::*;
use observer_core::aspects::AKind;
use observer_core::geom::{pt, wedge_d, ANG, DIR_NAMES};
use observer_core::slots::{aspect_slots, build_wheel, main_slots, moment_slots, Action, Cell, Slots};
use observer_core::history;
use observer_core::space::{self, Book, Hist, LinkKind, Moment, SpaceKind, LIFE, SPACE_ICONS};
use observer_core::view::{View, Viewport, MAX_ZOOM, MIN_ZOOM};
use observer_core::wheel::{Effect, KeyOut, Phase, Wheel};
use observer_core::{Pt, FEEL};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, Event, HtmlElement, HtmlInputElement, HtmlTextAreaElement, IdbDatabase, KeyboardEvent, PointerEvent, WheelEvent};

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
        while let Some(job) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
            job(app);
        }
    });
}

fn with_app_ret<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| {
        let Ok(mut guard) = a.try_borrow_mut() else { return None };
        guard.as_mut().map(f)
    })
}

/// Sheets and panels sit on the phone keyboard, not behind it: --kb is how much of the page the
/// keyboard covers at the bottom, --vvh the height still visible, --vvt where that starts.
fn set_keyboard_vars() {
    let Some(vv) = window().visual_viewport() else { return };
    let kb = (inner_h() - vv.height() - vv.offset_top()).max(0.0);
    if let Some(root) = doc().document_element() {
        let root: HtmlElement = root.unchecked_into();
        set_style(&root, "--kb", &format!("{kb:.0}px"));
        set_style(&root, "--vvh", &format!("{:.0}px", vv.height()));
        set_style(&root, "--vvt", &format!("{:.0}px", vv.offset_top()));
    }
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

/// How the undo history was saved before Dec 20 (read once, then converted).
#[derive(serde::Deserialize, Default)]
struct WholeBooks {
    past: Vec<(Book, String, f64)>,
    #[serde(default)]
    future: Vec<(Book, String, f64)>,
}

#[derive(Clone)]
struct Ctx {
    /// The node whose wheel this is, if any.
    note: Option<String>,
    /// The aspect whose wheel this is, if any.
    aspect: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum PressPhase {
    Pending,
    Wheel,
    Pan,
}

struct Press {
    phase: PressPhase,
    start: Pt,
    timer: i32,
    ring_timer: i32,
    view0: View,
}

#[derive(Clone, PartialEq)]
enum Target {
    Moment(String),
    Aspect(String),
}

/// A press on a node: a hold opens its wheel, a tap opens it, a move pans (or moves the open node).
struct DotPress {
    target: Target,
    start: Pt,
    timer: i32,
}

/// The open node being moved by hand (it stays where you let go, pinned).
struct Drag {
    target: Target,
    before: Book,
    grab: Pt,
}

#[derive(Clone, PartialEq)]
enum Sheet {
    /// An open node. `mode`: what the lower part shows.
    Moment { id: String, mode: Mode },
    /// An aspect node: everything that mentions it.
    Aspect(String),
    /// The undo history list.
    History,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// Ideas and aspects; tap an idea to see its links.
    Plain,
    /// Every link (Connections on the node wheel).
    Links,
}

/// What is lit on the canvas; everything else fades.
#[derive(Clone, Default)]
struct Focus {
    ids: HashSet<String>,
    keys: HashSet<String>,
    /// Fibres drawn from here (a moment id, or an aspect key) to the lit ones, with their class.
    from: Option<Target>,
    fibres: Vec<(String, &'static str, String)>,
}

struct Writing {
    id: String,
    before: Book,
    panel: HtmlElement,
    ta: HtmlTextAreaElement,
}

struct FindState {
    panel: HtmlElement,
    input: HtmlInputElement,
    tags: Vec<String>,
    list: bool,
}

struct App {
    surface: HtmlElement,
    world: HtmlElement,
    nodes: HtmlElement,
    lines: Element,
    wheel_el: HtmlElement,
    toast: HtmlElement,
    live: HtmlElement,
    sheet_el: HtmlElement,
    db: Option<IdbDatabase>,
    reduce_motion: bool,

    view: View,
    anim_gen: u32,
    wheel_to: Option<(u32, View)>,
    fling_on: bool,
    trail: Vec<(f64, Pt)>,

    wheel: Wheel,
    ctx: Option<Ctx>,
    closed_ctx: Option<Ctx>,
    levels: Vec<HtmlElement>,
    wheel_pointer: Option<i32>,
    return_focus: Option<HtmlElement>,
    press: Option<Press>,
    ring: Option<HtmlElement>,
    touches: HashMap<i32, Pt>,
    pinch: Option<(f64, Pt, View)>,
    pinch_ids: (i32, i32),
    pinched: bool,
    no_tap_until: f64,

    book: Book,
    hist: Hist,
    /// The saved undo history has been read (it loads just after the first picture).
    hist_loaded: bool,
    /// Undos asked for before it was read.
    undo_waiting: u32,
    loaded: bool,
    els: HashMap<String, HtmlElement>,
    /// The icon each aspect node on the page last got (by aspect key); only draw() writes it.
    painted: HashMap<String, String>,
    /// The lines' markup as last drawn.
    lines_drawn: RefCell<String>,
    /// The counter-zoom (--inv) as last set.
    inv_drawn: RefCell<String>,
    /// The zoomed-out shape: the atoms it was traced from, and its outlines (tracing is the slow part).
    blob: RefCell<(Vec<(Pt, f64)>, Vec<Vec<Pt>>)>,
    /// The zoomed-out shape as last set: which outlines and atoms were on screen, and the markup.
    far_drawn: RefCell<(Vec<usize>, String)>,
    an_els: HashMap<String, HtmlElement>,
    gliding: HashSet<String>,
    dot_press: Option<DotPress>,
    drag: Option<Drag>,
    /// Where things are drawn while they move to where they are (None = drawn where they are).
    shown: Option<HashMap<String, Pt>>,
    /// The one that follows your finger exactly while the rest catch up.
    live_lead: Option<String>,
    sheet: Option<Sheet>,
    seg: Option<usize>,
    /// Which version of a world node the sheet shows (None = the latest).
    ver: Option<usize>,
    revising: bool,
    focus: Option<Focus>,
    writing: Option<Writing>,
    find: Option<FindState>,
    namer: Option<HtmlElement>,
    /// Link picked on this node's wheel: the next node you tap gets linked to it.
    linking: Option<String>,
    sheet_drag: Option<(f64, f64, Vec<(f64, f64)>)>,
    save_timer: i32,
    toast_timer: i32,
    fit_timer: i32,
}

fn reduced() -> bool {
    reduce_motion()
}

fn kind_colour(k: AKind) -> &'static str {
    match k {
        AKind::Person => "var(--k-person)",
        AKind::Place => "var(--k-place)",
        AKind::Thing => "var(--k-thing)",
        AKind::Activity => "var(--k-activity)",
        AKind::Topic => "var(--k-topic)",
    }
}

/// Below this zoom, thoughts hide and the aspects become one organic shape (Markus, Dec 20).
const FAR_ZOOM: f64 = 0.3;
/// How far an aspect's colour reaches inside the zoomed-out shape, in atom radii.
const TINT_REACH: f64 = 1.8;

fn kind_icon(k: AKind) -> &'static str {
    match k {
        AKind::Person => "user",
        AKind::Place => "map-pin",
        AKind::Thing => "box",
        AKind::Activity => "activity",
        AKind::Topic => "hash",
    }
}

fn ico(name: &str, size: f64) -> String {
    icons::ico(name, size)
}

/// A date formatter, made once: building one per call (as toLocaleString does) was the slowest part of drawing.
fn date_format(weekday: &str, long: bool) -> js_sys::Intl::DateTimeFormat {
    let opts = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&opts, &"weekday".into(), &weekday.into());
    if long {
        let _ = js_sys::Reflect::set(&opts, &"day".into(), &"numeric".into());
        let _ = js_sys::Reflect::set(&opts, &"month".into(), &"long".into());
    }
    let _ = js_sys::Reflect::set(&opts, &"hour".into(), &"numeric".into());
    let _ = js_sys::Reflect::set(&opts, &"minute".into(), &"2-digit".into());
    js_sys::Intl::DateTimeFormat::new(&js_sys::Array::new(), &opts)
}

thread_local! {
    static WHEN: (js_sys::Function, js_sys::Function) = (date_format("long", true).format(), date_format("short", false).format());
}

fn format_date(ms: f64, long: bool) -> String {
    WHEN.with(|(l, s)| {
        let f = if long { l } else { s };
        f.call1(&JsValue::NULL, &js_sys::Date::new(&JsValue::from_f64(ms))).ok().and_then(|v| v.as_string()).unwrap_or_default()
    })
}

fn when(ms: f64) -> String {
    format_date(ms, true)
}

fn short_when(ms: f64) -> String {
    format_date(ms, false)
}

fn snippet(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n {
        format!("{}…", t.trim_end())
    } else {
        t
    }
}

fn uid() -> String {
    let t: String = js_sys::Number::from(js_sys::Date::now()).to_string_with_radix(36).map(String::from).unwrap_or_default();
    let r: String = js_sys::Number::from(js_sys::Math::random()).to_string_with_radix(36).map(String::from).unwrap_or_default();
    t + r.get(2..7).unwrap_or("00000")
}

fn svg_el(tag: &str) -> Element {
    doc().create_element_ns(Some("http://www.w3.org/2000/svg"), tag).unwrap()
}

impl App {
    fn new() -> Self {
        let world = by_id("world");
        let lines = svg_el("svg");
        let _ = lines.set_attribute("id", "lines");
        let _ = lines.set_attribute("aria-hidden", "true");
        world.append_child(&lines).unwrap();
        let nodes = create("div");
        nodes.set_id("nodes");
        world.append_child(&nodes).unwrap();
        let rm = reduced();
        let mut wheel = Wheel::new(FEEL);
        wheel.reduce_motion = rm;
        App {
            surface: by_id("surface"),
            world,
            nodes,
            lines,
            wheel_el: by_id("wheel"),
            toast: by_id("toast"),
            live: by_id("live"),
            sheet_el: by_id("sheet"),
            db: None,
            reduce_motion: rm,
            view: View { x: inner_w() / 2.0, y: inner_h() / 2.0, k: 1.0 },
            anim_gen: 0,
            wheel_to: None,
            fling_on: false,
            trail: Vec::new(),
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
            pinch_ids: (-1, -1),
            pinched: false,
            no_tap_until: 0.0,
            book: Book::new(),
            hist: Hist::default(),
            hist_loaded: false,
            undo_waiting: 0,
            loaded: false,
            els: HashMap::new(),
            painted: HashMap::new(),
            lines_drawn: RefCell::new(String::new()),
            inv_drawn: RefCell::new(String::new()),
            blob: RefCell::new((Vec::new(), Vec::new())),
            far_drawn: RefCell::new((Vec::new(), String::new())),
            an_els: HashMap::new(),
            gliding: HashSet::new(),
            dot_press: None,
            drag: None,
            shown: None,
            live_lead: None,
            sheet: None,
            seg: None,
            ver: None,
            revising: false,
            focus: None,
            writing: None,
            find: None,
            namer: None,
            linking: None,
            sheet_drag: None,
            save_timer: 0,
            toast_timer: 0,
            fit_timer: 0,
        }
    }

    fn boot(&mut self) {
        self.apply_look();
        self.apply_view();
        show_first_hint();
        store::open(|res| {
            with_app(move |app| match res {
                Ok(db) => {
                    let db2 = db.clone();
                    app.db = Some(db);
                    let db3 = db2.clone();
                    store::get_meta(&db2, "space-book", move |v| {
                        // Saved as JSON text since Dec 20 (much faster both ways); older saves are objects.
                        let book = match v.as_string() {
                            Some(json) => serde_json::from_str::<Book>(&json).map_err(|e| e.to_string()),
                            None => serde_wasm_bindgen::from_value::<Book>(v).map_err(|e| e.to_string()),
                        };
                        with_app(move |app| match book {
                            Ok(b) if !b.spaces.is_empty() => {
                                app.book = b;
                                // Today's aspect rules apply to what you already wrote.
                                app.book.refresh_anchors();
                                app.book.upgrade_layout();
                                app.loaded = true;
                                app.show_space(true);
                                // Undo history after the first picture: nobody undoes in the first frame.
                                after(0.0, || with_app(|a| a.load_history()));
                            }
                            _ => {
                                // First time in the workshop build: bring the earlier prototype's nodes into Life, then add samples.
                                store::get_meta(&db3, "notes", |v| {
                                    with_app(move |app| {
                                        let old: Vec<space::OldNote> = serde_wasm_bindgen::from_value(v).unwrap_or_default();
                                        app.migrate(old);
                                    })
                                });
                            }
                        })
                    });
                }
                Err(e) => {
                    app.show_toast(&format!("Could not open local storage: {e}"), false);
                    app.migrate(Vec::new());
                }
            })
        });
        let _ = window().navigator().storage().persist();
    }

    /// Read the saved undo history (see observer_core::history), then keep any steps made meanwhile.
    fn load_history(&mut self) {
        let Some(db) = self.db.clone() else { return };
        let db2 = db.clone();
        store::get_prefixed(&db, history::KEY_PREFIX, move |saved| {
            if saved.iter().any(|(k, _)| k == history::INDEX_KEY) {
                return with_app(move |a| a.history_loaded(Hist::load(saved), false));
            }
            // Before Dec 20 the whole history was one value of whole books: bring it over once.
            store::get_meta(&db2, "space-hist", |v| {
                with_app(move |a| {
                    let old = serde_wasm_bindgen::from_value::<WholeBooks>(v).unwrap_or_default();
                    a.history_loaded(Hist::from_whole_books(old.past, old.future), true);
                })
            });
        });
    }

    fn history_loaded(&mut self, saved: Hist, converted: bool) {
        self.hist = Hist::after(saved, std::mem::take(&mut self.hist));
        self.hist_loaded = true;
        if converted {
            if let Some(db) = &self.db {
                store::write_batch(db, &[], &["space-hist".to_string()]);
            }
        }
        self.persist_now();
        for _ in 0..std::mem::take(&mut self.undo_waiting) {
            self.undo();
        }
        if matches!(self.sheet, Some(Sheet::History)) {
            self.render_sheet();
        }
    }

    fn migrate(&mut self, old: Vec<space::OldNote>) {
        let b = Book::from_old_notes(old, js_sys::Date::now());
        self.book = b;
        self.loaded = true;
        // A brand-new book has no saved history to wait for.
        self.hist_loaded = true;
        self.persist_now();
        self.show_space(true);
    }

    fn apply_look(&self) {
        let root: HtmlElement = doc().document_element().unwrap().unchecked_into();
        let s = root.style();
        for (k, v) in [
            ("--w-gap", format!("{}px", FEEL.gap)),
            ("--w-op", "1".into()),
            ("--w-shadow", "0.18".into()),
            ("--w-dim", "0.7".into()),
            ("--w-anim", format!("{}ms", FEEL.open_ms)),
            ("--w-from", "0.92".into()),
            ("--w-grow", "1.04".into()),
            ("--g-blur", "6px".into()),
            ("--g-tint", "30%".into()),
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

    /* ---------- saving and undo ---------- */

    fn step(&mut self, before: Book, what: &str) {
        self.hist.record(before, what, js_sys::Date::now());
        self.persist();
    }

    fn persist(&mut self) {
        if self.save_timer != 0 {
            cancel(self.save_timer);
        }
        self.save_timer = after(300.0, || with_app(|a| a.persist_now()));
    }

    fn persist_now(&mut self) {
        self.save_timer = 0;
        let Some(db) = &self.db else { return };
        let mut put: Vec<(String, JsValue)> = Vec::new();
        if let Ok(json) = serde_json::to_string(&self.book) {
            put.push(("space-book".into(), JsValue::from_str(&json)));
        }
        let mut delete = Vec::new();
        // Until the saved history is in, its step list must not be overwritten by this session's alone.
        if self.hist_loaded {
            let c = self.hist.changes();
            put.extend(c.put.into_iter().map(|(k, v)| (k, JsValue::from_str(&v))));
            delete = c.delete;
        }
        store::write_batch(db, &put, &delete);
    }

    fn undo(&mut self) {
        self.finish_writing();
        if !self.hist_loaded && self.hist.steps().is_empty() {
            // The saved history is still being read (a moment after launch): undo as soon as it is in.
            self.undo_waiting += 1;
            return;
        }
        match self.hist.undo(&mut self.book) {
            Some(w) => {
                self.after_history();
                self.show_toast(&format!("Undone: {w}"), false);
            }
            None => self.show_toast("Nothing to undo", false),
        }
    }

    fn redo(&mut self) {
        self.finish_writing();
        match self.hist.redo(&mut self.book) {
            Some(w) => {
                self.after_history();
                self.show_toast(&format!("Redone: {w}"), false);
            }
            None => self.show_toast("Nothing to redo", false),
        }
    }

    fn after_history(&mut self) {
        if self.book.space(&self.book.current).is_none() {
            self.book.current = LIFE.into();
        }
        if let Some(Sheet::Moment { id, .. }) = &self.sheet {
            if self.book.get(id).is_none() {
                self.close_sheet();
            }
        }
        self.persist();
        self.draw();
        self.render_sheet();
    }

    fn show_toast(&mut self, msg: &str, undo: bool) {
        let btn = if undo { format!(r#"<button type="button" class="undo" aria-label="Undo">{}</button>"#, ico("undo-2", 18.0)) } else { String::new() };
        self.toast.set_inner_html(&format!("<span>{}</span>{btn}", esc(msg)));
        toggle(&self.toast, "on", true);
        self.announce(msg);
        if self.toast_timer != 0 {
            cancel(self.toast_timer);
        }
        self.toast_timer = after(if undo { 5000.0 } else { 1800.0 }, || {
            with_app(|a| {
                toggle(&a.toast, "on", false);
                a.toast_timer = 0;
            })
        });
    }

    /* ---------- the view ---------- */

    fn apply_view(&self) {
        let v = self.view;
        set_style(&self.world, "transform", &format!("translate({:.2}px, {:.2}px) scale({:.4})", v.x, v.y, v.k));
        // Every node reads --inv, so changing it restyles them all: only when the zoom really changed.
        let inv = format!("{:.4}", 1.0 / v.k);
        if *self.inv_drawn.borrow() != inv {
            set_style(&self.world, "--inv", &inv);
            *self.inv_drawn.borrow_mut() = inv;
            // Zoomed out far enough that atoms would crowd: thoughts hide, aspects melt into one shape.
            toggle(&self.world, "far", v.k < FAR_ZOOM);
        }
        self.redraw_far();
    }

    /// Every thought and aspect of this space, by "m:id" / "a:key".
    fn positions(&self) -> HashMap<String, Pt> {
        let here = &self.book.current;
        self.book.in_space(here).map(|m| (format!("m:{}", m.id), m.pos())).chain(self.book.anchors_in(here).map(|a| (format!("a:{}", a.key), a.pos()))).collect()
    }

    fn set_positions(&mut self, pos: &HashMap<String, Pt>) {
        let here = self.book.current.clone();
        for m in self.book.moments.iter_mut().filter(|m| m.space == here) {
            if let Some(p) = pos.get(&format!("m:{}", m.id)) {
                m.x = p.x;
                m.y = p.y;
            }
        }
        for a in self.book.anchors.iter_mut().filter(|a| a.space == here) {
            if let Some(p) = pos.get(&format!("a:{}", a.key)) {
                a.x = p.x;
                a.y = p.y;
            }
        }
    }

    /// Things just changed place (from `prev`): draw them easing over (a critically damped
    /// follow, ~0.12 s), the lead one right under your finger. Reduce Motion: they jump.
    fn live(&mut self, prev: HashMap<String, Pt>) {
        if self.reduce_motion {
            self.draw();
            return;
        }
        if self.shown.is_none() {
            self.shown = Some(prev);
            fn frame(last: f64) {
                next_frame(move |_| {
                    with_app(move |a| {
                        let t = now();
                        if a.live_frame(((t - last) / 1000.0).clamp(0.0, 0.05)) {
                            frame(t);
                        }
                    })
                });
            }
            frame(now());
        }
        self.draw_shown();
    }

    /// One step of the follow; false once everything has arrived.
    fn live_frame(&mut self, dt: f64) -> bool {
        let Some(mut shown) = self.shown.take() else { return false };
        let target = self.positions();
        let k = 1.0 - (-dt / 0.12).exp();
        let mut moving = false;
        shown.retain(|key, _| target.contains_key(key));
        for (key, t) in &target {
            let s = shown.entry(key.clone()).or_insert(*t);
            *s = if self.live_lead.as_ref() == Some(key) { *t } else { *s + (*t - *s) * k };
            if (*t - *s).len() > 0.3 {
                moving = true;
            } else {
                *s = *t;
            }
        }
        if !moving && self.drag.is_none() {
            self.draw();
            return false;
        }
        self.shown = Some(shown);
        self.draw_shown();
        true
    }

    fn draw_shown(&mut self) {
        let Some(shown) = self.shown.clone() else { return self.draw() };
        let truth = self.positions();
        self.set_positions(&shown);
        self.draw();
        self.set_positions(&truth);
    }

    fn animate_view(&mut self, to: View) {
        self.anim_gen += 1;
        if self.reduce_motion {
            self.view = to;
            self.apply_view();
            return;
        }
        let (g, from, t0) = (self.anim_gen, self.view, now());
        // A calm ease-out, close to an Apple spring with no bounce (0.45 s).
        fn frame(g: u32, from: View, to: View, t0: f64) {
            next_frame(move |_| {
                with_app(move |a| {
                    if a.anim_gen != g {
                        return;
                    }
                    let t = ((now() - t0) / 450.0).min(1.0);
                    a.view = from.lerp(&to, t);
                    a.apply_view();
                    if t < 1.0 {
                        frame(g, from, to, t0);
                    }
                })
            });
        }
        frame(g, from, to, t0);
    }

    /// The view that fits these canvas points in the screen area from `top` to `bottom` (px).
    fn fit_view(&self, pts: &[Pt], top: f64, bottom: f64, max_k: f64) -> View {
        let vp = Self::viewport();
        if pts.is_empty() {
            let c = vp.wheel_center();
            return View { x: c.x, y: c.y, k: 1.0 };
        }
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in pts {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        let pad = 48.0;
        let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
        let avail_h = (bottom - top - 2.0 * pad).max(80.0);
        let k = ((vp.width - 2.0 * pad) / w).min(avail_h / h).clamp(0.3, max_k);
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let sy = top + (bottom - top) / 2.0;
        View { x: vp.left + vp.width / 2.0 - cx * k, y: sy - cy * k, k }
    }

    fn fit_all(&mut self, animate: bool) {
        let pts: Vec<Pt> = self.book.in_space(&self.book.current).map(|m| m.pos()).chain(self.book.anchors_in(&self.book.current).map(|a| a.pos())).collect();
        let vp = Self::viewport();
        let v = self.fit_view(&pts, vp.top + 40.0, vp.top + vp.height - 40.0, 1.3);
        if animate {
            self.animate_view(v);
        } else {
            self.view = v;
            self.apply_view();
        }
    }

    /// Show these points above the open sheet, never zooming in past where you are.
    fn fit_above_sheet(&mut self, pts: &[Pt]) {
        if pts.is_empty() {
            return;
        }
        let vp = Self::viewport();
        let sheet_top = if self.sheet.is_some() { self.sheet_el.get_bounding_client_rect().top() } else { vp.top + vp.height };
        let top = if self.find.is_some() { self.find.as_ref().map(|f| f.panel.get_bounding_client_rect().bottom()).unwrap_or(vp.top) } else { vp.top + 8.0 };
        let fits = pts.iter().all(|p| {
            let s = Pt::new(p.x * self.view.k + self.view.x, p.y * self.view.k + self.view.y);
            s.x > vp.left + 24.0 && s.x < vp.left + vp.width - 24.0 && s.y > top + 24.0 && s.y < sheet_top - 24.0
        });
        if fits {
            return;
        }
        let v = self.fit_view(pts, top, sheet_top, self.view.k.max(0.5).min(1.3));
        self.animate_view(v);
    }

    fn fling(&mut self) {
        let Some(&(t1, p1)) = self.trail.last() else { return };
        let Some(&(t0, p0)) = self.trail.iter().find(|(t, _)| t1 - t <= 80.0) else { return };
        if t1 - t0 < 10.0 || self.reduce_motion {
            return;
        }
        let mut v = (p1 - p0) * (1.0 / (t1 - t0));
        if v.len() < 0.3 {
            return;
        }
        self.anim_gen += 1;
        self.fling_on = true;
        let g = self.anim_gen;
        let mut last = now();
        fn frame(g: u32, mut v: Pt, mut last: f64) {
            next_frame(move |_| {
                with_app(move |a| {
                    if a.anim_gen != g {
                        a.fling_on = false;
                        return;
                    }
                    let t = now();
                    let dt = (t - last).min(32.0);
                    last = t;
                    a.view.x += v.x * dt;
                    a.view.y += v.y * dt;
                    a.apply_view();
                    v = v * 0.998f64.powf(dt);
                    if v.len() > 0.02 {
                        frame(g, v, last);
                    } else {
                        a.fling_on = false;
                    }
                })
            });
        }
        let _ = &mut v;
        let _ = &mut last;
        frame(g, v, last);
    }

    fn spring_zoom_back(&mut self) {
        let k = self.view.k;
        let to = k.clamp(MIN_ZOOM, MAX_ZOOM);
        if (to - k).abs() > 1e-6 {
            let v = self.view.zoom_at(self.pinch_center(), to / k);
            self.animate_view(v);
        }
    }
    fn pinch_center(&self) -> Pt {
        let vp = Self::viewport();
        Pt::new(vp.left + vp.width / 2.0, vp.top + vp.height / 2.0)
    }

    /* ---------- drawing the space ---------- */

    /// Draw the current space: moments, aspect nodes, the faint lines between them.
    fn draw(&mut self) {
        let here = self.book.current.clone();
        let ids: HashSet<String> = self.book.in_space(&here).map(|m| m.id.clone()).collect();
        let keys: HashSet<String> = self.book.anchors_in(&here).map(|a| a.key.clone()).collect();
        self.els.retain(|id, el| {
            let keep = ids.contains(id);
            if !keep {
                el.remove();
            }
            keep
        });
        self.an_els.retain(|k, el| {
            let keep = keys.contains(k);
            if !keep {
                el.remove();
            }
            keep
        });
        let an_els = &self.an_els;
        self.painted.retain(|k, _| an_els.contains_key(k));
        let anchors: Vec<space::Anchor> = self.book.anchors_in(&here).cloned().collect();
        let counts: HashMap<String, usize> = self.book.mentions(&here).into_iter().map(|(k, v)| (k, v.len())).collect();
        for a in &anchors {
            let el = match self.an_els.get(&a.key) {
                Some(e) => e.clone(),
                None => {
                    let b = create("button");
                    let _ = b.set_attribute("type", "button");
                    b.set_class_name("an");
                    let _ = b.dataset().set("key", &a.key);
                    if self.loaded && !self.reduce_motion {
                        toggle(&b, "born", true);
                        let b2 = b.clone();
                        after(30.0, move || toggle(&b2, "born", false));
                    }
                    self.nodes.append_child(&b).unwrap();
                    self.an_els.insert(a.key.clone(), b.clone());
                    b
                }
            };
            // The more you mention it, the bigger it is drawn (a landmark).
            let n = counts.get(&a.key).copied().unwrap_or(2);
            let big = format!("{:.2}", 1.0 + ((n.saturating_sub(2)) as f64 * 0.06).min(0.6));
            // Only touch the page where something changed: rewriting 1,000 unchanged nodes was most of a draw.
            set_attr_if(&el, "aria-label", &format!("{}: {}", a.kind.label(), space::shown(&a.name)));
            if self.painted.get(&a.key).map(String::as_str) != Some(kind_icon(a.kind)) {
                el.set_inner_html(&icons::atom(kind_icon(a.kind)));
                self.painted.insert(a.key.clone(), kind_icon(a.kind).into());
            }
            set_style_if(&el, "--c", kind_colour(a.kind));
            set_style_if(&el, "--big", &big);
            set_style_if(&el, "left", &format!("{}px", a.x));
            set_style_if(&el, "top", &format!("{}px", a.y));
        }
        let moments: Vec<Moment> = self.book.in_space(&here).cloned().collect();
        let open = match &self.sheet {
            Some(Sheet::Moment { id, .. }) => Some(id.clone()),
            _ => None,
        };
        for m in &moments {
            let el = match self.els.get(&m.id) {
                Some(e) => e.clone(),
                None => {
                    let b = create("button");
                    let _ = b.set_attribute("type", "button");
                    b.set_class_name("mo");
                    let _ = b.dataset().set("id", &m.id);
                    self.nodes.append_child(&b).unwrap();
                    self.els.insert(m.id.clone(), b.clone());
                    b
                }
            };
            // Not opened yet: a soft pulse of light around the dot, no number (Markus, Dec 20).
            let new = !m.seen && !self.book.segs(m).is_empty();
            toggle(&el, "new", new);
            set_attr_if(&el, "aria-label", &format!("{}{}. {}", if new { "New. " } else { "" }, short_when(m.created), snippet(&m.text, 60)));
            toggle(&el, "pinned", m.pinned);
            toggle(&el, "open", open.as_deref() == Some(m.id.as_str()));
            toggle(&el, "linking", self.linking.as_deref() == Some(m.id.as_str()));
            toggle(&el, "writing", self.writing.as_ref().is_some_and(|w| w.id == m.id));
            if !self.gliding.contains(&m.id) {
                set_style_if(&el, "left", &format!("{}px", m.x));
                set_style_if(&el, "top", &format!("{}px", m.y));
            }
        }
        toggle(&self.surface, "empty", moments.is_empty());
        self.draw_lines();
        self.apply_focus();
    }

    /// What of the zoomed-out shape is on screen: outline indices, then usize::MAX, then atom
    /// indices. Empty when not zoomed out. Cheap, so it runs on every pan frame.
    fn far_visible(&self) -> Vec<usize> {
        if self.view.k >= FAR_ZOOM {
            return Vec::new();
        }
        let (vp, v) = (Self::viewport(), self.view);
        // The screen in canvas units, with a margin so a pan doesn't show an edge before the redraw.
        let pad = vp.width.max(vp.height) * 0.25;
        let lo = Pt::new((vp.left - pad - v.x) / v.k, (vp.top - pad - v.y) / v.k);
        let hi = Pt::new((vp.left + vp.width + pad - v.x) / v.k, (vp.top + vp.height + pad - v.y) / v.k);
        let blob = self.blob.borrow();
        let mut out: Vec<usize> = (0..blob.1.len()).filter(|i| observer_core::blob::on_screen(&blob.1[*i], lo, hi)).collect();
        if out.is_empty() {
            return out;
        }
        out.push(usize::MAX);
        out.extend((0..blob.0.len()).filter(|i| {
            let (c, r) = (blob.0[*i].0, blob.0[*i].1 * TINT_REACH);
            c.x + r >= lo.x && c.x - r <= hi.x && c.y + r >= lo.y && c.y - r <= hi.y
        }));
        out
    }

    /// The zoomed-out shape, only the part on screen: one smooth outline, filled with each aspect's
    /// colour fading out from where it sits, so the colours blend by position inside the shape.
    fn far_markup(&self, visible: &[usize]) -> String {
        let Some(cut) = visible.iter().position(|i| *i == usize::MAX) else { return String::new() };
        let blob = self.blob.borrow();
        let d = observer_core::blob::svg_path(visible[..cut].iter().map(|i| &blob.1[*i]));
        let anchors: Vec<&space::Anchor> = self.book.anchors_in(&self.book.current).collect();
        let mut s = String::from("<defs>");
        for k in [AKind::Person, AKind::Place, AKind::Thing, AKind::Activity, AKind::Topic] {
            s += &format!(
                r#"<radialGradient id="tint-{0}"><stop offset="0" style="stop-color:{1};stop-opacity:.75"/><stop offset="1" style="stop-color:{1};stop-opacity:0"/></radialGradient>"#,
                k.label(),
                kind_colour(k)
            );
        }
        s += &format!(r#"<clipPath id="far-clip"><path d="{d}"/></clipPath></defs><g class="tint" clip-path="url(#far-clip)">"#);
        for i in &visible[cut + 1..] {
            let ((c, r), Some(a)) = (blob.0[*i], anchors.get(*i)) else { continue };
            s += &format!(r#"<circle cx="{}" cy="{}" r="{:.0}" fill="url(#tint-{})"/>"#, c.x, c.y, r * TINT_REACH, a.kind.label());
        }
        s += &format!(r#"</g><path class="blob" d="{d}" vector-effect="non-scaling-stroke"/>"#);
        s
    }

    /// Follow the view with the zoomed-out shape, touching the page only when what is on screen changes.
    fn redraw_far(&self) {
        let vis = self.far_visible();
        if self.far_drawn.borrow().0 == vis {
            return;
        }
        let far = self.far_markup(&vis);
        if let Ok(Some(g)) = self.lines.query_selector(".farg") {
            g.set_inner_html(&far);
        }
        *self.far_drawn.borrow_mut() = (vis, far);
    }

    /// At rest, each aspect's shell rings and one faint spoke from each moment to its home
    /// aspect (see the layout note in core).
    fn draw_lines(&self) {
        let here = &self.book.current;
        let atoms = self.book.atoms(here);
        if self.blob.borrow().0 != atoms {
            let loops = observer_core::blob::outline(&atoms);
            *self.blob.borrow_mut() = (atoms, loops);
        }
        let vis = self.far_visible();
        let far = self.far_markup(&vis);
        let mut s = format!(r#"<g class="farg">{far}</g><g class="base">"#);
        *self.far_drawn.borrow_mut() = (vis, far);
        for (c, r) in self.book.shells(here) {
            s += &format!(r#"<circle class="sh" cx="{}" cy="{}" r="{}" vector-effect="non-scaling-stroke"/>"#, c.x, c.y, r);
        }
        for m in self.book.in_space(here) {
            if self.gliding.contains(&m.id) || self.writing.as_ref().is_some_and(|w| w.id == m.id) {
                continue;
            }
            if let Some(an) = self.book.home_of(m) {
                s += &format!(
                    r#"<line class="ln" x1="{}" y1="{}" x2="{}" y2="{}" vector-effect="non-scaling-stroke"/>"#,
                    m.x, m.y, an.x, an.y
                );
            }
        }
        s += "</g><g class=\"fib\">";
        if let Some(f) = &self.focus {
            let from = match &f.from {
                Some(Target::Moment(id)) => self.book.get(id).filter(|m| &m.space == here).map(|m| m.pos()),
                Some(Target::Aspect(k)) => self.book.anchor(here, k).map(|a| a.pos()),
                None => None,
            };
            if let Some(p) = from {
                for (other, cls, colour) in &f.fibres {
                    let Some(o) = self.book.get(other).filter(|o| &o.space == here) else { continue };
                    s += &format!(
                        r#"<line class="{cls}" style="--c:{colour}" x1="{}" y1="{}" x2="{}" y2="{}" vector-effect="non-scaling-stroke"/>"#,
                        p.x, p.y, o.x, o.y
                    );
                }
            }
        }
        s += "</g>";
        if *self.lines_drawn.borrow() != s {
            self.lines.set_inner_html(&s);
            *self.lines_drawn.borrow_mut() = s;
        }
    }

    fn apply_focus(&self) {
        let on = self.focus.is_some();
        toggle(&self.world, "focus", on);
        let f = self.focus.clone().unwrap_or_default();
        for (id, el) in &self.els {
            toggle(el, "lit", f.ids.contains(id));
        }
        for (k, el) in &self.an_els {
            toggle(el, "lit", f.keys.contains(k));
        }
    }

    fn set_focus(&mut self, f: Option<Focus>) {
        self.focus = f;
        self.draw_lines();
        self.apply_focus();
    }

    /// Show the current space (on load, after a switch): draw, and look where you last looked.
    fn show_space(&mut self, first: bool) {
        self.draw();
        let saved = self.book.here().view;
        match saved {
            Some((x, y, k)) if !first || self.book.in_space(&self.book.current).count() > 0 => {
                self.view = View { x, y, k };
                self.apply_view();
                if first {
                    self.fit_all(false);
                }
            }
            _ => self.fit_all(false),
        }
    }

    fn switch_space(&mut self, id: &str) {
        if self.book.space(id).is_none() {
            return;
        }
        self.finish_writing();
        self.close_sheet();
        self.close_find();
        let v = self.view;
        let cur = self.book.current.clone();
        if let Some(s) = self.book.space_mut(&cur) {
            s.view = Some((v.x, v.y, v.k));
        }
        if cur == id {
            return;
        }
        self.book.current = id.to_string();
        self.persist();
        let name = self.book.here().name.clone();
        let icon = self.book.here().icon.clone();
        let go = |a: &mut App| {
            a.show_space(false);
            if a.book.here().view.is_none() {
                a.fit_all(false);
            }
            toggle(&a.world, "swap", false);
        };
        if self.reduce_motion {
            go(self);
        } else {
            toggle(&self.world, "swap", true);
            after(170.0, move || with_app(move |a| go(a)));
        }
        self.toast.set_inner_html(&format!("{}<span>{}</span>", ico(&icon, 16.0), esc(&name)));
        toggle(&self.toast, "on", true);
        self.announce(&format!("Space: {name}"));
        if self.toast_timer != 0 {
            cancel(self.toast_timer);
        }
        self.toast_timer = after(1200.0, || with_app(|a| toggle(&a.toast, "on", false)));
    }

    /* ---------- the wheel ---------- */

    fn open_wheel(&mut self, p: Pt, slots: &Slots, ctx: Ctx, pointer_type: &str, pointer_id: Option<i32>, resting: bool, keyboard: bool) {
        self.wheel.center = Self::viewport().wheel_center();
        let (def, warnings) = build_wheel(slots, "", None);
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
        self.finish_writing();
        hide_first_hint();
        let spaces: Vec<(String, String)> = self.book.spaces.iter().map(|s| (s.name.clone(), s.icon.clone())).collect();
        let slots = main_slots(&spaces, self.book.here().cause, self.book.has_samples());
        self.open_wheel(p, &slots, Ctx { note: None, aspect: None }, pointer_type, pointer_id, resting, keyboard);
    }

    fn open_moment_wheel(&mut self, id: &str, p: Pt) {
        let Some(m) = self.book.get(id) else { return };
        let slots = moment_slots(m.pinned);
        self.open_wheel(p, &slots, Ctx { note: Some(id.to_string()), aspect: None }, "touch", None, false, false);
    }

    /// Hold on an aspect (Dec 19): Open, Rename, Same as…, Not an aspect, Kind.
    fn open_aspect_wheel(&mut self, key: &str, p: Pt) {
        let here = self.book.current.clone();
        let Some(a) = self.book.anchor(&here, key) else { return };
        let kind = [AKind::Person, AKind::Place, AKind::Activity, AKind::Thing, AKind::Topic].iter().position(|k| *k == a.kind).unwrap_or(0);
        self.open_wheel(p, &aspect_slots(kind), Ctx { note: None, aspect: Some(key.to_string()) }, "touch", None, false, false);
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
                let _ = self.wheel_el.class_list().remove_1("picked");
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
                    // Every wheel action closes the wheel once it runs (Markus, Dec 15).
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
            Action::NewNote => self.new_node(),
            Action::Find => self.open_find(),
            Action::Undo => self.undo(),
            Action::Redo => self.redo(),
            Action::History => self.open_sheet(Sheet::History),
            Action::Space(n) => {
                if let Some(id) = self.book.spaces.get(n as usize).map(|s| s.id.clone()) {
                    self.switch_space(&id);
                }
            }
            Action::NewSpace => self.open_namer(),
            Action::SpaceIcon(icon) => {
                let before = self.book.clone();
                let cur = self.book.current.clone();
                if let Some(s) = self.book.space_mut(&cur) {
                    s.icon = icon.to_string();
                }
                self.step(before, "Space icon");
                let name = self.book.here().name.clone();
                self.toast.set_inner_html(&format!("{}<span>{}</span>", ico(icon, 16.0), esc(&name)));
                toggle(&self.toast, "on", true);
                self.toast_timer = after(1200.0, || with_app(|a| toggle(&a.toast, "on", false)));
            }
            Action::ToggleCause => {
                let before = self.book.clone();
                let cur = self.book.current.clone();
                let on = match self.book.space_mut(&cur) {
                    Some(s) => {
                        s.cause = !s.cause;
                        s.cause
                    }
                    None => return,
                };
                self.step(before, if on { "Cause links on" } else { "Cause links off" });
                self.render_sheet();
                self.show_toast(if on { "Cause links on" } else { "Cause links off" }, false);
            }
            Action::ToggleSamples => {
                let before = self.book.clone();
                let had = self.book.has_samples();
                if had {
                    self.book.remove_samples();
                } else {
                    self.book.add_samples(js_sys::Date::now());
                }
                self.close_sheet();
                self.step(before, if had { "Remove samples" } else { "Add samples" });
                self.draw();
                self.fit_all(true);
                self.show_toast(if had { "Samples removed" } else { "Samples added" }, true);
            }
            Action::Connections => {
                if let Some(id) = ctx.note {
                    self.open_moment(&id, Mode::Links);
                }
            }
            Action::Link => {
                let Some(id) = ctx.note else { return };
                self.close_sheet();
                self.linking = Some(id.clone());
                self.draw();
                self.show_toast("Tap the node to link it to", false);
            }
            Action::Pin => {
                let Some(id) = ctx.note else { return };
                let before = self.book.clone();
                let prev = self.positions();
                let Some(m) = self.book.get_mut(&id) else { return };
                let on = !m.pinned;
                if on {
                    m.pinned = true;
                } else {
                    // Unpinned: it glides back to its shell.
                    self.book.unpin(&id);
                }
                self.step(before, if on { "Pin" } else { "Unpin" });
                self.live_lead = None;
                self.live(prev);
                self.show_toast(if on { "Pinned" } else { "Unpinned" }, false);
            }
            Action::TidyUp => {
                let here = self.book.current.clone();
                let before = self.book.clone();
                self.book.tidy_layout(&here);
                self.step(before, "Tidy up");
                // One calm glide to the new places (none under Reduce Motion).
                if !self.reduce_motion {
                    for el in self.els.values().chain(self.an_els.values()) {
                        toggle(el, "glide", true);
                    }
                    after(760.0, || with_app(|a| {
                        for el in a.els.values().chain(a.an_els.values()) {
                            toggle(el, "glide", false);
                        }
                        a.draw_lines();
                    }));
                }
                self.draw();
                self.fit_all(!self.reduce_motion);
                self.show_toast("Tidied up", true);
            }
            Action::AspectOpen => {
                if let Some(k) = ctx.aspect {
                    self.open_sheet(Sheet::Aspect(k));
                }
            }
            Action::AspectMerge => {
                if let Some(k) = ctx.aspect {
                    self.open_sheet(Sheet::Aspect(k));
                    if let Some(p) = doc().query_selector("#sheet .merge-pick").ok().flatten() {
                        let _ = p.remove_attribute("hidden");
                        p.scroll_into_view();
                    }
                }
            }
            Action::AspectRemove => {
                if let Some(k) = ctx.aspect {
                    let here = self.book.current.clone();
                    let before = self.book.clone();
                    self.book.remove_aspect(&here, &k);
                    self.step(before, "Remove aspect");
                    if matches!(&self.sheet, Some(Sheet::Aspect(o)) if *o == k) {
                        self.close_sheet();
                    }
                    self.draw();
                    self.show_toast("No longer an aspect", true);
                }
            }
            Action::AspectKind(i) => {
                if let Some(k) = ctx.aspect {
                    let kind = [AKind::Person, AKind::Place, AKind::Activity, AKind::Thing, AKind::Topic][(i as usize).min(4)];
                    let here = self.book.current.clone();
                    let before = self.book.clone();
                    self.book.set_aspect_kind(&here, &k, kind);
                    self.step(before, "Aspect kind");
                    self.draw();
                    self.show_toast(&format!("Now a {}", kind.label().to_lowercase()), true);
                }
            }
            Action::AspectRename => {
                if let Some(k) = ctx.aspect {
                    self.open_renamer(&k);
                }
            }
            Action::TrashNote => {
                let Some(id) = ctx.note else { return };
                let before = self.book.clone();
                if self.book.trash(&id) {
                    if matches!(&self.sheet, Some(Sheet::Moment { id: o, .. }) if *o == id) {
                        self.close_sheet();
                    }
                    self.step(before, "Trash");
                    self.draw();
                    self.show_toast("Moved to trash", true);
                }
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
        let lift = |i: usize, extra: f64| {
            let k = 2.0 + extra * 4.0 / 100.0;
            format!("--dx:{:.1}px;--dy:{:.1}px", ANG[i].to_radians().cos() * k, ANG[i].to_radians().sin() * k)
        };
        let el = create("div");
        el.set_class_name(if self.reduce_motion { "lvl" } else { "lvl enter" });
        set_style(&el, "width", &format!("{bx}px"));
        set_style(&el, "height", &format!("{bx}px"));
        let mut panes = String::new();
        let mut svg = format!(r#"<svg viewBox="{} {} {bx} {bx}" width="{bx}" height="{bx}" aria-hidden="true">"#, -half, -half);
        let mut html = String::new();
        for (i, cell) in f.def.cells.iter().enumerate() {
            let shape = wedge_d(i, big_r, r, inset, 0.0, 0.0);
            let pane = |cls: &str| format!(r#"<div class="{cls}" data-i="{i}" style="{};clip-path:path('{}')"></div>"#, lift(i, 0.0), wedge_d(i, big_r, r, inset, half, half));
            match cell {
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
                        ico(icon, size)
                    );
                }
            }
        }
        if let Some(b) = f.back() {
            let p = pt(Pt::new(half, half), ANG[b], (big_r + r) / 2.0 + 2.0);
            html += &format!(r#"<button type="button" role="menuitem" class="ic back" data-back="1" aria-label="Back" style="left:{}px;top:{}px">{}</button>"#, p.x, p.y, ico("Back", 18.0));
        }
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
    }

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

    /* ---------- pointer input on the canvas ---------- */

    fn surface_down(&mut self, e: &PointerEvent) {
        if e.button() == 1 && !self.wheel.is_open() {
            e.prevent_default();
            self.anim_gen += 1;
            let _ = self.surface.set_pointer_capture(e.pointer_id());
            self.press = Some(Press { phase: PressPhase::Pan, start: client(e), timer: 0, ring_timer: 0, view0: self.view });
            toggle(&self.surface, "panning", true);
            return;
        }
        if self.wheel.is_open() || closest(e, "input,textarea,a,select,[data-nohold]").is_some() {
            return;
        }
        let p = client(e);
        self.anim_gen += 1;
        self.trail.clear();
        let caught = std::mem::take(&mut self.fling_on) && self.touches.is_empty();
        if e.pointer_type() == "touch" {
            self.touches.insert(e.pointer_id(), p);
            if self.touches.len() >= 2 {
                e.prevent_default();
                if let Some(pr) = self.press.take() {
                    cancel(pr.timer);
                    cancel(pr.ring_timer);
                }
                self.cancel_dot_press();
                self.hide_ring();
                let me = e.pointer_id();
                let other = self.touches.keys().copied().filter(|&k| k != me).max().unwrap_or(me);
                self.touches.retain(|k, _| *k == me || *k == other);
                self.pinch_ids = (me, other);
                self.pinched = true;
                let pts: Vec<Pt> = [me, other].iter().filter_map(|k| self.touches.get(k)).copied().collect();
                if pts.len() == 2 {
                    self.pinch = Some(((pts[0] - pts[1]).len().max(1.0), (pts[0] + pts[1]) * 0.5, self.view));
                }
                return;
            }
        }
        if caught {
            e.prevent_default();
            let _ = self.surface.set_pointer_capture(e.pointer_id());
            self.press = Some(Press { phase: PressPhase::Pan, start: p, timer: 0, ring_timer: 0, view0: self.view });
            return;
        }
        if let (Some(a), Some(body)) = (active_element(), doc().body()) {
            if a != body {
                let _ = a.blur();
            }
        }
        e.prevent_default();
        let _ = self.surface.set_pointer_capture(e.pointer_id());
        if e.button() != 0 {
            return;
        }
        // On a node: hold for its wheel, tap to open, move to pan.
        let target = closest(e, ".mo").and_then(|b| b.get_attribute("data-id")).map(Target::Moment).or_else(|| closest(e, ".an").and_then(|b| b.get_attribute("data-key")).map(Target::Aspect));
        if let Some(target) = target {
            let timer = match &target {
                Target::Moment(id) => {
                    let id = id.clone();
                    after(FEEL.hold_ms + 120.0, move || {
                        with_app(move |a| {
                            if a.dot_press.as_ref().is_some_and(|d| d.target == Target::Moment(id.clone())) {
                                a.dot_press = None;
                                a.press = None;
                                a.linking = None;
                                a.open_moment_wheel(&id, p);
                            }
                        })
                    })
                }
                Target::Aspect(key) => {
                    let key = key.clone();
                    after(FEEL.hold_ms + 120.0, move || {
                        with_app(move |a| {
                            if a.dot_press.as_ref().is_some_and(|d| d.target == Target::Aspect(key.clone())) {
                                a.dot_press = None;
                                a.press = None;
                                a.linking = None;
                                a.open_aspect_wheel(&key, p);
                            }
                        })
                    })
                }
            };
            self.dot_press = Some(DotPress { target, start: p, timer });
            self.press = Some(Press { phase: PressPhase::Pending, start: p, timer: 0, ring_timer: 0, view0: self.view });
            return;
        }
        let (ptype, pid) = (e.pointer_type(), e.pointer_id());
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

    fn cancel_dot_press(&mut self) {
        if let Some(d) = self.dot_press.take() {
            cancel(d.timer);
        }
    }

    fn pointer_move(&mut self, e: &PointerEvent) {
        let p = client(e);
        if self.wheel.phase == Phase::Gesture && self.wheel_pointer.is_none_or(|id| id == e.pointer_id()) {
            self.wheel.pointer_move(p, now());
            self.run_effects();
        }
        if self.touches.contains_key(&e.pointer_id()) {
            self.touches.insert(e.pointer_id(), p);
            if let Some((d0, mid0, v0)) = self.pinch {
                let pts: Vec<Pt> = [self.pinch_ids.0, self.pinch_ids.1].iter().filter_map(|k| self.touches.get(k)).copied().collect();
                if pts.len() == 2 {
                    let (d, mid) = ((pts[0] - pts[1]).len(), (pts[0] + pts[1]) * 0.5);
                    let raw = v0.k * d / d0;
                    let k = if raw > MAX_ZOOM { MAX_ZOOM * (raw / MAX_ZOOM).powf(0.12) } else if raw < MIN_ZOOM { MIN_ZOOM * (raw / MIN_ZOOM).powf(0.12) } else { raw };
                    let w = v0.to_world(mid0);
                    self.view = View { k, x: mid.x - w.x * k, y: mid.y - w.y * k };
                    self.apply_view();
                }
                return;
            }
        }
        if let Some(dr) = self.drag.as_ref() {
            let w = self.view.to_world(p) - dr.grab;
            let to = Pt::new(w.x.round(), w.y.round());
            let here = self.book.current.clone();
            let prev = self.positions();
            // Each move starts again from the layout before the drag, so whatever made way
            // springs back once you pass (Dec 21: alive while you move, settled when you let go).
            let mut b = dr.before.clone();
            b.current = here.clone();
            let lead = match dr.target.clone() {
                Target::Moment(id) => {
                    if let Some(m) = b.get_mut(&id) {
                        m.x = to.x;
                        m.y = to.y;
                        m.pinned = true;
                    }
                    format!("m:{id}")
                }
                Target::Aspect(key) => {
                    // Its thoughts travel with it; the aspects in its way make room.
                    b.move_anchor(&here, &key, to);
                    b.make_room(&here, &key);
                    format!("a:{key}")
                }
            };
            // Every shell takes its seats again: thoughts turn to face their other aspects. The one
            // in your hand only counts as pinned for that (it doesn't show the pin ring).
            b.reseat(&here);
            if let Target::Moment(id) = &dr.target {
                let was = dr.before.get(id).is_some_and(|m| m.pinned);
                if let Some(m) = b.get_mut(id) {
                    m.pinned = was;
                }
            }
            self.book = b;
            self.live_lead = Some(lead);
            self.live(prev);
            return;
        }
        if let Some(dp) = self.dot_press.as_ref() {
            if (p - dp.start).len() > 8.0 {
                // Press a node or aspect and move straight away: it moves with your finger (Dec 19).
                // Panning starts on empty canvas; holding still opens the wheel.
                let target = dp.target.clone();
                let start = dp.start;
                self.cancel_dot_press();
                let here = self.book.current.clone();
                let pos = match &target {
                    Target::Moment(id) => self.book.get(id).map(|m| m.pos()),
                    Target::Aspect(k) => self.book.anchor(&here, k).map(|a| a.pos()),
                };
                if let Some(pos) = pos {
                    let w0 = self.view.to_world(start);
                    if let Some(el) = match &target { Target::Moment(id) => self.els.get(id), Target::Aspect(k) => self.an_els.get(k) } {
                        toggle(el, "moving", true);
                    }
                    self.drag = Some(Drag { target, before: self.book.clone(), grab: w0 - pos });
                    self.press = None;
                    return;
                }
            }
        }
        let Some(pr) = self.press.as_mut() else { return };
        if pr.phase == PressPhase::Pending && (p - pr.start).len() > FEEL.hold_move {
            cancel(pr.timer);
            cancel(pr.ring_timer);
            pr.phase = PressPhase::Pan;
            pr.view0 = self.view;
            self.anim_gen += 1;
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
                self.apply_view();
            }
        }
    }

    fn pointer_up(&mut self, e: &PointerEvent, cancelled: bool) {
        if cancelled {
            self.wheel.cancel();
            self.run_effects();
        } else if self.wheel.phase == Phase::Gesture && self.wheel_pointer.is_none_or(|id| id == e.pointer_id()) {
            self.wheel.pointer_move(client(e), now());
            self.wheel.release(now());
            self.run_effects();
        }
        self.touches.remove(&e.pointer_id());
        let pinch_finger = e.pointer_id() == self.pinch_ids.0 || e.pointer_id() == self.pinch_ids.1;
        if (self.touches.len() < 2 || pinch_finger) && self.pinch.take().is_some() {
            self.touches.clear();
            self.spring_zoom_back();
        }
        if let Some(dr) = self.drag.take() {
            // Let go: the nearest free spot, never on an aspect, a thought or inside another
            // aspect's shells. A moved node stays there (pinned) and keeps its links.
            let prev = self.positions();
            match &dr.target {
                // A pinned thought stays where you let go; any other snaps back to its shell.
                Target::Moment(id) if dr.before.get(id).is_some_and(|m| m.pinned) => self.book.drop_moment(id),
                Target::Moment(id) => self.book.unpin(id),
                Target::Aspect(key) => {
                    let here = self.book.current.clone();
                    self.book.drop_anchor(&here, key);
                }
            }
            let here = self.book.current.clone();
            self.book.reseat(&here);
            for el in self.els.values().chain(self.an_els.values()) {
                toggle(el, "moving", false);
            }
            self.step(dr.before, "Move");
            // Let go: everything glides the last bit into place, then stays still.
            self.live_lead = None;
            self.live(prev);
            self.no_tap_until = js_sys::Date::now() + 250.0;
        }
        let tap = self.dot_press.take().map(|d| {
            cancel(d.timer);
            d.target
        });
        if let Some(pr) = self.press.take() {
            cancel(pr.timer);
            cancel(pr.ring_timer);
            if pr.phase == PressPhase::Pan {
                self.no_tap_until = js_sys::Date::now() + 200.0;
                if !cancelled && self.touches.is_empty() {
                    self.fling();
                }
            }
            if pr.phase == PressPhase::Pending && !cancelled && !self.wheel.is_open() && !self.pinched {
                match tap {
                    Some(t) => self.tap(t),
                    None => self.tap_canvas(),
                }
            }
        }
        self.hide_ring();
        if self.pinched && self.touches.is_empty() {
            self.pinched = false;
            self.no_tap_until = js_sys::Date::now() + 300.0;
        }
        toggle(&self.surface, "panning", false);
    }

    fn tap(&mut self, t: Target) {
        if js_sys::Date::now() < self.no_tap_until {
            return;
        }
        match t {
            Target::Moment(id) => {
                if let Some(from) = self.linking.take() {
                    let before = self.book.clone();
                    if self.book.link(&from, &id) {
                        self.step(before, "Link");
                        self.show_toast("Linked", true);
                    } else {
                        self.show_toast(if from == id { "Link cancelled" } else { "Already linked" }, false);
                    }
                    self.draw();
                    if from != id {
                        self.open_moment(&from, Mode::Links);
                    }
                    return;
                }
                if self.writing.as_ref().is_some_and(|w| w.id == id) {
                    return;
                }
                self.open_moment(&id, Mode::Plain);
            }
            Target::Aspect(k) => {
                self.linking = None;
                self.open_sheet(Sheet::Aspect(k));
            }
        }
    }

    fn tap_canvas(&mut self) {
        if js_sys::Date::now() < self.no_tap_until {
            return;
        }
        if self.linking.take().is_some() {
            self.draw();
            self.show_toast("Link cancelled", false);
            return;
        }
        if matches!(self.sheet, Some(Sheet::Moment { .. }) | Some(Sheet::History)) {
            self.close_sheet();
        } else if self.find.is_none() && self.sheet.is_none() && self.focus.is_some() {
            self.set_focus(None);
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

    /// Mouse wheel and trackpad: a notch (mouse) zooms and glides; small steps (trackpad) pan; Ctrl or pinch zooms.
    fn zoom(&mut self, e: &WheelEvent) {
        if self.wheel.is_open() || closest(e, "#sheet, #find, #writer, #namer").is_some() {
            return;
        }
        e.prevent_default();
        let unit = if e.delta_mode() == 1 { 32.0 } else { 1.0 };
        let (dx, dy) = (e.delta_x() * unit, e.delta_y() * unit);
        let notch = dy.abs() >= 40.0 && dx.abs() < 1.0;
        let base = match self.wheel_to {
            Some((g, to)) if notch && g == self.anim_gen => to,
            _ => self.view,
        };
        let to = if !notch && !e.ctrl_key() {
            View { x: base.x - dx, y: base.y - dy, k: base.k }
        } else {
            let rate = if e.ctrl_key() && !notch { 0.01 } else { 0.0015 };
            base.zoom_at(client(e), (-dy * rate).exp())
        };
        self.anim_gen += 1;
        if !notch || self.reduce_motion {
            self.wheel_to = None;
            self.view = to;
            self.apply_view();
            return;
        }
        let glide = self.wheel_to.is_some_and(|(g, _)| g + 1 == self.anim_gen);
        self.wheel_to = Some((self.anim_gen, to));
        if glide {
            return;
        }
        fn step() {
            next_frame(move |_| {
                with_app(move |a| {
                    let Some((g, to)) = a.wheel_to else { return };
                    if a.anim_gen != g {
                        return;
                    }
                    let v = a.view;
                    let k = (v.k.ln() + (to.k.ln() - v.k.ln()) * 0.3).exp();
                    let mut n = View { x: v.x + (to.x - v.x) * 0.3, y: v.y + (to.y - v.y) * 0.3, k };
                    if (to.k - v.k).abs() > 1e-9 {
                        let t = (k - v.k) / (to.k - v.k);
                        n.x = v.x + (to.x - v.x) * t;
                        n.y = v.y + (to.y - v.y) * t;
                    }
                    let done = (to.x - n.x).abs() < 0.5 && (to.y - n.y).abs() < 0.5 && (to.k / n.k - 1.0).abs() < 1e-3;
                    a.view = if done { to } else { n };
                    a.apply_view();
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
        let k = e.key();
        let typing = closest(e, "input,textarea,[contenteditable]").is_some();
        if k == "Escape" {
            e.prevent_default();
            if self.writing.is_some() {
                self.finish_writing();
            } else if self.namer.is_some() {
                self.close_namer();
            } else if self.linking.take().is_some() {
                self.draw();
                self.show_toast("Link cancelled", false);
            } else if self.revising {
                self.revising = false;
                self.render_sheet();
            } else if self.sheet.is_some() {
                self.close_sheet();
            } else if self.find.is_some() {
                self.close_find();
            } else if self.focus.is_some() {
                self.set_focus(None);
            }
            return;
        }
        if k == "Enter" && self.namer.is_some() && closest(e, "#namer").is_some() && closest(e, "[data-icon], .n-x").is_none() {
            e.prevent_default();
            self.finish_namer();
            return;
        }
        if typing {
            if k == "Enter" && (e.ctrl_key() || e.meta_key()) && closest(e, "#writer").is_some() {
                e.prevent_default();
                self.finish_writing();
                return;
            }
            if k == "Enter" && closest(e, "#namer input").is_some() {
                e.prevent_default();
                self.finish_namer();
            }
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
        if (k == " " || k == "Enter") && closest(e, "button").is_none() {
            e.prevent_default();
            let c = Self::viewport().wheel_center();
            self.open_canvas_wheel(c, "mouse", None, true, true);
        }
    }

    /* ---------- New node: writing box at the top, the node between it and the keyboard ---------- */

    fn new_node(&mut self) {
        self.finish_writing();
        self.close_sheet();
        self.close_find();
        self.set_focus(None);
        let before = self.book.clone();
        let id = uid();
        let space = self.book.current.clone();
        let created = js_sys::Date::now();
        self.book.moments.push(Moment {
            id: id.clone(),
            space,
            created,
            text: String::new(),
            versions: Vec::new(),
            x: 0.0,
            y: 0.0,
            placed: false,
            pinned: false,
            seen: false,
            recording: false,
            given: Vec::new(),
            links: Vec::new(),
            causes: Vec::new(),
            from: None,
            home: None,
            sample: false,
        });
        let panel = create("div");
        panel.set_id("writer");
        let _ = panel.set_attribute("data-nohold", "");
        panel.set_inner_html(&format!(
            r#"<textarea rows="3" aria-label="New node" placeholder="Write or talk"></textarea><div class="w-bar"><span class="w-ideas" role="status" aria-live="polite"></span><button type="button" class="w-mic" aria-label="Talk">{}</button><button type="button" class="w-done" aria-label="Done">{}</button></div>"#,
            ico("mic", 20.0),
            ico("check", 20.0)
        ));
        doc().body().unwrap().append_child(&panel).unwrap();
        let ta: HtmlTextAreaElement = panel.query_selector("textarea").unwrap().unwrap().unchecked_into();
        // Inside the same tap that picked New node, so the phone keyboard opens.
        focus_quietly(&ta);
        self.writing = Some(Writing { id: id.clone(), before, panel, ta });
        self.draw();
        self.place_new_dot();
        // The keyboard takes a moment to come up: place the node again once it has.
        after(350.0, || with_app(|a| a.place_new_dot()));
        after(800.0, || with_app(|a| a.place_new_dot()));
    }

    /// While you write: the box grows with your words, and a quiet row of dots
    /// shows how many ideas Observer has caught so far (one dot per idea).
    fn writer_changed(&mut self) {
        let Some(w) = &self.writing else { return };
        let ta = w.ta.clone();
        set_style(&ta, "height", "auto");
        set_style(&ta, "height", &format!("{}px", ta.scroll_height()));
        let text = ta.value();
        let n = if text.trim().is_empty() { 0 } else { space::segments(&text).len() };
        if let Some(el) = w.panel.query_selector(".w-ideas").ok().flatten() {
            let dots: String = (0..n.min(9)).map(|_| "<i></i>").collect();
            let more = if n > 9 { format!("<b>{n}</b>") } else { String::new() };
            el.set_inner_html(&format!("{dots}{more}"));
            let label = match n { 0 => String::new(), 1 => "1 idea caught".into(), n => format!("{n} ideas caught") };
            let _ = el.set_attribute("aria-label", &label);
            toggle(&el, "on", n > 0);
        }
        self.place_new_dot();
    }

    /// The new node sits between the writing box and the keyboard (Markus, Dec 18).
    fn place_new_dot(&mut self) {
        let Some(w) = &self.writing else { return };
        let vp = Self::viewport();
        let top = w.panel.get_bounding_client_rect().bottom();
        let bottom = vp.top + vp.height;
        let s = Pt::new(vp.left + vp.width / 2.0, top + (bottom - top).max(60.0) / 2.0);
        let p = self.view.to_world(s);
        let id = w.id.clone();
        if let Some(m) = self.book.get_mut(&id) {
            m.x = p.x.round();
            m.y = p.y.round();
        }
        if let Some(el) = self.els.get(&id) {
            set_style(el, "left", &format!("{}px", p.x.round()));
            set_style(el, "top", &format!("{}px", p.y.round()));
        }
    }

    /// Done writing: Observer catches the ideas, the node glides once to its home, then stays still.
    fn finish_writing(&mut self) {
        let Some(w) = self.writing.take() else { return };
        let text = w.ta.value().trim().to_string();
        w.panel.remove();
        if text.is_empty() {
            self.book.moments.retain(|m| m.id != w.id);
            self.draw();
            return;
        }
        let from = self.book.get(&w.id).map(|m| m.pos()).unwrap_or(Pt::ZERO);
        if let Some(m) = self.book.get_mut(&w.id) {
            m.text = text;
        }
        let mut k = 0;
        let id = w.id.clone();
        let pulled = self.book.pull_scenes(&id, || {
            k += 1;
            format!("{id}-scene{k}")
        }, js_sys::Date::now());
        let to = self.book.settle(&w.id).unwrap_or(from);
        self.step(w.before, "New node");
        // The glide: once, from where it appeared to where it belongs.
        if !self.reduce_motion && (to - from).len() > 2.0 {
            self.gliding.insert(id.clone());
            self.draw();
            if let Some(el) = self.els.get(&id).cloned() {
                set_style(&el, "left", &format!("{}px", from.x));
                set_style(&el, "top", &format!("{}px", from.y));
                let _ = el.offset_width();
                toggle(&el, "glide", true);
                set_style(&el, "left", &format!("{}px", to.x));
                set_style(&el, "top", &format!("{}px", to.y));
                let id2 = id.clone();
                after(720.0, move || {
                    with_app(move |a| {
                        a.gliding.remove(&id2);
                        if let Some(el) = a.els.get(&id2) {
                            toggle(el, "glide", false);
                        }
                        a.draw_lines();
                    })
                });
            }
        } else {
            self.draw();
        }
        self.fit_above_sheet(&[to]);
        if !pulled.is_empty() {
            let names: Vec<String> = pulled.iter().filter_map(|p| self.book.get(p)).filter_map(|m| self.book.space(&m.space)).map(|s| s.name.clone()).collect();
            let icon = pulled.first().and_then(|p| self.book.get(p)).and_then(|m| self.book.space(&m.space)).map(|s| s.icon.clone()).unwrap_or_default();
            self.toast.set_inner_html(&format!("{}<span>Scene added to {}</span>", ico(&icon, 16.0), esc(&names.first().cloned().unwrap_or_default())));
            toggle(&self.toast, "on", true);
            self.toast_timer = after(2400.0, || with_app(|a| toggle(&a.toast, "on", false)));
        }
    }

    /* ---------- the bottom sheet: an open node, an aspect, the history ---------- */

    fn open_moment(&mut self, id: &str, mode: Mode) {
        let Some(m) = self.book.get(id).cloned() else { return };
        self.finish_writing();
        if m.space != self.book.current {
            self.switch_space(&m.space.clone());
        }
        if !m.seen {
            if let Some(mm) = self.book.get_mut(id) {
                mm.seen = true;
            }
            self.persist();
        }
        self.seg = None;
        self.ver = None;
        self.revising = false;
        self.open_sheet(Sheet::Moment { id: id.to_string(), mode });
    }

    fn open_sheet(&mut self, s: Sheet) {
        let was = self.sheet.is_some();
        self.sheet = Some(s);
        self.render_sheet();
        self.sheet_el.set_hidden(false);
        set_style(&self.sheet_el, "transform", "");
        if !was && !self.reduce_motion {
            toggle(&self.sheet_el, "in", false);
            let _ = self.sheet_el.offset_width();
            toggle(&self.sheet_el, "in", true);
        } else {
            toggle(&self.sheet_el, "in", true);
        }
        self.draw();
        // Wait a frame so the sheet has its height, then show what it is about above it.
        next_frame(|_| with_app(|a| a.fit_focus()));
    }

    fn close_sheet(&mut self) {
        if self.sheet.take().is_none() {
            return;
        }
        self.seg = None;
        self.revising = false;
        toggle(&self.sheet_el, "in", false);
        let el = self.sheet_el.clone();
        if self.reduce_motion {
            el.set_hidden(true);
        } else {
            after(260.0, move || {
                with_app(move |a| {
                    if a.sheet.is_none() {
                        el.set_hidden(true);
                        el.set_inner_html("");
                    }
                })
            });
        }
        if self.find.is_some() {
            self.find_changed();
        } else {
            self.set_focus(None);
        }
        self.draw();
    }

    fn fit_focus(&mut self) {
        let here = self.book.current.clone();
        let Some(f) = &self.focus else { return };
        let mut pts: Vec<Pt> = f.ids.iter().filter_map(|i| self.book.get(i)).filter(|m| m.space == here).map(|m| m.pos()).collect();
        pts.extend(f.keys.iter().filter_map(|k| self.book.anchor(&here, k)).map(|a| a.pos()));
        self.fit_above_sheet(&pts);
    }

    fn link_class(k: &LinkKind) -> &'static str {
        match k {
            LinkKind::Aspect(_) => "fa",
            LinkKind::CauseFrom | LinkKind::CauseTo => "fc",
            LinkKind::Yours => "fy",
            LinkKind::Scene => "fs",
        }
    }

    fn link_colour(&self, space: &str, k: &LinkKind) -> String {
        match k {
            LinkKind::Aspect(key) => self.book.anchor(space, key).map(|a| kind_colour(a.kind).to_string()).unwrap_or_else(|| "var(--mut)".into()),
            LinkKind::CauseFrom | LinkKind::CauseTo => "var(--ink)".into(),
            LinkKind::Yours => "var(--acc)".into(),
            LinkKind::Scene => "var(--obs)".into(),
        }
    }

    fn link_reason(&self, space: &str, l: &space::Link) -> (String, String) {
        match &l.kind {
            LinkKind::Aspect(key) => {
                let a = self.book.anchor(space, key);
                let name = space::shown(&a.map(|a| a.name.clone()).unwrap_or_else(|| key.clone()));
                (a.map(|a| kind_icon(a.kind)).unwrap_or("tag").into(), name)
            }
            LinkKind::CauseFrom => ("chevron-left".into(), if l.yours { "Follows from (your words)".into() } else { "Follows from".into() }),
            LinkKind::CauseTo => ("chevron-right".into(), if l.yours { "Leads to (its words)".into() } else { "Leads to".into() }),
            LinkKind::Yours => ("link".into(), "Your link".into()),
            LinkKind::Scene => {
                let other_space = self.book.get(&l.other).and_then(|o| self.book.space(&o.space)).map(|s| (s.icon.clone(), s.name.clone()));
                match other_space {
                    Some((icon, name)) => (icon, name),
                    None => ("feather".into(), "Scene".into()),
                }
            }
        }
    }

    fn render_sheet(&mut self) {
        let Some(sheet) = self.sheet.clone() else { return };
        let close = format!(r#"<button type="button" class="sh-x" data-do="close" aria-label="Close">{}</button>"#, ico("x", 20.0));
        let mut focus = Focus::default();
        let html = match sheet {
            Sheet::History => {
                let steps = self.hist.steps();
                let mut rows = String::new();
                for (i, (w, t)) in steps.iter().enumerate().rev() {
                    rows += &format!(r#"<li><button type="button" class="row" data-do="back" data-i="{i}"><span>{}</span><small>{}</small></button></li>"#, esc(w), esc(&short_when(*t)));
                }
                if rows.is_empty() {
                    rows = r#"<li class="none">No steps yet</li>"#.into();
                }
                let redo = if !self.hist.can_redo() { String::new() } else { format!(r#"<button type="button" class="pill" data-do="redo">{} Redo</button>"#, ico("redo-2", 16.0)) };
                self.focus = None;
                format!(r#"<div class="grab"></div><header class="sh-top">{}<h2>History</h2>{redo}{close}</header><ol class="hist">{rows}</ol>"#, ico("history", 18.0))
            }
            Sheet::Aspect(key) => {
                let here = self.book.current.clone();
                let Some(a) = self.book.anchor(&here, &key).cloned() else {
                    self.close_sheet();
                    return;
                };
                let ids = self.book.about(&here, &key);
                let v = self.book.aspect_view(&here, &key);
                let row = |s: &space::Said| format!(
                    r#"<li><button type="button" class="row" data-open="{}"><span>{}</span><small>{}</small></button></li>"#,
                    esc(&s.id), esc(&s.text), esc(&short_when(s.created))
                );
                // Catching up
                let mut up = String::new();
                if !v.lately.is_empty() {
                    up += &format!(r#"<p class="lately"><b>Lately</b><span>{}</span></p>"#, esc(&space::lately_line(&v.lately)));
                }
                if !v.loops.is_empty() {
                    up += &format!(r#"<h4>{} Open loops</h4><ol class="rows">{}</ol>"#, ico("circle-dashed", 13.0), v.loops.iter().map(row).collect::<String>());
                }
                // Remembering
                let who = match a.kind { AKind::Person => "Who they are to you", AKind::Place => "What this place is to you", _ => "What it is to you" };
                let facts = if v.facts.is_empty() {
                    r#"<p class="quiet">Nothing yet. Observer only keeps what you say about it.</p>"#.to_string()
                } else {
                    format!(r#"<ul class="facts">{}</ul>"#, v.facts.iter().map(|f| format!(r#"<li><button type="button" data-open="{}">{}</button></li>"#, esc(&f.id), esc(&f.text))).collect::<String>())
                };
                let mut threads = String::new();
                for t in &v.threads {
                    threads += &format!(
                        r#"<details class="thread"><summary><span>{}</span><b>{}</b>{}</summary><ol class="rows">{}</ol></details>"#,
                        esc(&t.label), t.said.len(), ico("chevron-right", 14.0), t.said.iter().map(row).collect::<String>()
                    );
                }
                if !v.once.is_empty() {
                    threads += &format!(
                        r#"<details class="thread once"><summary><span>Mentioned once</span><b>{}</b>{}</summary><ol class="rows">{}</ol></details>"#,
                        v.once.len(), ico("chevron-right", 14.0), v.once.iter().map(row).collect::<String>()
                    );
                }
                focus.ids = ids.iter().cloned().collect();
                focus.keys.insert(key.clone());
                focus.from = Some(Target::Aspect(key.clone()));
                focus.fibres = ids.iter().map(|i| (i.clone(), "fa", kind_colour(a.kind).to_string())).collect();
                format!(
                    r#"<div class="grab"></div><header class="sh-top asp" style="--c:{c}"><span class="asp-ic">{ic}</span><h2>{name}</h2>{close}</header><section class="half up"><h3>{obs} Catching up</h3>{up}</section><section class="half mem"><h3>Remembering</h3><h4>{who}</h4>{facts}<h4>Threads</h4>{threads}</section><p class="obs-line">{obs}<span>Observer, from your words. {n} {nodes}. Tap any line to see what you said.</span></p><footer class="asp-fix"><button type="button" class="pill" data-do="amerge" aria-expanded="false">{merge_ic}<span>Same as…</span></button><button type="button" class="pill" data-do="aremove">{x_ic}<span>Not an aspect</span></button><div class="merge-pick" hidden>{picks}</div></footer>"#,
                    c = kind_colour(a.kind),
                    ic = ico(kind_icon(a.kind), 18.0),
                    name = esc(&space::shown(&a.name)),
                    obs = ico("sparkles", 14.0),
                    n = v.moments,
                    nodes = if v.moments == 1 { "node" } else { "nodes" },
                    merge_ic = ico("layers", 15.0),
                    x_ic = ico("x", 15.0),
                    picks = {
                        let mut p = String::new();
                        for o in self.book.anchors_in(&here).filter(|o| o.key != key) {
                            p += &format!(r#"<button type="button" class="chip" style="--c:{}" data-merge="{}">{}<span>{}</span></button>"#, kind_colour(o.kind), esc(&o.key), ico(kind_icon(o.kind), 14.0), esc(&space::shown(&o.name)));
                        }
                        if p.is_empty() { r#"<p class="quiet">No other aspects here yet.</p>"#.to_string() } else { format!(r#"<p class="quiet">Pick the one it is the same as. Observer will remember.</p><div class="chips">{p}</div>"#) }
                    }
                )
            }
            Sheet::Moment { id, mode } => {
                let Some(m) = self.book.get(&id).cloned() else {
                    self.close_sheet();
                    return;
                };
                let space = self.book.space(&m.space).cloned();
                let world = space.as_ref().is_some_and(|s| s.kind == SpaceKind::World);
                let versions = m.all_versions().iter().map(|s| s.to_string()).collect::<Vec<_>>();
                let vi = self.ver.unwrap_or(versions.len() - 1).min(versions.len() - 1);
                let latest = vi == versions.len() - 1;
                let words = if self.revising {
                    format!(r#"<textarea class="words-ed" aria-label="Revise">{}</textarea>"#, esc(&m.text))
                } else {
                    format!(r#"<p class="words">{}</p>"#, esc(&versions[vi]))
                };
                let rec = if m.recording { format!(r#"<span class="rec" role="img" aria-label="Recording kept">{}</span>"#, ico("mic", 18.0)) } else { String::new() };
                let mut vers = String::new();
                if world {
                    if self.revising {
                        vers = format!(r#"<div class="vers"><button type="button" class="pill pri" data-do="save-rev">{} Save as new version</button><button type="button" class="pill" data-do="cancel-rev">Cancel</button></div>"#, ico("check", 16.0));
                    } else {
                        let nav = if versions.len() > 1 {
                            format!(
                                r#"<button type="button" class="ib" data-do="ver-prev" aria-label="Earlier version" {}>{}</button><span>Version {} of {}</span><button type="button" class="ib" data-do="ver-next" aria-label="Later version" {}>{}</button>"#,
                                if vi == 0 { "disabled" } else { "" },
                                ico("chevron-left", 18.0),
                                vi + 1,
                                versions.len(),
                                if latest { "disabled" } else { "" },
                                ico("chevron-right", 18.0)
                            )
                        } else {
                            String::new()
                        };
                        vers = format!(r#"<div class="vers">{nav}<button type="button" class="ib rev" data-do="revise" aria-label="Revise">{}</button></div>"#, ico("square-pen", 18.0));
                    }
                }
                let links = self.book.links(&id);
                let segs = self.book.segs(&m);
                let mut seg_html = String::new();
                for (i, s) in segs.iter().enumerate() {
                    let n = links.iter().filter(|l| l.seg == Some(i)).count();
                    let cnt = if n > 0 { format!("<small>{n}</small>") } else { String::new() };
                    seg_html += &format!(
                        r#"<li><button type="button" class="seg{}" data-seg="{i}" aria-pressed="{}"><span><em class="part">{}</em>{}</span>{cnt}</button></li>"#,
                        if self.seg == Some(i) { " on" } else { "" },
                        self.seg == Some(i),
                        s.part.heading(),
                        esc(&s.text)
                    );
                }
                let mut chips = String::new();
                for a in self.book.aspects_of(&m) {
                    let anchored = self.book.anchor(&m.space, &a.key).is_some();
                    chips += &format!(
                        r#"<button type="button" class="chip{}" style="--c:{}" {} data-key="{}">{}<span>{}</span></button>"#,
                        if anchored { "" } else { " once" },
                        kind_colour(a.kind),
                        if anchored { "" } else { "disabled" },
                        esc(&a.key),
                        ico(kind_icon(a.kind), 14.0),
                        esc(&space::shown(&a.name))
                    );
                }
                // Which links show: the tapped idea's, or all of them (Connections).
                let shown: Vec<&space::Link> = match (self.seg, mode) {
                    (Some(i), _) => links.iter().filter(|l| l.seg == Some(i)).collect(),
                    (None, Mode::Links) => links.iter().collect(),
                    _ => Vec::new(),
                };
                let mut lk = String::new();
                if !shown.is_empty() {
                    let mut rows = String::new();
                    for l in &shown {
                        let Some(o) = self.book.get(&l.other) else { continue };
                        let (icon, why) = self.link_reason(&m.space, l);
                        let c = self.link_colour(&m.space, &l.kind);
                        let mine = if l.yours { " mine" } else { "" };
                        rows += &format!(
                            r#"<li><button type="button" class="row lrow{mine}" data-open="{}" style="--c:{c}"><i>{}</i><span>{}</span><small>{}</small></button></li>"#,
                            esc(&l.other),
                            ico(&icon, 15.0),
                            esc(&snippet(&o.text, 80)),
                            esc(&why)
                        );
                    }
                    lk += &format!(r#"<section class="links"><h3>{} {} {}</h3><ol class="rows">{rows}</ol></section>"#, ico("waypoints", 14.0), shown.len(), if shown.len() == 1 { "link" } else { "links" });
                } else if self.seg.is_some() {
                    lk += r#"<section class="links"><p class="none">No links for this idea yet</p></section>"#;
                }
                focus.ids.insert(id.clone());
                for l in &shown {
                    focus.ids.insert(l.other.clone());
                }
                if let Some(i) = self.seg {
                    for a in segs.get(i).map(|s| s.aspects.clone()).unwrap_or_default() {
                        focus.keys.insert(a.key);
                    }
                } else if mode == Mode::Plain {
                    for a in self.book.aspects_of(&m) {
                        focus.keys.insert(a.key);
                    }
                }
                focus.from = Some(Target::Moment(id.clone()));
                focus.fibres = shown.iter().map(|l| (l.other.clone(), Self::link_class(&l.kind), self.link_colour(&m.space, &l.kind))).collect();
                let lock = format!(r#"<span class="when">{}<time>{}</time></span>"#, ico("lock", 13.0), esc(&when(m.created)));
                let count = segs.len();
                format!(
                    r#"<div class="grab"></div><header class="sh-top">{rec}{lock}{close}</header>{words}{vers}<section class="obs"><h3>{} Observer caught {count} {}</h3><ol class="segs">{seg_html}</ol></section><div class="chips">{chips}</div>{lk}"#,
                    ico("sparkles", 14.0),
                    if count == 1 { "idea" } else { "ideas" }
                )
            }
        };
        if !matches!(self.sheet, Some(Sheet::History)) {
            self.focus = Some(focus);
        }
        self.sheet_el.set_inner_html(&html);
        if self.revising {
            if let Some(t) = self.sheet_el.query_selector("textarea").ok().flatten() {
                focus_quietly(&t.unchecked_into());
            }
        }
        self.draw_lines();
        self.apply_focus();
    }

    fn sheet_click(&mut self, e: &Event) {
        if let Some(b) = closest(e, "[data-open]") {
            let id = b.get_attribute("data-open").unwrap_or_default();
            self.open_moment(&id, Mode::Plain);
            return;
        }
        if let Some(b) = closest(e, "[data-seg]") {
            let i: usize = b.get_attribute("data-seg").and_then(|v| v.parse().ok()).unwrap_or(0);
            self.seg = if self.seg == Some(i) { None } else { Some(i) };
            self.render_sheet();
            self.fit_focus();
            return;
        }
        if let Some(b) = closest(e, "[data-merge]") {
            let into = b.get_attribute("data-merge").unwrap_or_default();
            if let Some(Sheet::Aspect(from)) = self.sheet.clone() {
                let here = self.book.current.clone();
                let before = self.book.clone();
                let into_name = self.book.anchor(&here, &into).map(|a| space::shown(&a.name)).unwrap_or_default();
                self.book.merge_aspect(&here, &from, &into);
                self.step(before, "Merge aspects");
                self.draw();
                self.open_sheet(Sheet::Aspect(into));
                self.show_toast(&format!("Now part of {into_name}"), true);
            }
            return;
        }
        if let Some(b) = closest(e, "[data-do=amerge]") {
            if let Some(p) = doc().query_selector("#sheet .merge-pick").ok().flatten() {
                let open = p.has_attribute("hidden");
                if open { let _ = p.remove_attribute("hidden"); } else { let _ = p.set_attribute("hidden", ""); }
                let _ = b.set_attribute("aria-expanded", if open { "true" } else { "false" });
            }
            return;
        }
        if closest(e, "[data-do=aremove]").is_some() {
            if let Some(Sheet::Aspect(key)) = self.sheet.clone() {
                let here = self.book.current.clone();
                let before = self.book.clone();
                self.book.remove_aspect(&here, &key);
                self.step(before, "Remove aspect");
                self.close_sheet();
                self.draw();
                self.show_toast("No longer an aspect", true);
            }
            return;
        }
        if let Some(b) = closest(e, ".chip[data-key]") {
            let k = b.get_attribute("data-key").unwrap_or_default();
            if self.book.anchor(&self.book.current, &k).is_some() {
                self.open_sheet(Sheet::Aspect(k));
            }
            return;
        }
        let Some(b) = closest(e, "[data-do]") else { return };
        let what = b.get_attribute("data-do").unwrap_or_default();
        match what.as_str() {
            "close" => self.close_sheet(),
            "redo" => self.redo(),
            "back" => {
                let i: usize = b.get_attribute("data-i").and_then(|v| v.parse().ok()).unwrap_or(0);
                self.hist.back_to(i, &mut self.book);
                self.after_history();
                self.show_toast("Went back", false);
            }
            "ver-prev" | "ver-next" => {
                let Some(Sheet::Moment { id, .. }) = &self.sheet else { return };
                let n = self.book.get(id).map(|m| m.all_versions().len()).unwrap_or(1);
                let cur = self.ver.unwrap_or(n - 1);
                let next = if what == "ver-prev" { cur.saturating_sub(1) } else { (cur + 1).min(n - 1) };
                self.ver = Some(next);
                self.render_sheet();
            }
            "revise" => {
                self.revising = true;
                self.ver = None;
                self.render_sheet();
            }
            "cancel-rev" => {
                self.revising = false;
                self.render_sheet();
            }
            "save-rev" => {
                let Some(Sheet::Moment { id, .. }) = self.sheet.clone() else { return };
                let text = self.sheet_el.query_selector("textarea").ok().flatten().map(|t| t.unchecked_into::<HtmlTextAreaElement>().value()).unwrap_or_default();
                let before = self.book.clone();
                if self.book.revise(&id, &text, js_sys::Date::now()) {
                    if let Some(m) = self.book.get_mut(&id) {
                        m.seen = true;
                    }
                    self.step(before, "New version");
                    self.show_toast("Saved as a new version", true);
                }
                self.revising = false;
                self.ver = None;
                self.draw();
                self.render_sheet();
            }
            _ => {}
        }
    }

    /// Drag the sheet down by its top to close it (like Apple's sheets).
    fn sheet_touch(&mut self, ty: &str, y: f64) {
        match ty {
            "start" => self.sheet_drag = Some((y, 0.0, vec![(now(), y)])),
            "move" => {
                let Some((y0, d, trail)) = self.sheet_drag.as_mut() else { return };
                *d = (y - *y0).max(0.0);
                trail.push((now(), y));
                let d = *d;
                toggle(&self.sheet_el, "dragging", true);
                set_style(&self.sheet_el, "transform", &format!("translateY({d:.0}px)"));
            }
            _ => {
                let Some((_, d, trail)) = self.sheet_drag.take() else { return };
                toggle(&self.sheet_el, "dragging", false);
                let v = match (trail.first(), trail.last()) {
                    (Some(a), Some(b)) if b.0 - a.0 > 10.0 => (b.1 - a.1) / (b.0 - a.0),
                    _ => 0.0,
                };
                set_style(&self.sheet_el, "transform", "");
                if d > 110.0 || (v > 0.6 && d > 20.0) {
                    self.close_sheet();
                }
            }
        }
    }

    /* ---------- Find: type or talk; matches stay lit, the rest fades ---------- */

    fn open_find(&mut self) {
        self.finish_writing();
        if matches!(self.sheet, Some(Sheet::History)) {
            self.close_sheet();
        }
        if let Some(f) = &self.find {
            focus_quietly(&f.input.clone().unchecked_into());
            return;
        }
        let panel = create("div");
        panel.set_id("find");
        let _ = panel.set_attribute("data-nohold", "");
        panel.set_inner_html(&format!(
            r#"<div class="f-row">{}<input type="search" enterkeyhint="search" aria-label="Find" placeholder="Find"><button type="button" class="ib f-mic" aria-label="Talk">{}</button><button type="button" class="ib f-list" aria-label="List every node" aria-pressed="false">{}</button><button type="button" class="ib f-x" aria-label="Close">{}</button></div><div class="f-tags"></div><ol class="f-rows" hidden></ol>"#,
            ico("search", 18.0),
            ico("mic", 18.0),
            ico("list", 18.0),
            ico("x", 18.0)
        ));
        doc().body().unwrap().append_child(&panel).unwrap();
        let input: HtmlInputElement = panel.query_selector("input").unwrap().unwrap().unchecked_into();
        focus_quietly(&input.clone().unchecked_into());
        self.find = Some(FindState { panel, input, tags: vec![self.book.current.clone()], list: false });
        self.render_find_tags();
        self.find_changed();
    }

    fn close_find(&mut self) {
        let Some(f) = self.find.take() else { return };
        f.panel.remove();
        if self.sheet.is_none() {
            self.set_focus(None);
        }
    }

    fn render_find_tags(&self) {
        let Some(f) = &self.find else { return };
        let Some(box_) = f.panel.query_selector(".f-tags").ok().flatten() else { return };
        let mut s = String::new();
        for sp in &self.book.spaces {
            let on = f.tags.contains(&sp.id);
            let here = sp.id == self.book.current;
            s += &format!(
                r#"<button type="button" class="ftag{}{}" data-space="{}" aria-pressed="{on}" {}>{}<span>{}{}</span></button>"#,
                if on { " on" } else { "" },
                if here { " here" } else { "" },
                esc(&sp.id),
                if here { "disabled" } else { "" },
                ico(&sp.icon, 14.0),
                if here || on { "" } else { "+" },
                esc(&sp.name)
            );
        }
        box_.set_inner_html(&s);
    }

    fn find_changed(&mut self) {
        let Some(f) = &self.find else { return };
        let q = f.input.value();
        let here = self.book.current.clone();
        let mut tags = f.tags.clone();
        if !tags.contains(&here) {
            tags.insert(0, here.clone());
        }
        let hits = self.book.find(&q, &tags);
        let list = f.list;
        let rows_el = f.panel.query_selector(".f-rows").ok().flatten();
        if let Some(r) = rows_el {
            let r: HtmlElement = r.unchecked_into();
            r.set_hidden(!list);
            if list {
                let mut s = String::new();
                for id in hits.iter().take(200) {
                    let Some(m) = self.book.get(id) else { continue };
                    let icon = self.book.space(&m.space).map(|s| s.icon.clone()).unwrap_or_default();
                    s += &format!(r#"<li><button type="button" class="row" data-open="{}">{}<span>{}</span><small>{}</small></button></li>"#, esc(id), ico(&icon, 14.0), esc(&snippet(&m.text, 80)), esc(&short_when(m.created)));
                }
                if s.is_empty() {
                    s = r#"<li class="none">Nothing found</li>"#.into();
                }
                r.set_inner_html(&s);
            }
        }
        if self.sheet.is_some() {
            return;
        }
        if q.trim().is_empty() {
            self.set_focus(None);
            return;
        }
        let ids: HashSet<String> = hits.iter().filter(|i| self.book.get(i).is_some_and(|m| m.space == here)).cloned().collect();
        let n = ids.len();
        self.set_focus(Some(Focus { ids, ..Default::default() }));
        self.announce(&format!("{n} found"));
        // Zoom to fit the matches once typing pauses.
        if self.fit_timer != 0 {
            cancel(self.fit_timer);
        }
        self.fit_timer = after(260.0, || {
            with_app(|a| {
                a.fit_timer = 0;
                let here = a.book.current.clone();
                let Some(f) = &a.focus else { return };
                let pts: Vec<Pt> = f.ids.iter().filter_map(|i| a.book.get(i)).filter(|m| m.space == here).map(|m| m.pos()).collect();
                if pts.is_empty() {
                    return;
                }
                let vp = Self::viewport();
                let top = a.find.as_ref().map(|f| f.panel.get_bounding_client_rect().bottom()).unwrap_or(vp.top);
                let v = a.fit_view(&pts, top, vp.top + vp.height, 1.3);
                a.animate_view(v);
            })
        });
    }

    fn find_click(&mut self, e: &Event) {
        if let Some(b) = closest(e, "[data-open]") {
            let id = b.get_attribute("data-open").unwrap_or_default();
            self.open_moment(&id, Mode::Plain);
            return;
        }
        if let Some(b) = closest(e, ".ftag[data-space]") {
            let sp = b.get_attribute("data-space").unwrap_or_default();
            if let Some(f) = self.find.as_mut() {
                if let Some(i) = f.tags.iter().position(|t| *t == sp) {
                    f.tags.remove(i);
                } else {
                    f.tags.push(sp);
                    f.list = true;
                }
            }
            self.render_find_tags();
            self.sync_list_button();
            self.find_changed();
            return;
        }
        if closest(e, ".f-x").is_some() {
            self.close_find();
        } else if closest(e, ".f-list").is_some() {
            if let Some(f) = self.find.as_mut() {
                f.list = !f.list;
            }
            self.sync_list_button();
            self.find_changed();
        } else if closest(e, ".f-mic").is_some() {
            if let Some(f) = &self.find {
                talk(&f.input.clone().unchecked_into());
            }
        }
    }

    fn sync_list_button(&self) {
        let Some(f) = &self.find else { return };
        if let Some(b) = f.panel.query_selector(".f-list").ok().flatten() {
            let _ = b.set_attribute("aria-pressed", if f.list { "true" } else { "false" });
        }
    }

    /* ---------- New space: name it, pick its icon ---------- */

    fn open_namer(&mut self) {
        self.close_find();
        self.close_sheet();
        if self.namer.is_some() {
            return;
        }
        let panel = create("div");
        panel.set_id("namer");
        let _ = panel.set_attribute("data-nohold", "");
        let mut icons = String::new();
        for (i, ic) in SPACE_ICONS.iter().enumerate().skip(1) {
            icons += &format!(r#"<button type="button" class="ib pick{}" data-icon="{ic}" aria-label="{ic}" aria-pressed="{}">{}</button>"#, if i == 1 { " on" } else { "" }, i == 1, ico(ic, 20.0));
        }
        panel.set_inner_html(&format!(
            r#"<div class="f-row"><input type="text" enterkeyhint="done" aria-label="Name the new space" placeholder="Name the new space" maxlength="40"><button type="button" class="ib n-done" aria-label="Make it">{}</button><button type="button" class="ib n-x" aria-label="Cancel">{}</button></div><div class="icons">{icons}</div>"#,
            ico("check", 20.0),
            ico("x", 18.0)
        ));
        doc().body().unwrap().append_child(&panel).unwrap();
        if let Some(i) = panel.query_selector("input").ok().flatten() {
            focus_quietly(&i.unchecked_into());
        }
        self.namer = Some(panel);
    }

    /// Rename an aspect: the same small panel as naming a space, filled in with its name.
    fn open_renamer(&mut self, key: &str) {
        self.close_find();
        self.close_namer();
        let here = self.book.current.clone();
        let Some(a) = self.book.anchor(&here, key) else { return };
        let panel = create("div");
        panel.set_id("namer");
        let _ = panel.set_attribute("data-nohold", "");
        let _ = panel.set_attribute("data-rename", key);
        panel.set_inner_html(&format!(
            r#"<div class="f-row"><input type="text" enterkeyhint="done" aria-label="Rename this aspect" maxlength="40" value="{}"><button type="button" class="ib n-done" aria-label="Rename">{}</button><button type="button" class="ib n-x" aria-label="Cancel">{}</button></div>"#,
            esc(&space::shown(&a.name)),
            ico("check", 20.0),
            ico("x", 18.0)
        ));
        doc().body().unwrap().append_child(&panel).unwrap();
        if let Some(i) = panel.query_selector("input").ok().flatten() {
            let i: HtmlInputElement = i.unchecked_into();
            focus_quietly(&i);
            i.select();
        }
        self.namer = Some(panel);
    }

    fn close_namer(&mut self) {
        if let Some(p) = self.namer.take() {
            p.remove();
        }
    }

    fn namer_click(&mut self, e: &Event) {
        if let Some(b) = closest(e, "[data-icon]") {
            if let Some(p) = &self.namer {
                if let Ok(list) = p.query_selector_all(".pick") {
                    for k in 0..list.length() {
                        if let Some(n) = list.item(k).and_then(|n| n.dyn_into::<Element>().ok()) {
                            toggle(&n, "on", false);
                            let _ = n.set_attribute("aria-pressed", "false");
                        }
                    }
                }
            }
            toggle(&b, "on", true);
            let _ = b.set_attribute("aria-pressed", "true");
            return;
        }
        if closest(e, ".n-done").is_some() {
            self.finish_namer();
        } else if closest(e, ".n-x").is_some() {
            self.close_namer();
        }
    }

    fn finish_namer(&mut self) {
        let Some(p) = &self.namer else { return };
        let name = p.query_selector("input").ok().flatten().map(|i| i.unchecked_into::<HtmlInputElement>().value()).unwrap_or_default();
        let icon = p.query_selector(".pick.on").ok().flatten().and_then(|b| b.get_attribute("data-icon")).unwrap_or_else(|| "feather".into());
        if let Some(key) = p.get_attribute("data-rename") {
            self.close_namer();
            let here = self.book.current.clone();
            let before = self.book.clone();
            if self.book.rename_aspect(&here, &key, &name) {
                self.step(before, "Rename aspect");
                self.draw();
                if matches!(&self.sheet, Some(Sheet::Aspect(o)) if *o == key) {
                    self.render_sheet();
                }
                self.show_toast("Renamed", true);
            }
            return;
        }
        self.close_namer();
        let before = self.book.clone();
        let Some(id) = self.book.add_space(format!("w-{}", uid()), &name, &icon) else {
            self.show_toast("Five spaces is the most for now", false);
            return;
        };
        self.step(before, "New space");
        self.switch_space(&id);
    }
}

fn is_inside(container: &HtmlElement) -> bool {
    active_element().map(|a| container.contains(Some(&a))).unwrap_or(false)
}

/// Talk instead of typing: the viewer's dictation where it has one, else the keyboard's own mic (iPhone).
fn talk(el: &HtmlElement) {
    focus_quietly(el);
    if let Some(f) = js_sys::Reflect::get(&window(), &"observerTalk".into()).ok().and_then(|f| f.dyn_into::<js_sys::Function>().ok()) {
        let _ = f.call1(&JsValue::NULL, el);
    }
}

fn pe(e: Event) -> PointerEvent {
    e.unchecked_into()
}

fn wire() {
    let win: web_sys::EventTarget = window().unchecked_into();
    on(&win, "mousedown", true, Some(false), |e| {
        let m: &web_sys::MouseEvent = e.unchecked_ref();
        if m.button() == 1 {
            e.prevent_default();
        }
    });
    let surface = by_id("surface");
    let layer = by_id("wheel");
    let sheet = by_id("sheet");

    // A press outside the writing box finishes the new node (and does nothing else).
    on(&win, "pointerdown", true, None, |e| {
        if closest(&e, "#writer").is_some() {
            return;
        }
        let writing = with_app_ret(|a| a.writing.is_some()).unwrap_or(false);
        if writing {
            e.prevent_default();
            e.stop_propagation();
            with_app(|a| a.finish_writing());
        }
    });
    // Right click on an open wheel closes it (Markus, Dec 15).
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
    // Keyboard and screen readers open nodes with Enter or Space (a click with no pointer).
    on(&surface, "click", false, None, |e| {
        let m: &web_sys::MouseEvent = e.unchecked_ref();
        if m.detail() != 0 {
            return;
        }
        let t = closest(&e, ".mo").and_then(|b| b.get_attribute("data-id")).map(Target::Moment).or_else(|| closest(&e, ".an").and_then(|b| b.get_attribute("data-key")).map(Target::Aspect));
        if let Some(t) = t {
            with_app(move |a| a.tap(t));
        }
    });
    let toast = by_id("toast");
    on(&toast, "click", false, None, |e| {
        if closest(&e, "button.undo").is_some() {
            with_app(|a| a.undo());
        }
    });
    on(&sheet, "click", false, None, |e| with_app(move |a| a.sheet_click(&e)));
    let ty = |e: &Event| {
        let t = js_sys::Reflect::get(e, &"touches".into()).ok().and_then(|l| js_sys::Reflect::get(&l, &0.into()).ok());
        t.and_then(|t| js_sys::Reflect::get(&t, &"clientY".into()).ok()).and_then(|v| v.as_f64())
    };
    on(&sheet, "touchstart", false, Some(true), move |e| {
        if closest(&e, ".grab, .sh-top").is_none() {
            return;
        }
        if let Some(y) = ty(&e) {
            with_app(move |a| a.sheet_touch("start", y));
        }
    });
    on(&sheet, "touchmove", false, Some(false), move |e| {
        let Some(y) = ty(&e) else { return };
        let dragging = with_app_ret(|a| a.sheet_drag.is_some()).unwrap_or(false);
        if dragging {
            e.prevent_default();
            with_app(move |a| a.sheet_touch("move", y));
        }
    });
    on(&sheet, "touchend", false, None, |_| with_app(|a| a.sheet_touch("end", 0.0)));
    on(&sheet, "touchcancel", false, None, |_| with_app(|a| a.sheet_touch("end", 0.0)));

    // Panels at the top (writing, Find, a new space's name) answer their own buttons.
    on(&win, "click", false, None, |e| {
        if closest(&e, "#writer .w-done").is_some() {
            with_app(|a| a.finish_writing());
        } else if let Some(b) = closest(&e, "#writer .w-mic") {
            let _ = b;
            with_app(|a| {
                if let Some(w) = &a.writing {
                    talk(&w.ta.clone().unchecked_into());
                }
            });
        } else if closest(&e, "#find").is_some() {
            with_app(move |a| a.find_click(&e));
        } else if closest(&e, "#namer").is_some() {
            with_app(move |a| a.namer_click(&e));
        }
    });
    on(&win, "input", false, None, |e| {
        if closest(&e, "#find input").is_some() {
            with_app(|a| a.find_changed());
        }
        if closest(&e, "#writer textarea").is_some() {
            with_app(|a| a.writer_changed());
        }
    });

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
                return;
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
            if a.wheel.is_open() {
                a.wheel.center = App::viewport().wheel_center();
                a.render();
            }
            a.place_new_dot();
        })
    };
    on(&win, "resize", false, None, relayout);
    set_keyboard_vars();
    if let Some(vv) = window().visual_viewport() {
        on(&vv, "resize", false, None, relayout);
        on(&vv, "scroll", false, None, |_| {
            VP.with(|c| c.set(None));
            set_keyboard_vars();
        });
    }
    on(&win, "beforeunload", false, None, |_| {
        with_app(|a| {
            a.finish_writing();
            a.persist_now();
        })
    });
    on(&win, "pagehide", false, None, |_| with_app(|a| a.persist_now()));
}

/* ---------- first launch: a breathing ring where the wheel opens ---------- */

const HELD_KEY: &str = "observer-held";

fn show_first_hint() {
    let held = window().local_storage().ok().flatten().and_then(|st| st.get_item(HELD_KEY).ok().flatten()).is_some();
    if held || doc().get_element_by_id("first").is_some() {
        return;
    }
    let el = create("div");
    el.set_id("first");
    let _ = el.set_attribute("aria-hidden", "true");
    el.set_inner_html("<i></i>");
    doc().body().unwrap().append_child(&el).unwrap();
}

fn hide_first_hint() {
    if let Some(el) = doc().get_element_by_id("first") {
        el.remove();
        if let Some(st) = window().local_storage().ok().flatten() {
            let _ = st.set_item(HELD_KEY, "1");
        }
    }
}
