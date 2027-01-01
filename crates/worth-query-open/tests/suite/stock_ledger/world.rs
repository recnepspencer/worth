//! Public stock ledger shared with the allocation court.
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};
use worth_query_decl::{advanced_naming::WorthNameRole, advanced_naming::WorthNamingScheme};
use worth_query_decl::{
    worth_program, BranchAuthorization, EntityRef, RebacPolicy, WorthEntity, WorthKey,
    WorthProducer,
};
use worth_query_host::{Draft, Error, Home};
use worth_query_open::{advanced_naming::NamePlan, HomeConfig, RamDisk, RamMedia};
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
#[worth_query_host::action(name = "stock.seed_book", writes(Book, ReceiptRow, Issue))]
pub fn seed_book(
    d: &mut Draft<'_, Ledger, SeedBook>,
    two_receipts: bool,
) -> Result<(EntityRef<Book>, EntityRef<ReceiptRow>, EntityRef<Issue>), Error> {
    let book = d.insert(Book { year: 2026 })?;
    let receipt = d.insert(ReceiptRow {
        book,
        number: 1,
        active: true,
    })?;
    if two_receipts {
        d.insert(ReceiptRow {
            book,
            number: 2,
            active: true,
        })?;
    }
    let issue = d.insert(Issue {
        book,
        number: 1,
        count: 1,
        bound: true,
    })?;
    Ok((book, receipt, issue))
}

#[worth_query_host::action(name = "stock.add_issue", writes(Issue))]
pub fn add_issue(
    d: &mut Draft<'_, Ledger, AddIssue>,
    book: EntityRef<Book>,
    number: u64,
    count: u64,
    bound: bool,
) -> Result<EntityRef<Issue>, Error> {
    d.insert(Issue {
        book,
        number,
        count,
        bound,
    })
}

#[worth_query_host::action(name = "stock.set_receipt_active", writes(ReceiptRow::ACTIVE))]
pub fn set_receipt_active(
    d: &mut Draft<'_, Ledger, SetReceiptActive>,
    receipt: EntityRef<ReceiptRow>,
    active: bool,
) -> Result<(), Error> {
    d.set(receipt, ReceiptRow::ACTIVE, active)
}

#[worth_query_host::action(name = "stock.transfer_receipt", writes(ReceiptRow))]
pub fn transfer_receipt(
    d: &mut Draft<'_, Ledger, TransferReceipt>,
    book: EntityRef<Book>,
    old_receipt: EntityRef<ReceiptRow>,
    number: u64,
) -> Result<EntityRef<ReceiptRow>, Error> {
    d.set(old_receipt, ReceiptRow::ACTIVE, false)?;
    d.insert(ReceiptRow {
        book,
        number,
        active: true,
    })
}

#[worth_query_host::action(name = "stock.insert_allocation", writes(Allocation))]
pub fn insert_allocation(
    d: &mut Draft<'_, Ledger, InsertAllocation>,
    book: EntityRef<Book>,
    lot: EntityRef<Lot>,
) -> Result<EntityRef<Allocation>, Error> {
    d.insert(Allocation { book, lot })
}

#[worth_query_host::action(name = "stock.delete_allocation", writes(Allocation))]
pub fn delete_allocation(
    d: &mut Draft<'_, Ledger, DeleteAllocation>,
    allocation: EntityRef<Allocation>,
) -> Result<(), Error> {
    d.delete(allocation)
}

#[worth_query_host::action(name = "stock.seed_receipt", writes(Book, ReceiptRow))]
pub fn seed_receipt(
    d: &mut Draft<'_, Ledger, SeedReceipt>,
    number: u64,
) -> Result<(EntityRef<Book>, EntityRef<ReceiptRow>), Error> {
    let book = d.insert(Book { year: 2026 })?;
    let receipt = d.insert(ReceiptRow {
        book,
        number,
        active: true,
    })?;
    Ok((book, receipt))
}

#[worth_query_host::action(name = "stock.seed_receipt_and_issue", writes(Book, ReceiptRow, Issue))]
pub fn seed_receipt_and_issue(
    d: &mut Draft<'_, Ledger, SeedReceiptAndIssue>,
    number: u64,
    bound: bool,
) -> Result<(EntityRef<Book>, EntityRef<ReceiptRow>, EntityRef<Issue>), Error> {
    let book = d.insert(Book { year: 2026 })?;
    let receipt = d.insert(ReceiptRow {
        book,
        number,
        active: true,
    })?;
    let issue = d.insert(Issue {
        book,
        number,
        count: 1,
        bound,
    })?;
    Ok((book, receipt, issue))
}

