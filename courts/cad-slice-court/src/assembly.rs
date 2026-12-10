//! The slice's world on one home, through the consumer front door alone:
//! opening RAM and directory homes under one configuration, the two
//! principals and their row, field and branch grants, placing bodies,
//! editing features with their derived outputs in the same batch, and
//! settling afresh what an older producer version settled.

use std::path::Path;
use std::sync::Arc;

use worth_query_decl::{BlobField, EntityRef, WorthProgram};
use worth_query_host::{
    Ability, BlobRef, Committed, Error, FsMedia, Grant, GrantTarget, Home, HomeConfig, HomeId,
    ManualClock, PrincipalId, RamDisk, RamMedia, ReadAccess, Rights, ScopeKey, Session, Timestamp,
    Write, MAIN,
};

use crate::geometry::{Features, GeometryProducer, Settled};
use crate::model::{Body, Feature};

/// The scope every principal of the slice reads.
const SHARED: ScopeKey = ScopeKey::new(0);
/// The scope only the designer reads: every tenth body lives in it.
const RESTRICTED: ScopeKey = ScopeKey::new(1);
/// The grant that discloses sensitive fields to the reviewer.
const REVIEWER_SENSITIVE: &[u8] = b"reviewer:read-sensitive";

/// One configuration for every media: a fixed clock, so RAM and directory
/// homes mint identical ids.
fn config() -> HomeConfig {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000)));
    HomeConfig::new(HomeId::from_bytes([0x51; 16]), clock).cursor_key([3; 32])
}

/// Opens (or reopens) program `P`'s home in directory `dir`.
pub fn open_dir<P: WorthProgram>(dir: &Path) -> Result<Home<P>, Error> {
    Ok(Home::<P>::open(FsMedia::open(dir)?, config())?.0)
}

/// Opens (or reopens) program `P`'s home on `disk`.
pub fn open_ram<P: WorthProgram>(disk: &RamDisk) -> Result<Home<P>, Error> {
    Ok(Home::<P>::open(RamMedia::new(disk), config())?.0)
}

/// The disclosure scope body `key` is placed in.
pub fn scope_of(key: u32) -> ScopeKey {
    match key % 10 {
        9 => RESTRICTED,
        _ => SHARED,
    }
}

/// The slice's principals.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cast {
    /// Reads, writes and merges every body on main and its forks.
    pub designer: PrincipalId,
    /// Reads main, where a deny hides every restricted body; sees shared
    /// bodies' sensitive fields until the [`REVIEWER_SENSITIVE`] grant is
    /// revoked.
    pub reviewer: PrincipalId,
}

impl Cast {
    /// Registers both principals of a fresh home and grants their rights.
    pub fn register<P>(home: &Home<P>) -> Result<Self, Error> {
        let governance = home.governance();
        let designer = governance.register_principal(b"designer")?;
        let reviewer = governance.register_principal(b"reviewer")?;
        let all = Rights::of(&[
            Ability::Read,
            Ability::ReadSensitive,
            Ability::Write,
            Ability::Merge,
        ]);
        let read = Rights::of(&[Ability::Read]);
        let sensitive = Rights::of(&[Ability::ReadSensitive]);
        let grants: [(&[u8], PrincipalId, Rights, GrantTarget); 4] = [
            (b"designer:main", designer, all, GrantTarget::Branch(MAIN)),
            (b"reviewer:main", reviewer, read, GrantTarget::Branch(MAIN)),
            (
                REVIEWER_SENSITIVE,
                reviewer,
                sensitive,
                GrantTarget::Scope(SHARED),
            ),
            (
                b"reviewer:sensitive-restricted",
                reviewer,
                sensitive,
                GrantTarget::Scope(RESTRICTED),
            ),
        ];
        for (label, who, rights, target) in grants {
            governance.grant(&Grant::allow(
                governance.grant_id(label),
                who,
                rights,
                target,
            ))?;
        }
        // The row policy: a live deny dominates the reviewer's branch-wide
        // read on every restricted row.
        let denied = governance.grant_id(b"reviewer:deny-restricted");
        governance.grant(&Grant::deny(
            denied,
            reviewer,
            read,
            GrantTarget::Scope(RESTRICTED),
        ))?;
        Ok(Self { designer, reviewer })
    }

    /// Revokes the reviewer's sight of sensitive fields.
    pub fn revoke_reviewer_sensitive<P>(home: &Home<P>) -> Result<(), Error> {
        let governance = home.governance();
        governance.revoke(
            GrantTarget::Scope(SHARED),
            governance.grant_id(REVIEWER_SENSITIVE),
        )
    }
}

