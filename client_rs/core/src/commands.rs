use super::*;

impl Client {
    pub fn command(&mut self, now: Timestamp, command: Command) -> Result<OperationId, ClientError> {
        self.now = now;
        // Stop accepting work before mutating state; queued results are never evicted.
        if !matches!(command, Command::Disconnect) && (self.outputs.len() >= self.cfg.max_outputs || self.operations.len() >= self.cfg.max_pending) {
            return Err(ClientError::QueueFull);
        }
        if matches!(command, Command::Disconnect) {
            self.cancel_operations();
        }
        let op = self.alloc_operation();
        self.operations.insert(op, now.saturating_add(self.cfg.rpc_timeout_ms));
        let result = self.command_inner(op, command);
        if result.is_err() {
            self.operations.remove(&op);
        }
        result
    }

    fn command_inner(&mut self, op: OperationId, command: Command) -> Result<OperationId, ClientError> {
        match command {
            Command::CreateSender { name, kind, config } => {
                self.check_can_negotiate()?;
                if self.senders.iter().any(|x| x.name == name) {
                    return Err(ClientError::InvalidInput("duplicate sender".into()));
                }
                let simulcast = config.simulcast;
                self.senders.push(SenderState {
                    name: name.clone(),
                    kind,
                    source: None,
                    source_metadata: None,
                    source_screen: false,
                    config,
                });
                self.add_transceiver(op, name, kind, Direction::SendOnly, simulcast);
            }
            Command::CreateReceiver { name, kind, config } => {
                self.check_can_negotiate()?;
                if self.receivers.iter().any(|x| x.name == name) {
                    return Err(ClientError::InvalidInput("duplicate receiver".into()));
                }
                self.receivers.push(ReceiverState {
                    name: name.clone(),
                    kind,
                    source: None,
                    config,
                    ready: false,
                });
                self.add_transceiver(op, name, kind, Direction::RecvOnly, false);
            }
            Command::AttachSender { name, source_id } => {
                let s = self.sender_mut(&name)?;
                s.source = Some(source_id);
                let sender = s.clone();
                self.replace_track(op, sender, SenderAction::Attach);
            }
            Command::AttachSenderWithMetadata { name, source_id, metadata, screen } => {
                let s = self.sender_mut(&name)?;
                s.source = Some(source_id);
                s.source_metadata = metadata;
                s.source_screen = screen;
                let sender = s.clone();
                self.replace_track(op, sender, SenderAction::Attach);
            }
            Command::DetachSender { name } => {
                let s = self.sender_mut(&name)?;
                s.source = None;
                s.source_metadata = None;
                s.source_screen = false;
                let sender = s.clone();
                self.replace_track(op, sender, SenderAction::Detach);
            }
            Command::ConfigureSender { name, config } => {
                let s = self.sender_mut(&name)?;
                s.config = config;
                let request = sender_request(s, SenderAction::Config);
                self.send_if_connected(op, request, ResponseKind::Sender);
            }
            Command::AttachReceiver { name, source } => {
                let r = self.receiver_mut(&name)?;
                r.source = Some(source);
                let request = receiver_request(r, ReceiverAction::Attach);
                self.send_if_connected(op, request, ResponseKind::Receiver);
            }
            Command::DetachReceiver { name } => {
                let r = self.receiver_mut(&name)?;
                r.source = None;
                let request = receiver_request(r, ReceiverAction::Detach);
                self.send_if_connected(op, request, ResponseKind::Receiver);
            }
            Command::ConfigureReceiver { name, config } => {
                let r = self.receiver_mut(&name)?;
                r.config = config;
                let request = receiver_request(r, ReceiverAction::Config);
                self.send_if_connected(op, request, ResponseKind::Receiver);
            }
            Command::Connect { gateway, token, offer, version, join } => {
                if !matches!(self.session, SessionState::New | SessionState::Failed | SessionState::Closed) {
                    return Err(ClientError::InvalidState("connect"));
                }
                self.conn_id = None;
                self.ice_lite = false;
                self.ice_ready = false;
                self.ice_candidates.clear();
                self.gateway = Some(gateway);
                self.token = Some(token);
                self.join_config = join;
                self.pending_local_sdp = offer.clone();
                self.generation += 1;
                self.session = SessionState::Connecting;
                self.connect_pending = Some(op);
                self.connect_version = version;
                self.connect_remote_ready = false;
                self.connect_channel_ready = false;
                self.event(ClientEvent::SessionChanged(self.session));
                self.connect_preparation.clear();
                if offer.is_none() {
                    let generation = self.generation;
                    self.connect_preparation.push_back(Effect::CreatePeer { generation });
                    for sender in &self.senders {
                        self.connect_preparation.push_back(Effect::AddTransceiver {
                            generation,
                            name: sender.name.clone(),
                            kind: sender.kind,
                            direction: Direction::SendOnly,
                            simulcast: sender.config.simulcast,
                        });
                        if sender.source.is_some() {
                            self.connect_preparation.push_back(Effect::ReplaceTrack {
                                generation,
                                name: sender.name.clone(),
                                source_id: sender.source.clone(),
                            });
                        }
                    }
                    for receiver in &self.receivers {
                        self.connect_preparation.push_back(Effect::AddTransceiver {
                            generation,
                            name: receiver.name.clone(),
                            kind: receiver.kind,
                            direction: Direction::RecvOnly,
                            simulcast: false,
                        });
                    }
                }
                self.advance_connect(op);
            }
            Command::RestartIce { offer } => {
                if self.conn_id.is_none() || self.restart_pending.is_some() || self.negotiation_pending.is_some() || !matches!(self.session, SessionState::Connected | SessionState::Reconnecting) {
                    return Err(ClientError::InvalidState("restart ICE"));
                }
                self.ice_ready = false;
                self.ice_candidates.clear();
                self.session = SessionState::Reconnecting;
                self.restart_pending = Some(op);
                self.pending_local_sdp = offer.clone();
                self.event(ClientEvent::SessionChanged(self.session));
                if let Some(offer) = offer {
                    self.send_connection_request(op, &offer);
                } else {
                    self.effect(
                        op,
                        Effect::CreateOffer {
                            generation: self.generation,
                            restart: true,
                        },
                    );
                }
            }
            Command::Join { info, token } => {
                if self.session != SessionState::Connected {
                    return Err(ClientError::InvalidState("join"));
                }
                self.token = Some(token.clone());
                self.join_config = Some(info.clone());
                self.room = Some(RoomInfo {
                    room: info.room.clone(),
                    peer: info.peer.clone(),
                    metadata: info.metadata.clone(),
                });
                self.event(ClientEvent::RoomChanged(self.room.clone()));
                let req = session_request(session::request::session::Request::Join(session::request::session::Join { info: Some(join_proto(&info)), token }));
                self.send_rpc(op, req, ResponseKind::Session);
            }
            Command::Leave => {
                let req = session_request(session::request::session::Request::Leave(session::request::session::Leave {}));
                self.send_rpc(op, req, ResponseKind::Session);
                self.room = None;
                self.join_config = None;
                self.event(ClientEvent::RoomChanged(None));
            }
            Command::CreateMessageChannel { label, publish } => {
                self.channels.insert(label.clone(), publish);
                if publish {
                    self.rpc_followups.insert(op, message_request(&label, MessageAction::StartPub));
                }
                self.send_rpc(op, message_request(&label, MessageAction::Sub), ResponseKind::Message);
            }
            Command::SetMessagePublishing { label, enabled } => {
                let Some(publishing) = self.channels.get_mut(&label) else {
                    return Err(ClientError::InvalidInput("unknown channel".into()));
                };
                *publishing = enabled;
                let action = if enabled {
                    MessageAction::StartPub
                } else {
                    MessageAction::StopPub
                };
                self.send_rpc(op, message_request(&label, action), ResponseKind::Message);
            }
            Command::PublishMessage { label, data } => {
                if data.len() > self.cfg.max_message_size {
                    return Err(ClientError::InvalidInput("message too large".into()));
                }
                if self.channels.get(&label) != Some(&true) {
                    return Err(ClientError::InvalidState("channel is not publishing"));
                }
                self.send_rpc(op, message_request(&label, MessageAction::Pub(data)), ResponseKind::Message);
            }
            Command::CloseMessageChannel { label } => {
                let action = if self.channels.remove(&label).unwrap_or(false) {
                    self.rpc_followups.insert(op, message_request(&label, MessageAction::Unsub));
                    MessageAction::StopPub
                } else {
                    MessageAction::Unsub
                };
                self.send_rpc(op, message_request(&label, action), ResponseKind::Message);
            }
            Command::MixerAttach { sources } => {
                self.send_rpc(op, feature_request(sources, true), ResponseKind::Mixer);
            }
            Command::MixerDetach { sources } => {
                self.send_rpc(op, feature_request(sources, false), ResponseKind::Mixer);
            }
            Command::Disconnect => {
                if self.session == SessionState::Closed {
                    self.complete(op, Ok(OperationResult::Disconnected));
                } else {
                    self.close_local(op);
                }
            }
        }
        Ok(op)
    }

