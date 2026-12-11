//! The governance program certified: an administrator inserts, edits and
//! deletes open items, steps the clock through every pace's window and
//! denies the reader the open rows and lifts the denial again; the hidden
//! twin also writes sealed items the reader holds no right on. The reader
//! keeps the items query live, folding its amounts.

use std::sync::Arc;
use std::time::Duration;

use dst_court::{Matrix, Rng};
use worth_query_decl::EntityRef;
use worth_query_host::{
    Ability, Acted, Disclosed, EntityId, GrantTarget, Home, RamDisk, Run, Session, MAIN,
};

use super::super::governed_home::{
    self, administrator, allow, deny, Edit, Gov, Item, Items, SetClock, LIFECYCLE, OPEN, SEALED,
    START,
};
use super::super::matrix_run::run_matrix;
use super::{certify, e, Certifiable, Judge, Lens};

pub const MATRIX: Matrix = Matrix::new("certified_governed", 8, 60);

#[test]
fn the_governance_program_certifies() {
    run_matrix(&MATRIX, certify::<Governed>);
}

struct Governed {
    clock: Arc<SetClock>,
    home: Home<Gov>,
    admin: Session<Gov>,
    reader: Session<Gov>,
    /// The open items, in the order they were inserted.
    items: Vec<EntityRef<Item>>,
    sealed: Vec<EntityRef<Item>>,
    /// The reader's denial in force, by the number naming it.
    denied: Option<u32>,
    denials: u32,
}

impl Governed {
    fn write<R>(
        &self,
        write: impl FnMut(
            &mut worth_query_host::Draft<'_, Gov, Edit>,
        ) -> Result<R, worth_query_host::Error>,
    ) -> R {
        self.admin
            .act::<Edit, _>(Run::Fresh, self.admin.principal(), None, write)
            .and_then(Acted::executed)
            .expect("the administrator's write lands")
            .0
    }

    fn reader_id(&self) -> EntityId {
        self.reader.principal()
    }

    /// Denies the reader the open rows, or lifts the denial in force.
    fn toggle_denial(&mut self) -> String {
        let governance = self.home.governance();
        match self.denied.take() {
            Some(n) => {
                let id = governance.grant_id(format!("reader denied {n}").as_bytes());
                governance
                    .revoke(GrantTarget::Scope(OPEN), id)
                    .expect("lifts the denial");
                format!("lift denial {n}")
            }
            None => {
                self.denials += 1;
                let label = format!("reader denied {}", self.denials);
                let target = GrantTarget::Scope(OPEN);
                deny(
                    &self.home,
                    &label,
                    self.reader_id(),
                    &[Ability::Read],
                    target,
                );
                self.denied = Some(self.denials);
                format!("deny {}", self.denials)
            }
        }
    }
}

impl Certifiable for Governed {
    type Program = Gov;

    fn create() -> Self {
        let clock = Arc::new(SetClock::at(START));
        let home = governed_home::open(&RamDisk::new(), &clock);
        let admin = administrator(&home, MAIN);
        let reader = governed_home::register(&home, "reader");
        allow(
            &home,
            "reader open",
            reader,
            &[Ability::Read],
            GrantTarget::Scope(OPEN),
        );
        allow(
            &home,
            "reader main",
            reader,
            LIFECYCLE,
            GrantTarget::Branch(MAIN),
        );
        Self {
            admin: home.session(admin).expect("a session opens"),
            reader: home.session(reader).expect("a session opens"),
            clock,
            home,
            items: Vec::new(),
            sealed: Vec::new(),
            denied: None,
            denials: 0,
        }
    }

    fn home(&self) -> &Home<Gov> {
        &self.home
    }

    fn reader(&self) -> &Session<Gov> {
        &self.reader
    }

    fn lenses(reader: &Session<Gov>) -> Result<Vec<Box<dyn Judge<Gov>>>, String> {
        Ok(vec![Box::new(Lens::open(
            reader,
            || Items,
            Some(Item::AMOUNT.unplaced()),
        )?)])
    }

    fn step(&mut self, rng: &mut Rng, hidden: bool) -> String {
        let (amount, cost) = (rng.range(0, 50) as i64, rng.range(1, 9) as i64);
        // Drawn alike in both twins, written only in the hidden one.
        let (secret, touched) = (rng.range(0, 50) as i64, rng.next_u64());
        let said = match rng.weighted(&[4, 4, 1, 3, 1]) {
            0 => {
                let item = self.write(|w| w.in_scope(OPEN).insert(Item { amount, cost }));
                self.items.push(item);
                format!("insert {amount}")
            }
            1 if !self.items.is_empty() => {
                let item = self.items[rng.index(self.items.len())];
                self.write(|w| w.set(item, Item::AMOUNT, amount));
                format!("set {amount}")
            }
            2 if !self.items.is_empty() => {
                let item = self.items.remove(rng.index(self.items.len()));
                self.write(|w| w.delete(item));
                "delete".to_owned()
            }
            3 => {
                let micros = rng.range(100_000, 3_000_000);
                self.clock.forward(Duration::from_micros(micros));
                format!("clock +{micros}us")
            }
            4 => self.toggle_denial(),
            _ => "idle".to_owned(),
        };
        if hidden {
            let sealed = match (touched % 2, self.sealed.len()) {
                (0, _) | (_, 0) => {
                    let item = || Item {
                        amount: secret,
                        cost,
                    };
                    let sealed = self.write(|w| w.in_scope(SEALED).insert(item()));
                    self.sealed.push(sealed);
                    return said;
                }
                (_, held) => self.sealed[(touched as usize / 2) % held],
            };
            self.write(|w| w.set(sealed, Item::AMOUNT, secret));
        }
        said
    }

    fn observe(&self) -> Result<String, String> {
        let pin = self.reader.pin().map_err(e)?;
        let mut page: Vec<_> = (pin.query(Items).map_err(e)?.rows().iter())
            .map(|row| {
                let amount = row.value(Item::AMOUNT).ok().and_then(Disclosed::present);
                let cost = row
                    .value(Item::COST)
                    .map(Disclosed::present)
                    .map_err(|e| e.spec().code);
                (amount, cost)
            })
            .collect();
        // Rows of equal amount are ordered by the ids each twin minted.
        page.sort();
        let exists = (self.items.iter())
            .map(|item| pin.exists(*item).map_err(e))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(format!("page {page:?} exists {exists:?}"))
    }
}
