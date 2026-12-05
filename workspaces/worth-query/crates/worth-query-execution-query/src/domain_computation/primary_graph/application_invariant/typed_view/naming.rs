//! Persistent-name reads on an installed invariant's read view.
//!
//! The view's posture decides what is recorded. `committed()` reads the
//! branch's names at the proposal's basis and never sees the proposal's own
//! births. `proposed()` also reads the names the commit under evaluation
//! mints, keeps and ends, as its own naming authority validated and minted
//! them: a pending birth answers with the identity and canonical parts
//! finalization records, and a record whose name the commit ends refuses.
//! When the commit's naming plan is refused, the read refuses
//! [`WorthQueryInvariantNameDenial::Names`] and the commit refuses with that
//! exact naming denial, whatever the rule decides.

use worth_query_declaration::facade::application_naming::{
    ApplicationGroupKind, NameSelection, RecordedNameBirth, ResolvedName, WorthQueryName,
};
use worth_query_declaration::facade::application_schema::{
    fragment, ApplicationEntityMarkerIdentity,
};
use worth_query_execution_foundation::facade::installed_naming::ExecutionNameReadDenial;
use worth_query_execution_naming::facade::{
    invariant_entity_birth_of, invariant_entity_name_of, invariant_group_name_of,
    invariant_relation_birth_of, invariant_relation_name_of, invariant_resolve_entity,
    invariant_resolve_group, invariant_resolve_relation, ExecutionNameResolveDenial,
    InvariantNameRead, InvariantNameResolution,
};
use worth_relational::facade::runtime::CustomInvariantNameReadDenial;

use super::super::{
    WorthQueryApplicationInvariantEntityBinding, WorthQueryApplicationInvariantRelationBinding,
};
use super::{
    WorthQueryApplicationInvariantEntity, WorthQueryApplicationInvariantReadView,
    WorthQueryApplicationInvariantRelation, WorthQueryInvariantAccessDenial,
};

type Resolution<Kind, Handle> = Result<
    Result<ResolvedName<Handle>, ExecutionNameResolveDenial<Kind>>,
    WorthQueryInvariantNameDenial,
>;

