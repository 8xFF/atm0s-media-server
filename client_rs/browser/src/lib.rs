//! Browser I/O adapter for the generic, Sans-I/O media client.
//!
//! The browser crate owns Web APIs and event-loop scheduling. Session policy
//! and protocol state remain in `atm0s-media-client-core`.

mod http;
mod media;
mod peer;
mod runtime;

pub use http::BrowserHttpClient;
pub use media::{get_user_media, BrowserStream, BrowserTrack};
pub use peer::{BrowserPeer, BrowserWebRtcPeer};
pub use runtime::BrowserRuntime;

/// Ready-to-use generic facade type for browser applications that want to
/// drive the core directly instead of using [`BrowserRuntime`].
pub type BrowserClient = atm0s_media_client_core::Atm0sClient<BrowserHttpClient, BrowserWebRtcPeer>;
