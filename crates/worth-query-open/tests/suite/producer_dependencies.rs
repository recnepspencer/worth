//! Linked messages in a mailbox. A digest uses the current body of each
//! linked message, including bodies materialized out of line.
use worth_query_ops::OpsCommittedExt;
mod default_workers;
mod nominal_identity;
mod ranked;
mod ranked_identity;
use super::fixture::{config, principal, EDITOR, VIEWER};
use crate::suite::one_job::{runs, AskOnce};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthProducer,
};
use worth_query_host::{Acted, Home, Run, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "mail.box")]
pub struct Mailbox {
    pub label: i64,
}

#[derive(WorthEntity)]
#[worth(name = "mail.message", disclosed_with = Mailbox)]
pub struct Message {
    pub mailbox: EntityRef<Mailbox>,
    #[worth(sensitive)]
    pub size: u32,
}

#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "mail.link", from = Message, to = Message)]
pub struct Link;

#[derive(WorthProducer)]
#[worth(name = "mail.body", subject = Message, output = Vec<u8>, reads(Message::SIZE))]
pub struct Body;

#[derive(WorthProducer)]
#[worth(name = "mail.total", subject = Message, output = u64, reads(Message::SIZE), outgoing(Link), uses(Body))]
pub struct Total;

#[derive(WorthProducer)]
#[worth(name = "mail.references", subject = Message, output = u64, reads(Message::SIZE), incoming(Link))]
pub struct References;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "mail.op")]
#[repr(u8)]
pub enum MailOp {
    Mailbox {
        label: i64,
    } = 1,
    Message {
        mailbox: EntityRef<Mailbox>,
        size: u32,
    } = 2,
    MailboxWithMessages {
        label: i64,
        count: u32,
    } = 3,
}

#[worth_query_host::action(name = "mail.edit", writes(Mailbox, Message, Link))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Mail, Edit>,
    ops: worth_query_decl::BoundedVec<MailOp, 4096>,
) -> Result<Vec<EntityRef<Message>>, worth_query_host::Error> {
    let mut ids = Vec::new();
    for op in ops.as_slice().iter().cloned() {
        match op {
            MailOp::Mailbox { label } => {
                d.insert(Mailbox { label })?;
            }
            MailOp::Message { mailbox, size } => {
                ids.push(d.insert(Message { mailbox, size })?);
            }
            MailOp::MailboxWithMessages { label, count } => {
                let mailbox = d.insert(Mailbox { label })?;
                for size in 1..=count {
                    ids.push(d.insert(Message { mailbox, size })?);
                }
            }
        }
    }
    Ok(ids)
}

#[worth_query_host::action(name = "mail.program.set_message_size", writes(Message::SIZE))]
pub fn set_message_size(
    d: &mut worth_query_host::Draft<'_, Mail, SetMessageSize>,
    row: worth_query_decl::EntityRef<Message>,
    value: u32,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Message::SIZE, value)
}

#[worth_query_host::action(name = "mail.program.unrelate_link", writes(Link))]
pub fn unrelate_link(
    d: &mut worth_query_host::Draft<'_, Mail, UnrelateLink>,
    from: worth_query_decl::EntityRef<Message>,
    to: worth_query_decl::EntityRef<Message>,
) -> Result<(), worth_query_host::Error> {
    d.unrelate::<Link>(from, to)
}

#[worth_query_host::action(
    name = "mail.program.act_dependencies_follow_links_through_blob_storage_and_reopen",
    writes(Mailbox, Message, Link)
)]
pub fn act_dependencies_follow_links_through_blob_storage_and_reopen(
    d: &mut worth_query_host::Draft<
        '_,
        Mail,
        ActDependenciesFollowLinksThroughBlobStorageAndReopen,
    >,
) -> Result<
    (
        worth_query_decl::EntityRef<Message>,
        worth_query_decl::EntityRef<Message>,
        worth_query_decl::EntityRef<Message>,
    ),
    worth_query_host::Error,
> {
    let mailbox = d.insert(Mailbox { label: 1 })?;
    let left = d.insert(Message { mailbox, size: 1 })?;
    let right = d.insert(Message { mailbox, size: 3 })?;
    let mailbox = d.insert(Mailbox { label: 2 })?;
    let other = d.insert(Message { mailbox, size: 5 })?;
    Ok((left, right, other))
}

#[worth_query_host::action(
    name = "mail.program.act_dependencies_follow_links_through_blob_storage_and_reopen_2",
    writes(Mailbox, Message, Link)
)]
pub fn act_dependencies_follow_links_through_blob_storage_and_reopen_2(
    d: &mut worth_query_host::Draft<
        '_,
        Mail,
        ActDependenciesFollowLinksThroughBlobStorageAndReopen2,
    >,
    left: worth_query_decl::EntityRef<Message>,
    right: worth_query_decl::EntityRef<Message>,
    other: worth_query_decl::EntityRef<Message>,
) -> Result<(), worth_query_host::Error> {
    d.relate::<Link>(left, right)?;
    d.relate::<Link>(left, other)?;
    d.set(right, Message::SIZE, 100_000)
}

#[worth_query_host::action(
    name = "mail.program.act_a_full_collection_in_a_blob_survives_checkpoint_and_reopen",
    writes(Mailbox, Message, Link)
)]
pub fn act_a_full_collection_in_a_blob_survives_checkpoint_and_reopen(
    d: &mut worth_query_host::Draft<'_, Mail, ActAFullCollectionInABlobSurvivesCheckpointAndReopen>,
) -> Result<worth_query_decl::EntityRef<Message>, worth_query_host::Error> {
    let mailbox = d.insert(Mailbox { label: 1 })?;
    d.insert(Message {
        mailbox,
        size: 1 << 20,
    })
}

