//! The merge gate decides once, from a branch's protection and sharing,
//! whether a merge into it is governed: a named actor is always judged by
//! the ReBAC gate — on an up-to-date, a fast-forward and a three-way merge
//! alike — and only an actorless merge into an ungoverned branch skips it.
//! A merge preview meets the laws the merge itself meets, and reports each
//! as a conflict where the merge refuses.

mod unprotect;

use worth_authz::{Ability, BranchProtection, FieldPolicy, Grant, GrantTarget, Rights};
use worth_home::{ForkNote, Home, MergeOptions, MergePreview};
use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, TableId};
use worth_relational::{
    AspectDecl, ConflictKind, DurabilityPolicy, Error, RelationDecl, Resolutions, Schema, Sharing,
    Tx, UniqueDecl, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;
use worth_value::{DeleteRule, GraphBreach, GraphLaw};

use super::unbounded_work;
use cad_graph_court::{clock, config, SCOPE};

const ITEM: TableId = TableId::new(71);
/// `[name: Text]`; unique.
const NAME: SchemaAspectId = SchemaAspectId::new(71);
/// Item -> item; acyclic.
const PARENT: u32 = 71;
/// An active principal holding no grant at all.
const STRANGER: EntityId = EntityId::new(TableId::new(99), 51, 0);
/// An active principal holding every right a merge into `MAIN` needs.
const MERGER: EntityId = EntityId::new(TableId::new(99), 52, 0);

fn gate_schema() -> Schema {
    Schema::builder()
        .table(ITEM)
        .aspect(AspectDecl::fields(NAME, ITEM, &[FieldPolicy::Open]))
        .relation(RelationDecl::new(PARENT, ITEM, ITEM).laws(&[
            GraphLaw::NoSelfEdge,
            GraphLaw::OnDelete(DeleteRule::Detach),
            GraphLaw::Acyclic,
        ]))
        .unique(UniqueDecl::new(NAME, 0))
        .build()
        .expect("the gate schema is valid")
}

fn open(disk: &RamDisk) -> Home {
    Home::open(RamMedia::new(disk), gate_schema(), config(&clock()))
        .expect("the gate home opens")
        .0
}

/// A home whose `MAIN` was never shared nor protected, with the stranger
/// and the merger active. The merger may enter and merge into `MAIN` (each
/// fork inherits that grant for itself) and read and write the rows of
/// `SCOPE`.
fn gate_home(disk: &RamDisk) -> Home {
    let home = open(disk);
    home.act(MAIN, |tx| {
        tx.set_principal(STRANGER, true)?;
        tx.set_principal(MERGER, true)?;
        let grants = [
            (
                1,
                &[Ability::Enter, Ability::Merge][..],
                GrantTarget::Branch(MAIN),
            ),
            (
                2,
                &[Ability::Read, Ability::Write][..],
                GrantTarget::Scope(SCOPE),
            ),
        ];
        for (slot, abilities, target) in grants {
            let id = EntityId::new(TableId::new(98), slot, 0);
            tx.grant(&Grant::allow(id, MERGER, Rights::of(abilities), target))?;
        }
        Ok(())
    })
    .unwrap();
    home
}

fn item_in(tx: &mut Tx, name: &str) -> Result<EntityId, Error> {
    let item = tx.create(ITEM, 0, SCOPE)?;
    tx.put(item, NAME, vec![Value::text(name)])?;
    Ok(item)
}

fn item(home: &Home, branch: BranchId, name: &str) -> EntityId {
    home.act(branch, |tx| item_in(tx, name)).unwrap().0
}

fn head(home: &Home) -> CommitId {
    home.branch(MAIN).unwrap().head()
}

/// How a merge of a fork back into `MAIN` lands.
#[derive(Clone, Copy, Debug)]
enum Path {
    UpToDate,
    FastForward,
    ThreeWay,
}

const PATHS: [Path; 3] = [Path::UpToDate, Path::FastForward, Path::ThreeWay];

/// A fork of `MAIN` whose merge back takes `path`; names are unique per fork.
fn fork_for(home: &Home, path: Path) -> BranchId {
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let id = fork.get();
    match path {
        Path::UpToDate => {}
        Path::FastForward => {
            item(home, fork, &format!("theirs {id}"));
        }
        Path::ThreeWay => {
            item(home, fork, &format!("theirs {id}"));
            item(home, MAIN, &format!("ours {id}"));
        }
    }
    fork
}

fn as_actor(actor: Option<EntityId>) -> MergeOptions<'static> {
    MergeOptions {
        actor,
        ..MergeOptions::default()
    }
}

