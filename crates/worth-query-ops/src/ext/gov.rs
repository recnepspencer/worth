//! Operator governance-transaction and ref-transaction extensions.

use worth_authz::{Ability, Grant, GrantTarget, Rights};
use worth_home::{HomeRecords, RecordKey, RecordPage};
use worth_id::{BranchId, EntityId, HomeId, RefusalKind};
use worth_query_decl::lowering::{
    Action, Declares, Effect, Expiring, GovernanceWritten, Latest, ProgramScope, Record,
    RecordWriter, WorthAction, WorthEffect, WorthRecord, WorthRow,
};
use worth_query_decl::{PurposeId, WorthProgram};
use worth_query_host::{
    ConflictReview, Error, GovernanceTx, Home, InstalledAction, RefTransaction, Session,
};
use worth_query_runtime::{
    corrupt, durable_layout, program_space, scan_keyed, write_expiring_keyed, ProtectedBranch,
    RuntimeGovernanceTx, RuntimeRefTransaction, RuntimeRefTxOps, RuntimeSession,
};
use worth_relational::{
    EffectIntent, EffectPayload, EffectQuestion, EffectStanding, Sharing, StagedBlobId,
};
use worth_value::{RawBytes, Timestamp};

use crate::SignedMergePlan;

/// Operator inspection, effect-custody, and schedule extensions on [`GovernanceTx`].
// v2-guard: law-trait
pub trait OpsGovernanceTxExt<P: ProgramScope, const WRITE: bool> {
    fn home_id(&mut self) -> HomeId;
    fn is_feature(&mut self, branch: BranchId) -> Result<bool, Error>;
    fn protected_branches(&mut self, steward: EntityId) -> Result<Vec<ProtectedBranch>, Error>;
    fn scan_records<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
    ) -> Result<RecordPage<R>, Error>
    where
        P: Declares<Record, R>;
    fn nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>;
    fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error>;
    fn principal_groups(&mut self, principal: EntityId) -> Result<Vec<EntityId>, Error>;
    fn grants_held_by(&mut self, principal: EntityId) -> Result<Vec<Grant>, Error>;
    fn grants_reaching(&mut self, principal: EntityId) -> Result<Vec<Grant>, Error>;
    fn may_ever_hold(&mut self, principal: EntityId) -> Result<Vec<(GrantTarget, Rights)>, Error>;
    fn linked_principals(&mut self, principal: EntityId) -> Result<Vec<EntityId>, Error>;

    fn require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error>;

    fn require_current_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<u64, Error>;

    fn record_effect_id<R: WorthRecord>(
        &mut self,
        key: &R::Key,
        ordinal: u64,
    ) -> Result<u64, Error>
    where
        P: Declares<Record, R>;

    fn origin_effect(&mut self, effect: u64, origin: BranchId) -> Result<EffectStanding, Error>;

    fn release_effect_inputs(&mut self, id: u64) -> Result<(), Error>
    where
        P: WorthProgram;

    fn release_finished_upload(&mut self, owner: EntityId, id: StagedBlobId) -> Result<(), Error>
    where
        P: WorthProgram;

    fn viewer_can_read(&mut self, viewer: &Session<P>, branch: BranchId) -> Result<bool, Error>;

    fn schedule_as<S: WorthAction<Basis = Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>;

    fn send_effect<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Effect, E>;
}

/// Write-only operator extensions on [`GovernanceTx<'_, P, true>`].
// v2-guard: law-trait
pub trait OpsGovernanceWriteExt<P: WorthProgram> {
    fn link_principals(&mut self, a: EntityId, b: EntityId) -> Result<(), Error>;
    fn write_expiring_record<R: WorthRecord<Expiry = Expiring, Writer = GovernanceWritten>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>;
    fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>;
}

