#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorthQueryUndeclaredRecordSelection {
    subject: String,
    cause: Option<
        Box<
            worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial,
        >,
    >,
}

impl WorthQueryUndeclaredRecordSelection {
    pub fn new(
        subject: String,
        cause: Option<
            worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial,
        >,
    ) -> Self {
        Self {
            subject,
            cause: cause.map(Box::new),
        }
    }

    pub fn into_subject(self) -> String {
        self.subject
    }
}

impl std::fmt::Display for WorthQueryUndeclaredRecordSelection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(worth_execution::report::Reportable::diagnostic_summary(
            self,
        ))
    }
}

impl std::error::Error for WorthQueryUndeclaredRecordSelection {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &dyn std::error::Error)
    }
}

impl worth_execution::report::Reportable for WorthQueryUndeclaredRecordSelection {
    fn denial_class(&self) -> worth_execution::report::DenialClass {
        worth_execution::report::DenialClass::NotFound
    }

    fn disposition(&self) -> worth_execution::report::Disposition {
        worth_execution::report::Disposition::CorrectInput
    }

    fn report_code(&self) -> worth_execution::report::ReportCode {
        worth_execution::report::ReportCode::new("query.layout.undeclared_record_selection")
            .expect("valid record selection report code")
    }

    fn diagnostic_summary(&self) -> &'static str {
        "The record selection is absent from the installed schema."
    }
}
