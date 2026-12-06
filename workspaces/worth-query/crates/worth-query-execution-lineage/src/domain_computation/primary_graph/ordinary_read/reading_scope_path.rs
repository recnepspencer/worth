//! A related reading scope resolved on one exact Native observation.
use super::super::{
    projection_read_origin::ProjectionReadOriginRef,
    root_path_selection::{
        self, RootPathReadBasis, RootPathReadDenial, RootPathReadPorts, RootPathSelectionRequest,
    },
};
use super::projection::WorthQueryApplicationProjectionAuthority;
use crate::domain_computation::authorization::reading_scope::{
    ReadingScopeRequest, ResolvedReadingScope,
};
use worth_execution::ExecutionRequest;
use worth_query_declaration::facade::application_query::RelationDirection;
use worth_query_execution_contracts::facade::{
    RootPathOrientation, WorthQueryOperationAuthorizationDenialKind as Kind,
    WorthQueryOperationAuthorizationRefusalKind as Refusal,
};
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_execution_runtime::facade::WorthQueryOperationAuthorizationDenial as Denial;
use worth_query_installation::facade::ApplicationSchema;
use worth_query_installation::facade::WorthQueryInstalledRootPath;
use worth_relational::facade::identity::{EntityId, KindId};

pub fn resolve_reading_scope(
    request: ReadingScopeRequest<'_, '_, '_>,
) -> Result<ResolvedReadingScope, Denial> {
    let ReadingScopeRequest {
        execution,
        runtime,
        snapshot,
        graph,
        path,
        root,
        root_name,
        candidate,
    } = request;
    let pin = runtime
        .read_truth()
        .pin_read_capability(snapshot, &[], execution)
        .map_err(|_| mismatch(root_name))?;
    let (entity, kind) = terminal(
        &RootPathReadBasis {
            execution,
            runtime: &pin,
            origin: ProjectionReadOriginRef::Committed(snapshot),
            graph,
            projection: pin.project_read(),
        },
        path,
        root,
        root_name,
    )?;
    if let Some(candidate) = candidate {
        let basis = RootPathReadBasis {
            execution,
            runtime: candidate,
            origin: ProjectionReadOriginRef::Applied(
                candidate.candidate_identity().qualification(),
            ),
            graph,
            projection: candidate.project_candidate(),
        };
        let (related, _) = terminal(&basis, path, root, root_name)?;
        if related != entity {
            return Err(mismatch(root_name));
        }
    }
    Ok(ResolvedReadingScope::from_observation(
        path, root, snapshot, entity, kind,
    ))
}

impl<S: ApplicationSchema> WorthQueryApplicationProjectionAuthority<S> {
    pub fn require_same_reading_scope(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        retained: &crate::basis::WorthQueryProductBranchLease,
        related: &ResolvedReadingScope,
        root_name: &str,
    ) -> Result<(), Denial> {
        let graph = &self.graph;
        let basis = retained.relational_basis();
        let snapshot = graph
            .with_runtime(execution, |runtime| {
                runtime
                    .snapshots()
                    .snapshot_for_observation(&basis.observation())
            })
            .map_err(|_| mismatch(root_name))?;
        let (path, root, admitted_snapshot) = related.observation();
        let result = if &snapshot == admitted_snapshot {
            Ok(())
        } else {
            graph
                .with_runtime(execution, |runtime| {
                    resolve_reading_scope(ReadingScopeRequest {
                        execution,
                        runtime,
                        snapshot: &snapshot,
                        graph: &self.layout,
                        path,
                        root,
                        root_name,
                        candidate: None,
                    })
                })
                .and_then(|resolved| {
                    (resolved.entity() == related.entity())
                        .then_some(())
                        .ok_or_else(|| mismatch(root_name))
                })
        };
        graph.release_query_snapshot(&snapshot);
        result
    }
}

fn terminal<Phase>(
    basis: &RootPathReadBasis<'_, '_, '_, Phase>,
    path: &WorthQueryInstalledRootPath,
    root: EntityId,
    root_name: &str,
) -> Result<(EntityId, KindId), Denial> {
    let requested = || mismatch(root_name);
    let first = path.steps().first().ok_or_else(requested)?;
    let start = match first.direction() {
        RelationDirection::Forward => first.from(),
        RelationDirection::Reverse => first.to(),
    };
    if start != root_name {
        return Err(requested());
    }
    let last = path.steps().last().ok_or_else(requested)?;
    let endpoint = match last.direction() {
        RelationDirection::Forward => last.to(),
        RelationDirection::Reverse => last.from(),
    };
    let kind = basis.graph.entity_kind(endpoint).ok_or_else(requested)?;
    let selection = root_path_selection::select(
        basis,
        RootPathSelectionRequest {
            paths: std::slice::from_ref(path),
            start: root,
            orientation: RootPathOrientation::ForwardCensus,
            capture_set: false,
            subject: root_name,
            allocation: None,
        },
        &mut RootPathReadPorts {
            checkpoint: &|subject| {
                basis.execution.consult().map_err(|cause| {
                    worth_query_execution_runtime::facade::relational_read_denial(
                        cause.into(),
                        subject,
                    )
                })
            },
            read_guard_with_sources: &mut |_, _, _| Err(RootPathReadDenial::traversal(root_name)),
            observation: &mut |_| Ok(()),
        },
    )
    .map_err(|denial| match denial {
        RootPathReadDenial::Adapter(cause) => cause,
        RootPathReadDenial::Native { subject, cause } => {
            worth_query_execution_runtime::facade::relational_read_denial(cause, &subject)
        }
        _ => requested(),
    })?;
    let mut roots = selection.roots.into_keys();
    match (roots.next(), roots.next()) {
        (Some(id), None) => Ok((id, kind)),
        _ => Err(requested()),
    }
}

fn mismatch(subject: &str) -> Denial {
    Denial::new(Kind::Refused(Refusal::ScopeMismatch), subject)
}
