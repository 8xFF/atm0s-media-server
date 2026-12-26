//! Scenarios selected in the example page. Each one drives the shared Rust BrowserRuntime.

pub mod audio_mixer_auto;
pub mod audio_mixer_manual;
pub mod echo_fast;
pub mod echo_lazy;
pub mod echo_restart_ice;
pub mod echo_simulcast;
pub mod multi_track_receivers;
pub mod switch_sender_track;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    EchoFast,
    EchoLazy,
    EchoSimulcast,
    RestartIce,
    SwitchSenderTrack,
    MultiTrackReceivers,
    AudioMixerAuto,
    AudioMixerManual,
}

impl Scenario {
    pub fn is_mixer(self) -> bool {
        matches!(self, Self::AudioMixerAuto | Self::AudioMixerManual)
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "echo_fast" => Self::EchoFast,
            "echo_lazy" => Self::EchoLazy,
            "echo_simulcast" => Self::EchoSimulcast,
            "echo_restart_ice" => Self::RestartIce,
            "switch_sender_track" => Self::SwitchSenderTrack,
            "multi_track_receivers" => Self::MultiTrackReceivers,
            "audio_mixer_auto" => Self::AudioMixerAuto,
            "audio_mixer_manual" => Self::AudioMixerManual,
            _ => return None,
        })
    }
}
