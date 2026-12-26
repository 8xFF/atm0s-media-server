use crate::*;
use media_server_protocol::protobuf::{features, gateway, session, shared};

#[derive(Clone, Copy)]
pub(crate) enum ResponseKind {
    Session,
    Sender,
    Receiver,
    Message,
    Mixer,
}
pub(crate) fn response_matches(kind: ResponseKind, response: &session::response::Response) -> bool {
    matches!(
        (kind, response),
        (ResponseKind::Session, session::response::Response::Session(_))
            | (ResponseKind::Sender, session::response::Response::Sender(_))
            | (ResponseKind::Receiver, session::response::Response::Receiver(_))
            | (ResponseKind::Message, session::response::Response::MessageChannel(_))
            | (ResponseKind::Mixer, session::response::Response::Features(_))
    )
}
fn source_proto(s: &Source) -> shared::receiver::Source {
    shared::receiver::Source {
        peer: s.peer.clone(),
        track: s.track.clone(),
    }
}
fn sender_config(s: &SenderState) -> shared::sender::Config {
    shared::sender::Config {
        priority: s.config.priority,
        bitrate: s.config.bitrate,
    }
}
fn sender_source(s: &SenderState) -> Option<shared::sender::Source> {
    s.source.as_ref().map(|id| shared::sender::Source {
        id: id.clone(),
        screen: s.source_screen,
        metadata: s.source_metadata.clone(),
    })
}
fn receiver_config(r: &ReceiverState) -> shared::receiver::Config {
    shared::receiver::Config {
        priority: r.config.priority,
        max_spatial: r.config.max_spatial,
        max_temporal: r.config.max_temporal,
        min_spatial: r.config.min_spatial,
        min_temporal: r.config.min_temporal,
    }
}
fn tracks_proto(senders: &[SenderState], receivers: &[ReceiverState]) -> shared::Tracks {
    shared::Tracks {
        receivers: receivers
            .iter()
            .map(|r| shared::Receiver {
                kind: r.kind.into(),
                name: r.name.clone(),
                state: Some(shared::receiver::State {
                    config: Some(receiver_config(r)),
                    source: r.source.as_ref().map(source_proto),
                }),
            })
            .collect(),
        senders: senders
            .iter()
            .map(|s| shared::Sender {
                kind: s.kind.into(),
                name: s.name.clone(),
                state: Some(shared::sender::State {
                    config: Some(sender_config(s)),
                    source: sender_source(s),
                }),
            })
            .collect(),
    }
}
pub(crate) fn join_proto(j: &JoinConfig) -> session::RoomJoin {
    session::RoomJoin {
        room: j.room.clone(),
        peer: j.peer.clone(),
        publish: Some(shared::RoomInfoPublish {
            peer: j.publish_peer,
            tracks: j.publish_tracks,
        }),
        subscribe: Some(shared::RoomInfoSubscribe {
            peers: j.subscribe_peers,
            tracks: j.subscribe_tracks,
        }),
        features: j.mixer.as_ref().map(|m| features::Config {
            mixer: Some(features::mixer::Config {
                mode: m.mode,
                outputs: (0..m.outputs).map(|i| format!("audio_{i}")).collect(),
                sources: m.sources.iter().map(source_proto).collect(),
            }),
        }),
        metadata: j.metadata.clone(),
    }
}
pub(crate) fn gateway_request(version: &str, join: Option<&JoinConfig>, senders: &[SenderState], receivers: &[ReceiverState], sdp: &str) -> gateway::ConnectRequest {
    gateway::ConnectRequest {
        version: version.into(),
        join: join.map(join_proto),
        tracks: Some(tracks_proto(senders, receivers)),
        sdp: sdp.into(),
    }
}
pub(crate) fn update_sdp_request(senders: &[SenderState], receivers: &[ReceiverState], sdp: &str) -> session::Request {
    session_request(session::request::session::Request::Sdp(session::request::session::UpdateSdp {
        tracks: Some(tracks_proto(senders, receivers)),
        sdp: sdp.into(),
    }))
}
fn request(request: session::request::Request) -> session::Request {
    session::Request { req_id: 0, request: Some(request) }
}
pub(crate) fn session_request(r: session::request::session::Request) -> session::Request {
    request(session::request::Request::Session(session::request::Session { request: Some(r) }))
}
pub(crate) enum ReceiverAction {
    Attach,
    Detach,
    Config,
}
pub(crate) fn receiver_request(r: &ReceiverState, action: ReceiverAction) -> session::Request {
    use session::request::receiver::{Attach, Detach, Request};
    let action = match action {
        ReceiverAction::Attach => Request::Attach(Attach {
            source: r.source.as_ref().map(source_proto),
            config: Some(receiver_config(r)),
        }),
        ReceiverAction::Detach => Request::Detach(Detach {}),
        ReceiverAction::Config => Request::Config(receiver_config(r)),
    };
    request(session::request::Request::Receiver(session::request::Receiver {
        name: r.name.clone(),
        request: Some(action),
    }))
}
pub(crate) enum SenderAction {
    Attach,
    Detach,
    Config,
}
pub(crate) fn sender_request(s: &SenderState, action: SenderAction) -> session::Request {
    use session::request::sender::{Attach, Detach, Request};
    let action = match action {
        SenderAction::Attach => Request::Attach(Attach {
            source: sender_source(s),
            config: Some(sender_config(s)),
        }),
        SenderAction::Detach => Request::Detach(Detach {}),
        SenderAction::Config => Request::Config(sender_config(s)),
    };
    request(session::request::Request::Sender(session::request::Sender {
        name: s.name.clone(),
        request: Some(action),
    }))
}
pub(crate) enum MessageAction {
    StartPub,
    StopPub,
    Sub,
    Unsub,
    Pub(Vec<u8>),
}
pub(crate) fn message_request(label: &str, action: MessageAction) -> session::Request {
    use session::request::message_channel::{Publish, Request, StartPublish, StopPublish, Subscribe, Unsubscribe};
    let action = match action {
        MessageAction::StartPub => Request::StartPub(StartPublish {}),
        MessageAction::StopPub => Request::StopPub(StopPublish {}),
        MessageAction::Sub => Request::Sub(Subscribe {}),
        MessageAction::Unsub => Request::Unsub(Unsubscribe {}),
        MessageAction::Pub(data) => Request::Pub(Publish { data }),
    };
    request(session::request::Request::MessageChannel(session::request::MessageChannel {
        label: label.into(),
        request: Some(action),
    }))
}
pub(crate) fn feature_request(sources: Vec<Source>, attach: bool) -> session::Request {
    use features::mixer::request::{Attach, Detach, Request};
    let sources = sources.iter().map(source_proto).collect();
    let action = if attach {
        Request::Attach(Attach { sources })
    } else {
        Request::Detach(Detach { sources })
    };
    request(session::request::Request::Features(features::Request {
        request: Some(features::request::Request::Mixer(features::mixer::Request { request: Some(action) })),
    }))
}
