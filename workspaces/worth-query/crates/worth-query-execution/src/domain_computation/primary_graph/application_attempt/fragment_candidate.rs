//! A candidate program lends its native fragment fields to one write view.

use crate::domain_computation::primary_graph::application_runtime::WorthQueryPrimaryGraphApplicationRuntime;
use crate::domain_computation::primary_graph::fragment_view::{FragmentDenial, View, Writing};
use worth_query_declaration::facade::application_schema::fragment::Fragment;
use worth_query_execution_attempt::facade::ports::{
    AdmittedOperationExecutionPort as _, CompleteReadSetInternalPort as _,
    EffectProgramBuilderInternalPort as _,
};
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenialKind as Kind;
use worth_query_execution_lineage::facade::ports::FragmentWritingViewInternalPort as _;
use worth_query_execution_query::facade::domain_computation::primary_graph::application_attempt::effect_program::WorthQueryApplicationEffectProgramBuilder as Builder;
use worth_query_execution_contracts::facade::WorthQueryApplicationAttemptDenial as Denial;
use worth_query_installation::facade::ApplicationSchema;

impl<S: ApplicationSchema> WorthQueryPrimaryGraphApplicationRuntime<S> {
    /// Lend `candidate`'s writes of fragment `F` to one native view. The
    /// candidate must have been admitted by this application runtime.
    pub fn fragment_candidate<'a, F: Fragment, O, I, Scope>(
        &'a self,
        candidate: &'a mut Builder<S, O, I, Scope>,
        marker: F,
    ) -> Result<View<'a, F, Writing<'a>>, FragmentDenial> {
        let fields = &self.inner;
        let admission = candidate.read_set().admission();
        if !admission.belongs_to(
            fields.execution().authority_identity(),
            &fields.installed_schema.binding_identity(),
        ) {
            return Err(Denial::new(Kind::ForeignApplication, admission.operation()).into());
        }
        let definition = fields
            .installed_schema
            .value_bindings()
            .fragment(marker)
            .ok_or(FragmentDenial::NotInstalled { fragment: F::NAME })?;
        Ok(View::from_writing(definition, candidate, None))
    }
}
