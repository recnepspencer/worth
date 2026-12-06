#[path = "tests/records.rs"]
pub(super) mod storage_model;
pub use storage_model::{Account, AccountActivity, AccountId, Activity, PlanningModel, Sequence};
use worth_query_declaration::facade::application_query::{
    ApplicationQueryBasisSupport, ApplicationQueryCardinality, ApplicationQueryDefinitionBuilder,
    ApplicationQueryDisclosureContract, ApplicationQueryLaneEligibility,
    ApplicationQueryOrderingDirection, ApplicationQueryParameterRef, ApplicationQueryParameterSet,
    ApplicationQueryReference, ApplicationQueryResultFieldRef, ApplicationQueryResultRelationRef,
    ApplicationQueryResultShapeBuilder, ForwardResultTraversal, ManyResults,
};
use worth_query_declaration::{worth_query_application_query, worth_query_portable_type};
use worth_query_installation::facade::{
    WorthQueryInstallationAdmissionProfile, WorthQueryInstallationGeneration,
    WorthQueryInstallationRuntimeIdentity, WorthQueryInstalledPackageIndex,
    WorthQueryPortableDomainIdentity, WorthQueryPortableDomainPackage,
    WorthQueryPreparedReadGraphPlanningContract,
};

use crate::facade::{
    application_query::{
        admit_application_query_parameters, derive_graph_read_access_requirements_for_contract,
        WorthQueryApplicationQueryLane,
    },
    graph_read_access::{
        WorthQueryGraphReadAccessRequirementKind, WorthQueryGraphReadAccessRequirementSet,
        WorthQueryGraphReadOrderingPosture, WorthQueryGraphReadResultPressure,
    },
};

#[path = "tests/admitted_requirements.rs"]
mod admitted_requirements_tests;
#[path = "tests/alternate_source_digest.rs"]
mod alternate_source_digest;
#[path = "tests/installed_contract.rs"]
mod installed_contract;
#[path = "tests/live_lane.rs"]
mod live_lane;
#[path = "tests/optional_parameters.rs"]
mod optional_parameters;
#[path = "tests/parameter_canonical_basis.rs"]
mod parameter_canonical_basis;
#[path = "tests/planning_variations.rs"]
mod planning_variations;
#[path = "tests/without_traversal.rs"]
mod without_traversal;
use alternate_source_digest::AlternateSourceDigestGraph;
use without_traversal::WithoutTraversalGraph;
#[path = "tests/complete_closure.rs"]
mod complete_closure;
#[path = "tests/installed_fixture.rs"]
mod installed_fixture;
use installed_fixture::{installed_schema, query_definition};

fn test_canonical_budget() -> CanonicalDigestWorkBudget {
    CanonicalDigestWorkBudget::new(4_096, 1024 * 1024)
        .expect("the application-query test canonical budget is nonzero")
}

fn admitted_requirements(
    graph: &impl WorthQueryPreparedReadGraphPlanningContract,
    lane: WorthQueryApplicationQueryLane,
    maximum_result_count: usize,
    selectivity_binding_digest: &CanonicalDigestId,
) -> WorthQueryGraphReadAccessRequirementSet {
    derive_graph_read_access_requirements_for_contract(
        graph,
        lane,
        maximum_result_count,
        selectivity_binding_digest,
        test_canonical_budget(),
    )
    .expect("the application-query fixture fits its installed canonical budget")
}

