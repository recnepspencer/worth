use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationRefusalKind as AuthorizationRefusal;
use worth_relational::facade::authorization::{
    RelationalAuthorizationEntityAnchor, RelationalAuthorizationFieldComparison,
    RelationalAuthorizationFieldConstraint, RelationalAuthorizationFieldOperand,
    RelationalAuthorizationObservationPlan, RelationalAuthorizationPathPlan,
    RelationalAuthorizationPredicate, RelationalAuthorizationRelatedEntityConstraint,
};

use super::super::super::capability_registry::{
    WorthQueryCapabilityLineageBindings, WorthQueryInstalledCapabilityPlan,
};
use super::super::super::operation_progression::WorthQueryCapabilityContextKey;
use super::super::super::retained_capability_request::WorthQueryRetainedCapabilityRequest;
use super::super::super::WorthQueryRuntimeTimeSample;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenialKind;
use worth_query_execution_contracts::facade::WorthQueryOperationAuthorizationDenial;

use super::ObservedDelegationTransition;

#[allow(clippy::too_many_arguments)]
pub(super) fn observe_transition(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    relational: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: worth_relational::facade::snapshots::SnapshotHandle,
    installed: &WorthQueryInstalledCapabilityPlan,
    request: &WorthQueryRetainedCapabilityRequest,
    sample: &WorthQueryRuntimeTimeSample,
    child: worth_relational::facade::identity::EntityId,
    parent: worth_relational::facade::identity::EntityId,
) -> Result<ObservedDelegationTransition, WorthQueryOperationAuthorizationDenial> {
    let delegation = installed.delegation();
    let lineage = delegation.delegable_lineage(installed.contract().name())?;
    let root_anchor = delegation
        .resource_root_anchor
        .as_ref()
        .map(|anchor| {
            request
                .context()
                .get(&WorthQueryCapabilityContextKey::from_anchor(anchor))
                .copied()
                .map(|entity| (anchor.kind, entity))
                .ok_or_else(|| {
                    denial(
                        WorthQueryOperationAuthorizationDenialKind::Refused(
                            AuthorizationRefusal::DelegationRejected,
                        ),
                        installed.contract().name(),
                    )
                })
        })
        .transpose()?;
    let extent = &delegation.resource_extent;
    let narrowing_traversals = [lineage.parent.clone(), delegation.resource.clone()]
        .into_iter()
        .chain(extent.iter().cloned())
        .collect::<Vec<_>>();
    let scope_ordinal = narrowing_traversals.len();
    let mut narrowing_anchors = vec![RelationalAuthorizationEntityAnchor::new(
        1,
        installed.grant_kind(),
        parent,
    )];
    if let Some((root_kind, root_entity)) = root_anchor {
        narrowing_anchors.push(RelationalAuthorizationEntityAnchor::new(
            2,
            root_kind,
            root_entity,
        ));
        narrowing_anchors.push(RelationalAuthorizationEntityAnchor::new(
            scope_ordinal,
            installed.scope_kind(),
            request.resource(),
        ));
    }
    let narrowing = RelationalAuthorizationPathPlan::new(
        narrowing_traversals,
        parent_predicates(installed, sample),
    )
    .with_entity_anchors(narrowing_anchors)
    .with_field_constraints(narrowing_constraints(installed, lineage, scope_ordinal))
    .with_related_entities(related_constraint(installed, request));

    let link_traversals = [
        lineage.grantor.clone(),
        delegation.grantee.clone(),
        delegation.resource.clone(),
    ]
    .into_iter()
    .chain(extent.iter().cloned())
    .collect::<Vec<_>>();
    let mut link_anchors = vec![RelationalAuthorizationEntityAnchor::new(
        2,
        installed.grant_kind(),
        parent,
    )];
    if let Some((root_kind, root_entity)) = root_anchor {
        link_anchors.push(RelationalAuthorizationEntityAnchor::new(
            3,
            root_kind,
            root_entity,
        ));
        link_anchors.push(RelationalAuthorizationEntityAnchor::new(
            link_traversals.len(),
            installed.scope_kind(),
            request.resource(),
        ));
    }
    let link =
        RelationalAuthorizationPathPlan::new(link_traversals, []).with_entity_anchors(link_anchors);
    if extent.len() > 1 {
        verify_unique_grantor(
            execution,
            relational,
            snapshot.clone(),
            installed,
            lineage,
            child,
            parent,
        )?;
    }
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot,
        child,
        request.resource(),
        installed.grant_kind(),
        installed.scope_kind(),
        [narrowing, link],
    )
    .map_err(|cause| {
        WorthQueryOperationAuthorizationDenial::invalid_authorization_plan(
            installed.contract().name(),
            cause,
        )
    })?;
    let evidence = relational
        .observe_authorization(plan, execution)
        .map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                installed.contract().name(),
                cause,
            )
        })?;
    let [narrowing, link] = evidence.paths() else {
        return Err(invalid_policy(installed.contract().name()));
    };
    let grantor = link.witness().and_then(|witness| witness.entity_at(1));
    let frontier_exceeded = extent.len() <= 1 && evidence.counters().maximum_frontier_width > 1;
    if !narrowing.matched()
        || !link.matched()
        || !narrowing.exhaustive()
        || !link.exhaustive()
        || frontier_exceeded
        || grantor.is_none()
    {
        return Err(denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::DelegationRejected,
            ),
            installed.contract().name(),
        ));
    }
    Ok(ObservedDelegationTransition {
        evidence,
        grantor: grantor.expect("checked above"),
    })
}

