//! Application services for configuration sessions.

pub mod backends;
pub mod service;
pub mod wire;

use std::sync::Arc;

use crate::local_hermes::LocalHermes;

pub use backends::{ConfigureBackends, SiblingBackends};
pub use service::ConfigureService;

pub type Service = ConfigureService<SiblingBackends>;

/// Build the existing owner adapters for one already-connected profile.
pub(crate) async fn discover_service(
    local: &LocalHermes,
    client: hermes_client::Client,
    profile: String,
    consent: crate::connectors::ConnectorsConsent,
) -> Option<Arc<Service>> {
    let gateway = local.discover().await.ok()?;
    gateway.endpoint().resolve_profile(&profile).ok()?;
    // The adapters check the immutable served-profile list before minting.
    let backends = SiblingBackends::new(
        crate::settings::service_for(&gateway),
        client.clone(),
        consent,
        Some(gateway.origin()),
        gateway.profiles(),
        gateway.minters(),
    );
    Some(Arc::new(ConfigureService::new(
        Some(client),
        backends,
        profile,
    )))
}
