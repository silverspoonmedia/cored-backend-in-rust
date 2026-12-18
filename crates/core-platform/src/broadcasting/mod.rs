//! Broadcasting — `App\Support\Broadcasting` plus the kernel's own realtime publishers.
//!
//! The kernel owns four seams, and each exists for a reason the PHP source states:
//!
//! | Seam | Answer |
//! | --- | --- |
//! | [`ChannelRegistrar`] + [`ChannelRegistrarRegistry`] | a packaged domain declares its `Broadcast::channel()` entries; the host channel file never imports a package model |
//! | [`BroadcastConnection`](connection) | whether realtime is usable, and the client-safe Echo options (no secrets) |
//! | [`BroadcastAuthEndpoint`] | the one browser-facing auth path, so the route and every `authEndpoint` cannot drift |
//! | [`DomainAccessRealtime`], [`ProductActivationRealtime`], [`SettingsRealtime`] | fire after a mutation, gated on a configured driver |
//!
//! Realtime delivery is optional by design: a host with no websocket server keeps working,
//! because every publisher asks [`connection::is_configured`] first and every event is
//! `ShouldBroadcastNow` in PHP (`immediately` here).

pub mod connection;
pub mod endpoint;
pub mod events;
pub mod realtime;
pub mod registry;

pub use connection::{
    ClientSocketOptions, client_config, client_socket_host, is_configured, socket_client_config,
    uses_realtime_notifications,
};
pub use endpoint::BroadcastAuthEndpoint;
pub use events::{DomainVisibilityChanged, ProductActivationChanged, SettingsGroupChanged};
pub use realtime::{DomainAccessRealtime, ProductActivationRealtime, SettingsRealtime};
pub use registry::{
    ChannelRegistrar, ChannelRegistrarRegistry, apply as apply_registered, register as register_channel,
};
