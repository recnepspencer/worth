//! A durable home record may seal a secret. It is stored whole like any
//! home record, so no undo, reopen or restore rewinds it, and it discloses
//! like a branch row's secret: withheld from a reader who may not reveal
//! it, so sealed and unset look alike, and as its envelope to one who may.
//! An action that reads it must be able to reveal it.

use worth_query_decl::lowering::TableId;
use worth_query_decl::{
    lowering::DisclosedField, lowering::SecretEnvelope, worth_program, Ability, BoundedString,
    BranchAuthorization, EntityId, EntityRef, RebacPolicy, WorthEntity, WorthRecord,
};
use worth_query_host::{Acted, Draft, Error, Home, HomeId, KmsScope, Run, Session, SnapshotRead};
use worth_query_open::{
    CursorKey, HomeConfig, LocalKmsProvider, RamDisk, RamMedia, RecoveryLimits,
};
use worth_query_ops::OpsSessionExt;
use worth_query_ops::{BackupArchive, BackupRequest};
use worth_value::{reveal_secret, seal_secret, MasterKey, SecretBinding, SecretInput};

use super::directory_open::in_directory;
use super::fixture::{clock, principal, HOME};

#[derive(Clone, Debug, WorthRecord)]
#[worth(name = "vault.locker", key(name))]
pub struct Locker {
    pub name: BoundedString<8>,
    pub combination: SecretEnvelope,
}

/// A branch row, which undo rewinds.
#[derive(WorthEntity)]
#[worth(name = "vault.note")]
pub struct Note {
    pub text: BoundedString<16>,
}

#[worth_query_host::action(name = "vault.put_locker", writes(Locker))]
pub fn put_locker(
    w: &mut Draft<'_, Vaults, PutLocker>,
    name: BoundedString<8>,
    combination: SecretEnvelope,
) -> Result<(), Error> {
    w.put_record(Locker { name, combination })
}

#[worth_query_host::action(name = "vault.read_locker", reads(Locker), writes(Note))]
pub fn read_locker(
    w: &mut Draft<'_, Vaults, ReadLocker>,
    name: BoundedString<8>,
) -> Result<Option<Locker>, Error> {
    w.record::<Locker>(&name)
}

#[worth_query_host::action(name = "vault.reseal_locker", writes(Locker))]
pub fn reseal_locker(
    w: &mut Draft<'_, Vaults, ResealLocker>,
    name: BoundedString<8>,
    next: SecretEnvelope,
) -> Result<(), Error> {
    let mut stored = w.record::<Locker>(&name)?.expect("stored");
    stored.combination = next;
    w.put_record(stored)
}

#[worth_query_host::action(name = "vault.put_locker_and_note", writes(Locker, Note))]
pub fn put_locker_and_note(
    w: &mut Draft<'_, Vaults, PutLockerAndNote>,
    name: BoundedString<8>,
    combination: SecretEnvelope,
    note_text: BoundedString<16>,
) -> Result<EntityRef<Note>, Error> {
    w.put_record(Locker { name, combination })?;
    w.insert(Note { text: note_text })
}

