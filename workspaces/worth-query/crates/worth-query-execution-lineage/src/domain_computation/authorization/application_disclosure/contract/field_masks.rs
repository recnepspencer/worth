//! The shared field-mask policy, admitted before schema and mask validation.
use super::admission::{pay, CompilationStop, CompilationWork};
use super::*;
use worth_foundational::facade::{AspectKey, AspectShape};

pub fn admit_field_masks<E>(
    layout: &WorthQueryPrimaryGraphLayout,
    selector: &ApplicationQueryDisclosureSelector,
    field: (&str, &str, &str),
    admit: &mut impl FnMut(CompilationWork<'_>) -> Result<(), E>,
) -> Result<WorthQueryAdmittedApplicationDisclosureField, CompilationStop<E>> {
    let (projection_mask, diagnostic_mask, bound_scalar) =
        admit_categories(layout, selector, field, admit)?;
    for text in [field.0, field.1, field.2] {
        pay(admit, CompilationWork::Copy(text.len()))?;
    }
    Ok(WorthQueryAdmittedApplicationDisclosureField {
        entity: field.0.to_string(),
        aspect: field.1.to_string(),
        field: field.2.to_string(),
        projection_mask,
        diagnostic_mask,
        bound_scalar,
    })
}

pub fn admit_field_mask_categories(
    layout: &WorthQueryPrimaryGraphLayout,
    selector: &ApplicationQueryDisclosureSelector,
    field: (&str, &str, &str),
) -> Result<
    (AspectMask<ProjectionMask>, AspectMask<DiagnosticMask>),
    WorthQueryApplicationDisclosureContractDenial,
> {
    super::admission::unmetered(admit_categories(layout, selector, field, &mut |_| {
        Ok::<_, std::convert::Infallible>(())
    }))
    .map(|(projection, diagnostic, _)| (projection, diagnostic))
}

fn admit_categories<E>(
    layout: &WorthQueryPrimaryGraphLayout,
    selector: &ApplicationQueryDisclosureSelector,
    field: (&str, &str, &str),
    admit: &mut impl FnMut(CompilationWork<'_>) -> Result<(), E>,
) -> Result<(AspectMask<ProjectionMask>, AspectMask<DiagnosticMask>, bool), CompilationStop<E>> {
    pay(admit, CompilationWork::Copy(field.1.len()))?;
    let aspect_key = AspectKey::new(field.1).ok_or_else(|| denial(field.1))?;
    let binding = if selector.is_relation_field() {
        None
    } else {
        layout
            .aspect_binding_with_admission(field.0, &aspect_key, &mut |entries, text| {
                admit(CompilationWork::Lookup {
                    entries,
                    parts: &[text],
                })
            })
            .map_err(CompilationStop::Admission)?
    };
    let contract = if let Some(binding) = binding {
        &binding.contract
    } else if selector.is_relation_field() || selector.is_internal_computation() {
        layout
            .relation_field_contract_with_admission(
                field,
                selector.is_internal_computation(),
                &mut |entries, text| {
                    admit(CompilationWork::Lookup {
                        entries,
                        parts: &[text],
                    })
                },
            )
            .map_err(CompilationStop::Admission)?
            .ok_or_else(|| denial(field.1))?
    } else {
        return Err(denial(field.1).into());
    };
    let projection = selector.projection_mask().ok_or_else(|| denial(field.2))?;
    let diagnostic = selector.diagnostic_mask().ok_or_else(|| denial(field.2))?;
    pay(
        admit,
        CompilationWork::Copy(projection.owned_allocation_capacity_bytes()),
    )?;
    pay(
        admit,
        CompilationWork::Copy(diagnostic.owned_allocation_capacity_bytes()),
    )?;
    let bound_scalar = matches!(contract.shape(), AspectShape::Scalar(_));
    let (projection, diagnostic) = if bound_scalar {
        let worth_foundational::facade::AspectBinding::EntityField { field: physical } =
            &binding.ok_or_else(|| denial(field.1))?.binding
        else {
            return Err(denial(field.1).into());
        };
        pay(
            admit,
            CompilationWork::Scan {
                entries: 1,
                parts: &[physical.as_str(), field.2],
            },
        )?;
        if physical.as_str() != field.2
            || !matches!(projection.paths(), [path] if path.fields() == std::slice::from_ref(physical))
            || !matches!(diagnostic.paths(), [path] if path.fields() == std::slice::from_ref(physical))
        {
            return Err(denial(field.2).into());
        }
        (
            worth_foundational::facade::aspects()
                .projection_mask()
                .whole_aspect(),
            worth_foundational::facade::aspects()
                .diagnostic_mask()
                .whole_aspect(),
        )
    } else {
        (projection.clone(), diagnostic.clone())
    };
    // Native StructAspectShape::field performs a linear search. Charge that
    // actual shape and each actual target key before invoking the same policy.
    for paths in [projection.paths(), diagnostic.paths()] {
        for path in paths {
            pay(admit, CompilationWork::Visit)?;
            if let (AspectShape::Struct(shape), [key]) = (contract.shape(), path.fields()) {
                pay(
                    admit,
                    CompilationWork::Scan {
                        entries: shape.fields().len(),
                        parts: &[key.as_str()],
                    },
                )?;
            }
        }
    }
    contract
        .admits_projection_mask(&projection)
        .map_err(|cause| {
            denial(field.1).caused_by(super::DisclosureContractCause::ProjectionMask(cause))
        })?;
    contract
        .admits_diagnostic_mask(&diagnostic)
        .map_err(|cause| {
            denial(field.1).caused_by(super::DisclosureContractCause::DiagnosticMask(cause))
        })?;
    Ok((projection, diagnostic, bound_scalar))
}
