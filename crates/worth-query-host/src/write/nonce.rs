//! Spend-once digests an action spends in its own commit: an auth code, a
//! rotated credential, a revocation. A spent digest is a home row, so no
//! undo, checkout or fork unspends it, and a restore whose archive spent
//! it after the point spends it again before it publishes.

use worth_authz::Ability;

use super::Draft;
use crate::Error;

impl<P: worth_query_decl::WorthProgram, A> Draft<'_, P, A> {
    /// Spends `digest` in nonce space `space` in this attempt's commit;
    /// `false`, spending nothing, when it is already spent. The read joins
    /// the attempt's read set, so two actions racing to spend one digest
    /// never both spend it: the one that runs again finds it spent.
    #[inline]
    pub fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.inner.spend_nonce(space, digest)
    }

    /// Whether `digest` is spent in nonce space `space`, as this attempt
    /// leaves it; the read joins the attempt's read set.
    #[inline]
    pub fn is_nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.inner.is_nonce_spent(space, digest)
    }
}

impl crate::write::DraftCore<'_> {
    pub(super) fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.admit_durable("worth.nonce", false)?;
        Ok(self.tx.spend_program_nonce(space, digest)?)
    }

    pub(super) fn is_nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        self.require_tracked(Ability::Read)?;
        Ok(self.tx.program_nonce_spent(space, digest)?)
    }
}
