//! One ordered key and one new blob per commit. Vary only the indexes on
//! a second, permanently empty table, including across a radix boundary.
use std::io::Read;
use std::path::Path;

use cad_graph_court::{allocations_during, byte_balance, clock};
use worth_query_decl::lowering::WorthIndex;
use worth_query_decl::{
    __macro::Member, __macro::PartAt, __macro::Place, lowering::encode_column, lowering::IndexDecl,
    lowering::IndexKind, lowering::ProgramParts, lowering::ProgramScope, worth_part, Ability,
    BlobField, BranchAuthorization, EntityRef, InlineBytes, RebacPolicy, Rights, ScopeKey,
    WorthAction, WorthBinaryValue, WorthEntity, WorthIndex, WorthProgram,
};
use worth_query_host::{
    CommitId, Draft, Error, Grant, GrantTarget, Home, HomeId, InstalledAction, PinnedSnapshot,
    Session, SnapshotRead, StagedBlobId, MAIN,
};
use worth_query_open::{CursorKey, DirectoryMode, HomeConfig};

#[derive(WorthBinaryValue)]
#[worth(name = "probe.data")]
pub struct Data {
    pub value: u8,
}

#[derive(WorthEntity)]
#[worth(name = "probe.file")]
pub struct File {
    pub index: u32,
    pub payload: Option<BlobField<Data>>,
}

#[derive(WorthEntity)]
#[worth(name = "probe.unused")]
pub struct Unused {
    pub f0: i64,
    pub f1: i64,
    pub f2: i64,
    pub f3: i64,
    pub f4: i64,
    pub f5: i64,
    pub f6: i64,
    pub f7: i64,
    pub f8: i64,
    pub f9: i64,
    pub f10: i64,
    pub f11: i64,
}

#[derive(WorthAction)]
#[worth(name = "probe.edit", writes(File))]
pub struct Edit {
    pub index: u32,
    pub staged_bytes: InlineBytes<64>,
}

impl<const N: usize> InstalledAction<Files<N>> for Edit {
    type Made = EntityRef<File>;
    type Refusal = Error;
    fn apply(d: &mut Draft<'_, Files<N>, Self>, input: Self, _: &()) -> Result<Self::Made, Error> {
        let ticket: StagedBlobId = worth_query_ops::decode_admitted(
            input.staged_bytes.as_bytes(),
            worth_query_ops::DecodeBudget::STORED,
        )
        .map_err(|_| Error::unsupported("staged", "invalid staged blob id"))?;
        let id = d.insert(File {
            index: input.index,
            payload: None,
        })?;
        d.attach_blob(id, File::PAYLOAD, ticket)?;
        Ok(id)
    }
}

#[derive(WorthIndex)]
#[worth(name = "probe.by_index", on = File, ordered(index))]
pub struct ByIndex;

// The first 346 permutations of three distinct fields, without compiling
// hundreds of near-identical marker types.
const KEYS: [([u8; 12], [u16; 3]); 346] = {
    let mut keys = [(*b"probe.by_aaa", [0; 3]); 346];
    let mut n = 0;
    let mut i = 0;
    while n < keys.len() {
        let (a, b, c) = (i / 144, i / 12 % 12, i % 12);
        if a != b && b != c && a != c {
            keys[n].0[9] += a as u8;
            keys[n].0[10] += b as u8;
            keys[n].0[11] += c as u8;
            keys[n].1 = [a, b, c];
            n += 1;
        }
        i += 1;
    }
    keys
};

static INDEXES: [IndexDecl; 347] = {
    let mut indexes = [ByIndex::INDEX; 347];
    let mut i = 0;
    while i < KEYS.len() {
        let Ok(name) = str::from_utf8(&KEYS[i].0) else {
            panic!("ASCII index name")
        };
        indexes[i + 1] = IndexDecl::new(
            name,
            "probe.unused",
            IndexKind::Ordered { fields: &KEYS[i].1 },
        );
        i += 1;
    }
    indexes
};