fn verify_unique_grantor(
    execution: &worth_execution::ExecutionRequest<'_, '_>,
    relational: &worth_relational::facade::runtime::RelationalRuntime,
    snapshot: worth_relational::facade::snapshots::SnapshotHandle,
    installed: &WorthQueryInstalledCapabilityPlan,
    lineage: &WorthQueryCapabilityLineageBindings,
    child: worth_relational::facade::identity::EntityId,
    parent: worth_relational::facade::identity::EntityId,
) -> Result<(), WorthQueryOperationAuthorizationDenial> {
    let grantor_path = RelationalAuthorizationPathPlan::new(
        [
            lineage.grantor.clone(),
            installed.delegation().grantee.clone(),
        ],
        [],
    )
    .with_entity_anchors([RelationalAuthorizationEntityAnchor::new(
        2,
        installed.grant_kind(),
        parent,
    )]);
    let plan = RelationalAuthorizationObservationPlan::try_new(
        snapshot,
        child,
        parent,
        installed.grant_kind(),
        installed.grant_kind(),
        [grantor_path],
    )
    .map_err(|cause| {
        WorthQueryOperationAuthorizationDenial::invalid_authorization_plan(
            installed.contract().name(),
            cause,
        )
    })?;
    let evidence = relational
        .observe_authorization(plan, execution)
        .map_err(|cause| {
            WorthQueryOperationAuthorizationDenial::relational_observation_rejected(
                installed.contract().name(),
                cause,
            )
        })?;
    let [path] = evidence.paths() else {
        return Err(invalid_policy(installed.contract().name()));
    };
    if !path.matched() || !path.exhaustive() || evidence.counters().maximum_frontier_width > 1 {
        return Err(denial(
            WorthQueryOperationAuthorizationDenialKind::Refused(
                AuthorizationRefusal::DelegationRejected,
            ),
            installed.contract().name(),
        ));
    }
    Ok(())
}

fn parent_predicates(
    installed: &WorthQueryInstalledCapabilityPlan,
    sample: &WorthQueryRuntimeTimeSample,
) -> Vec<RelationalAuthorizationPredicate> {
    let delegation = installed.delegation();
    // An open bound admits every instant on its side: it adds no predicate.
    let bounds = [
        (
            &delegation.not_before,
            RelationalAuthorizationFieldComparison::AtMost,
        ),
        (
            &delegation.not_after,
            RelationalAuthorizationFieldComparison::AtLeast,
        ),
    ];
    std::iter::once(RelationalAuthorizationPredicate::new(
        1,
        installed.grant_kind(),
        delegation.active_status.0.clone(),
        delegation.active_status.1.clone(),
    ))
    .chain(bounds.into_iter().filter_map(|(bound, comparison)| {
        bound.as_ref().map(|bound| {
            RelationalAuthorizationPredicate::compare(
                1,
                installed.grant_kind(),
                bound.clone(),
                comparison,
                sample.value().clone(),
            )
        })
    }))
    .collect()
}

