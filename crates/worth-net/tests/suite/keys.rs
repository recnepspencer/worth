use rustls::{
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    RootCertStore,
};
use worth_http::AuthenticatedCaller;
use worth_net::Identity;
pub type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub struct Keys {
    pub cert: CertificateDer<'static>,
    pub(super) key: Vec<u8>,
}
impl Keys {
    pub fn new() -> Test<Self> {
        let id = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
        Ok(Self {
            cert: id.cert.der().clone(),
            key: id.signing_key.serialize_der(),
        })
    }
    pub fn identity(&self, peer: &Self) -> Test<Identity> {
        self.trust(std::slice::from_ref(peer))
    }
    pub fn trust(&self, peers: &[Self]) -> Test<Identity> {
        let mut roots = RootCertStore::empty();
        for peer in peers {
            roots.add(peer.cert.clone())?;
        }
        Ok(Identity::new(
            vec![self.cert.clone()],
            PrivatePkcs8KeyDer::from(self.key.clone()).into(),
            roots,
        ))
    }
}

/// The caller a certificate maps to when its credential carries nothing
/// but the directory key.
pub fn caller(key: &[u8]) -> AuthenticatedCaller {
    AuthenticatedCaller {
        principal_key: key.into(),
        purpose: None,
        session_id: None,
        expires_at: None,
        standing: None,
    }
}
