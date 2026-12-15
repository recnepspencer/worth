//! External OpenID providers on a network the test owns, written from
//! OpenID Connect Core and RFC 7517 rather than from the relying party's
//! reader: each publishes its discovery document and JWK set, signs ID
//! tokens with ES256 or EdDSA keys of its own, and redeems a code for the
//! answer a test queued. Every request is logged, and a provider may hold
//! its next JWK set fetch until the test lets it go, or fail it with a
//! panic in the transport.
use super::{fixture::Test, sso_world::PATIENCE};
use aws_lc_rs::{
    digest::{digest, SHA256, SHA512},
    rand::SystemRandom,
    signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    collections::BTreeMap,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, Mutex, PoisonError,
    },
};
use worth_query_host::Timestamp;
use worth_sso::{Error, ProviderRequest};

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// `text` as a JSON string; test text holds nothing to escape.
pub fn quote(text: &str) -> String {
    format!("\"{text}\"")
}

/// The claims of one ID token, each value JSON as written.
pub type Claims = BTreeMap<&'static str, String>;

pub fn json(claims: &Claims) -> String {
    let members: Vec<String> = (claims.iter())
        .map(|(name, value)| format!("\"{name}\":{value}"))
        .collect();
    format!("{{{}}}", members.join(","))
}

enum Signer {
    Es256(EcdsaKeyPair),
    EdDsa(Ed25519KeyPair),
}

/// One signing key, published under `kid`.
pub struct SigningKey {
    pub kid: String,
    signer: Signer,
    /// Members its JWK carries beyond the key itself, JSON as written.
    extra: String,
}

impl SigningKey {
    pub fn es256(kid: &str) -> Test<Self> {
        let pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING)?;
        Ok(Self {
            kid: kid.into(),
            signer: Signer::Es256(pair),
            extra: String::new(),
        })
    }

    pub fn eddsa(kid: &str) -> Test<Self> {
        Ok(Self {
            kid: kid.into(),
            signer: Signer::EdDsa(Ed25519KeyPair::generate()?),
            extra: String::new(),
        })
    }

    /// This key, its JWK also carrying `members`, JSON as written.
    pub fn with(self, members: &str) -> Self {
        Self {
            extra: format!(",{members}"),
            ..self
        }
    }

    pub fn alg(&self) -> &'static str {
        match self.signer {
            Signer::Es256(_) => "ES256",
            Signer::EdDsa(_) => "EdDSA",
        }
    }

    fn jwk(&self) -> String {
        match &self.signer {
            Signer::Es256(pair) => {
                // An uncompressed point: 0x04, then x and y.
                let point = pair.public_key().as_ref();
                let (x, y) = point.get(1..).unwrap_or_default().split_at(32);
                format!(
                    r#"{{"kty":"EC","crv":"P-256","use":"sig","kid":"{}","x":"{}","y":"{}"{}}}"#,
                    self.kid,
                    b64(x),
                    b64(y),
                    self.extra
                )
            }
            Signer::EdDsa(pair) => format!(
                r#"{{"kty":"OKP","crv":"Ed25519","kid":"{}","x":"{}"{}}}"#,
                self.kid,
                b64(pair.public_key().as_ref()),
                self.extra
            ),
        }
    }

    /// A compact JWS of `payload` whose header names `alg` and this key.
    pub fn sign(&self, alg: &str, payload: &str) -> Test<String> {
        let head = format!(r#"{{"alg":"{alg}","kid":"{}","typ":"JWT"}}"#, self.kid);
        let signed = format!("{}.{}", b64(head.as_bytes()), b64(payload.as_bytes()));
        let signature = match &self.signer {
            Signer::Es256(pair) => (pair.sign(&SystemRandom::new(), signed.as_bytes())?)
                .as_ref()
                .to_vec(),
            Signer::EdDsa(pair) => pair.sign(signed.as_bytes()).as_ref().to_vec(),
        };
        Ok(format!("{signed}.{}", b64(&signature)))
    }
}

/// The `at_hash` of `access_token` for a token signed with `alg`.
pub fn at_hash(alg: &str, access_token: &str) -> String {
    let hash = match alg {
        "ES256" => digest(&SHA256, access_token.as_bytes()),
        _ => digest(&SHA512, access_token.as_bytes()),
    };
    let bytes = hash.as_ref();
    b64(bytes.get(..bytes.len() / 2).unwrap_or_default())
}

/// A JWK set fetch held until the test lets it go.
type Gate = (Sender<()>, Receiver<()>);

