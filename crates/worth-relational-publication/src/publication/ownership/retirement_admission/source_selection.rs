//! Locate authored retirement candidates using the current publication roster.
use super::*;
use contracts::identity::data::record_ids::EntityId;
use std::collections::BTreeSet;
use worth_relational_branch::internal_port::branch::basis::AdmittedRelationalBranchBasisOwnerPort as _;

impl AuthoredPublicationReads<'_> {
    /// Start from a source that owns a retiring publication. Other submitted
    /// Retire targets outside current producer membership can join it.
    /// Native authenticates each candidate's birth, the roster and the deletes.
    pub fn select_authored_retirement_anchors(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        installed: &RelationalInstalledApplicationPublicationAuthority,
        basis: &AdmittedRelationalBranchBasis,
        roles: &[RequiredOutputRoleTarget],
    ) -> Result<Option<(EntityId, Vec<EntityId>)>, TransactionCommitError> {
        if installed.runtime_instance_id != self.runtime_instance_id() {
            return Err(origin_denial(
                "foreign installed author for source retirement",
            ));
        }
        if basis.descriptor().runtime_instance_id() != self.runtime_instance_id()
            || !basis.is_current()
        {
            return Err(origin_denial(
                "foreign or stale branch basis for source retirement",
            ));
        }
        // A source by itself is not a submitted cascade. The ordinary fence
        // still diagnoses attempted deletion of that source or a lone output.
        if roles.len() < 2 || installed.source_scope_ownership.is_empty() {
            return Ok(None);
        }
        let Some(current) = self.current_retirement_custody(execution, installed, basis, roles)?
        else {
            return Ok(None);
        };
        let (anchors, _) = execution
            .run_native_with_checkpoint(|context| {
                let mut retired = BTreeSet::new();
                for role in roles {
                    checkpoint(context, u64::from(usize::BITS))?;
                    if let (RequiredOutputRolePosture::Retire, EntityReference::Existing(id)) =
                        (role.posture, &role.target)
                    {
                        retired.insert(*id);
                    }
                }
                let mut roots = BTreeSet::new();
                let mut members = BTreeSet::new();
                for origin in current.origins() {
                    let mut retires_member = false;
                    for member in &origin.members {
                        checkpoint(context, u64::from(usize::BITS))?;
                        if member.posture != RequiredOutputRolePosture::Retire
                            && retired.contains(&member.id)
                        {
                            members.insert(member.id);
                            retires_member = true;
                        }
                    }
                    checkpoint(context, u64::from(usize::BITS))?;
                    let source = origin.meaning.source_scope;
                    if origin.source_scope_owned && retires_member && retired.contains(&source) {
                        roots.insert(source);
                    }
                }
                type Denial = contracts::execution::denial_cause::RelationalExecutionDenialCause;
                checkpoint(context, roots.len() as u64 + members.len() as u64)?;
                let Some(anchor) = roots.difference(&members).next().copied() else {
                    return Ok::<_, Denial>(None);
                };
                // Custody selects claims for every submitted record, including
                // members whose own source is staying live.
                let mut co_anchors = Vec::new();
                for id in retired {
                    checkpoint(context, u64::from(usize::BITS))?;
                    if id != anchor && !members.contains(&id) {
                        co_anchors.push(id);
                    }
                }
                Ok(Some((anchor, co_anchors)))
            })
            .map_err(custody::execution_stop)?;
        anchors.map_err(crate::publication::ownership::request)
    }
}
