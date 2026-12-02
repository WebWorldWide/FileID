use crate::error::{Error, Result};
use rustls::RootCertStore;
use rustls::crypto::ring;
use rustls_pki_types::CertificateDer;
use rustls_pki_types::pem::PemObject;
use std::sync::Arc;
use tokio_rustls::TlsConnector;

/// The certificate authorities a client trusts.
#[derive(Debug, Clone)]
pub struct TrustRoots {
    store: RootCertStore,
}

impl TrustRoots {
    /// Trusts nothing, so every https handshake fails.
    pub fn empty() -> Self {
        Self {
            store: RootCertStore::empty(),
        }
    }

    /// Trusts exactly the given PEM-encoded certificates.
    pub fn from_pem<'a>(pems: impl IntoIterator<Item = &'a [u8]>) -> Result<Self> {
        let mut store = RootCertStore::empty();
        for pem in pems {
            let mut found = false;
            for der in CertificateDer::pem_slice_iter(pem) {
                let der = der.map_err(|e| Error::Config(format!("reading trusted root: {e}")))?;
                store
                    .add(der)
                    .map_err(|e| Error::Config(format!("adding trusted root: {e}")))?;
                found = true;
            }
            if !found {
                return Err(Error::Config(
                    "trusted root PEM holds no certificate".into(),
                ));
            }
        }
        Ok(Self { store })
    }

    /// The operating system's trust store plus the bundled Mozilla roots.
    pub fn system() -> Self {
        let mut store = RootCertStore::empty();
        store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        for der in rustls_native_certs::load_native_certs().certs {
            let _ = store.add(der);
        }
        Self { store }
    }

    pub(crate) fn connector(self) -> Result<TlsConnector> {
        let provider = Arc::new(ring::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| Error::Config(e.to_string()))?
            .with_root_certificates(self.store)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(TlsConnector::from(Arc::new(config)))
    }
}
