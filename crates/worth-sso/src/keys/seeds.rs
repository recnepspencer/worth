use worth_value::{
    ColumnReader, ColumnWriter, Error, KeyProvider, TypeFingerprint, WorthBinaryValue,
};
use zeroize::{Zeroize, Zeroizing};

const SEED: usize = 32;

/// Both private seeds, ML-DSA-65 then Ed25519. They exist only between
/// custody and key expansion, and are wiped on drop.
pub(super) struct Seeds(Zeroizing<[u8; 2 * SEED]>);

impl Seeds {
    pub(super) fn draw(provider: &dyn KeyProvider) -> Result<Self, Error> {
        let mut seeds = Zeroizing::new([0; 2 * SEED]);
        provider.fill_random(&mut *seeds)?;
        Ok(Self(seeds))
    }

    /// The ML-DSA-65 seed and the Ed25519 seed.
    pub(super) fn halves(&self) -> (&[u8], &[u8]) {
        self.0.split_at(SEED)
    }
}

impl Zeroize for Seeds {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

impl WorthBinaryValue for Seeds {
    const FINGERPRINT: TypeFingerprint =
        TypeFingerprint::__derived_new("worth.sso.signing_seeds", 1)
            .__derived_field("ml_dsa_65", <[u8; SEED]>::FINGERPRINT)
            .__derived_field("ed25519", <[u8; SEED]>::FINGERPRINT);
    const MIN_WIRE_BYTES: usize = 2 * SEED;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), Error> {
        self.0.iter().try_for_each(|byte| out.write(byte))
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, Error> {
        let mut seeds = Zeroizing::new([0; 2 * SEED]);
        for byte in seeds.iter_mut() {
            *byte = input.read()?;
        }
        Ok(Self(seeds))
    }
}
