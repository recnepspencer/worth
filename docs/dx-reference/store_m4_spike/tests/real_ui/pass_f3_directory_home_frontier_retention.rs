// Positive control (Family 3): a release-graph consumer acquires Directory-Home
// frontier retention (`HomeRootManifest` pins and branch leases over the Home's
// durable Store pin table) without `certification-test-authority`.
use worth_runtime_world::facade::{
    PinSpec, PinnedFrontierLease, RetentionPortDenial, RuntimeWorldRetentionPort,
};
use worth_store_application::{DurableHomeRetention, WorldReadmittedApplicationHome};

pub fn lawful_directory_home_frontier_pin(
    home: &WorldReadmittedApplicationHome<(), (), (), (), ()>,
    spec: PinSpec,
) -> Result<PinnedFrontierLease, RetentionPortDenial> {
    let retention: DurableHomeRetention = home.frontier_retention();
    retention.capture_and_pin_frontier(spec)
}

fn main() {}
