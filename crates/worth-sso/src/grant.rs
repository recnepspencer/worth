//! Opaque grants: refresh tokens and authorization codes. Each is 32 bytes
//! from the system's randomness, base64url on the wire. The identity home
//! stores only a SHA-384 digest of one, so no snapshot of it holds a
//! usable grant.
use crate::Error;
use aws_lc_rs::{
    digest::{Context, SHA384},
    rand::{SecureRandom, SystemRandom},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::fmt;
use zeroize::Zeroizing;

const GRANT: usize = 32;
const REFRESH_DOMAIN: &[u8] = b"worth.sso.refresh.v1\0";
const CODE_DOMAIN: &[u8] = b"worth.sso.code.v1\0";
const RECOVERY_DOMAIN: &[u8] = b"worth.sso.recovery.v1\0";
const TX_DOMAIN: &[u8] = b"worth.sso.tx.v1\0";
const COOKIE_DOMAIN: &[u8] = b"worth.sso.cookie.v1\0";
const FEDERATION_DOMAIN: &[u8] = b"worth.sso.federation.v1\0";

/// The raw bytes of a grant, wiped on drop.
struct Opaque(Zeroizing<[u8; GRANT]>);

impl Opaque {
    fn draw() -> Result<Self, Error> {
        let mut bytes = Zeroizing::new([0; GRANT]);
        SystemRandom::new()
            .fill(&mut *bytes)
            .map_err(|_| Error::RandomUnavailable)?;
        Ok(Self(bytes))
    }

    fn from_wire(text: &str) -> Result<Self, Error> {
        let mut bytes = Zeroizing::new([0; GRANT]);
        match URL_SAFE_NO_PAD.decode_slice(text, &mut *bytes) {
            Ok(GRANT) => Ok(Self(bytes)),
            _ => Err(Error::MalformedGrant),
        }
    }

    fn to_wire(&self) -> Zeroizing<String> {
        Zeroizing::new(URL_SAFE_NO_PAD.encode(*self.0))
    }

    /// Streams the grant into the hash, so its bytes are never copied
    /// into a buffer that outlives this call unwiped.
    fn digest(&self, domain: &[u8]) -> [u8; 48] {
        let mut hash = Context::new(&SHA384);
        hash.update(domain);
        hash.update(&*self.0);
        let mut out = [0; 48];
        out.copy_from_slice(hash.finish().as_ref());
        out
    }
}

/// A refresh token as its holder presents it. It has no `Display` and no
/// stored form: only its [`RefreshTokenDigest`] reaches the identity home.
pub struct RefreshTokenSecret(Opaque);

impl RefreshTokenSecret {
    pub(crate) fn draw() -> Result<Self, Error> {
        Opaque::draw().map(Self)
    }

    /// Reads the 43 base64url characters a client sends back.
    pub fn from_wire(text: &str) -> Result<Self, Error> {
        Opaque::from_wire(text).map(Self)
    }

    /// The text to hand the client, wiped on drop.
    pub fn to_wire(&self) -> Zeroizing<String> {
        self.0.to_wire()
    }

    pub fn digest(&self) -> RefreshTokenDigest {
        RefreshTokenDigest(self.0.digest(REFRESH_DOMAIN))
    }
}

impl fmt::Debug for RefreshTokenSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RefreshTokenSecret(..)")
    }
}

/// `SHA-384("worth.sso.refresh.v1\0" || token)`: what the identity home
/// keeps of a refresh token.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RefreshTokenDigest([u8; 48]);

impl RefreshTokenDigest {
    pub const fn to_bytes(self) -> [u8; 48] {
        self.0
    }
}

/// An authorization code, exchanged once for a session. Like a refresh
/// token, it reaches the identity home only as a digest.
pub struct AuthCode(Opaque);

impl AuthCode {
    pub(crate) fn draw() -> Result<Self, Error> {
        Opaque::draw().map(Self)
    }

    pub fn from_wire(text: &str) -> Result<Self, Error> {
        Opaque::from_wire(text).map(Self)
    }

    pub fn to_wire(&self) -> Zeroizing<String> {
        self.0.to_wire()
    }

    pub(crate) fn digest(&self) -> [u8; 48] {
        self.0.digest(CODE_DOMAIN)
    }
}

impl fmt::Debug for AuthCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AuthCode(..)")
    }
}

/// A grant that reaches the identity home only as the SHA-384 digest of
/// its domain and bytes.
macro_rules! opaque_grant {
    ($(#[$doc:meta])* $vis:vis $name:ident, $domain:expr) => {
        $(#[$doc])*
        $vis struct $name(Opaque);

        impl $name {
            pub(crate) fn draw() -> Result<Self, Error> {
                Opaque::draw().map(Self)
            }

            /// Reads the 43 base64url characters a client sends back.
            pub fn from_wire(text: &str) -> Result<Self, Error> {
                Opaque::from_wire(text).map(Self)
            }

            /// The text to hand the client, wiped on drop.
            pub fn to_wire(&self) -> Zeroizing<String> {
                self.0.to_wire()
            }

            pub(crate) fn digest(&self) -> [u8; 48] {
                self.0.digest($domain)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(..)"))
            }
        }
    };
}

opaque_grant!(
    /// A one-time recovery code, redeemed once for a session.
    pub RecoveryCode,
    RECOVERY_DOMAIN
);
opaque_grant!(
    /// An authorization request's id, handed to the login page.
    pub(crate) TxId,
    TX_DOMAIN
);
opaque_grant!(
    /// A browser's session cookie.
    pub(crate) CookieSecret,
    COOKIE_DOMAIN
);
opaque_grant!(
    /// The `state` of a sign-in sent to an external provider.
    pub(crate) FederationState,
    FEDERATION_DOMAIN
);
