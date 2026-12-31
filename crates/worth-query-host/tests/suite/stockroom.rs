//! Structural storage through the consumer facades, including an imported child.
mod costing;
mod kits;
mod linked_picks;
pub(crate) mod on_hand;
mod order_check;
mod pick_order;
mod waves;
mod zones;

use super::fixture::{config, principal, OWNER};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{
    decode_admitted, encode_column, worth_program, BoundedVec, BranchAuthorization, CanonicalF64,
    DecodeBudget, EntityRef, FieldDecl, Label, ProgramDecl, ProgramParts, RebacPolicy, References,
    Timestamp, ValueError, WorthAction, WorthBinaryValue, WorthEntity, WorthMultikeyIndex,
    WorthProducer, WorthQuery, WorthSchema,
};
use worth_query_host::{Acted, Home, RamDisk, RamMedia, Run, SnapshotRead};

#[derive(WorthSchema)]
#[worth(entity = "stock.pick_list", structural)]
pub struct PickList {
    pub title: Label<80>,
    pub due: Timestamp,
}

#[derive(WorthSchema)]
#[worth(entity = "stock.bin", structural)]
pub struct Bin {
    #[worth(public_projection)]
    pub capacity: u32,
    pub private_count: u32,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(namespace = "stock.weights", structural)]
pub struct Weights {
    samples: BoundedVec<Option<[CanonicalF64; 2]>, 3>,
}

mod lines {
    use super::{Bin, PickList, Weights};
    use worth_query_decl::{EntityRef, Label, WorthSchema};

    #[derive(WorthSchema)]
    #[worth(entity = "stock.pick_line", disclosed_with = PickList, via = list, unique(list, title))]
    pub struct PickLine {
        pub list: EntityRef<PickList>,
        #[worth(link = PicksFrom)]
        pub bin: EntityRef<Bin>,
        pub quantity: u32,
        #[worth(index(ordered))]
        pub title: Label<16>,
        pub note: Option<Label<200>>,
        pub weights: Weights,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "stock.picks_from", from = PickLine, to = Bin, max_out = 1, on_delete = block)]
    pub struct PicksFrom;
}
use lines::{PickLine, PicksFrom};

#[derive(WorthMultikeyIndex)]
#[worth(index = "stock.titles", on = PickLine, bm25(title))]
pub struct Titles;

#[derive(WorthQuery)]
#[worth(query = "stock.lines", from = PickLine, public, order_by(title), select(title), limit = 20)]
pub struct Lines;

#[derive(WorthProducer)]
#[worth(producer = "stock.fits", subject = PickLine, output = bool, uses(Display), labels(PickLine::TITLE), linked(PicksFrom, Bin::CAPACITY), reads(PickLine::{QUANTITY, TITLE}))]
pub struct Fits;

#[derive(WorthProducer)]
#[worth(producer = "stock.display", subject = PickLine, output = bool, labels(PickLine::TITLE), reads(PickLine::TITLE))]
pub struct Display;

#[derive(WorthAction)]
#[worth(action = "stock.pack", writes(PickList, PickLine, Bin))]
pub struct Pack {}

