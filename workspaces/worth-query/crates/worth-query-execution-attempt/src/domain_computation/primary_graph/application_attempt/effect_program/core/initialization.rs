//! New-entity fields use the same admitted column and same-program target.
use super::*;
impl EffectCore<'_> {
    pub(super) fn retain_initial_fields(
        &mut self,
        index: usize,
        subject: &str,
        keep: impl Fn(&AspectFieldLocator) -> bool,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.revise_effect(index);
        let Some(WorthQueryApplicationRealizedEffect::CreateEntity {
            fields,
            secret_fields,
            ..
        }) = self.effects.get_mut(index)
        else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                subject,
            ));
        };
        fields.retain(|field, _| keep(field));
        if let Some(pending) = secret_fields {
            pending.retain(|field, _| keep(field));
            if pending.is_empty() {
                *secret_fields = None;
            }
        }
        Ok(())
    }

    pub fn initialize_field(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encoder: &dyn FieldEncoder,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let column = self.layout.record_column(field)?;
        if column.within_optional_record() {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                column.path(),
            ));
        }
        let value = encoder.encode().map_err(|_| {
            denial(
                WorthQueryApplicationAttemptDenialKind::InvalidEffectValue,
                column.path(),
            )
        })?;
        self.initialize_encoded_field(target, &field.locus(), std::borrow::Cow::Owned(value))
    }

    pub fn initialize_optional_field(
        &mut self,
        target: Target<'_>,
        field: ColumnIdentity,
        encoder: Option<&dyn FieldEncoder>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        let column = self.layout.record_column(field)?;
        if column.within_optional_record()
            || column.presence()
                != worth_query_installation::facade::ApplicationFieldPresence::Optional
        {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::UndeclaredEffect,
                column.path(),
            ));
        }
        let value = encoder
            .map(|encoder| encoder.encode().map(std::borrow::Cow::Owned))
            .transpose()
            .map_err(|_| {
                denial(
                    WorthQueryApplicationAttemptDenialKind::InvalidEffectValue,
                    column.path(),
                )
            })?;
        self.set_initial_field(target, &field.locus(), value)
    }

    pub fn initialize_encoded_field(
        &mut self,
        target: Target<'_>,
        field: &ApplicationFieldBindingLocus,
        value: std::borrow::Cow<'_, AspectValue>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.set_initial_field(target, field, Some(value))
    }

    fn set_initial_field(
        &mut self,
        target: Target<'_>,
        field: &ApplicationFieldBindingLocus,
        value: Option<std::borrow::Cow<'_, AspectValue>>,
    ) -> Result<(), WorthQueryApplicationAttemptDenial> {
        self.reserve_effects(0)?;
        self.validate_target(target, field.entity())?;
        admit_initial_field(self.contracts, self.operation, field)?;
        let locator = self.field_locator(field.entity(), field.aspect(), field.field())?;
        let Some(created_effect) = target.created_effect else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.entity(),
            ));
        };
        let Some(WorthQueryApplicationRealizedEffect::CreateEntity {
            fields,
            secret_fields,
            ..
        }) = self.effects.get(created_effect)
        else {
            return Err(denial(
                WorthQueryApplicationAttemptDenialKind::ForeignEffectTarget,
                field.entity(),
            ));
        };
        if value.is_some() {
            let occupied = fields
                .keys()
                .chain(secret_fields.iter().flat_map(|pending| pending.keys()));
            self.require_exclusive_initialization(target, &locator, occupied)?;
        } else if !fields.contains_key(&locator)
            && !secret_fields
                .as_ref()
                .is_some_and(|pending| pending.contains_key(&locator))
        {
            return Ok(());
        }
        let presence = self.layout.record_presence_locator(field).cloned();
        self.revise_effect(created_effect);
        let WorthQueryApplicationRealizedEffect::CreateEntity {
            fields,
            secret_fields,
            ..
        } = &mut self.effects[created_effect]
        else {
            unreachable!("validated created effect changed before field retention");
        };
        if let Some(value) = value {
            fields.insert(locator, value.into_owned());
            if let Some(presence) = presence {
                fields.insert(presence, AspectValue::Bool(true));
            }
        } else {
            fields.remove(&locator);
            if let Some(pending) = secret_fields {
                pending.remove(&locator);
                if pending.is_empty() {
                    *secret_fields = None;
                }
            }
        }
        Ok(())
    }
}
