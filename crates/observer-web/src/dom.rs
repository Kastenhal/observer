//! Small helpers around the browser: finding elements, listening, timers.

use observer_core::Pt;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{AddEventListenerOptions, Document, Element, Event, EventTarget, HtmlElement, Window};

pub fn window() -> Window {
    web_sys::window().expect("no window")
}
pub fn doc() -> Document {
    window().document().expect("no document")
}
pub fn by_id(id: &str) -> HtmlElement {
    doc().get_element_by_id(id).unwrap_or_else(|| panic!("#{id} is missing from the page")).unchecked_into()
}
pub fn create(tag: &str) -> HtmlElement {
    doc().create_element(tag).unwrap().unchecked_into()
}
/// Milliseconds on a steady clock (performance.now()).
pub fn now() -> f64 {
    window().performance().map(|p| p.now()).unwrap_or_else(js_sys::Date::now)
}
pub fn inner_w() -> f64 {
    window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
}
pub fn inner_h() -> f64 {
    window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
}

/// Listen for an event. Listeners live as long as the page, so they are never removed.
pub fn on(target: &EventTarget, ty: &str, capture: bool, passive: Option<bool>, f: impl FnMut(Event) + 'static) {
    let cb = Closure::<dyn FnMut(Event)>::new(f);
    let opts = AddEventListenerOptions::new();
    opts.set_capture(capture);
    if let Some(p) = passive {
        opts.set_passive(p);
    }
    target.add_event_listener_with_callback_and_add_event_listener_options(ty, cb.as_ref().unchecked_ref(), &opts).unwrap();
    cb.forget();
}

/// Run `f` once after `ms`. Returns an id for [`cancel`].
pub fn after(ms: f64, f: impl FnOnce() + 'static) -> i32 {
    let cb = Closure::once_into_js(f);
    window().set_timeout_with_callback_and_timeout_and_arguments_0(cb.unchecked_ref(), ms.max(0.0) as i32).unwrap_or(0)
}
pub fn cancel(id: i32) {
    window().clear_timeout_with_handle(id);
}
pub fn next_frame(f: impl FnOnce(f64) + 'static) {
    let cb = Closure::once_into_js(f);
    let _ = window().request_animation_frame(cb.unchecked_ref());
}

/// The element an event happened on, if it is an element.
pub fn target_el(e: &Event) -> Option<Element> {
    e.target().and_then(|t| t.dyn_into::<Element>().ok())
}
pub fn closest(e: &Event, sel: &str) -> Option<Element> {
    target_el(e).and_then(|el| el.closest(sel).ok().flatten())
}

/// Pointer position with sub-pixel precision (web-sys rounds clientX to whole pixels).
pub fn client(e: &Event) -> Pt {
    let get = |k: &str| js_sys::Reflect::get(e, &JsValue::from_str(k)).ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    Pt::new(get("clientX"), get("clientY"))
}

pub fn set_style(el: &HtmlElement, prop: &str, val: &str) {
    let _ = el.style().set_property(prop, val);
}
/// Set a style only if it is different: an unchanged write still makes the browser restyle the element.
pub fn set_style_if(el: &HtmlElement, prop: &str, val: &str) {
    let st = el.style();
    if st.get_property_value(prop).ok().as_deref() != Some(val) {
        let _ = st.set_property(prop, val);
    }
}
/// Set an attribute only if it is different.
pub fn set_attr_if(el: &Element, name: &str, val: &str) {
    if el.get_attribute(name).as_deref() != Some(val) {
        let _ = el.set_attribute(name, val);
    }
}
pub fn toggle(el: &Element, class: &str, on: bool) {
    let _ = el.class_list().toggle_with_force(class, on);
}

pub fn active_element() -> Option<HtmlElement> {
    doc().active_element().and_then(|e| e.dyn_into::<HtmlElement>().ok())
}

pub fn focus_quietly(el: &HtmlElement) {
    let o = web_sys::FocusOptions::new();
    o.set_prevent_scroll(true);
    let _ = el.focus_with_options(&o);
}

pub fn reduce_motion() -> bool {
    window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().map(|m| m.matches()).unwrap_or(false)
}

pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}
