use atm0s_media_client_core::{ClientError, HttpClient, HttpRequest, HttpResponse, LocalFuture};
use js_sys::Uint8Array;
use wasm_bindgen::{closure::Closure, prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;
use web_sys::Headers;

/// POST raw Protobuf bodies. The server uses application/grpc as a content type
/// but does not use gRPC framing.
#[derive(Clone, Debug)]
pub struct BrowserHttpClient {
    /// One deadline for both the response headers and the complete body.
    pub timeout_ms: u64,
}

impl HttpClient for BrowserHttpClient {
    fn request(&mut self, request: HttpRequest) -> LocalFuture<'_, HttpResponse> {
        let timeout_ms = self.timeout_ms;
        Box::pin(async move { post(request, timeout_ms).await.map_err(|error| ClientError::Transport(format!("http: {error:?}"))) })
    }
}

async fn post(request: HttpRequest, timeout_ms: u64) -> Result<HttpResponse, JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window unavailable"))?;
    let deadline = RequestDeadline::new(&window, timeout_ms)?;
    let headers = Headers::new()?;
    for (name, value) in &request.headers {
        headers.set(name, value)?;
    }
    let init = web_sys::RequestInit::new();
    init.set_method("POST");
    init.set_signal(Some(&deadline.controller.signal()));
    init.set_body(&Uint8Array::from(request.body.as_slice()));
    init.set_headers(&headers);
    let request = web_sys::Request::new_with_str_and_init(&request.url, &init)?;
    let response = JsFuture::from(window.fetch_with_request(&request)).await?.dyn_into::<web_sys::Response>()?;
    let bytes = JsFuture::from(response.array_buffer()?).await?;
    Ok(HttpResponse {
        status: response.status(),
        body: Uint8Array::new(&bytes).to_vec(),
    })
}

/// The future owns this guard across both awaits. Dropping an unfinished request
/// cancels its network activity and releases its timer and callback as well.
struct RequestDeadline {
    window: web_sys::Window,
    controller: web_sys::AbortController,
    timer: i32,
    _callback: Closure<dyn FnMut()>,
}

impl RequestDeadline {
    fn new(window: &web_sys::Window, timeout_ms: u64) -> Result<Self, JsValue> {
        let controller = web_sys::AbortController::new()?;
        let abort = controller.clone();
        let callback = Closure::<dyn FnMut()>::new(move || abort.abort());
        let timer = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.as_ref().unchecked_ref(), timeout_ms.min(i32::MAX as u64) as i32)?;
        Ok(Self {
            window: window.clone(),
            controller,
            timer,
            _callback: callback,
        })
    }
}

impl Drop for RequestDeadline {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.timer);
        self.controller.abort();
    }
}
