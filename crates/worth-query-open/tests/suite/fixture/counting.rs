//! What the suites ask of the cad program's parts, and the one recipe that
//! answers it. A suite that must watch or hold a run installs its own
//! closure around [`count_parts`].
use worth_query_decl::lowering::{decode_admitted, encode_column, DecodeBudget, NoRefusal};
use worth_query_decl::{EntityId, EntityRef, WorthBinaryValue};
use worth_query_host::SnapshotRead;
use worth_query_host::{Confined, Demanded, Home, RawBytes};
use worth_query_open::{HomeBuilder, HomeConfig, Media};

use super::{Cad, Costly, Part, PartsAtX, PartsByName, TurnedDown};

/// The number a question wants.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue)]
#[worth(name = "cad.count")]
#[repr(u8)]
pub enum Count {
    /// Parts on the first page by name.
    Page = 1,
    /// Parts the reader sees.
    All = 2,
    /// The `x` of the first part by name, or zero without one.
    First = 13,
    /// Parts at this `x`.
    AtX(i64) = 3,
    /// Parts on the first page of costly ones.
    Costly = 4,
    /// The part's `x`. The part must be there.
    X(EntityRef<Part>) = 5,
    /// The part's cost, or zero where it is withheld.
    Cost(EntityRef<Part>) = 6,
    /// One where the part exists.
    Exists(EntityRef<Part>) = 7,
    /// The `x` of every one of these the reader sees.
    SumX(Vec<EntityRef<Part>>) = 8,
    /// Existing parts in this range of slots.
    Slots(u64, u64) = 9,
    /// This number, read from nothing.
    Constant(u64) = 10,
    /// The answers to all of these together, each [`packed`].
    Sum(Vec<RawBytes>) = 11,
    /// The same through a chain of this many questions, which ends at `X`.
    Below(EntityRef<Part>, u32) = 12,
}

/// `tag` tells apart questions that want the same number.
#[derive(Clone, Debug, PartialEq, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "cad.counting")]
pub struct Counting {
    pub count: Count,
    pub tag: u32,
}

/// A question as one operand of another. A type that holds itself has no
/// layout to fingerprint.
pub fn packed(question: &impl WorthBinaryValue) -> RawBytes {
    RawBytes::try_new(encode_column(question).unwrap().into_vec()).unwrap()
}

pub fn unpacked<T: WorthBinaryValue>(question: &RawBytes) -> T {
    decode_admitted(question.as_bytes(), DecodeBudget::STORED).unwrap()
}

impl Count {
    pub fn sum(of: &[Counting]) -> Self {
        Self::Sum(of.iter().map(packed).collect())
    }

    pub fn tagged(self, tag: u32) -> Counting {
        Counting { count: self, tag }
    }
}

impl From<Count> for Counting {
    fn from(count: Count) -> Self {
        count.tagged(0)
    }
}

/// How many parts the reader sees, one way or another.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "cad.part_count", question = Counting, output = u64, reads(Part::NAME), memo = none, uses(PartCount))]
pub struct PartCount;

/// The same count, asked for by a recipe that may decline.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "cad.part_audit", question = Counting, output = u64, refusal = TurnedDown, reads(Part::NAME), memo = none, uses(PartCount))]
pub struct PartAudit;

