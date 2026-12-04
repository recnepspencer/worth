//! Report independently observed owner progress from cold Directory opens.
use super::*;

pub(super) struct Predecessor {
    pub(super) signal_generation: u64,
    native_schema: [u8; 32],
}

impl Predecessor {
    pub(super) fn observe(fixture: &WorldHomeFixture, selected: &ProductBranchObservation) -> Self {
        Self {
            signal_generation: fixture.authored_signal_generation(),
            native_schema: selected_native_schema(selected),
        }
    }

    pub(super) fn cold_cut(
        &self,
        fixture: &WorldHomeFixture,
        claim: &WorldRecoveredUnpublishedEffects,
    ) -> serde_json::Value {
        let selected = fixture
            .home
            .world()
            .observation_port()
            .observe_root_product_branch()
            .unwrap();
        self.observed(fixture, &selected, claim.native_receipt().is_some())
    }

    pub(super) fn record(
        &self,
        cut: InterruptedAfter,
        cold: serde_json::Value,
        fixture: &WorldHomeFixture,
        selected: &ProductBranchObservation,
    ) {
        let Some(directory) = std::env::var_os("WORTH_SIGNAL_TRANSITION_ITF_DIR") else {
            return;
        };
        let cut = match cut {
            InterruptedAfter::SignalPlan => "plan",
            InterruptedAfter::Native => "native",
            InterruptedAfter::Signal => "signal",
        };
        let finished = self.observed(
            fixture,
            selected,
            selected_native_schema(selected) != self.native_schema,
        );
        let trace = serde_json::json!({
            "#meta": { "format": "ITF" },
            "vars": ["native", "signal", "world"],
            "states": [cold, finished],
        });
        std::fs::write(
            std::path::PathBuf::from(directory).join(format!("{cut}.itf.json")),
            serde_json::to_vec(&trace).unwrap(),
        )
        .unwrap();
    }

    fn observed(
        &self,
        fixture: &WorldHomeFixture,
        selected: &ProductBranchObservation,
        native: bool,
    ) -> serde_json::Value {
        serde_json::json!({
            "native": native,
            "signal": fixture.authored_signal_generation() - self.signal_generation,
            "world": selected.reference_generation().get(),
        })
    }
}

fn selected_native_schema(selected: &ProductBranchObservation) -> [u8; 32] {
    selected
        .basis()
        .relational_basis()
        .root_read()
        .schema_authority()
        .authority_digest()
}
