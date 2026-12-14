//! Map dependency refusals to the relational surface.

use super::Error;

macro_rules! from_dependency {
    ($($ty:path => $variant:ident),* $(,)?) => {$(
        impl From<$ty> for Error {
            fn from(error: $ty) -> Self {
                Self::$variant(error)
            }
        }
    )*};
}

from_dependency!(
    worth_id::Error => Id,
    worth_value::Error => Value,
    worth_ptree::Error => Ptree,
    worth_exec::Error => Exec,
    worth_merge::Error => Merge,
    worth_signal::Error => Signal,
    worth_authz::Error => Authz,
);

/// A storage refusal, with blob rot raised as its own typed refusal rather
/// than one of the store's.
impl From<worth_store::Error> for Error {
    fn from(error: worth_store::Error) -> Self {
        if let worth_store::Error::ChunkCorrupt { chunk } = &error {
            return Self::CorruptBlob {
                chunk: chunk.clone(),
            };
        }
        Self::Store(error)
    }
}
