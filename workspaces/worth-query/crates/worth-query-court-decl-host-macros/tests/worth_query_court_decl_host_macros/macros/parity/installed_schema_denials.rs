//! A consumer can inspect the installed-schema and operation refusal chain using Host.
use super::super::schema::{Board, Project, ProjectFactsValue};
use super::query_binding_conflict::{conflicting_binding_refusal, RepeatedBindingSchema};
use worth_query_host::facade::{
    application_installation::WorthQueryApplicationPreparationDenial,
    declaration::{
        application_aftermath::{
            DeclaredAftermathPostcondition, DeclaredApplicationAftermathContract,
            DeclaredCorrectionMechanism, DeclaredLoweringCorrespondenceRef, DeclaredPreImageDemand,
            DeclaredPreImageLocus, DeclaredRecordedInverse,
        },
        application_schema::*,
    },
    domain::{
        WorthQueryInstallationAdmissionProfile, WorthQueryInstallationGeneration,
        WorthQueryInstallationRuntimeIdentity, WorthQueryInstalledApplicationSchema,
        WorthQueryInstalledPackageIndex, WorthQueryPortableDomainIdentity,
        WorthQueryPortableDomainPackage,
    },
    worth_query_operation, WorthQueryAftermathInstallationDenial,
    WorthQueryAftermathInstallationDenialKind as AftermathKind,
    WorthQueryApplicationOperationInstallationDenialKind as OperationKind,
    WorthQueryApplicationQueryInstallationDenialKind as QueryKind,
    WorthQueryInstalledApplicationSchemaDenial as SchemaDenial,
    WorthQueryInstalledApplicationSchemaDenialKind as SchemaKind,
};

fn install<Schema: ApplicationSchema>(
) -> Result<WorthQueryInstalledApplicationSchema<Schema>, SchemaDenial> {
    let declaration = Schema::declaration().expect("schema declaration");
    let package = WorthQueryPortableDomainPackage::new(WorthQueryPortableDomainIdentity::new(
        Schema::OWNER,
        Schema::MAJOR,
        Schema::MINOR,
    ))
    .application_schema(declaration.clone())
    .validate()
    .expect("portable package validation");
    let admitted = WorthQueryInstallationAdmissionProfile::new("support", "configuration")
        .admit(package)
        .expect("package admission");
    WorthQueryInstalledPackageIndex::build(
        WorthQueryInstallationRuntimeIdentity::fresh(),
        WorthQueryInstallationGeneration::initial(),
        [admitted],
    )
    .expect("package index")
    .bind_application_schema(declaration)
}

#[test]
fn installed_schema_exposes_repeated_and_conflicting_bindings_by_type() {
    let WorthQueryApplicationPreparationDenial::Schema(conflict) = conflicting_binding_refusal()
    else {
        panic!("conflicting binding was refused before schema compilation");
    };
    let repeated = install::<RepeatedBindingSchema>()
        .err()
        .expect("schema compilation refuses the duplicate binding");
    for (outer, expected) in [
        (repeated, QueryKind::BindingIdentityCollision),
        (conflict, QueryKind::BindingMeaningChanged),
    ] {
        assert_eq!(outer.kind(), SchemaKind::QueryInstallationDenied);
        let query = outer.query_denial().expect("query installation refusal");
        assert_eq!(query.kind(), expected);
        assert_eq!(query.subject(), "macros.parity.conflict-query.v1.binding");
        assert_eq!(outer.subject(), query.subject());
    }
}

struct OperationSchema;

worth_query_operation!(ReadProject for OperationSchema, input UnitApplicationValueBinding;
    access { read_fields: [ProjectFactsValue::COL.key]; };
    reads [Project]
);
impl ApplicationOperationAuthorization<OperationSchema> for ReadProject {
    type Mode = PrincipalOnly;
}

impl ApplicationSchema for OperationSchema {
    const OWNER: &'static str = "macros.parity.refusals";
    const NAME: &'static str = "operation_board";
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;

    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        let operation = ReadProject::reference();
        let inverse = DeclaredRecordedInverse::new(
            operation.name(),
            DeclaredLoweringCorrespondenceRef::new("project-inverse"),
            DeclaredAftermathPostcondition::ExactPriorTruth,
            DeclaredPreImageDemand::new(
                [DeclaredPreImageLocus::from_field(
                    ProjectFactsValue::COL.key,
                )],
                256,
            ),
        );
        ApplicationSchemaDeclarationBuilder::from_fragment(Board)?
            .declared_operation(
                operation
                    .definition()
                    .no_external_effect()
                    .aftermath(DeclaredApplicationAftermathContract::runtime_alone(
                        DeclaredCorrectionMechanism::RecordedInverse(inverse),
                    ))
                    .finish(),
            )
            .operation_requires_principal(operation)
            .build()
    }
}

struct DifferentReadProject;

impl ApplicationOperationMarkerIdentity<OperationSchema> for DifferentReadProject {
    type InputBinding = UnitApplicationValueBinding;
    const IDENTIFIER: &'static str = ReadProject::IDENTIFIER;
}

#[test]
fn operation_installation_retains_its_typed_aftermath_refusal() {
    let schema = install::<OperationSchema>().expect("schema binds");
    let refusal = schema
        .installed_operation(ReadProject::reference())
        .err()
        .expect("operation installation refuses a recorded inverse");
    assert_eq!(refusal.kind(), OperationKind::AftermathInstallationDenied);
    let aftermath: &WorthQueryAftermathInstallationDenial = refusal
        .aftermath_denial()
        .expect("original aftermath refusal");
    assert_eq!(aftermath.kind(), AftermathKind::InverseUndoUnsupported);
    assert_eq!(aftermath.subject(), ReadProject::reference().name());

    let changed = schema
        .installed_operation(
            ApplicationOperationRef::<_, DifferentReadProject, ()>::from_declaration(),
        )
        .err()
        .expect("an operation marker with different meaning is refused");
    assert_eq!(changed.kind(), OperationKind::OperationMeaningChanged);
    assert!(changed.aftermath_denial().is_none());
}

#[test]
fn host_exposes_distinct_correction_binding_reasons() {
    // Installation's validator tests exercise the archive-driven refusals.
    // This court checks the reason types exposed to a Host consumer.
    let reasons = [
        AftermathKind::CorrectionInverseBindingNotInstalled,
        AftermathKind::CorrectionDisclosureQueryNotInstalled,
        AftermathKind::CorrectionDisclosureScopeMismatch,
        AftermathKind::CorrectionDescriptorMismatch,
        AftermathKind::CorrectionAuthorityMismatch,
        AftermathKind::CorrectionMechanismMismatch,
        AftermathKind::CorrectionSourceOutputFieldsMismatch,
        AftermathKind::CorrectionChangedFieldsMismatch,
        AftermathKind::CorrectionRetiredFieldsMismatch,
        AftermathKind::AuthoredIdentityRequiredForLifecycleRecordedInverse,
        AftermathKind::InvalidCorrectionAuthoredIdentity,
    ];
    for (index, reason) in reasons.iter().enumerate() {
        assert!(!reasons[..index].contains(reason));
    }
}