/// Merges a fresh fork into `MAIN` along `path` as `actor`.
fn merge_along(home: &Home, path: Path, actor: Option<EntityId>) -> Result<(), Error> {
    let fork = fork_for(home, path);
    home.merge_branch(MAIN, fork, &as_actor(actor), None)
        .map(|_| ())
}

#[test]
fn a_stranger_cannot_merge_into_a_never_shared_private_main_on_any_path() {
    let home = gate_home(&RamDisk::new());
    for path in PATHS {
        let fork = fork_for(&home, path);
        let before = head(&home);
        let refused = home.merge_branch(MAIN, fork, &as_actor(Some(STRANGER)), None);
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "a named stranger merged along {path:?}: {refused:?}"
        );
        assert_eq!(head(&home), before, "a refused {path:?} merge moved MAIN");
    }
}

#[test]
fn a_granted_actor_merges_into_a_private_main_on_every_path() {
    let home = gate_home(&RamDisk::new());
    for path in PATHS {
        merge_along(&home, path, Some(MERGER))
            .unwrap_or_else(|error| panic!("the merger was refused along {path:?}: {error:?}"));
    }
}

#[test]
fn an_actorless_system_merge_into_an_ungoverned_branch_lands_on_every_path() {
    let home = gate_home(&RamDisk::new());
    for path in PATHS {
        merge_along(&home, path, None)
            .unwrap_or_else(|error| panic!("a system merge was refused along {path:?}: {error:?}"));
    }
}

fn conflict_kinds(preview: &MergePreview) -> Vec<ConflictKind> {
    preview
        .conflicts
        .iter()
        .map(|conflict| conflict.kind())
        .collect()
}

#[test]
fn a_cycle_closed_across_branches_previews_as_one_law_conflict_and_refuses_the_merge() {
    let home = gate_home(&RamDisk::new());
    let (a, b) = home
        .act(MAIN, |tx| Ok((item_in(tx, "a")?, item_in(tx, "b")?)))
        .unwrap()
        .0;
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    home.act(MAIN, |tx| tx.relate(PARENT, a, b)).unwrap();
    home.act(fork, |tx| tx.relate(PARENT, b, a)).unwrap();

    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(conflict_kinds(&preview), [ConflictKind::Law]);
    let at = preview.conflicts.first().map(|conflict| conflict.entity());
    assert!(
        at == Some(a) || at == Some(b),
        "the law conflict names {at:?}"
    );

    let before = head(&home);
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphBreach::Acyclicity,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(head(&home), before, "a refused merge moved MAIN");
}

#[test]
fn preview_and_merge_agree_on_a_unique_value_both_branches_take() {
    let home = gate_home(&RamDisk::new());
    let fork = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    item(&home, MAIN, "taken");
    item(&home, fork, "taken");

    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(conflict_kinds(&preview), [ConflictKind::Law]);

    let before = head(&home);
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(
        matches!(
            refused,
            Err(Error::Law {
                law: GraphBreach::Uniqueness,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(head(&home), before, "a refused merge moved MAIN");
}

#[test]
fn a_merge_the_preview_finds_clean_lands() {
    let home = gate_home(&RamDisk::new());
    let fork = fork_for(&home, Path::ThreeWay);
    let preview = home
        .preview_merge(MAIN, fork, &Resolutions::new(), &unbounded_work())
        .unwrap();
    assert_eq!(conflict_kinds(&preview), []);
    home.merge_branch(MAIN, fork, &MergeOptions::default(), None)
        .unwrap();
}

#[test]
fn an_actorless_merge_into_a_governed_branch_is_refused() {
    // Shared yet open, and private yet carrying the protection its fork
    // source had: each is governed, so a merge into it names an actor.
    let home = gate_home(&RamDisk::new());
    home.set_sharing(MAIN, Sharing::Shared(BranchProtection::open()), None)
        .unwrap();
    let fork = fork_for(&home, Path::ThreeWay);
    let before = head(&home);
    let refused = home.merge_branch(MAIN, fork, &MergeOptions::default(), None);
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(head(&home), before);

    let guarded = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let protection = BranchProtection::open().forbid_delete();
    home.set_sharing(guarded, Sharing::Shared(protection), None)
        .unwrap();
    let inheritor = home
        .fork(guarded, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    assert_eq!(home.branch(inheritor).unwrap().sharing(), Sharing::Private);
    assert_eq!(home.protection(inheritor).unwrap(), protection);
    let source = home
        .fork(
            inheritor,
            DurabilityPolicy::PowerLossDurable,
            ForkNote::None,
        )
        .unwrap();
    item(&home, source, "into the inheritor");
    let refused = home.merge_branch(inheritor, source, &MergeOptions::default(), None);
    assert!(refused.is_err(), "{refused:?}");
}
