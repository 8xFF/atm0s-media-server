//! Deterministic scripted adapter for the client core.

use atm0s_media_client_core::{ClientError, Effect, EffectResult, HttpClient, HttpRequest, HttpResponse, Input, LocalFuture, WebRtcPeer};
use std::collections::{HashMap, VecDeque};

#[derive(Default)]
pub struct MockHttp {
    pub requests: Vec<HttpRequest>,
    pub responses: VecDeque<Result<HttpResponse, ClientError>>,
}
impl HttpClient for MockHttp {
    fn request(&mut self, request: HttpRequest) -> LocalFuture<'_, HttpResponse> {
        self.requests.push(request);
        let result = self.responses.pop_front().unwrap_or(Err(ClientError::Transport("no scripted HTTP response".into())));
        Box::pin(async move { result })
    }
}

#[derive(Default)]
pub struct MockPeer {
    pub effects: Vec<Effect>,
    pub results: VecDeque<Result<EffectResult, ClientError>>,
    pub inputs: VecDeque<Input>,
    pub tracks: HashMap<String, String>,
}
impl WebRtcPeer for MockPeer {
    type Track = String;
    fn poll_input(&mut self) -> Option<Input> {
        self.inputs.pop_front()
    }
    fn register_track(&mut self, id: String, track: Self::Track) -> Result<(), ClientError> {
        self.tracks.insert(id, track);
        Ok(())
    }
    fn execute(&mut self, effect: Effect) -> LocalFuture<'_, EffectResult> {
        self.effects.push(effect);
        let result = self.results.pop_front().unwrap_or(Ok(EffectResult::None));
        Box::pin(async move { result })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use atm0s_media_client_core::{Atm0sClient, Client, ClientConfig, ClientEvent, Command, OperationResult, RtcEvent, RtcEventEnvelope, SessionState};
    use prost::Message;

    #[test]
    fn generic_facade_uses_distinct_http_and_peer_adapters() {
        let mut http = MockHttp::default();
        let response = media_server_protocol::protobuf::gateway::ConnectResponse {
            conn_id: "c".into(),
            sdp: "answer".into(),
            ice_lite: true,
        };
        http.responses.push_back(Ok(HttpResponse {
            status: 200,
            body: response.encode_to_vec(),
        }));
        let peer = MockPeer::default();
        let mut client = Atm0sClient::new(Client::new(ClientConfig::default()), http, peer);
        client.register_track("microphone", "track-handle".into()).unwrap();
        let operation = client
            .command(
                0,
                Command::Connect {
                    gateway: "http://gateway".into(),
                    token: "t".into(),
                    offer: Some("offer".into()),
                    version: "mock".into(),
                    join: None,
                },
            )
            .unwrap();
        futures::executor::block_on(client.pump()).unwrap();
        assert_eq!(client.http.requests.len(), 1);
        assert_eq!(client.peer.tracks.get("microphone").map(String::as_str), Some("track-handle"));
        assert!(client.peer.effects.iter().any(|effect| matches!(effect, Effect::SetLocalDescription { .. })));
        assert_eq!(client.core.snapshot().session, SessionState::Connecting);
        client.peer.inputs.push_back(Input::Rtc(RtcEventEnvelope {
            generation: client.core.generation(),
            event: RtcEvent::DataChannelOpen,
        }));
        futures::executor::block_on(client.pump()).unwrap();
        assert_eq!(client.core.snapshot().session, SessionState::Connected);
        let completions: Vec<_> = std::iter::from_fn(|| client.poll_event())
            .filter_map(|event| match event {
                ClientEvent::OperationCompleted { id, result } if id == operation => Some(result),
                _ => None,
            })
            .collect();
        assert!(matches!(completions.as_slice(), [Ok(OperationResult::Connected)]));
    }
}
