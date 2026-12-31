//! Shared representation of fingerprinted, atomic fields.
macro_rules! atomic_codec {
    () => {
        const IDENTITY: worth_value::TypeFingerprint = Self::FINGERPRINT;

        fn to_value(self) -> Result<worth_value::Value, crate::Error> {
            crate::field::encode_atomic(&self)
        }

        fn from_value(value: &worth_value::Value) -> Result<Self, crate::Error> {
            crate::field::decode_atomic(value)
        }
    };
}
pub(crate) use atomic_codec;
