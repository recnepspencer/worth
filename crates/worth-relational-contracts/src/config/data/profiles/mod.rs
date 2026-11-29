mod presets;

use crate::config::data::*;

impl RelationalRuntimeConfig {
    pub fn for_profile(profile: RelationalRuntimeProfile) -> Self {
        presets::default_profile_config(profile)
    }
}

impl Default for RelationalRuntimeConfig {
    fn default() -> Self {
        Self::for_profile(RelationalRuntimeProfile::CertificationCore)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::data::RelationalDiagnosticsProfile;

    #[test]
    fn resolved_profile_configs_match_boundary_defaults() {
        for profile in [
            RelationalRuntimeProfile::CertificationCore,
            RelationalRuntimeProfile::GeometryKernel,
            RelationalRuntimeProfile::ChipSimulation,
            RelationalRuntimeProfile::AiWorkflow,
        ] {
            let config = RelationalRuntimeConfig::for_profile(profile);
            assert!(
                config.profile_boundary_matches_defaults(),
                "profile {:?} drifted from its boundary defaults",
                profile
            );
        }
    }

    #[test]
    fn overriding_diagnostics_profile_breaks_boundary_default_match() {
        let mut config =
            RelationalRuntimeConfig::for_profile(RelationalRuntimeProfile::ChipSimulation);
        config.diagnostics.profile = RelationalDiagnosticsProfile::chip_rich_certification();

        assert!(!config.profile_boundary_matches_defaults());
    }
}
