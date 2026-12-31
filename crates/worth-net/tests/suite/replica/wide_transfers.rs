//! A base and an extension each past one packet cross the sealed channel
//! part by part, one frame per credit. A connection dropped mid-offer
//! resumes from the parts the follower holds rather than from the start.
use super::super::keys::{caller, Keys, Test};
use std::sync::Arc;
use worth_net::{ConnectionId, WorthNetClient, WorthNetServer, MAX_FRAME_BYTES};
use worth_query_decl::{
    worth_program, Ability, BlobField, BranchAuthorization, EntityId, InlineBytes, RebacPolicy,
    Rights, ScopeKey, Timestamp, WorthAbilities, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{
    CommitId, Draft, Error as HostError, Grant, GrantTarget, Home, HomeId, Run, StagedBlobId, MAIN,
};
use worth_query_open::{
    CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia, ReadReplica, ReplicaSite,
};
use worth_query_ops::{decode_admitted, encode_column, DecodeBudget};

const HOME: HomeId = HomeId::from_bytes([1; 16]);
const SCOPE: ScopeKey = ScopeKey::DEFAULT;
const MIB: usize = 1 << 20;
/// Past two 16 MiB parts: three parts, and more than one 32 MiB packet.
const WIDE: usize = 34 * MIB;

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "sheets.operations")]
pub enum Operations {
    Replicate,
}

#[derive(Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "sheets.drawing")]
pub struct Drawing {
    pub strokes: u32,
}

#[derive(WorthEntity)]
#[worth(name = "sheets.sheet")]
pub struct Sheet {
    pub number: u64,
    #[worth(sensitive)]
    pub drawing: Option<BlobField<Drawing>>,
}

#[worth_query_host::action(name = "sheets.draw", writes(Sheet))]
pub fn draw(
    d: &mut Draft<'_, Sheets, Draw>,
    number: u64,
    staged_bytes: InlineBytes<64>,
) -> Result<(), HostError> {
    let ticket: StagedBlobId = decode_admitted(staged_bytes.as_bytes(), DecodeBudget::STORED)
        .map_err(|_| HostError::unsupported("staged", "invalid staged blob id"))?;
    d.in_scope(SCOPE);
    let row = d.insert(Sheet {
        number,
        drawing: None,
    })?;
    d.attach_blob(row, Sheet::DRAWING, ticket)
}