#[worth_query_host::action(name = "stock.delete_issue", writes(Issue))]
pub fn delete_issue(
    d: &mut Draft<'_, Ledger, DeleteIssue>,
    issue: EntityRef<Issue>,
) -> Result<(), Error> {
    d.delete(issue)
}

#[worth_query_host::action(name = "stock.set_issue_bound", writes(Issue::BOUND))]
pub fn set_issue_bound(
    d: &mut Draft<'_, Ledger, SetIssueBound>,
    issue: EntityRef<Issue>,
    bound: bool,
) -> Result<(), Error> {
    d.set(issue, Issue::BOUND, bound)
}

#[worth_query_host::action(name = "stock.set_receipt_number", writes(ReceiptRow::NUMBER))]
pub fn set_receipt_number(
    d: &mut Draft<'_, Ledger, SetReceiptNumber>,
    receipt: EntityRef<ReceiptRow>,
    number: u64,
) -> Result<(), Error> {
    d.set(receipt, ReceiptRow::NUMBER, number)
}

#[worth_query_host::action(name = "stock.add_many_issues", writes(Issue))]
pub fn add_many_issues(
    d: &mut Draft<'_, Ledger, AddManyIssues>,
    book: EntityRef<Book>,
    number: u64,
    count: u64,
    bound: bool,
) -> Result<worth_query_decl::BoundedVec<EntityRef<Issue>, 65536>, Error> {
    let mut issues = Vec::new();
    for _ in 0..count {
        issues.push(d.insert(Issue {
            book,
            number,
            count: 1,
            bound,
        })?);
    }
    Ok(worth_query_decl::BoundedVec::new(issues)?)
}

#[worth_query_host::action(
    name = "stock.clear_issues_and_deactivate",
    writes(Issue, ReceiptRow::ACTIVE)
)]
pub fn clear_issues_and_deactivate(
    d: &mut Draft<'_, Ledger, ClearIssuesAndDeactivate>,
    issues: worth_query_decl::BoundedVec<EntityRef<Issue>, 4096>,
    receipt: EntityRef<ReceiptRow>,
) -> Result<(), Error> {
    for issue in issues.as_slice().iter().cloned() {
        d.delete(issue)?;
    }
    d.set(receipt, ReceiptRow::ACTIVE, false)
}

#[worth_query_host::action(name = "stock.reissue_both", writes(ReceiptRow::NUMBER, Issue::NUMBER))]
pub fn reissue_both(
    d: &mut Draft<'_, Ledger, ReissueBoth>,
    receipt: EntityRef<ReceiptRow>,
    issue: EntityRef<Issue>,
    number: u64,
) -> Result<(), Error> {
    d.set(receipt, ReceiptRow::NUMBER, number)?;
    d.set(issue, Issue::NUMBER, number)
}

#[worth_query_host::action(name = "stock.clear_issue_and_receipt", writes(Issue, ReceiptRow))]
pub fn clear_issue_and_receipt(
    d: &mut Draft<'_, Ledger, ClearIssueAndReceipt>,
    issue: EntityRef<Issue>,
    receipt: EntityRef<ReceiptRow>,
) -> Result<(), Error> {
    d.delete(issue)?;
    d.delete(receipt)
}

#[worth_query_host::action(name = "stock.insert_book", writes(Book))]
pub fn insert_book(
    d: &mut Draft<'_, Ledger, InsertBook>,
    year: u64,
) -> Result<EntityRef<Book>, Error> {
    d.insert(Book { year })
}

#[worth_query_host::action(name = "stock.set_book_year", writes(Book::YEAR))]
pub fn set_book_year(
    d: &mut Draft<'_, Ledger, SetBookYear>,
    book: EntityRef<Book>,
    year: u64,
) -> Result<(), Error> {
    d.set(book, Book::YEAR, year)
}

#[worth_query_host::action(name = "stock.insert_receipt", writes(ReceiptRow))]
pub fn insert_receipt(
    d: &mut Draft<'_, Ledger, InsertReceipt>,
    book: EntityRef<Book>,
    number: u64,
    active: bool,
) -> Result<EntityRef<ReceiptRow>, Error> {
    d.insert(ReceiptRow {
        book,
        number,
        active,
    })
}

#[worth_query_host::action(name = "stock.seed_inactive_receipt", writes(Book, ReceiptRow))]
pub fn seed_inactive_receipt(
    d: &mut Draft<'_, Ledger, SeedInactiveReceipt>,
    number: u64,
) -> Result<(EntityRef<Book>, EntityRef<ReceiptRow>), Error> {
    let book = d.insert(Book { year: 2026 })?;
    let receipt = d.insert(ReceiptRow {
        book,
        number,
        active: false,
    })?;
    Ok((book, receipt))
}

