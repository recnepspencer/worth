//! Linked messages in a mailbox. A digest uses the current body of each
//! linked message, including bodies materialized out of line.
mod default_workers;
mod nominal_identity;
mod ranked;
mod ranked_identity;
use super::fixture::{config, principal, EDITOR, VIEWER};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthProducer,
    WorthSchema,
};
use worth_query_host::{Acted, Error, Home, RamDisk, RamMedia, Run, Unproduced};

#[derive(WorthSchema)]
#[worth(entity = "mail.box")]
pub struct Mailbox {
    pub label: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "mail.message", disclosed_with = Mailbox)]
pub struct Message {
    pub mailbox: EntityRef<Mailbox>,
    #[worth(sensitive)]
    pub size: u32,
}

#[derive(WorthSchema)]
#[worth(relation = "mail.link", from = Message, to = Message)]
pub struct Link;

#[derive(WorthProducer)]
#[worth(producer = "mail.body", subject = Message, output = Vec<u8>, reads(Message::SIZE))]
pub struct Body;

#[derive(WorthProducer)]
#[worth(producer = "mail.total", subject = Message, output = u64, reads(Message::SIZE), outgoing(Link), uses(Body))]
pub struct Total;

#[derive(WorthProducer)]
#[worth(producer = "mail.references", subject = Message, output = u64, reads(Message::SIZE), incoming(Link))]
pub struct References;

#[derive(WorthAction)]
#[worth(action = "mail.edit", writes(Mailbox, Message, Link))]
pub struct Edit {}

worth_program! {
    pub struct Mail;
    name: "mail.program",
    entities: [Mailbox, Message],
    relations: [Link],
    actions: [Edit],
    producers: [Body, Total, References, Probe],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Mail> {
    Home::<Mail>::builder(RamMedia::new(disk), config())
        .produce::<Body, Message>(|r, id| {
            let size = r.field(id, Message::SIZE)?;
            Ok(vec![42; usize::try_from(size).unwrap()])
        })
        .produce::<Total, Message>(|r, id| {
            let mut total = 0;
            for target in r.neighbors::<Link>(id)? {
                let body = r
                    .produced::<Body, _>(target)?
                    .ok_or_else(|| Unproduced::refused("missing message"))?;
                total += u64::try_from(body.len()).unwrap();
            }
            Ok(total)
        })
        .produce::<References, Message>(|r, id| {
            Ok(u64::try_from(r.neighbors_in::<Link>(id)?.len()).unwrap())
        })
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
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
            .produced::<Total, _>(left)
            .unwrap()
    };
    assert_eq!(total(&home), Some(0));
    session
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            d.relate::<Link>(left, right)?;
            d.relate::<Link>(left, other)?;
            d.set(right, Message::SIZE, 100_000)
        })
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(total(&home), Some(100_000));
    let pin = session.pin().unwrap();
    assert_eq!(pin.produced::<References, _>(right).unwrap(), Some(1));
    assert_eq!(pin.produced::<References, _>(other).unwrap(), Some(0));
    assert!(matches!(
        home.session(reader)
            .unwrap()
            .pin()
            .unwrap()
            .produced::<Body, _>(right),
        Err(Error::Withheld { .. })
    ));
    drop(pin);
    drop(session);
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk);
    let session = home.session(who).unwrap();
    let pin = session.pin().unwrap();
    assert_eq!(
        pin.produced::<Body, _>(right).unwrap(),
        Some(vec![42; 100_000])
    );
    let edit = |row, size| {
        session
            .act::<Edit, _>(Run::Fresh, who, None, |d| d.set(row, Message::SIZE, size))
            .and_then(Acted::executed)
            .unwrap()
            .1
    };
    assert_eq!(edit(other, 7).derived().evaluated, 1);
    assert_eq!(edit(right, 2).derived().evaluated, 2);
    assert_eq!(total(&home), Some(2));
    assert_eq!(pin.produced::<Total, _>(left).unwrap(), Some(100_000));
    session
        .act::<Edit, _>(Run::Fresh, who, None, |d| d.unrelate::<Link>(left, right))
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
        .act::<Edit, _>(Run::Fresh, who, None, |d| {
            let mailbox = d.insert(Mailbox { label: 1 })?;
            d.insert(Message {
                mailbox,
                size: 1 << 20,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    home.checkpoint().unwrap();
    drop(home);
    let home = open(&disk);
    let pin = home.session(who).unwrap().pin().unwrap();
    assert_eq!(pin.produced::<Body, _>(id).unwrap().unwrap().len(), 1 << 20);
}

#[test]
fn a_new_row_disclosed_with_its_scope_leaves_other_readings_cached() {
    use worth_query_host::Reading;
    for scoped in [false, true] {
        let home = open(&RamDisk::new());
        let who = principal(&home, "writer", EDITOR);
        let session = home.session(who).unwrap();
        let ((message, mailbox), _) = session
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                let mailbox = d.insert(Mailbox { label: 1 })?;
                Ok((d.insert(Message { mailbox, size: 1 })?, mailbox))
            })
            .and_then(Acted::executed)
            .unwrap();
        let runs = std::cell::Cell::new(0);
        let read = || {
            let rows = [message.id()];
            let pin = session.pin().unwrap();
            pin.produce::<Probe>(Reading::for_rows(b"size", &rows), |r| {
                runs.set(runs.get() + 1);
                r.view(message).map(|_| 1)
            })
            .unwrap()
        };
        read();
        read();
        assert_eq!(runs.get(), 1);
        session
            .act::<Edit, _>(Run::Fresh, who, None, |d| {
                if scoped {
                    d.insert(Message { mailbox, size: 9 }).map(|_| ())
                } else {
                    d.insert(Mailbox { label: 2 }).map(|_| ())
                }
            })
            .and_then(Acted::executed)
            .unwrap();
        read();
        assert_eq!(runs.get(), 1, "scoped {scoped}");
    }
}

#[derive(WorthProducer)]
#[worth(producer = "mail.probe", evaluation = fresh, output = u64, reads(Message::SIZE))]
pub struct Probe;
