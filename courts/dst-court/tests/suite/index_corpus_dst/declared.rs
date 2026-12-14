//! One table indexed every way, and the values its rows take.

use dst_court::Rng;
use worth_authz::FieldPolicy;
use worth_id::SchemaAspectId;
use worth_relational::{AspectDecl, IndexDecl, Schema};
use worth_value::Value;

use super::{BOX, CARD, NUMBER, SPAN, TAGS, TEXT};

/// What documents are made of and queries ask for.
pub(super) const WORDS: [&str; 5] = ["alpha", "beta", "gamma", "delta", "kappa"];
/// Numbers, bounds and tags start below it, so rows share them.
const REACH: u64 = 12;

pub(super) fn schema() -> Schema {
    let columns =
        |aspect, width| AspectDecl::fields(aspect, CARD, &[FieldPolicy::Open; 6][..width]);
    Schema::builder()
        .table(CARD)
        .aspect(columns(NUMBER, 1))
        .aspect(columns(SPAN, 2))
        .aspect(columns(BOX, 6))
        .aspect(columns(TAGS, 2))
        .aspect(columns(TEXT, 1))
        .index(IndexDecl::Ordered {
            aspect: NUMBER,
            field: 0,
        })
        .index(IndexDecl::Interval {
            aspect: SPAN,
            low: 0,
            high: 1,
        })
        .index(IndexDecl::Spatial { aspect: BOX })
        .index(IndexDecl::Multikey { aspect: TAGS })
        .index(IndexDecl::Text {
            aspect: TEXT,
            field: 0,
        })
        .build()
        .expect("the schema is valid")
}

pub(super) fn small(rng: &mut Rng) -> i64 {
    i64::try_from(rng.below(REACH)).expect("a small number")
}

pub(super) fn corners(rng: &mut Rng) -> ([i64; 3], [i64; 3]) {
    let low = [(); 3].map(|()| small(rng));
    (low, low.map(|at| at + small(rng) / 3))
}

/// Up to `longest` words, cased and separated anyhow.
fn document(rng: &mut Rng, longest: u64) -> String {
    let mut text = String::new();
    for _ in 0..rng.range(0, longest) {
        let word = *rng.pick(&WORDS).expect("there are words");
        if rng.chance(1, 4) {
            text.push_str(&word.to_uppercase());
        } else {
            text.push_str(word);
        }
        text.push_str(rng.pick(&[" ", ", ", "-", "\n"]).expect("a separator"));
    }
    text
}

/// What a row may hold of `aspect`, its document at most `longest` words.
pub(super) fn cell(rng: &mut Rng, aspect: SchemaAspectId, longest: u64) -> Vec<Value> {
    let numbers = match aspect {
        TEXT => return vec![Value::text(document(rng, longest))],
        NUMBER => vec![small(rng)],
        SPAN => {
            let low = small(rng);
            vec![low, low + small(rng) / 3]
        }
        BOX => {
            let (low, high) = corners(rng);
            [low, high].concat()
        }
        TAGS => vec![small(rng), small(rng)],
        _ => unreachable!("{aspect:?} is not declared"),
    };
    numbers.into_iter().map(Value::Int).collect()
}
