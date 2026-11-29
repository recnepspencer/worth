//! World composition and framing against a small substitute for the physical owner.
use super::*;
use std::sync::{Arc, Mutex};
use worth_execution::{ExecutionRequest, MapKernelStop, WorkCeilingDenial};

#[derive(Debug, Clone)]
struct PhysicalRetention {
    pin: Arc<Mutex<Option<HomeRootManifest>>>,
    frontier: HomeRootManifest,
}
const PIN: PinId = PinId::from_retention_owner(41);

impl RuntimeWorldRetentionPort for PhysicalRetention {
    fn capture_and_pin_frontier(
        &self,
        _: PinSpec,
    ) -> Result<PinnedFrontierLease, RetentionPortDenial> {
        let old = self.pin.lock().unwrap().replace(self.frontier.clone());
        assert!(old.is_none(), "fixture captures exactly one frontier");
        Ok(PinnedFrontierLease::from_retention_owner(
            PIN,
            self.frontier.clone(),
            Box::new(self.clone()),
        ))
    }

    fn expire_lease(&self, pin: PinId) -> Result<LeaseTransition, RetentionPortDenial> {
        self.pinned_manifest(pin)?;
        self.release();
        Ok(LeaseTransition::new(pin, LeaseState::Expired))
    }

    fn lease_state(&self, pin: PinId) -> Option<LeaseState> {
        self.pinned_manifest(pin).ok().map(|_| LeaseState::Active)
    }

    fn read_pinned_manifest(&self, pin: PinId) -> Result<HomeRootManifest, RetentionPortDenial> {
        self.pinned_manifest(pin)
    }

    fn live_pins_after(
        &self,
        after: Option<PinId>,
        maximum: std::num::NonZeroUsize,
    ) -> Result<FrontierPinPage, RetentionPortDenial> {
        let pin = (after.is_none_or(|after| after < PIN) && self.lease_state(PIN).is_some())
            .then_some(PIN);
        let next_after = if maximum.get() == 1 { pin } else { None };
        Ok(FrontierPinPage::from_owner(
            pin.into_iter().collect(),
            next_after,
        ))
    }

    fn pinned_manifest(&self, pin: PinId) -> Result<HomeRootManifest, RetentionPortDenial> {
        assert_eq!(pin, PIN);
        FrontierPinCustody::read_pinned_manifest(self)
    }

    fn settle_drained(&self) -> Result<usize, RetentionPortDenial> {
        Ok(0)
    }
}

impl FrontierPinCustody for PhysicalRetention {
    fn read_pinned_manifest(&self) -> Result<HomeRootManifest, RetentionPortDenial> {
        self.pin
            .lock()
            .unwrap()
            .clone()
            .ok_or(RetentionPortDenial::PinNotFound)
    }

    fn release(&self) {
        self.pin.lock().unwrap().take();
    }
}

#[test]
fn owner_routes_funded_frontier_custody_and_the_manifest_round_trips() {
    let mut court = crate::court::ordinary_context::CompositeSupplyChainCourt::compile();
    let at = |position| PhysicalRootPointer::from_retention_owner(11, position);
    let manifest = HomeRootManifest::seal(
        worth_foundational::facade::HomeIncarnation::initial(),
        11,
        HomeFrontierComponents {
            native_root: at(18),
            world_root: at(12),
            signal_root: at(19),
            product_map_root: at(3),
        },
        [6; 32],
    );
    let pin_slot = Arc::new(Mutex::new(None));
    let physical = Arc::new(PhysicalRetention {
        pin: pin_slot.clone(),
        frontier: manifest.clone(),
    });
    assert!(court.world.retention_port().is_none());
    court
        .world
        .install_frontier_retention(physical.clone())
        .unwrap();
    assert_eq!(
        court.world.install_frontier_retention(physical),
        Err(RetentionPortDenial::AlreadyInstalled)
    );
    drop(court.bootstrap());
    let port = court.world.retention_port().unwrap();
    let spec = PinSpec {
        scope: PinScope::new(7),
        parent_pin: None,
        nested_drop_policy: NestedDropPolicy::RetainUntilChildrenDrain,
    };
    let stop = worth_execution::CancellationSource::new();
    stop.cancel();
    let stopped = worth_execution::SerialRequest::from_memory(
        worth_execution::SerialMemoryBudget::new(None),
        stop.token(),
        None,
    );
    assert!(matches!(
        port.capture_and_pin_frontier(&ExecutionRequest::serial(&stopped), spec),
        Err(RetentionPortDenial::RequestStopped(
            WorkCeilingDenial::Stopped(MapKernelStop::Cancelled)
        ))
    ));
    assert!(pin_slot.lock().unwrap().is_none());

    let funding = crate::test_execution_policy::serial_request();
    let request = ExecutionRequest::serial(&funding);
    let lease = port.capture_and_pin_frontier(&request, spec).unwrap();
    let pinned = port.pinned_manifest(&request, lease.pin_id()).unwrap();
    let frame = pinned.encode_with_request(&request).unwrap();
    assert_eq!(HomeRootManifest::decode(&frame), Some(manifest));
    assert_eq!(
        lease.read_pinned_manifest().unwrap().product_map_root(),
        at(3)
    );

    let (pin, _) = lease.into_catalog_pin();
    assert!(pin_slot.lock().unwrap().is_some());
    assert_eq!(
        port.expire_lease(&request, pin).unwrap().state(),
        LeaseState::Expired
    );
    assert!(pin_slot.lock().unwrap().is_none());
    court.finish();
}
