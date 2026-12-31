//! Operator governance-transaction and ref-transaction extensions.

use worth_authz::Ability;
use worth_id::{BranchId, EntityId, RefusalKind};
use worth_query_decl::{
    Declares, PurposeId, Record, WorthAction, WorthEffect, WorthProgram, WorthRecord,
};
use worth_query_host::{Error, GovernanceTx, Home, RefTransaction, Session};
use worth_query_runtime::{
    corrupt, durable_layout, program_space, RuntimeGovernanceTx, RuntimeRefTransaction,
    RuntimeSession,
};
use worth_relational::{EffectIntent, EffectPayload, EffectQuestion, EffectStanding, StagedBlobId};
use worth_value::{RawBytes, Value};

/// Operator effect-custody and schedule extensions on [`GovernanceTx`].
// v2-guard: law-trait
pub trait OpsGovernanceTxExt<P, const WRITE: bool> {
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
        key: &[Value],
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

    fn schedule_as<S: WorthAction<Basis = worth_query_decl::Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<worth_query_decl::Action, S>;

    fn send_effect<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: WorthProgram + Declares<worth_query_decl::Effect, E>;
}

impl<P, const WRITE: bool> OpsGovernanceTxExt<P, WRITE> for GovernanceTx<'_, P, WRITE> {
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

    fn record_effect_id<R: WorthRecord>(
        &mut self,
        key: &[Value],
        ordinal: u64,
    ) -> Result<u64, Error>
    where
        P: Declares<Record, R>,
    {
        let (tx, core) = self.runtime_parts();
        let home = durable_layout(core, R::ROW_NAME)?;
        let ordinal = u16::try_from(ordinal).map_err(|_| corrupt("effect ordinal"))?;
        Ok(tx.keyed_record_effect_id(&program_space(home), &home.key_bytes(key)?, ordinal)?)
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
                if matches!(
                    error.refusal_kind(),
                    RefusalKind::Authz | RefusalKind::NotFound
                ) {
                    return Ok(false);
                }
                return Err(error);
            }
        }
        Ok(true)
    }

    fn schedule_as<S: WorthAction<Basis = worth_query_decl::Latest>>(
        &mut self,
        actor: EntityId,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<worth_query_decl::Action, S>,
    {
        self.runtime_schedule_as::<S>(actor, name, temporal)
    }

    fn send_effect<E: WorthEffect>(&mut self, message: &E) -> Result<(), Error>
    where
        P: WorthProgram + Declares<worth_query_decl::Effect, E>,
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

/// Operator effect-question fencing on [`RefTransaction`].
// v2-guard: law-trait
pub trait OpsRefTransactionExt<P: WorthProgram>: Sized {
    fn require_effect_question(
        self,
        home: &Home<P>,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<Self, Error>;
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
}
