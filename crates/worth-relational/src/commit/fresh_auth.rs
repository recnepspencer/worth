//! Spending a step-up's single-use nonce in the commit it authorizes, and
//! the witness that this commit, and no other, spent it.

use std::sync::{Arc, OnceLock};

use worth_authz::{FreshAuthAdmission, FreshAuthRefusal, IntentDigest};
use worth_id::{EntityId, Stamp};
use worth_value::Timestamp;

use super::{Prepared, Tx};
use crate::constraints::nonce_key;
use crate::rows::{cell, RowKey};
use crate::Error;

/// The stamp the commit making a spend was published at, once it is.
type Landing = Arc<OnceLock<Stamp>>;

/// One commit's spend of one admitted step-up, worth one reveal: only
/// [`Tx::spend_fresh_auth`] makes it, it proves nothing until that very
/// transaction has landed, and it is neither `Clone` nor `Copy`, so the
/// [`authorize_reveal`](crate::ReadView::authorize_reveal) taking it ends
/// it. Two transactions racing to spend one nonce hold a witness each, and
/// the one that lost never proves anything.
#[derive(Debug)]
pub struct FreshAuthSpend {
    admission: FreshAuthAdmission,
    landing: Landing,
}

impl FreshAuthSpend {
    /// The nonce row this spend wrote for `principal` and the stamp it
    /// landed at, refused unless the step-up was `principal`'s, for
    /// `intent`, is still fresh at `at` and is spent by a landed commit.
    pub(crate) fn redeem(
        self,
        principal: EntityId,
        intent: IntentDigest,
        at: Timestamp,
    ) -> Result<(RowKey, Stamp), FreshAuthRefusal> {
        let deadline = self.admission.deadline(principal, intent)?;
        if deadline.is_some_and(|end| at >= end) {
            return Err(FreshAuthRefusal::Stale);
        }
        let nonce = self.admission.spends().ok_or(FreshAuthRefusal::NotSpent)?;
        let landed = self.landing.get().ok_or(FreshAuthRefusal::NotSpent)?;
        Ok((nonce_key(principal, nonce), *landed))
    }
}

/// The spends a prepared commit makes, told where it lands by the cut that
/// published it.
#[derive(Debug, Default)]
pub struct PendingSpends(Vec<Landing>);

impl PendingSpends {
    /// The commit making these spends was published at `stamp`.
    pub fn land(self, stamp: Stamp) {
        for landing in self.0 {
            landing.get_or_init(|| stamp);
        }
    }
}

impl Prepared {
    /// The spends to land once this commit is published.
    pub fn take_spends(&mut self) -> PendingSpends {
        std::mem::take(&mut self.observations.spends)
    }
}

impl Tx {
    /// Spends the single-use nonce an allowed step-up carries, in this
    /// commit: a proof already spent here refuses, and two commits racing
    /// to spend one proof conflict at the fence. The witness answered
    /// proves the spend once this commit has landed; a reusable proof is
    /// never spent, so its witness proves nothing.
    pub fn spend_fresh_auth(
        &mut self,
        principal: EntityId,
        intent: IntentDigest,
        admission: FreshAuthAdmission,
    ) -> Result<FreshAuthSpend, Error> {
        let end = admission
            .deadline(self.actor().unwrap_or(principal), intent)
            .map_err(worth_authz::Error::from)?;
        if self.actor().is_some_and(|actor| actor != principal) {
            return Err(worth_authz::Error::from(FreshAuthRefusal::WrongPrincipal).into());
        }
        self.observations.fresh_until = self.observations.fresh_until.into_iter().chain(end).min();
        let landing = Landing::default();
        if let Some(nonce) = admission.spends() {
            let spent = worth_authz::Error::from(FreshAuthRefusal::AlreadySpent);
            self.spend_nonce(nonce_key(principal, nonce), spent.into())?;
            self.observations.spends.0.push(landing.clone());
        }
        Ok(FreshAuthSpend { admission, landing })
    }

    pub(crate) fn spend_nonce(&mut self, key: RowKey, spent: Error) -> Result<(), Error> {
        if self.home.get(&key)?.is_some() {
            return Err(spent);
        }
        self.home.put(key, cell(Vec::new()))
    }
}
