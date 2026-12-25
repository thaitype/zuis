//! The one TLS provider (ring) for every HTTP client of zuis.

use std::sync::Once;

static PROVIDER: Once = Once::new();

/// Installs ring as the process's TLS provider, once. Another provider that is
/// already installed stays.
pub fn install_provider() {
    PROVIDER.call_once(|| {
        // Without the post-quantum key exchange that the newer name brings in.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// A client builder with the provider in place.
pub fn builder() -> reqwest::ClientBuilder {
    install_provider();
    reqwest::Client::builder()
}

/// A default client with the provider in place.
pub fn client() -> reqwest::Client {
    install_provider();
    reqwest::Client::new()
}
