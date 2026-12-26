use crate::{
    media::{BrowserStream, BrowserTrack},
    peer::BrowserWebRtcPeer,
    BrowserClient, BrowserHttpClient,
};
use atm0s_media_client_core::{Atm0sClient, Client, ClientConfig, ClientError, ClientEvent, Command, Input, OperationResult};
use wasm_bindgen::{closure::Closure, prelude::*};
use web_sys::{MediaStreamTrack, RtcConfiguration, RtcRtpTransceiver};

pub struct BrowserRuntime {
    pub core: BrowserClient,
    /// Events observed while waiting for a command to complete.
    events: Vec<ClientEvent>,
}

impl BrowserRuntime {
    pub fn new(config: ClientConfig, rtc: Option<RtcConfiguration>) -> Result<Self, JsValue> {
        let http = BrowserHttpClient { timeout_ms: config.rpc_timeout_ms };
        Ok(Self {
            core: Atm0sClient::new(Client::new(config), http, BrowserWebRtcPeer::new(rtc)?),
            events: Vec::new(),
        })
    }
    /// The SDK sends this very track, so muting or stopping it affects what is sent.
    pub fn register_track(&mut self, id: impl Into<String>, track: MediaStreamTrack) {
        let _ = self.core.register_track(id, BrowserTrack(track));
    }
    pub fn stream(&self, name: &str) -> Option<BrowserStream> {
        self.core.peer.stream(name).cloned()
    }
    pub fn transceiver(&self, name: &str) -> Option<&RtcRtpTransceiver> {
        self.core.peer.transceiver(name)
    }
    pub fn pump_browser_events(&mut self, now: u64) {
        self.core.on_input(now, Input::Tick);
    }
    pub async fn drain(&mut self) -> Result<Vec<ClientEvent>, JsValue> {
        self.core.pump().await.map_err(|error| JsValue::from_str(&format!("client: {error:?}")))?;
        Ok(std::iter::from_fn(|| self.core.poll_event()).collect())
    }
    pub fn now_ms() -> u64 {
        web_sys::window().and_then(|w| w.performance()).map(|p| p.now() as u64).unwrap_or(0)
    }
    pub fn take_events(&mut self) -> Vec<ClientEvent> {
        std::mem::take(&mut self.events)
    }

    pub async fn command(&mut self, command: Command) -> Result<OperationResult, ClientError> {
        let operation = self.core.command(Self::now_ms(), command)?;
        loop {
            self.pump_browser_events(Self::now_ms());
            let mut completion = None;
            for event in self.drain().await.map_err(|e| ClientError::Transport(format!("browser: {e:?}")))? {
                match event {
                    ClientEvent::OperationCompleted { id, result } if id == operation => completion = Some(result),
                    event => self.events.push(event),
                }
            }
            if let Some(result) = completion {
                return result;
            }
            sleep_ms(10).await?;
        }
    }
}

async fn sleep_ms(milliseconds: i32) -> Result<(), ClientError> {
    let window = web_sys::window().ok_or_else(|| ClientError::Transport("window unavailable".into()))?;
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        let callback = Closure::once_into_js(move || {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        });
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), milliseconds);
    });
    wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map(|_| ())
        .map_err(|e| ClientError::Transport(format!("timer: {:?}", e)))
}
