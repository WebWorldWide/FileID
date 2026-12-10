//! fileid-http's trust roots before the switch: webpki-roots 1.0.10 (the bundled Mozilla roots) plus the OS store
//! through rustls-native-certs 0.8.3, for the default client, the pinning escape hatch and the loopback client alike.

#[path = "../../../roots_cases.rs"]
mod cases;

use rustls::RootCertStore;
use rustls_pki_types::CertificateDer;

pub fn system(native: Vec<CertificateDer<'static>>) -> RootCertStore {
    let mut store = RootCertStore::empty();
    store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for der in native {
        let _ = store.add(der);
    }
    store
}

pub fn hatch(native: Vec<CertificateDer<'static>>) -> RootCertStore {
    system(native)
}

pub fn loopback() -> RootCertStore {
    system(cases::native())
}

fn main() {
    cases::main("webpki-roots");
}
