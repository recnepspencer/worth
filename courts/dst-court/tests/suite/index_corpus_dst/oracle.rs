//! Every question an index answers, and the same question put to a scan.

use std::collections::BTreeMap;
use std::ops::Bound;

use dst_court::Rng;
use worth_authz::DisclosedOptional;
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_relational::{Error, ReadView};
use worth_value::Value;

use super::declared::{corners, small, WORDS};
use super::{ASPECTS, BOX, CARD, NUMBER, SPAN, TAGS, TEXT};

/// Rows of an aspect in entity order.
type Rows = Vec<(EntityId, Vec<Value>)>;
pub(super) type Scan = BTreeMap<SchemaAspectId, Rows>;

#[derive(Clone, Debug)]
pub(super) struct Questions {
    numbers: (Bound<Value>, Bound<Value>),
    point: i64,
    low: [i64; 3],
    high: [i64; 3],
    tags: [i64; 2],
    words: Vec<&'static str>,
    limit: usize,
}

/// What the indexes answer; a score by its bits.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Answers {
    ordered: Vec<EntityId>,
    stabbed: Vec<EntityId>,
    boxed: Vec<EntityId>,
    exact: Vec<EntityId>,
    both: Vec<EntityId>,
    either: Vec<EntityId>,
    ranged: Vec<EntityId>,
    best: Vec<(EntityId, u64)>,
    pub(super) ranked: Vec<(EntityId, u64)>,
}

/// More than there are rows.
const ALL: usize = 100;

impl Questions {
    pub(super) fn draw(rng: &mut Rng) -> Self {
        let mut ends = [small(rng), small(rng)];
        // A range may also end before it starts.
        if rng.chance(5, 6) {
            ends.sort_unstable();
        }
        // One open at both ends would name no kind of value.
        let low = bound(rng, ends[0], 3);
        let high = bound(rng, ends[1], if low == Bound::Unbounded { 2 } else { 3 });
        let (corner, opposite) = corners(rng);
        let count = rng.range(1, 4);
        let mut words: Vec<&str> = (0..count).map(|_| WORDS[rng.index(WORDS.len())]).collect();
        if rng.chance(1, 4) {
            words.push("unwritten");
        }
        Self {
            numbers: (low, high),
            point: small(rng),
            low: corner,
            high: opposite.map(|at| at + small(rng) / 2),
            tags: [small(rng), small(rng)],
            words,
            limit: 1 + rng.index(5),
        }
    }

    pub(super) fn ask(&self, view: &ReadView) -> Result<Answers, Error> {
        let [first, second] = self.tags.map(Value::Int);
        let boxed = Aabb::new(self.low, self.high).expect("a valid box");
        let rank = |limit| -> Result<Vec<(EntityId, u64)>, Error> {
            Ok((view.rank(TEXT, &self.words, limit)?.iter())
                .map(|row| (row.row().entity(), row.score().to_f64().to_bits()))
                .collect())
        };
        let tags = [first.clone(), second.clone()];
        Ok(Answers {
            ordered: view.ordered(NUMBER, 0, self.numbers.clone())?,
            stabbed: view.stab(SPAN, &Value::Int(self.point))?,
            boxed: view.spatial(BOX, &boxed)?,
            exact: view.probe_exact(TAGS, &first)?,
            both: view.probe_and(TAGS, &tags)?,
            either: view.probe_or(TAGS, &tags)?,
            ranged: view.probe_range(TAGS, &first, &second)?,
            best: rank(self.limit)?,
            ranked: rank(ALL)?,
        })
    }

    /// Fails unless `answers` are what `scan` alone gives.
    pub(super) fn check(&self, scan: &Scan, answers: &Answers) {
        let tags = self.tags;
        let found = |aspect, keep: &dyn Fn(&[i64]) -> bool| -> Vec<EntityId> {
            (scan[&aspect].iter())
                .filter(|(_, fields)| keep(&numbers(fields)))
                .map(|(entity, _)| *entity)
                .collect()
        };
        assert_eq!(answers.ordered, self.ordered(&scan[&NUMBER]), "ordered");
        assert_eq!(
            answers.stabbed,
            found(SPAN, &|at| (at[0]..=at[1]).contains(&self.point)),
            "stabbed"
        );
        assert_eq!(
            answers.boxed,
            found(BOX, &|at| (0..3).all(
                |axis| at[axis] <= self.high[axis] && self.low[axis] <= at[axis + 3]
            )),
            "boxed"
        );
        assert_eq!(
            answers.exact,
            found(TAGS, &|at| at.contains(&tags[0])),
            "exact"
        );
        assert_eq!(
            answers.both,
            found(TAGS, &|at| tags.iter().all(|tag| at.contains(tag))),
            "both"
        );
        assert_eq!(
            answers.either,
            found(TAGS, &|at| tags.iter().any(|tag| at.contains(tag))),
            "either"
        );
        assert_eq!(
            answers.ranged,
            found(TAGS, &|at| at
                .iter()
                .any(|tag| (tags[0]..=tags[1]).contains(tag))),
            "ranged"
        );
        self.check_ranking(&scan[&TEXT], answers);
    }

