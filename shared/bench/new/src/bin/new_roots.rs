//! fileid-http's trust roots after the switch: the OS store alone for the default client and the pinning escape
//! hatch, and no roots for the loopback client.

#[path = "../../../roots_cases.rs"]
mod cases;

use rustls::RootCertStore;
use rustls_pki_types::CertificateDer;

pub fn system(native: Vec<CertificateDer<'static>>) -> RootCertStore {
    let mut store = RootCertStore::empty();
    for der in native {
        let _ = store.add(der);
    }
    store
}

pub fn hatch(native: Vec<CertificateDer<'static>>) -> RootCertStore {
    system(native)
}

pub fn loopback() -> RootCertStore {
    RootCertStore::empty()
}

fn main() {
    cases::main("in-house");
}
