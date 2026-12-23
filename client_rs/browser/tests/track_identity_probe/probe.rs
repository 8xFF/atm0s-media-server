//! The SDK must send the application's own track, not a `MediaStreamTrack.clone()` of it,
//! otherwise muting or stopping the original leaves the sent copy capturing.
use atm0s_media_client_browser::BrowserRuntime;
use atm0s_media_client_core::{ClientConfig, Direction, Effect, Kind, WebRtcPeer};
use wasm_bindgen::prelude::*;
use web_sys::MediaStreamTrack;

/// Returns true when both send paths put `track` itself on the sender.
#[wasm_bindgen]
pub async fn probe(track: MediaStreamTrack) -> Result<bool, JsValue> {
    let mut runtime = BrowserRuntime::new(ClientConfig::default(), None)?;
    runtime.register_track("source", track.clone_ref());
    runtime.prepare_transceiver("sender", Kind::Audio, Direction::SendOnly, false)?;
    let sent = |runtime: &BrowserRuntime| runtime.transceiver("sender").and_then(|t| t.sender().track());

    runtime.attach_track("sender", "source").await?;
    let attached = sent(&runtime).is_some_and(|sent| js_sys::Object::is(&sent, &track));

    let replace = |source_id: Option<&str>| Effect::ReplaceTrack {
        generation: 0,
        name: "sender".into(),
        source_id: source_id.map(Into::into),
    };
    for source_id in [None, Some("source")] {
        runtime.core.peer.execute(replace(source_id)).await.map_err(|error| JsValue::from_str(&format!("{error:?}")))?;
    }
    let replaced = sent(&runtime).is_some_and(|sent| js_sys::Object::is(&sent, &track));

    Ok(attached && replaced)
}

/// A second handle to the same JS object.
trait CloneRef {
    fn clone_ref(&self) -> Self;
}

impl CloneRef for MediaStreamTrack {
    fn clone_ref(&self) -> Self {
        Clone::clone(self)
    }
}
