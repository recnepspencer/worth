//! One home holding an assembly, and the edits that keep it so.
mod tell;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::{Ability, EntityId, EntityRef, Rights, ScopeKey, Timestamp};
use worth_query_host::{
    Acted, BranchId, Draft, Error, Grant, GrantTarget, Home, HomeId, PinnedSnapshot, Run, Session,
    MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk};

use super::model::{self, Assembly, Reader, CONTAINERS, READERS, ROOTS, SCOPES};
use super::program::{open, Container, Edit, Inner, Member, Recipe, Root, Supplied, Works};

pub use tell::{Prices, Told};

/// Holds what every reader sees: the assemblies themselves.
const COMMON: ScopeKey = ScopeKey::__from_raw_storage(90);
const OWNED: [ScopeKey; SCOPES] = [
    ScopeKey::__from_raw_storage(91),
    ScopeKey::__from_raw_storage(92),
    ScopeKey::__from_raw_storage(93),
];
const OWNER: [Ability; 8] = [
    Ability::Read,
    Ability::ReadSensitive,
    Ability::Write,
    Ability::Delete,
    Ability::Merge,
    Ability::Enter,
    Ability::Commit,
    Ability::Fork,
];

#[derive(Default)]
struct Ids {
    containers: Vec<EntityRef<Container>>,
    roots: Vec<EntityRef<Root>>,
    members: BTreeMap<usize, EntityRef<Member>>,
    recipes: BTreeMap<usize, EntityRef<Recipe>>,
}

struct Open {
    home: Home<Works>,
    author: Session<Works>,
}

#[derive(Default)]
pub struct World {
    disk: Option<RamDisk>,
    open: Option<Open>,
    readers: Vec<EntityId>,
    feature: Option<BranchId>,
    forks: usize,
    ids: Ids,
    runs: Arc<AtomicUsize>,
}

fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(HomeId::from_bytes([7; 16]), clock, CursorKey::new([9; 32]))
        .birth_key(crate::suite::birth_key())
}

fn grant(home: &Home<Works>, label: &str, who: EntityId, rights: &[Ability], on: GrantTarget) {
    let id = worth_query_host::grant_named(label.as_bytes());
    let grant = Grant::allow(id, who, Rights::of(rights), on);
    home.govern(|tx| tx.grant(&grant))
        .map(|_| ())
        .expect("grants");
}

fn rights(reader: usize) -> &'static [Ability] {
    // As `Reader::all` has them.
    match reader {
        0 => &[Ability::Read, Ability::ReadSensitive],
        _ => &[Ability::Read],
    }
}

impl World {
    /// A home holding exactly `assembly`, its author able to read it all.
    pub fn create(assembly: &Assembly) -> Self {
        let (disk, runs) = (RamDisk::new(), Arc::default());
        let home = open(&disk, config(), &runs);
        let register = |name: &str| {
            let registered = home
                .govern(|tx| tx.set_principal(name.as_bytes(), true))
                .map(|(answer, _)| answer);
            registered.expect("registers")
        };
        let author = register("author");
        let readers: Vec<_> = (0..READERS)
            .map(|at| register(&format!("reader {at}")))
            .collect();
        grant(
            &home,
            "author@main",
            author,
            &OWNER,
            GrantTarget::Branch(MAIN),
        );
        for scope in OWNED.into_iter().chain([COMMON]) {
            let label = format!("author in {}", scope.get());
            grant(&home, &label, author, &OWNER, GrantTarget::Scope(scope));
        }
        let author = home.session(author).expect("a session");
        let mut world = Self {
            disk: Some(disk),
            open: Some(Open { home, author }),
            readers,
            runs,
            ..Self::default()
        };
        world.fill(assembly);
        world
    }

    fn fill(&mut self, assembly: &Assembly) {
        self.ids = self.write(|d| {
            let mut ids = Ids::default();
            let common = d.in_scope(COMMON);
            for label in 0..CONTAINERS {
                let label = label as u64;
                ids.containers.push(common.insert(Container { label })?);
            }
            for at in 0..ROOTS {
                let container = ids.containers[at];
                ids.roots.push(common.insert(Root { container })?);
            }
            for (&at, recipe) in &assembly.recipes {
                let row = Recipe {
                    weight: recipe.weight,
                    steps: recipe.steps,
                };
                let row = d.in_scope(OWNED[recipe.scope]).insert(row)?;
                ids.recipes.insert(at, row);
            }
            for (&at, member) in &assembly.members {
                let row = insert(d, &ids, at, member)?;
                ids.members.insert(at, row);
            }
            Ok(ids)
        });
    }

    fn at(&self) -> &Open {
        self.open.as_ref().expect("an open home")
    }

    pub fn runs(&self) -> usize {
        self.runs.load(Ordering::Relaxed)
    }

