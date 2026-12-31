//! Operator extension traits on `Draft` and `GovernanceTx`, plus re-exports
//! of snapshot, session, error, and detached-compute extensions.

mod branches_ops;
mod draft_ops;
mod draft_ops_impl;
mod error_ops;
mod gov;
mod read_ops;
mod read_ops_ext;
mod review_ops;
mod session_ops;
mod session_ops_impl;

use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{
    Action, Declares, Effect, Entity, FamilyAnswer, FamilyPart, FieldType, Latest, PlatformRecord,
    ProgramScope, Record, WorthAction, WorthAnswer, WorthEffect, Writes,
};
use worth_query_decl::{EntityRef, PurposeId, WorthProgram};
use worth_query_host::{Asked, Draft, Error};
use worth_query_runtime::{EffectField, PlatformRecordGrant, RuntimeDraft, Supplying};
use worth_relational::{
    EffectInput, EffectQuestion, EntityName, NamingBatch, OfEntity, StagedBlobId,
};
use worth_value::RawBytes;

pub use branches_ops::OpsSessionBranchesExt;
pub use draft_ops::OpsDraftAdvancedExt;
pub use error_ops::{detached_compute, OpsErrorExt};
pub use gov::{OpsGovernanceTxExt, OpsGovernanceWriteExt, OpsRefTransactionExt};
pub use read_ops::PinnedSnapshotOpsExt;
pub use read_ops_ext::OpsReadExt;
pub use review_ops::{OpsCommittedExt, OpsConflictReviewExt, OpsQueryPageExt, OpsReadinessExt};
pub use session_ops::{OpsSessionExt, PlatformSupply};

/// Operator and platform-service write extensions on [`Draft`].
// v2-guard: law-trait
pub trait OpsDraftExt<P, A> {
    fn put_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>;

    fn platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>;

