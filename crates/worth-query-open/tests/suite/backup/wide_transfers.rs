//! A base and an extension each past one packet reach a follower through
//! the source in ordered parts: a lost part is resent from the held
//! prefix, and a follower that crashes mid-offer resumes from its durable
//! point without the source ever packing either object twice.
use crate::suite::fixture::{clock, entrant, grant, principal, Drawing, EDITOR, HOME};
use worth_query_decl::{
    worth_program, BlobField, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthAbilities, WorthEntity,
};
use worth_query_host::{Acted, Home, Run};
use worth_query_open::{
    CursorKey, HomeConfig, Media, RamDisk, RamMedia, ReadReplica, ReplicaConfig, ReplicaSite,
};
use worth_query_ops::ReplicaPoint;

pub const MIB: usize = 1 << 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "sheets.operations")]
pub enum Operations {
    Replicate,
}

#[derive(WorthEntity)]
#[worth(name = "sheets.sheet")]
pub struct Sheet {
    pub number: u64,
    #[worth(sensitive)]
    pub drawing: Option<BlobField<Drawing>>,
}

pub type Draw = DrawAction;
#[worth_query_host::action(name = "sheets.draw", writes(Sheet))]
pub fn draw_action(
    w: &mut worth_query_host::Draft<'_, Sheets, Draw>,
    number: u64,
    staged: worth_query_decl::InlineBytes<128>,
) -> Result<EntityRef<Sheet>, worth_query_host::Error> {
    let ticket: worth_query_host::StagedBlobId = worth_query_decl::lowering::decode_admitted(
        staged.as_bytes(),
        worth_query_decl::lowering::DecodeBudget::STORED,
    )?;
    let row = w.insert(Sheet {
        number,
        drawing: None,
    })?;
    w.attach_blob(row, Sheet::DRAWING, ticket)?;
    Ok(row)
}

worth_program! {
    pub struct Sheets;
    name: "sheets",



    declare: [Sheet, Operations, Draw],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Bytes no codec shrinks: a part boundary falls where the size says.
pub fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len / 8)
        .flat_map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()
        })
        .collect()
}

/// Commits one sheet whose drawing holds `bytes`, in a single commit.
pub fn draw(home: &Home<Sheets>, who: EntityId, number: u64, bytes: &[u8]) -> EntityRef<Sheet> {
    let session = home.session(who).unwrap();
    let mut writer = session.upload_blob().unwrap();
    for chunk in bytes.chunks(MIB) {
        writer.push(chunk).unwrap();
    }
    let ticket = writer.commit().unwrap();
    let staged = worth_query_decl::InlineBytes::new(
        worth_query_decl::lowering::encode_column(&ticket)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();
    session
        .act(Run::fresh(Draw { number, staged }))
        .and_then(Acted::executed)
        .unwrap()
        .0
}

pub fn config() -> HomeConfig {
    HomeConfig::new(HOME, clock(), CursorKey::new([2; 32]))
}

#[test]
fn a_base_and_an_extension_past_one_packet_reach_a_follower_in_parts() {
    let (home, _) =
        worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let peer = entrant(&home, "peer");
    let ability = Operations::Replicate.ability();
    let site = ReplicaSite::new(
        [3; 32],
        [4; 32],
        1,
        ability,
        [5; 32],
        (b"source", b"follower"),
    )
    .unwrap();
    grant(&home, ("replicate", peer), &[ability], site.target(HOME));
    draw(&home, editor, 1, &noise(48 * MIB, 1));
    let source = worth_query_ops::OpsHome::new(&home)
        .replica_source(site.clone())
        .unwrap();
    let disk = RamDisk::new();
    let follower = || {
        worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&disk), config())
            .open_replica(site.clone())
            .unwrap()
    };
    let next = |r: &ReadReplica<Sheets>| -> (ReplicaPoint, Vec<u8>) {
        let (point, bytes) = source.next(peer, &r.resume().unwrap()).unwrap().unwrap();
        assert!(bytes.len() <= ReadReplica::<Sheets>::MAX_TRANSFER);
        (point, bytes)
    };
    let head = || home.session(editor).unwrap().pin().unwrap().commit();

    let r = follower();
    let (cut, first) = next(&r);
    let limited = config().storage(worth_query_open::StoragePolicy {
        replica: ReplicaConfig::new()
            .with_recovery_limits(32_768, 32 << 20, 1 << 30)
            .unwrap(),
        ..Default::default()
    });
    let receiver = worth_query_open::HomeBuilder::<Sheets>::new(
        RamMedia::new(&RamDisk::new()),
        limited.clone(),
    )
    .open_replica(site.clone())
    .unwrap();
    assert!(
        matches!(receiver.receive(&first).map_err(worth_query_runtime::error_into_inner),
        Err(worth_query_runtime::ErrorInner::Store(e)) if matches!(*e, worth_store::Error::TooLarge { limit, .. } if limit == 32 << 20))
    );
    assert!(receiver.resume().unwrap().is_empty());
    assert_eq!(r.receive(&first).unwrap(), None);
    let (_, lost) = next(&r);
    // The follower never saw the second part: it resumes holding one, and
    // the source sends the same part again.
    let (_, again) = next(&r);
    assert_eq!(again, lost);
    assert_eq!(r.receive(&again).unwrap(), None);
    let mut parts = 2;
    let installed = loop {
        let (point, bytes) = next(&r);
        assert_eq!(point, cut);
        parts += 1;
        if let Some(point) = r.receive(&bytes).unwrap() {
            break point;
        }
    };
    assert_eq!((installed, parts), (cut, 4));
    r.apply().unwrap();
    assert_eq!(r.status().unwrap().main_head, Some(head()));
    assert!(source.next(peer, &r.resume().unwrap()).unwrap().is_none());

    draw(&home, editor, 2, &noise(36 * MIB, 2));
    // Commits under one packet land whole; the wide one negotiates its blob
    // inventory offer and then stages its first part, moving nothing durable.
    let mut durable = cut;
    let (end, _offer) = loop {
        let (point, bytes) = next(&r);
        let now = r.receive(&bytes).unwrap().unwrap();
        if now == durable {
            break (point, bytes);
        }
        assert_eq!(now, point);
        r.apply().unwrap();
        durable = now;
    };
    // Complete the have/need handshake so part 0 of the 36 MiB stream is staged
    // on disk before crashing.
    let (_, first) = next(&r);
    assert_eq!(r.receive(&first).unwrap(), Some(durable));
    drop(r);
    disk.crash();
    // A smaller budget on reopen also refuses a multipart blob stream
    // before staging its prefix, even though the WAL frame itself fits.
    let limited = worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&disk), limited)
        .open_replica(site.clone())
        .unwrap();
    let before = limited.resume().unwrap();
    assert!(matches!(limited.receive(&first), Err(ref __e) if __e.code() == "STORE_TOO_LARGE"));
    assert_eq!(limited.resume().unwrap(), before);
    drop(limited);
    // The reopened follower swept its staged part and resumes from its
    // durable point; the source rewinds its built stream to part zero.
    let r = follower();
    assert_eq!(r.status().unwrap().applied, Some(durable));
    let mut parts = 0;
    let received = loop {
        let (point, bytes) = next(&r);
        assert_eq!(point, end);
        if parts == 0 {
            assert_eq!(bytes, first);
        }
        parts += 1;
        match r.receive(&bytes).unwrap() {
            Some(point) if point == end => break point,
            other => assert_eq!(other, Some(durable)),
        }
    };
    assert_eq!((received, parts), (end, 3));
    r.apply().unwrap();
    assert_eq!(r.status().unwrap().main_head, Some(head()));
    assert!(source.next(peer, &r.resume().unwrap()).unwrap().is_none());
}

