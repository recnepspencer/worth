//! Structural storage through the consumer facades, including an imported child.
use worth_query_ops::{OpsDraftAdvancedExt, OpsReadExt};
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
use worth_query_decl::lowering::{
    decode_admitted, encode_column, DecodeBudget, ValueError, WorthEntity, WorthProducer,
};
use worth_query_decl::{
    lowering::FieldDecl, lowering::ProgramParts, lowering::References, worth_program, BoundedVec,
    BranchAuthorization, CanonicalF64, EntityRef, Label, ProgramDecl, RebacPolicy, Timestamp,
    WorthAction, WorthBinaryValue, WorthEntity, WorthIndex, WorthProducer, WorthQuery,
};
use worth_query_host::{Home, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

#[derive(WorthEntity)]
#[worth(name = "stock.pick_list", structural)]
pub struct PickList {
    pub title: Label<80>,
    pub due: Timestamp,
}

#[derive(WorthEntity)]
#[worth(name = "stock.bin", structural)]
pub struct Bin {
    #[worth(public_projection)]
    pub capacity: u32,
    pub private_count: u32,
}

#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "stock.weights", structural)]
pub struct Weights {
    samples: BoundedVec<Option<[CanonicalF64; 2]>, 3>,
}

mod lines {
    use super::{Bin, PickList, Weights};
    use worth_query_decl::{EntityRef, Label, WorthEntity};

    #[derive(WorthEntity)]
    #[worth(name = "stock.pick_line", disclosed_with = PickList, via = list, unique(list, title))]
    pub struct PickLine {
        pub list: EntityRef<PickList>,
        #[worth(link = PicksFrom)]
        pub bin: EntityRef<Bin>,
        pub quantity: u32,
        pub title: Label<16>,
        pub note: Option<Label<200>>,
        pub weights: Weights,
    }

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "stock.picks_from", from = PickLine, to = Bin, max_out = 1, on_delete = block)]
    pub struct PicksFrom;
}
use lines::{PickLine, PicksFrom};

#[derive(WorthIndex)]
#[worth(name = "stock.titles", on = PickLine, bm25(title))]
pub struct Titles;

#[derive(WorthQuery)]
#[worth(name = "stock.lines", from = PickLine, public, order_by(title), select(title), limit = 20)]
pub struct Lines;

#[derive(WorthProducer)]
#[worth(name = "stock.fits", subject = PickLine, output = bool, uses(Display), labels(PickLine::TITLE), linked(PicksFrom, Bin::CAPACITY), reads(PickLine::{QUANTITY, TITLE}))]
pub struct Fits;

#[derive(WorthProducer)]
#[worth(name = "stock.display", subject = PickLine, output = bool, labels(PickLine::TITLE), reads(PickLine::TITLE))]
pub struct Display;

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "stock.pack_op")]
#[repr(u8)]
pub enum PackOp {
    InsertBin {
        capacity: u32,
        private_count: u32,
    } = 1,
    InsertList = 2,
    InsertLine {
        list: EntityRef<PickList>,
        bin: EntityRef<Bin>,
        title: Label<16>,
    } = 3,
    InsertLineOnLastListAndBin {
        list_idx: u32,
        title: Label<16>,
    } = 4,
    InsertUnrelatedLists {
        count: u32,
    } = 5,
    SetLineQuantity {
        line: EntityRef<PickLine>,
        quantity: u32,
    } = 6,
    SetLineTitle {
        line: EntityRef<PickLine>,
        title: Label<16>,
    } = 7,
    SetBinCapacity {
        bin: EntityRef<Bin>,
        capacity: u32,
    } = 8,
}

#[derive(Debug, Default, Clone, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.pack_out",version=1,life=owner)]
pub struct PackOut {
    pub bins: worth_query_decl::BoundedVec<EntityRef<Bin>, 4096>,
    pub lists: worth_query_decl::BoundedVec<EntityRef<PickList>, 4096>,
    pub lines: worth_query_decl::BoundedVec<EntityRef<PickLine>, 4096>,
}

#[derive(WorthAction)]
#[worth(name = "stock.pack", writes(PickList, PickLine, Bin))]
pub struct Pack {
    pub ops: worth_query_decl::BoundedVec<PackOp, 4096>,
}

impl Pack {
    pub fn ops(ops: impl Into<Vec<PackOp>>) -> Self {
        Self {
            ops: worth_query_decl::BoundedVec::new(ops.into()).unwrap(),
        }
    }
}

impl worth_query_host::InstalledAction<Stockroom> for Pack {
    type Made = PackOut;
    type Refusal = worth_query_host::Error;

    fn apply(
        d: &mut worth_query_host::Draft<'_, Stockroom, Self>,
        input: Self,
        _resources: &(),
    ) -> Result<Self::Made, Self::Refusal> {
        let mut out = PackOut::default();
        for op in input.ops.as_slice().iter().cloned() {
            match op {
                PackOp::InsertBin {
                    capacity,
                    private_count,
                } => {
                    out.bins.try_push(d.insert(Bin {
                        capacity,
                        private_count,
                    })?)?;
                }
                PackOp::InsertList => {
                    out.lists.try_push(d.insert(list())?)?;
                }
                PackOp::InsertLine { list, bin, title } => {
                    out.lines
                        .try_push(d.insert(line(list, bin, title.as_str()))?)?;
                }
                PackOp::InsertLineOnLastListAndBin { list_idx, title } => {
                    let bin = *out.bins.last().unwrap();
                    let lst = out.lists[list_idx as usize];
                    out.lines
                        .try_push(d.insert(line(lst, bin, title.as_str()))?)?;
                }
                PackOp::InsertUnrelatedLists { count } => {
                    let bin = *out.bins.last().unwrap();
                    for _ in 0..count {
                        let owner = d.insert(list())?;
                        out.lines.try_push(d.insert(line(owner, bin, "Other"))?)?;
                    }
                    let owner = d.insert(list())?;
                    out.lines
                        .try_push(d.insert(line(owner, bin, "Selected"))?)?;
                }
                PackOp::SetLineQuantity { line, quantity } => {
                    d.set(line, PickLine::QUANTITY, quantity)?;
                }
                PackOp::SetLineTitle { line, title } => {
                    d.set(line, PickLine::TITLE, title)?;
                }
                PackOp::SetBinCapacity { bin, capacity } => {
                    d.set(bin, Bin::CAPACITY, capacity)?;
                }
            }
        }
        Ok(out)
    }
}