impl<P: ProgramScope, const WRITE: bool> OpsGovernanceTxExt<P, WRITE>
    for GovernanceTx<'_, P, WRITE>
{
    fn home_id(&mut self) -> HomeId {
        self.runtime_parts().1.rel.home_id()
    }

    fn is_feature(&mut self, branch: BranchId) -> Result<bool, Error> {
        Ok(self.runtime_parts().0.is_feature(branch)?)
    }

    fn protected_branches(&mut self, steward: EntityId) -> Result<Vec<ProtectedBranch>, Error> {
        self.require_branch_right(steward, worth_relational::MAIN, Ability::Protect)?;
        let (tx, _) = self.runtime_parts();
        let mut answer = Vec::new();
        for held in tx.protected_branches()? {
            answer.push(ProtectedBranch {
                branch: held.branch,
                name: HomeRecords::name_in(tx, held.branch)?,
                protection: held.protection,
                approval_groups: held.approval_groups,
            });
        }
        Ok(answer)
    }

    fn scan_records<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
    ) -> Result<RecordPage<R>, Error>
    where
        P: Declares<Record, R>,
    {
        let (tx, core) = self.runtime_parts();
        let home = durable_layout(core, R::ROW_NAME)?;
        let now = core.now()?;
        scan_keyed(tx, home, prefix, after, limit, now)
    }

    fn nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        Ok(self.runtime_parts().0.program_nonce_spent(space, digest)?)
    }

    fn list_grants(&mut self, target: GrantTarget) -> Result<Vec<Grant>, Error> {
        Ok(self.runtime_parts().0.list_grants(target)?)
    }

    fn principal_groups(&mut self, principal: EntityId) -> Result<Vec<EntityId>, Error> {
        Ok(self.runtime_parts().0.principal_groups(principal)?)
    }

    fn grants_held_by(&mut self, principal: EntityId) -> Result<Vec<Grant>, Error> {
        Ok(self.runtime_parts().0.grants_held_by(principal)?)
    }

    fn grants_reaching(&mut self, principal: EntityId) -> Result<Vec<Grant>, Error> {
        Ok(self.runtime_parts().0.grants_reaching(principal)?)
    }

    fn may_ever_hold(&mut self, principal: EntityId) -> Result<Vec<(GrantTarget, Rights)>, Error> {
        Ok(worth_authz::may_ever_hold(
            &self.runtime_parts().0.grants_reaching(principal)?,
        ))
    }

    fn linked_principals(&mut self, principal: EntityId) -> Result<Vec<EntityId>, Error> {
        Ok(self.runtime_parts().0.linked_principals(principal)?)
    }

    fn require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error> {
        self.runtime_require_effect_question(question, row)
    }

    fn require_current_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<u64, Error> {
        let (tx, core) = self.runtime_parts();
        let now = core.now()?;
        Ok(tx.require_effect_access(effect, origin, agent, Some(purpose), now)?)
    }

    fn record_effect_id<R: WorthRecord>(&mut self, key: &R::Key, ordinal: u64) -> Result<u64, Error>
    where
        P: Declares<Record, R>,
    {
        let (tx, core) = self.runtime_parts();
        let home = durable_layout(core, R::ROW_NAME)?;
        let ordinal = u16::try_from(ordinal).map_err(|_| corrupt("effect ordinal"))?;
        let encoded = R::encode_record_key(key)?;
        Ok(tx.keyed_record_effect_id(&program_space(home), &home.key_bytes(&encoded)?, ordinal)?)
    }

    fn origin_effect(&mut self, effect: u64, origin: BranchId) -> Result<EffectStanding, Error> {
        let (tx, _) = self.runtime_parts();
        Ok(tx.origin_effect(effect, origin)?)
    }

    fn release_effect_inputs(&mut self, id: u64) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        let (tx, _) = self.runtime_parts();
        Ok(tx.release_effect_inputs(id)?)
    }

    fn release_finished_upload(&mut self, owner: EntityId, id: StagedBlobId) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        let (tx, _) = self.runtime_parts();
        Ok(tx.release_finished_upload(owner, id)?)
    }

    fn viewer_can_read(&mut self, viewer: &Session<P>, branch: BranchId) -> Result<bool, Error> {
        let (tx, core) = self.runtime_parts();
        if !std::sync::Arc::ptr_eq(core, viewer.runtime_core()) {
            return Ok(false);
        }
        let now = core.now()?;
        let actor = viewer.runtime_reader().on(branch, now);
        for right in [Ability::Enter, Ability::Read] {
            if let Err(error) = tx.require_branch_access(actor, branch, right) {
                let error = Error::from(error);
                if matches!(error.kind(), RefusalKind::Authz | RefusalKind::NotFound) {
                    return Ok(false);
                }
                return Err(error);
            }
        }
        Ok(true)
    }

    fn schedule_as<S: WorthAction<Basis = Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>,
    {
        self.runtime_schedule_as::<S>(actor, name, temporal)
    }

    fn send_effect<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: WorthProgram + Declares<Effect, E>,
    {
        let bytes = RawBytes::try_new(worth_value::encode_column(message)?.into_vec())?;
        let (tx, _) = self.runtime_parts();
        tx.enqueue_effect(EffectIntent {
            destination: E::DESTINATION,
            operation: E::OPERATION,
            payload: EffectPayload::Inline(bytes),
            max_sends: None,
        });
        Ok(())
    }
}

