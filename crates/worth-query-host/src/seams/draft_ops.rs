//! Extended operator draft runtime trait implementation.

use worth_exec::{CancellationToken, ExecutionBudget};
use worth_home::{RecordKey, RecordPage};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    ActionWritten, AdmitsReader, Declares, Entity, Expiring, FieldRef, FieldType, GroupRef,
    IdentifiableRelation, Naming, Observed, ProgramScope, Reach, Reads, Record, Reduction,
    Relation, RelationId, SplitsWith, WorthAction, WorthAspect, WorthEntity, WorthGroup,
    WorthNameDiscriminator, WorthNamingScheme, WorthObservedChannel, WorthPrincipal, WorthReach,
    WorthRecord, WorthReduction, WorthReferenceGate, WritableField, Writes, WritesField,
};
use worth_query_decl::{EntityRef, NamedRef, PurposeId, Timestamp, WorthProgram};
use worth_query_runtime::{RuntimeDraftOps, SignedTotal};
use worth_relational::{Birth, EntityName};

use crate::write::Draft;
use crate::Error;

impl<P: ProgramScope, A> RuntimeDraftOps<P, A> for Draft<'_, P, A> {
    fn runtime_insert_witnessed<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: &[EntityId],
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.insert_witnessed_inner(key, row, witnesses)
    }

    fn runtime_place_principal<E: WorthPrincipal>(
        &mut self,
        principal: EntityId,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.place_principal_inner(principal, row)
    }

    fn runtime_relate_identified<R: IdentifiableRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        payload: R,
    ) -> Result<RelationId<R>, Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.relate_identified_inner(from, to, payload)
    }

    fn runtime_rewire<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.rewire_inner(id, from, to)
    }

    fn runtime_set_payload<
        R: IdentifiableRelation + WritableField<I, A>,
        T: FieldType,
        const I: u16,
    >(
        &mut self,
        id: RelationId<R>,
        field: FieldRef<R, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: WritesField<R, I>,
    {
        self.set_payload_inner(id, field, value)
    }

    fn runtime_unrelate_identified<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.unrelate_identified_inner(id)
    }

    fn runtime_edge<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<Option<(EntityRef<R::From>, EntityRef<R::To>, R)>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R>,
    {
        self.edge_inner(id)
    }

    fn runtime_set_aspect<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: Option<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.set_aspect_inner(entity, record)
    }

    fn runtime_write_expiring_record<R: WorthRecord<Expiry = Expiring, Writer = ActionWritten>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.write_expiring_record_inner(record, expires_at)
    }

    fn runtime_scan_records<R: WorthRecord>(
        &mut self,
        prefix: &[u8],
        after: Option<&RecordKey>,
        limit: usize,
        at: Option<Timestamp>,
    ) -> Result<RecordPage<R>, Error>
    where
        P: Declares<Record, R>,
        A: Reads<R>,
        R::Access: AdmitsReader<A, R>,
    {
        self.scan_records_inner(prefix, after, limit, at)
    }

    fn runtime_staged_total<R: WorthReduction>(
        &mut self,
        at: &GroupRef<R::Group>,
    ) -> Result<SignedTotal, Error>
    where
        P: Declares<Reduction, R>,
        A: Reads<<R::Group as WorthGroup>::Row>,
    {
        self.staged_total_inner::<R>(at)
    }

    fn runtime_spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>
    where
        P: WorthProgram,
    {
        self.spend_nonce_inner(space, digest)
    }

    fn runtime_is_nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>
    where
        P: WorthProgram,
    {
        self.is_nonce_spent_inner(space, digest)
    }

    fn runtime_name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error>
    where
        P: WorthProgram + Declares<Entity, E>,
        A: Writes<E>,
    {
        self.name_entity_inner(id, scheme, occurrence)
    }

    fn runtime_named<S: WorthNamingScheme<Target: WorthEntity>>(
        &mut self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
        A: Reads<S::Target>,
    {
        self.named_inner::<S>(row)
    }

    fn runtime_verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.verify_name_inner(bytes)
    }

    fn runtime_split_entity<S, D>(
        &mut self,
        parent: EntityName,
        role: S::Role,
        parts: &[(D, EntityRef<S::Target>)],
    ) -> Result<Vec<EntityName>, Error>
    where
        S: SplitsWith<D>,
        S::Target: WorthEntity,
        D: WorthNameDiscriminator<Role = S::Role>,
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
        A: Writes<S::Target>,
    {
        self.split_entity_inner::<S, D>(parent, role, parts)
    }

    fn runtime_require_unbroken<G: WorthReferenceGate, O: WorthEntity>(
        &mut self,
        owner: EntityRef<O>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, O>,
    {
        self.require_unbroken_inner::<G, O>(owner)
    }

    fn runtime_require_fresh<C: WorthObservedChannel>(
        &mut self,
        subject: EntityId,
    ) -> Result<C, Error>
    where
        P: WorthProgram + Declares<Observed, C>,
        A: WorthAction + Reads<C>,
    {
        self.require_fresh_inner::<C>(subject)
    }

    fn runtime_require_principal_key_active(&mut self, key: &[u8]) -> Result<EntityId, Error> {
        self.require_principal_key_active_inner(key)
    }

    fn runtime_purpose(&self) -> Option<PurposeId>
    where
        P: WorthProgram,
    {
        self.purpose_inner()
    }

    fn runtime_reaches<R: WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<Reach, R>,
        A: Reads<R::Over>,
    {
        self.reaches_inner::<R>(from, to)
    }

    fn runtime_undo_group(&mut self, group: u64) {
        self.undo_group_inner(group);
    }

    fn runtime_limit_settlement(&mut self, budget: ExecutionBudget, stop: CancellationToken) {
        self.limit_settlement_inner(budget, stop);
    }

    fn runtime_expect_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        expected: Option<T>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Reads<E>,
    {
        self.expect_field_inner(id, field, expected)
    }
}
