use worth_query_decl::facade::{worth_query_default_build_id, WorthQuerySchema};
use worth_query_host::{facade::worth_query_application_program, HomeConfig, InstallableProgram};

#[derive(WorthQuerySchema)]
#[worth_query(schema, owner = "wrapped-config", members(Contribution))]
struct Schema;

worth_query_application_program! {
    program Program for Schema {
        identity: "wrapped-config.program",
        contribution: Contribution {
            identity: "wrapped-config.contribution",
            members: [],
            conditionals: Config {},
        },
        feature: Feature => Definition / Runtime {
            identity: "wrapped-config.feature",
        }
    }
}

impl InstallableProgram for Program {
    type Schema = Schema;
}

#[test]
fn desktop_config_defaults_the_generated_contribution_wrapper() {
    let _config = HomeConfig::<Schema, Program>::desktop_default(worth_query_default_build_id!());
}
