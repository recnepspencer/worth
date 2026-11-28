use std::collections::BTreeMap;

use worth_query_declaration::facade::application_schema::{
    ApplicationFieldBindingLocus, ApplicationFieldBindingRecipe, ApplicationFieldValueMeaning,
    ApplicationSchemaBindingIdentity, ApplicationSchemaMember, ApplicationSchemaMemberProvenance,
    ErasedApplicationSchemaDeclaration,
};

use super::denial::{
    WorthQueryApplicationValueBindingInstallationDenial,
    WorthQueryApplicationValueBindingInstallationDenialKind as DenialKind,
};
use super::{
    WorthQueryInstalledApplicationValueBinding, WorthQueryInstalledApplicationValueBindingCatalog,
};
use crate::application_schema::WorthQueryInstalledApplicationSchemaContractCatalog;

#[cfg(test)]
#[path = "compilation_tests.rs"]
mod tests;

pub(crate) fn compile_value_binding_catalog(
    schema_binding: &ApplicationSchemaBindingIdentity,
    declaration: &ErasedApplicationSchemaDeclaration,
    provenance: &ApplicationSchemaMemberProvenance,
    native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
) -> Result<
    WorthQueryInstalledApplicationValueBindingCatalog,
    WorthQueryApplicationValueBindingInstallationDenial,
> {
    let (formats, mut content_fields) = super::content::compile(declaration.members(), provenance)?;
    let declared = collect_declared_fields(declaration)?;
    let recipes = provenance
        .field_bindings()
        .iter()
        .map(|recipe| (recipe.locus(), recipe))
        .collect::<BTreeMap<_, _>>();

    for locus in declared.keys() {
        let recipe = recipes
            .get(locus)
            .ok_or_else(|| denial(DenialKind::MissingBinding, locus))?;
        validate_contract(locus, declared[locus], recipe, native_contracts)?;
    }
    for locus in recipes.keys() {
        if !declared.contains_key(*locus) {
            return Err(denial(DenialKind::UnexpectedBinding, locus));
        }
    }

    let bindings = recipes
        .into_iter()
        .map(|(locus, recipe)| {
            (
                locus.clone(),
                WorthQueryInstalledApplicationValueBinding::new(
                    schema_binding.clone(),
                    recipe.clone(),
                )
                .with_content(content_fields.remove(locus)),
            )
        })
        .collect();
    Ok(WorthQueryInstalledApplicationValueBindingCatalog::new(
        formats,
        bindings,
        provenance.fragment_catalog().clone(),
    ))
}

type DeclaredFieldContract<'a> = (
    worth_foundational::facade::ScalarAspectType,
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Option<
        &'a worth_query_declaration::facade::application_schema::ApplicationCanonicalValueContract,
    >,
    Option<worth_foundational::facade::CanonicalDigestId>,
    worth_query_declaration::facade::application_schema::ApplicationFieldPresence,
);

fn collect_declared_fields(
    declaration: &ErasedApplicationSchemaDeclaration,
) -> Result<
    BTreeMap<ApplicationFieldBindingLocus, DeclaredFieldContract<'_>>,
    WorthQueryApplicationValueBindingInstallationDenial,
> {
    let mut declared = BTreeMap::new();
    for member in declaration.members() {
        if let ApplicationSchemaMember::RelationAspect { definition } = member {
            let aspect = definition.parts();
            for field in &aspect.fields {
                let locus = ApplicationFieldBindingLocus::for_relation(
                    &aspect.relation,
                    &aspect.aspect,
                    &field.field,
                );
                if !equality_queryability_is_legal(
                    field.equality_queryable,
                    field.scalar_family,
                    field.canonical.as_ref(),
                    false,
                ) {
                    return Err(denial(DenialKind::ContractMismatch, &locus));
                }
                if declared
                    .insert(
                        locus.clone(),
                        (
                            field.scalar_family,
                            field.value_type.as_str(),
                            field.unit.as_deref(),
                            field.frame.as_deref(),
                            field.canonical.as_ref(),
                            field.codec_digest(&aspect.relation, &aspect.aspect),
                            field.presence,
                        ),
                    )
                    .is_some()
                {
                    return Err(denial(DenialKind::ContractMismatch, &locus));
                }
            }
            continue;
        }
        let ApplicationSchemaMember::Field {
            entity,
            aspect,
            field,
            scalar_family,
            value_type,
            unit,
            frame,
            canonical,
            content_format,
            presence,
            equality_queryable,
            ..
        } = member
        else {
            continue;
        };
        let locus = ApplicationFieldBindingLocus::new(entity, aspect, field);
        if !equality_queryability_is_legal(
            *equality_queryable,
            *scalar_family,
            canonical.as_ref(),
            content_format.is_some(),
        ) {
            return Err(denial(DenialKind::ContractMismatch, &locus));
        }
        let codec = if canonical.is_some() || content_format.is_some() {
            Some(
                ApplicationFieldValueMeaning::from_member(member)
                    .map_err(|_| denial(DenialKind::ContractMismatch, &locus))?
                    .and_then(|meaning| meaning.codec_digest())
                    .ok_or_else(|| denial(DenialKind::ContractMismatch, &locus))?,
            )
        } else {
            None
        };
        declared.insert(
            locus,
            (
                *scalar_family,
                value_type.as_str(),
                unit.as_deref(),
                frame.as_deref(),
                canonical.as_ref(),
                codec,
                *presence,
            ),
        );
    }
    Ok(declared)
}

