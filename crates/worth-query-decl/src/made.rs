//! Identities that may survive a retry. Use the ordinary canonical column codec,
//! including its type fingerprint and bounded decoder, for receipts too.
use crate::{decl::WorthEntity, key::WorthKey, BoundedVec, EntityRef, Error, WorthBinaryValue};

mod sealed {
    #[diagnostic::on_unimplemented(
        message = "actions return only identities (`()`, `EntityRef<E>`, keys); read values afterward"
    )]
    // v2-guard: law-trait
    pub trait Sealed {}
}

// v2-guard: law-trait
pub trait CanonicalEncode {
    fn canonical_encode(&self) -> Result<Vec<u8>, Error>;
}
// v2-guard: law-trait
pub trait CanonicalDecode: Sized {
    fn canonical_decode(bytes: &[u8]) -> Result<Self, Error>;
}
impl<T: WorthBinaryValue> CanonicalEncode for T {
    fn canonical_encode(&self) -> Result<Vec<u8>, Error> {
        Ok(worth_value::encode_column(self)?.as_bytes().to_vec())
    }
}
impl<T: WorthBinaryValue> CanonicalDecode for T {
    fn canonical_decode(bytes: &[u8]) -> Result<Self, Error> {
        Ok(worth_value::decode_admitted(
            bytes,
            worth_value::DecodeBudget::STORED,
        )?)
    }
}

#[diagnostic::on_unimplemented(
    message = "actions return only identities (`()`, `EntityRef<E>`, keys); read values afterward"
)]
// v2-guard: law-trait
pub trait Made:
    sealed::Sealed + Clone + Eq + CanonicalEncode + CanonicalDecode + WorthBinaryValue + 'static
{
}
#[diagnostic::do_not_recommend]
impl<T: sealed::Sealed + Clone + Eq + WorthBinaryValue + 'static> Made for T {}
impl sealed::Sealed for () {}
impl<E: WorthEntity> sealed::Sealed for EntityRef<E> {}
impl<K: WorthKey> sealed::Sealed for K {}
impl<M: Made> sealed::Sealed for Option<M> {}
impl<M: Made, const N: usize> sealed::Sealed for BoundedVec<M, N> {}
impl<A: Made> sealed::Sealed for (A,) {}
impl<A: Made, B: Made> sealed::Sealed for (A, B) {}
impl<A: Made, B: Made, C: Made> sealed::Sealed for (A, B, C) {}
impl<A: Made, B: Made, C: Made, D: Made> sealed::Sealed for (A, B, C, D) {}
