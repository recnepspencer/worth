//! One inspection of a pinned basis as one branch operation: the principal's
//! disclosure admitted, then the basis read and each record's reach asked.
//!
//! The operation runs under the Home's default policy and counts no work of
//! its caller. Reach is asked of records the caller may not be shown, so what
//! asking costs must neither fail nor be observed by the caller; the caller is
//! charged only for what it is shown.

use worth_query_execution::facade::application_contribution::WorthQueryAdvancementDenial;
use worth_query_execution::facade::application_home_integration::{
    admit_inspection, inspect_edges, inspect_records, WorthQueryDisclosureGrant,
    WorthQueryInspectedEdge, WorthQueryInspectedKind, WorthQueryInspectedRecord,
    WorthQueryInspectedTarget, WorthQueryInspection,
};
use worth_query_execution::facade::branch_merge::WorthQueryBranchMergeDenial;
use worth_query_execution::facade::primary_graph::{
    WorthQueryProductBranchAdmissionDenial, WorthQuerySelectedProductOperation,
};
use worth_query_publication::facade::application_entry::WorthQueryApplicationReadObservationDenial;

use super::super::decision::{operate, BranchOperation};
use super::super::{BranchAbility, BranchDenial};
use super::render::key_text;
use super::InspectDenial;
use crate::program::InstallableProgram;
use crate::session::WorthQuerySessionSnapshot;

mod blobs;
pub(crate) use blobs::disclosed_blob_field;

/// What one inspection may read and show, inside its operation.
pub(super) struct Inspector<'o, 'a, 'h, 's, P: InstallableProgram> {
    operation: &'o BranchOperation<'a, 'h, P>,
    selected: &'o WorthQuerySelectedProductOperation<'s, P::Schema>,
    inspection: WorthQueryInspection,
    schema: [u8; 32],
    /// The Home incarnation's secret, which seals keyless handles.
    home: [u8; 32],
}

/// Run `body` over `snapshot`'s basis as an inspection of its principal.
pub(super) fn inspecting<P: InstallableProgram, T>(
    snapshot: &WorthQuerySessionSnapshot<'_, '_, P::Schema, P>,
    body: impl FnOnce(&Inspector<'_, '_, '_, '_, P>) -> Result<T, InspectDenial>,
) -> Result<T, InspectDenial> {
    let schema = schema_digest(snapshot);
    let home = *snapshot.session.home.holds().inspect_secret();
    let session = snapshot.session.inspecting();
    let outcome = operate(&session, |operation| {
        let inspection = match admit(operation) {
            Ok(inspection) => inspection,
            Err(denial) => return Ok(Err(denial)),
        };
        let selected = match snapshot
            .observation
            .select_on(operation.phase, operation.graph)
        {
            Ok(selected) => selected,
            Err(cause) => return Ok(Err(selection(&cause))),
        };
        Ok(body(&Inspector {
            operation,
            selected: &selected,
            inspection,
            schema,
            home,
        }))
    });
    outcome.map_err(denial)?
}

/// The installed schema's identity, which a cursor is bound to.
pub(super) fn schema_digest<P: InstallableProgram>(
    snapshot: &WorthQuerySessionSnapshot<'_, '_, P::Schema, P>,
) -> [u8; 32] {
    let graph = snapshot.session.home.graph_runtime();
    *graph
        .installed_schema()
        .binding_identity()
        .schema_identity()
        .bytes()
}

/// What the principal's grant shows. Nothing of the basis is read.
fn admit<P: InstallableProgram>(
    operation: &BranchOperation<'_, '_, P>,
) -> Result<WorthQueryInspection, InspectDenial> {
    let grant = WorthQueryDisclosureGrant {
        whole: operation
            .granted(BranchAbility::ReadBranches)
            .map_err(denial)?,
        scopes: operation.granted_scopes().map_err(denial)?,
    };
    let reaches = operation.reach_keys();
    admit_inspection(operation.graph, &grant, &reaches)
        .map_err(|cause| denial(BranchDenial::Merge(cause)))
}

