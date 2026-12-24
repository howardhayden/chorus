//! Replay a generated night in the browser using only the submitted actions.
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub fn simulate(request: &str) -> Result<String, JsError> {
    chorus_core::run_json(request).map_err(|e| JsError::new(&e))
}
