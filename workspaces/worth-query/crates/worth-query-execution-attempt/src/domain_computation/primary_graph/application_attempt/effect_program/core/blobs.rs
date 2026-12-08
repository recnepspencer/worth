use super::{EffectCore, Target};
use std::borrow::Cow;
use worth_foundational::facade::AspectValue;
use worth_query_declaration::facade::application_schema::fragment::ColumnIdentity;
use worth_query_execution_runtime::facade::WorthQueryApplicationAttemptDenial;
use worth_query_installation::facade::ApplicationOperationProgramTarget;
use worth_relational::facade::transactions::EntityReference;

impl EffectCore<'_> {
    pub(in super::super) fn write_blob(
        &mut self,
        target: Target<'_>,
        identity: ColumnIdentity,
        value: AspectValue,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.layout.record_column(identity)?;
        let locus = identity.locus();
        if let EntityReference::Existing(entity) = target.reference {
            self.validate_target(target, identity.entity())?;
            self.admit_program_target(&ApplicationOperationProgramTarget::Write {
                entity: identity.entity().to_owned(),
                aspect: identity.aspect().to_owned(),
                field: identity.field().to_owned(),
            })?;
            let locator =
                self.field_locator(identity.entity(), identity.aspect(), identity.field())?;
            self.require_exclusive_write(identity.entity(), *entity, &locator)?;
            if self.layout.field_is_optional(identity.entity(), &locator) {
                return self.write_optional_value(&locus, *entity, locator, Some(value));
            }
            return self.write_required_value(&locus, *entity, locator, Cow::Owned(value.into()));
        }
        self.initialize_encoded_field(target, &locus, Cow::Owned(value.into()))
    }
}
