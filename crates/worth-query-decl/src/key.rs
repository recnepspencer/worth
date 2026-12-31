//! Canonical emission addresses. The outer frame names the key, each
//! inner frame contains exactly one admitted column, including its type.
use crate::decl::WorthEntity;
use crate::{decl::KeyDecl, EntityId, EntityRef, Error, WorthBinaryValue};
use worth_id::TableId;
use worth_value::{decode_admitted, encode_column, DecodeBudget, RawBytes};

// v2-guard: law-trait
pub trait WorthKey: KeyPart + Clone + Ord + 'static {
    const KEY: KeyDecl;

    fn encode_key(&self) -> Result<RawBytes, Error> {
        let bytes = encode_column(self)?;
        // The key header replaces the outer column tag.
        let body = bytes
            .as_bytes()
            .get(8..)
            .ok_or_else(|| Error::invalid(Self::KEY.name, "missing key header"))?;
        Ok(RawBytes::try_new(body)?)
    }
    fn decode_key(bytes: &RawBytes) -> Result<Self, Error> {
        let mut column = Self::FINGERPRINT.wire_tag().to_le_bytes().to_vec();
        column.extend_from_slice(bytes.as_bytes());
        Ok(decode_admitted(&column, DecodeBudget::STORED)?)
    }
    fn visit_authored_origins(&self, visit: &mut impl FnMut(TableId, EntityId)) {
        self.visit_part(visit);
    }
}

mod sealed {
    // v2-guard: law-trait
    pub trait Part {}
}

// v2-guard: law-trait
pub trait KeyPart: sealed::Part + WorthBinaryValue {
    const HAS_LIFE: bool;
    fn visit_part(&self, visit: &mut impl FnMut(TableId, EntityId));
}

/// Implemented by the key derive and the fieldless enum codec derive.
#[doc(hidden)]
// v2-guard: law-trait
pub trait __KeyRecord: WorthBinaryValue {
    const HAS_ORIGIN: bool = false;
    fn origins(&self, _visit: &mut impl FnMut(TableId, EntityId)) {}
}
impl<T: __KeyRecord> sealed::Part for T {}
impl<T: __KeyRecord> KeyPart for T {
    const HAS_LIFE: bool = T::HAS_ORIGIN;
    fn visit_part(&self, visit: &mut impl FnMut(TableId, EntityId)) {
        self.origins(visit);
    }
}
macro_rules! scalar {
    ($($t:ty),*) => {$(impl __KeyRecord for $t {})*};
}
scalar!(
    bool,
    u8,
    u16,
    u32,
    u64,
    u128,
    i8,
    i16,
    i32,
    i64,
    i128,
    worth_value::CivilDate,
    worth_value::Timestamp
);

impl<const N: usize> __KeyRecord for crate::BoundedString<N> {}
impl<const N: usize> __KeyRecord for crate::InlineBytes<N> {}

impl<E: WorthEntity<Origin = crate::decl::Authored>> __KeyRecord for EntityRef<E> {
    const HAS_ORIGIN: bool = true;
    fn origins(&self, visit: &mut impl FnMut(TableId, EntityId)) {
        visit(E::ENTITY.table(), self.id());
    }
}
impl<T: KeyPart> __KeyRecord for Option<T> {
    // None cannot supply the required lifetime.
    fn origins(&self, visit: &mut impl FnMut(TableId, EntityId)) {
        if let Some(part) = self {
            part.visit_part(visit);
        }
    }
}
impl<T: KeyPart, const N: usize> __KeyRecord for [T; N] {
    const HAS_ORIGIN: bool = N != 0 && T::HAS_LIFE;
    fn origins(&self, visit: &mut impl FnMut(TableId, EntityId)) {
        for part in self {
            part.visit_part(visit);
        }
    }
}

impl<T: KeyPart, const N: usize> __KeyRecord for crate::BoundedVec<T, N> {
    // Like Option, an empty sequence cannot supply a required lifetime.
    fn origins(&self, visit: &mut impl FnMut(TableId, EntityId)) {
        for part in self.as_slice() {
            part.visit_part(visit);
        }
    }
}

impl<E: crate::decl::WorthEntity> EntityRef<E> {
    /// The row of `E` that typed key `key` names in disclosure scope
    /// `scope`, where a host draft's `insert_keyed` inserts it. It is
    /// computed, never looked up: a reader reaches the row by its key with
    /// one point read, and the handle names no row until a writer inserts
    /// the key in that scope.
    pub fn keyed(scope: worth_id::ScopeKey, key: &E::Key) -> Result<Self, crate::Error>
    where
        E::Key: WorthKey,
    {
        let encoded = WorthKey::encode_key(key)?;
        Ok(Self::admitted(EntityId::keyed(
            E::ENTITY.table(),
            scope,
            encoded.as_bytes(),
        )))
    }
}