/// One placed body and its two features.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placed {
    pub key: u32,
    pub body: EntityRef<Body>,
    pub features: [EntityRef<Feature>; 2],
}

/// Uploads `bytes` as one committed blob.
pub fn upload<P>(session: &Session<P>, bytes: &[u8]) -> Result<BlobRef, Error> {
    let mut upload = session.blobs().writer()?;
    upload.push(bytes)?;
    upload.commit()
}

/// Places bodies `keys` with their initial features in one batch, each
/// with the outputs `producer` settled for it and its mesh uploaded.
pub fn populate<P>(
    session: &Session<P>,
    producer: &GeometryProducer,
    keys: std::ops::Range<u32>,
) -> Result<Vec<Placed>, Error> {
    let mut settled = Vec::new();
    for key in keys {
        let features = Features::initial(key);
        let outputs = producer.settle(key, features)?;
        let mesh = upload(session, &outputs.mesh)?;
        settled.push((key, features, outputs, mesh));
    }
    let version = producer.version();
    let (placed, _) = session.batch()?.run(|w| {
        let mut placed = Vec::with_capacity(settled.len());
        for (key, features, outputs, mesh) in &settled {
            w.in_scope(scope_of(*key));
            let body = w.insert(Body {
                key: *key,
                bounds: outputs.bounds,
                volume: outputs.volume,
                mesh: Some(BlobField::new(*mesh)),
                settled_by: version,
            })?;
            let base = w.insert_owned(
                body,
                Feature {
                    slot: 0,
                    length: features.base,
                },
            )?;
            let boss = w.insert_owned(
                body,
                Feature {
                    slot: 1,
                    length: features.boss,
                },
            )?;
            placed.push(Placed {
                key: *key,
                body,
                features: [base, boss],
            });
        }
        Ok(placed)
    })?;
    Ok(placed)
}

/// Writes `outputs` into `body` as settled by producer `version`.
fn write_settled<P>(
    w: &mut Write<'_, P>,
    body: EntityRef<Body>,
    (outputs, mesh, version): (&Settled, BlobRef, u16),
) -> Result<(), Error> {
    w.set(body, Body::BOUNDS, outputs.bounds)?;
    w.set(body, Body::VOLUME, outputs.volume)?;
    w.set(body, Body::MESH, Some(BlobField::new(mesh)))?;
    w.set(body, Body::SETTLED_BY, version)
}

/// Edits `placed`'s features from `before` to `after` and writes the
/// outputs `producer` settles for them in the same batch: one commit, so
/// the edit and its derived outputs share one visible revision.
pub fn settle_edit<P>(
    session: &Session<P>,
    producer: &GeometryProducer,
    placed: &Placed,
    (before, after): (Features, Features),
) -> Result<Committed, Error> {
    let outputs = producer.settle(placed.key, after)?;
    let mesh = upload(session, &outputs.mesh)?;
    let (_, committed) = session.batch()?.run(|w| {
        if before.base != after.base {
            w.set(placed.features[0], Feature::LENGTH, after.base)?;
        }
        if before.boss != after.boss {
            w.set(placed.features[1], Feature::LENGTH, after.boss)?;
        }
        write_settled(w, placed.body, (&outputs, mesh, producer.version()))
    })?;
    Ok(committed)
}

/// Settles afresh, in one batch, every body whose derived fields another
/// producer version settled; answers how many.
pub fn reconcile<P>(
    session: &Session<P>,
    producer: &GeometryProducer,
    placed: &[Placed],
) -> Result<usize, Error> {
    let snapshot = session.pin()?;
    let mut stale = Vec::new();
    for body in placed {
        let row = snapshot.read(body.body)?;
        if row.value(Body::SETTLED_BY)? == Some(producer.version()) {
            continue;
        }
        let features = Features {
            base: snapshot.get(body.features[0])?.length,
            boss: snapshot.get(body.features[1])?.length,
        };
        let outputs = producer.settle(body.key, features)?;
        let mesh = upload(session, &outputs.mesh)?;
        stale.push((body.body, outputs, mesh));
    }
    if stale.is_empty() {
        return Ok(0);
    }
    let version = producer.version();
    session.batch()?.run(|w| {
        for (body, outputs, mesh) in &stale {
            write_settled(w, *body, (outputs, *mesh, version))?;
        }
        Ok(())
    })?;
    Ok(stale.len())
}
