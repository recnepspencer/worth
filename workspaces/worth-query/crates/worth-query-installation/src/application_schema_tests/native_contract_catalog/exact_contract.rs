#[path = "exact_contract/records.rs"]
mod storage_model;
use std::collections::BTreeSet;
use storage_model::*;
use worth_query_declaration::facade::application_schema::fragment::select_field;

use worth_foundational::facade::{
    aspects, canonical_basis_sequence_material, prepare_aspect_contract_for_canonical_basis,
    AspectContractRevision, AspectIdentity, AspectKey, CanonicalizationRuleVersion, FieldKey,
    ScalarAspectType,
};
use worth_query_declaration::facade::application_schema::{
    ApplicationSchema, ApplicationSchemaDeclaration, ApplicationSchemaDeclarationBuilder,
};

use super::{WorthQueryInstallationGeneration, WorthQueryInstalledPackageIndex};
use crate::facade::{
    WorthQueryInstallationAdmissionProfile, WorthQueryInstallationRuntimeIdentity,
    WorthQueryPortableDomainIdentity, WorthQueryPortableDomainPackage,
};

struct ExactContractSchema;

impl ApplicationSchema for ExactContractSchema {
    const OWNER: &'static str = "native-contract-exact";
    const NAME: &'static str = "ExactContractSchema";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration() -> Result<
        ApplicationSchemaDeclaration<Self>,
        worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        ApplicationSchemaDeclarationBuilder::from_fragment(ExactRecords)?.build()
    }
}

#[test]
fn catalog_contract_equals_an_independently_authored_foundational_contract() {
    let declaration = ExactContractSchema::declaration().unwrap();
    let expected = expected_contract();
    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        ExactContractSchema::OWNER,
        1,
        0,
    ))
    .application_schema(declaration.clone())
    .validate()
    .unwrap();
    let portable = &package.application_contract_spine().native_aspects()[0];
    assert_eq!(portable.contract(), &expected);
    assert_eq!(
        portable.fields().cloned().collect::<BTreeSet<_>>(),
        expected_fields()
    );
    let admitted = WorthQueryInstallationAdmissionProfile::new("support", "configuration")
        .admit(package)
        .unwrap();
    let index = WorthQueryInstalledPackageIndex::build(
        WorthQueryInstallationRuntimeIdentity::fresh(),
        WorthQueryInstallationGeneration::initial(),
        [admitted],
    )
    .unwrap();
    let schema = index.bind_application_schema(declaration).unwrap();
    let installed = schema
        .native_contracts()
        .aspect(
            "ExactEntity",
            select_field::<_, _, _, u64, _, _>(
                ExactRecords,
                ExactEntity,
                ExactAspect,
                "RequiredCount",
            )
            .aspect(),
        )
        .unwrap();

    assert_eq!(installed.contract(), &expected);
    assert_eq!(installed.contract().absence(), expected.absence());
    assert_eq!(installed.contract().evolution(), expected.evolution());
    assert_eq!(
        installed.fields().cloned().collect::<BTreeSet<_>>(),
        expected_fields()
    );
    let expected_basis = prepare_aspect_contract_for_canonical_basis(
        CanonicalizationRuleVersion::new("worth-query-native-contract-v1").unwrap(),
        expected,
    )
    .into_result()
    .unwrap();
    let expected_material = canonical_basis_sequence_material(expected_basis.payload());
    assert_eq!(installed.canonical_contract_basis(), &expected_basis);
    assert_eq!(installed.canonical_contract_material(), expected_material);
}

fn expected_fields() -> BTreeSet<FieldKey> {
    ["OptionalLabel", "RequiredActive", "RequiredCount"]
        .map(|field| FieldKey::new(field).unwrap())
        .into_iter()
        .collect()
}

fn expected_contract() -> worth_foundational::facade::AspectContract {
    let shape = aspects()
        .struct_fields()
        .optional("OptionalLabel", ScalarAspectType::String)
        .required("RequiredActive", ScalarAspectType::Bool)
        .required("RequiredCount", ScalarAspectType::UInt64)
        .finish()
        .unwrap();
    aspects()
        .contract()
        .for_key(
            AspectKey::new(
                select_field::<_, _, _, u64, _, _>(
                    ExactRecords,
                    ExactEntity,
                    ExactAspect,
                    "RequiredCount",
                )
                .aspect(),
            )
            .unwrap(),
        )
        .identified_by(AspectIdentity(super::name_identity(
            "exact_records.ExactEntity.ExactAspect",
        )))
        .at_revision(declared_revision())
        .struct_aspect(shape)
}

fn declared_revision() -> AspectContractRevision {
    let declaration = ExactContractSchema::declaration().unwrap();
    declaration.erased().members().iter().find_map(|member| match member {
        worth_query_declaration::facade::application_schema::ApplicationSchemaMember::Aspect { revision, .. } => Some(*revision), _ => None,
    }).unwrap()
}
