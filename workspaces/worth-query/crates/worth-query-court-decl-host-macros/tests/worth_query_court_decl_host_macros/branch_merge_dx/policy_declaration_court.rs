//! A Home is not opened with a merge policy its schema cannot hold.
use worth_query_decl::facade::application_program::*;
use worth_query_host::facade::branches::{MergeDenial, MergePolicies};
use worth_query_host::facade::{WorthQueryDirectoryOpenDenial, WorthQueryHomeConfig};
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
    MergePolicies::new().monotonic_counter(ItemFacts::title())
);
program!(
    DeclaresTwice,
    "branch-merge.dx.declares-twice.v1",
    MergePolicies::new()
        .monotonic_counter(ItemFacts::on_hand())
        .monotonic_counter(ItemFacts::on_hand())
);
program!(
    Declares,
    "branch-merge.dx.declares.v1",
    MergePolicies::new().monotonic_counter(ItemFacts::on_hand())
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
        matches!(&denial, MergeDenial::PolicyDeclaredTwice { name } if name == "OnHand"),
        "{denial:?}"
    );
    assert!(!exists, "nothing of the Home is created");
}

#[test]
fn policies_the_schema_holds_open_a_home() {
    let opened =
        Home::<Declares>::open_memory(config::<Declares>(&WorthQueryAdmissionClock::system(), 0));
    assert!(opened.is_ok(), "{:?}", opened.err());
}
