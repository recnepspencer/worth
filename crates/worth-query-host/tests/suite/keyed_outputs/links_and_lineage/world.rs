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
    let ((owner, order, manifest), _) = s
        .act::<Ship, _>(Run::Fresh, who, None, |d| {
            let owner = d.insert(Account { code: 1 })?;
            let order = d.insert(Order {
                account: owner,
                mode,
                price: 50,
            })?;
            let manifest = d.insert(Manifest {
                revision: 0,
                item: None,
            })?;
            Ok((owner, order, manifest))
        })
        .and_then(Acted::executed)
        .unwrap();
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
            .act::<Ship, _>(Run::Fresh, self.s.principal(), None, |d| {
                d.set(self.order, Order::MODE, mode)
            })
            .and_then(Acted::executed)
            .map(drop)
    }
}
