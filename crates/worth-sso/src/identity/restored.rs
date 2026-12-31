use super::{
    ledger::{ended, Ledger, Restored, EPOCH},
    program::Identity,
    records::{key, Family, RETIRED_KEY},
};
use crate::{Error, KeyId};
use worth_query_decl::EntityId;
use worth_query_host::IsolatedHome;

/// An identity home restored to an earlier point, read without changing
/// it. A restore that applies later revocations
/// ([`LaterAuthority::Apply`](worth_query_host::LaterAuthority::Apply)) keeps
/// every family, sign-out and retirement that ended after its point
/// ended, though the records it rewinds do not say so.
pub struct RestoredIdentity<'a> {
    ledger: Restored<'a>,
}

impl<'a> RestoredIdentity<'a> {
    /// Reads `restored` as `reader`: the
    /// [`service_principal`](super::IdentityHome::service_principal) of the
    /// home it was restored from.
    pub fn new(restored: &'a IsolatedHome<Identity>, reader: EntityId) -> Self {
        Self {
            ledger: Restored(restored, reader),
        }
    }

    /// Whether family `family_id` stood unended at the restored point and
    /// was not ended by any revocation the restore applied.
    pub fn is_family_standing(&mut self, family_id: [u8; 16]) -> Result<bool, Error> {
        match self.ledger.read::<Family>(&key(&family_id)?)? {
            Some(family) => Ok(!ended(&mut self.ledger, &family)?),
            None => Ok(false),
        }
    }

    /// Whether key `id` was retired, at the restored point or later.
    pub fn is_key_retired(&mut self, id: KeyId) -> Result<bool, Error> {
        Ok(self.ledger.spent(RETIRED_KEY, &id.to_bytes())?)
    }

    /// The revocation epoch, never below the one the home had reached
    /// when its later revocations were applied.
    pub fn revocation_epoch(&mut self) -> Result<u64, Error> {
        Ok(EPOCH.count(&mut self.ledger)?)
    }
}
