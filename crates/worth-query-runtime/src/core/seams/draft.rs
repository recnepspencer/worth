//! Draft, ref-transaction, and job-supply internal runtime seams.

use worth_id::{BranchId, EntityId};
use worth_query_decl::{
    lowering::PlatformRecord, Declares, Entity, EntityRef, FamilyAnswer, FamilyPart, FieldType,
    Record, WorthAnswer, WorthEffect, WorthProgram, Writes,
};
use worth_relational::{
    EffectInput, EffectIntent, EffectQuestion, EntityName, NamingBatch, OfEntity, StagedBlobId,
};
use worth_value::{RawBytes, Value};

use super::EffectField;
use crate::{Error, PlatformRecordGrant, Supplying};

/// Internal seam implemented by `worth_query_host::Draft<'_, P, A>` for ops draft extensions.
// v2-guard: law-trait
pub trait RuntimeDraft<P, A> {
    type Asked<An: WorthAnswer>;

    fn runtime_put_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>;

    fn runtime_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        key: &[Value],
    ) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>;

    fn runtime_supplying<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<An>,
    ) -> Result<Supplying<An>, Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>;

    fn runtime_supply_part<C: FamilyPart<Permit = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        open: &mut Supplying<C::Owner>,
        key_meta: (C::Key, C::Metadata),
        ticket: StagedBlobId,
    ) -> Result<C, Error>
    where
        P: Declares<Entity, C>,
        A: Writes<C::Owner>;

    fn runtime_supply_answer<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        open: Supplying<An>,
        value: &An::Value,
        directory: RawBytes,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>;

    fn runtime_answer_family<An: FamilyAnswer>(
        &self,
        row: EntityRef<An>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, An>;

    fn runtime_effect_input(
        &mut self,
        field: EffectField,
        agent: EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<EffectInput, Error>
    where
        P: WorthProgram;

    fn runtime_effect_origin(&self) -> (BranchId, u64)
    where
        P: WorthProgram;

    fn runtime_require_current_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
    ) -> Result<u64, Error>
    where
        P: WorthProgram;

    fn runtime_require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error>
    where
        P: WorthProgram;

    fn runtime_settle_uploads(&mut self, tickets: &[StagedBlobId]) -> Result<(), Error>
    where
        P: WorthProgram;

    fn runtime_release_output_part<C, T>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        owner: EntityRef<C::Owner>,
        key: C::Key,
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

    fn runtime_rename(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error>
    where
        P: WorthProgram;

    fn runtime_send_effect(&mut self, intent: EffectIntent) -> Result<(), Error>
    where
        P: WorthProgram;

    fn runtime_send_with_inputs<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<EffectInput>,
    ) -> Result<(), Error>
    where
        P: Declares<worth_query_decl::Effect, E>;

    fn runtime_asked_inputs<An: WorthAnswer>(
        &mut self,
        asked: &Self::Asked<An>,
        agent: EntityId,
        purpose: worth_query_decl::PurposeId,
    ) -> Result<Vec<EffectInput>, Error>;

    fn runtime_schedule<S: worth_query_decl::WorthAction<Basis = worth_query_decl::Latest>>(
        &mut self,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<worth_query_decl::Action, S>;

    fn runtime_unschedule(&mut self, name: &[u8]) -> Result<(), Error>
    where
        P: WorthProgram;
}

/// Internal seam implemented by `worth_query_host::RefTransaction<'_, P>` for
/// operator effect-question fencing in `worth-query-ops`.
// v2-guard: law-trait
pub trait RuntimeRefTransaction<P: WorthProgram>: Sized {
    type Home;

    fn runtime_require_effect_question(
        self,
        home: &Self::Home,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<Self, Error>;
}

/// Internal seam for platform job-supply commits from `worth-query-ops`.
// v2-guard: law-trait
pub trait RuntimeSessionSupply<P> {
    type Draft<'d, S>;
    type Acted<R>;

    fn runtime_try_supply<A, S, R, E>(
        &self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<A>,
        write: impl FnMut(&mut Self::Draft<'_, S>) -> Result<R, E>,
    ) -> Result<Self::Acted<R>, E>
    where
        P: WorthProgram,
        A: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>,
        S: worth_query_decl::WorthAction + Writes<A>,
        E: From<Error>;
}
