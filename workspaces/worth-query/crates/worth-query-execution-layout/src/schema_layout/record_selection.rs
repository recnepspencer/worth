//! Typed selectors reuse the same immutable catalog installed with the layout.
use super::WorthQueryPrimaryGraphLayout;
use worth_query_declaration::facade::application_schema::fragment::{
    RecordFieldDefinition, RecordSelection,
};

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
    pub fn into_subject(self) -> String {
        self.subject
    }
}

impl WorthQueryPrimaryGraphLayout {
    pub fn declared_aspect_path(&self, native_aspect: &str) -> Option<&str> {
        self.value_bindings
            .fragments()
            .declared_aspect_path(native_aspect)
    }

    pub fn aspect_selection(
        &self,
        name: &str,
        select: fn(
            &worth_query_declaration::facade::application_schema::fragment::FragmentCatalog,
        ) -> Option<
            &worth_query_declaration::facade::application_schema::fragment::AspectDefinition,
        >,
    ) -> Result<
        &worth_query_declaration::facade::application_schema::fragment::AspectDefinition,
        WorthQueryUndeclaredRecordSelection,
    > {
        select(self.value_bindings.fragments()).ok_or_else(|| WorthQueryUndeclaredRecordSelection {
            subject: name.to_owned(),
            cause: None,
        })
    }

    pub fn fragment_selection(
        &self,
        name: &str,
        select: fn(
            &worth_query_declaration::facade::application_schema::fragment::FragmentCatalog,
        ) -> Option<
            &worth_query_declaration::facade::application_schema::fragment::FragmentDefinition,
        >,
    ) -> Result<
        &worth_query_declaration::facade::application_schema::fragment::FragmentDefinition,
        WorthQueryUndeclaredRecordSelection,
    > {
        select(self.value_bindings.fragments()).ok_or_else(|| WorthQueryUndeclaredRecordSelection {
            subject: name.to_owned(),
            cause: None,
        })
    }

    pub fn record_selection<Field: RecordSelection>(
        &self,
        field: Field,
    ) -> Result<&RecordFieldDefinition, WorthQueryUndeclaredRecordSelection> {
        self.record_column(field.identity())
    }
    pub fn record_column(
        &self,
        field: worth_query_declaration::facade::application_schema::fragment::ColumnIdentity,
    ) -> Result<&RecordFieldDefinition, WorthQueryUndeclaredRecordSelection> {
        field
            .installed(self.value_bindings.fragments())
            .map_err(|cause| WorthQueryUndeclaredRecordSelection {
                subject: field.field().to_owned(),
                cause: Some(Box::new(cause)),
            })
    }
}

impl WorthQueryPrimaryGraphLayout {
    pub fn aspect_exclusion_groups<'a>(
        &'a self,
        entity: &str,
        aspect: &'a worth_foundational::facade::AspectKey,
    ) -> impl Iterator<
        Item = (
            &'a std::collections::BTreeSet<worth_foundational::facade::AspectKey>,
            bool,
        ),
    > + 'a {
        self.value_bindings
            .exclusion_groups(entity)
            .filter(move |group| group.aspects.contains(aspect))
            .map(|group| (&group.aspects, group.required))
    }

    pub fn record_presence_locator(
        &self,
        field: &worth_query_declaration::facade::application_schema::ApplicationFieldBindingLocus,
    ) -> Option<&worth_foundational::facade::AspectFieldLocator> {
        self.field(field.entity(), field.aspect(), field.field())?
            .record_presence
            .as_ref()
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