use worth_query_declaration::facade::application_schema::{
    fragment::{self, *},
    *,
};
#[derive(Clone, Copy)]
pub struct PlanningTestSchema;
impl Fragment for PlanningTestSchema {
    type Truth = worth_query_declaration::facade::application_schema::fragment::Branched;
    const NAME: &'static str = "PlanningTestSchema";
    type Bindings = NoBindings;
    type Members = (PlanningModel, Contracts);
}
impl ApplicationSchema for PlanningTestSchema {
    const OWNER: &'static str = "application_query_planning_test";
    const NAME: &'static str = <Self as Fragment>::NAME;
    const MAJOR: u32 = 1;
    const MINOR: u32 = 0;
    fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        fragment::declare(Self)
    }
}
impl PlanningTestSchema {
    pub fn declaration(
    ) -> Result<ApplicationSchemaDeclaration<Self>, ApplicationSchemaDeclarationDenial> {
        <Self as ApplicationSchema>::declaration()
    }
}
pub struct Contracts;
impl Registration<PlanningTestSchema> for Contracts {
    fn register(
        schema: ApplicationSchemaDeclarationBuilder<PlanningTestSchema>,
    ) -> Result<
        ApplicationSchemaDeclarationBuilder<PlanningTestSchema>,
        ApplicationSchemaDeclarationDenial,
    > {
        Ok(schema







                .effect(live_lane::PlanningLiveEffect::reference())

                .application_query(complete_closure::definition(complete_closure::ClosureQuery::reference(), false))
                .application_query(complete_closure::definition(complete_closure::ReverseClosureQuery::reference(), true))
                .derived_relation(
                    complete_closure::source(),
                    worth_query_declaration::facade::application_schema::ApplicationDerivedRelation::compose(complete_closure::AccountNext::reference(), complete_closure::AccountNext::reference()),
                    worth_query_declaration::facade::application_schema::ApplicationRelationGraphLaws::unbounded(),
                )
                .application_query(complete_closure::derived_definition(complete_closure::ForwardQuery::reference(), false))
                .application_query(complete_closure::derived_definition(complete_closure::ReverseQuery::reference(), true))
                .application_query(optional_parameters::definition())
                .application_query(optional_parameters::required_null_definition())
                .application_query(query_definition()))
    }
}

struct ActivityParameters;
struct ActivityResult;
struct AccountParameter;
struct AccountIdSlot;
struct SequenceSlot;
struct ActivitySlot;

worth_query_declaration::worth_query_structured_value_binding!(
    ActivityParametersBinding for ActivityParameters {
        identity: "worth.query.test.admission.activity-parameters.v1"
    }
);
worth_query_declaration::worth_query_structured_value_binding!(
    ActivityResultBinding for ActivityResult {
        identity: "worth.query.test.admission.activity-result.v1"
    }
);
worth_query_declaration::worth_query_structured_value_binding!(
    ActivityNestedResultBinding for () {
        identity: "worth.query.test.admission.activity-nested-result.v1"
    }
);

worth_query_portable_type!(ActivityResult => "worth.query.test.admission.activity-result.v1");
worth_query_portable_type!(AccountIdSlot => "worth.query.test.admission.account-id-slot.v1");
worth_query_portable_type!(SequenceSlot => "worth.query.test.admission.sequence-slot.v1");
worth_query_portable_type!(ActivitySlot => "worth.query.test.admission.activity-slot.v1");

worth_query_application_query!(
    ActivityQuery for PlanningTestSchema,
    identity "worth.query.test.admission.activity-query.v1",
    parameters ActivityParametersBinding,
    result ActivityResultBinding,
    scope Account => "Account",
    name "account_activity"
);

fn query_reference() -> ApplicationQueryReference<
    PlanningTestSchema,
    ActivityQuery,
    ActivityParameters,
    ActivityResult,
    Account,
> {
    ActivityQuery::reference()
}

fn account_parameter() -> ApplicationQueryParameterRef<
    ActivityQuery,
    AccountParameter,
    worth_query_declaration::facade::application_schema::U64ApplicationValueBinding,
> {
    ApplicationQueryParameterRef::from_query_identifier("account")
}

