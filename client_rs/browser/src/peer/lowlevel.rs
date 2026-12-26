use super::{EventSink, PeerEvent};
use atm0s_media_client_core::RtcEvent;
use js_sys::{Array, Reflect, Uint8Array};
use wasm_bindgen::{closure::Closure, prelude::*, JsCast};
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    MessageEvent, RtcConfiguration, RtcDataChannel, RtcDataChannelInit, RtcPeerConnection, RtcPeerConnectionIceEvent, RtcRtpTransceiver, RtcSdpType, RtcSessionDescriptionInit, RtcTrackEvent,
};

pub struct BrowserPeer {
    peer: RtcPeerConnection,
    control: RtcDataChannel,
    _listeners: Vec<Closure<dyn FnMut(JsValue)>>,
}

impl BrowserPeer {
    pub(super) fn new(config: Option<&RtcConfiguration>, sink: EventSink) -> Result<Self, JsValue> {
        let peer = match config {
            Some(config) => RtcPeerConnection::new_with_configuration(config)?,
            None => RtcPeerConnection::new()?,
        };
        let init = RtcDataChannelInit::new();
        init.set_negotiated(true);
        init.set_id(0);
        let control = peer.create_data_channel_with_data_channel_dict("data", &init);
        control.set_binary_type(web_sys::RtcDataChannelType::Arraybuffer);
        let listeners = listen(&peer, &control, sink);
        Ok(Self { peer, control, _listeners: listeners })
    }

    pub fn raw(&self) -> &RtcPeerConnection {
        &self.peer
    }

    pub fn add_transceiver(&self, kind: &str, direction: web_sys::RtcRtpTransceiverDirection, simulcast: bool) -> Result<RtcRtpTransceiver, JsValue> {
        let init = web_sys::RtcRtpTransceiverInit::new();
        init.set_direction(direction);
        if simulcast && direction == web_sys::RtcRtpTransceiverDirection::Sendonly {
            let encodings = Array::new();
            for rid in ["0", "1", "2"] {
                let encoding = js_sys::Object::new();
                Reflect::set(&encoding, &"rid".into(), &rid.into())?;
                Reflect::set(&encoding, &"active".into(), &true.into())?;
                encodings.push(&encoding);
            }
            init.set_send_encodings(&encodings.into());
        }
        Ok(self.peer.add_transceiver_with_str_and_init(kind, &init))
    }

    pub async fn create_offer(&self, ice_restart: bool) -> Result<String, JsValue> {
        let options = web_sys::RtcOfferOptions::new();
        options.set_ice_restart(ice_restart);
        let offer = JsFuture::from(self.peer.create_offer_with_rtc_offer_options(&options)).await?;
        Reflect::get(&offer, &"sdp".into())?.as_string().ok_or_else(|| JsValue::from_str("offer has no SDP"))
    }

    pub async fn set_local_description(&self, sdp: &str) -> Result<(), JsValue> {
        let desc = RtcSessionDescriptionInit::new(RtcSdpType::Offer);
        desc.set_sdp(sdp);
        JsFuture::from(self.peer.set_local_description(&desc)).await.map(|_| ())
    }

    pub async fn set_remote_answer(&self, sdp: &str) -> Result<(), JsValue> {
        let desc = RtcSessionDescriptionInit::new(RtcSdpType::Answer);
        desc.set_sdp(sdp);
        JsFuture::from(self.peer.set_remote_description(&desc)).await.map(|_| ())
    }

    pub fn send_control(&self, bytes: &[u8]) -> Result<(), JsValue> {
        self.control.send_with_u8_array(bytes)
    }
    pub async fn replace_track(&self, transceiver: &RtcRtpTransceiver, track: Option<&web_sys::MediaStreamTrack>) -> Result<(), JsValue> {
        JsFuture::from(transceiver.sender().replace_track(track)).await.map(|_| ())
    }

    pub fn close(&mut self) {
        self.peer.set_onicecandidate(None);
        self.peer.set_ontrack(None);
        self.peer.set_onconnectionstatechange(None);
        self.control.set_onopen(None);
        self.control.set_onmessage(None);
        self.peer.close();
    }
}

impl Drop for BrowserPeer {
    fn drop(&mut self) {
        self.close();
    }
}

/// Forward WebRTC callbacks to `sink`; the returned closures must outlive them.
fn listen(peer: &RtcPeerConnection, control: &RtcDataChannel, sink: EventSink) -> Vec<Closure<dyn FnMut(JsValue)>> {
    let listener = |convert: fn(JsValue) -> Option<PeerEvent>| {
        let sink = sink.clone();
        Closure::<dyn FnMut(JsValue)>::new(move |event| {
            if let Some(event) = convert(event) {
                sink(event);
            }
        })
    };
    let ice = listener(|event| {
        let candidate = event.unchecked_into::<RtcPeerConnectionIceEvent>().candidate()?;
        Some(PeerEvent::Rtc(RtcEvent::LocalCandidate(candidate.candidate())))
    });
    let track = listener(|event| Some(PeerEvent::Track(event.unchecked_into::<RtcTrackEvent>())));
    let state = listener(|event| {
        let peer = Reflect::get(&event, &"target".into()).ok()?;
        let state = Reflect::get(&peer, &"connectionState".into()).ok()?.as_string()?;
        Some(PeerEvent::Rtc(RtcEvent::ConnectionState(state)))
    });
    let open = listener(|_| Some(PeerEvent::Rtc(RtcEvent::DataChannelOpen)));
    let message = listener(|event| {
        let data = event.unchecked_into::<MessageEvent>().data();
        Some(PeerEvent::Rtc(RtcEvent::Data(Uint8Array::new(&data).to_vec())))
    });
    peer.set_onicecandidate(Some(ice.as_ref().unchecked_ref()));
    peer.set_ontrack(Some(track.as_ref().unchecked_ref()));
    peer.set_onconnectionstatechange(Some(state.as_ref().unchecked_ref()));
    control.set_onopen(Some(open.as_ref().unchecked_ref()));
    control.set_onmessage(Some(message.as_ref().unchecked_ref()));
    vec![ice, track, state, open, message]
}