#[test]
fn read_replica_automatically_checkpoints_and_retires_wal_on_configured_cadence() {
    let (home, _) =
        worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
            .open()
            .unwrap();
    let editor = principal(&home, "editor", EDITOR);
    let peer = entrant(&home, "peer");
    let ability = Operations::Replicate.ability();
    let site = ReplicaSite::new(
        [7; 32],
        [8; 32],
        1,
        ability,
        [9; 32],
        (b"source-auto-ckpt", b"follower-auto-ckpt"),
    )
    .unwrap();
    grant(&home, ("replicate", peer), &[ability], site.target(HOME));
    draw(&home, editor, 1, b"seed-drawing");
    let source = worth_query_ops::OpsHome::new(&home)
        .replica_source(site.clone())
        .unwrap();
    let disk = RamDisk::new();
    let replica_cfg = config().storage(worth_query_open::StoragePolicy {
        replica: ReplicaConfig::new().checkpoint_every_records(6),
        ..Default::default()
    });
    let open_follower = || {
        worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&disk), replica_cfg.clone())
            .open_replica(site.clone())
            .unwrap()
    };
    let r = open_follower();
    let (_, base) = source.next(peer, &r.resume().unwrap()).unwrap().unwrap();
    r.receive(&base).unwrap();
    r.apply().unwrap();

    for n in 2..=15u64 {
        draw(&home, editor, n, format!("sheet-{n}").as_bytes());
        while let Some((_, pkt)) = source.next(peer, &r.resume().unwrap()).unwrap() {
            r.receive(&pkt).unwrap();
            r.apply().unwrap();
        }
    }
    let branch_head = home.session(editor).unwrap().pin().unwrap().commit();
    assert_eq!(r.status().unwrap().main_head, Some(branch_head));
    // Periodic automatic checkpoints must have produced a new page index generation (> 1)
    // and bounded WAL segments.
    let indexes: Vec<String> = RamMedia::new(&disk)
        .list("pages")
        .unwrap()
        .into_iter()
        .filter(|n| n.starts_with("index-"))
        .collect();
    assert_eq!(indexes.len(), 1);
    assert_ne!(
        indexes[0], "index-0000000000000001",
        "replica should have automatically checkpointed past base index-1"
    );
    drop(r);
    disk.crash();

    let reopened = open_follower();
    assert_eq!(reopened.status().unwrap().main_head, Some(branch_head));
    assert!(source
        .next(peer, &reopened.resume().unwrap())
        .unwrap()
        .is_none());
}
