use crate::Sha256Digest;

/// The durable identity domain of one Home, or of one fork of it.
///
/// Minted once from fresh entropy when the Home or fork is created, recorded
/// with it, and unchanged by reopening. [`HomeIncarnation`] counts reopenings
/// and starts over in every Home; [`HomeIdentity`] names the physical store a
/// Home shares with its forks. Neither tells a fork from its origin. This does.
///
/// Holding a domain grants no authority, and it is not a secret.
///
/// [`HomeIncarnation`]: super::HomeIncarnation
/// [`HomeIdentity`]: super::HomeIdentity
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct HomeIncarnationDomain([u8; 32]);

/// The families of identity a Home separates from its forks'.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomeSeparatedIdentity {
    HistoryReference,
    Custody,
    Event,
    Idempotency,
}

impl HomeSeparatedIdentity {
    const fn tag(self) -> &'static [u8] {
        match self {
            Self::HistoryReference => b"history-reference",
            Self::Custody => b"custody",
            Self::Event => b"event",
            Self::Idempotency => b"idempotency",
        }
    }
}

impl HomeIncarnationDomain {
    /// The domain of entropy its Home minted or recorded; zero is never minted.
    pub fn from_entropy(entropy: [u8; 32]) -> Option<Self> {
        (entropy != [0; 32]).then_some(Self(entropy))
    }

    pub const fn bytes(self) -> [u8; 32] {
        self.0
    }

    /// The identity `coordinates` name in this Home alone. The same coordinates
    /// in another Home, or of another family here, never name the same identity.
    pub fn separate(self, identity: HomeSeparatedIdentity, coordinates: &[u8]) -> [u8; 32] {
        let mut digest = Sha256Digest::default();
        digest.update(b"worth.home-incarnation-domain.v1\0");
        for part in [identity.tag(), &self.0, coordinates] {
            digest.update(&(part.len() as u64).to_le_bytes());
            digest.update(part);
        }
        digest.finish()
    }
}

impl super::identity_seal::Sealed for HomeIncarnationDomain {}
impl super::DurableIdentity for HomeIncarnationDomain {}
