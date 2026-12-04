#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryOutputReadinessContractDenial {
    detail: String,
    locus:
        Option<worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus>,
}

impl WorthQueryOutputReadinessContractDenial {
    pub fn from_field(
        locus: worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus,
        detail: String,
    ) -> Self {
        Self {
            detail,
            locus: Some(locus),
        }
    }

    pub fn from_detail(detail: impl Into<String>) -> Self {
        Self {
            locus: None,
            detail: detail.into(),
        }
    }

    pub fn field_locus(
        &self,
    ) -> Option<&worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus>
    {
        self.locus.as_ref()
    }
    pub fn detail(&self) -> &str {
        &self.detail
    }
}

worth_query_admission::query_denial_report!(
    WorthQueryOutputReadinessContractDenial, "query.output.readiness_contract", "The output readiness contract was refused.",
    match { Self { .. } => (InvalidInput) }
);

impl From<crate::native_field_contract_denial::NativeFieldContractDenial>
    for WorthQueryOutputReadinessContractDenial
{
    fn from(denial: crate::native_field_contract_denial::NativeFieldContractDenial) -> Self {
        Self::from_field(denial.locus, denial.detail)
    }
}
