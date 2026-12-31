use super::*;
use worth_query_ops::OpsReadExt;

#[test]
fn labels_are_unique_per_owner_and_queryable_after_reopen() {
    let disk = RamDisk::new();
    let (a, b, bin, first) = {
        let home = open(&disk, Arc::default());
        let who = principal(&home, "picker", OWNER);
        let s = home.session(who).unwrap();
        let (seeded, _) = s
            .act(Run::fresh(Pack::ops([
                PackOp::InsertBin {
                    capacity: 3,
                    private_count: 7,
                },
                PackOp::InsertList,
                PackOp::InsertList,
                PackOp::InsertLineOnLastListAndBin {
                    list_idx: 0,
                    title: Label::new("Blue crate").unwrap(),
                },
            ])))
            .and_then(Acted::executed)
            .unwrap();
        let (a, b, bin, first) = (
            seeded.lists[0],
            seeded.lists[1],
            seeded.bins[0],
            seeded.lines[0],
        );
        let head = s.pin().unwrap().commit();
        let duplicate = s
            .act(Run::fresh(Pack::ops([PackOp::InsertLine {
                list: a,
                bin,
                title: Label::new("Blue crate").unwrap(),
            }])))
            .and_then(Acted::executed)
            .unwrap_err();
        assert!(duplicate.to_string().contains("uniqueness"), "{duplicate}");
        assert_eq!(s.pin().unwrap().commit(), head);
        s.act(Run::fresh(Pack::ops([
            PackOp::InsertLine {
                list: b,
                bin,
                title: Label::new("Blue crate").unwrap(),
            },
            PackOp::InsertLine {
                list: a,
                bin,
                title: Label::new("Amber crate").unwrap(),
            },
        ])))
        .and_then(Acted::executed)
        .unwrap();
        // Both a direct label read and a forwarded output are declared.
        for quantity in [0, 1, 2] {
            s.act(Run::fresh(Pack::ops([PackOp::SetLineQuantity {
                line: first,
                quantity,
            }])))
            .and_then(Acted::executed)
            .unwrap();
            assert_eq!(s.pin().unwrap().output::<Fits>(first).unwrap(), Some(true));
        }
        (a, b, bin, first)
    };
    let home = open(&disk, Arc::default());
    let who = principal(&home, "picker", OWNER);
    let s = home.session(who).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.row(first).unwrap().quantity, 2);
    assert!(pin.edge::<PicksFrom>(first, bin).unwrap());
    assert_eq!(pin.output::<Fits>(first).unwrap(), Some(true));
    assert_eq!(pin.output::<Display>(first).unwrap(), Some(true));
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
    let stats = || {
        worth_query_ops::OpsHome::new(&home)
            .diagnostics()
            .settlement_stats::<Fits>(None)
            .unwrap()
    };
    let before = stats();
    s.act(Run::fresh(Pack::ops([PackOp::SetLineTitle {
        line: first,
        title: Label::new("Green crate").unwrap(),
    }])))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(stats().since(before).unwrap().settlement.executions, 0);
    assert_eq!(
        s.pin().unwrap().output::<Display>(first).unwrap(),
        Some(false)
    );
    s.act(Run::fresh(Pack::ops([PackOp::SetBinCapacity {
        bin,
        capacity: 1,
    }])))
    .and_then(Acted::executed)
    .unwrap();
    assert_eq!(s.pin().unwrap().output::<Fits>(first).unwrap(), Some(false));
}