pub struct Provider {
    pub issuer: String,
    pub client_id: &'static str,
    keys: Mutex<Vec<SigningKey>>,
    answers: Mutex<BTreeMap<String, String>>,
    gate: Mutex<Option<Gate>>,
    /// Whether the next JWK set fetch panics.
    panics: Mutex<bool>,
    /// Each request: `GET <url>`, or `POST <url> <form>`.
    log: Mutex<Vec<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Provider {
    pub fn new(host: &str, client_id: &'static str, key: SigningKey) -> Arc<Self> {
        Arc::new(Self {
            issuer: format!("https://{host}"),
            client_id,
            keys: Mutex::new(vec![key]),
            answers: Mutex::default(),
            gate: Mutex::default(),
            panics: Mutex::default(),
            log: Mutex::default(),
        })
    }

    /// The claims a correct ID token for `sub` carries at `now`, five
    /// minutes from expiry.
    pub fn claims(&self, sub: &str, nonce: &str, now: Timestamp) -> Claims {
        let now = now.unix_micros() / 1_000_000;
        Claims::from([
            ("iss", quote(&self.issuer)),
            ("aud", quote(self.client_id)),
            ("sub", quote(sub)),
            ("nonce", quote(nonce)),
            ("iat", now.to_string()),
            ("exp", (now + 300).to_string()),
        ])
    }

    /// `claims` signed with the first key this provider publishes.
    pub fn sign(&self, claims: &Claims) -> Test<String> {
        let keys = lock(&self.keys);
        let key = keys.first().ok_or("no key")?;
        key.sign(key.alg(), &json(claims))
    }

    /// `payload` signed with the published key `kid`, its header naming
    /// `alg` whatever the key's own algorithm is.
    pub fn sign_as(&self, kid: &str, alg: &str, payload: &str) -> Test<String> {
        let keys = lock(&self.keys);
        let key = keys.iter().find(|k| k.kid == kid).ok_or("no such key")?;
        key.sign(alg, payload)
    }

    /// Redeems `code` once for `id_token`, issued with `access_token`.
    pub fn answer(&self, code: &str, id_token: &str, access_token: &str) {
        let answer = format!(
            r#"{{"access_token":"{access_token}","token_type":"Bearer","expires_in":300,"id_token":"{id_token}"}}"#
        );
        lock(&self.answers).insert(code.into(), answer);
    }

    /// Publishes `key` beside the keys already published.
    pub fn publish(&self, key: SigningKey) {
        lock(&self.keys).push(key);
    }

    /// Publishes `keys` in place of every key published before.
    pub fn rotate(&self, keys: Vec<SigningKey>) {
        *lock(&self.keys) = keys;
    }

    /// Holds the next JWK set fetch: the first receiver hears it begin,
    /// and it answers once the sender sends.
    pub fn hold(&self) -> (Receiver<()>, Sender<()>) {
        let (began, beginning) = mpsc::channel();
        let (release, released) = mpsc::channel();
        *lock(&self.gate) = Some((began, released));
        (beginning, release)
    }

    /// Makes the transport panic on the next JWK set fetch.
    pub fn panic_next_fetch(&self) {
        *lock(&self.panics) = true;
    }

    /// How many requests reached a URL ending with `path`.
    pub fn requests(&self, path: &str) -> usize {
        let log = lock(&self.log);
        let reached = |line: &&String| line.split(' ').nth(1).is_some_and(|u| u.ends_with(path));
        log.iter().filter(reached).count()
    }

    /// The forms the token endpoint was sent.
    pub fn forms(&self) -> Vec<String> {
        let log = lock(&self.log);
        let posted = log.iter().filter_map(|line| line.strip_prefix("POST "));
        posted
            .filter_map(|line| line.split_once(' ').map(|(_, form)| form.to_owned()))
            .collect()
    }

    fn serve(&self, path: &str, form: Option<&str>) -> Result<Vec<u8>, Error> {
        let issuer = &self.issuer;
        match (path, form) {
            ("/.well-known/openid-configuration", None) => Ok(format!(
                r#"{{"issuer":"{issuer}","authorization_endpoint":"{issuer}/authorize","token_endpoint":"{issuer}/token","jwks_uri":"{issuer}/jwks"}}"#
            )
            .into_bytes()),
            ("/jwks", None) => {
                if std::mem::take(&mut *lock(&self.panics)) {
                    std::panic::resume_unwind(Box::new("the transport failed"));
                }
                let gate = lock(&self.gate).take();
                if let Some((began, released)) = gate {
                    began.send(()).map_err(|_| Error::ProviderUnavailable)?;
                    (released.recv_timeout(PATIENCE)).map_err(|_| Error::ProviderUnavailable)?;
                }
                let keys: Vec<String> = lock(&self.keys).iter().map(SigningKey::jwk).collect();
                Ok(format!(r#"{{"keys":[{}]}}"#, keys.join(",")).into_bytes())
            }
            ("/token", Some(form)) => {
                let code = form.split('&').find_map(|pair| pair.strip_prefix("code="));
                let answer = code.and_then(|code| lock(&self.answers).remove(code));
                answer.map(String::into_bytes).ok_or(Error::ProviderUnavailable)
            }
            _ => Err(Error::ProviderUnavailable),
        }
    }
}

/// The providers a home reaches, each at its issuer's origin.
pub struct Net(pub Vec<Arc<Provider>>);

impl Net {
    /// What [`worth_sso::SsoConfig::federation_transport`] is given.
    pub fn transport(
        self: &Arc<Self>,
    ) -> impl Fn(ProviderRequest<'_>) -> Result<Vec<u8>, Error> + Send + Sync + 'static {
        let net = Arc::clone(self);
        move |request| {
            let (provider, path) = (net.0.iter())
                .find_map(|p| Some((p, request.url.strip_prefix(&p.issuer)?)))
                .ok_or(Error::ProviderUnavailable)?;
            let line = match request.form {
                Some(form) => format!("POST {} {form}", request.url),
                None => format!("GET {}", request.url),
            };
            lock(&provider.log).push(line);
            provider.serve(path, request.form)
        }
    }
}
