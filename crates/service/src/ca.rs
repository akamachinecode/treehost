//! Treehost's local certificate authority, and certificates for each
//! `.localhost` name, made when a browser first asks for them.

use crate::home::{Home, write_private};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, SanType,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use time::{Duration, OffsetDateTime};

/// The authority's name, as browsers and keychains show it.
pub const CA_NAME: &str = "Treehost Local CA";

/// The local certificate authority.
pub struct Ca {
    issuer: Issuer<'static, KeyPair>,
    /// The authority's certificate, PEM.
    pub cert_pem: String,
    /// Where it is on disk, for keychains and `NODE_EXTRA_CA_CERTS`.
    pub cert_path: PathBuf,
}

impl std::fmt::Debug for Ca {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ca")
            .field("cert_path", &self.cert_path)
            .finish()
    }
}

fn ca_params() -> CertificateParams {
    let mut p = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, CA_NAME);
    dn.push(DnType::OrganizationName, "Treehost");
    p.distinguished_name = dn;
    p.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    p.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::CrlSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    // It can only ever vouch for localhost and its subdomains, even if its key leaks.
    p.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::DnsName("localhost".into()),
            GeneralSubtree::IpAddress(CidrSubnet::V4([127, 0, 0, 0], [255, 0, 0, 0])),
        ],
        excluded_subtrees: vec![],
    });
    p
}

impl Ca {
    /// Loads the authority, or makes it the first time. The key never leaves
    /// the service's folder and only its owner can read it.
    pub fn load_or_create(home: &Home) -> Result<Ca, String> {
        let dir = home.root().join("ca");
        let cert_path = dir.join("ca.pem");
        let key_path = dir.join("ca-key.pem");
        if let (Ok(cert_pem), Ok(key_pem)) = (
            std::fs::read_to_string(&cert_path),
            std::fs::read_to_string(&key_path),
        ) {
            let key = KeyPair::from_pem(&key_pem).map_err(|e| e.to_string())?;
            return Ok(Ca {
                issuer: Issuer::new(ca_params(), key),
                cert_pem,
                cert_path,
            });
        }
        let key = KeyPair::generate().map_err(|e| e.to_string())?;
        let mut params = ca_params();
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::days(1);
        params.not_after = now + Duration::days(3650);
        let cert = params.self_signed(&key).map_err(|e| e.to_string())?;
        let cert_pem = cert.pem();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        write_private(&key_path, key.serialize_pem().as_bytes()).map_err(|e| e.to_string())?;
        std::fs::write(&cert_path, &cert_pem).map_err(|e| e.to_string())?;
        Ok(Ca {
            issuer: Issuer::new(ca_params(), key),
            cert_pem,
            cert_path,
        })
    }

    /// A certificate for one host name, signed by the authority, with `key`.
    pub fn issue(&self, host: &str, key: &KeyPair) -> Result<CertificateDer<'static>, String> {
        let mut p = CertificateParams::new(vec![host.to_owned()]).map_err(|e| e.to_string())?;
        if host == "localhost" {
            p.subject_alt_names
                .push(SanType::IpAddress(std::net::IpAddr::from([127, 0, 0, 1])));
        }
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, host);
        p.distinguished_name = dn;
        let now = OffsetDateTime::now_utc();
        p.not_before = now - Duration::days(1);
        p.not_after = now + Duration::days(397);
        p.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        p.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        let cert = p.signed_by(key, &self.issuer).map_err(|e| e.to_string())?;
        Ok(cert.der().clone())
    }
}

/// Picks a certificate for each TLS connection from its server name, making
/// it the first time. Names outside `.localhost` get nothing.
pub struct Resolver {
    ca: Arc<Ca>,
    key: KeyPair,
    cache: Mutex<HashMap<String, Arc<CertifiedKey>>>,
}

impl std::fmt::Debug for Resolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Resolver")
    }
}

impl Resolver {
    /// A resolver with one key for every name it serves.
    pub fn new(ca: Arc<Ca>) -> Result<Self, String> {
        Ok(Self {
            ca,
            key: KeyPair::generate().map_err(|e| e.to_string())?,
            cache: Mutex::new(HashMap::new()),
        })
    }

