//! Producer outputs join a settlement commit only under its admitted move.
use super::*;
use crate::{
    AdmittedReferenceMove, InstalledReferenceMoveAuthority, ReferenceMoveDecision,
    ReferenceMoveKind,
};

/// The installed publication owner's permission to couple producer outputs to
/// the one commit a settlement's admitted reference move publishes.
///
/// Issued only by [`InstalledApplicationPublicationOwner`] and only for a
/// commit-publishing move the World's own authorization owner admitted.
/// Without it, a commit that carries identities admits no producer output.
#[derive(Debug)]
pub struct AdmittedSettlementCoupling {
    occurrence: Arc<()>,
    decision: ReferenceMoveDecision,
}

impl InstalledApplicationPublicationOwner {
    /// Admit coupling for `admitted`, when `moves` (the World's installed move
    /// authority) issued it and it publishes a settlement commit. A fast-forward,
    /// retirement or administration publishes no commit to couple outputs to.
    pub fn admit_settlement_coupling(
        &self,
        moves: &InstalledReferenceMoveAuthority,
        admitted: &AdmittedReferenceMove,
    ) -> Option<AdmittedSettlementCoupling> {
        let decision = moves.admit(admitted)?;
        (decision.scope.move_kind == ReferenceMoveKind::Merge).then(|| AdmittedSettlementCoupling {
            occurrence: Arc::clone(&self.occurrence),
            decision,
        })
    }
}

impl InstalledApplicationPublicationAuthority {
    /// Whether this installed owner issued `proof`.
    pub fn admits_settlement_coupling(&self, proof: &AdmittedSettlementCoupling) -> bool {
        Arc::ptr_eq(&self.occurrence, &proof.occurrence)
    }
}

impl AdmittedSettlementCoupling {
    /// The admitted move. Descriptive; only the issuer check authorizes.
    pub fn decision(&self) -> &ReferenceMoveDecision {
        &self.decision
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        InstalledReferenceMoveOwner, ReferenceMoveAbilities, ReferenceMoveDecision,
        ReferenceMoveScope,
    };

    fn decision(move_kind: ReferenceMoveKind) -> ReferenceMoveDecision {
        ReferenceMoveDecision {
            scope: ReferenceMoveScope {
                home_incarnation: 0,
                ref_incarnation: 1,
                expected_revision: 4,
                move_kind,
                authority_ref: 1,
                auth_epoch: 2,
                protection_epoch: 3,
            },
            draft_digest: [5; 32],
            principal: [6; 32],
            abilities: ReferenceMoveAbilities {
                merge: true,
                ..ReferenceMoveAbilities::default()
            },
        }
    }

    #[test]
    fn only_the_installed_owner_couples_a_merge_its_move_authority_admitted() {
        let owner = InstalledApplicationPublicationOwner::fresh();
        let foreign = InstalledApplicationPublicationOwner::fresh();
        let moves = InstalledReferenceMoveOwner::fresh();
        let other_moves = InstalledReferenceMoveOwner::fresh();
        let merge = moves.admit_move(decision(ReferenceMoveKind::Merge));

        let proof = owner
            .admit_settlement_coupling(&moves.authority(), &merge)
            .expect("an admitted merge couples");
        assert_eq!(proof.decision(), &decision(ReferenceMoveKind::Merge));
        assert!(owner.authority().admits_settlement_coupling(&proof));
        assert!(!foreign.authority().admits_settlement_coupling(&proof));

        let unadmitted = other_moves.admit_move(decision(ReferenceMoveKind::Merge));
        assert!(owner
            .admit_settlement_coupling(&moves.authority(), &unadmitted)
            .is_none());
        for kind in [
            ReferenceMoveKind::Write,
            ReferenceMoveKind::FastForward,
            ReferenceMoveKind::Retire,
            ReferenceMoveKind::Administer,
        ] {
            let other = moves.admit_move(decision(kind));
            assert!(
                owner
                    .admit_settlement_coupling(&moves.authority(), &other)
                    .is_none(),
                "{kind:?} publishes no settlement commit"
            );
        }
    }
}
