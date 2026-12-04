pub(crate) use worth_runtime_world::facade::*;
pub(crate) fn court() -> RuntimeWorldBudgets {
    limited(512, 1024)
}
pub(crate) fn limited(history: u64, pins: u64) -> RuntimeWorldBudgets {
    with_observation_capacity(history, pins, 512)
}

pub(crate) fn with_observation_capacity(
    history: u64,
    pins: u64,
    observations: u64,
) -> RuntimeWorldBudgets {
    with_history_capacity(history, 16 * 1024 * 1024, pins, observations)
}

pub(crate) fn with_history_capacity(
    history: u64,
    metadata_bytes: u64,
    pins: u64,
    observations: u64,
) -> RuntimeWorldBudgets {
    RuntimeWorldBudgets::install(RuntimeWorldBudgetInstallation {
        branches: RuntimeWorldBranchBudgetInstallation {
            live_product_branches: 128,
        },
        history: RuntimeWorldHistoryBudgetInstallation {
            retained_composite_commits: history,
            history_metadata_bytes: metadata_bytes,
        },
        observations: RuntimeWorldObservationBudgetInstallation {
            active_observations: observations,
        },
        publication: RuntimeWorldPublicationBudgetInstallation {
            active_publication_attempts: 128,
        },
        recovery: RuntimeWorldRecoveryBudgetInstallation {
            retained_product_unpublished_records: 128,
            retained_partial_metadata_bytes: 16 * 1024 * 1024,
        },
        retention: RuntimeWorldRetentionBudgetInstallation {
            unique_exact_component_pins: pins,
            // Each prepared attempt reserves two exact-owner acquisitions.
            in_flight_pin_acquisition_reservations: 256,
        },
        custody: RuntimeWorldCustodyBudgetInstallation {
            owner_created_component_custody_records: 256,
        },
    })
    .unwrap()
}