#[test]
fn ten_times_more_unrelated_lists_never_replay_their_producers() {
    for unrelated in [1, 10] {
        let calls = Arc::new(AtomicUsize::default());
        let home = open(&RamDisk::new(), calls.clone());
        let who = principal(&home, "picker", OWNER);
        let s = home.session(who).unwrap();
        let (seeded, _) = s
            .act(Run::fresh(Pack::ops([
                PackOp::InsertBin {
                    capacity: 3,
                    private_count: 0,
                },
                PackOp::InsertUnrelatedLists {
                    count: unrelated as u32,
                },
            ])))
            .and_then(Acted::executed)
            .unwrap();
        let first = *seeded.lines.last().unwrap();
        assert_eq!(calls.swap(0, Ordering::Relaxed), unrelated + 1);
        s.act(Run::fresh(Pack::ops([PackOp::SetLineQuantity {
            line: first,
            quantity: 4,
        }])))
        .and_then(Acted::executed)
        .unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert_eq!(s.pin().unwrap().output::<Fits>(first).unwrap(), Some(false));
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
    use super::super::lean_vectors::{definition, items, numbers};
    use worth_query_decl::lowering::EntityDecl;
    use worth_query_decl::{lowering::RowScope, BoundedString};
    let lean = include_str!("../../../../../proofs/lean/relational/ReferenceAdmission.lean");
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
            const PARTS: ProgramParts = ProgramParts::new().entities(&[
                PickList::ENTITY,
                $row.fields(&[OWNER_FIELD, FieldDecl::of::<Option<$ty>>("note")])
                    .unique(&[])
                    .indexes(&[]),
            ]);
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
    #[derive(WorthEntity)]
    #[worth(name = "stock.pick_list")]
    pub struct OldList {
        pub title: BoundedString<80>,
        pub due: Timestamp,
    }
    #[derive(WorthEntity)]
    #[worth(name = "stock.pick_list", structural)]
    pub struct ShortList {
        pub title: Label<8>,
        pub due: Timestamp,
    }
    macro_rules! lists {
        ($program:ident, $row:ident) => {
            worth_program! {
                        pub struct $program;
                        name: "stock.lists",


            declare: [$row],
            authorization: BranchAuthorization::all_from(RebacPolicy::new()),
                    }
        };
    }
    lists!(Old, OldList);
    lists!(Short, ShortList);
    lists!(Current, PickList);
    let disk = RamDisk::new();
    drop(
        worth_query_open::HomeBuilder::<Current>::new(RamMedia::new(&disk), config())
            .open()
            .unwrap(),
    );
    for error in [
        worth_query_open::HomeBuilder::<Old>::new(RamMedia::new(&disk), config())
            .open()
            .err()
            .unwrap(),
        worth_query_open::HomeBuilder::<Short>::new(RamMedia::new(&disk), config())
            .open()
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
    worth_query_open::HomeBuilder::<Current>::new(RamMedia::new(&disk), config())
        .open()
        .unwrap();
}

#[test]
fn structural_closure_follows_outputs_from_earlier_ranks() {
    #[derive(WorthEntity)]
    #[worth(name = "stock.slot", disclosed_with = PickList, via = list)]
    struct Slot {
        list: EntityRef<PickList>,
        position: u64,
    }

    #[derive(WorthProducer)]
    #[worth(name = "stock.prior", subject = Slot, output = bool, rank = Slot::POSITION, owner = Slot::LIST)]
    struct Prior;

    #[derive(WorthProducer)]
    #[worth(name = "stock.next", subject = Slot, output = bool, rank = Slot::POSITION, owner = Slot::LIST, uses_earlier(Prior))]
    struct Next;

    let parts =
        ProgramParts::new().entities(&[PickList::ENTITY, Slot::ENTITY, payloads::Vendor::ENTITY]);
    ProgramDecl::assemble(
        "stock",
        1,
        &parts.producers(&[Next::PRODUCER, Prior::PRODUCER]),
    )
    .unwrap();

    // An imported producer with the same name can read an ordinary class.
    #[derive(WorthProducer)]
    #[worth(name = "stock.prior", subject = payloads::Vendor, output = bool, reads(payloads::Vendor::NAME))]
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
    use worth_query_decl::lowering::WorthRelation;
    #[derive(WorthProducer)]
    #[worth(name = "stock.spy", subject = PickLine, output = bool, linked(PicksFrom, Bin::PRIVATE_COUNT), reads(PickLine::{QUANTITY, TITLE}))]
    struct Spy;
    let parts = ProgramParts::new()
        .entities(&[PickList::ENTITY, PickLine::ENTITY, Bin::ENTITY])
        .relations(&[PicksFrom::RELATION])
        .producers(&[Spy::PRODUCER]);
    let error = ProgramDecl::assemble("stock", 1, &parts)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("stock.bin.private_count") && error.contains("public_projection"),
        "{error}"
    );
}
