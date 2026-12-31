//! What the suite asks of the shop's solids, and the recipes that answer.
use std::sync::{Arc, OnceLock};
use worth_query_ops::OpsQueryPageExt;

use worth_query_decl::{Answer, WorthBinaryValue};
use worth_query_host::{Cursor, RawBytes};
use worth_query_open::HomeConfig;
use worth_query_ops::Diagnostics;

use super::*;
use crate::suite::fixture::{answered, unpacked, Interlude};

/// The number a measure wants.
#[derive(Clone, WorthBinaryValue)]
#[worth(name = "shop.look")]
#[repr(u8)]
pub enum Look {
    /// The heights of the solids in the region, added up.
    Probe = 1,
    /// The low heights as digits, page by page.
    Pages = 2,
    /// The same after a probe in a box of too few axes, which is refused.
    PagesAfterInvalid = 3,
    /// The heights in the region, with the pages turned meanwhile. It is
    /// held between them.
    Turned = 4,
    /// The first low height after a cursor, under this ceiling.
    After(RawBytes, i64) = 5,
    /// The heights up to nine as digits, all at once.
    Digits = 6,
    /// How many of these show their height.
    Heights(Vec<EntityRef<Solid>>) = 7,
    /// How many of these are there.
    Exist(Vec<EntityRef<Solid>>) = 8,
    /// The solids in so many boxes that touch nothing between them.
    Boxes(u32) = 9,
    /// One for this solid, or zero where it is not shown.
    Optional(EntityRef<Solid>) = 10,
    /// One for this solid, which must be shown.
    Strict(EntityRef<Solid>) = 11,
    Constant(u64) = 12,
    /// The answer to this packed measuring.
    Through(RawBytes) = 13,
}

/// The tag tells equal questions apart.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "shop.measuring")]
pub struct Measuring {
    pub look: Look,
    pub tag: u8,
}

impl Look {
    pub(super) fn tagged(self, tag: u8) -> Measuring {
        Measuring { look: self, tag }
    }
}

impl From<Look> for Measuring {
    fn from(look: Look) -> Self {
        look.tagged(0)
    }
}

/// How an appraisal goes.
#[derive(Clone, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "shop.appraising")]
#[repr(u8)]
pub enum Appraising {
    /// These packed measurings, added up.
    Sum(Vec<RawBytes>, u8) = 1,
    /// One more than this packed appraisal. It is held once it was given it.
    Under(RawBytes) = 2,
    /// Declined for this reason after so many packed measurings.
    Declined(u32, Vec<RawBytes>) = 3,
    /// Declined where this solid is not shown, and one where it is.
    Shown(EntityRef<Solid>) = 4,
    /// Declined once this solid was found and the recipe was held.
    Found(EntityRef<Solid>) = 5,
    /// Declined where this packed measuring ends in any refusal.
    Unless(RawBytes) = 6,
}

/// Installed into a home for the test that opens it.
#[derive(Clone, Default)]
pub(super) struct Watch {
    pub(super) hold: Interlude,
    diagnostics: Arc<OnceLock<Diagnostics>>,
}

impl Watch {
    fn read_units(&self) -> u64 {
        let stats = self.diagnostics.get().unwrap().reading_stats();
        worth_id::usize_to_u64(stats.read_units)
    }
}

pub(super) fn open(disk: &RamDisk) -> Home<Shop> {
    watched(disk, config()).0
}

pub(super) fn watched(disk: &RamDisk, config: HomeConfig) -> (Home<Shop>, Watch) {
    let watch = Watch::default();
    let (measuring, appraising) = (watch.clone(), watch.hold.clone());
    let home = worth_query_open::HomeBuilder::<Shop>::new(RamMedia::new(disk), config)
        .bind_recipe::<Measure>(move |r, asked| measure(r, asked, &measuring))
        .bind_recipe::<Appraise>(move |r, asked| appraise(r, asked, &appraising))
        .bind_recipe::<OnlyHeight>(|r, _| {
            assert!(matches!(probe(r), Err(ref e) if e.code() == "HOST_OUTSIDE_FOOTPRINT"));
            Ok(pages(r)?)
        })
        .bind_recipe::<causes::Noted>(|r, noted| Ok(causes::noted(r, noted)?));
    let home = home.open().unwrap().0;
    assert!(watch
        .diagnostics
        .set(worth_query_ops::OpsHome::new(&home).diagnostics())
        .is_ok());
    (home, watch)
}

pub(super) fn region() -> SpatialBox<3> {
    SpatialBox::new([0.; 3], [1., 1., 0.4]).unwrap()
}

pub(super) fn probe<W: WorthProducer + worth_query_decl::lowering::Probes<Areas>>(
    r: &Confined<'_, Shop, W>,
) -> Result<u64, Error> {
    let rows = r.probe::<Areas>(region())?;
    Ok(rows
        .iter()
        .map(|row| row.value(Solid::HEIGHT).unwrap().present().unwrap() as u64)
        .sum())
}