    fn sender_mut(&mut self, name: &str) -> Result<&mut SenderState, ClientError> {
        self.senders.iter_mut().find(|x| x.name == name).ok_or_else(|| ClientError::InvalidInput("unknown sender".into()))
    }

    fn receiver_mut(&mut self, name: &str) -> Result<&mut ReceiverState, ClientError> {
        self.receivers.iter_mut().find(|x| x.name == name).ok_or_else(|| ClientError::InvalidInput("unknown receiver".into()))
    }

    fn check_can_negotiate(&self) -> Result<(), ClientError> {
        if self.session == SessionState::Connected && self.negotiation_pending.is_some() {
            return Err(ClientError::InvalidState("negotiation in progress"));
        }
        Ok(())
    }

    // Before connecting, commands only update the state that Connect will send.
    fn add_transceiver(&mut self, op: OperationId, name: String, kind: Kind, direction: Direction, simulcast: bool) {
        if self.session != SessionState::Connected {
            return self.complete(op, Ok(OperationResult::Updated));
        }
        self.negotiation_pending = Some(op);
        self.effect(
            op,
            Effect::AddTransceiver {
                generation: self.generation,
                name,
                kind,
                direction,
                simulcast,
            },
        );
    }

    /// Swap the local track first, then tell the server once that succeeded.
    fn replace_track(&mut self, op: OperationId, sender: SenderState, action: SenderAction) {
        if self.session != SessionState::Connected {
            return self.complete(op, Ok(OperationResult::Updated));
        }
        let request = sender_request(&sender, action);
        let replace = self.effect(
            op,
            Effect::ReplaceTrack {
                generation: self.generation,
                name: sender.name,
                source_id: sender.source,
            },
        );
        if self.pending.contains_key(&replace) {
            self.deferred_sender.insert(replace, (op, request));
        }
    }

    fn send_if_connected(&mut self, op: OperationId, request: session::Request, kind: ResponseKind) {
        if self.session == SessionState::Connected {
            self.send_rpc(op, request, kind);
        } else {
            self.complete(op, Ok(OperationResult::Updated));
        }
    }
}
