//! Stable DOM bridge used by the Rust example session.
use wasm_bindgen::prelude::*;
use web_sys::{console, Document, Element, HtmlInputElement};

pub fn append_log(log: &Element, value: &str) {
    let current = log.text_content().unwrap_or_default();
    log.set_text_content(Some(&format!("{current}\n{value}")));
    console::log_1(&JsValue::from_str(value));
}

pub fn set_assert(document: &Document, name: &str, state: &str) {
    if let Some(item) = document.query_selector(&format!("[data-assert='{name}']")).ok().flatten() {
        item.set_text_content(Some(&format!("{name}: {state}")));
        let _ = item.set_attribute("data-state", state);
    }
}

pub fn input_value(element: &Element) -> String {
    element.dyn_ref::<HtmlInputElement>().map(|input| input.value()).unwrap_or_default()
}