worth_program! {
    pub struct Stockroom;
    name: "stock.room",
    entities: [PickList,PickLine,Bin],
    relations: [PicksFrom],
    producers: [Fits,Display],
    actions: [Pack],
    queries: [Lines],
    indexes: [Titles],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Stockroom> {
    Home::<Stockroom>::builder(RamMedia::new(disk), config())
        .produce::<Fits>(move |reads, line| {
            calls.fetch_add(1, Ordering::Relaxed);
            let quantity = reads.field(line, PickLine::QUANTITY)?;
            if quantity == 0 {
                reads.field(line, PickLine::TITLE)?;
            } else if quantity == 1 {
                reads.output::<Display>(line)?;
            }
            Ok(reads
                .linked_field::<PicksFrom, _, _>(line, Bin::CAPACITY)?
                .is_some_and(|n| quantity <= n))
        })
        .produce::<Display>(|reads, line| {
            Ok(reads
                .field(line, PickLine::TITLE)?
                .as_str()
                .starts_with("Blue"))
        })
        .open()
        .unwrap()
        .0
}

fn list() -> PickList {
    PickList {
        title: Label::new("Morning").unwrap(),
        due: Timestamp::from_unix_micros(4),
    }
}
fn line(list: EntityRef<PickList>, bin: EntityRef<Bin>, title: &str) -> PickLine {
    PickLine {
        list,
        bin,
        quantity: 2,
        title: Label::new(title).unwrap(),
        note: None,
        weights: Weights {
            samples: BoundedVec::new(vec![Some([CanonicalF64::ZERO; 2])]).unwrap(),
        },
    }
}

#[test]
fn forwarding_a_display_output_requires_its_labels_at_assembly() {
    #[derive(WorthProducer)]
    #[worth(producer = "stock.forward", subject = PickLine, output = bool, uses(Display))]
    pub struct Forward;
    worth_program! {
        pub struct MissingLabels;
        name: "stock.missing_labels", entities: [PickList, PickLine, Bin],
        relations: [PicksFrom], producers: [Display, Forward],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    let error = ProgramDecl::of::<MissingLabels>().unwrap_err().to_string();
    assert!(
        error.contains("stock.forward") && error.contains("declare labels"),
        "{error}"
    );
}

#[test]
fn labels_are_unique_per_owner_and_queryable_after_reopen() {
    let disk = RamDisk::new();
    let (a, b, bin, first) = {
        let home = open(&disk, Arc::default());
        let who = principal(&home, "picker", OWNER);
        let s = home.session(who).unwrap();
        let ((a, b, bin, first), _) = s
            .act::<Pack, _>(Run::Fresh, who, None, |d| {
                let bin = d.insert(Bin {
                    capacity: 3,
                    private_count: 7,
                })?;
                let a = d.insert(list())?;
                let b = d.insert(list())?;
                Ok((a, b, bin, d.insert(line(a, bin, "Blue crate"))?))
            })
            .and_then(Acted::executed)
            .unwrap();
        let head = s.pin().unwrap().commit();
        let duplicate = s
            .act::<Pack, _>(Run::Fresh, who, None, |d| {
                d.insert(line(a, bin, "Blue crate"))
            })
            .and_then(Acted::executed)
            .unwrap_err();
        assert!(duplicate.to_string().contains("uniqueness"), "{duplicate}");
        assert_eq!(s.pin().unwrap().commit(), head);
        s.act::<Pack, _>(Run::Fresh, who, None, |d| {
            d.insert(line(b, bin, "Blue crate"))?;
            d.insert(line(a, bin, "Amber crate"))
        })
        .and_then(Acted::executed)
        .unwrap();
        // Both a direct label read and a forwarded output are declared.
        for quantity in [0, 1, 2] {
            s.act::<Pack, _>(Run::Fresh, who, None, |d| {
                d.set(first, PickLine::QUANTITY, quantity)
            })
            .and_then(Acted::executed)
            .unwrap();
            assert_eq!(
                s.pin().unwrap().produced::<Fits>(first).unwrap(),
                Some(true)
            );
        }
        (a, b, bin, first)
    };
    let home = open(&disk, Arc::default());
    let who = principal(&home, "picker", OWNER);
    let s = home.session(who).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.row(first).unwrap().quantity, 2);
    assert!(pin.edge::<PicksFrom>(first, bin).unwrap());
    assert_eq!(pin.produced::<Fits>(first).unwrap(), Some(true));
    assert_eq!(pin.produced::<Display>(first).unwrap(), Some(true));
    let page = pin.query(Lines).unwrap();
    let titles: Vec<_> = page
        .rows()
        .iter()
        .map(|r| r.value(PickLine::TITLE).unwrap().present().unwrap())
        .collect();
    assert_eq!(
        titles.iter().map(Label::as_str).collect::<Vec<_>>(),
        ["Amber crate", "Blue crate", "Blue crate"]
    );
    let hits = pin.search::<Titles>(&["blue"], 5).unwrap();
    let owners: std::collections::BTreeSet<_> = hits
        .iter()
        .map(|hit| pin.row(hit.row().id().unwrap()).unwrap().list)
        .collect();
    assert_eq!(owners, [a, b].into());
    let stats = || home.diagnostics().settlement_stats::<Fits>(None).unwrap();
    let before = stats();
    s.act::<Pack, _>(Run::Fresh, who, None, |d| {
        d.set(first, PickLine::TITLE, Label::new("Green crate")?)
    })
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(stats().since(before).unwrap().settlement.executions, 0);
    assert_eq!(
        s.pin().unwrap().produced::<Display>(first).unwrap(),
        Some(false)
    );
    s.act::<Pack, _>(Run::Fresh, who, None, |d| d.set(bin, Bin::CAPACITY, 1))
        .and_then(Acted::executed)
        .unwrap();
    assert_eq!(
        s.pin().unwrap().produced::<Fits>(first).unwrap(),
        Some(false)
    );
}

#[test]
fn ten_times_more_unrelated_lists_never_replay_their_producers() {
    for unrelated in [1, 10] {
        let calls = Arc::new(AtomicUsize::default());
        let home = open(&RamDisk::new(), calls.clone());
        let who = principal(&home, "picker", OWNER);
        let s = home.session(who).unwrap();
        let (first, _) = s
            .act::<Pack, _>(Run::Fresh, who, None, |d| {
                let bin = d.insert(Bin {
                    capacity: 3,
                    private_count: 0,
                })?;
                for _ in 0..unrelated {
                    let owner = d.insert(list())?;
                    d.insert(line(owner, bin, "Other"))?;
                }
                let owner = d.insert(list())?;
                d.insert(line(owner, bin, "Selected"))
            })
            .and_then(Acted::executed)
            .unwrap();
        assert_eq!(calls.swap(0, Ordering::Relaxed), unrelated + 1);
        s.act::<Pack, _>(Run::Fresh, who, None, |d| {
            d.set(first, PickLine::QUANTITY, 4)
        })
        .and_then(Acted::executed)
        .unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(
            s.pin().unwrap().produced::<Fits>(first).unwrap(),
            Some(false)
        );
    }
}

#[test]
fn nested_structural_values_check_bounds_depth_and_cumulative_items() {
    assert_eq!(Label::<2>::new("é").unwrap().as_str(), "é");
    assert!(Label::<1>::new("é").is_err());
    let mut over = encode_column(&Label::<2>::new("ab").unwrap())
        .unwrap()
        .into_vec();
    over[8..12].copy_from_slice(&3u32.to_le_bytes());
    over.push(b'c');
    assert!(decode_admitted::<Label<2>>(&over, DecodeBudget::STORED).is_err());
    assert!(CanonicalF64::from_f64(f64::INFINITY).is_err());
    assert!(CanonicalF64::from_f64(f64::NAN).is_err());
    assert!(BoundedVec::<_, 2>::new(vec![1u32, 2, 3]).is_err());
    let samples = BoundedVec::new(vec![Some([CanonicalF64::ZERO; 2]), None]).unwrap();
    let value = Weights { samples };
    let bytes = encode_column(&value).unwrap();
    let read = |depth, items| {
        decode_admitted::<Weights>(
            bytes.as_bytes(),
            DecodeBudget::new(bytes.as_bytes().len(), depth, items),
        )
    };
    assert_eq!(read(64, 2).unwrap(), value);
    assert!(matches!(
        read(64, 1),
        Err(ValueError::OverBudget { maximum: 1, .. })
    ));
    assert!(matches!(
        read(2, 2),
        Err(ValueError::OverBudget { maximum: 2, .. })
    ));
    let mut forged = encode_column(&BoundedVec::<u32, 2>::new(vec![1, 2]).unwrap())
        .unwrap()
        .into_vec();
    forged[8..12].copy_from_slice(&3u32.to_le_bytes());
    forged.extend(3u32.to_le_bytes());
    assert!(matches!(
        decode_admitted::<BoundedVec<u32, 2>>(&forged, DecodeBudget::STORED),
        Err(ValueError::OutOfRange { what: "BoundedVec" })
    ));
}

#[test]
fn descriptor_vectors_cover_imported_children() {
    use super::lean_vectors::{definition, items, numbers};
    use worth_query_decl::{BoundedString, EntityDecl, RowScope};
    let lean = include_str!("../../../../proofs/lean/relational/ReferenceAdmission.lean");
    let flags = [
        References::None,
        References::Entities,
        References::Names,
        References::Both,
        References::Unknown,
    ];
    let actual: Vec<_> = flags
        .iter()
        .flat_map(|a| flags.iter().map(move |b| a.combine(*b)))
        .collect();
    let expected: Vec<_> = numbers(definition(lean, "unionVector"))
        .into_iter()
        .map(|v| flags[v as usize])
        .collect();
    assert_eq!(actual, expected);

    // A downstream table can arrive independently, including a correctly
    // typed owner slot with an ordinary profile or an altered field list.
    const OWNER_FIELD: FieldDecl = FieldDecl::of::<EntityRef<PickList>>("list");
    const IMPORT: EntityDecl = EntityDecl::new(
        "stock.pick_line",
        PickLine::ENTITY.table(),
        1,
        RowScope::Branch,
    )
    .disclosed_with("stock.pick_list", PickList::ENTITY.table(), 0);
    macro_rules! accept {
        ($row:expr,$ty:ty) => {{
            const PARTS: ProgramParts = ProgramParts {
                entities: &[
                    PickList::ENTITY,
                    $row.fields(&[OWNER_FIELD, FieldDecl::of::<Option<$ty>>("note")])
                        .unique(&[])
                        .indexes(&[]),
                ],
                ..ProgramParts::EMPTY
            };
            ProgramDecl::assemble("stock", 1, &PARTS).is_ok()
        }};
    }
    let observed = [
        accept!(PickLine::ENTITY, Label<8>),
        accept!(PickLine::ENTITY, BoundedString<8>),
        accept!(IMPORT, u32),
        accept!(PickLine::ENTITY, EntityRef<PickList>),
        accept!(PickLine::ENTITY, [u8; 4]),
        accept!(PickLine::ENTITY, [u32; 4]),
    ];
    let expected: Vec<_> = items(definition(lean, "admissionVector"))
        .iter()
        .map(|s| s.parse::<bool>().unwrap())
        .collect();
    assert_eq!(observed.as_slice(), expected);
}

#[test]
fn reopening_never_reinterprets_text_or_a_different_label_bound() {
    use worth_query_decl::BoundedString;
    #[derive(WorthSchema)]
    #[worth(entity = "stock.pick_list")]
    pub struct OldList {
        pub title: BoundedString<80>,
        pub due: Timestamp,
    }
    #[derive(WorthSchema)]
    #[worth(entity = "stock.pick_list", structural)]
    pub struct ShortList {
        pub title: Label<8>,
        pub due: Timestamp,
    }
    macro_rules! lists {
        ($program:ident, $row:ident) => {
            worth_program! {
                pub struct $program;
                name: "stock.lists",
                entities: [$row],
                authorization: BranchAuthorization::all_from(RebacPolicy::new()),
            }
        };
    }
    lists!(Old, OldList);
    lists!(Short, ShortList);
    lists!(Current, PickList);
    let disk = RamDisk::new();
    drop(Home::<Current>::open(RamMedia::new(&disk), config()).unwrap());
    for error in [
        Home::<Old>::open(RamMedia::new(&disk), config())
            .err()
            .unwrap(),
        Home::<Short>::open(RamMedia::new(&disk), config())
            .err()
            .unwrap(),
    ] {
        assert!(
            error
                .to_string()
                .contains("incompatible index or derived declarations"),
            "{error}"
        );
    }
    Home::<Current>::open(RamMedia::new(&disk), config()).unwrap();
}

#[test]
fn structural_closure_follows_outputs_from_earlier_ranks() {
    #[derive(WorthSchema)]
    #[worth(entity = "stock.slot", disclosed_with = PickList, via = list)]
    struct Slot {
        list: EntityRef<PickList>,
        position: u64,
    }

    #[derive(WorthProducer)]
    #[worth(producer = "stock.prior", subject = Slot, output = bool, rank = Slot::POSITION, owner = Slot::LIST)]
    struct Prior;

    #[derive(WorthProducer)]
    #[worth(producer = "stock.next", subject = Slot, output = bool, rank = Slot::POSITION, owner = Slot::LIST, uses_earlier(Prior))]
    struct Next;

    let parts = ProgramParts {
        entities: &[PickList::ENTITY, Slot::ENTITY, payloads::Vendor::ENTITY],
        ..ProgramParts::EMPTY
    };
    ProgramDecl::assemble(
        "stock",
        1,
        &ProgramParts {
            producers: &[Next::PRODUCER, Prior::PRODUCER],
            ..parts
        },
    )
    .unwrap();

    // An imported producer with the same name can read an ordinary class.
    #[derive(WorthProducer)]
    #[worth(producer = "stock.prior", subject = payloads::Vendor, output = bool, reads(payloads::Vendor::NAME))]
    struct Imported;
    let error = ProgramDecl::assemble(
        "stock",
        1,
        &ProgramParts {
            producers: &[Next::PRODUCER, Imported::PRODUCER],
            ..parts
        },
    )
    .unwrap_err()
    .to_string();
    assert!(
        error
            .contains("stock.pick_list -> stock.slot -> stock.next -> stock.prior -> stock.vendor"),
        "{error}"
    );
}

#[test]
fn a_structural_link_cannot_read_a_private_projection() {
    use worth_query_decl::WorthRelation;
    #[derive(WorthProducer)]
    #[worth(producer = "stock.spy", subject = PickLine, output = bool, linked(PicksFrom, Bin::PRIVATE_COUNT), reads(PickLine::{QUANTITY, TITLE}))]
    struct Spy;
    let parts = ProgramParts {
        entities: &[PickList::ENTITY, PickLine::ENTITY, Bin::ENTITY],
        relations: &[PicksFrom::RELATION],
        producers: &[Spy::PRODUCER],
        ..ProgramParts::EMPTY
    };
    let error = ProgramDecl::assemble("stock", 1, &parts)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("stock.bin.private_count") && error.contains("public_projection"),
        "{error}"
    );
}

