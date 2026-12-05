//! Typed selectors reuse the same immutable catalog installed with the layout.
use super::WorthQueryPrimaryGraphLayout;
use worth_query_declaration::facade::application_schema::fragment::{
    RecordFieldDefinition, RecordSelection,
};
use worth_query_execution_foundation::facade::WorthQueryUndeclaredRecordSelection;

impl WorthQueryPrimaryGraphLayout {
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
        select(self.value_bindings.fragments())
            .ok_or_else(|| WorthQueryUndeclaredRecordSelection::new(name.to_owned(), None))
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
        select(self.value_bindings.fragments())
            .ok_or_else(|| WorthQueryUndeclaredRecordSelection::new(name.to_owned(), None))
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
            .map_err(|cause| {
                WorthQueryUndeclaredRecordSelection::new(field.field().to_owned(), Some(cause))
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
