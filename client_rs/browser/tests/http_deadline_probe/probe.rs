use atm0s_media_client_browser::BrowserHttpClient;
use atm0s_media_client_core::{HttpClient, HttpRequest};
use std::{
    sync::Arc,
    task::{Context, Wake},
};
use wasm_bindgen::prelude::*;

fn request(url: String) -> HttpRequest {
    HttpRequest {
        url,
        headers: vec![],
        body: b"probe".to_vec(),
    }
}
#[wasm_bindgen]
pub async fn probe(url: String) -> bool {
    BrowserHttpClient { timeout_ms: 150 }.request(request(url)).await.is_err()
}
struct NoopWake;
impl Wake for NoopWake {
    fn wake(self: Arc<Self>) {}
}
#[wasm_bindgen]
pub fn cancel(url: String) -> bool {
    let mut client = BrowserHttpClient { timeout_ms: 150 };
    let mut pending = client.request(request(url));
    let waker = Arc::new(NoopWake).into();
    pending.as_mut().poll(&mut Context::from_waker(&waker)).is_pending()
}
