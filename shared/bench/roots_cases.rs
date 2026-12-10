// Shared by both trust-root benchmark binaries. Each defines `system`, `hatch` and `loopback`, the root stores
// fileid-http and the engine built before and after the bundled Mozilla roots (webpki-roots) left: the default
// client's roots, the `FILEID_DISABLE_TLS_PINNING=1` roots, and the llama-server loopback client's roots. `system`
// and `hatch` take the OS certificates already loaded: reading the OS store (`native_load`) is the same call on both
// sides and its run-to-run spread (keychain IPC on macOS) would hide the work that differs.

use bench_util::{CountingAlloc, load_average, peak_rss_bytes, quantile, record};
use rustls::RootCertStore;
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::ServerCertVerifier;
use rustls::crypto::ring;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

use crate::{hatch, loopback, system};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const BATCHES: usize = 7;

const TEST_CA_PEM: &[u8] = include_bytes!("../crates/fileid-http/testdata/ca.pem");
const LEAF_PEM: &[u8] = include_bytes!("../crates/fileid-http/testdata/server.pem");

pub const PINNED: [&[u8]; 11] = [
    include_bytes!("../security/pinned-roots/amazon-root-ca-1.pem"),
    include_bytes!("../security/pinned-roots/amazon-root-ca-2.pem"),
    include_bytes!("../security/pinned-roots/amazon-root-ca-3.pem"),
    include_bytes!("../security/pinned-roots/amazon-root-ca-4.pem"),
    include_bytes!("../security/pinned-roots/digicert-global-g2.pem"),
    include_bytes!("../security/pinned-roots/digicert-global-g3.pem"),
    include_bytes!("../security/pinned-roots/isrg-root-x1.pem"),
    include_bytes!("../security/pinned-roots/isrg-root-x2.pem"),
    include_bytes!("../security/pinned-roots/starfield-services-g2.pem"),
    include_bytes!("../security/pinned-roots/usertrust-ecc.pem"),
    include_bytes!("../security/pinned-roots/usertrust-rsa.pem"),
];

pub fn native() -> Vec<CertificateDer<'static>> {
    rustls_native_certs::load_native_certs().certs
}

pub fn add_pem(store: &mut RootCertStore, pem: &[u8]) {
    for der in CertificateDer::pem_slice_iter(pem) {
        store.add(der.unwrap()).unwrap();
    }
}

/// fileid-http's `TrustRoots::client_config`, unchanged by the switch.
fn client_config(store: RootCertStore) -> Arc<rustls::ClientConfig> {
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(store)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Arc::new(config)
}

fn ns_per_op(ops: usize, mut work: impl FnMut() -> usize) -> f64 {
    black_box(work());
    let mut times = Vec::with_capacity(BATCHES);
    for _ in 0..BATCHES {
        let start = Instant::now();
        black_box(work());
        times.push(start.elapsed().as_secs_f64() * 1e9 / ops as f64);
    }
    quantile(&times, 0.5)
}

pub fn main(impl_name: &str) {
    let load = load_average();
    if std::env::args().any(|arg| arg == "--rss-only") {
        let config = client_config(hatch(native()));
        record!("impl" => impl_name, "case" => "rss_hatch_only", "anchors" => config.alpn_protocols.len(),
            "peak_rss_bytes" => peak_rss_bytes());
        return;
    }
    let emit = |case: &str, anchors: usize, ns: f64, ops: usize| {
        record!("impl" => impl_name, "case" => case, "anchors" => anchors, "ns_per_op" => ns, "ops" => ops,
            "runs" => BATCHES, "load_start" => load, "load_end" => load_average());
    };

    let mut pinned = RootCertStore::empty();
    for pem in PINNED {
        add_pem(&mut pinned, pem);
    }
    let held = |store: &RootCertStore| {
        pinned
            .roots
            .iter()
            .filter(|pin| {
                store
                    .roots
                    .iter()
                    .any(|a| a.subject_public_key_info == pin.subject_public_key_info)
            })
            .count()
    };
    let os = native();
    record!("impl" => impl_name, "case" => "pinned_roots_held", "system" => held(&system(os.clone())),
        "hatch" => held(&hatch(os.clone())), "of" => pinned.len());

    for (case, build) in [
        (
            "heap_hatch_client_config",
            &(|| client_config(hatch(native()))) as &dyn Fn() -> Arc<rustls::ClientConfig>,
        ),
        ("heap_loopback_client_config", &|| client_config(loopback())),
    ] {
        CountingAlloc::enable();
        let config = build();
        let (live, peak) = (CountingAlloc::live(), CountingAlloc::peak());
        CountingAlloc::disable();
        drop(config);
        record!("impl" => impl_name, "case" => case, "live_bytes" => live, "peak_bytes" => peak);
    }

    let ns = ns_per_op(10, || (0..10).map(|_| native().len()).sum());
    emit("native_load", os.len(), ns, 10);

    let ops = 200;
    let anchors = system(os.clone()).len();
    let ns = ns_per_op(ops, || (0..ops).map(|_| system(black_box(os.clone())).len()).sum());
    emit("system_store", anchors, ns, ops);

    let anchors = hatch(os.clone()).len();
    let ns = ns_per_op(ops, || {
        (0..ops)
            .map(|_| client_config(hatch(black_box(os.clone()))).alpn_protocols.len())
            .sum()
    });
    emit("hatch_client_config", anchors, ns, ops);

    let anchors = loopback().len();
    let ns = ns_per_op(10, || {
        (0..10).map(|_| client_config(loopback()).alpn_protocols.len()).sum()
    });
    emit("loopback_client_config", anchors, ns, 10);

    let leaf = CertificateDer::from_pem_slice(LEAF_PEM).unwrap();
    let name = ServerName::try_from("localhost").unwrap();
    let now = UnixTime::now();
    let verifier = |store: RootCertStore| {
        WebPkiServerVerifier::builder_with_provider(Arc::new(store), Arc::new(ring::default_provider()))
            .build()
            .unwrap()
    };

    let mut trusted = hatch(os.clone());
    add_pem(&mut trusted, TEST_CA_PEM);
    let anchors = trusted.len();
    let trusted = verifier(trusted);
    assert!(trusted.verify_server_cert(&leaf, &[], &name, &[], now).is_ok());
    let ops = 2000;
    let ns = ns_per_op(ops, || {
        (0..ops)
            .filter(|_| {
                trusted
                    .verify_server_cert(black_box(&leaf), &[], &name, &[], now)
                    .is_ok()
            })
            .count()
    });
    emit("verify_chain_trusted", anchors, ns, ops);

    let untrusted = hatch(os);
    let anchors = untrusted.len();
    let untrusted = verifier(untrusted);
    assert!(untrusted.verify_server_cert(&leaf, &[], &name, &[], now).is_err());
    let ns = ns_per_op(ops, || {
        (0..ops)
            .filter(|_| {
                untrusted
                    .verify_server_cert(black_box(&leaf), &[], &name, &[], now)
                    .is_err()
            })
            .count()
    });
    emit("verify_chain_unknown_issuer", anchors, ns, ops);

    record!("impl" => impl_name, "case" => "summary", "peak_rss_bytes" => peak_rss_bytes(),
        "load_start" => load, "load_end" => load_average());
}
