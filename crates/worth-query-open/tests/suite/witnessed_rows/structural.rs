//! A watch on a part follows its contacts through a settled-to-entity join.
use crate::suite::fixture::{config, principal, EDITOR};
use std::collections::BTreeMap;
use worth_query_decl::lowering::SettledRef;
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthIndex,
    WorthPairProducer, WorthSettledRow,
};
use worth_query_host::{action, Draft, Error, Home, PairQuery, Session};
use worth_query_open::{HomeBuilder, RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "line.part", structural)]
pub struct Part {
    pub position: u64,
}

#[derive(WorthEntity)]
#[worth(name = "line.watch", disclosed_with = Part)]
pub struct Watch {
    pub part: EntityRef<Part>,
}

#[derive(WorthIndex)]
#[worth(name = "line.positions", on = Part, ordered(position))]
pub struct Positions;

#[derive(WorthSettledRow)]
#[worth(name = "line.contact", key(left, right), witnessed_by(left, right))]
pub struct Contact {
    pub left: EntityRef<Part>,
    pub right: EntityRef<Part>,
    pub position: u64,
}

#[derive(WorthPairProducer)]
#[worth(name = "line.touch", left = Positions, right = Positions, row = Contact, reads(Part::POSITION))]
pub struct Touch;

#[derive(WorthIndex)]
#[worth(name = "line.contacts", on = Contact, ordered(left))]
pub struct Contacts;

#[derive(WorthIndex)]
#[worth(name = "line.watches", on = Watch, ordered(part))]
pub struct Watches;

#[derive(WorthSettledRow)]
#[worth(
    name = "line.notice",
    key(contact, watch),
    witnessed_by(contact, watch)
)]
pub struct Notice {
    pub contact: SettledRef<Contact>,
    pub watch: EntityRef<Watch>,
    pub position: u64,
}

#[derive(WorthPairProducer)]
#[worth(name = "line.notify", left = Contacts, right = Watches, row = Notice, reads(Contact::POSITION))]
pub struct Notify;

#[action(name = "line.seed", writes(Part, Watch))]
pub fn seed(
    d: &mut Draft<'_, Line, Seed>,
) -> Result<
    (
        EntityRef<Part>,
        EntityRef<Part>,
        EntityRef<Part>,
        EntityRef<Watch>,
    ),
    Error,
> {
    let mut parts = [
        d.insert(Part { position: 7 })?,
        d.insert(Part { position: 7 })?,
        d.insert(Part { position: 7 })?,
    ];
    // Self-joins put the lesser end on the left.
    parts.sort();
    let watch = d.insert(Watch { part: parts[0] })?;
    let [anchor, moving, removed] = parts;
    Ok((anchor, moving, removed, watch))
}

#[action(name = "line.relocate", writes(Part))]
pub fn relocate(
    d: &mut Draft<'_, Line, Relocate>,
    part: EntityRef<Part>,
    position: Option<u64>,
) -> Result<(), Error> {
    match position {
        Some(at) => d.set(part, Part::POSITION, at),
        None => d.delete(part),
    }
}

worth_program! {
    pub struct Line;
    name: "line.program",
    declare: [Part, Watch, Positions, Contact, Touch, Contacts, Watches, Notice, Notify, Seed, Relocate],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Line> {
    HomeBuilder::<Line>::new(RamMedia::new(disk), config())
        .bind_pair_producer::<Touch>(
            |reads, left, _| {
                Ok(Some(ContactOpen {
                    position: reads.read_field(left, Part::POSITION)?,
                }))
            },
            (),
        )
        .bind_pair_producer::<Notify>(
            |reads, contact, _| {
                Ok(Some(NoticeOpen {
                    position: reads.read_field(contact, Contact::POSITION)?,
                }))
            },
            (),
        )
        .open()
        .unwrap()
        .0
}

#[test]
fn structural_pair_keys_follow_moves_and_deletions_across_cold_reopen() {
    let disk = RamDisk::new();
    let home = open(&disk);
    let who = principal(&home, "author", EDITOR);
    let author = home.session(who).unwrap();
    let (anchor, moving, removed, watch) = author.act(Seed {}).unwrap();
    let notices = |session: &Session<Line>, expected: &[EntityRef<Part>]| {
        let pin = session.pin().unwrap();
        let contacts = pin
            .pairs::<Touch>(PairQuery::Left(anchor))
            .unwrap()
            .complete()
            .unwrap();
        let ends: BTreeMap<_, _> = contacts
            .into_iter()
            .map(|(id, row)| {
                let row = row.decode().unwrap();
                assert_eq!(row.left, anchor);
                (id, row.right)
            })
            .collect();
        let rows = pin
            .pairs::<Notify>(PairQuery::Right(watch))
            .unwrap()
            .complete()
            .unwrap();
        let observed: BTreeMap<_, _> = rows
            .into_iter()
            .map(|(id, row)| {
                let row = row.decode().unwrap();
                assert_eq!((row.watch, row.position), (watch, 7));
                (ends[&row.contact], (id, row.contact))
            })
            .collect();
        assert_eq!(ends.len(), expected.len());
        assert_eq!(observed.keys().copied().collect::<Vec<_>>(), expected);
        observed
    };
    notices(&author, &[moving, removed]);
    author
        .act(Relocate {
            part: moving,
            position: Some(8),
        })
        .unwrap();
    notices(&author, &[removed]);
    author
        .act(Relocate {
            part: moving,
            position: Some(7),
        })
        .unwrap();
    notices(&author, &[moving, removed]);
    author
        .act(Relocate {
            part: removed,
            position: None,
        })
        .unwrap();
    let before = notices(&author, &[moving]);
    drop(author);
    home.close().unwrap();
    drop(home);

    let reopened = open(&disk);
    assert_eq!(notices(&reopened.session(who).unwrap(), &[moving]), before);
}
