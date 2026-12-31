//! A formula field whose source is long enough to be kept outside its row
//! (leading blanks are part of the source; the formula admits after them)
//! is cold after a reopen like any long field. A write beside it reads
//! none of its bytes, so a writer refused it learns nothing even when those
//! bytes are rotten, and is answered exactly as for a short source. Only a
//! written formula naming it reads it, and only for a writer who may.

use worth_query_decl::FormulaField;
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityId, EntityRef, RebacPolicy,
    WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::MediaCounterSnapshot;

use super::fixture::{config, principal, OWNER};

/// Leading blanks that push a source past the least a cell keeps outside
/// its row.
pub(super) const BLANKS: usize = 16 << 10;
/// More than any read of rows alone moves, and less than one long source.
pub(super) const ROWS_ALONE: u64 = 12 << 10;

#[derive(Clone, Debug, WorthEntity)]
#[worth(name = "cold_formula.quote")]
pub struct Quote {
    pub name: BoundedString<128>,
    pub base: i64,
    #[worth(sensitive)]
    pub margin: FormulaField<i64>,
    #[worth(sensitive)]
    pub total: FormulaField<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, WorthBinaryValue)]
#[worth(name = "cold_formula.op")]
#[repr(u8)]
pub enum QuoteOp {
    Insert {
        name: BoundedString<128>,
        base: i64,
        blanks: u32,
        margin: BoundedString<64>,
        total: BoundedString<64>,
    } = 1,
    SetName {
        row: EntityRef<Quote>,
        name: BoundedString<128>,
    } = 2,
    SetBase {
        row: EntityRef<Quote>,
        base: i64,
    } = 3,
    SetTotal {
        row: EntityRef<Quote>,
        total: BoundedString<64>,
    } = 4,
    InsertTotalBlanks {
        name: BoundedString<128>,
        base: i64,
        blanks: u32,
        margin: BoundedString<64>,
        total: BoundedString<64>,
    } = 5,
}

#[worth_query_host::action(name = "cold_formula.edit", writes(Quote))]
pub fn edit_quote(
    d: &mut Draft<'_, Quotes, Edit>,
    op: QuoteOp,
) -> Result<Option<EntityRef<Quote>>, Error> {
    match op {
        QuoteOp::Insert {
            name,
            base,
            blanks,
            margin,
            total,
        } => Ok(Some(d.insert(Quote {
            name,
            base,
            margin: source(blanks as usize, margin.as_str()),
            total: FormulaField::new(total.as_str()),
        })?)),
        QuoteOp::SetName { row, name } => {
            d.set(row, Quote::NAME, name)?;
            Ok(None)
        }
        QuoteOp::SetBase { row, base } => {
            d.set(row, Quote::BASE, base)?;
            Ok(None)
        }
        QuoteOp::SetTotal { row, total } => {
            d.set(row, Quote::TOTAL, FormulaField::new(total.as_str()))?;
            Ok(None)
        }
        QuoteOp::InsertTotalBlanks {
            name,
            base,
            blanks,
            margin,
            total,
        } => Ok(Some(d.insert(Quote {
            name,
            base,
            margin: FormulaField::new(margin.as_str()),
            total: source(blanks as usize, total.as_str()),
        })?)),
    }
}

pub type Edit = EditQuote;