    fn write<T>(
        &self,
        mut write: impl FnMut(&mut Draft<'_, Works, Edit>) -> Result<T, Error>,
    ) -> T {
        let author = &self.at().author;
        let acted = author.act(Run::fresh(author.principal(), Edit {}), |draft, _| {
            write(draft)
        });
        acted.and_then(Acted::executed).expect("the edit lands").0
    }

    pub fn grant_all(&self, readers: &[Reader]) {
        let home = &self.at().home;
        for (at, reader) in readers.iter().enumerate() {
            let (who, label) = (self.readers[at], format!("{at}@main"));
            grant(
                home,
                &label,
                who,
                &[Ability::Enter],
                GrantTarget::Branch(MAIN),
            );
            let label = format!("{at} in common");
            grant(home, &label, who, rights(at), GrantTarget::Scope(COMMON));
            for (scope, on) in reader.scopes.iter().enumerate() {
                if *on {
                    self.regrant(at, scope, true);
                }
            }
        }
    }

    pub fn regrant(&self, reader: usize, scope: usize, on: bool) {
        let (home, target) = (&self.at().home, GrantTarget::Scope(OWNED[scope]));
        let label = format!("{reader} in {scope}");
        if on {
            grant(home, &label, self.readers[reader], rights(reader), target);
        } else {
            let id = worth_query_host::grant_named(label.as_bytes());
            home.govern(|tx| tx.revoke(target, id))
                .map(|_| ())
                .expect("revokes");
        }
    }

    pub fn fork(&mut self) {
        let Open { home, author } = self.at();
        author.branches().switch(MAIN).expect("on main");
        let name = format!("feature {}", self.forks);
        let feature = author.branches().create(&name).expect("forks");
        let on = GrantTarget::Branch(feature);
        grant(
            home,
            &format!("author@{name}"),
            author.principal(),
            &OWNER,
            on,
        );
        for (at, who) in self.readers.iter().enumerate() {
            grant(home, &format!("{at}@{name}"), *who, &[Ability::Enter], on);
        }
        self.forks += 1;
        self.feature = Some(feature);
    }

    pub fn merge(&mut self) {
        let feature = self.feature.take().expect("a feature line");
        let branches = self.at().author.branches();
        branches.switch(MAIN).expect("on main");
        let merged = branches.merge_branch(feature, None, None);
        merged.expect("lines that changed no common row merge");
    }

    pub fn reopen(mut self) -> Self {
        let Open { home, author } = self.open.take().expect("an open home");
        let author = {
            let who = author.principal();
            drop(author);
            who
        };
        home.close().expect("closes");
        drop(home);
        let disk = self.disk.as_ref().expect("a disk");
        let ran = self.runs();
        let home = open(disk, config(), &self.runs);
        assert_eq!(self.runs(), ran, "a reopen ran a callback");
        let author = home.session(author).expect("a session");
        self.open = Some(Open { home, author });
        self
    }

    /// Lands `edit` on one line, whose next label is then `next`.
    pub fn edit(&mut self, feature: bool, edit: &model::Edit, next: usize) {
        let line = if feature { self.feature } else { None };
        let branches = self.at().author.branches();
        branches.switch(line.unwrap_or(MAIN)).expect("switches");
        let ids = &self.ids;
        let inserted = self.write(|d| {
            match edit {
                model::Edit::Insert(member) => return insert(d, ids, next - 1, member).map(Some),
                model::Edit::Offset(at, to) => d.set(ids.members[at], Member::OFFSET, *to),
                model::Edit::Cost(at, to) => d.set(ids.members[at], Member::COST, *to),
                model::Edit::Move(at, to) => d.move_scope(ids.members[at], OWNED[*to]),
                model::Edit::Delete(at) => d.delete(ids.members[at]),
                model::Edit::Weight(at, to) => d.set(ids.recipes[at], Recipe::WEIGHT, *to),
                model::Edit::Steps(at, to) => d.set(ids.recipes[at], Recipe::STEPS, *to),
                model::Edit::Nest(at, to) => {
                    let member = ids.members[at];
                    for container in &ids.containers {
                        d.unrelate::<Inner>(member, *container)?;
                    }
                    to.map_or(Ok(()), |to| d.relate::<Inner>(member, ids.containers[to]))
                }
                model::Edit::Supply(at, to) => {
                    let member = ids.members[at];
                    for recipe in ids.recipes.values() {
                        d.unrelate::<Supplied>(member, *recipe)?;
                    }
                    to.map_or(Ok(()), |to| d.relate::<Supplied>(member, ids.recipes[&to]))
                }
            }?;
            Ok(None)
        });
        if let Some(inserted) = inserted {
            self.ids.members.insert(next - 1, inserted);
        }
    }

    pub fn pin(&self, reader: usize, feature: bool) -> PinnedSnapshot<Works> {
        let session = self.at().home.session(self.readers[reader]);
        let session = session.expect("a session");
        let line = if feature { self.feature } else { None };
        session
            .branches()
            .switch(line.unwrap_or(MAIN))
            .expect("switches");
        session.pin().expect("pins")
    }

    pub fn author_pin(&self) -> PinnedSnapshot<Works> {
        self.at().author.pin().expect("pins")
    }
}

fn insert(
    d: &mut Draft<'_, Works, Edit>,
    ids: &Ids,
    label: usize,
    member: &model::Member,
) -> Result<EntityRef<Member>, Error> {
    let row = d.in_scope(OWNED[member.scope]).insert(Member {
        container: ids.containers[member.container],
        label: label as u64,
        offset: member.offset,
        cost: member.cost,
    })?;
    if let Some(inner) = member.inner {
        d.relate::<Inner>(row, ids.containers[inner])?;
    }
    if let Some(recipe) = member.recipe {
        d.relate::<Supplied>(row, ids.recipes[&recipe])?;
    }
    Ok(row)
}
