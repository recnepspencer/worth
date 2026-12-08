use std::collections::BTreeMap;

use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    rotate_secret, AspectFieldLocator, AspectValue, ContractValidatedAspectValueView, HomeIdentity,
    KeyManagementProvider, KeyVersion, KmsError, KmsScopeName, SecretCustodyDenial,
    SecretEnvelopeV1, SecretFieldBinding,
};
use worth_query_admission::facade::authenticated_principal::WorthQueryRequestScope;
use worth_query_execution_attempt::facade::ports::PrimaryGraphProviderInternalPort as _;
use worth_query_execution_lineage::facade::ports::PrimaryGraphIntegrationHandleInternalPort as _;
use worth_query_execution_runtime::facade::ports::ProductBranchLeaseInternalPort as _;
use worth_query_installation::facade::ApplicationSchema;
use worth_relational::facade::{
    identity::{EntityId, KindId},
    mvcc::RelationalTransactionIntent,
    transactions::{
        AspectFieldPatch, EntityMutationIntent, MutationIntent, UpdateEntityFieldsIntent,
        WorkerIntentBatch,
    },
};
use worth_runtime_bridge::facade::BridgeLivePublicationWakes;

use crate::domain_computation::primary_graph::product_operation::branch_merge::settlement::{
    self, PreparedMerge,
};
use crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime;
use crate::facade::{
    application_installation::{SecretRotationDenial as Denial, SecretRotationReport},
    product::WorthQueryProductBranch,
};

/// Rewrap exactly the schema-declared fields for this scope at one branch head.
/// Rotation work scales with the affected kinds' visible records and changed bytes.
pub(super) fn rotate<S: ApplicationSchema>(
    application: &WorthQueryPrimaryGraphApplicationRuntime<S>,
    execution: ExecutionRequest<'_, '_>,
    branch: WorthQueryProductBranch,
    request: &WorthQueryRequestScope,
    scope: &KmsScopeName,
    version: KeyVersion,
) -> Result<(SecretRotationReport, BridgeLivePublicationWakes), Denial> {
    let (home, provider) = application.inner.secret_custody().ok_or(Denial::Custody(
        SecretCustodyDenial::KmsUnavailable(KmsError::Unavailable),
    ))?;
    let key = RotationKey {
        home,
        provider: &**provider,
        scope,
        version,
    };
    key.require_active_version()?;
    let selected = application
        .on_branch(branch)
        .select_with_request(&execution)
        .map_err(|_| Denial::ReadUnavailable)?;
    let product = selected.product();
    let provider = &application.inner.primary_provider;
    let lane = provider.application_branch_commit_lane(product.observation());
    let _coordination = lane.enter();
    let graph = provider.graph_ref();
    let fields = fields_in_scope(application, &key)?;
    let (count, proposal) = graph.with_runtime(&execution, |runtime| {
        let snapshot = selected
            .inner()
            .request_basis()
            .application_basis()
            .snapshot_handle();
        let projection = runtime
            .read_truth()
            .project_snapshot_in_request(snapshot, &execution)
            .map_err(|_| Denial::ReadUnavailable)?
            .ok_or(Denial::ReadUnavailable)?;
        let (count, batch) = prepare_batch(&execution, &projection, &key, fields)?;
        if count == 0 {
            return Ok((0, None));
        }
        let mut transaction = runtime
            .begin_branch_transaction(
                product.relational_basis(),
                RelationalTransactionIntent::ordinary(),
            )
            .map_err(|_| Denial::CommitRejected)?;
        transaction
            .push_batch(batch, execution.allocation_policy())
            .map_err(|_| Denial::CommitRejected)?;
        let proposal = runtime
            .validate_branch_transaction(&execution, transaction)
            .map_err(|_| Denial::CommitRejected)?;
        Ok((count, Some(proposal)))
    })?;
    let Some(proposal) = proposal else {
        return Ok((
            SecretRotationReport {
                rotated_fields: 0,
                revision: None,
            },
            Default::default(),
        ));
    };
    key.require_active_version()?;
    let published = settlement::publish(
        application,
        &product.publication_binding(),
        PreparedMerge::new(proposal),
        request,
        execution,
    )
    .map_err(Denial::Publication)?;
    Ok((
        SecretRotationReport {
            rotated_fields: count,
            revision: Some(published.revision),
        },
        published.wakes,
    ))
}

