//! Core draft, ref-transaction, and job-supply runtime trait implementations.

use worth_id::{BranchId, EntityId};
use worth_query_decl::lowering::{
    Action, Declares, Effect, Entity, FamilyAnswer, FamilyPart, FieldType, Latest, PlatformRecord,
    ProgramScope, Record, WorthAction, WorthAnswer, WorthEffect, Writes,
};
use worth_query_decl::{EntityRef, PurposeId, WorthProgram};
use worth_query_runtime::{
    EffectField, PlatformRecordGrant, RuntimeDraft, RuntimeRefTransaction, RuntimeSessionSupply,
    Supplying,
};
use worth_relational::{
    EffectInput, EffectQuestion, EntityName, NamingBatch, OfEntity, StagedBlobId,
};
use worth_value::RawBytes;

use crate::session::Session;
use crate::write::{Acted, Draft};
use crate::Error;

impl<P: ProgramScope, A> RuntimeDraft<P, A> for Draft<'_, P, A> {
    type Asked<An: WorthAnswer> = crate::write::Asked<An>;

    fn runtime_put_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        record: R,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
    {
        self.put_platform_record_inner(grant, record)
    }

    fn runtime_platform_record<R: PlatformRecord>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        key: &R::Key,
    ) -> Result<Option<R>, Error>
    where
        P: Declares<Record, R>,
    {
        self.platform_record_inner(grant, key)
    }

    fn runtime_supplying<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
        &mut self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<An>,
    ) -> Result<Supplying<An>, Error>
    where
        P: Declares<Entity, An>,
        A: Writes<An>,
    {
        self.supplying_inner(grant, row)
    }

    fn runtime_supply_part<C: FamilyPart<Permit = worth_query_decl::lowering::JobAnswered>>(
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
        self.supply_part_inner(grant, open, key_meta, ticket)
    }

    fn runtime_supply_answer<An: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>>(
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
        self.supply_answer_inner(grant, open, value, directory)
    }

    fn runtime_answer_family<An: FamilyAnswer>(
        &self,
        row: EntityRef<An>,
    ) -> Result<Option<(bool, RawBytes)>, Error>
    where
        P: Declares<Entity, An>,
    {
        self.answer_family_inner(row)
    }

    fn runtime_effect_input(
        &mut self,
        field: EffectField,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<EffectInput, Error>
    where
        P: WorthProgram,
    {
        self.effect_input_inner(field, agent, purpose)
    }

    fn runtime_effect_origin(&self) -> (BranchId, u64)
    where
        P: WorthProgram,
    {
        self.effect_origin_inner()
    }

    fn runtime_require_current_effect(
        &mut self,
        effect: u64,
        origin: BranchId,
    ) -> Result<u64, Error>
    where
        P: WorthProgram,
    {
        self.require_current_effect_inner(effect, origin)
    }

    fn runtime_require_effect_question(
        &mut self,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.require_effect_question_inner(question, row)
    }

    fn runtime_settle_uploads(&mut self, tickets: &[StagedBlobId]) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.settle_uploads_inner(tickets)
    }

    fn runtime_release_output_part<C, T>(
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
        self.release_output_part_inner::<C, T>(grant, owner, key)
    }

    fn runtime_rename<E: worth_query_decl::lowering::WorthEntity>(
        &mut self,
        batch: &NamingBatch<OfEntity>,
    ) -> Result<Vec<Vec<EntityName>>, Error>
    where
        P: WorthProgram + Declares<Entity, E>,
        A: Writes<E>,
    {
        self.rename_inner::<E>(batch)
    }

    fn runtime_send_with_inputs<E: WorthEffect>(
        &mut self,
        message: &E,
        max_sends: u32,
        inputs: Vec<EffectInput>,
    ) -> Result<(), Error>
    where
        P: Declares<Effect, E>,
    {
        self.send_with_inputs_inner(message, max_sends, inputs)
    }

    fn runtime_send_declared_effect(
        &mut self,
        destination: u64,
        operation: u64,
        payload: RawBytes,
    ) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.send_declared_effect_inner(destination, operation, payload)
    }

    fn runtime_asked_inputs<An: WorthAnswer>(
        &mut self,
        asked: &Self::Asked<An>,
        agent: EntityId,
        purpose: PurposeId,
    ) -> Result<Vec<EffectInput>, Error> {
        self.asked_inputs_inner(asked, agent, purpose)
    }

    fn runtime_asked_question<'q, An: WorthAnswer>(
        &self,
        asked: &'q Self::Asked<An>,
    ) -> &'q RawBytes {
        asked.question()
    }

    fn runtime_schedule<S: WorthAction<Basis = Latest>>(
        &mut self,
        name: &[u8],
        temporal: worth_signal::Temporal,
    ) -> Result<EntityId, Error>
    where
        P: WorthProgram + Declares<Action, S>,
    {
        self.schedule_inner::<S>(name, temporal)
    }

    fn runtime_unschedule(&mut self, name: &[u8]) -> Result<(), Error>
    where
        P: WorthProgram,
    {
        self.unschedule_inner(name)
    }
}

impl<P: WorthProgram> RuntimeRefTransaction<P> for crate::session::RefTransaction<'_, P> {
    type Home = crate::home::Home<P>;

    fn runtime_require_effect_question(
        self,
        home: &Self::Home,
        question: EffectQuestion,
        row: EntityId,
    ) -> Result<Self, Error> {
        self.require_effect_question_inner(home, question, row)
    }
}

impl<P: ProgramScope> RuntimeSessionSupply<P> for Session<P> {
    type Draft<'d, S> = Draft<'d, P, S>;
    type Acted<R> = Acted<R>;

    fn runtime_try_supply<A, S, R, E>(
        &self,
        grant: &PlatformRecordGrant<P>,
        row: EntityRef<A>,
        write: impl FnMut(&mut Self::Draft<'_, S>) -> Result<R, E>,
    ) -> Result<Self::Acted<R>, E>
    where
        P: WorthProgram,
        A: WorthAnswer<Supplier = worth_query_decl::lowering::JobAnswered>,
        S: WorthAction + Writes<A>,
        E: From<Error>,
    {
        self.try_supply_inner(grant, row, write)
    }
}
