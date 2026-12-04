//! R8.2: pre-image demand must be covered by the operation's own decision reads.

use worth_query_declaration::facade::application_aftermath::{
    DeclaredAftermathPostcondition, DeclaredApplicationAftermathContract,
    DeclaredCorrectionMechanism, DeclaredLoweringCorrespondenceRef, DeclaredPreImageDemand,
    DeclaredPreImageLocus, DeclaredRecordedInverse,
};
use worth_query_declaration::facade::application_schema::fragment::select_field;
use worth_query_declaration::facade::application_schema::fragment::RecordSelection;
use worth_query_declaration::facade::application_schema::{
    ApplicationOperationRef, ApplicationSchema, ApplicationSchemaDeclaration,
};

use super::*;

pub(super) struct CoveredAftermathSchema;
struct UncoveredAftermathSchema;
impl ApplicationSchema for CoveredAftermathSchema {
    const OWNER: &'static str = "typed-test";
    const NAME: &'static str = "CoveredAftermathSchema";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration() -> Result<
        ApplicationSchemaDeclaration<Self>,
        worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        aftermath_schema_members::<Self>(false).build()
    }
}

impl ApplicationSchema for UncoveredAftermathSchema {
    const OWNER: &'static str = "typed-test";
    const NAME: &'static str = "UncoveredAftermathSchema";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration() -> Result<
        ApplicationSchemaDeclaration<Self>,
        worth_query_declaration::facade::application_schema::ApplicationSchemaDeclarationDenial,
    > {
        aftermath_schema_members::<Self>(true).build()
    }
}

fn aftermath_schema_members<Schema: ApplicationSchema>(
    uncovered: bool,
) -> ApplicationSchemaDeclarationBuilder<Schema> {
    let preimage_locus = if uncovered {
        DeclaredPreImageLocus::from_field(select_field::<
            _,
            _,
            _,
            <FixtureMappingStatusField as RecordSelection>::Value,
            _,
            _,
        >(
            InstallationFields,
            FixtureEntity,
            FixtureIdentityAspect,
            "MappingStatusField",
        ))
    } else {
        DeclaredPreImageLocus::from_field(select_field::<_, _, _, u64, _, _>(
            InstallationFields,
            FixtureEntity,
            FixtureIdentityAspect,
            "PrincipalIdentityField",
        ))
    };
    test_schema_members::<Schema>(Some(DeclaredApplicationAftermathContract::runtime_alone(
        DeclaredCorrectionMechanism::RecordedInverse(DeclaredRecordedInverse::new(
            "restore-prior",
            DeclaredLoweringCorrespondenceRef::new("test-inverse"),
            DeclaredAftermathPostcondition::ExactPriorTruth,
            DeclaredPreImageDemand::new([preimage_locus], 256),
        )),
    )))
}

fn index_for<Schema: ApplicationSchema>() -> WorthQueryInstalledPackageIndex {
    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        "typed-test",
        1,
        0,
    ))
    .application_schema(Schema::declaration().unwrap())
    .validate()
    .unwrap();
    let admitted = WorthQueryInstallationAdmissionProfile::new("support", "configuration")
        .admit(package)
        .unwrap();
    WorthQueryInstalledPackageIndex::build(
        WorthQueryInstallationRuntimeIdentity::fresh(),
        WorthQueryInstallationGeneration::initial(),
        [admitted],
    )
    .unwrap()
}

#[test]
fn covered_recorded_inverse_refusal_preserves_the_aftermath_cause() {
    let index = index_for::<CoveredAftermathSchema>();
    let schema = index
        .bind_application_schema(CoveredAftermathSchema::declaration().unwrap())
        .unwrap();
    let result = schema.installed_operation(ApplicationOperationRef::<
        CoveredAftermathSchema,
        TestOperation<CoveredAftermathSchema>,
        TestInput,
    >::from_declaration());
    let Err(denial) = result else {
        panic!("recorded inverse cannot be installed");
    };
    assert_eq!(
        denial.kind(),
        crate::facade::WorthQueryApplicationOperationInstallationDenialKind::AftermathInstallationDenied
    );
    let cause = denial
        .aftermath_denial()
        .expect("the original aftermath refusal");
    assert_eq!(
        cause.kind(),
        crate::facade::WorthQueryAftermathInstallationDenialKind::InverseUndoUnsupported
    );
    assert_eq!(cause.subject(), denial.operation());
    let source = std::error::Error::source(&denial).unwrap();
    assert_eq!(source.downcast_ref(), Some(cause));
}