#[worth_query_host::action(name = "stock.seed_receipt_and_other_book", writes(Book, ReceiptRow))]
pub fn seed_receipt_and_other_book(
    d: &mut Draft<'_, Ledger, SeedReceiptAndOtherBook>,
) -> Result<(EntityRef<Book>, EntityRef<ReceiptRow>, EntityRef<Book>), Error> {
    let book = d.insert(Book { year: 2026 })?;
    let receipt = d.insert(ReceiptRow {
        book,
        number: 7,
        active: true,
    })?;
    let other = d.insert(Book { year: 2020 })?;
    Ok((book, receipt, other))
}

#[worth_query_host::action(name = "stock.activate_and_issue", writes(ReceiptRow::ACTIVE, Issue))]
pub fn activate_and_issue(
    d: &mut Draft<'_, Ledger, ActivateAndIssue>,
    book: EntityRef<Book>,
    receipt: EntityRef<ReceiptRow>,
    number: u64,
) -> Result<EntityRef<Issue>, Error> {
    d.set(receipt, ReceiptRow::ACTIVE, true)?;
    d.insert(Issue {
        book,
        number,
        count: 1,
        bound: true,
    })
}

#[worth_query_host::action(
    name = "stock.activate_with_number",
    writes(ReceiptRow::ACTIVE, ReceiptRow::NUMBER)
)]
pub fn activate_with_number(
    d: &mut Draft<'_, Ledger, ActivateWithNumber>,
    receipt: EntityRef<ReceiptRow>,
    number: u64,
) -> Result<(), Error> {
    d.set(receipt, ReceiptRow::ACTIVE, true)?;
    d.set(receipt, ReceiptRow::NUMBER, number)
}

#[worth_query_host::action(name = "stock.rekey_and_spawn_receipt", writes(ReceiptRow))]
pub fn rekey_and_spawn_receipt(
    d: &mut Draft<'_, Ledger, RekeyAndSpawnReceipt>,
    book: EntityRef<Book>,
    receipt: EntityRef<ReceiptRow>,
    old_to: u64,
    new_num: u64,
) -> Result<EntityRef<ReceiptRow>, Error> {
    d.set(receipt, ReceiptRow::NUMBER, old_to)?;
    d.insert(ReceiptRow {
        book,
        number: new_num,
        active: true,
    })
}

#[worth_query_host::action(name = "stock.delete_and_rekey_receipt", writes(ReceiptRow))]
pub fn delete_and_rekey_receipt(
    d: &mut Draft<'_, Ledger, DeleteAndRekeyReceipt>,
    delete: EntityRef<ReceiptRow>,
    receipt: EntityRef<ReceiptRow>,
    number: u64,
) -> Result<(), Error> {
    d.delete(delete)?;
    d.set(receipt, ReceiptRow::NUMBER, number)
}

#[worth_query_host::action(name = "stock.set_allocation_lot", writes(Allocation::LOT))]
pub fn set_allocation_lot(
    d: &mut Draft<'_, Ledger, SetAllocationLot>,
    allocation: EntityRef<Allocation>,
    lot: EntityRef<Lot>,
) -> Result<(), Error> {
    d.set(allocation, Allocation::LOT, lot)
}

#[worth_query_decl::listing(name="stock.postings",from=Posting,public,order_by(units),limit=500)]
pub struct Postings;
#[worth_query_decl::listing(name="stock.lots",from=Lot,public,order_by(units),limit=100)]
pub struct Lots;
worth_program! {
    pub struct Ledger;
    name:"stock.home",

    declare: [
        Book, ReceiptRow, Issue, Lot, Posting, Allocation,
        Receive, Post,
        SeedBook, AddIssue, SetReceiptActive, TransferReceipt, InsertAllocation, DeleteAllocation,
        SeedReceipt, SeedReceiptAndIssue, DeleteIssue, SetIssueBound, SetReceiptNumber,
        AddManyIssues, ClearIssuesAndDeactivate, ReissueBoth, ClearIssueAndReceipt,
        InsertBook, SetBookYear, InsertReceipt, SeedInactiveReceipt, SeedReceiptAndOtherBook,
        ActivateAndIssue, ActivateWithNumber, RekeyAndSpawnReceipt, DeleteAndRekeyReceipt,
        SetAllocationLot,
        LotNames, Postings, Lots, Debit, Reserved, Assigned,
    ],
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
