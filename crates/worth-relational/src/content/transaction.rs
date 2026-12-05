//! Existing transaction and admitted-root authorities are the only live owners.
use super::{RelationalContentDenial as Denial, RelationalContentFrame};
use crate::branch::AdmittedRelationalBranchBasis;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::ContentRefId;
use worth_foundational_identities::facade::CanonicalDigestId;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisFieldsPort as _;
use worth_relational_contracts::internal_port::content::registry::RelationalContentFormatRegistryOwnerPort as _;
use worth_relational_contracts::internal_port::schema::data::RelationalSchemaRegistryFieldsPort as _;

impl crate::mvcc::BranchBoundRelationalTransaction {
    /// Carry the inputs of a change from its other retained basis. The new
    /// candidate still admits each field and frame under its installed schema.
    pub fn carry_referenced_content(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        source: &AdmittedRelationalBranchBasis,
        references: impl IntoIterator<Item = ContentRefId>,
    ) -> Result<(), Denial> {
        if source.identity().runtime_instance_id() != self.basis.identity().runtime_instance_id() {
            return Err(Denial::EncodingInconsistency);
        }
        let target = self.basis.owner_inner().root.retained_content();
        let source = source.owner_inner().root.retained_content();
        let mut seen = std::collections::BTreeSet::new();
        let mut retained = super::RelationalContentAttachments::default();
        for identity in references {
            super::control::run(execution, |control| control.checkpoint(1))?;
            if !seen.insert(identity) {
                continue;
            }
            match (
                target.find(execution, identity)?,
                source.find(execution, identity)?,
            ) {
                (Some(target), Some(source)) => {
                    if !target.same_content(execution, &source)? {
                        return Err(Denial::IntegrityMismatch);
                    }
                }
                (Some(_), None) => {}
                (None, Some(source)) => retained.attach(execution, &source)?,
                (None, None) => return Err(Denial::MissingContent),
            }
        }
        if retained.is_empty() {
            return Ok(());
        }
        self.attach_content(execution, &retained)
    }

    /// Carry the inputs of a change from frames a transport delivered. The
    /// candidate admits each under its installed schema, and every reference is
    /// held by the basis or carried here: none is left dangling.
    pub fn carry_transported_content(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        transported: &[super::RelationalContentRecord],
        references: impl IntoIterator<Item = ContentRefId>,
    ) -> Result<(), Denial> {
        use worth_relational_storage::internal_port::content::attachments::RelationalContentAttachmentsOwnerPort as _;
        let target = self.basis.owner_inner().root.retained_content();
        let mut seen = std::collections::BTreeSet::new();
        let mut carried = super::RelationalContentAttachments::default();
        for identity in references {
            super::control::run(execution, |control| control.checkpoint(1))?;
            if !seen.insert(identity) || target.find(execution, identity)?.is_some() {
                continue;
            }
            let record = transported
                .binary_search_by_key(&identity, super::RelationalContentRecord::identity)
                .map_err(|_| Denial::MissingContent)?;
            carried.append_record(execution, &transported[record])?;
        }
        if carried.is_empty() {
            return Ok(());
        }
        self.attach_content(execution, &carried)
    }

    /// Attach through this transaction's actual schema, atomically and before effects.
    pub fn attach_content(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        attachments: &super::RelationalContentAttachments,
    ) -> Result<(), Denial> {
        let admitted = super::frame_admission::ContentFrameAdmission::admit(
            execution,
            self.schema_authority.registry().owner_content_formats(),
            attachments,
        )?;
        let mut next = self.content.clone();
        admitted.visit(execution, &mut |frame| next.attach(execution, frame))?;
        self.content = next;
        self.last_merged_plan = None;
        Ok(())
    }
    /// Replace the transaction's attachments with a coupled candidate's live
    /// union (#119 D6): a superseded round's content never publishes.
    pub(crate) fn replace_content(&mut self, attachments: super::RelationalContentAttachments) {
        self.content = attachments;
        self.last_merged_plan = None;
    }
    pub fn admit_content(
        &mut self,
        execution: &ExecutionRequest<'_, '_>,
        format: CanonicalDigestId,
        input: &dyn std::any::Any,
    ) -> Result<ContentRefId, Denial> {
        super::control::run(execution, |control| {
            control.checkpoint(
                (*self.schema_authority.registry().owner_content_formats()).lookup_bound(),
            )?;
            let codec = (*self.schema_authority.registry().owner_content_formats()).get(format)?;
            let frame = RelationalContentFrame::encode(execution, codec, input)?;
            self.content.attach(execution, &frame)?;
            self.last_merged_plan = None;
            Ok(frame.identity())
        })
    }
}