fn narrowing_constraints(
    installed: &WorthQueryInstalledCapabilityPlan,
    lineage: &WorthQueryCapabilityLineageBindings,
    scope_ordinal: usize,
) -> Vec<RelationalAuthorizationFieldConstraint> {
    let bindings = &installed.delegation();
    let mut constraints = vec![
        constraint(
            installed,
            &bindings.action,
            RelationalAuthorizationFieldComparison::Equal,
        ),
        constraint(
            installed,
            &bindings.purpose,
            RelationalAuthorizationFieldComparison::Equal,
        ),
        constraint(
            installed,
            &lineage.grant_workflow,
            RelationalAuthorizationFieldComparison::Equal,
        ),
        constraint(
            installed,
            &lineage.remaining,
            RelationalAuthorizationFieldComparison::StrictlyLess,
        ),
    ];
    // A child sits inside its parent's window on every closed side; an open
    // side is unbounded for parent and child alike, so it constrains nothing.
    if let Some(not_before) = &bindings.not_before {
        constraints.push(constraint(
            installed,
            not_before,
            RelationalAuthorizationFieldComparison::AtLeast,
        ));
    }
    if let Some(not_after) = &bindings.not_after {
        constraints.push(constraint(
            installed,
            not_after,
            RelationalAuthorizationFieldComparison::AtMost,
        ));
    }
    if let Some(disclosure) = &bindings.disclosure {
        constraints.push(constraint(
            installed,
            disclosure,
            RelationalAuthorizationFieldComparison::Equal,
        ));
    }
    if let Some(amount) = &bindings.magnitude {
        constraints.push(constraint(
            installed,
            amount,
            RelationalAuthorizationFieldComparison::AtMost,
        ));
    }
    constraints.push(RelationalAuthorizationFieldConstraint::new(
        RelationalAuthorizationFieldOperand::new(
            1,
            installed.grant_kind(),
            lineage.grant_workflow.clone(),
        ),
        RelationalAuthorizationFieldComparison::Equal,
        RelationalAuthorizationFieldOperand::new(
            scope_ordinal,
            installed.scope_kind(),
            lineage.resource_workflow.clone(),
        ),
    ));
    constraints
}

fn constraint(
    installed: &WorthQueryInstalledCapabilityPlan,
    field: &worth_foundational::facade::AspectFieldLocator,
    comparison: RelationalAuthorizationFieldComparison,
) -> RelationalAuthorizationFieldConstraint {
    RelationalAuthorizationFieldConstraint::new(
        RelationalAuthorizationFieldOperand::new(0, installed.grant_kind(), field.clone()),
        comparison,
        RelationalAuthorizationFieldOperand::new(1, installed.grant_kind(), field.clone()),
    )
}

fn related_constraint(
    installed: &WorthQueryInstalledCapabilityPlan,
    request: &WorthQueryRetainedCapabilityRequest,
) -> Vec<RelationalAuthorizationRelatedEntityConstraint> {
    match (&installed.delegation().related, request.related()) {
        (Some(traversal), Some(entity)) => {
            vec![RelationalAuthorizationRelatedEntityConstraint::new(
                1,
                traversal.clone(),
                entity,
            )]
        }
        (None, None) => Vec::new(),
        (Some(_), None) | (None, Some(_)) => Vec::new(),
    }
}

fn invalid_policy(subject: &str) -> WorthQueryOperationAuthorizationDenial {
    denial(
        WorthQueryOperationAuthorizationDenialKind::Refused(
            AuthorizationRefusal::InvalidInstalledPolicy,
        ),
        subject,
    )
}

fn denial(
    kind: WorthQueryOperationAuthorizationDenialKind,
    subject: impl Into<String>,
) -> WorthQueryOperationAuthorizationDenial {
    WorthQueryOperationAuthorizationDenial::new(kind, subject)
}
