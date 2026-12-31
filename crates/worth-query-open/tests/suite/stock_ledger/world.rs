//! Public stock ledger shared with the allocation court.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthAction, WorthEntity, WorthKey,
    WorthProducer, WorthQuery,
};
use worth_query_decl::{WorthNameRole, WorthNamingScheme};
use worth_query_host::Home;
use worth_query_open::{HomeConfig, NamePlan, RamDisk, RamMedia};
#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthNameRole)]
#[worth(name = "stock.roles")]
#[repr(u16)]
pub enum Role {
    Side = 1,
}
#[derive(WorthNamingScheme)]
#[worth(name="stock.lot_names",entity=Lot,role=Role)]
pub struct LotNames;
#[derive(WorthEntity)]
#[worth(name="stock.allocation",disclosed_with=Book,via=book)]
pub struct Allocation {
    pub book: EntityRef<Book>,
    #[worth(link=Assigned)]
    pub lot: EntityRef<Lot>,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.assigned",from=Allocation,to=Lot,max_out=1,on_delete=block)]
pub struct Assigned;

#[derive(WorthEntity)]
#[worth(name = "stock.book")]
pub struct Book {
    pub year: u64,
}
#[derive(WorthEntity)]
#[worth(name="stock.receipt",disclosed_with=Book,via=book)]
pub struct ReceiptRow {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub active: bool,
}
#[derive(WorthEntity)]
#[worth(name="stock.issue",disclosed_with=Book,via=book)]
pub struct Issue {
    pub book: EntityRef<Book>,
    pub number: u64,
    pub count: u64,
    pub bound: bool,
}
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd, WorthKey)]
#[worth(name="stock.number",version=1,life=owner)]
pub struct Number(pub u64);
#[derive(WorthEntity)]
#[worth(name="stock.lot",disclosed_with=Book,via=book,emitted_key=Number)]
pub struct Lot {
    pub book: EntityRef<Book>,
    pub units: u64,
}
#[derive(WorthEntity)]
#[worth(name="stock.posting",disclosed_with=Book,via=book,local_key=Number)]
pub struct Posting {
    pub book: EntityRef<Book>,
    #[worth(link=Debit)]
    pub lot: Option<EntityRef<Lot>>,
    pub units: u64,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.debit",from=Posting,to=Lot,max_out=1,on_delete=block)]
pub struct Debit;
#[derive(worth_query_decl::WorthRelation)]
#[worth(name="stock.reserved",from=Posting,to=Lot,max_out=1,on_delete=block)]
pub struct Reserved;
#[derive(WorthProducer)]
#[worth(name="stock.receive", subject = ReceiptRow, output=u64, emits(Lot), reads(ReceiptRow::{ACTIVE, NUMBER}))]
pub struct Receive;
#[derive(WorthProducer)]
#[worth(name="stock.post", subject = Issue, output=u64, emits(Posting,Reserved), targets(Lot), reads(Issue::{BOUND, COUNT, NUMBER}))]
pub struct Post;
#[derive(WorthAction)]
#[worth(name = "stock.edit", writes(Book, ReceiptRow, Issue, Allocation))]
pub struct Edit {}
#[derive(WorthQuery)]
#[worth(name="stock.postings",from=Posting,public,order_by(units),limit=500)]
pub struct Postings;
#[derive(WorthQuery)]
#[worth(name="stock.lots",from=Lot,public,order_by(units),limit=100)]
pub struct Lots;
worth_program! {
    pub struct Ledger;
    name:"stock.home", entities:[Book,ReceiptRow,Issue,Lot,Posting,Allocation], relations:[Debit,Reserved,Assigned],naming:[LotNames],
    producers:[Receive,Post], actions:[Edit],queries:[Postings,Lots],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}
pub fn open(disk: &RamDisk, config: HomeConfig, calls: &Arc<AtomicUsize>) -> Home<Ledger> {
    try_open(RamMedia::new(disk), config, calls).unwrap()
}

pub fn try_open(
    media: RamMedia,
    config: HomeConfig,
    calls: &Arc<AtomicUsize>,
) -> Result<Home<Ledger>, worth_query_host::Error> {
    let calls = calls.clone();
    worth_query_open::HomeBuilder::<Ledger>::new(media, config)
        .bind_row_producer::<Receive>(|r, id, rows| {
            let n = r.read_field(id, ReceiptRow::NUMBER)?;
            if r.read_field(id, ReceiptRow::ACTIVE)? {
                let slot = rows.put(Number(n), NewLot { units: 20 })?;
                if matches!(n, 77 | 78) {
                    rows.name(slot, NamePlan::renewable_birth::<LotNames>(&Number(77)))?;
                }
            }
            Ok(n)
        })
        .bind_row_producer::<Post>(move |r, id, rows| {
            calls.fetch_add(1, Ordering::SeqCst);
            let n = r.read_field(id, Issue::NUMBER)?;
            let count = r.read_field(id, Issue::COUNT)?;
            let bound = r.read_field(id, Issue::BOUND)?;
            let target = rows.target::<Lot>(Number(n))?;
            for i in 0..count {
                let lot = bound.then(|| target.clone().into());
                let p = rows.put(Number(i), NewPosting { lot, units: 2 })?;
                if !bound {
                    rows.link::<Reserved>(p.into(), target.clone().into())?;
                }
            }
            Ok(n)
        })
        .open()
        .map(|(home, _)| home)
}