worth_program! {
    pub struct Vaults;
    name: "vault.core",
    version: 1,



    declare: [Note, PutLocker, ReadLocker, ResealLocker, PutLockerAndNote, Locker],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const KEEPER: &[Ability] = &[
    Ability::Enter,
    Ability::Commit,
    Ability::Read,
    Ability::Write,
    Ability::Reveal,
];
const CLERK: &[Ability] = &[
    Ability::Enter,
    Ability::Commit,
    Ability::Read,
    Ability::Write,
];

fn config(id: HomeId) -> HomeConfig {
    HomeConfig::new(id, clock(), CursorKey::new([7; 32]))
}

fn open(disk: &RamDisk) -> Home<Vaults> {
    worth_query_open::HomeBuilder::<Vaults>::new(RamMedia::new(disk), config(HOME))
        .open()
        .unwrap()
        .0
}

fn member(home: &Home<Vaults>, name: &str, rights: &[Ability]) -> Session<Vaults> {
    home.session(principal(home, name, rights)).unwrap()
}

/// Runs `with` under the one custody every combination is sealed in.
fn custody<T>(with: impl FnOnce(&LocalKmsProvider, SecretBinding<'_>) -> T) -> T {
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([9; 32]));
    let scope = KmsScope::new("vault.locker").unwrap();
    with(
        &kms,
        SecretBinding {
            home: HOME,
            entity: EntityId::new(TableId::new(0), 0, 0),
            aspect: "vault.locker",
            field: "combination",
            scope: &scope,
        },
    )
}

fn sealed(combination: u32) -> SecretEnvelope {
    custody(|kms, at| seal_secret(kms, at, &SecretInput::new(&combination).unwrap()).unwrap())
}

fn opened(envelope: &SecretEnvelope) -> u32 {
    custody(|kms, at| *reveal_secret::<u32>(kms, at, envelope).unwrap().expose())
}

fn key() -> BoundedString<8> {
    BoundedString::new("front").unwrap()
}

fn store(keeper: &Session<Vaults>, combination: u32) {
    let combination = sealed(combination);
    keeper
        .act(Run::fresh(PutLocker {
            name: key(),
            combination,
        }))
        .and_then(Acted::executed)
        .unwrap();
}

/// The combination as `reader` sees it: `Some` only when it may reveal it.
fn seen(reader: &Session<Vaults>) -> Option<u32> {
    let record = reader.record::<Locker>(&key()).unwrap().expect("stored");
    match record.field(Locker::COMBINATION) {
        Some(DisclosedField::Revealable(envelope)) => Some(opened(envelope)),
        Some(DisclosedField::Withheld) => {
            let refused = record.decode();
            assert!(
                matches!(
                    refused,
                    Err(ref __e) if __e.code() == "HOST_WITHHELD"),
                "{refused:?}"
            );
            None
        }
        other => panic!("a sealed field is revealable or withheld, never {other:?}"),
    }
}

#[test]
fn a_sealed_home_record_reveals_only_to_a_reader_who_may_reveal_it() {
    let home = open(&RamDisk::new());
    let keeper = member(&home, "keeper", KEEPER);
    let clerk = member(&home, "clerk", CLERK);
    store(&keeper, 4711);
    assert_eq!(seen(&keeper), Some(4711));
    assert_eq!(seen(&clerk), None);
    let decoded = keeper
        .record::<Locker>(&key())
        .unwrap()
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(opened(&decoded.combination), 4711);
    let shown = format!("{decoded:?}");
    assert!(!shown.contains("4711"), "{shown}");
}

#[test]
fn an_action_reads_a_sealed_home_record_only_when_its_actor_may_reveal_it() {
    let home = open(&RamDisk::new());
    let keeper = member(&home, "keeper", KEEPER);
    let clerk = member(&home, "clerk", CLERK);
    store(&keeper, 4711);
    let read = |who: &Session<Vaults>| {
        who.act(Run::fresh(ReadLocker { name: key() }))
            .and_then(Acted::executed)
            .map(|(record, _)| record.map(|record| opened(&record.combination)))
    };
    let refused = read(&clerk);
    assert!(
        matches!(
            refused,
            Err(ref __e) if __e.code() == "HOST_WITHHELD"),
        "{refused:?}"
    );
    assert_eq!(read(&keeper).unwrap(), Some(4711));
    let next = sealed(1234);
    keeper
        .act(Run::fresh(ResealLocker { name: key(), next }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        seen(&keeper),
        Some(1234),
        "read and resealed in one attempt"
    );
}

#[test]
fn a_sealed_home_record_outlives_undo_reopen_and_restore() {
    in_directory("sealed-home-record", |path| {
        let disk = RamDisk::new();
        let home = open(&disk);
        let keeper = member(&home, "keeper", KEEPER);
        let combination = sealed(4711);
        let (note, _) = keeper
            .act(Run::fresh(PutLockerAndNote {
                name: key(),
                combination,
                note_text: BoundedString::new("set the lock").unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
        keeper
            .history()
            .undo(&keeper.branch_head().unwrap())
            .unwrap();
        assert!(!keeper.pin().unwrap().exists(note).unwrap(), "undone");
        assert_eq!(seen(&keeper), Some(4711), "undo never rewinds it");
        let who = keeper.principal();
        drop((keeper, home));

        let home = open(&disk);
        assert_eq!(seen(&home.session(who).unwrap()), Some(4711), "reopened");
        let request = BackupRequest {
            attempt: [2; 32],
            deployment: [3; 32],
            limits: RecoveryLimits::default(),
        };
        let mut archive = BackupArchive::create(path).unwrap();
        let receipt = worth_query_ops::OpsHome::new(&home)
            .backup(&mut archive, request)
            .unwrap();
        let child = config(HomeId::from_bytes([71; 16]));
        let (restored, _) =
            worth_query_open::HomeBuilder::<Vaults>::new(RamMedia::new(&RamDisk::new()), child)
                .recovery_source(worth_query_open::RecoveryOptions::new(
                    HOME,
                    request.deployment,
                ))
                .restore_isolated(archive.verify(receipt.id, request.limits).unwrap())
                .unwrap();
        let record = restored.inspect_record::<Locker>(who, &key()).unwrap();
        let Some(DisclosedField::Revealable(envelope)) =
            record.as_ref().and_then(|r| r.field(Locker::COMBINATION))
        else {
            panic!("the restored keeper may reveal the combination");
        };
        assert_eq!(opened(envelope), 4711, "restored");
        restored.close().unwrap();
    });
}