/// Why an invariant's persistent-name read refused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryInvariantNameDenial {
    /// The view's own controls refused the entity: another binding or view,
    /// another kind, outside the prepared scope, or not readable here.
    Access(WorthQueryInvariantAccessDenial),
    /// The name read refused: no name, an ended name, an unrecorded name, or
    /// a name another kind's scheme governs.
    Read(ExecutionNameReadDenial),
    /// The commit's names are unreadable: none supplied, the index is
    /// unavailable, the work budget is spent, or the naming plan is refused.
    Names(CustomInvariantNameReadDenial),
}

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    /// Resolve the held name at this view's admitted naming posture and issue
    /// an entity only after checking the rule's declared and prepared scope.
    pub fn resolve<E: ApplicationEntityMarkerIdentity<Schema>>(
        &self,
        binding: &WorthQueryApplicationInvariantEntityBinding<Schema, E>,
        name: &WorthQueryName<E>,
        selection: &NameSelection,
    ) -> Resolution<E, WorthQueryApplicationInvariantEntity<Schema, E>> {
        self.check_binding(&binding.binding_identity)
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        self.relations
            .require_entity_kind(binding.entity_kind)
            .map_err(|cause| {
                WorthQueryInvariantNameDenial::Access(super::map_structural_error(
                    cause,
                    E::IDENTIFIER,
                ))
            })?;
        map_resolution(
            invariant_resolve_entity::<Schema, E>(
                &self.names,
                &self.relations.read_budget(),
                name,
                selection,
            ),
            |id| {
                let entity = self.entity(id, binding.entity_kind);
                self.check_entity(&entity, binding.entity_kind)?;
                Ok(entity)
            },
        )
    }

    pub fn resolve_relation<R: fragment::Relation, From, To>(
        &self,
        binding: &WorthQueryApplicationInvariantRelationBinding<Schema, R, From, To>,
        name: &WorthQueryName<R>,
        selection: &NameSelection,
    ) -> Resolution<R, WorthQueryApplicationInvariantRelation<Schema, R, From, To>> {
        self.check_binding(&binding.binding_identity)
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        self.relations
            .require_relation_kind(binding.relation_kind)
            .map_err(|cause| {
                WorthQueryInvariantNameDenial::Access(super::map_structural_error(cause, R::NAME))
            })?;
        map_resolution(
            invariant_resolve_relation(&self.names, &self.relations.read_budget(), name, selection),
            |id| {
                let record = self
                    .relations
                    .relation(id)
                    .map_err(|cause| super::map_structural_error(cause, R::NAME))?;
                self.reads.edge();
                if record.kind_id != binding.relation_kind {
                    return Err(super::denial(
                        super::WorthQueryInvariantAccessDenialKind::RelationNotInstalled,
                        R::NAME,
                    ));
                }
                self.admission.relation(id, self.relations.read_budget())?;
                let from = self.entity(record.source, binding.from_kind);
                let to = self.entity(record.target, binding.to_kind);
                self.check_entity(&from, binding.from_kind)?;
                self.check_entity(&to, binding.to_kind)?;
                Ok(WorthQueryApplicationInvariantRelation {
                    relation_id: id,
                    from,
                    to,
                    _marker: std::marker::PhantomData,
                })
            },
        )
    }

    pub fn group_name_of<G, E>(
        &self,
        member: &WorthQueryApplicationInvariantEntity<Schema, E>,
    ) -> Result<Option<WorthQueryName<G>>, WorthQueryInvariantNameDenial>
    where
        G: ApplicationGroupKind,
        E: ApplicationEntityMarkerIdentity<Schema>,
    {
        let name = self.name_of(member)?;
        settle(invariant_group_name_of::<Schema, G, E>(&self.names, &name))
    }

    pub fn resolve_group<G, E>(
        &self,
        members: &WorthQueryApplicationInvariantEntityBinding<Schema, E>,
        name: &WorthQueryName<G>,
        selection: &NameSelection,
    ) -> Resolution<G, WorthQueryName<G>>
    where
        G: ApplicationGroupKind,
        E: ApplicationEntityMarkerIdentity<Schema>,
    {
        self.check_binding(&members.binding_identity)
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        self.relations
            .require_entity_kind(members.entity_kind)
            .map_err(|cause| {
                WorthQueryInvariantNameDenial::Access(super::map_structural_error(
                    cause,
                    E::IDENTIFIER,
                ))
            })?;
        invariant_resolve_group(&self.names, &self.relations.read_budget(), name, selection)
            .map_err(WorthQueryInvariantNameDenial::Names)
    }

    pub fn relation_name_of<R: fragment::Relation, From, To>(
        &self,
        relation: &WorthQueryApplicationInvariantRelation<Schema, R, From, To>,
    ) -> Result<WorthQueryName<R>, WorthQueryInvariantNameDenial> {
        self.check_entity(relation.from(), relation.from().kind)
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        self.check_entity(relation.to(), relation.to().kind)
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        self.admission
            .relation(relation.relation_id(), self.relations.read_budget())
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        settle(invariant_relation_name_of::<R>(
            &self.names,
            relation.relation_id(),
        ))
    }

    pub fn relation_birth_of<R: fragment::Relation>(
        &self,
        name: &WorthQueryName<R>,
    ) -> Result<RecordedNameBirth<R>, WorthQueryInvariantNameDenial> {
        settle(invariant_relation_birth_of::<R>(&self.names, name))
    }

    /// The admitted `WorthQueryName<Entity>` `entity` carries in this view.
    ///
    /// The entity must be readable here: this view's binding and posture,
    /// its declared kind, and inside the prepared scope. A record that
    /// carries no name refuses `RecordNotNamed`, typed, as an unnamed kind's
    /// records always do.
    ///
    /// Complexity: one entity read plus O(1) expected name probes.
    pub fn name_of<Entity>(
        &self,
        entity: &WorthQueryApplicationInvariantEntity<Schema, Entity>,
    ) -> Result<WorthQueryName<Entity>, WorthQueryInvariantNameDenial>
    where
        Entity: ApplicationEntityMarkerIdentity<Schema>,
    {
        self.check_entity(entity, entity.kind)
            .map_err(WorthQueryInvariantNameDenial::Access)?;
        settle(invariant_entity_name_of::<Schema, Entity>(
            &self.names,
            entity.entity_id,
        ))
    }

    /// The recorded birth of a held entity name in this view: decode it with
    /// `RecordedNameBirth::decode_discriminator::<D>()`. Its parents and the
    /// names its discriminator references are admitted in this same view.
    ///
    /// Complexity: O(1) expected probes per parent and referenced name, plus
    /// O(B) for the B discriminator bytes.
    pub fn birth_of<Entity>(
        &self,
        name: &WorthQueryName<Entity>,
    ) -> Result<RecordedNameBirth<Entity>, WorthQueryInvariantNameDenial>
    where
        Entity: ApplicationEntityMarkerIdentity<Schema>,
    {
        settle(invariant_entity_birth_of::<Schema, Entity>(
            &self.names,
            name,
        ))
    }
}

fn settle<T>(read: InvariantNameRead<T>) -> Result<T, WorthQueryInvariantNameDenial> {
    read.map_err(WorthQueryInvariantNameDenial::Names)?
        .map_err(WorthQueryInvariantNameDenial::Read)
}

fn map_resolution<K, Raw, Handle>(
    result: InvariantNameResolution<K, Raw>,
    mut issue: impl FnMut(Raw) -> Result<Handle, WorthQueryInvariantAccessDenial>,
) -> Resolution<K, Handle> {
    let outcome = match result.map_err(WorthQueryInvariantNameDenial::Names)? {
        Ok(outcome) => outcome,
        Err(refusal) => return Ok(Err(refusal)),
    };
    let resolved = match outcome {
        ResolvedName::Exact(raw) => issue(raw).map(ResolvedName::Exact),
        ResolvedName::Plural(raw) => raw
            .into_iter()
            .map(issue)
            .collect::<Result<_, _>>()
            .map(ResolvedName::Plural),
        ResolvedName::Retired { at_commit } => Ok(ResolvedName::Retired { at_commit }),
    };
    resolved
        .map(Ok)
        .map_err(WorthQueryInvariantNameDenial::Access)
}
