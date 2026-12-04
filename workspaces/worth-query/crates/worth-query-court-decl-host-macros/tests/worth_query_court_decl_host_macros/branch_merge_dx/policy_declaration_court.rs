//! A Home is not opened with a merge policy its schema cannot hold.
use worth_query_decl::facade::application_program::*;
use worth_query_host::facade::branches::{MergeDenial, MergePolicies};
use worth_query_host::facade::program_transition::WorthQueryProgramTransitionOpenConfig;
use worth_query_host::facade::{WorthQueryApplicationHome, WorthQueryDirectoryOpenDenial};
use worth_query_host::{Home, InstallableProgram};

use super::program::{config, StockProgram};
use super::*;

type Contributions = <StockProgram as ApplicationProgramDefinition<StockSchema>>::Contributions;

macro_rules! program {
    ($name:ident, $identity:literal, $policies:expr) => {
        struct $name;
        impl ApplicationProgramDefinition<StockSchema> for $name {
            type Contributions = Contributions;
            type Outputs = <StockProgram as ApplicationProgramDefinition<StockSchema>>::Outputs;
            type Rules = <StockProgram as ApplicationProgramDefinition<StockSchema>>::Rules;
            const IDENTITY: ApplicationProgramIdentity = ApplicationProgramIdentity::new($identity);
            fn feature_specs() -> Vec<ApplicationFeatureSpec> {
                StockProgram::feature_specs()
            }
        }
        impl InstallableProgram for $name {
            type Schema = StockSchema;
            fn merge_policies() -> MergePolicies<StockSchema> {
                $policies
            }
        }
    };
}

program!(
    CountsText,
    "branch-merge.dx.counts-text.v1",
    MergePolicies::new().monotonic_counter(ItemRow::COL.title)
);
program!(
    CountsRelationText,
    "branch-merge.dx.counts-relation-text.v1",
    {
        let wrong: schema::Weight =
            worth_query_decl::facade::application_schema::fragment::select_relation_field(
                schema::Records,
                schema::Item,
                schema::Pinned,
                schema::PinFacts,
                "Caption",
            );
        MergePolicies::new().monotonic_counter(wrong)
    }
);
program!(
    DeclaresTwice,
    "branch-merge.dx.declares-twice.v1",
    MergePolicies::new()
        .monotonic_counter(ItemRow::COL.on_hand)
        .monotonic_counter(ItemRow::COL.on_hand)
);
program!(
    Declares,
    "branch-merge.dx.declares.v1",
    MergePolicies::new().monotonic_counter(ItemRow::COL.on_hand)
);

/// Why a Directory Home of this program is not opened, and whether anything of
/// it was created.
macro_rules! refused {
    ($program:ident) => {{
        let path = home_path("policy-declaration");
        let config = config::<$program>(&WorthQueryAdmissionClock::system(), 0);
        match Home::<$program>::open_directory(&path, config) {
            Err(WorthQueryDirectoryOpenDenial::MergePolicies(denial)) => (denial, path.exists()),
            Err(denial) => panic!("the policies are refused, not: {denial}"),
            Ok(_) => panic!("the policies are refused"),
        }
    }};
}

#[test]
fn a_counter_of_text_opens_no_home() {
    let (denial, exists) = refused!(CountsText);
    assert!(
        matches!(&denial, MergeDenial::CounterColumnNotInteger { entity, field }
            if entity == "Item" && field == "Title"),
        "{denial:?}"
    );
    assert!(!exists, "nothing of the Home is created");
}

#[test]
fn a_column_declared_twice_opens_no_home() {
    let (denial, exists) = refused!(DeclaresTwice);
    assert!(
        matches!(&denial, MergeDenial::PolicyDeclaredTwice { entity: Some(entity), name }
            if entity == "Item" && name == "OnHand"),
        "{denial:?}"
    );
    assert!(!exists, "nothing of the Home is created");
}

/// A Home that is not a program's opens by the same configuration.
#[test]
fn a_raw_home_checks_the_policies_it_is_asked_to() {
    let clock = WorthQueryAdmissionClock::system();
    let path = home_path("policy-raw");
    let checked = config::<CountsText>(&clock, 0).checking_merge_policies();
    let refused =
        WorthQueryApplicationHome::<StockSchema, CountsText>::open_directory(&path, checked);
    assert!(matches!(
        refused,
        Err(WorthQueryDirectoryOpenDenial::MergePolicies(
            MergeDenial::CounterColumnNotInteger { .. }
        ))
    ));
    assert!(!path.exists(), "nothing of the Home is created");
}

#[test]
fn a_transition_checks_the_policies_of_the_program_it_opens() {
    let bounded = WorthQueryProgramTransitionOpenConfig::default_bounded;
    assert!(bounded().check_merge_policies().is_ok());
    let held = bounded().checking_merge_policies::<Declares>();
    assert!(held.check_merge_policies().is_ok());
    let refused = bounded().checking_merge_policies::<DeclaresTwice>();
    assert!(matches!(
        refused.check_merge_policies(),
        Err(MergeDenial::PolicyDeclaredTwice { .. })
    ));
}

#[test]
fn policies_the_schema_holds_open_a_home() {
    let opened =
        Home::<Declares>::open_memory(config::<Declares>(&WorthQueryAdmissionClock::system(), 0));
    assert!(opened.is_ok(), "{:?}", opened.err());
}

#[test]
fn a_relation_counter_must_agree_with_the_declared_native_column() {
    let (denial, exists) = refused!(CountsRelationText);
    assert!(
        matches!(&denial, MergeDenial::CounterColumnNotInteger { entity, field }
        if entity == "Pinned" && field == "Caption"),
        "{denial:?}"
    );
    assert!(!exists);
}
