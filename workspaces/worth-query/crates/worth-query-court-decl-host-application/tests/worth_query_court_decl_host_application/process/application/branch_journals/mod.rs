mod custody_checkpoint;
mod fork_effect_scope;
mod fork_listing;

use std::{path::Path, sync::Arc};
use worth_execution::ExecutionRequest;
use worth_query_host::facade::HomeBranchJournals;
use worth_query_testkit_application_oracle::facade::{home_opening, world_home};
use worth_relational::facade::runtime::RelationalRuntimeApi;
use worth_store_application::WorldReadmittedApplicationHome;

type DirectoryHome = WorldReadmittedApplicationHome<(), (), (), (), ()>;

fn open(
    location: &Path,
    request: &ExecutionRequest<'_, '_>,
) -> (DirectoryHome, Arc<HomeBranchJournals>) {
    let definition = home_opening::request(location, RelationalRuntimeApi::builder());
    let home = world_home::open(definition, request).unwrap().home;
    let journals = HomeBranchJournals::attach(&home).unwrap();
    (home, journals)
}