pub(super) fn pages<W: WorthProducer>(r: &Confined<'_, Shop, W>) -> Result<u64, Error> {
    let query = || Low { ceiling: 4 };
    let mut page = r.query(query())?;
    let mut answer = 0;
    loop {
        assert_eq!(
            page.plan(),
            QueryPlan::Ordered {
                index: "shop.height"
            }
        );
        for row in page.rows() {
            answer = answer * 10 + row.value(Solid::HEIGHT)?.present().unwrap() as u64;
        }
        let Some(next) = page.next() else {
            return Ok(answer);
        };
        page = r.query_with(query(), worth_query_host::QueryOptions::After(next))?;
    }
}

/// How many of these solids are `seen`.
fn count(
    of: &[EntityRef<Solid>],
    seen: impl Fn(EntityRef<Solid>) -> Result<bool, Error>,
) -> Result<u64, Error> {
    (of.iter()).try_fold(0, |sum, id| Ok(sum + u64::from(seen(*id)?)))
}

fn measure(
    r: &Confined<'_, Shop, Measure>,
    asked: &Measuring,
    watch: &Watch,
) -> Result<u64, Demanded<NoRefusal>> {
    Ok(match &asked.look {
        Look::Probe => probe(r)?,
        Look::Pages => pages(r)?,
        Look::PagesAfterInvalid => {
            let missing =
                EntityRef::<Solid>::keyed(ScopeKey::DEFAULT, &TextKey::new("absent")).unwrap();
            let refused = r.view(missing);
            assert!(
                matches!(refused, Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound)
            );
            pages(r)?
        }
        Look::Turned => {
            let query = || Low { ceiling: 4 };
            let first = r.query(query())?;
            let answer = probe(r)?;
            watch.hold.pause();
            let rest = r.query_with(
                query(),
                worth_query_host::QueryOptions::After(first.next().unwrap()),
            )?;
            assert!(rest.rows().is_empty(), "shown under rights that are gone");
            answer
        }
        Look::After(cursor, ceiling) => {
            let cursor = Cursor::from_bytes(cursor.as_bytes());
            let last = r.query_with(
                Low { ceiling: *ceiling },
                worth_query_host::QueryOptions::After(&cursor),
            )?;
            last.rows()[0].value(Solid::HEIGHT)?.present().unwrap() as u64
        }
        Look::Digits => {
            let mut digits = 0;
            for row in r
                .query_with(Low { ceiling: 9 }, worth_query_host::QueryOptions::All)?
                .into_rows()
            {
                digits = digits * 10 + row.value(Solid::HEIGHT)?.present().unwrap() as u64;
            }
            digits
        }
        Look::Heights(of) => count(of, |id| Ok(r.field(id, Solid::HEIGHT)?.present().is_some()))?,
        Look::Exist(of) => count(of, |id| r.exists(id))?,
        Look::Boxes(boxes) => {
            let before = watch.read_units();
            let mut hits = 0;
            for at in 0..*boxes {
                let x = f64::from(at);
                let area = SpatialBox::new([x, 0., 0.], [x, 1., 1.]).unwrap();
                hits += r.probe::<Areas>(area)?.len() as u64;
            }
            assert_eq!(watch.read_units(), before + 1, "one read of the index");
            hits
        }
        Look::Optional(id) => match r.view(*id) {
            Err(ref e) if e.category() == worth_query_host::ErrorKind::NotFound => 0,
            seen => seen.map(|_| 1)?,
        },
        Look::Strict(id) => r.view(*id).map(|_| 1)?,
        Look::Constant(n) => *n,
        Look::Through(asked) => answered(r.ask::<Measure>(&unpacked(asked))?),
    })
}

fn appraise(
    r: &Confined<'_, Shop, Appraise>,
    asked: &Appraising,
    hold: &Interlude,
) -> Result<u64, Demanded<TurnedDown>> {
    let declined = |code| Demanded::Refused(TurnedDown::Because { code });
    let measured = |asked: &RawBytes| Ok(answered(r.ask::<Measure>(&unpacked(asked))?));
    let sum = |asked: &[RawBytes]| {
        (asked.iter()).try_fold(0, |sum, asked| Ok::<_, Demanded<_>>(sum + measured(asked)?))
    };
    match asked {
        Appraising::Sum(of, _) => sum(of),
        Appraising::Under(below) => {
            let below = match r.ask::<Appraise>(&unpacked(below))? {
                Answer::Answered(below) => below + 1,
                Answer::Declined(_) => 0,
            };
            hold.pause();
            Ok(below)
        }
        Appraising::Declined(code, after) => {
            sum(after)?;
            Err(declined(*code))
        }
        Appraising::Shown(id) => r.view(*id).map(|_| 1).map_err(|_| declined(1)),
        Appraising::Found(id) => {
            assert!(r.exists(*id)?);
            hold.pause();
            Err(declined(1))
        }
        Appraising::Unless(asked) => measured(asked).map_err(|_: Demanded<TurnedDown>| declined(1)),
    }
}
