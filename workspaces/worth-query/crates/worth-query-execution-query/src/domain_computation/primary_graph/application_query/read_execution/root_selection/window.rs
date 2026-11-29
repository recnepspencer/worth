//! Admit a root window and translate Native's returned ordering keys.
use super::super::{
    read_execution_denial, tree_materialization::AdmittedOrdering,
    WorthQueryApplicationReadExecutionDenial as Denial,
    WorthQueryApplicationReadExecutionDenialKind as Kind,
};
use super::ReadPlan;
use crate::domain_computation::primary_graph::application_query::root_window::{
    compute_resume_anchor_proof, RootWindowAfter, WorthQueryApplicationRootWindow,
    WorthQueryApplicationRootWindowBoundary,
};
use std::sync::Arc;
use worth_query_declaration::facade::application_query::ApplicationQueryCardinality;
use worth_relational::facade::{
    identity::EntityId,
    runtime::{KeysetCursor, QueryPageAfter, QueryPageWindow, RelationalQueryPlanResult},
};

pub(in crate::domain_computation::primary_graph::application_query::read_execution) struct RootWindowSelection
{
    pub boundaries: Vec<WorthQueryApplicationRootWindowBoundary>,
    pub has_more_after_width: bool,
    pub started_at_beginning: bool,
    pub resume_anchor_proof: Option<[u8; 32]>,
}

pub(super) fn validate(
    plan: &ReadPlan<'_>,
    window: &WorthQueryApplicationRootWindow,
) -> Result<(), Denial> {
    if plan.contract.orbit().is_some() || plan.contract.component_selection().is_some() {
        return Err(read_execution_denial(Kind::TraversalUnavailable, plan.name));
    }
    if plan.contract.cardinality() != ApplicationQueryCardinality::Many {
        return Err(read_execution_denial(Kind::CardinalityMismatch, plan.name));
    }
    if window.width().get() > plan.maximum_result_count {
        return Err(read_execution_denial(Kind::ResultLimitExceeded, plan.name));
    }
    Ok(())
}

pub(super) struct AdmittedRootWindow {
    width: usize,
    after: Option<AdmittedAfter>,
}

enum AdmittedAfter {
    Boundary(KeysetCursor),
    Root(EntityId, [u8; 32]),
}

impl AdmittedRootWindow {
    pub(super) fn new(
        plan: &ReadPlan<'_>,
        window: &WorthQueryApplicationRootWindow,
        ordering: &AdmittedOrdering<'_>,
    ) -> Result<Self, Denial> {
        let after = match window.after_position() {
            Some(RootWindowAfter::Boundary(boundary)) => {
                let values = ordering
                    .terms()
                    .iter()
                    .map(|term| {
                        boundary
                            .ordering
                            .iter()
                            .find(|(slot, _)| slot.as_ref() == term.slot_type())
                            .map(|(_, value)| value.clone())
                            .ok_or_else(|| {
                                read_execution_denial(
                                    Kind::ProjectionUnavailable,
                                    term.result_path(),
                                )
                            })
                    })
                    .collect::<Result<_, _>>()?;
                Some(AdmittedAfter::Boundary(KeysetCursor {
                    values,
                    entity: boundary.root,
                }))
            }
            Some(RootWindowAfter::RootEntity { root, anchor_nonce }) => {
                let proof = compute_resume_anchor_proof(
                    anchor_nonce,
                    *root,
                    plan.snapshot.version_id(),
                    plan.window_request_binding(),
                );
                Some(AdmittedAfter::Root(*root, proof))
            }
            None => None,
        };

        Ok(Self {
            width: window.width().get(),
            after,
        })
    }

    pub(super) fn page(&self) -> QueryPageWindow<'_> {
        let after = self.after.as_ref().map(|after| match after {
            AdmittedAfter::Boundary(cursor) => QueryPageAfter::Cursor(cursor),
            AdmittedAfter::Root(entity, _) => QueryPageAfter::Entity(*entity),
        });
        QueryPageWindow {
            after,
            page_width: self.width,
        }
    }

    pub(super) fn complete(
        self,
        ordering: &AdmittedOrdering<'_>,
        result: &RelationalQueryPlanResult,
    ) -> RootWindowSelection {
        let boundaries = result
            .rows()
            .map(|row| WorthQueryApplicationRootWindowBoundary {
                ordering: ordering
                    .terms()
                    .iter()
                    .zip(&row.values)
                    .map(|(term, value)| (Arc::from(term.slot_type()), value.clone()))
                    .collect(),
                root: row.entity,
            })
            .collect();
        RootWindowSelection {
            boundaries,
            has_more_after_width: result.has_more(),
            started_at_beginning: self.after.is_none(),
            resume_anchor_proof: match self.after {
                Some(AdmittedAfter::Root(_, proof)) => Some(proof),
                _ => None,
            },
        }
    }
}