impl<P: WorthProgram> OpsGovernanceWriteExt<P> for GovernanceTx<'_, P, true> {
    fn link_principals(&mut self, a: EntityId, b: EntityId) -> Result<(), Error> {
        Ok(self.runtime_parts().0.link_principals(a, b)?)
    }

    fn write_expiring_record<R: WorthRecord<Expiry = Expiring, Writer = GovernanceWritten>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        if !worth_query_runtime::admit_record_writer(
            true,
            R::RECORD.writer() == RecordWriter::Governance,
        ) {
            return Err(Error::unsupported(
                R::ROW_NAME,
                "action-written records cannot be written from Home::govern; declare `#[worth(governed)]`",
            ));
        }
        let (tx, core) = self.runtime_parts();
        let home = durable_layout(core, R::ROW_NAME)?;
        let (key, row) = home.keyed(record.into_slots()?)?;
        write_expiring_keyed(tx, home, &key, row, expires_at)
    }

    fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        Ok(self.runtime_parts().0.spend_program_nonce(space, digest)?)
    }
}

/// Operator extensions on [`RefTransaction`]: effect-question fencing,
/// sharing controls, target inspection, and joint signed-merge planning.
// v2-guard: law-trait
pub trait OpsRefTransactionExt<P: WorthProgram>: Sized {
    fn require_effect_question(
        self,
        home: &Home<P>,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<Self, Error>;

    fn target_in(&self, home: &Home<P>) -> Option<BranchId>;
    fn set_sharing(self, branch: BranchId, sharing: Sharing) -> Self;

    fn plan_signed_merge<
        A: InstalledAction<P, Refusal = Error> + WorthAction<Basis = Latest> + WorthRow,
    >(
        self,
        reviewed: &ConflictReview<P>,
        ticket: [u8; 32],
        input: A,
    ) -> Result<SignedMergePlan<P, A>, Error>
    where
        P: Declares<Action, A>;
}

impl<P: WorthProgram> OpsRefTransactionExt<P> for RefTransaction<'_, P> {
    fn require_effect_question(
        self,
        home: &Home<P>,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<Self, Error> {
        self.runtime_require_effect_question(home, question, row)
    }

    fn target_in(&self, home: &Home<P>) -> Option<BranchId> {
        self.runtime_target_in(home)
    }

    fn set_sharing(self, branch: BranchId, sharing: Sharing) -> Self {
        self.runtime_set_sharing(branch, sharing)
    }

    fn plan_signed_merge<
        A: InstalledAction<P, Refusal = Error> + WorthAction<Basis = Latest> + WorthRow,
    >(
        self,
        reviewed: &ConflictReview<P>,
        ticket: [u8; 32],
        input: A,
    ) -> Result<SignedMergePlan<P, A>, Error>
    where
        P: Declares<Action, A>,
    {
        fn run<P: WorthProgram, A: InstalledAction<P, Refusal = Error>>(
            d: &mut worth_query_host::Draft<'_, P, A>,
            input: A,
            resources: &P::Resources,
        ) -> Result<(), Error> {
            A::apply(d, input, resources).map(drop)
        }
        Ok(SignedMergePlan::from_state(
            self.runtime_plan_signed_merge(reviewed, ticket, input, run::<P, A>)?,
        ))
    }
}