worth_program! {
    pub struct Stockroom;
    name: "stock.room",




    declare: [Titles, PickList,PickLine,Bin, Fits,Display, Pack, Lines, PicksFrom],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, calls: Arc<AtomicUsize>) -> Home<Stockroom> {
    worth_query_open::HomeBuilder::<Stockroom>::new(RamMedia::new(disk), config())
        .bind_producer::<Fits>(move |reads, line| {
            calls.fetch_add(1, Ordering::Relaxed);
            let quantity = reads.read_field(line, PickLine::QUANTITY)?;
            if quantity == 0 {
                reads.read_field(line, PickLine::TITLE)?;
            } else if quantity == 1 {
                reads.output::<Display>(line)?;
            }
            Ok(reads
                .linked_field::<PicksFrom, _, _>(line, Bin::CAPACITY)?
                .is_some_and(|n| quantity <= n))
        })
        .bind_producer::<Display>(|reads, line| {
            Ok(reads
                .read_field(line, PickLine::TITLE)?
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
    #[worth(name = "stock.forward", subject = PickLine, output = bool, uses(Display))]
    pub struct Forward;
    worth_program! {
        pub struct MissingLabels;
        name: "stock.missing_labels",


    declare: [PickList, PickLine, Bin, Display, Forward, PicksFrom],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }
    let error = ProgramDecl::of::<MissingLabels>().unwrap_err().to_string();
    assert!(
        error.contains("stock.forward") && error.contains("declare labels"),
        "{error}"
    );
}

mod payloads {
    use super::*;
    use worth_query_decl::lowering::WorthRelation;
    use worth_query_decl::{BoundedString, InlineBytes};

    // The target is deliberately ordinary. Only the outgoing payload
    // inherits the line's disclosure profile.
    #[derive(WorthEntity)]
    #[worth(name = "stock.vendor")]
    pub struct Vendor {
        pub name: BoundedString<32>,
    }

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "stock.text", from = PickLine, to = Vendor, identifiable)]
    pub struct TextNote {
        pub note: BoundedString<32>,
    }

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "stock.bytes", from = PickLine, to = Vendor, identifiable)]
    pub struct ByteNote {
        pub note: InlineBytes<32>,
    }

    #[derive(worth_query_decl::WorthRelation)]
    #[worth(name = "stock.history", from = PickLine, to = Vendor, identifiable)]
    pub struct History {
        #[worth(weak_ref = "retired vendor")]
        pub previous: EntityRef<Vendor>,
    }

    #[test]
    fn structural_children_reject_text_bytes_and_weak_references_on_outgoing_edges() {
        let parts = ProgramParts::new().entities(&[
            PickList::ENTITY,
            PickLine::ENTITY,
            Bin::ENTITY,
            Vendor::ENTITY,
        ]);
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
                #[derive(worth_query_decl::WorthRelation)]
                #[worth(name = "stock.order", from = PickList, to = Vendor, identifiable)]
                pub struct Order {
                    pub title: Label<$bound>,
                }
                #[worth_query_host::action(
                    name = "stock.order_from",
                    writes(PickList, Vendor, Order)
                )]
                pub fn order_from(
                    draft: &mut worth_query_host::Draft<'_, Orders, OrderFrom>,
                    vendor_name: BoundedString<32>,
                    title: Label<$bound>,
                ) -> Result<(EntityRef<PickList>, EntityRef<Vendor>), worth_query_host::Error> {
                    let order = draft.insert(list())?;
                    let vendor = draft.insert(Vendor { name: vendor_name })?;
                    draft.relate_identified(order, vendor, Order { title })?;
                    Ok((order, vendor))
                }
                worth_program! {
                                pub struct Orders;
                                name: "stock.orders",

                declare: [PickList, Vendor, OrderFrom, Order],
                authorization: BranchAuthorization::all_from(RebacPolicy::new()),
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
            let home =
                worth_query_open::HomeBuilder::<wide::Orders>::new(RamMedia::new(&disk), config())
                    .open()
                    .unwrap()
                    .0;
            let who = principal(&home, "buyer", OWNER);
            let s = home.session(who).unwrap();
            let ends = s
                .act(wide::OrderFrom {
                    vendor_name: BoundedString::new("Acme").unwrap(),
                    title: Label::new("Blue crate").unwrap(),
                })
                .unwrap();
            ends
        };
        let error =
            worth_query_open::HomeBuilder::<narrow::Orders>::new(RamMedia::new(&disk), config())
                .open()
                .err()
                .unwrap();
        assert!(
            error
                .to_string()
                .contains("incompatible index or derived declarations"),
            "{error}"
        );
        let home =
            worth_query_open::HomeBuilder::<wide::Orders>::new(RamMedia::new(&disk), config())
                .open()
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

mod labels;
