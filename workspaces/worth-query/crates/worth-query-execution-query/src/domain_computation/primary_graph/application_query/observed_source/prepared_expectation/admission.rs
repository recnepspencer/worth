//! Authority precedes source affinity, retention and admission mutation.
use super::*;
use crate::domain_computation::authorization::{BrandTag, WorthQueryAdmittedOperation};
use worth_query_execution_lineage::facade::ports::SourceExpectationDenialInternalPort as _;
use worth_query_installation::facade::ApplicationSchemaBindingIdentity;

mod binding;
mod pending;
mod preparation;

pub struct CheckedSourceAdmission<'a, Schema, Operation, Input, Scope> {
    runtime: &'a crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    admission: &'a WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
}

pub struct CheckedMutableSourceAdmission<'a, Schema, Operation, Input, Scope> {
    runtime: &'a crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<
        Schema,
    >,
    admission: &'a mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
}

impl<Schema: worth_query_installation::facade::ApplicationSchema>
    crate::domain_computation::primary_graph::WorthQueryPrimaryGraphApplicationRuntime<Schema>
{
    #[inline]
    pub fn validate_source_admission<'a, Operation, Input, Scope>(
        &'a self,
        admission: &'a WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        subject: &str,
    ) -> Result<
        CheckedSourceAdmission<'a, Schema, Operation, Input, Scope>,
        WorthQuerySourceExpectationDenial,
    > {
        let (core, tag) = admission.reentry_parts();
        validate_source_installation(
            self.authority_identity(),
            &self.installed_operations,
            core,
            tag,
            &self.installed_schema.binding_identity(),
            subject,
        )?;
        Ok(CheckedSourceAdmission {
            runtime: self,
            admission,
        })
    }

    #[inline]
    pub fn readmit_mutable_source_admission<'a, Operation, Input, Scope>(
        &'a self,
        admission: &'a mut WorthQueryAdmittedApplicationOperation<Schema, Operation, Input, Scope>,
        subject: &str,
    ) -> Result<
        CheckedMutableSourceAdmission<'a, Schema, Operation, Input, Scope>,
        WorthQuerySourceExpectationDenial,
    > {
        let (core, tag) = admission.reentry_parts();
        validate_source_installation(
            self.authority_identity(),
            &self.installed_operations,
            core,
            tag,
            &self.installed_schema.binding_identity(),
            subject,
        )?;
        Ok(CheckedMutableSourceAdmission {
            runtime: self,
            admission,
        })
    }
}

fn validate_source_installation(
    authority: crate::domain_computation::execution_runtime::WorthQueryRuntimeAuthorityIdentity,
    operations: &worth_query_installation::facade::InstalledOperationCatalog,
    core: &WorthQueryAdmittedOperation,
    tag: &BrandTag,
    binding: &ApplicationSchemaBindingIdentity,
    subject: &str,
) -> Result<(), WorthQuerySourceExpectationDenial> {
    core.validate_projection_entry_with_tag(tag, authority, binding, operations)
        .map_err(|denial| {
            WorthQuerySourceExpectationDenial::admission_authorization(subject, denial)
        })
}
