//! Settings. Part of the undo history like everything else, saved on this device (meta key "settings").
//! Empty for now (Markus, Dec 16: Stars and Days look removed, back to the nodes).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_saves_still_load() {
        let s: Settings = serde_json::from_str(r#"{"stars":"Flare","days":"Thread"}"#).unwrap();
        assert_eq!(s, Settings::default());
    }
}
