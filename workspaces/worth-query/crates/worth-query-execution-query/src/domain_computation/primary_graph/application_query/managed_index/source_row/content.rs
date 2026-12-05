//! Typed selection is a thin shell; Native frame certification is concrete.
use super::*;

use worth_query_declaration::facade::application_schema::{
    fragment::RecordSelection, ApplicationContentBinding, ApplicationContentReferenceBinding,
};
use worth_query_installation::facade::WorthQueryInstalledApplicationValueBinding;

impl<S: ApplicationSchema, I: ApplicationManagedIndexBinding<S>>
    WorthQueryManagedIndexSourceRow<'_, S, I>
{
    /// Lend the exact canonical payload of this installed Source field.
    pub fn with_content<FieldSlot, Entity, Aspect, Field, C, Output>(
        &self,
        selector: ApplicationQueryResultFieldRef<Query<S, I>, FieldSlot, S, Field>,
        _format: C,
        body: impl FnOnce(&[u8]) -> Output,
    ) -> Result<Output, WorthQueryManagedIndexContentReadDenial>
    where
        C: ApplicationContentBinding,
        Field: RecordSelection<Entity = Entity, Aspect = Aspect>,
        Field::Binding: ApplicationContentReferenceBinding,
        FieldSlot: WorthQueryPortableType,
    {
        let key = [
            selector.entity(),
            selector.aspect(),
            selector.field(),
            selector.output_name(),
        ];
        let (projected, binding) = self
            .admit_content_field::<Field, FieldSlot, C, _>(key, || {
                self.row.required_field(selector)
            })?;
        self.lend_content(projected, &binding, body)
    }

    /// Lend a present optional field's exact canonical payload. An absent
    /// field returns `Ok(None)` and skips `body`.
    pub fn with_optional_content<FieldSlot, Entity, Aspect, Field, C, Output>(
        &self,
        selector: ApplicationQueryOptionalResultFieldRef<Query<S, I>, FieldSlot, S, Field>,
        _format: C,
        body: impl FnOnce(&[u8]) -> Output,
    ) -> Result<Option<Output>, WorthQueryManagedIndexContentReadDenial>
    where
        C: ApplicationContentBinding,
        Field: RecordSelection<Entity = Entity, Aspect = Aspect>,
        Field::Binding: ApplicationContentReferenceBinding,
        FieldSlot: WorthQueryPortableType,
    {
        let key = [
            selector.entity(),
            selector.aspect(),
            selector.field(),
            selector.output_name(),
        ];
        let (projected, binding) = self
            .admit_content_field::<Field, FieldSlot, C, _>(key, || {
                self.row.optional_projected_field(selector)
            })?;
        projected
            .map(|field| self.lend_content(field, &binding, body))
            .transpose()
    }

    fn admit_content_field<Field, FieldSlot, C, Projected>(
        &self,
        [entity, aspect, field, output]: [&str; 4],
        project: impl FnOnce() -> Result<Projected, WorthQueryApplicationProjectionDenial>,
    ) -> Result<
        (
            Projected,
            std::sync::Arc<WorthQueryInstalledApplicationValueBinding>,
        ),
        WorthQueryManagedIndexContentReadDenial,
    >
    where
        C: ApplicationContentBinding,
        Field: RecordSelection,
        Field::Binding: ApplicationContentReferenceBinding,
        FieldSlot: WorthQueryPortableType,
    {
        self.check()?;
        super::super::source_content::admit_field(
            self.control,
            &[
                entity,
                aspect,
                field,
                output,
                Query::<S, I>::QUERY_TYPE_IDENTITY.as_str(),
                FieldSlot::PORTABLE_TYPE_IDENTITY.as_str(),
                Field::Binding::IDENTITY.as_str(),
                C::NAME,
            ],
        )?;
        let projected = project().map_err(|cause| {
            self.control.refuse(Stop::Projection(cause.clone()));
            WorthQueryManagedIndexContentReadDenial::Projection(cause)
        })?;
        let binding = self
            .decode
            .content_binding::<C>(entity, aspect, field)
            .map_err(|_| self.decode_stop())?;
        Ok((projected, binding))
    }

    fn lend_content<Output>(
        &self,
        projected: &WorthQueryApplicationProjectedField,
        binding: &WorthQueryInstalledApplicationValueBinding,
        body: impl FnOnce(&[u8]) -> Output,
    ) -> Result<Output, WorthQueryManagedIndexContentReadDenial> {
        let frame = admitted(projected, binding, &self.execution, self.control)?;
        let output = body(frame.payload());
        self.check()?;
        Ok(output)
    }
}

use super::super::source_content::admitted;
pub use super::super::source_content::WorthQueryManagedIndexContentReadDenial;
