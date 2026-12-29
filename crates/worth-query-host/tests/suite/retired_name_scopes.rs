//! A name a merge retires because the other side's name won its holder is
//! disclosed where the holder stands after the merge, never where it stood
//! when the losing side named it.

use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, Rights};
use worth_exec::{issue_root_work, unbounded_budget, uncancellable_token, ExecutionRequestPolicy};
use worth_home::{ForkNote, Home, HomeConfig, MergeOptions};
use worth_id::{EntityId, HomeId, SchemaAspectId, ScopeKey, TableId};
use worth_relational::{
    AspectDecl, DurabilityPolicy, Error, NameSpec, NamingScheme, OfEntity, Resolutions, Schema,
    Side, MAIN,
};
use worth_store::{RamDisk, RamMedia};
use worth_value::{ManualClock, Timestamp};

const NODE: TableId = TableId::new(1);
const LABEL: SchemaAspectId = SchemaAspectId::new(1);
const NAMES: u32 = 1;
const OLD: ScopeKey = ScopeKey::__from_raw_storage(2);
const NEW: ScopeKey = ScopeKey::__from_raw_storage(3);

fn home() -> Home {
    let schema = Schema::builder()
        .table(NODE)
        .naming(NamingScheme::new(NAMES))
        .aspect(AspectDecl::fields(LABEL, NODE, &[FieldPolicy::Open]))
        .policy(RebacPolicy::new())
        .build()
        .unwrap();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    let config = HomeConfig::new(HomeId::from_bytes([9; 16]), clock);
    Home::open(RamMedia::new(&RamDisk::new()), schema, config)
        .unwrap()
        .0
}

/// A principal reading the rows of `scope` on `MAIN`.
fn reader(home: &Home, slot: u64, scope: ScopeKey) -> EntityId {
    let who = EntityId::new(TableId::new(90), slot, 0);
    let grant = |table, rights, target| {
        Grant::allow(
            EntityId::new(TableId::new(table), slot, 0),
            who,
            rights,
            target,
        )
    };
    home.act(MAIN, |tx| {
        tx.set_principal(who, true)?;
        let lifecycle = Rights::of(&[Ability::Enter, Ability::Commit]);
        tx.grant(&grant(94, lifecycle, GrantTarget::Branch(MAIN)))?;
        let read = Rights::of(&[Ability::Read]);
        tx.grant(&grant(91, read, GrantTarget::Scope(scope)))
    })
    .unwrap();
    who
}

fn sees(home: &Home, who: EntityId, name: [u8; 32]) -> Result<bool, Error> {
    match home.view(MAIN, who, None)?.verify_name::<OfEntity>(name) {
        Ok(_) => Ok(true),
        Err(Error::UnknownName(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

#[test]
fn a_name_retired_by_a_holder_collision_follows_its_holders_merged_scope() {
    let home = home();
    let (old, new) = (reader(&home, 1, OLD), reader(&home, 2, NEW));
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, OLD)).unwrap().0;
    let source = home
        .fork(MAIN, DurabilityPolicy::PowerLossDurable, ForkNote::None)
        .unwrap();
    let lost = home
        .act(MAIN, |tx| {
            tx.name_entity(node, &NameSpec::new(NAMES, b"target"))
        })
        .unwrap()
        .0
         .0;
    home.act(source, |tx| {
        tx.name_entity(node, &NameSpec::new(NAMES, b"source"))?;
        tx.move_scope(node, NEW)
    })
    .unwrap();
    let work = issue_root_work(
        ExecutionRequestPolicy::Serial,
        unbounded_budget(),
        uncancellable_token(),
    );
    let preview = home
        .preview_merge(MAIN, source, &Resolutions::new(), &work)
        .unwrap();
    let [collision] = preview.conflicts.as_slice() else {
        panic!("one conflict, of the holder: {:?}", preview.conflicts);
    };
    let mut options = MergeOptions::default();
    options.resolutions.choose(collision, Side::Source);
    home.merge_branch(MAIN, source, &options, None).unwrap();

    let mut read = home.begin(MAIN, None).unwrap();
    assert_eq!(read.scope_of(node).unwrap(), Some(NEW));
    assert!(!read.lineage(lost).unwrap().is_live());
    let name = lost.id().to_bytes();
    assert!(!sees(&home, old, name).unwrap(), "the holder left OLD");
    assert!(sees(&home, new, name).unwrap(), "the holder stands in NEW");
}
