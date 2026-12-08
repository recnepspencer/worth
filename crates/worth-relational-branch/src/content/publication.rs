//! Content admission belongs to the same candidate as its referencing fields.
use worth_relational_contracts::internal_port::transactions::data::outcomes::commit_conflict::CommitConflictOwnerPort as _;
use worth_relational_contracts::internal_port::transactions::data::outcomes::transaction_commit_error::TransactionCommitErrorOwnerPort as _;
use super::{ContentDirectory, RelationalContentAttachments, RelationalContentDenial as Denial};
use crate::branch::root::{RelationalBranchRoot, RelationalBranchRootCaptureDenial};
use serde::{Deserialize, Serialize};
use worth_execution::ExecutionRequest;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ContentPublication {
    records: RelationalContentAttachments,
    #[serde(skip)]
    admitted: Option<ContentDirectory>,
    #[serde(skip)]
    source: Option<ContentDirectory>,
    #[serde(skip)]
    schema: Option<crate::branch::root::schema::RelationalBranchRootSchemaAuthority>,
}

impl PartialEq for ContentPublication {
    fn eq(&self, other: &Self) -> bool {
        self.records == other.records
    }
}
impl Eq for ContentPublication {}

impl ContentPublication {
    pub fn bind_schema(
        &mut self,
        schema: &crate::branch::root::schema::RelationalBranchRootSchemaAuthority,
    ) -> Result<(), Denial> {
        if self.schema.is_some() {
            return Err(Denial::EncodingInconsistency);
        }
        self.schema = Some(schema.clone());
        Ok(())
    }
    pub(super) fn historical_parts(
        &self,
    ) -> Result<
        (
            &ContentDirectory,
            &crate::branch::root::schema::RelationalBranchRootSchemaAuthority,
        ),
        Denial,
    > {
        Ok((
            self.admitted.as_ref().ok_or(Denial::HistoryNotResident)?,
            self.schema.as_ref().ok_or(Denial::FormatBindingMissing)?,
        ))
    }
    pub(super) fn from_readmitted_records(records: RelationalContentAttachments) -> Self {
        Self {
            records,
            admitted: None,
            source: None,
            schema: None,
        }
    }

    pub fn readmit_unchanged_root(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        root: &RelationalBranchRoot,
    ) -> Result<Self, Denial> {
        super::control::run(execution, |control| control.checkpoint(1))?;
        if !self.records.is_empty() {
            return Err(Denial::NonCanonicalContent);
        }
        Ok(Self {
            records: self.records.clone(),
            admitted: Some(root.retained_content().clone()),
            source: None,
            schema: Some(root.retained_schema_authority().as_ref().clone()),
        })
    }
    pub fn records(&self) -> &RelationalContentAttachments {
        &self.records
    }
    pub fn directory(&self) -> Result<ContentDirectory, RelationalBranchRootCaptureDenial> {
        match &self.admitted {
            Some(directory) => Ok(directory.clone()),
            None if self.records.is_empty() => Ok(ContentDirectory::default()),
            None => Err(RelationalBranchRootCaptureDenial::UnadmittedContent),
        }
    }
}

pub fn prepare_publication(
    execution: &ExecutionRequest<'_, '_>,
    root: &RelationalBranchRoot,
    schema: &crate::schema::data::RelationalSchemaRegistry,
    records: &RelationalContentAttachments,
    state: &dyn crate::storage::overlay::CurrentPartitionAccess,
    changed: &[crate::transactions::data::primitives::RecordRef],
    version: crate::identity::data::VersionId,
    source: Option<&ContentDirectory>,
) -> Result<ContentPublication, Denial> {
    worth_relational_contracts::internal_port::execution::request_stage::single_stage(
        execution,
        |_| {
            let directory = super::schema_transition::prepare_directory(
                execution, root, schema, records, state, changed, version, source,
            )?;
            Ok(ContentPublication {
                records: records.clone(),
                admitted: Some(directory),
                source: source.cloned(),
                schema: None,
            })
        },
        Denial::Execution,
    )
}

impl ContentPublication {
    pub fn prepare_final_fields(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        root: &RelationalBranchRoot,
        schema: &crate::schema::data::RelationalSchemaRegistry,
        state: &dyn crate::storage::overlay::CurrentPartitionAccess,
        changed: &[crate::transactions::data::primitives::RecordRef],
        version: crate::identity::data::VersionId,
    ) -> Result<Self, Denial> {
        let prior = root.retained_content();
        let directory = super::schema_transition::prepare_directory(
            execution,
            root,
            schema,
            &self.records,
            state,
            changed,
            version,
            self.source.as_ref(),
        )?;
        if let Some(identity) = directory.unreferenced_attachment(execution, &self.records)? {
            return Err(Denial::UnreferencedAttachment { identity });
        }
        let records = directory.publication_records(execution, prior, changed)?;
        Ok(Self {
            records,
            admitted: Some(directory),
            source: None,
            schema: self.schema.clone(),
        })
    }
}

pub fn commit_denial(
    denial: Denial,
) -> crate::transactions::data::outcomes::transaction_commit_error::TransactionCommitError {
    use crate::transactions::data::outcomes::{
        commit_conflict::CommitConflict,
        conflict_class::ConflictClass,
        transaction_commit_error::{
            CommitExecutionDenial, CommitExecutionDenialKind, TransactionCommitError,
        },
    };
    match denial {
        Denial::Execution(cause) => TransactionCommitError::execution(CommitExecutionDenial {
            kind: CommitExecutionDenialKind::Cause(cause),
            partition_identity: None,
        }),
        denial => {
            TransactionCommitError::conflict(CommitConflict::new(ConflictClass::ContentAdmission {
                denial,
            }))
        }
    }
}