fn equality_queryability_is_legal(
    equality_queryable: bool,
    family: worth_foundational::facade::ScalarAspectType,
    canonical: Option<
        &worth_query_declaration::facade::application_schema::ApplicationCanonicalValueContract,
    >,
    has_content: bool,
) -> bool {
    !equality_queryable
        || (!has_content
            && family != worth_foundational::facade::ScalarAspectType::InlineBytes
            && !canonical.is_some_and(|contract| contract.is_domain_value()))
}

fn validate_contract(
    locus: &ApplicationFieldBindingLocus,
    declared: DeclaredFieldContract<'_>,
    recipe: &ApplicationFieldBindingRecipe,
    native_contracts: &WorthQueryInstalledApplicationSchemaContractCatalog,
) -> Result<(), WorthQueryApplicationValueBindingInstallationDenial> {
    let (scalar_family, identity, unit, frame, canonical, codec, presence) = declared;
    if recipe.scalar_family() != scalar_family
        || recipe.canonical_contract() != canonical
        || recipe.canonical_contract().is_some_and(|contract| {
            scalar_family != contract.scalar_family()
                || !recipe.supports_admitted_decode()
                || contract.is_domain_value() != recipe.is_domain_value()
                || (contract.is_domain_value()
                    && (contract.bounds().maximum_wire_bytes().is_none()
                        || recipe.identity_capable()
                        || recipe.signed_aggregate_decode().is_some()))
        })
        || (recipe.is_domain_value() && recipe.canonical_contract().is_none())
        || recipe.binding_identity().as_str() != identity
        || recipe.unit().map(|unit| unit.as_str()) != unit
        || recipe.frame().map(|frame| frame.as_str()) != frame
    {
        return Err(denial(DenialKind::ContractMismatch, locus));
    }
    let native = native_contracts
        .aspect_for_owner(locus.owner_kind(), locus.record_name(), locus.aspect())
        .ok_or_else(|| denial(DenialKind::NativeContractMissing, locus))?;
    let contains_field = native.fields().any(|field| field.as_str() == locus.field());
    if !contains_field {
        return Err(denial(DenialKind::NativeContractMissing, locus));
    }
    let field_key = worth_foundational::facade::FieldKey::new(locus.field())
        .ok_or_else(|| denial(DenialKind::NativeContractMissing, locus))?;
    let (native_family, native_requirement, native_codec) = native
        .field_value_contract(&field_key)
        .ok_or_else(|| denial(DenialKind::NativeContractMissing, locus))?;
    if native_codec != codec || native_family != scalar_family || native_requirement != presence {
        return Err(denial(DenialKind::ContractMismatch, locus));
    }
    Ok(())
}

fn denial(
    kind: DenialKind,
    locus: &ApplicationFieldBindingLocus,
) -> WorthQueryApplicationValueBindingInstallationDenial {
    WorthQueryApplicationValueBindingInstallationDenial::new(
        kind,
        format!("{}:{}:{}", locus.entity(), locus.aspect(), locus.field()),
    )
}

#[cfg(test)]
mod equality_tests {
    use super::equality_queryability_is_legal;
    use worth_foundational::facade::ScalarAspectType;

    #[test]
    fn inline_binary_fields_cannot_claim_exact_equality_queries() {
        assert!(!equality_queryability_is_legal(true, ScalarAspectType::InlineBytes, None, false));
        assert!(equality_queryability_is_legal(false, ScalarAspectType::InlineBytes, None, false));
        assert!(equality_queryability_is_legal(true, ScalarAspectType::UInt64, None, false));
    }
}
