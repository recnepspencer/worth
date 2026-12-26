//! Remote capability plugins: a plugin runs in its own process, under its
//! own workload principal, and touches the home only through what its
//! signed manifest declares. [`PluginManifest`] is that declaration,
//! validated once at the boundary; [`PluginHost`] installs it, suspends it
//! across governance, identity and work in one call, and binds its job
//! lanes and webhook providers; [`PluginSession`] is all plugin code holds.
mod codec;
mod host;
mod lifecycle;
mod manifest;
mod provision;
mod record;
mod section;
mod session;

pub use host::PluginHost;
pub use manifest::{
    GrantSpec, PluginAdmission, PluginId, PluginManifest, PluginManifestSpec,
    VerifiedPluginManifest, WebhookRouteSpec,
};
pub use record::{InstalledPlugin, PluginProgram, PluginRecord, PluginState};
pub use section::{PluginSection, SectionSchema};
pub use session::PluginSession;
