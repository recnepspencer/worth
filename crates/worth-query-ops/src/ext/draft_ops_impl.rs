//! Implementation of [`OpsDraftAdvancedExt`] for [`Draft`].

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
use worth_query_host::{Draft, Error};
use worth_query_runtime::{RuntimeDraftOps, SignedTotal};
use worth_relational::{Birth, EntityName};

use super::OpsDraftAdvancedExt;

impl<P: ProgramScope, A> OpsDraftAdvancedExt<P, A> for Draft<'_, P, A> {
    fn insert_witnessed<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: &[EntityId],
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.runtime_insert_witnessed(key, row, witnesses)
    }

    fn place_principal<E: WorthPrincipal>(
        &mut self,
        principal: EntityId,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>,
    {
        self.runtime_place_principal(principal, row)
    }

    fn relate_identified<R: IdentifiableRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        payload: R,
    ) -> Result<RelationId<R>, Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.runtime_relate_identified(from, to, payload)
    }

    fn rewire<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.runtime_rewire(id, from, to)
    }

    fn set_payload<R: IdentifiableRelation + WritableField<I, A>, T: FieldType, const I: u16>(
        &mut self,
        id: RelationId<R>,
        field: FieldRef<R, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: WritesField<R, I>,
    {
        self.runtime_set_payload(id, field, value)
    }

    fn unrelate_identified<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>,
    {
        self.runtime_unrelate_identified(id)
    }

    fn edge<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<Option<(EntityRef<R::From>, EntityRef<R::To>, R)>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R>,
    {
        self.runtime_edge(id)
    }

    fn set_aspect<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: Option<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.runtime_set_aspect(entity, record)
    }

    fn write_expiring_record<R: WorthRecord<Expiry = Expiring, Writer = ActionWritten>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>,
    {
        self.runtime_write_expiring_record(record, expires_at)
    }

    fn scan_records<R: WorthRecord>(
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
        self.runtime_scan_records(prefix, after, limit, at)
    }

    fn staged_total<R: WorthReduction>(
        &mut self,
        at: &GroupRef<R::Group>,
    ) -> Result<SignedTotal, Error>
    where
        P: Declares<Reduction, R>,
        A: Reads<<R::Group as WorthGroup>::Row>,
    {
        self.runtime_staged_total::<R>(at)
    }

    fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>
    where
        P: WorthProgram,
    {
        self.runtime_spend_nonce(space, digest)
    }

    fn is_nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>
    where
        P: WorthProgram,
    {
        self.runtime_is_nonce_spent(space, digest)
    }

    fn name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error>
    where
        P: WorthProgram + Declares<Entity, E>,
        A: Writes<E>,
    {
        self.runtime_name_entity(id, scheme, occurrence)
    }

    fn named<S: WorthNamingScheme<Target: WorthEntity>>(
        &mut self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
        A: Reads<S::Target>,
    {
        self.runtime_named::<S>(row)
    }

    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error> {
        self.runtime_verify_name(bytes)
    }

    fn split_entity<S, D>(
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
        self.runtime_split_entity::<S, D>(parent, role, parts)
    }

    fn require_unbroken<G: WorthReferenceGate, O: WorthEntity>(
        &mut self,
        owner: EntityRef<O>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, O>,
    {
        self.runtime_require_unbroken::<G, O>(owner)
    }

    fn require_fresh<C: WorthObservedChannel>(&mut self, subject: EntityId) -> Result<C, Error>
    where
        P: WorthProgram + Declares<Observed, C>,
        A: WorthAction + Reads<C>,
    {
        self.runtime_require_fresh::<C>(subject)
    }

    fn require_principal_key_active(&mut self, key: &[u8]) -> Result<EntityId, Error> {
        self.runtime_require_principal_key_active(key)
    }

    fn purpose(&self) -> Option<PurposeId>
    where
        P: WorthProgram,
    {
        self.runtime_purpose()
    }

    fn reaches<R: WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<Reach, R>,
        A: Reads<R::Over>,
    {
        self.runtime_reaches::<R>(from, to)
    }

    fn undo_group(&mut self, group: u64) {
        self.runtime_undo_group(group);
    }

    fn limit_settlement(&mut self, budget: ExecutionBudget, stop: CancellationToken) {
        self.runtime_limit_settlement(budget, stop);
    }

    fn expect_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        expected: Option<T>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Reads<E>,
    {
        self.runtime_expect_field(id, field, expected)
    }
}