fn fields_in_scope<'a, S: ApplicationSchema>(
    application: &'a WorthQueryPrimaryGraphApplicationRuntime<S>,
    key: &RotationKey<'_>,
) -> Result<BTreeMap<KindId, Vec<&'a AspectFieldLocator>>, Denial> {
    let declarations = application
        .inner
        .installed_schema()
        .value_bindings()
        .fragments();
    let layout = application.inner.primary_provider.graph_ref().layout_ref();
    let mut fields = BTreeMap::<KindId, Vec<&AspectFieldLocator>>::new();
    for declaration in declarations.secret_fields() {
        if declaration
            .secret()
            .is_none_or(|field| field.kms_scope != key.scope.as_str())
        {
            continue;
        }
        let field = declaration.recipe().locus();
        let kind = layout
            .entity_kind(field.entity())
            .ok_or(Denial::ReadUnavailable)?;
        let column = layout
            .field(field.entity(), field.aspect(), field.field())
            .ok_or(Denial::ReadUnavailable)?;
        fields.entry(kind).or_default().push(&column.locator);
    }
    Ok(fields)
}

fn prepare_batch(
    execution: &ExecutionRequest<'_, '_>,
    projection: &worth_relational::facade::runtime::VisibilityProjectionView,
    key: &RotationKey<'_>,
    fields: BTreeMap<KindId, Vec<&AspectFieldLocator>>,
) -> Result<(usize, WorkerIntentBatch), Denial> {
    let mut batch = WorkerIntentBatch::new("worth.secret.rotate");
    let mut count = 0;
    let mut remaining = execution
        .work_ceiling()
        .and_then(|units| usize::try_from(units).ok())
        .ok_or(Denial::WorkLimit)?;
    for (kind, columns) in fields {
        let scanned = projection
            .bounded_entities_of_kind(execution, kind, remaining)
            .map_err(|_| Denial::ReadUnavailable)?
            .map_err(|_| Denial::WorkLimit)?;
        remaining -= scanned.work_units();
        for record in scanned.into_records() {
            let state = record
                .authoritative_aspect_state
                .ok_or(Denial::ReadUnavailable)?;
            let mut edits = BTreeMap::new();
            for column in &columns {
                let Some(aspect) = state.get(column.aspect().aspect_key()) else {
                    continue;
                };
                let ContractValidatedAspectValueView::Struct(values) = aspect.view() else {
                    return Err(Denial::ReadUnavailable);
                };
                let [field] = column.field_path().fields() else {
                    return Err(Denial::ReadUnavailable);
                };
                let Some(value) = values.get(field) else {
                    continue;
                };
                let AspectValue::InlineBytes(bytes) = value else {
                    return Err(Denial::ReadUnavailable);
                };
                execution.consult().map_err(|cause| {
                    Denial::Execution(crate::domain_computation::primary_graph::application_contribution::advancement_denial(cause))
                })?;
                if let Some(rotated) = key.rotate(record.entity_id, column, bytes)? {
                    edits.insert((*column).clone(), AspectValue::InlineBytes(rotated));
                    count += 1;
                }
            }
            if !edits.is_empty() {
                batch = batch.push(MutationIntent::Entity(EntityMutationIntent::UpdateFields(
                    UpdateEntityFieldsIntent::new(record.entity_id, AspectFieldPatch::from(edits)),
                )));
            }
        }
    }
    Ok((count, batch))
}

struct RotationKey<'a> {
    home: HomeIdentity,
    provider: &'a dyn KeyManagementProvider,
    scope: &'a KmsScopeName,
    version: KeyVersion,
}

impl RotationKey<'_> {
    fn require_active_version(&self) -> Result<(), Denial> {
        let active = self
            .provider
            .active_key_version(self.scope)
            .map_err(|cause| Denial::Custody(SecretCustodyDenial::KmsUnavailable(cause)))?;
        if active != self.version {
            return Err(Denial::TargetVersionInactive);
        }
        Ok(())
    }

    fn rotate(
        &self,
        entity: EntityId,
        column: &AspectFieldLocator,
        bytes: &worth_foundational::facade::InlineBytes,
    ) -> Result<Option<worth_foundational::facade::InlineBytes>, Denial> {
        let envelope = SecretEnvelopeV1::decode(bytes)
            .map_err(|_| Denial::Custody(SecretCustodyDenial::SecretEnvelopeTampered))?;
        if envelope.summary().key_version > self.version {
            return Err(Denial::TargetVersionInactive);
        }
        let binding = SecretFieldBinding {
            home: self.home,
            entity: worth_foundational::facade::EntityId::new(
                worth_foundational::facade::PartitionId::new(entity.partition_value()),
                entity.local_slot_value(),
                entity.generation_value(),
            ),
            aspect: column.aspect().aspect_key().as_str(),
            field: column.field_path().fields()[0].as_str(),
            scope: self.scope,
        };
        rotate_secret(self.provider, binding, bytes, self.version).map_err(Denial::Custody)
    }
}
