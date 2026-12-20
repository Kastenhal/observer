//! Saving in this browser (IndexedDB). Notes and settings never leave the device.
//!
//! Same database as the JS prototype ("observer", version 1, stores nodes / blobs / meta), so notes
//! made there show up here when both run from the same address (localhost:4310).

use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{IdbDatabase, IdbObjectStoreParameters, IdbOpenDbRequest, IdbRequest, IdbTransactionMode};

pub fn open(done: impl FnOnce(Result<IdbDatabase, String>) + 'static) {
    let Some(factory) = crate::dom::window().indexed_db().ok().flatten() else {
        return done(Err("this browser has no local storage for apps".into()));
    };
    let req: IdbOpenDbRequest = match factory.open_with_u32("observer", 1) {
        Ok(r) => r,
        Err(e) => return done(Err(format!("{e:?}"))),
    };
    let upgrade = {
        let req = req.clone();
        Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
            let Ok(db) = req.result().and_then(|r| r.dyn_into::<IdbDatabase>()) else { return };
            let names = db.object_store_names();
            if !names.contains("nodes") {
                let p = IdbObjectStoreParameters::new();
                p.set_key_path(&JsValue::from_str("id"));
                let _ = db.create_object_store_with_optional_parameters("nodes", &p);
            }
            if !names.contains("blobs") {
                let _ = db.create_object_store("blobs");
            }
            if !names.contains("meta") {
                let _ = db.create_object_store("meta");
            }
        })
    };
    req.set_onupgradeneeded(Some(upgrade.as_ref().unchecked_ref()));
    upgrade.forget();
    let done = Rc::new(RefCell::new(Some(done)));
    let ok = {
        let (req, done) = (req.clone(), done.clone());
        Closure::once_into_js(move || {
            if let Some(f) = done.borrow_mut().take() {
                f(req.result().and_then(|r| r.dyn_into::<IdbDatabase>()).map_err(|e| format!("{e:?}")));
            }
        })
    };
    let fail = {
        let (req, done) = (req.clone(), done.clone());
        Closure::once_into_js(move || {
            if let Some(f) = done.borrow_mut().take() {
                f(Err(req.error().ok().flatten().map(|e| e.message()).unwrap_or_else(|| "could not open".into())));
            }
        })
    };
    req.set_onsuccess(Some(ok.unchecked_ref()));
    req.set_onerror(Some(fail.unchecked_ref()));
}

/// Read one value from the meta store. Missing or failed reads give `undefined`.
pub fn get_meta(db: &IdbDatabase, key: &str, done: impl FnOnce(JsValue) + 'static) {
    let req: Option<IdbRequest> = db
        .transaction_with_str("meta")
        .and_then(|t| t.object_store("meta"))
        .and_then(|s| s.get(&JsValue::from_str(key)))
        .ok();
    let Some(req) = req else { return done(JsValue::UNDEFINED) };
    let done = Rc::new(RefCell::new(Some(done)));
    let ok = {
        let (req, done) = (req.clone(), done.clone());
        Closure::once_into_js(move || {
            if let Some(f) = done.borrow_mut().take() {
                f(req.result().unwrap_or(JsValue::UNDEFINED));
            }
        })
    };
    let fail = Closure::once_into_js(move || {
        if let Some(f) = done.borrow_mut().take() {
            f(JsValue::UNDEFINED);
        }
    });
    req.set_onsuccess(Some(ok.unchecked_ref()));
    req.set_onerror(Some(fail.unchecked_ref()));
}

/// Read every (key, text) in the meta store whose key starts with `prefix`, in one request.
pub fn get_prefixed(db: &IdbDatabase, prefix: &str, done: impl FnOnce(Vec<(String, String)>) + 'static) {
    let range = web_sys::IdbKeyRange::bound(&JsValue::from_str(prefix), &JsValue::from_str(&format!("{prefix}\u{ffff}")));
    let store = db.transaction_with_str("meta").and_then(|t| t.object_store("meta"));
    let reqs = range.and_then(|r| store.and_then(|s| Ok((s.get_all_keys_with_key(&r)?, s.get_all_with_key(&r)?))));
    let Ok((keys, vals)) = reqs else { return done(Vec::new()) };
    let done = Rc::new(RefCell::new(Some(done)));
    // Both requests are in one transaction: when the second succeeds, the first has too.
    let ok = {
        let (done, vals) = (done.clone(), vals.clone());
        Closure::once_into_js(move || {
            let (Ok(k), Ok(v)) = (keys.result(), vals.result()) else { return };
            let (k, v): (js_sys::Array, js_sys::Array) = (k.unchecked_into(), v.unchecked_into());
            let out = k.iter().zip(v.iter()).filter_map(|(k, v)| Some((k.as_string()?, v.as_string()?))).collect();
            if let Some(f) = done.borrow_mut().take() {
                f(out);
            }
        })
    };
    let fail = Closure::once_into_js(move || {
        if let Some(f) = done.borrow_mut().take() {
            f(Vec::new());
        }
    });
    vals.set_onsuccess(Some(ok.unchecked_ref()));
    vals.set_onerror(Some(fail.unchecked_ref()));
}

/// Write and delete many meta values in one transaction (all or nothing). Fire and forget.
pub fn write_batch(db: &IdbDatabase, put: &[(String, JsValue)], delete: &[String]) {
    let Ok(s) = db.transaction_with_str_and_mode("meta", IdbTransactionMode::Readwrite).and_then(|t| t.object_store("meta")) else { return };
    for k in delete {
        let _ = s.delete(&JsValue::from_str(k));
    }
    for (k, v) in put {
        let _ = s.put_with_key(v, &JsValue::from_str(k));
    }
}
