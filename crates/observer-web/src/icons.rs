//! Line icons (Lucide, ISC license), drawn at 24x24. lucide.rs holds the paths; Back is drawn here.

pub fn path(name: &str) -> &'static str {
    if let Some(p) = crate::lucide::path(name) {
        return p;
    }
    match name {
        "Back" => r#"<path d="M9 14 4 9l5-5"/><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11"/>"#,
        _ => r#"<circle cx="12" cy="12" r="10"/><circle cx="12" cy="12" r="6"/><circle cx="12" cy="12" r="2"/>"#,
    }
}

/// An aspect node's whole picture in one SVG whose origin is the node's centre: the circle and
/// the 12 px icon are both drawn around (0, 0), so they can't drift apart in any browser.
pub fn atom(name: &str) -> String {
    format!(
        r#"<svg class="at" viewBox="-22 -22 44 44" width="44" height="44" aria-hidden="true"><g class="g"><circle r="13"/><g class="ic" transform="translate(-6 -6) scale(0.5)" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</g></g></svg>"#,
        path(name)
    )
}

pub fn ico(name: &str, size: f64) -> String {
    format!(
        r#"<svg viewBox="0 0 24 24" width="{size}" height="{size}" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{}</svg>"#,
        path(name)
    )
}