#[worth_query_host::action(
    name = "mail.program.act_a_new_row_disclosed_with_its_scope_leaves_other_readings_cached",
    writes(Mailbox, Message, Link)
)]
pub fn act_a_new_row_disclosed_with_its_scope_leaves_other_readings_cached(
    d: &mut worth_query_host::Draft<
        '_,
        Mail,
        ActANewRowDisclosedWithItsScopeLeavesOtherReadingsCached,
    >,
) -> Result<
    (
        worth_query_decl::EntityRef<Message>,
        worth_query_decl::EntityRef<Mailbox>,
    ),
    worth_query_host::Error,
> {
    let mailbox = d.insert(Mailbox { label: 1 })?;
    Ok((d.insert(Message { mailbox, size: 1 })?, mailbox))
}

worth_program! {
    pub struct Mail;
    name: "mail.program",



    declare: [Mailbox, Message, Body, Total, References, Edit, Probe, Link, SetMessageSize, UnrelateLink, ActDependenciesFollowLinksThroughBlobStorageAndReopen, ActDependenciesFollowLinksThroughBlobStorageAndReopen2, ActAFullCollectionInABlobSurvivesCheckpointAndReopen, ActANewRowDisclosedWithItsScopeLeavesOtherReadingsCached],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Mail> {
    worth_query_open::HomeBuilder::<Mail>::new(RamMedia::new(disk), config())
        .bind_producer::<Body>(|r, id| {
            let size = r.read_field(id, Message::SIZE)?;
            Ok(vec![42; usize::try_from(size).unwrap()])
        })
        .bind_producer::<Total>(|r, id| {
            let mut total = 0;
            for target in r.outgoing::<Link>(id)? {
                let body = r.output::<Body>(target)?.expect("a settled message");
                total += u64::try_from(body.len()).unwrap();
            }
            Ok(total)
        })
        .bind_producer::<References>(|r, id| {
            Ok(u64::try_from(r.incoming::<Link>(id)?.len()).unwrap())
        })
        .bind_recipe::<Probe>(|c, message| Ok(c.view(*message).map(|_| 1)?))
        .open()
        .unwrap()
        .0
}

#[test]
fn dependencies_follow_links_through_blob_storage_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "writer", EDITOR);
    let reader = principal(&home, "reader", VIEWER);
    let session = home.session(who).unwrap();
    let ((left, right, other), _) = session
        .act(Run::fresh(
            ActDependenciesFollowLinksThroughBlobStorageAndReopen {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    let total = |home: &Home<Mail>| {
        home.session(who)
            .unwrap()
            .pin()
            .unwrap()
            .output::<Total>(left)
            .unwrap()
    };
    assert_eq!(total(&home), Some(0));
    session
        .act(Run::fresh(
            ActDependenciesFollowLinksThroughBlobStorageAndReopen2 { left, right, other },
        ))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(total(&home), Some(100_000));
    let pin = session.pin().unwrap();
    assert_eq!(pin.output::<References>(right).unwrap(), Some(1));
    assert_eq!(pin.output::<References>(other).unwrap(), Some(0));
    assert!(matches!(
        home.session(reader)
            .unwrap()
            .pin()
            .unwrap()
            .output::<Body>(right),
        Err(ref e) if e.code() == "HOST_WITHHELD"));
    drop(pin);
    drop(session);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let home = open(&disk);
    let session = home.session(who).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(pin.output::<Body>(right).unwrap(), Some(vec![42; 100_000]));
    let edit = |row, size| {
        session
            .act(Run::fresh(SetMessageSize { row, value: size }))
            .and_then(Acted::executed)
            .unwrap()
            .1
    };
    assert_eq!(edit(other, 7).derived().evaluated, 1);
    assert_eq!(edit(right, 2).derived().evaluated, 2);
    assert_eq!(total(&home), Some(2));
    assert_eq!(pin.output::<Total>(left).unwrap(), Some(100_000));
    session
        .act(Run::fresh(UnrelateLink {
            from: left,
            to: right,
        }))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(total(&home), Some(0));
    assert_eq!(edit(right, 8).derived().evaluated, 1);
}

#[test]
fn a_full_collection_in_a_blob_survives_checkpoint_and_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "writer", EDITOR);
    let (id, _) = home
        .session(who)
        .unwrap()
        .act(Run::fresh(
            ActAFullCollectionInABlobSurvivesCheckpointAndReopen {},
        ))
        .and_then(Acted::executed)
        .unwrap();
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(pin.output::<Body>(id).unwrap().unwrap().len(), 1 << 20);
}

#[test]
fn a_new_row_disclosed_with_its_scope_leaves_other_readings_cached() {
    for scoped in [false, true] {
        let home = open(&RamDisk::new());
        let who = principal(&home, "writer", EDITOR);
        let session = home.session(who).unwrap();
        let ((message, mailbox), _) = session
            .act(Run::fresh(
                ActANewRowDisclosedWithItsScopeLeavesOtherReadingsCached {},
            ))
            .and_then(Acted::executed)
            .unwrap();
        let read = || {
            let pin = session.pin().unwrap();
            let ask = || pin.once::<Probe>(message).unwrap();
            runs::<_, Probe, _>(&home, &pin, ask)
        };
        assert_eq!(read(), (1, 1));
        assert_eq!(read(), (1, 0));
        session
            .act(Run::fresh(Edit {
                ops: worth_query_decl::BoundedVec::new(vec![if scoped {
                    MailOp::Message { mailbox, size: 9 }
                } else {
                    MailOp::Mailbox { label: 2 }
                }])
                .unwrap(),
            }))
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(read(), (1, 0), "scoped {scoped}");
    }
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mail.probe", question = EntityRef<Message>, output = u64, reads(Message::SIZE), memo = none)]
pub struct Probe;
