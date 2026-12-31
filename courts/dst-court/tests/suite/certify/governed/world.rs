//! The certified governance world: a home of the governance program on its
//! own RAM disk under a settable clock, closed and opened cold again on
//! that disk; its administrator, its reader and the keeper writing what
//! the reader may not observe, the feature branch the administrator
//! merges back and the review branch the reader only previews merging.
//! Grants are installed through the home's own governance plane, never
//! forged.

use std::sync::Arc;

use worth_query_decl::lowering::{Action, Latest, WorthAction};
use worth_query_decl::{Ability, EntityId, EntityRef};
use worth_query_host::{
    Acted, BranchId, DurabilityPolicy, EntityName, Error, ForkGrantCeiling, GrantTarget, Home,
    InstalledAction, Run, Session, MAIN,
};
use worth_query_open::RamDisk;

use super::super::super::governed_home::{
    self, administer, administrator, allow, deny, enter, register, Account, Chain, Gov,
    InsertAccount, SetClock, OPEN, READONLY, ROWS, SEALED, START,
};

/// What the world named once and keeps across every reopen.
#[derive(Clone, Copy)]
pub struct Ids {
    pub admin: EntityId,
    pub reader: EntityId,
    pub keeper: EntityId,
    pub feature: BranchId,
    /// A branch the reader previews merging and nobody merges.
    pub review: BranchId,
    /// The account whose debits share a ceiling.
    pub account: EntityRef<Account>,
    pub chain: (EntityRef<Chain>, EntityName),
}

/// The home as opened, and a session of each principal on it.
struct Open {
    home: Home<Gov>,
    admin: Session<Gov>,
    /// The administrator on the feature branch.
    feature: Session<Gov>,
    /// The administrator and the keeper on the review branch.
    review: [Session<Gov>; 2],
    reader: Session<Gov>,
    keeper: Session<Gov>,
}

pub struct World {
    disk: RamDisk,
    pub clock: Arc<SetClock>,
    pub ids: Ids,
    open: Option<Open>,
    /// The reader's denial in force, by the number naming it.
    denied: Option<u32>,
    denials: u32,
}

impl World {
    pub fn create() -> Self {
        let (disk, clock) = (RamDisk::new(), Arc::new(SetClock::at(START)));
        let home = governed_home::open(&disk, &clock);
        let admin = administrator(&home, MAIN);
        let (reader, keeper) = (register(&home, "reader"), register(&home, "keeper"));
        let rows = GrantTarget::Scope(OPEN);
        let read = &[Ability::Read, Ability::ReadSensitive];
        allow(&home, "reader open", reader, read, rows);
        allow(
            &home,
            "reader chains",
            reader,
            read,
            GrantTarget::Scope(READONLY),
        );
        let main = &[Ability::Enter, Ability::Approve];
        allow(
            &home,
            "reader main",
            reader,
            main,
            GrantTarget::Branch(MAIN),
        );
        allow(&home, "keeper", keeper, ROWS, GrantTarget::Scope(SEALED));
        enter(&home, keeper, MAIN);
        let session = home.session(admin).expect("a session opens");
        let account =
            write(&session, InsertAccount { scope: 0, label: 0 }).expect("the account lands");
        let chain = super::chains::seed(&session);
        let [feature, review] = ["feature", "review"].map(|name| {
            let durable = DurabilityPolicy::PowerLossDurable;
            let branch = (session.branches())
                .fork(name, durable, ForkGrantCeiling::inherit_all())
                .expect("the branch forks");
            administer(&home, admin, branch);
            let label = format!("reader {name}");
            allow(
                &home,
                &label,
                reader,
                &[Ability::Enter],
                GrantTarget::Branch(branch),
            );
            branch
        });
        enter(&home, keeper, review);
        drop(session);
        let ids = Ids {
            admin,
            reader,
            keeper,
            feature,
            review,
            account,
            chain,
        };
        Self {
            open: Some(Open::on(home, ids)),
            disk,
            clock,
            ids,
            denied: None,
            denials: 0,
        }
    }

    /// Closes the home, every session first, and opens it cold again.
    pub fn reopen(&mut self) {
        if let Some(open) = self.open.take() {
            let Open {
                home,
                admin,
                feature,
                review,
                reader,
                keeper,
            } = open;
            drop((admin, feature, review, reader, keeper));
            home.close().expect("the home closes");
        }
        let home = governed_home::open(&self.disk, &self.clock);
        self.open = Some(Open::on(home, self.ids));
    }

    fn open(&self) -> &Open {
        self.open.as_ref().expect("the home is open")
    }

    pub fn home(&self) -> &Home<Gov> {
        &self.open().home
    }

