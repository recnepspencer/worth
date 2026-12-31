//! One clock world: a governed home on its own RAM disk under a clock the
//! simulator sets anywhere, an administrator, a reader who sees a sealed
//! item only through expiring grants and break-glass elevations, and a
//! writer whose write grant on the open scope expires.

use std::sync::Arc;

use worth_query_decl::{Ability, EntityId, EntityRef};
use worth_query_host::{Acted, GrantTarget, Home, Run, SnapshotRead, MAIN};
use worth_query_open::RamDisk;

use super::super::governed_home::{
    self, administrator, allow, enter, Edit, Gov, Item, SetClock, OPEN, SEALED, START,
};

pub struct World {
    pub disk: RamDisk,
    pub clock: Arc<SetClock>,
    /// `None` between a crash or close and the reopen.
    pub home: Option<Home<Gov>>,
    pub admin: EntityId,
    pub reader: EntityId,
    pub writer: EntityId,
    pub sealed: EntityRef<Item>,
    pub open: EntityRef<Item>,
}

impl World {
    pub fn create() -> Self {
        let (disk, clock) = (RamDisk::new(), Arc::new(SetClock::at(START)));
        let home = governed_home::open(&disk, &clock);
        let admin = administrator(&home, MAIN);
        let reader = governed_home::register(&home, "reader");
        let writer = governed_home::register(&home, "writer");
        for who in [reader, writer] {
            enter(&home, who, MAIN);
        }
        allow(
            &home,
            "writer reads",
            writer,
            &[Ability::Read],
            GrantTarget::Scope(OPEN),
        );
        allow(
            &home,
            "reader breaks glass",
            reader,
            &[Ability::BreakGlass],
            GrantTarget::Branch(MAIN),
        );
        let session = home.session(admin).expect("a session opens");
        let ((sealed, open), _) = session
            .act(Run::fresh(session.principal(), Edit {}), |w, _| {
                let sealed = w.in_scope(SEALED).insert(Item { amount: 7, cost: 1 })?;
                let open = w.in_scope(OPEN).insert(Item { amount: 1, cost: 1 })?;
                Ok((sealed, open))
            })
            .and_then(Acted::executed)
            .expect("the items land");
        Self {
            disk,
            clock,
            home: Some(home),
            admin,
            reader,
            writer,
            sealed,
            open,
        }
    }

    pub fn home(&self) -> &Home<Gov> {
        self.home.as_ref().expect("an open home")
    }

    /// The home's clock now, in micros.
    pub fn now(&self) -> i64 {
        self.home().clock().expect("a home clock").unix_micros()
    }

    /// Whether the reader sees the sealed item now.
    pub fn reader_sees(&self) -> bool {
        let session = self.home().session(self.reader).expect("a session opens");
        session
            .pin()
            .expect("pins")
            .exists(self.sealed)
            .expect("reads")
    }

    /// Reopens the home on its disk.
    pub fn reopen(&mut self) {
        self.home = Some(governed_home::open(&self.disk, &self.clock));
    }
}
