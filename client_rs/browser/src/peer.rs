use crate::media::{BrowserStream, BrowserTrack};
use atm0s_media_client_core::{ClientError, Direction, Effect, EffectResult, Generation, Input, Kind, LocalFuture, RtcEvent, RtcEventEnvelope, WebRtcPeer};
use js_sys::Reflect;
use std::{
    cell::{Cell, RefCell},
    collections::{hash_map::Entry, HashMap, VecDeque},
    rc::Rc,
};
use wasm_bindgen::{prelude::*, JsCast};
use web_sys::{MediaStream, RtcConfiguration, RtcRtpTransceiver, RtcRtpTransceiverDirection, RtcTrackEvent};

mod lowlevel;
pub use lowlevel::BrowserPeer;

enum PeerEvent {
    Rtc(RtcEvent),
    Track(RtcTrackEvent),
}
type EventSink = Rc<dyn Fn(PeerEvent)>;

/// Typed WebRTC adapter facade. The core sees opaque operations while browser
/// applications can still access the concrete peer for rendering/capture.
pub struct BrowserWebRtcPeer {
    peer: BrowserPeer,
    config: Option<RtcConfiguration>,
    transceivers: HashMap<String, RtcRtpTransceiver>,
    tracks: HashMap<String, BrowserTrack>,
    streams: HashMap<String, BrowserStream>,
    input_events: Rc<RefCell<VecDeque<(Generation, PeerEvent)>>>,
    callback_generation: Rc<Cell<Generation>>,
    sink: EventSink,
}

impl BrowserWebRtcPeer {
    pub fn new(config: Option<RtcConfiguration>) -> Result<Self, JsValue> {
        let callback_generation = Rc::new(Cell::new(0));
        let input_events = Rc::new(RefCell::new(VecDeque::new()));
        let sink: EventSink = Rc::new({
            let (generation, queue) = (callback_generation.clone(), input_events.clone());
            move |event| queue.borrow_mut().push_back((generation.get(), event))
        });
        Ok(Self {
            peer: BrowserPeer::new(config.as_ref(), sink.clone())?,
            config,
            transceivers: HashMap::new(),
            tracks: HashMap::new(),
            streams: HashMap::new(),
            input_events,
            callback_generation,
            sink,
        })
    }
    pub fn peer(&self) -> &BrowserPeer {
        &self.peer
    }
    pub fn peer_mut(&mut self) -> &mut BrowserPeer {
        &mut self.peer
    }
    pub fn transceiver(&self, name: &str) -> Option<&RtcRtpTransceiver> {
        self.transceivers.get(name)
    }
    /// The received stream of a receiver.
    pub fn stream(&self, name: &str) -> Option<&BrowserStream> {
        self.streams.get(name)
    }

    fn track_ready(&mut self, event: RtcTrackEvent) -> Option<RtcEvent> {
        let track = event.track();
        let transceiver = event.transceiver();
        let name = self.transceivers.iter().find(|(_, known)| **known == transceiver).map(|(name, _)| name.clone())?;
        let stream = match event.streams().get(0).dyn_into::<MediaStream>() {
            Ok(stream) => stream,
            Err(_) => {
                let stream = MediaStream::new().ok()?;
                stream.add_track(&track);
                stream
            }
        };
        self.streams.insert(name.clone(), BrowserStream(stream));
        Some(RtcEvent::TrackReady { name, track_id: track.id() })
    }
}

fn js_error(context: &str, error: JsValue) -> ClientError {
    ClientError::Transport(format!("{context}: {error:?}"))
}

impl WebRtcPeer for BrowserWebRtcPeer {
    type Track = BrowserTrack;

    fn register_track(&mut self, id: String, track: Self::Track) -> Result<(), ClientError> {
        self.tracks.insert(id, track);
        Ok(())
    }