pub fn count_parts(
    c: &Confined<'_, Cad, PartCount>,
    asked: &Counting,
) -> Result<u64, Demanded<NoRefusal>> {
    let x = |x: i64| u64::from_ne_bytes(x.to_ne_bytes());
    let len = |n: usize| u64::try_from(n).unwrap();
    Ok(match &asked.count {
        Count::Page => len(c.query(PartsByName)?.rows().len()),
        Count::All => len(c
            .query_with(PartsByName, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len()),
        Count::First => match c
            .query_with(PartsByName, worth_query_host::QueryOptions::All)?
            .into_rows()
            .first()
        {
            Some(row) => x(row.view()?.x),
            None => 0,
        },
        Count::AtX(x) => len(c
            .query_with(PartsAtX { x: *x }, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len()),
        Count::Costly => len(c.query(Costly { at_least: 0 })?.rows().len()),
        Count::X(id) => x(c.view(*id)?.x),
        Count::Cost(id) => x(c.field(*id, Part::COST)?.present().unwrap_or_default()),
        Count::Exists(id) => u64::from(c.exists(*id)?),
        Count::SumX(ids) => ids.iter().try_fold(0, |sum, id| {
            let seen = c.get_view(*id)?.map_or(0, |part| x(part.x));
            Ok::<_, worth_query_host::Error>(sum + seen)
        })?,
        Count::Slots(from, to) => {
            let table = <Part as worth_query_decl::lowering::WorthEntity>::ENTITY.table();
            let mut seen = 0;
            for slot in *from..*to {
                let id = EntityRef::<Part>::new(EntityId::new(table, slot, 0))?;
                seen += u64::from(c.exists(id)?);
            }
            seen
        }
        Count::Constant(n) => *n,
        Count::Sum(of) => of.iter().try_fold(0, |sum, asked| {
            Ok::<_, Demanded<NoRefusal>>(sum + answered(c.ask::<PartCount>(&unpacked(asked))?))
        })?,
        Count::Below(id, depth) => {
            let next = match depth.checked_sub(1) {
                Some(next) => Count::Below(*id, next),
                None => return count_parts(c, &Count::X(*id).into()),
            };
            answered(c.ask::<PartCount>(&next.tagged(asked.tag))?)
        }
    })
}

/// What a recipe that declares no refusal answered.
pub use crate::suite::one_job::answered;

/// Asks [`PartCount`] for whatever [`Count::Sum`] adds up, or for the count
/// itself.
pub fn audit_parts(
    c: &Confined<'_, Cad, PartAudit>,
    asked: &Counting,
) -> Result<u64, Demanded<TurnedDown>> {
    let of = match &asked.count {
        Count::Sum(of) => of.iter().map(unpacked).collect(),
        Count::Page
        | Count::All
        | Count::First
        | Count::AtX(_)
        | Count::Costly
        | Count::X(_)
        | Count::Cost(_)
        | Count::Exists(_)
        | Count::SumX(_)
        | Count::Slots(..)
        | Count::Constant(_)
        | Count::Below(..) => vec![asked.clone()],
    };
    let mut sum = 0;
    for asked in of {
        sum += answered(c.ask::<PartCount>(&asked)?);
    }
    Ok(sum)
}

/// The cad home, counting parts with `count`.
pub fn counting_home(
    media: impl Media + 'static,
    config: HomeConfig,
    count: impl Fn(&Confined<'_, Cad, PartCount>, &Counting) -> Result<u64, Demanded<NoRefusal>>
        + Send
        + Sync
        + 'static,
) -> Home<Cad> {
    let home = worth_query_open::HomeBuilder::<Cad>::new(media, config)
        .provide(super::CadHooks::default())
        .bind_recipe::<PartCount>(count);
    let home = home.bind_recipe::<PartAudit>(audit_parts);
    screened(home).open().expect("the cad home opens").0
}

/// What a screen shows of one part, beside the parts still pending.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "cad.screening", question = EntityRef<Part>, output = u64, reads(Part::NAME), memo = none)]
pub struct Screening;

/// `home` with the recipe for [`Screening`].
pub fn screened(home: HomeBuilder<Cad>) -> HomeBuilder<Cad> {
    home.bind_recipe::<Screening>(|c, row| {
        let x = c.field(*row, Part::X)?.present().unwrap_or_default();
        let pending = c
            .query_with(PartsAtX { x: -1 }, worth_query_host::QueryOptions::All)?
            .into_rows()
            .len();
        Ok(u64::try_from(x).unwrap() + u64::try_from(pending).unwrap())
    })
}

/// The cad program's builder with every recipe it declares.
pub fn cad(builder: HomeBuilder<Cad>) -> HomeBuilder<Cad> {
    cad_with_hooks(builder, super::CadHooks::default())
}

/// The cad program's builder with explicit synchronization hooks.
pub fn cad_with_hooks(builder: HomeBuilder<Cad>, hooks: super::CadHooks) -> HomeBuilder<Cad> {
    let home = builder.provide(hooks).bind_recipe::<PartCount>(count_parts);
    screened(home.bind_recipe::<PartAudit>(audit_parts))
}
