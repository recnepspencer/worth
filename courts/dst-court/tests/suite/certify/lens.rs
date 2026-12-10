//! One declared query a reader keeps live, judged by Fresh-View
//! Equivalence after every step: a live page under every pace, rebuilt
//! from the frames it delivers, and a live fold. A page that delivered a
//! frame holds exactly the page a fresh query reads; one that delivered
//! nothing is current when it is immediate, or when the reader's posture
//! moved, which no pace holds back; the fold equals a fresh fold.

use worth_query_decl::{Declares, FieldRef, WorthQuery};
use worth_query_host::{
    Aggregate, DisclosedEntity, Error, Folded, Frame, Live, Pace, Session, TickSpan,
};

/// The paces a lens holds a page under, by name.
pub const PACES: [&str; 4] = [
    "immediate",
    "debounce",
    "throttle-leading",
    "throttle-trailing",
];

fn pace(index: usize) -> Pace {
    let span = TickSpan::new(2_000_000).expect("a span");
    match index {
        0 => Pace::immediate(),
        1 => Pace::debounce(span),
        2 => Pace::throttle(span, true),
        _ => Pace::throttle(span, false),
    }
}

/// A live page, the rows its frames built, and those rows rendered as of
/// its last frame.
type Page<P, Q> = (
    Live<P, Q>,
    Vec<DisclosedEntity<<Q as WorthQuery>::From>>,
    Option<Vec<String>>,
);

/// A declared query a reader keeps live.
pub struct Lens<P, Q: WorthQuery> {
    query: fn() -> Q,
    pages: Vec<Page<P, Q>>,
    fold: Option<(Live<P, Q, Folded>, FieldRef<Q::From, i64>)>,
}

/// What one judgment saw: the same in twins whose differences the reader
/// may not observe.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Seen {
    /// The rows a fresh query reads.
    pub rows: usize,
    /// Per pace, the frame its poll delivered.
    pub frames: Vec<&'static str>,
    pub fold: Option<Aggregate>,
}

impl Seen {
    /// Whether the immediate page delivered a frame.
    pub fn immediate(&self) -> bool {
        matches!(self.frames.first(), Some(&"reset" | &"delta"))
    }
}

pub fn e(error: Error) -> String {
    format!("{} ({error})", error.spec().code)
}

/// The rows as the reader observes them, entity ids included.
fn rendered<E>(rows: &[DisclosedEntity<E>]) -> Vec<String> {
    rows.iter().map(|row| format!("{row:?}")).collect()
}

impl<P, Q: WorthQuery> Lens<P, Q>
where
    P: Declares<Q>,
{
    /// `query` held live by `reader` under every pace, and `fold`ed when
    /// given.
    pub fn open(
        reader: &Session<P>,
        query: fn() -> Q,
        fold: Option<FieldRef<Q::From, i64>>,
    ) -> Result<Self, String> {
        let pages = (0..PACES.len())
            .map(|index| {
                Ok((
                    reader.live(query(), pace(index)).map_err(e)?,
                    Vec::new(),
                    None,
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let fold = match fold {
            Some(field) => Some((
                reader
                    .live(query(), Pace::immediate())
                    .map_err(e)?
                    .fold(field),
                field,
            )),
            None => None,
        };
        Ok(Self { query, pages, fold })
    }

    /// Polls every live surface once and judges it against a fresh read by
    /// `reader`, whose posture moved since the last judgment when
    /// `posture_moved`.
    pub fn judge(&mut self, reader: &Session<P>, posture_moved: bool) -> Result<Seen, String> {
        let fresh = reader.pin().map_err(e)?.query((self.query)()).map_err(e)?;
        let fresh = rendered(fresh.rows());
        let mut frames = Vec::new();
        for (index, (live, rows, delivered)) in self.pages.iter_mut().enumerate() {
            let pace = PACES[index];
            let frame = match live.poll().map_err(e)? {
                Frame::Reset(page) => {
                    *rows = page.into_rows();
                    "reset"
                }
                Frame::Delta(deltas) => {
                    deltas.into_iter().for_each(|delta| delta.apply(rows));
                    "delta"
                }
                Frame::Pending { .. } => "pending",
                Frame::Quiet => "quiet",
            };
            if matches!(frame, "reset" | "delta") {
                let page = rendered(rows);
                if page != fresh {
                    return Err(format!(
                        "fresh view: the {pace} page built {page:?}, a fresh query reads {fresh:?}"
                    ));
                }
                *delivered = Some(page);
            } else if (index == 0 || posture_moved) && delivered.as_ref() != Some(&fresh) {
                return Err(format!("fresh view: the {pace} page serves a stale page"));
            }
            frames.push(frame);
        }
        let fold = match self.fold.as_mut() {
            Some((live, field)) => Some(Self::fresh_fold(reader, self.query, (live, *field))?),
            None => None,
        };
        Ok(Seen {
            rows: fresh.len(),
            frames,
            fold,
        })
    }

    /// The live fold as of a poll now, after checking it equals a fresh one.
    fn fresh_fold(
        reader: &Session<P>,
        query: fn() -> Q,
        (live, field): (&mut Live<P, Q, Folded>, FieldRef<Q::From, i64>),
    ) -> Result<Aggregate, String> {
        let folded = |live: &mut Live<P, Q, Folded>| {
            live.poll().map_err(e)?;
            live.folded()
                .ok_or_else(|| "fresh view: a polled fold holds no value".to_owned())
        };
        let kept = folded(live)?;
        let fresh = folded(
            &mut reader
                .live(query(), Pace::immediate())
                .map_err(e)?
                .fold(field),
        )?;
        match kept == fresh {
            true => Ok(kept),
            false => Err(format!(
                "fresh view: the live fold is {kept:?}, a fresh one {fresh:?}"
            )),
        }
    }
}