    fn supplying<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<An>,
    ) -> Result<Supplying<An>, Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>;

    fn supply_part<C: FamilyPart<Permit = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        open: &mut Supplying<C::Owner>,
        key_meta: (<C as FamilyPart>::Key, C::Metadata),
        ticket: StagedBlobId,
    ) -> Result<C, Error>
    where
        P: Declares<Entity, C>,
        A: Writes<C::Owner>;

    fn supply_answer<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        open: Supplying<An>,
        value: &An::Value,
        directory: RawBytes,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>;

    fn answer_family<An: FamilyAnswer>(
        &self,
        row: EntityRef<An>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, An>;

    fn effect_input(
        &mut self,
        field: EffectField,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<EffectInput, Error>
    where
        P: WorthProgram;

    fn effect_origin(&self) -> (BranchId, u64)
    where
        P: WorthProgram;

    fn require_current_effect(&mut self, effect: u64, origin: BranchId) -> Result<u64, Error>
    where
        P: WorthProgram;

    fn require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error>
    where
        P: WorthProgram;

    fn settle_uploads(&mut self, tickets: &[StagedBlobId]) -> Result<(), Error>
    where
        P: WorthProgram;

    fn release_output_part<C, T>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<(), Error>
    where
        C: FamilyPart<
            Permit = worth_query_decl::lowering::JobAnswered,
            Slot = Option<worth_query_decl::BlobField<T>>,
            Payload = T,
        >,
        T: FieldType + worth_query_decl::WorthBinaryValue,
        P: Declares<Entity, C>,
        A: Writes<C>;

    fn rename<E: worth_query_decl::lowering::WorthEntity>(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error>
    where
        P: WorthProgram + Declares<Entity, E>,
        A: Writes<E>;

    fn send_with_inputs<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<EffectInput>,
    ) -> Result<(), Error>
    where
        P: Declares<Effect, E>;

    fn send_declared_effect(
        &mut self,
        destination: u64,
        operation: u64,
        payload: RawBytes,
    ) -> Result<(), Error>
    where
        P: WorthProgram;

    fn asked_inputs<An: WorthAnswer>(
        &mut self,
        asked: &Asked<An>,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<EffectInput>, Error>;

    fn asked_question<'q, An: WorthAnswer>(&self, asked: &'q Asked<An>) -> &'q RawBytes;

    fn schedule<S: WorthAction<Basis = Latest>>(
        &mut self,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>;

    fn unschedule(&mut self, name: &[u8]) -> Result<(), Error>
    where
        P: WorthProgram;
}

impl<P: ProgramScope, A> OpsDraftExt<P, A> for Draft<'_, P, A> {
    fn put_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        self.runtime_put_platform_record(grant, record)
    }

    fn platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
    {
        self.runtime_platform_record(grant, key)
    }

    fn supplying<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<An>,
    ) -> Result<Supplying<An>, Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>,
    {
        self.runtime_supplying(grant, row)
    }

    fn supply_part<C: FamilyPart<Permit = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        open: &mut Supplying<C::Owner>,
        key_meta: (<C as FamilyPart>::Key, C::Metadata),
        ticket: StagedBlobId,
    ) -> Result<C, Error>
    where
        P: Declares<Entity, C>,
        A: Writes<C::Owner>,
    {
        self.runtime_supply_part(grant, open, key_meta, ticket)
    }

    fn supply_answer<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        open: Supplying<An>,
        value: &An::Value,
        directory: RawBytes,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>,
    {
        self.runtime_supply_answer(grant, open, value, directory)
    }

    fn answer_family<An: FamilyAnswer>(
        &self,
        row: EntityRef<An>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, An>,
    {
        self.runtime_answer_family(row)
    }

    fn effect_input(
        &mut self,
        field: EffectField,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<EffectInput, Error>
    where
        P: WorthProgram,
    {
        self.runtime_effect_input(field, agent, purpose)
    }

    fn effect_origin(&self) -> (BranchId, u64)
    where
        P: WorthProgram,
    {
        self.runtime_effect_origin()
    }

    fn require_current_effect(&mut self, effect: u64, origin: BranchId) -> Result<u64, Error>
    where
        P: WorthProgram,
    {
        self.runtime_require_current_effect(effect, origin)
    }

    fn require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_require_effect_question(question, row)
    }

    fn settle_uploads(&mut self, tickets: &[StagedBlobId]) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_settle_uploads(tickets)
    }

    fn release_output_part<C, T>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        owner: EntityRef<C::Owner>,
        key: <C as FamilyPart>::Key,
    ) -> Result<(), Error>
    where
        C: FamilyPart<
            Permit = worth_query_decl::lowering::JobAnswered,
            Slot = Option<worth_query_decl::BlobField<T>>,
            Payload = T,
        >,
        T: FieldType + worth_query_decl::WorthBinaryValue,
        P: Declares<Entity, C>,
        A: Writes<C>,
    {
        self.runtime_release_output_part::<C, T>(grant, owner, key)
    }

    fn rename<E: worth_query_decl::lowering::WorthEntity>(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error>
    where
        P: WorthProgram + Declares<Entity, E>,
        A: Writes<E>,
    {
        self.runtime_rename::<E>(batch)
    }

    fn send_with_inputs<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<EffectInput>,
    ) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.runtime_send_with_inputs(message, max_sends, inputs)
    }

    fn send_declared_effect(
        &mut self,
        destination: u64,
        operation: u64,
        payload: RawBytes,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_send_declared_effect(destination, operation, payload)
    }

    fn asked_inputs<An: WorthAnswer>(
        &mut self,
        asked: &Asked<An>,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<EffectInput>, Error> {
        self.runtime_asked_inputs(asked, agent, purpose)
    }

    fn asked_question<'q, An: WorthAnswer>(&self, asked: &'q Asked<An>) -> &'q RawBytes {
        self.runtime_asked_question(asked)
    }

    fn schedule<S: WorthAction<Basis = Latest>>(
        &mut self,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>,
    {
        self.runtime_schedule::<S>(name, temporal)
    }

    fn unschedule(&mut self, name: &[u8]) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.runtime_unschedule(name)
    }
}
