//! The commit boundary of a cross-branch projection.
//!
//! Before Relational writes a commit, this rule maps each touched entity of
//! the projected kind from its committed and proposed rows, and asks the
//! installed projection to judge the result. A refusal leaves no effect.
use super::engine::{MappedEntity, WorthQueryCrossBranchProjection};
use crate::domain_computation::primary_graph::application_invariant::{
    WorthQueryApplicationInvariantContext as Context,
    WorthQueryApplicationInvariantEntity as Entity,
    WorthQueryApplicationInvariantEntityBinding as EntityBinding,
    WorthQueryApplicationInvariantError as Error, WorthQueryApplicationInvariantReadView as View,
    WorthQueryApplicationInvariantRule, WorthQueryApplicationInvariantScopePlanner as Planner,
    WorthQueryApplicationInvariantVerdict as Verdict,
};
use crate::domain_computation::primary_graph::invariant_installation::WorthQueryApplicationInvariantSchemaResolver as Resolver;
use std::collections::{BTreeSet, HashMap};
use std::marker::PhantomData;
use std::sync::Arc;
use worth_foundational::facade::{AspectFieldLocator, AspectValue};
use worth_query_declaration::facade::application_schema::ApplicationSchema;
use worth_query_declaration::facade::cross_branch_projection::{
    CrossBranchFieldDenial, CrossBranchFieldSource, CrossBranchProjectionRow, CrossBranchRowFields,
    EntityId, EntityProjectionDelta, WorthCrossBranchProjectionSpec,
};
use worth_query_execution_lineage::facade::primary_graph::domain_refusal::{
    WorthQueryDomainRefusal, WorthQueryDomainRefusalBinding,
};

/// Installed as the projection's declared commit-boundary invariant.
pub struct CrossBranchCommitRule<Schema, P: WorthCrossBranchProjectionSpec> {
    projection: Arc<WorthQueryCrossBranchProjection<P>>,
    entity: EntityBinding<Schema, P::Row>,
    fields: Arc<HashMap<(String, String), AspectFieldLocator>>,
}

impl<Schema: ApplicationSchema, P: WorthCrossBranchProjectionSpec>
    CrossBranchCommitRule<Schema, P>
{
    /// Resolves the projected entity and its installed fields.
    pub fn resolve(
        resolver: &Resolver<'_, Schema>,
        projection: Arc<WorthQueryCrossBranchProjection<P>>,
    ) -> Result<Self, String> {
        let name = <P::Row as CrossBranchProjectionRow>::ENTITY;
        let entity_kind = resolver
            .layout
            .entity_kind(name)
            .ok_or_else(|| format!("the projected entity '{name}' is not installed"))?;
        let fields = resolver
            .layout
            .entity_fields(name)
            .map(|field| {
                (
                    (field.aspect.to_owned(), field.field.to_owned()),
                    field.locator.clone(),
                )
            })
            .collect();
        Ok(Self {
            projection,
            entity: EntityBinding {
                binding_identity: resolver.binding_identity.clone(),
                entity_kind,
                _marker: PhantomData,
            },
            fields: Arc::new(fields),
        })
    }

    fn row(
        &self,
        view: &View<'_, Schema>,
        entity: &Entity<Schema, P::Row>,
    ) -> Result<Option<P::Row>, Error<WorthQueryDomainRefusal>> {
        let source = ViewFields {
            view,
            entity,
            fields: &self.fields,
        };
        if !source.exists() {
            return Ok(None);
        }
        P::Row::decode(&CrossBranchRowFields::new(&source))
            .map(Some)
            .map_err(|_| Error::from(View::<Schema>::invalid_value("cross-branch projection row")))
    }
}

impl<Schema, P> WorthQueryApplicationInvariantRule<Schema> for CrossBranchCommitRule<Schema, P>
where
    Schema: ApplicationSchema,
    P: WorthCrossBranchProjectionSpec + Send + Sync + 'static,
    P::Row: Send + Sync,
{
    type Scope = Vec<NativeEntityId>;
    type Refusal = WorthQueryDomainRefusal;
    type RefusalBinding = WorthQueryDomainRefusalBinding;

    fn prepare_scope(
        &self,
        planner: &mut Planner<'_, '_, Schema>,
    ) -> Result<Self::Scope, Error<WorthQueryDomainRefusal>> {
        let mut touched = BTreeSet::new();
        for view in [planner.committed(), planner.proposed()] {
            for entity in view.touched_entities_of(&self.entity)? {
                touched.insert(entity.entity_id());
            }
        }
        Ok(touched.into_iter().collect())
    }

    fn evaluate(
        &self,
        context: &Context<'_, '_, Schema>,
        scope: &Self::Scope,
    ) -> Result<Verdict<WorthQueryDomainRefusal>, Error<WorthQueryDomainRefusal>> {
        let Some((branch, commit)) = context.proposal_head() else {
            return Ok(Verdict::Pass);
        };
        let (committed, proposed) = (context.committed(), context.proposed());
        let mut mapped: Vec<MappedEntity<P>> = Vec::with_capacity(scope.len());
        for &id in scope {
            let before = self.row(
                &committed,
                &committed.entity_handle(id, self.entity.entity_kind),
            )?;
            let after = self.row(
                &proposed,
                &proposed.entity_handle(id, self.entity.entity_kind),
            )?;
            let entity = foundational(id);
            mapped.push((
                entity,
                P::map_entity(entity, &EntityProjectionDelta::new(before, after)),
            ));
        }
        match self.projection.check_commit(&branch, commit, mapped) {
            Ok(()) => Ok(Verdict::Pass),
            Err(refusal) => {
                let message = if refusal.detail.trim().is_empty() {
                    refusal.code
                } else {
                    &refusal.detail
                };
                WorthQueryDomainRefusal::new(refusal.code, message)
                    .map(Verdict::Violation)
                    .map_err(|_| Error::from(View::<Schema>::invalid_value("cross-branch refusal")))
            }
        }
    }
}

type NativeEntityId = worth_relational::facade::identity::EntityId;

fn foundational(id: NativeEntityId) -> EntityId {
    EntityId::new(
        worth_foundational::facade::PartitionId(id.partition_value()),
        id.local_slot_value(),
        id.generation_value(),
    )
}

struct ViewFields<'a, 'v, Schema, Row> {
    view: &'a View<'v, Schema>,
    entity: &'a Entity<Schema, Row>,
    fields: &'a HashMap<(String, String), AspectFieldLocator>,
}

impl<Schema, Row> ViewFields<'_, '_, Schema, Row> {
    fn exists(&self) -> bool {
        self.view.is_visible(self.entity)
    }
}

impl<Schema, Row> CrossBranchFieldSource for ViewFields<'_, '_, Schema, Row> {
    fn value(
        &self,
        aspect: &str,
        field: &str,
    ) -> Result<Option<AspectValue>, CrossBranchFieldDenial> {
        let locator = self
            .fields
            .get(&(aspect.to_owned(), field.to_owned()))
            .ok_or(CrossBranchFieldDenial::Unavailable(
                "undeclared projection field",
            ))?;
        self.view
            .located_value(self.entity, locator)
            .map_err(|_| CrossBranchFieldDenial::Unavailable("projection field"))
    }
}
