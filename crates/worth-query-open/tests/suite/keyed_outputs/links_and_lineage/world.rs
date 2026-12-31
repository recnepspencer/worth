use super::*;
use worth_query_host::SnapshotRead;
pub(super) struct World {
    pub(super) home: Home<Shipping>,
    pub(super) s: Session<Shipping>,
    pub(super) owner: EntityRef<Account>,
    pub(super) order: EntityRef<Order>,
    pub(super) manifest: EntityRef<Manifest>,
}

pub(super) fn setup(disk: &RamDisk) -> World {
    setup_mode(disk, 1)
}
pub(super) fn setup_empty() -> World {
    setup_mode(&RamDisk::new(), 0)
}
fn setup_mode(disk: &RamDisk, mode: u64) -> World {
    start_with(shipping(disk), mode)
}

pub(super) fn start_with(home: Home<Shipping>, mode: u64) -> World {
    let who = principal(&home, "packer", OWNER);
    let s = home.session(who).unwrap();
    let (out, _) = s
        .act(Run::fresh(Ship::one(ShipOp::SeedWorld { mode })))
        .and_then(Acted::executed)
        .unwrap();
    let (owner, order, manifest) = (out.accounts[0], out.orders[0], out.manifests[0]);
    World {
        home,
        s,
        owner,
        order,
        manifest,
    }
}

pub(super) fn packages(s: &Session<Shipping>) -> Vec<EntityRef<Package>> {
    s.pin()
        .unwrap()
        .query(Packages)
        .unwrap()
        .rows()
        .iter()
        .map(|r| r.id().unwrap())
        .collect()
}

impl World {
    pub(super) fn mode(&self, mode: u64) -> Result<(), Error> {
        self.s
            .act(Run::fresh(Ship::one(ShipOp::SetOrderMode {
                order: self.order,
                mode,
            })))
            .and_then(Acted::executed)
            .map(drop)
    }
}
