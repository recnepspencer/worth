//! A request-local continuation over Native's actual unpublished candidate.
use super::*;
use crate::domain_computation::primary_graph::WorthQueryApplicationReadObservation;
use worth_relational::facade::{
    history::RelationalDescriptiveTouchGraph,
    runtime::{RelationalAppliedCandidateReadIdentity, RelationalPinnedRead},
};

pub type AuthoredStageDiscovery<S> = dyn Fn(
        &AuthoredEditStageContext<'_, '_, '_, S>,
        AuthoredStageImage<'_>,
        usize,
    ) -> Result<Option<CapturedAuthoredEditStage<S>>, WorthQueryOutputDemandDenial>
    + Send
    + Sync;

#[derive(Clone, Copy)]
pub struct AuthoredStageImage<'a> {
    pub before: &'a RelationalPinnedRead,
    pub reading_basis: &'a WorthQueryApplicationReadObservation,
    pub applied: &'a RelationalPinnedRead<RelationalAppliedCandidateReadIdentity>,
    pub authored_touches: Option<&'a RelationalDescriptiveTouchGraph>,
}

impl<S: ApplicationSchema> AuthoredEditStageContext<'_, '_, '_, S> {
    pub fn feature_touches<
        F: worth_query_declaration::facade::application_program::FeatureDependsOn<S>,
    >(
        &self,
        image: AuthoredStageImage<'_>,
    ) -> Option<(
        std::collections::BTreeSet<worth_relational::facade::identity::EntityId>,
        std::collections::BTreeSet<worth_relational::facade::identity::EntityId>,
    )> {
        use worth_query_declaration::facade::application_schema::fragment::{Entity, Relation};
        use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
        use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
        use worth_relational::facade::{
            history::RelationalDescriptiveTouch as Touch, transactions::RecordRef,
        };
        let layout = self
            .application()
            .runtime
            .primary_provider
            .graph_ref()
            .layout_ref();
        let feature = layout.entity_kind(F::Feature::NAME)?;
        let dependency = layout.relation(F::DependsOn::NAME)?.kind;
        let touches = image.authored_touches?.exact_touches()?;
        let mut typed = std::collections::BTreeSet::new();
        let mut features = std::collections::BTreeSet::new();
        let mut lifecycle = std::collections::BTreeSet::new();
        for touch in touches {
            match *touch {
                Touch::EntityLifecycle { entity, kind } => {
                    typed.insert(entity);
                    if kind == feature {
                        features.insert(entity);
                        lifecycle.insert(entity);
                    }
                }
                Touch::FieldRevision {
                    record: RecordRef::Entity(entity),
                    kind,
                    ..
                } => {
                    typed.insert(entity);
                    if kind == feature {
                        features.insert(entity);
                    }
                }
                Touch::RelationMembership {
                    kind,
                    source,
                    target,
                    ..
                } if kind == dependency => {
                    features.extend([source, target]);
                }
                _ => {}
            }
        }
        for touch in touches {
            if let Touch::AspectRevision {
                record: RecordRef::Entity(entity),
                ..
            } = touch
                && !typed.contains(entity)
            {
                return None;
            }
        }
        Some((features, lifecycle))
    }
}