worth_part! {
    pub struct Probe;
    declare: [ByIndex, File, Unused, Edit],
}

/// [`Probe`] with `N` more indexes, on its empty table.
struct Files<const N: usize>;

impl<const N: usize> PartAt<Probe> for Files<N> {
    type At = Place<0, 0, 1>;
}

impl<const N: usize> ProgramScope for Files<N> {
    const OWN: ProgramParts = ProgramParts::new().indexes(INDEXES.split_at(N + 1).0.split_at(1).1);
    type Declared = ();
    type Kind = worth_query_decl::__macro::ScopeKind<true>;
    type Parts = (((Member<Self>, Member<Probe>),),);
    type ResourceSlots = ();
    type Resources = ();
    fn finalize_resources(_: Self::ResourceSlots) -> Result<Self::Resources, &'static str> {
        Ok(())
    }
}

impl<const N: usize> WorthProgram for Files<N> {
    const NAME: &'static str = "probe.core";
    const VERSION: u16 = 1;
    const PARTS: ProgramParts = ProgramParts {
        indexes: INDEXES.split_at(N + 1).0,
        ..Probe::OWN
    };

    fn authorization() -> BranchAuthorization {
        BranchAuthorization::all_from(RebacPolicy::new())
    }
}

fn open<const N: usize>(path: &Path, mode: DirectoryMode) -> Home<Files<N>> {
    let config = HomeConfig::new(
        HomeId::from_bytes([8; 16]),
        clock(),
        CursorKey::new([9; 32]),
    );
    let (home, report) = worth_query_open::HomeBuilder::directory(path, mode, config)
        .open()
        .unwrap();
    assert!(!report.from_checkpoint);
    home
}

fn insert<const N: usize>(s: &Session<Files<N>>, value: u8) -> (EntityRef<File>, CommitId) {
    let mut writer = s.upload_blob().unwrap();
    writer.push(&[value]).unwrap();
    writer.flush().unwrap();
    let ticket = writer.commit().unwrap();
    let staged_bytes = InlineBytes::new(encode_column(&ticket).unwrap().as_bytes()).unwrap();
    let (id, receipt) = s
        .observe_publication(|session| {
            session.act(Edit {
                index: value.into(),
                staged_bytes,
            })
        })
        .map(|(made, receipt)| (made, receipt.unwrap()))
        .unwrap();
    (id, receipt.commit().unwrap())
}

fn check<const N: usize>(pin: &PinnedSnapshot<Files<N>>, id: EntityRef<File>, value: u8) {
    assert_eq!(pin.row(id).unwrap().index, u32::from(value));
    let mut bytes = Vec::new();
    pin.open_blob(id, File::PAYLOAD)
        .unwrap()
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, [value]);
    let probe = worth_query_host::OrderedProbe::pred(u32::from(value) + 1);
    let hits = pin.probe::<ByIndex>(probe).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id().unwrap(), id);
}

fn transitions<const N: usize>(s: &Session<Files<N>>, rows: &[(EntityRef<File>, CommitId)]) {
    let pin = s.pin().unwrap();
    for (i, &(id, commit)) in rows.iter().enumerate() {
        check(&pin, id, i as u8);
        let old = s
            .pin_at(worth_query_host::PinTarget::Commit(commit))
            .unwrap();
        check(&old, id, i as u8);
        let later = worth_query_host::OrderedProbe::succ(i as u32);
        assert!(old.probe::<ByIndex>(later).unwrap().is_empty());
        if let Some(&(next, _)) = rows.get(i + 1) {
            assert!(!old.exists(next).unwrap());
        }
    }
    s.history().undo(&s.branch_head().unwrap()).unwrap();
    let undone = s.pin().unwrap();
    assert!(!undone.exists(rows[39].0).unwrap());
    check(&undone, rows[38].0, 38);
    check(&pin, rows[39].0, 39);
    s.history().redo(&s.branch_head().unwrap()).unwrap();
    check(&s.pin().unwrap(), rows[39].0, 39);

    let branches = s.branches();
    let fork = branches.create("sibling").unwrap();
    branches.switch(fork).unwrap();
    let (a, _) = insert(s, 40);
    branches.switch(MAIN).unwrap();
    let (b, _) = insert(s, 41);
    let sibling = s.pin_at(worth_query_host::PinTarget::Branch(fork)).unwrap();
    check(&sibling, a, 40);
    assert!(!sibling.exists(b).unwrap());
    assert!(!s.pin().unwrap().exists(a).unwrap());
    branches.merge_branch(fork, None, None).unwrap();
    let merged = s.pin().unwrap();
    check(&merged, a, 40);
    check(&merged, b, 41);
    assert!(!pin.exists(a).unwrap());
    assert!(!undone.exists(rows[39].0).unwrap());
}