impl<P: InstallableProgram> Inspector<'_, '_, '_, '_, P> {
    /// Every shown live record of `entity`, by its key as shown, in key order.
    /// Reach is not yet asked of them.
    pub(super) fn records(
        &self,
        entity: &str,
    ) -> Result<Vec<(String, WorthQueryInspectedRecord)>, InspectDenial> {
        let (selected, execution) = (self.selected, self.operation.execution);
        let found = inspect_records(selected, execution, &self.inspection, entity)
            .map_err(|cause| denial(BranchDenial::Merge(cause)))?;
        let records = match found {
            WorthQueryInspectedKind::Unknown => return Err(InspectDenial::UnknownEntity),
            WorthQueryInspectedKind::Withheld => return Err(InspectDenial::DisclosureDenied),
            WorthQueryInspectedKind::Records(records) => records,
        };
        let mut keyed: Vec<_> = records
            .into_iter()
            .map(|record| (self.key(record.target()), record))
            .collect();
        keyed.sort_by(|(left, _), (right, _)| left.as_bytes().cmp(right.as_bytes()));
        Ok(keyed)
    }

    /// Every live relation joining `record` to a record the inspection names.
    pub(super) fn edges(
        &self,
        record: &WorthQueryInspectedRecord,
    ) -> Result<Vec<WorthQueryInspectedEdge>, InspectDenial> {
        let (selected, execution) = (self.selected, self.operation.execution);
        inspect_edges(selected, execution, &self.inspection, record)
            .map_err(|cause| denial(BranchDenial::Merge(cause)))
    }

    /// Whether `target` is shown: to a whole-product reader always, otherwise
    /// only where the principal reaches it under every key it is asked by.
    pub(super) fn shows(&self, target: &WorthQueryInspectedTarget) -> bool {
        self.inspection.is_whole() || self.operation.reaches_record(target.reaches())
    }

    /// `target`'s key as shown, where it is shown.
    pub(super) fn name(&self, target: &WorthQueryInspectedTarget) -> Option<String> {
        self.shows(target).then(|| self.key(target))
    }

    pub(super) fn key(&self, target: &WorthQueryInspectedTarget) -> String {
        key_text(&self.home, &self.schema, target.entity(), target.key())
    }
}

/// Why an inspection's operation refused, as its caller may be told.
fn denial(cause: BranchDenial) -> InspectDenial {
    match cause {
        BranchDenial::AbilityNotDeclared(_)
        | BranchDenial::AbilityDenied(_)
        | BranchDenial::AuthenticationExpired
        | BranchDenial::ForkConfined
        | BranchDenial::DisclosureInsufficient => InspectDenial::DisclosureDenied,
        BranchDenial::Advancement(WorthQueryAdvancementDenial::Resource(_))
        | BranchDenial::Merge(WorthQueryBranchMergeDenial::WalkBudgetExhausted) => {
            InspectDenial::BudgetExceeded
        }
        _ => InspectDenial::Unavailable,
    }
}

fn selection(cause: &WorthQueryProductBranchAdmissionDenial) -> InspectDenial {
    match cause {
        WorthQueryProductBranchAdmissionDenial::Stopped(_) => InspectDenial::HomeClosed,
        _ => InspectDenial::Unavailable,
    }
}

/// Why a basis could not be pinned for an inspection.
pub(super) fn observation(cause: &WorthQueryApplicationReadObservationDenial) -> InspectDenial {
    match cause {
        WorthQueryApplicationReadObservationDenial::ExecutionRequest(
            WorthQueryAdvancementDenial::Resource(_),
        ) => InspectDenial::BudgetExceeded,
        WorthQueryApplicationReadObservationDenial::ExecutionRequest(_) => {
            InspectDenial::Unavailable
        }
        WorthQueryApplicationReadObservationDenial::ProductSelection(cause) => selection(cause),
    }
}