worth_program! {
    pub struct Quotes;
    name: "cold_formula.quotes",
    version: 1,


    declare: [Quote, Edit],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// A writer who writes quotes but never reads their sensitive fields.
pub(super) const CLERK: &[Ability] = &[Ability::Read, Ability::Write];

fn open(disk: &RamDisk) -> Home<Quotes> {
    worth_query_open::HomeBuilder::<Quotes>::new(RamMedia::new(disk), config())
        .open()
        .unwrap()
        .0
}

pub(super) fn edit(
    session: &Session<Quotes>,
    op: QuoteOp,
) -> Result<Option<EntityRef<Quote>>, Error> {
    session
        .act(Run::fresh(Edit { op }))
        .and_then(Acted::executed)
        .map(|(done, _)| done)
}

/// `formula`, led by `blanks` blanks.
pub(super) fn source(blanks: usize, formula: &str) -> FormulaField<i64> {
    FormulaField::new(format!("{}{formula}", " ".repeat(blanks)))
}

/// A home holding one quote whose margin is `margin` led by `blanks`
/// blanks, reopened cold, with every byte the home keeps outside its rows
/// rotten.
fn rotten(blanks: usize, margin: &str) -> (RamDisk, Home<Quotes>, [EntityId; 2], EntityRef<Quote>) {
    let disk = RamDisk::new();
    let home = open(&disk);
    let owner = principal(&home, "engineer", OWNER);
    let clerk = principal(&home, "clerk", CLERK);
    let session = home.session(owner).unwrap();
    let row = edit(
        &session,
        QuoteOp::Insert {
            name: BoundedString::new("bracket").unwrap(),
            base: 40,
            blanks: blanks as u32,
            margin: BoundedString::new(margin).unwrap(),
            total: BoundedString::new("=base + 1").unwrap(),
        },
    )
    .unwrap()
    .unwrap();
    drop(session);
    worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
    home.close().unwrap();
    drop(home);
    let home = open(&disk);
    let mut spilled = 0;
    for n in 1..=8 {
        let name = format!("blobs/segments/{n:016}.seg");
        if let Some(len) = disk.contents(&name).map(|bytes| bytes.len()) {
            spilled += usize::from(disk.corrupt(&name, len / 2, &[0xFF; 64]));
        }
    }
    assert_eq!(spilled > 0, blanks > 0, "only a long source is kept apart");
    (disk, home, [owner, clerk], row)
}

/// What `write` moved of the home's media.
fn moved<T>(home: &Home<Quotes>, write: impl FnOnce() -> T) -> (T, MediaCounterSnapshot) {
    let before = worth_query_ops::OpsHome::new(home).media_counters();
    let done = write();
    (
        done,
        worth_query_ops::OpsHome::new(home)
            .media_counters()
            .since(&before),
    )
}

/// What the engineer and the clerk get from writing beside the margin,
/// and the media reads it took.
fn sibling_writes(blanks: usize) -> (String, u64, u64) {
    let (_disk, home, [owner, clerk], row) = rotten(blanks, "=1");
    let attempt = |who: EntityId| {
        let session = home.session(who).unwrap();
        let named = edit(
            &session,
            QuoteOp::SetName {
                row,
                name: BoundedString::new("bracket b").unwrap(),
            },
        );
        let based = edit(&session, QuoteOp::SetBase { row, base: 41 });
        let totalled = edit(
            &session,
            QuoteOp::SetTotal {
                row,
                total: BoundedString::new("=base * 2").unwrap(),
            },
        );
        format!("{named:?} {based:?} {totalled:?}")
    };
    let (answers, reads) = moved(&home, || format!("{} | {}", attempt(owner), attempt(clerk)));
    (answers, reads.reads, reads.read_bytes)
}

#[test]
fn writes_beside_a_cold_rotten_formula_source_read_none_of_it_and_answer_as_for_a_short_one() {
    let (short, short_reads, short_bytes) = sibling_writes(0);
    let (long, long_reads, long_bytes) = sibling_writes(BLANKS);
    assert!(!short.contains("Err"), "{short}");
    assert_eq!(short, long);
    assert_eq!(short_reads, long_reads);
    assert!(
        short_bytes < ROWS_ALONE && long_bytes < ROWS_ALONE,
        "{short_bytes} {long_bytes}"
    );
}

/// A written formula naming a cold source still reads it to admit: a cycle
/// through it is refused, a writer refused it is refused alike for a long
/// source or a short one and reads none of its bytes.
#[test]
fn a_written_formula_naming_a_cold_source_reads_it_only_for_a_writer_who_may() {
    let cyclic = |blanks: usize| {
        let disk = RamDisk::new();
        let home = open(&disk);
        let owner = principal(&home, "engineer", OWNER);
        let session = home.session(owner).unwrap();
        let row = edit(
            &session,
            QuoteOp::Insert {
                name: BoundedString::new("bracket").unwrap(),
                base: 40,
                blanks: blanks as u32,
                margin: BoundedString::new("=total + 1").unwrap(),
                total: BoundedString::new("=base + 1").unwrap(),
            },
        )
        .unwrap()
        .unwrap();
        drop(session);
        worth_query_ops::OpsHome::new(&home).checkpoint().unwrap();
        home.close().unwrap();
        drop(home);
        let home = open(&disk);
        let session = home.session(owner).unwrap();
        let closed = edit(
            &session,
            QuoteOp::SetTotal {
                row,
                total: BoundedString::new("=margin + 1").unwrap(),
            },
        );
        format!("{closed:?}")
    };
    let (short, long) = (cyclic(0), cyclic(BLANKS));
    assert!(short.contains("Formula"), "{short}");
    assert_eq!(
        short.replace(&" ".repeat(BLANKS), ""),
        long.replace(&" ".repeat(BLANKS), "")
    );

    let refused = |blanks: usize| {
        let (_disk, home, [_, clerk], row) = rotten(blanks, "=1");
        let session = home.session(clerk).unwrap();
        let (named, reads) = moved(&home, || {
            edit(
                &session,
                QuoteOp::SetTotal {
                    row,
                    total: BoundedString::new("=margin + 1").unwrap(),
                },
            )
        });
        (format!("{named:?}"), reads.read_bytes)
    };
    let ((short, short_bytes), (long, long_bytes)) = (refused(0), refused(BLANKS));
    assert!(short.contains("withheld"), "{short}");
    assert_eq!(short, long);
    assert!(
        short_bytes < ROWS_ALONE && long_bytes < ROWS_ALONE,
        "{long_bytes}"
    );
}
