//! Extended operator draft trait for advanced row, edge, lease, nonce,
//! naming, record-scan, and settlement-control operations.

use worth_exec::{CancellationToken, ExecutionBudget};
use worth_home::{RecordKey, RecordPage};
use worth_id::EntityId;
use worth_query_decl::lowering::{
    ActionWritten, AdmitsReader, Declares, Entity, Expiring, FieldRef, FieldType, GroupRef,
    IdentifiableRelation, Naming, Observed, Reach, Reads, Record, Reduction, Relation, RelationId,
    SplitsWith, WorthAction, WorthAspect, WorthEntity, WorthGroup, WorthNameDiscriminator,
    WorthNamingScheme, WorthObservedChannel, WorthPrincipal, WorthReach, WorthRecord,
    WorthReduction, WorthReferenceGate, WritableField, Writes, WritesField,
};
use worth_query_decl::{EntityRef, NamedRef, PurposeId, Timestamp, WorthProgram};
use worth_query_host::Error;
use worth_query_runtime::SignedTotal;
use worth_relational::{Birth, EntityName};

/// Extended operator write operations on [`worth_query_host::Draft`].
// v2-guard: law-trait
pub trait OpsDraftAdvancedExt<P, A> {
    fn insert_witnessed<E: WorthEntity<Origin: worth_query_decl::__macro::Unpacked>>(
        &mut self,
        key: &[u8],
        row: E,
        witnesses: &[EntityId],
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>;

    fn place_principal<E: WorthPrincipal>(
        &mut self,
        principal: EntityId,
        row: E,
    ) -> Result<EntityRef<E>, Error>
    where
        P: Declares<Entity, E>,
        A: Writes<E>;

    fn relate_identified<R: IdentifiableRelation>(
        &mut self,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
        payload: R,
    ) -> Result<RelationId<R>, Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>;

    fn rewire<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
        from: EntityRef<R::From>,
        to: EntityRef<R::To>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>;

    fn set_payload<R: IdentifiableRelation + WritableField<I, A>, T: FieldType, const I: u16>(
        &mut self,
        id: RelationId<R>,
        field: FieldRef<R, T, I>,
        value: T,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: WritesField<R, I>;

    fn unrelate_identified<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Relation, R>,
        A: Writes<R>;

    fn edge<R: IdentifiableRelation>(
        &mut self,
        id: RelationId<R>,
    ) -> Result<Option<(EntityRef<R::From>, EntityRef<R::To>, R)>, Error>
    where
        P: Declares<Relation, R>,
        A: Reads<R>;

    fn set_aspect<R: WorthAspect>(
        &mut self,
        entity: EntityRef<R::Of>,
        record: Option<R>,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>;

    fn write_expiring_record<R: WorthRecord<Expiry = Expiring, Writer = ActionWritten>>(
        &mut self,
        record: R,
        expires_at: Timestamp,
    ) -> Result<(), Error>
    where
        P: Declares<Record, R>,
        A: Writes<R>;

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
        R::Access: AdmitsReader<A, R>;

    fn staged_total<R: WorthReduction>(
        &mut self,
        at: &GroupRef<R::Group>,
    ) -> Result<SignedTotal, Error>
    where
        P: Declares<Reduction, R>,
        A: Reads<<R::Group as WorthGroup>::Row>;

    fn spend_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>
    where
        P: WorthProgram;

    fn is_nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error>
    where
        P: WorthProgram;

    fn name_entity<E: WorthEntity>(
        &mut self,
        id: EntityRef<E>,
        scheme: &'static str,
        occurrence: &[u8],
    ) -> Result<(EntityName, Birth), Error>
    where
        P: WorthProgram + Declares<Entity, E>,
        A: Writes<E>;

    fn named<S: WorthNamingScheme<Target: WorthEntity>>(
        &mut self,
        row: EntityRef<S::Target>,
    ) -> Result<NamedRef<S>, Error>
    where
        P: Declares<Naming, S> + Declares<Entity, S::Target>,
        A: Reads<S::Target>;

    fn verify_name(&self, bytes: [u8; 32]) -> Result<EntityName, Error>;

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
        A: Writes<S::Target>;

    fn require_unbroken<G: WorthReferenceGate, O: WorthEntity>(
        &mut self,
        owner: EntityRef<O>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, O>;

    fn require_fresh<C: WorthObservedChannel>(&mut self, subject: EntityId) -> Result<C, Error>
    where
        P: WorthProgram + Declares<Observed, C>,
        A: WorthAction + Reads<C>;

    fn require_principal_key_active(&mut self, key: &[u8]) -> Result<EntityId, Error>;

    fn purpose(&self) -> Option<PurposeId>
    where
        P: WorthProgram;

    fn reaches<R: WorthReach>(
        &mut self,
        from: EntityRef<R::Over>,
        to: EntityRef<R::Over>,
    ) -> Result<bool, Error>
    where
        P: Declares<Reach, R>,
        A: Reads<R::Over>;

    fn undo_group(&mut self, group: u64);
    fn limit_settlement(&mut self, budget: ExecutionBudget, stop: CancellationToken);

    fn expect_field<E: WorthEntity, T: FieldType, const I: u16>(
        &mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T, I>,
        expected: Option<T>,
    ) -> Result<(), Error>
    where
        P: Declares<Entity, E>,
        A: Reads<E>;
}
