use super::{
    denial, map_structural_error, WorthQueryApplicationInvariantEntity,
    WorthQueryApplicationInvariantFieldBinding, WorthQueryApplicationInvariantReadView,
    WorthQueryInvariantAccessDenial, WorthQueryInvariantAccessDenialKind,
};
use worth_foundational::facade::{
    AbsenceLaw, AspectValue, ContractValidatedAspectValueView, FieldKey,
};
use worth_query_declaration::facade::application_schema::ApplicationFieldPresence;

impl<Schema> WorthQueryApplicationInvariantReadView<'_, Schema> {
    pub fn field<Entity, Value>(
        &self,
        field: &WorthQueryApplicationInvariantFieldBinding<Schema, Entity, Value>,
        entity: &WorthQueryApplicationInvariantEntity<Schema, Entity>,
    ) -> Result<Option<Value>, WorthQueryInvariantAccessDenial> {
        self.check_binding(&field.binding_identity)?;
        self.check_entity_affinity(entity, field.entity_kind)?;
        let material = self
            .check_entity(entity, field.entity_kind)
            .and_then(|()| self.read_scalar_material(field, entity));
        if let Err(error) = &material {
            self.reads.refuse_access(error);
        }
        material
    }

    fn read_scalar_material<Entity, Value>(
        &self,
        field: &WorthQueryApplicationInvariantFieldBinding<Schema, Entity, Value>,
        entity: &WorthQueryApplicationInvariantEntity<Schema, Entity>,
    ) -> Result<Option<Value>, WorthQueryInvariantAccessDenial> {
        let state = self
            .aspects
            .entity_aspect_state(entity.entity_id)
            .map_err(|error| map_structural_error(error, "entity aspect state"))?;
        self.reads.field();
        let key = field.locator.field_path().fields().first();
        let material = field_material(
            state
                .get(field.locator.aspect().aspect_key())
                .map(|value| value.view()),
            field.aspect_absence,
            field.presence,
            key,
        )?;
        self.decode_scalar(
            material,
            key.map_or("scalar field", FieldKey::as_str),
            field.decode,
        )
    }

    pub(super) fn decode_scalar<V>(
        &self,
        value: Option<&AspectValue>,
        subject: &str,
        decode: impl FnOnce(
            &AspectValue,
            &mut worth_query_declaration::facade::application_schema::ValueDecodeAdmission<'_>,
        ) -> Result<
            V,
            worth_query_declaration::facade::application_schema::ApplicationValueDecodeDenial,
        >,
    ) -> Result<Option<V>, WorthQueryInvariantAccessDenial> {
        let Some(raw) = value else { return Ok(None) };
        let decoded = self.with_decode_budget(subject, |admission| decode(raw, admission))?;
        decoded
            .map(Some)
            .map_err(|_| denial(WorthQueryInvariantAccessDenialKind::InvalidValue, subject))
    }

    pub(super) fn with_decode_budget<R>(
        &self,
        subject: &str,
        decode: impl FnOnce(
            &mut worth_query_declaration::facade::application_schema::ValueDecodeAdmission<'_>,
        ) -> R,
    ) -> Result<R, WorthQueryInvariantAccessDenial> {
        let budget = self.relations.read_budget();
        budget
            .checkpoint(0)
            .map_err(|cause| WorthQueryInvariantAccessDenial::from_native_read(cause, subject))?;
        let mut veto = None;
        let decoded = decode(&mut |work, bytes| {
            use worth_foundational::facade::ValueCodecDenial;
            if veto.is_some() {
                return Err(ValueCodecDenial::Admission);
            }
            let admit = |work, bytes| {
                budget.checkpoint(work)?;
                budget.claim_retained(bytes)
            };
            let work = u64::try_from(work);
            let bytes = u64::try_from(bytes);
            veto = match (work, bytes) {
                (Ok(work), Ok(bytes)) => admit(work, bytes)
                    .err()
                    .map(|cause| WorthQueryInvariantAccessDenial::from_native_read(cause, subject)),
                _ => Some(denial(
                    WorthQueryInvariantAccessDenialKind::WorkBudgetExceeded,
                    subject,
                )),
            };
            if veto.is_some() {
                Err(ValueCodecDenial::Admission)
            } else {
                Ok(())
            }
        });
        veto.map_or(Ok(decoded), Err)
    }
}

// Both prior and proposed invariant views consume this same material decision.
// A child's requirement cannot describe whole-aspect absence.
pub fn field_material<'a>(
    aspect: Option<ContractValidatedAspectValueView<'a>>,
    aspect_absence: AbsenceLaw,
    presence: ApplicationFieldPresence,
    key: Option<&FieldKey>,
) -> Result<Option<&'a AspectValue>, WorthQueryInvariantAccessDenial> {
    let Some(aspect) = aspect else {
        return match aspect_absence {
            AbsenceLaw::Optional => Ok(None),
            AbsenceLaw::Required | AbsenceLaw::Defaulted => Err(missing_required()),
        };
    };
    let ContractValidatedAspectValueView::Struct(fields) = aspect else {
        return Err(denial(
            WorthQueryInvariantAccessDenialKind::InvalidValue,
            "field aspect shape",
        ));
    };
    match key.and_then(|key| fields.get(key)) {
        Some(raw) => Ok(Some(raw)),
        None => match presence {
            ApplicationFieldPresence::Optional => Ok(None),
            ApplicationFieldPresence::Required | ApplicationFieldPresence::Defaulted => {
                Err(missing_required())
            }
        },
    }
}
fn missing_required() -> WorthQueryInvariantAccessDenial {
    denial(
        WorthQueryInvariantAccessDenialKind::MissingRequiredField,
        "required field",
    )
}
#[cfg(test)]
mod tests;