    /// The key's fingerprint, as Chrome's `--ignore-certificate-errors-spki-list`
    /// takes it: the SHA-256 of its public key, in base64.
    pub fn pin(&self) -> String {
        use base64::Engine;
        use rcgen::PublicKeyData;
        let hash = ring::digest::digest(&ring::digest::SHA256, &self.key.subject_public_key_info());
        base64::engine::general_purpose::STANDARD.encode(hash)
    }

    /// The certified key for a name.
    pub fn for_host(&self, host: &str) -> Option<Arc<CertifiedKey>> {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if host != "localhost" && !host.ends_with(".localhost") {
            return None;
        }
        if let Some(k) = self.cache.lock().ok()?.get(&host) {
            return Some(k.clone());
        }
        let cert = self
            .ca
            .issue(&host, &self.key)
            .map_err(|e| tracing::warn!(%host, error = %e, "certificate"))
            .ok()?;
        let der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.serialize_der()));
        let signing = rustls::crypto::ring::sign::any_supported_type(&der).ok()?;
        let ck = Arc::new(CertifiedKey::new(vec![cert], signing));
        let mut cache = self.cache.lock().ok()?;
        // Any page can ask for any *.localhost name: keep the cache small.
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(host, ck.clone());
        Some(ck)
    }
}

impl ResolvesServerCert for Resolver {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.for_host(hello.server_name().unwrap_or("localhost"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issues_certificates_that_chain_to_the_authority() {
        use rustls::client::danger::ServerCertVerifier;
        let dir = tempfile::tempdir().unwrap();
        let home = Home::at(dir.path());
        let ca = Arc::new(Ca::load_or_create(&home).unwrap());
        // Loading again gives the same authority.
        let again = Ca::load_or_create(&home).unwrap();
        assert_eq!(ca.cert_pem, again.cert_pem);
        let r = Resolver::new(ca.clone()).unwrap();
        assert!(r.for_host("shop.localhost").is_some());
        assert!(r.for_host("api.redesign.shop.localhost").is_some());
        assert!(r.for_host("example.com").is_none());

        // A rustls client that trusts only our authority accepts the certificate.
        let mut roots = rustls::RootCertStore::empty();
        let ca_der = rustls::pki_types::CertificateDer::from(pem_body(&ca.cert_pem));
        roots.add(ca_der).unwrap();
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(
            Arc::new(roots),
            Arc::new(provider),
        )
        .build()
        .unwrap();
        let leaf = r.for_host("api.redesign.shop.localhost").unwrap();
        let name = rustls::pki_types::ServerName::try_from("api.redesign.shop.localhost").unwrap();
        verifier
            .verify_server_cert(
                &leaf.cert[0],
                &[],
                &name,
                &[],
                rustls::pki_types::UnixTime::now(),
            )
            .expect("chains to the local authority");
        let other = rustls::pki_types::ServerName::try_from("shop.localhost").unwrap();
        assert!(
            verifier
                .verify_server_cert(
                    &leaf.cert[0],
                    &[],
                    &other,
                    &[],
                    rustls::pki_types::UnixTime::now()
                )
                .is_err()
        );
    }

    fn pem_body(pem: &str) -> Vec<u8> {
        let b64: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
        base64_decode(&b64)
    }

    fn base64_decode(s: &str) -> Vec<u8> {
        let table = |c: u8| -> u32 {
            match c {
                b'A'..=b'Z' => (c - b'A') as u32,
                b'a'..=b'z' => (c - b'a' + 26) as u32,
                b'0'..=b'9' => (c - b'0' + 52) as u32,
                b'+' => 62,
                b'/' => 63,
                _ => 0,
            }
        };
        let bytes: Vec<u8> = s.bytes().filter(|b| *b != b'=').collect();
        let mut out = Vec::new();
        for chunk in bytes.chunks(4) {
            let mut n = 0u32;
            for (i, c) in chunk.iter().enumerate() {
                n |= table(*c) << (18 - 6 * i);
            }
            let k = chunk.len() * 6 / 8;
            for i in 0..k {
                out.push((n >> (16 - 8 * i)) as u8);
            }
        }
        out
    }
}
