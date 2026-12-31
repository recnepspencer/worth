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
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity,
    WorthProducer,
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

#[derive(WorthAction)]
#[worth(name = "mail.edit", writes(Mailbox, Message, Link))]
pub struct Edit {}

worth_program! {
    pub struct Mail;
    name: "mail.program",
    entities: [Mailbox, Message],
    relations: [Link],
    actions: [Edit],
    producers: [Body, Total, References], recipes: [Probe],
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
        .act(Run::fresh(who, Edit {}), |d, _| {
            let mailbox = d.insert(Mailbox { label: 1 })?;
            let left = d.insert(Message { mailbox, size: 1 })?;
            let right = d.insert(Message { mailbox, size: 3 })?;
            let mailbox = d.insert(Mailbox { label: 2 })?;
            let other = d.insert(Message { mailbox, size: 5 })?;
            Ok((left, right, other))
        })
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
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.relate::<Link>(left, right)?;
            d.relate::<Link>(left, other)?;
            d.set(right, Message::SIZE, 100_000)
        })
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
            .act(Run::fresh(who, Edit {}), |d, _| {
                d.set(row, Message::SIZE, size)
            })
            .and_then(Acted::executed)
            .unwrap()
            .1
    };
    assert_eq!(edit(other, 7).derived().evaluated, 1);
    assert_eq!(edit(right, 2).derived().evaluated, 2);
    assert_eq!(total(&home), Some(2));
    assert_eq!(pin.output::<Total>(left).unwrap(), Some(100_000));
    session
        .act(Run::fresh(who, Edit {}), |d, _| {
            d.unrelate::<Link>(left, right)
        })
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
        .act(Run::fresh(who, Edit {}), |d, _| {
            let mailbox = d.insert(Mailbox { label: 1 })?;
            d.insert(Message {
                mailbox,
                size: 1 << 20,
            })
        })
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
            .act(Run::fresh(who, Edit {}), |d, _| {
                let mailbox = d.insert(Mailbox { label: 1 })?;
                Ok((d.insert(Message { mailbox, size: 1 })?, mailbox))
            })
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
            .act(Run::fresh(who, Edit {}), |d, _| {
                if scoped {
                    d.insert(Message { mailbox, size: 9 }).map(|_| ())
                } else {
                    d.insert(Mailbox { label: 2 }).map(|_| ())
                }
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(read(), (1, 0), "scoped {scoped}");
    }
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mail.probe", question = EntityRef<Message>, output = u64, reads(Message::SIZE))]
pub struct Probe;
