use std::collections::HashMap;

use serde_json::{Map, Value};

pub fn binary_paths() -> HashMap<String, String> {
    serde_json::from_str(include_str!("../../bin/fta-binaries.json"))
        .expect("invalid bin/fta-binaries.json")
}

pub fn default_config() -> Map<String, Value> {
    serde_json::from_str(include_str!("../../bin/fta-defaults.json"))
        .expect("invalid bin/fta-defaults.json")
}