    /// In value order, then by entity.
    fn ordered(&self, rows: &Rows) -> Vec<EntityId> {
        let within = |at: i64| {
            let above = match &self.numbers.0 {
                Bound::Included(low) => number(low) <= at,
                Bound::Excluded(low) => number(low) < at,
                Bound::Unbounded => true,
            };
            let below = match &self.numbers.1 {
                Bound::Included(high) => at <= number(high),
                Bound::Excluded(high) => at < number(high),
                Bound::Unbounded => true,
            };
            above && below
        };
        let mut found: Vec<(i64, EntityId)> = (rows.iter())
            .map(|(entity, fields)| (number(&fields[0]), *entity))
            .filter(|(at, _)| within(*at))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, entity)| entity).collect()
    }

    /// Every document holding a word is ranked once, by the score the
    /// scanned documents alone give it, the best first and equals by entity.
    fn check_ranking(&self, documents: &Rows, answers: &Answers) {
        let scores = bm25(documents, &self.words);
        let ranked: BTreeMap<EntityId, f64> = (answers.ranked.iter())
            .map(|(entity, bits)| (*entity, f64::from_bits(*bits)))
            .collect();
        assert_eq!(ranked.len(), answers.ranked.len(), "a row ranked twice");
        assert!(
            ranked.keys().eq(scores.keys()),
            "ranked {ranked:?}, scanned {scores:?}"
        );
        for (entity, score) in &scores {
            let given = ranked[entity];
            assert!(
                (given - score).abs() < 1e-9,
                "{entity:?} ranked at {given}, scanned at {score}"
            );
        }
        let in_order = |pair: &[(EntityId, u64)]| {
            let [first, next] = [pair[0].1, pair[1].1].map(f64::from_bits);
            first > next || (first == next && pair[0].0 < pair[1].0)
        };
        assert!(
            answers.ranked.windows(2).all(in_order),
            "out of order: {:?}",
            answers.ranked
        );
        let best = answers.ranked.iter().take(self.limit);
        assert!(answers.best.iter().eq(best), "the best {}", self.limit);
    }
}

/// `end` kept, left out, or, of three ways, no end at all.
fn bound(rng: &mut Rng, end: i64, ways: usize) -> Bound<Value> {
    match rng.index(ways) {
        0 => Bound::Included(Value::Int(end)),
        1 => Bound::Excluded(Value::Int(end)),
        _ => Bound::Unbounded,
    }
}

fn number(value: &Value) -> i64 {
    match value {
        Value::Int(number) => *number,
        other => unreachable!("{other:?} is not a number"),
    }
}

fn numbers(fields: &[Value]) -> Vec<i64> {
    fields.iter().map(number).collect()
}

/// Okapi BM25 of every document holding one of `asked`, with each statistic
/// counted over `documents`.
fn bm25(documents: &Rows, asked: &[&str]) -> BTreeMap<EntityId, f64> {
    let count = |of: usize| f64::from(u32::try_from(of).expect("a small count"));
    let texts: Vec<(EntityId, Vec<String>)> = (documents.iter())
        .map(|(entity, fields)| match &fields[..] {
            [Value::Text(text)] => {
                let words = text.split(|c: char| !c.is_alphanumeric());
                let words = words.filter(|word| !word.is_empty());
                (*entity, words.map(str::to_lowercase).collect())
            }
            other => unreachable!("{other:?} is not a document"),
        })
        .collect();
    let total: usize = texts.iter().map(|(_, text)| text.len()).sum();
    let average = count(total) / count(texts.len());
    let times = |text: &[String], word: &str| text.iter().filter(|held| *held == word).count();
    let mut scores = BTreeMap::new();
    for word in WORDS.iter().filter(|word| asked.contains(word)) {
        let holding = texts.iter().filter(|(_, text)| times(text, word) > 0);
        let holding = count(holding.count());
        let rarity = (1.0 + (count(texts.len()) - holding + 0.5) / (holding + 0.5)).ln();
        for (entity, text) in &texts {
            let times = count(times(text, word));
            if times > 0.0 {
                let length = 0.25 + 0.75 * count(text.len()) / average;
                *scores.entry(*entity).or_default() +=
                    rarity * times * 2.2 / (times + 1.2 * length);
            }
        }
    }
    scores
}

/// Every aspect's rows as `view` discloses them, read without an index.
pub(super) fn scan(view: &ReadView) -> Result<Scan, Error> {
    let rows = view.scan_fields(CARD, None, &ASPECTS, None)?;
    let mut scan = Scan::new();
    for (index, aspect) in ASPECTS.into_iter().enumerate() {
        let cells = rows
            .iter()
            .filter_map(|(row, cells)| match cells.get(index)? {
                DisclosedOptional::Present(cell) => Some((row.entity(), cell.to_vec())),
                DisclosedOptional::Absent => None,
                DisclosedOptional::Withheld => panic!("a visible row discloses its fields"),
            });
        scan.insert(aspect, cells.collect());
    }
    Ok(scan)
}
