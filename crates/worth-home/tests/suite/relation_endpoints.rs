//! A home reopens only while every relation its edges were written under
//! still joins the same tables; a release may add others. Rights inherit
//! along an edge by its kind, asked of the table the kind leaves, so a
//! program that moves a relation to another table would no longer see the
//! denials its retained edges carry.

use std::sync::Arc;

use worth_authz::{Ability, FieldPolicy, Grant, GrantTarget, RebacPolicy, RelationKind, Rights};
use worth_home::{inspect_checkpoint, Home};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_relational::{AspectDecl, Error, RelationDecl, Schema, MAIN};
use worth_store::{BackupArchive, BackupRequest, DirectoryMode, RamDisk, RamMedia, RecoveryLimits};
use worth_value::Value;

use super::fixture::{admit, clock, config, principal, SCOPE};

const PART: TableId = TableId::new(1);
const OTHER: TableId = TableId::new(2);
const FOLDER: TableId = TableId::new(3);
const NAME: SchemaAspectId = SchemaAspectId::new(1);
/// Part -> folder; a grant on a folder covers what is filed in it.
const FILED: u32 = 1;
/// Part -> folder; carries no rights.
const CITES: u32 = 2;

type Endpoints = (u32, TableId, TableId);
const DECLARED: [Endpoints; 2] = [(FILED, PART, FOLDER), (CITES, PART, FOLDER)];

/// The same tables, aspect and policy over `relations`.
fn schema(relations: &[Endpoints]) -> Schema {
    let mut builder = Schema::builder()
        .table(PART)
        .table(OTHER)
        .table(FOLDER)
        .aspect(AspectDecl::field(NAME, PART, FieldPolicy::Open))
        .policy(RebacPolicy::new().inherit_through(RelationKind::new(FILED)));
    for &(kind, from, to) in relations {
        builder = builder.relation(RelationDecl::new(kind, from, to));
    }
    builder.build().unwrap()
}

/// A part the reader may read by its scope, filed in a folder the reader
/// is denied.
fn part_in_a_denied_folder(home: &Home) -> EntityId {
    let reader = principal(1);
    let rights = [Ability::Read, Ability::Write];
    admit(home, reader, SCOPE, &rights);
    home.act(MAIN, |tx| {
        let (part, folder) = (tx.create(PART, 0, SCOPE)?, tx.create(FOLDER, 0, SCOPE)?);
        tx.put(part, NAME, vec![Value::text("bracket")])?;
        tx.relate(FILED, part, folder)?;
        tx.relate(CITES, part, folder)?;
        tx.grant(&Grant::deny(
            EntityId::new(TableId::new(93), 1, 0),
            reader,
            Rights::of(&rights),
            GrantTarget::Entity(folder),
        ))?;
        Ok(part)
    })
    .unwrap()
    .0
}

fn denied(home: &Home, part: EntityId) -> bool {
    let view = home.view(MAIN, principal(1), None).unwrap();
    view.get(part, NAME).unwrap().is_none()
}

