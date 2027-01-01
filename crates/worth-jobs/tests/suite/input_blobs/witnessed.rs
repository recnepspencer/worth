//! A file released only to readers of both contributing artifacts.
use super::*;
use crate::suite::world::{Briefing, Refused, SetQuoteNumber};
use worth_query_decl::lowering::{Declares, Entity, Query};
use worth_query_decl::{
    Ability, BlobField, EntityId, Reply, Rights, ScopeKey, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{
    grant_named, Demanded, Draft, Error as HostError, Grant, Reads, StagedBlobId,
};
use worth_query_ops::{OpsDraftAdvancedExt, OpsGovernanceTxExt, OpsHome};

const W1: ScopeKey = ScopeKey::__from_raw_storage(41);
const W2: ScopeKey = ScopeKey::__from_raw_storage(42);
const MOVED: ScopeKey = ScopeKey::__from_raw_storage(43);
const DATA: &[u8] = b"joint drawing";

#[derive(WorthEntity)]
#[worth(name = "desk.joint_file", witnessed)]
pub struct JointFile {
    pub label: u64,
    pub data: Option<BlobField<Sheet>>,
}

#[worth_query_decl::listing(name="desk.joint_files", from=JointFile, ability=Read, order_by(label), select(label, data))]
pub struct JointFiles;

#[worth_query_decl::question(name="desk.read_joint", question=EntityRef<JointFile>, output=Option<BlobField<Sheet>>)]
pub struct ReadJoint;

/// A reference in the request is a value, never custody of the attachment.
#[derive(Clone, Copy, Debug, WorthBinaryValue)]
#[worth(name = "desk.source")]
#[repr(u8)]
pub enum Source {
    Direct {
        row: EntityRef<JointFile>,
    } = 0,
    Child {
        row: EntityRef<JointFile>,
    } = 1,
    Unread {
        known: BlobField<Sheet>,
    } = 2,
    Label {
        row: EntityRef<JointFile>,
        known: BlobField<Sheet>,
    } = 3,
    Explicit {
        row: EntityRef<JointFile>,
        known: BlobField<Sheet>,
    } = 4,
    Projected = 5,
}

impl Source {
    pub fn read<P>(self, r: &Reads<'_, P, Briefing>) -> Result<BlobField<Sheet>, Demanded<Refused>>
    where
        P: Declares<Entity, JointFile> + Declares<Query, JointFiles>,
    {
        let file = |row| Ok::<_, HostError>(r.field(row, JointFile::DATA)?.present().flatten());
        let missing = |row: EntityRef<JointFile>| HostError::not_found_entity(row.id());
        Ok(match self {
            Self::Direct { row } => file(row)?.ok_or_else(|| missing(row))?,
            Self::Child { row } => match r.ask::<ReadJoint>(&row)? {
                Reply::Answered(data) => data.ok_or_else(|| missing(row))?,
                Reply::Declined(never) => match never {},
            },
            Self::Unread { known } => known,
            Self::Label { row, known } => {
                assert_eq!(r.field(row, JointFile::LABEL)?.present(), Some(7));
                known
            }
            Self::Explicit { row, known } => file(row)?.unwrap_or(known),
            Self::Projected => {
                let page = r.query_all(JointFiles)?;
                let [only] = page.rows() else {
                    return Err(HostError::release_unavailable().into());
                };
                only.value(JointFile::DATA)?
                    .present()
                    .flatten()
                    .ok_or_else(HostError::release_unavailable)?
            }
        })
    }
}

#[worth_query_host::action(name = "desk.make_witnesses", writes(Artifact))]
pub fn make_witnesses(
    d: &mut Draft<'_, Desk, MakeWitnesses>,
) -> Result<(EntityRef<Artifact>, EntityRef<Artifact>), HostError> {
    // Allocation order varies between homes. Keep W2 second in the
    // canonical witness list so dropping the tail is always observable.
    let mut rows = [
        d.in_scope(W1).insert(Artifact { data: None })?,
        d.in_scope(W1).insert(Artifact { data: None })?,
    ];
    rows.sort_by_key(|row| row.id());
    let [first, second] = rows;
    d.move_scope(second, W2)?;
    Ok((first, second))
}

#[worth_query_host::action(name="desk.publish_file", subject=first, writes(JointFile))]
pub fn publish_file(
    d: &mut Draft<'_, Desk, PublishFile>,
    first: EntityRef<Artifact>,
    second: EntityRef<Artifact>,
    ticket: StagedBlobId,
) -> Result<EntityRef<JointFile>, HostError> {
    let row = d.insert_witnessed(
        b"sheet",
        JointFile {
            label: 7,
            data: None,
        },
        &[first.id(), second.id()],
    )?;
    d.attach_blob(row, JointFile::DATA, ticket)?;
    Ok(row)
}

#[worth_query_host::action(name="desk.choose_source", subject=quote, writes(Quote::SOURCE))]
pub fn choose_source(
    d: &mut Draft<'_, Desk, ChooseSource>,
    quote: EntityRef<Quote>,
    source: Source,
) -> Result<(), HostError> {
    d.set(quote, Quote::SOURCE, Some(source))
}

#[worth_query_host::action(name="desk.change_witness", subject=row, writes(Artifact))]
pub fn change_witness(
    d: &mut Draft<'_, Desk, ChangeWitness>,
    row: EntityRef<Artifact>,
    delete: bool,
) -> Result<(), HostError> {
    if delete {
        d.delete(row)
    } else {
        d.move_scope(row, MOVED)
    }
}

struct Drawing {
    w: World,
    witnesses: [EntityRef<Artifact>; 2],
    row: EntityRef<JointFile>,
    quote: EntityRef<Quote>,
}

fn grant_id(who: EntityId, scope: ScopeKey) -> EntityId {
    grant_named(format!("{who:?}/{scope:?}").as_bytes())
}

impl Drawing {
    fn new() -> Test<Self> {
        Self::setup(None)
    }

    /// Pass the same reference in a world where its file was never published.
    fn setup(absent: Option<EntityRef<JointFile>>) -> Test<Self> {
        let w = World::new()?;
        for who in [w.people.ana, w.people.robot] {
            for scope in [W1, W2] {
                let rights = Rights::of(&[Ability::Read, Ability::Write, Ability::Delete]);
                w.home.govern(|tx| {
                    tx.grant(&Grant::allow(
                        grant_id(who, scope),
                        who,
                        rights,
                        GrantTarget::Scope(scope),
                    ))
                })?;
            }
        }
        let ana = w.home.session(w.people.ana)?;
        let (first, second) = ana.act(MakeWitnesses {})?;
        let row = if let Some(row) = absent {
            assert!(!ana.pin()?.exists(row)?);
            row
        } else {
            let mut writer = ana.upload_blob()?;
            writer.push(DATA)?;
            ana.act(PublishFile {
                first,
                second,
                ticket: writer.commit()?,
            })?
        };
        let quote = quoted(&ana, Quote::of(1))?;
        ana.act(ChooseSource {
            quote,
            source: Source::Direct { row },
        })?;
        Ok(Self {
            w,
            witnesses: [first, second],
            row,
            quote,
        })
    }

    fn revoke(&self, who: EntityId, scope: ScopeKey) -> Test {
        self.w
            .home
            .govern(|tx| tx.revoke(GrantTarget::Scope(scope), grant_id(who, scope)))?;
        Ok(())
    }

    fn ask(&self) -> Result<JobId, Error> {
        let ana = self.w.home.session(self.w.people.ana)?;
        let options = JobOptions {
            deadline: None,
            authority: self.w.workload(),
            timeout: LEASE,
            max_attempts: 3,
        };
        Ok(Render::ask(&self.w.jobs, &ana, self.quote, options)?.1)
    }

    fn choose(&self, source: Source) -> Test {
        self.w.home.session(self.w.people.ana)?.act(ChooseSource {
            quote: self.quote,
            source,
        })?;
        Ok(())
    }

    fn known(&self) -> Test<BlobField<Sheet>> {
        self.w
            .home
            .session(self.w.people.ana)?
            .pin()?
            .row(self.row)?
            .data
            .ok_or("no attachment".into())
    }

    fn host_refusal(&self, code: &str) -> Test<String> {
        let result = self.ask();
        let Err(Error::Home(error)) = result else {
            return Err(format!("expected {code}, got {result:?}").into());
        };
        assert_eq!(error.code(), code);
        if code == "HOST_UNSUPPORTED" {
            assert!(error.to_string().contains("question output"), "{error}");
        }
        Ok(error.to_string())
    }

    fn no_dispatch(&self) -> Test {
        let runs = self
            .w
            .home
            .govern_read(|tx| tx.scan_records::<worth_jobs::JobRun>(&[], None, 1))?;
        assert!(runs.items.is_empty());
        assert!(OpsHome::new(&self.w.home).due_effects(1)?.is_empty());
        Ok(())
    }

    fn lease(&self) -> Test<LeasedJob<Render>> {
        self.ask()?;
        issue(&self.w)
    }
}

#[test]
fn both_witnesses_release_exact_bytes_and_admit_the_answer() -> Test {
    let d = Drawing::new()?;
    let job = d.ask()?;
    let w = &d.w;
    let leased = issue(w)?;
    let token = w.jobs.verify(&leased.lease)?;
    assert_eq!(token.job(), job);
    assert_eq!(
        w.jobs.download::<Render>(&token, first(&leased)?, 0, 64)?.0,
        DATA
    );
    w.jobs.complete::<Render>(token, &7)?;
    assert_eq!(
        crate::suite::world::rendered(&w.home.session(w.people.ana)?)?,
        [7]
    );
    Ok(())
}

#[test]
fn requester_missing_either_witness_sees_an_absent_file() -> Test {
    for scope in [W1, W2] {
        let d = Drawing::new()?;
        let absent = Drawing::setup(Some(d.row))?;
        absent.revoke(absent.w.people.ana, scope)?;
        d.revoke(d.w.people.ana, scope)?;
        assert_eq!(
            d.host_refusal("HOST_NOT_FOUND")?,
            absent.host_refusal("HOST_NOT_FOUND")?
        );
        d.no_dispatch()?;
    }
    Ok(())
}

#[test]
fn worker_missing_either_witness_leaves_no_job_or_effect() -> Test {
    for scope in [W1, W2] {
        let d = Drawing::new()?;
        d.revoke(d.w.people.robot, scope)?;
        let result = d.ask();
        assert!(
            matches!(result, Err(Error::LeaseRefused)),
            "{scope:?} {result:?}"
        );
        d.no_dispatch()?;
    }
    Ok(())
}

#[test]
fn losing_either_witness_before_issue_refuses_delivery_for_both_parties() -> Test {
    for scope in [W2, W1] {
        for requester in [true, false] {
            let d = Drawing::new()?;
            let w = &d.w;
            let job = d.ask()?;
            d.revoke(
                if requester {
                    w.people.ana
                } else {
                    w.people.robot
                },
                scope,
            )?;
            let (mut worker, rx) = w.worker()?;
            worker.drain_due()?;
            assert!(rx.try_recv().is_err(), "{scope:?} requester={requester}");
            assert_eq!(
                w.jobs.status(&w.home.session(w.people.ana)?, job)?,
                JobStatus::RefusedAuthority { attempt: 0 }
            );
        }
    }
    Ok(())
}

fn ended(w: &World, leased: &LeasedJob<Render>) -> Test<(u16, Vec<u8>)> {
    let token = w.jobs.verify(&leased.lease)?;
    let input = first(leased)?;
    let response = remote(&server(w)?, &leased.lease, input, 0, 64)?;

    assert!(matches!(
        w.jobs.download::<Render>(&token, input, 0, 64),
        Err(Error::JobEnded)
    ));
    assert!(matches!(
        w.jobs.heartbeat(&token, None),
        Err(Error::JobEnded)
    ));
    assert!(matches!(
        w.jobs.complete::<Render>(token, &7),
        Err(Error::JobEnded)
    ));
    Ok(response)
}

fn retired_by_edit() -> Test<(u16, Vec<u8>)> {
    let d = Drawing::new()?;
    let leased = d.lease()?;
    d.w.home.session(d.w.people.ana)?.act(SetQuoteNumber {
        quote: d.quote,
        number: 2,
    })?;
    let response = ended(&d.w, &leased)?;
    assert_eq!(response, (409, vec![]));
    Ok(response)
}

#[test]
fn either_party_losing_a_witness_after_issue_ends_the_lease_like_an_edit() -> Test {
    let retired = retired_by_edit()?;
    for scope in [W2, W1] {
        for requester in [true, false] {
            let d = Drawing::new()?;
            let leased = d.lease()?;
            let people = d.w.people;
            d.revoke(if requester { people.ana } else { people.robot }, scope)?;
            assert_eq!(
                ended(&d.w, &leased)?,
                retired,
                "{scope:?} requester={requester}"
            );
        }
    }
    Ok(())
}

#[test]
fn deleting_or_moving_either_witness_ends_the_lease_like_an_edit() -> Test {
    let retired = retired_by_edit()?;
    for second in [false, true] {
        for delete in [true, false] {
            let d = Drawing::new()?;
            let w = &d.w;
            w.home.govern(|tx| {
                tx.grant(&Grant::allow(
                    grant_named(b"move"),
                    w.people.ana,
                    Rights::of(&[Ability::Read, Ability::Write]),
                    GrantTarget::Scope(MOVED),
                ))
            })?;
            let leased = d.lease()?;
            let [first, other] = d.witnesses;
            let row = if second { other } else { first };
            w.home
                .session(w.people.ana)?
                .act(ChangeWitness { row, delete })?;
            assert_eq!(ended(w, &leased)?, retired);
        }
    }
    Ok(())
}

#[test]
fn neither_an_unread_row_nor_its_label_can_supply_bytes() -> Test {
    let d = Drawing::new()?;
    let known = d.known()?;
    for source in [
        Source::Unread { known },
        Source::Label { row: d.row, known },
    ] {
        d.choose(source)?;
        d.host_refusal("HOST_UNSUPPORTED")?;
        d.no_dispatch()?;
    }
    Ok(())
}

#[test]
fn explicit_reference_cannot_supply_a_hidden_or_absent_file() -> Test {
    let d = Drawing::new()?;
    let absent = Drawing::setup(Some(d.row))?;
    let source = Source::Explicit {
        row: d.row,
        known: d.known()?,
    };
    d.choose(source)?;
    absent.choose(source)?;
    d.revoke(d.w.people.ana, W2)?;
    absent.revoke(absent.w.people.ana, W2)?;
    assert_eq!(
        d.host_refusal("HOST_UNSUPPORTED")?,
        absent.host_refusal("HOST_UNSUPPORTED")?
    );
    let other = Drawing::new()?;
    other.choose(Source::Explicit {
        row: other.row,
        known: other.known()?,
    })?;
    other.revoke(other.w.people.robot, W2)?;
    assert!(matches!(other.ask(), Err(Error::LeaseRefused)));
    other.no_dispatch()
}

#[test]
fn a_parent_can_transfer_a_file_read_only_by_its_child() -> Test {
    let d = Drawing::new()?;
    d.choose(Source::Child { row: d.row })?;
    let leased = d.lease()?;
    let token = d.w.jobs.verify(&leased.lease)?;
    assert_eq!(
        d.w.jobs
            .download::<Render>(&token, first(&leased)?, 0, 64)?
            .0,
        DATA
    );
    Ok(())
}

#[test]
fn identical_bytes_prefer_the_ordinary_source() -> Test {
    let mut d = Drawing::new()?;
    let ordinary = attach(&d.w, MAIN, None, DATA)?;
    let ana = d.w.home.session(d.w.people.ana)?;
    assert_eq!(ana.pin()?.row(ordinary)?.data, Some(d.known()?));
    d.quote = quoted(
        &ana,
        Quote {
            first: Some(ordinary),
            ..Quote::of(2)
        },
    )?;
    d.choose(Source::Direct { row: d.row })?;
    let leased = d.lease()?;
    let token = d.w.jobs.verify(&leased.lease)?;
    let effect = OpsHome::new(&d.w.home).effect(token.effect())?;
    let inputs = effect.intent().payload.inputs();
    assert_eq!(inputs.len(), 2);
    assert!(inputs.iter().all(|input| input.source().0 == ordinary.id()));
    Ok(())
}

#[test]
fn a_query_projection_alone_cannot_supply_a_witnessed_blob() -> Test {
    let d = Drawing::new()?;
    d.choose(Source::Projected)?;
    d.host_refusal("HOST_UNSUPPORTED")?;
    d.no_dispatch()
}