#[test]
fn traversal_alone_adds_proof_support_and_wide_result_pressure() {
    let query = installed_query();
    let parameters = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 7_u64)
            .unwrap(),
    )
    .unwrap();
    let without_traversal = admitted_requirements(
        &WithoutTraversalGraph::new(query.read_graph()),
        WorthQueryApplicationQueryLane::OneShot,
        32,
        parameters.identity(),
    );

    assert!(
        !without_traversal.contains_kind(&WorthQueryGraphReadAccessRequirementKind::ProofSupport)
    );
    let result_buffer = without_traversal
        .rows()
        .iter()
        .find(|row| row.kind() == &WorthQueryGraphReadAccessRequirementKind::ResultBuffer)
        .unwrap();
    assert_eq!(
        result_buffer.result_pressure(),
        Some(&WorthQueryGraphReadResultPressure::Detail)
    );
}

#[test]
fn parameter_values_change_selectivity_identity_without_changing_requirement_rows() {
    let query = installed_query();
    let left = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 7_u64)
            .unwrap(),
    )
    .unwrap();
    let right = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 8_u64)
            .unwrap(),
    )
    .unwrap();
    let left_requirements = admitted_requirements(
        query.read_graph(),
        WorthQueryApplicationQueryLane::OneShot,
        32,
        left.identity(),
    );
    let right_requirements = admitted_requirements(
        query.read_graph(),
        WorthQueryApplicationQueryLane::OneShot,
        32,
        right.identity(),
    );

    assert_eq!(left_requirements.rows(), right_requirements.rows());
    assert_eq!(
        left_requirements.access_shape_digest(),
        right_requirements.access_shape_digest()
    );
    assert_ne!(
        left_requirements.selectivity_shape_digest(),
        right_requirements.selectivity_shape_digest()
    );
    assert_ne!(left_requirements.digest(), right_requirements.digest());
}

#[test]
fn parameter_binding_identity_is_canonical_and_value_sensitive() {
    let query = installed_query();
    let left = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 7_u64)
            .unwrap(),
    )
    .unwrap();
    let equivalent = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 7_u64)
            .unwrap(),
    )
    .unwrap();
    let changed = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 8_u64)
            .unwrap(),
    )
    .unwrap();

    assert_eq!(left.identity(), equivalent.identity());
    assert_ne!(left.identity(), changed.identity());
}

#[test]
fn alternate_source_digest_does_not_split_one_installed_contract() {
    let query = installed_query();
    let parameters = admit_application_query_parameters(
        &query,
        ApplicationQueryParameterSet::new()
            .bind(account_parameter(), 7_u64)
            .unwrap(),
    )
    .unwrap();
    let application = admitted_requirements(
        query.read_family_binding().planning_contract(),
        WorthQueryApplicationQueryLane::OneShot,
        32,
        parameters.identity(),
    );
    let alternate = AlternateSourceDigestGraph(query.read_family_binding().planning_contract());
    let equivalent = admitted_requirements(
        &alternate,
        WorthQueryApplicationQueryLane::OneShot,
        32,
        parameters.identity(),
    );

    assert_eq!(application, equivalent);
}

fn installed_query() -> worth_query_installation::facade::WorthQueryInstalledApplicationQuery<
    PlanningTestSchema,
    ActivityQuery,
    ActivityParameters,
    ActivityResult,
    Account,
> {
    installed_schema()
        .certification_query(query_reference())
        .unwrap()
}

fn installed_optional_search_query(
) -> worth_query_installation::facade::WorthQueryInstalledApplicationQuery<
    PlanningTestSchema,
    optional_parameters::OptionalSearchQuery,
    ActivityParameters,
    ActivityResult,
    Account,
> {
    installed_schema()
        .certification_query(optional_parameters::OptionalSearchQuery::reference())
        .unwrap()
}

fn installed_required_null_query(
) -> worth_query_installation::facade::WorthQueryInstalledApplicationQuery<
    PlanningTestSchema,
    optional_parameters::RequiredNullQuery,
    ActivityParameters,
    ActivityResult,
    Account,
> {
    installed_schema()
        .certification_query(optional_parameters::RequiredNullQuery::reference())
        .unwrap()
}

use worth_foundational::facade::CanonicalDigestWorkBudget;
use worth_foundational_identities::facade::CanonicalDigestId;