#[derive(Debug)]
struct Growth {
    retained: i128,
    allocated: u64,
    replay: i128,
    replay_allocated: u64,
    history: i128,
    history_allocated: u64,
}

fn measure<const N: usize>() -> Growth {
    let path =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("indexed-{}-{N}", std::process::id()));
    let home = open::<N>(&path, DirectoryMode::CreateOnly);
    let user = home.govern(|tx| tx.set_principal(b"u", true)).unwrap().0;
    for (name, target) in [
        (b"s", GrantTarget::Scope(ScopeKey::DEFAULT)),
        (b"b", GrantTarget::Branch(MAIN)),
    ] {
        let rights = Rights::of(&[
            Ability::Read,
            Ability::ReadSensitive,
            Ability::Write,
            Ability::Enter,
            Ability::Commit,
            Ability::Fork,
            Ability::Merge,
        ]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(name),
                user,
                rights,
                target,
            ))
        })
        .unwrap();
    }
    drop(home);

    // Subtract the same schema and grants opened without the 40 commits.
    let reopen = || {
        let home = open::<N>(&path, DirectoryMode::ExistingOnly);
        let s = home.session(user).unwrap();
        (home, s)
    };
    let start = byte_balance();
    let ((home, s), fixed) = allocations_during(reopen);
    let baseline = byte_balance() - start;
    let mut rows = Vec::with_capacity(40);
    let before = byte_balance();
    let (_, writes) = allocations_during(|| {
        for i in 0..40 {
            rows.push(insert(&s, i));
        }
    });
    let retained = byte_balance() - before;
    drop((s, home));

    let start = byte_balance();
    let ((home, s), replayed) = allocations_during(reopen);
    let replay = byte_balance() - start - baseline;
    let (_, reads) = allocations_during(|| transitions(&s, &rows));
    let history = byte_balance() - start - baseline;
    drop((s, home));
    std::fs::remove_dir_all(&path).unwrap();
    let growth = Growth {
        retained,
        allocated: writes.bytes,
        replay,
        replay_allocated: replayed.bytes - fixed.bytes,
        history,
        history_allocated: reads.bytes,
    };
    println!("{N} unrelated indexes, baseline={baseline} {growth:?}");
    growth
}

#[test]
fn unrelated_empty_indexes_do_not_multiply_retained_commits_or_replay() {
    let small = measure::<1>();
    let medium = measure::<142>();
    let large = measure::<346>();
    for other in [large, medium] {
        assert!(other.retained > 0 && other.replay > 0 && other.history > other.replay);
        assert!(
            other.retained * 4 <= small.retained * 5
                && other.allocated * 4 <= small.allocated * 5
                && other.replay * 4 <= small.replay * 5
                && other.replay_allocated * 4 <= small.replay_allocated * 5
                && other.history * 4 <= small.history * 5
                && (other.history - other.replay) * 4 <= (small.history - small.replay) * 5
                && other.history_allocated * 4 <= small.history_allocated * 5,
            "unrelated indexes amplified history: {small:?} vs {other:?}"
        );
        // Include transient copies too, even if other work dwarfs a slot.
        let budget = 40 * 10 * 1024;
        assert!(other.allocated <= small.allocated + budget);
        assert!(other.replay_allocated <= small.replay_allocated + budget);
    }
}