mod payloads {
    use super::*;
    use worth_query_decl::{BoundedString, InlineBytes, WorthRelation};

    // The target is deliberately ordinary. Only the outgoing payload
    // inherits the line's disclosure profile.
    #[derive(WorthSchema)]
    #[worth(entity = "stock.vendor")]
    pub struct Vendor {
        pub name: BoundedString<32>,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "stock.text", from = PickLine, to = Vendor, identifiable)]
    pub struct TextNote {
        pub note: BoundedString<32>,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "stock.bytes", from = PickLine, to = Vendor, identifiable)]
    pub struct ByteNote {
        pub note: InlineBytes<32>,
    }

    #[derive(WorthSchema)]
    #[worth(relation = "stock.history", from = PickLine, to = Vendor, identifiable)]
    pub struct History {
        #[worth(weak_ref = "retired vendor")]
        pub previous: EntityRef<Vendor>,
    }

    #[test]
    fn structural_children_reject_text_bytes_and_weak_references_on_outgoing_edges() {
        let parts = ProgramParts {
            entities: &[
                PickList::ENTITY,
                PickLine::ENTITY,
                Bin::ENTITY,
                Vendor::ENTITY,
            ],
            ..ProgramParts::EMPTY
        };
        for (relations, name, field) in [
            (
                &[PicksFrom::RELATION, TextNote::RELATION],
                "stock.text",
                "note",
            ),
            (
                &[PicksFrom::RELATION, ByteNote::RELATION],
                "stock.bytes",
                "note",
            ),
            (
                &[PicksFrom::RELATION, History::RELATION],
                "stock.history",
                "previous",
            ),
        ] {
            let error = ProgramDecl::assemble("stock", 1, &ProgramParts { relations, ..parts })
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&format!("stock.pick_list -> stock.pick_line -> {name}"))
                    && error.contains(field),
                "{error}"
            );
        }
    }

    macro_rules! orders {
        ($module:ident, $bound:literal) => {
            mod $module {
                use super::*;
                #[derive(WorthSchema)]
                #[worth(relation = "stock.order", from = PickList, to = Vendor, identifiable)]
                pub struct Order {
                    pub title: Label<$bound>,
                }
                #[derive(WorthAction)]
                #[worth(action = "stock.order_from", writes(PickList, Vendor, Order))]
                pub struct OrderFrom {}
                worth_program! {
                    pub struct Orders;
                    name: "stock.orders", entities: [PickList, Vendor], relations: [Order],
                    actions: [OrderFrom], authorization: BranchAuthorization::all_from(RebacPolicy::new()),
                }
            }
        };
    }
    orders!(wide, 32);
    orders!(narrow, 4);

    #[test]
    fn a_structural_edge_to_an_ordinary_target_binds_the_payload_label_bound_on_reopen() {
        let disk = RamDisk::new();
        let (order, vendor) = {
            let home = Home::<wide::Orders>::open(RamMedia::new(&disk), config())
                .unwrap()
                .0;
            let who = principal(&home, "buyer", OWNER);
            let s = home.session(who).unwrap();
            let (ends, _) = s
                .act::<wide::OrderFrom, _>(Run::Fresh, who, None, |draft| {
                    let order = draft.insert(list())?;
                    let vendor = draft.insert(Vendor {
                        name: BoundedString::new("Acme")?,
                    })?;
                    draft.relate_identified(
                        order,
                        vendor,
                        wide::Order {
                            title: Label::new("Blue crate")?,
                        },
                    )?;
                    Ok((order, vendor))
                })
                .and_then(Acted::executed)
                .unwrap();
            ends
        };
        let error = Home::<narrow::Orders>::open(RamMedia::new(&disk), config())
            .err()
            .unwrap();
        assert!(
            error
                .to_string()
                .contains("incompatible index or derived declarations"),
            "{error}"
        );
        let home = Home::<wide::Orders>::open(RamMedia::new(&disk), config())
            .unwrap()
            .0;
        let who = principal(&home, "buyer", OWNER);
        assert!(home
            .session(who)
            .unwrap()
            .pin()
            .unwrap()
            .edge::<wide::Order>(order, vendor)
            .unwrap());
    }
}