    pub fn admin(&self) -> &Session<Gov> {
        &self.open().admin
    }

    pub fn feature(&self) -> &Session<Gov> {
        &self.open().feature
    }

    /// The administrator's session on the review branch, or the keeper's.
    pub fn review(&self, keeper: bool) -> &Session<Gov> {
        &self.open().review[usize::from(keeper)]
    }

    pub fn reader(&self) -> &Session<Gov> {
        &self.open().reader
    }

    pub fn keeper(&self) -> &Session<Gov> {
        &self.open().keeper
    }

    /// Denies the reader the open rows, or by turns only their sensitive
    /// fields, or lifts the denial in force.
    pub fn toggle_denial(&mut self) -> String {
        let reader = self.ids.reader;
        match self.denied.take() {
            Some(n) => {
                let id = worth_query_host::grant_named(format!("reader denied {n}").as_bytes());
                self.home()
                    .govern(|tx| tx.revoke(GrantTarget::Scope(OPEN), id))
                    .map(|_| ())
                    .expect("lifts the denial");
                format!("lift denial {n}")
            }
            None => {
                let n = self.denials + 1;
                let label = format!("reader denied {n}");
                let open = GrantTarget::Scope(OPEN);
                let denied = match n % 2 {
                    0 => Ability::ReadSensitive,
                    _ => Ability::Read,
                };
                deny(self.home(), &label, reader, &[denied], open);
                (self.denials, self.denied) = (n, Some(n));
                format!("deny {n}")
            }
        }
    }
}

impl Open {
    fn on(home: Home<Gov>, ids: Ids) -> Self {
        let session = |who| home.session(who).expect("a session opens");
        let on = |who, branch| {
            let session = session(who);
            (session.branches().switch(branch)).expect("switches");
            session
        };
        Self {
            feature: on(ids.admin, ids.feature),
            review: [on(ids.admin, ids.review), on(ids.keeper, ids.review)],
            admin: session(ids.admin),
            reader: session(ids.reader),
            keeper: session(ids.keeper),
            home,
        }
    }
}

/// `session`'s own write by a declared action: what it made, or its
/// refusal's code.
pub fn write<A>(session: &Session<Gov>, input: A) -> Result<A::Output, &'static str>
where
    Gov: worth_query_decl::lowering::Declares<Action, A>,
    A: InstalledAction<Gov, Refusal = Error> + WorthAction<Basis = Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(made, _)| made)
        .map_err(|refused| refused.spec().code)
}

/// How an attempt of `class` the home must refuse answered: its refusal's
/// code; an attempt that landed breaks Refusal Cleanliness.
pub fn code<R>(class: &str, attempted: Result<R, &'static str>) -> Result<String, String> {
    match attempted {
        Ok(_) => Err(format!(
            "refusal cleanliness: {class} landed instead of being refused"
        )),
        Err(code) => Ok(format!("{class}: {code}")),
    }
}

/// The reader's preview of merging `source` into the main line, entity ids
/// aside: its conflicts, what it would land and how ready it is. Whether
/// it fast-forwards, or is up to date, is a fact of the commit graph, whose
/// heads twins mint apart, so it is left out with the plan's digest.
pub fn preview(reader: &Session<Gov>, source: BranchId) -> String {
    use worth_query_ops::OpsReadExt;
    let before = match reader.pin() {
        Ok(pin) => pin,
        Err(refused) => return format!("refused {}", refused.spec().code),
    };
    let review = match reader
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
    {
        Ok(review) => review,
        Err(refused) => return format!("refused {}", refused.spec().code),
    };
    let sorted = |mut lines: Vec<String>| {
        lines.sort();
        lines
    };
    let fields = (review.conflicts().iter())
        .filter_map(|c| match c {
            worth_query_host::Conflict::Field { row, field, .. } => Some(format!("{row}.{field}")),
            _ => None,
        })
        .collect();
    let candidate = review.with_candidate(|p| {
        let rows = p.diff_from(&before)?;
        let edges = p.edge_diff_from(&before)?;
        Ok((
            sorted(
                rows.iter()
                    .map(|c| format!("{} {:?}", c.row, c.kind))
                    .collect(),
            ),
            sorted(
                edges
                    .iter()
                    .map(|e| format!("{} {:?}", e.relation, e.kind))
                    .collect(),
            ),
        ))
    });
    let (landed, edges) = match candidate {
        Ok((r, e)) => (Some(r), Some(e)),
        Err(_) => (None, None),
    };
    format!(
        "conflicts {} {:?} landed {landed:?} {edges:?} readiness {:?}",
        review.conflicts().len(),
        sorted(fields),
        review.readiness()
    )
}
