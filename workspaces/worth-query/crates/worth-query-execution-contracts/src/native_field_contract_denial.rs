use worth_query_declaration::facade::application_schema as schema;

#[derive(Debug)]
pub struct NativeFieldContractDenial {
    pub locus: schema::ApplicationFieldBindingLocus,
    pub detail: String,
}

impl NativeFieldContractDenial {
    pub fn detail(&self) -> &str {
        &self.detail
    }
    pub fn field_locus(&self) -> Option<&schema::ApplicationFieldBindingLocus> {
        Some(&self.locus)
    }
}