    fn poll_input(&mut self) -> Option<Input> {
        loop {
            let (generation, event) = self.input_events.borrow_mut().pop_front()?;
            if generation != self.callback_generation.get() {
                continue;
            }
            let event = match event {
                PeerEvent::Rtc(event) => Some(event),
                PeerEvent::Track(event) => self.track_ready(event),
            };
            if let Some(event) = event {
                return Some(Input::Rtc(RtcEventEnvelope { generation, event }));
            }
        }
    }

    fn execute(&mut self, effect: Effect) -> LocalFuture<'_, EffectResult> {
        let generation = match &effect {
            Effect::CreatePeer { generation }
            | Effect::CreateOffer { generation, .. }
            | Effect::SetLocalDescription { generation, .. }
            | Effect::SetRemoteDescription { generation, .. }
            | Effect::AddTransceiver { generation, .. }
            | Effect::ReplaceTrack { generation, .. }
            | Effect::SendData { generation, .. }
            | Effect::ClosePeer { generation } => Some(*generation),
            Effect::Http(_) => None,
        };
        if let Some(generation) = generation {
            self.callback_generation.set(generation);
        }
        Box::pin(async move {
            match effect {
                Effect::CreatePeer { .. } => {
                    let state = Reflect::get(self.peer.raw(), &"connectionState".into()).ok().and_then(|state| state.as_string());
                    if matches!(state.as_deref(), Some("closed" | "failed")) {
                        self.peer = BrowserPeer::new(self.config.as_ref(), self.sink.clone()).map_err(|e| js_error("recreate peer", e))?;
                        for name in self.transceivers.keys() {
                            self.streams.remove(name);
                        }
                        self.transceivers.clear();
                        self.input_events.borrow_mut().clear();
                    }
                    Ok(EffectResult::None)
                }
                Effect::CreateOffer { restart, .. } => self.peer.create_offer(restart).await.map(EffectResult::Sdp).map_err(|e| js_error("create offer", e)),
                Effect::SetLocalDescription { sdp, .. } => self
                    .peer
                    .set_local_description(&sdp)
                    .await
                    .map(|_| EffectResult::None)
                    .map_err(|e| js_error("set local description", e)),
                Effect::SetRemoteDescription { sdp, .. } => self.peer.set_remote_answer(&sdp).await.map(|_| EffectResult::None).map_err(|e| js_error("set remote description", e)),
                Effect::AddTransceiver { name, kind, direction, simulcast, .. } => {
                    if let Entry::Vacant(entry) = self.transceivers.entry(name) {
                        let kind = match kind {
                            Kind::Audio => "audio",
                            Kind::Video => "video",
                        };
                        let direction = match direction {
                            Direction::SendOnly => RtcRtpTransceiverDirection::Sendonly,
                            Direction::RecvOnly => RtcRtpTransceiverDirection::Recvonly,
                        };
                        let transceiver = self.peer.add_transceiver(kind, direction, simulcast).map_err(|e| js_error("add transceiver", e))?;
                        entry.insert(transceiver);
                    }
                    Ok(EffectResult::None)
                }
                Effect::ReplaceTrack { name, source_id, .. } => {
                    let transceiver = self.transceivers.get(&name).ok_or_else(|| ClientError::InvalidInput(format!("unknown transceiver {name}")))?;
                    let track = match source_id.as_deref() {
                        Some(id) => Some(&self.tracks.get(id).ok_or_else(|| ClientError::InvalidInput(format!("unknown track {id}")))?.0),
                        None => None,
                    };
                    self.peer.replace_track(transceiver, track).await.map(|_| EffectResult::None).map_err(|e| js_error("replace track", e))
                }
                Effect::SendData { data, .. } => self.peer.send_control(&data).map(|_| EffectResult::None).map_err(|e| js_error("send data", e)),
                Effect::ClosePeer { .. } => {
                    self.peer.close();
                    Ok(EffectResult::None)
                }
                Effect::Http(_) => Err(ClientError::InvalidInput("HTTP effects belong to HttpClient".into())),
            }
        })
    }
}