worth_program! {
    pub struct Sheets;
    name: "sheets",



    declare: [Sheet, Operations, Draw],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn now() -> Timestamp {
    Timestamp::from_unix_micros(100)
}
fn config() -> HomeConfig {
    HomeConfig::new(
        HOME,
        Arc::new(ManualClock::new(now())),
        CursorKey::new([2; 32]),
    )
}

/// Bytes no codec shrinks: a part boundary falls where the size says.
fn noise(len: usize, seed: u64) -> Vec<u8> {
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

struct World {
    home: Home<Sheets>,
    author: EntityId,
    site: ReplicaSite,
}
impl World {
    fn new(server: &Keys, client: &Keys) -> Test<Self> {
        let (home, _) =
            worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
                .open()?;
        let author = home.govern(|tx| tx.set_principal(b"author", true))?.0;
        let peer = home.govern(|tx| tx.set_principal(b"peer", true))?.0;
        let ability = Operations::Replicate.ability();
        let site = ReplicaSite::new(
            [3; 32],
            [4; 32],
            1,
            ability,
            [5; 32],
            (&server.cert, &client.cert),
        )?;
        for (who, label, rights, target) in [
            (
                author,
                b"enter",
                vec![Ability::Enter, Ability::Commit],
                GrantTarget::Branch(MAIN),
            ),
            (
                author,
                b"write",
                vec![Ability::Read, Ability::ReadSensitive, Ability::Write],
                GrantTarget::Scope(SCOPE),
            ),
            (
                peer,
                b"reads",
                vec![Ability::Enter],
                GrantTarget::Branch(MAIN),
            ),
            (peer, b"repli", vec![ability], site.target(HOME)),
        ] {
            home.govern(|tx| {
                tx.grant(&Grant::allow(
                    worth_query_host::grant_named(label),
                    who,
                    Rights::of(&rights),
                    target,
                ))
            })?;
        }
        Ok(Self { home, author, site })
    }
    /// Commits one sheet whose drawing holds `bytes`, in a single commit.
    fn draw(&self, number: u64, bytes: &[u8]) -> Test<CommitId> {
        let session = self.home.session(self.author)?;
        let mut writer = session.upload_blob()?;
        for chunk in bytes.chunks(MIB) {
            writer.push(chunk)?;
        }
        let ticket = writer.commit()?;
        session
            .act(Run::fresh(Draw {
                number,
                staged_bytes: InlineBytes::new(encode_column(&ticket)?.into_vec())?,
            }))?
            .executed()?;
        Ok(session.pin()?.commit())
    }
}

struct Link {
    s: WorthNetServer<Sheets>,
    c: WorthNetClient<Sheets>,
    id: ConnectionId,
    response: Vec<u8>,
}
impl Link {
    fn new(w: &World, server: &Keys, client: &Keys, r: &ReadReplica<Sheets>) -> Test<Self> {
        let allowed = client.cert.clone();
        let mut s = WorthNetServer::new(
            w.home.clone(),
            server.identity(client)?,
            move |cert| (cert == allowed.as_ref()).then(|| caller(b"peer")),
            [11; 32],
            4,
        )?;
        s.serve_replica(w.site.clone())?;
        let mut c = WorthNetClient::new(
            client.identity(server)?,
            "localhost".try_into()?,
            s.verifying_key(),
        )?;
        c.follow(r)?;
        let id = s.connect()?;
        Ok(Self {
            s,
            c,
            id,
            response: Vec::new(),
        })
    }
    /// Round trips until `done` holds, and how many it took.
    fn drive(
        &mut self,
        r: &ReadReplica<Sheets>,
        done: impl Fn(&ReadReplica<Sheets>) -> Test<bool>,
    ) -> Test<usize> {
        for turns in 0..10_000 {
            if done(r)? {
                return Ok(turns);
            }
            let mut request = Vec::new();
            assert!(self.c.step(&self.response, &mut request, now())?.is_empty());
            self.response.clear();
            let p = self.s.step(self.id, &request, Some(&mut self.response))?;
            assert_eq!(p.consumed, request.len());
        }
        Err("transfer stalled".into())
    }
}

/// The parts the follower holds of an outstanding offer and whether it
/// is a base, as its resume names them: `token || point || held || tag`.
fn held(r: &ReadReplica<Sheets>) -> Test<Option<(u32, bool)>> {
    let resume = r.resume()?;
    Ok(match (resume.get(76..80), resume.get(80)) {
        (Some(held), Some(tag)) => Some((u32::from_le_bytes(held.try_into()?), *tag == 3)),
        _ => None,
    })
}

#[test]
fn wide_base_and_extension_resume_across_a_dropped_connection() -> Test {
    let (server, client) = (Keys::new()?, Keys::new()?);
    let w = World::new(&server, &client)?;
    let head = w.draw(1, &noise(WIDE, 1))?;
    let r = worth_query_open::HomeBuilder::<Sheets>::new(RamMedia::new(&RamDisk::new()), config())
        .open_replica(w.site.clone())?;
    // Frames one whole base needs; a resumed transfer sends fewer.
    let whole = WIDE / MAX_FRAME_BYTES;
    let resumed = (WIDE - 12 * MIB) / MAX_FRAME_BYTES;
    let across_a_drop = |head: CommitId, base: bool| -> Test {
        let mut link = Link::new(&w, &server, &client, &r)?;
        let first = link.drive(&r, |r| Ok(held(r)? == Some((1, base))))?;
        assert!(first > whole / 3 && first < whole);
        drop(link);
        let mut link = Link::new(&w, &server, &client, &r)?;
        let rest = link.drive(&r, |r| Ok(r.status()?.main_head == Some(head)))?;
        assert!(rest < resumed, "{rest} frames resent past the held part");
        assert_eq!(held(&r)?, None);
        Ok(())
    };
    across_a_drop(head, true)?;
    across_a_drop(w.draw(2, &noise(WIDE, 2))?, false)?;
    Ok(())
}
