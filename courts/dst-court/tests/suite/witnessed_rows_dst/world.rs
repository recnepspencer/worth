//! One home holding an assembly, and the edits that keep it so.
mod tell;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use worth_query_decl::lowering::{Action, Latest, WorthAction};
use worth_query_decl::{Ability, BoundedVec, EntityId, EntityRef, Rights, ScopeKey, Timestamp};
use worth_query_host::{
    BranchId, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, PinnedSnapshot, Session,
    MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk};

use super::model::{self, Assembly, Reader, CONTAINERS, READERS, ROOTS, SCOPES};
use super::program::{
    open, Container, DeleteMember, FillAssembly, InsertMember, Member, MemberSeed, MoveMemberScope,
    NestMember, Recipe, RecipeSeed, Root, SetMemberCost, SetMemberOffset, SetRecipeSteps,
    SetRecipeWeight, SupplyMember, Works,
};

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
        let recipes = assembly
            .recipes
            .iter()
            .map(|(&at, r)| RecipeSeed {
                id: at as u32,
                scope: r.scope as u8,
                weight: r.weight,
                steps: r.steps,
            })
            .collect();
        let members = assembly
            .members
            .iter()
            .map(|(&at, m)| MemberSeed {
                id: at as u32,
                container: m.container as u8,
                scope: m.scope as u8,
                offset: m.offset,
                cost: m.cost,
                inner: m.inner.map(|v| v as u8),
                recipe: m.recipe.map(|v| v as u32),
            })
            .collect();
        let (containers, roots, recipe_list, member_list) = self
            .at()
            .author
            .act_ephemeral(FillAssembly {
                containers_count: CONTAINERS as u8,
                roots_count: ROOTS as u8,
                recipes: BoundedVec::new(recipes).expect("recipes fit"),
                members: BoundedVec::new(members).expect("members fit"),
            })
            .expect("seed assembly");
        self.ids = Ids {
            containers,
            roots,
            recipes: recipe_list.into_iter().collect(),
            members: member_list.into_iter().collect(),
        };
    }

    fn at(&self) -> &Open {
        self.open.as_ref().expect("an open home")
    }

    pub fn runs(&self) -> usize {
        self.runs.load(Ordering::Relaxed)
    }

    fn write<A>(&self, input: A) -> A::Made
    where
        Works: worth_query_decl::lowering::Declares<Action, A>,
        A: InstalledAction<Works, Refusal = Error> + WorthAction<Basis = Latest>,
    {
        let author = &self.at().author;
        author.act(input).expect("the edit lands")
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
        match edit {
            model::Edit::Insert(member) => {
                let inserted = self.write(InsertMember {
                    scope: member.scope as u8,
                    container: ids.containers[member.container],
                    label: (next - 1) as u64,
                    offset: member.offset,
                    cost: member.cost,
                    inner: member.inner.map(|i| ids.containers[i]),
                    recipe: member.recipe.map(|r| ids.recipes[&r]),
                });
                self.ids.members.insert(next - 1, inserted);
            }
            model::Edit::Offset(at, to) => self.write(SetMemberOffset {
                member: ids.members[at],
                offset: *to,
            }),
            model::Edit::Cost(at, to) => self.write(SetMemberCost {
                member: ids.members[at],
                cost: *to,
            }),
            model::Edit::Move(at, to) => self.write(MoveMemberScope {
                member: ids.members[at],
                scope: *to as u8,
            }),
            model::Edit::Delete(at) => self.write(DeleteMember {
                member: ids.members[at],
            }),
            model::Edit::Weight(at, to) => self.write(SetRecipeWeight {
                recipe: ids.recipes[at],
                weight: *to,
            }),
            model::Edit::Steps(at, to) => self.write(SetRecipeSteps {
                recipe: ids.recipes[at],
                steps: *to,
            }),
            model::Edit::Nest(at, to) => self.write(NestMember {
                member: ids.members[at],
                all_containers: BoundedVec::new(ids.containers.clone()).expect("containers fit"),
                to: to.map(|i| ids.containers[i]),
            }),
            model::Edit::Supply(at, to) => self.write(SupplyMember {
                member: ids.members[at],
                all_recipes: BoundedVec::new(ids.recipes.values().copied().collect())
                    .expect("recipes fit"),
                to: to.map(|r| ids.recipes[&r]),
            }),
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