/// Declarations that move or drop a relation the edges were written under.
fn changed() -> [(&'static str, Vec<Endpoints>); 5] {
    let [filed, cites] = DECLARED;
    [
        ("source", vec![(FILED, OTHER, FOLDER), cites]),
        ("target", vec![(FILED, PART, OTHER), cites]),
        ("source without rights", vec![filed, (CITES, OTHER, FOLDER)]),
        (
            "kinds swapped",
            vec![(FILED, FOLDER, PART), (CITES, PART, FOLDER)],
        ),
        ("removed", vec![filed]),
    ]
}

/// Opens `disk`, holding `part`, under every changed declaration, each
/// refused, and then under its own, where the folder's denial still wins.
fn check_reopen(disk: &RamDisk, part: EntityId, from_checkpoint: bool, replays: bool) {
    let time = clock();
    let open =
        |relations: &[Endpoints]| Home::open(RamMedia::new(disk), schema(relations), config(&time));
    for (change, relations) in changed() {
        let refused = open(&relations)
            .map(|(home, _)| format!("opened, denied: {}", denied(&home, part)))
            .unwrap_err();
        assert_eq!(
            refused,
            Error::Schema("incompatible relation declarations"),
            "{change}"
        );
    }
    // The order relations are declared in is no part of the program.
    let [filed, cites] = DECLARED;
    let (home, report) = open(&[cites, filed]).unwrap();
    assert_eq!(report.from_checkpoint, from_checkpoint);
    assert_eq!(report.replayed > 0, replays);
    assert!(denied(&home, part));
}

#[test]
fn a_home_reopened_from_its_log_refuses_a_relation_moved_to_another_table() {
    let disk = RamDisk::new();
    let (home, _) = Home::open(RamMedia::new(&disk), schema(&DECLARED), config(&clock())).unwrap();
    let part = part_in_a_denied_folder(&home);
    assert!(denied(&home, part));
    drop(home);
    disk.crash();
    check_reopen(&disk, part, false, true);
}

#[test]
fn a_home_reopened_from_a_checkpoint_refuses_a_relation_moved_to_another_table() {
    let disk = RamDisk::new();
    let (home, _) = Home::open(RamMedia::new(&disk), schema(&DECLARED), config(&clock())).unwrap();
    let part = part_in_a_denied_folder(&home);
    home.checkpoint().unwrap();
    drop(home);
    disk.crash();
    check_reopen(&disk, part, true, false);
}

#[test]
fn a_backup_refuses_inspection_under_a_relation_moved_to_another_table() {
    let (home, _) = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(&DECLARED),
        config(&clock()),
    )
    .unwrap();
    part_in_a_denied_folder(&home);
    let (deployment, release) = ([2; 32], [3; 32]);
    let limits = RecoveryLimits::default();
    let media = Arc::new(RamMedia::new(&RamDisk::new()));
    let mut archive = BackupArchive::on_media(media, DirectoryMode::CreateOnly).unwrap();
    let request = BackupRequest {
        attempt: [1; 32],
        deployment,
        limits,
    };
    let receipt = home.backup(&mut archive, request, release).unwrap();
    let base = archive.verify(receipt.id, limits).unwrap();
    let inspect = |relations: &[Endpoints]| {
        let schema = schema(relations);
        inspect_checkpoint(
            &base,
            receipt.cut.home,
            deployment,
            release,
            &schema,
            limits,
        )
    };
    for (change, relations) in changed() {
        assert_eq!(
            inspect(&relations).err(),
            Some(Error::Schema("incompatible relation declarations")),
            "{change}"
        );
    }
    assert_eq!(inspect(&DECLARED).unwrap().branches, 1);
}

#[test]
fn a_release_may_add_a_relation_and_no_later_one_may_move_or_drop_it() {
    const MADE_FROM: u32 = 3;
    let [filed, cites] = DECLARED;
    let next = |from, to| vec![filed, cites, (MADE_FROM, from, to)];
    let time = clock();
    for checkpoint in [false, true] {
        let disk = RamDisk::new();
        let open = |relations: &[Endpoints]| {
            Home::open(RamMedia::new(&disk), schema(relations), config(&time)).map(|(home, _)| home)
        };
        let home = open(&DECLARED).unwrap();
        let part = part_in_a_denied_folder(&home);
        if checkpoint {
            home.checkpoint().unwrap();
        }
        drop(home);

        let home = open(&next(PART, OTHER)).unwrap();
        assert!(denied(&home, part));
        home.act(MAIN, |tx| {
            let stock = tx.create(OTHER, 0, SCOPE)?;
            tx.relate(MADE_FROM, part, stock)
        })
        .unwrap();
        if checkpoint {
            home.checkpoint().unwrap();
        }
        drop(home);
        for relations in [DECLARED.to_vec(), next(FOLDER, OTHER), next(PART, FOLDER)] {
            assert_eq!(
                open(&relations).err(),
                Some(Error::Schema("incompatible relation declarations")),
                "checkpoint {checkpoint}: {relations:?}"
            );
        }
        assert!(denied(&open(&next(PART, OTHER)).unwrap(), part));
    }
}
