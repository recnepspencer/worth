//! A stored field decodes within the stored decode budget wherever it is
//! read. A payload nested deeper than the budget admits is written as
//! bytes, but the declared invariant that reads it refuses the commit with
//! the budget refusal, before its decoder recurses past the budget, and
//! the head keeps what it held.

use worth_query_decl::{
    decode_atomic, encode_atomic, worth_program, BranchAuthorization, ChangedKey, ColumnReader,
    ColumnWriter, EntityRef, FieldShape, FieldType, RebacPolicy, Scope, ScopeRows, TypeFingerprint,
    ValueError, Violation, WorthAction, WorthBinaryValue, WorthInvariant, WorthSchema,
};
use worth_query_host::{Acted, Error, GrantTarget, Home, Run, Session, Value, MAIN};

use super::fixture::{config, grant, EDITOR, SCOPE};

/// An outline nested `0` levels deep: one byte per level, each level read
/// as its own value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline(u32);

impl WorthBinaryValue for Outline {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("sketch.outline", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write_tag_u8(u8::from(self.0 > 0));
        match self.0 {
            0 => Ok(()),
            deeper => out.write(&Outline(deeper - 1)),
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        match input.read_tag_u8()? {
            0 => Ok(Outline(0)),
            1 => Ok(Outline(input.read::<Outline>()?.0 + 1)),
            tag => Err(ValueError::UnknownTag { tag: tag.into() }),
        }
    }
}

impl FieldType for Outline {
    const SHAPE: FieldShape = FieldShape::atomic();
    const IDENTITY: TypeFingerprint = <Self as WorthBinaryValue>::FINGERPRINT;

    fn to_value(self) -> Result<Value, worth_query_decl::Error> {
        encode_atomic(&self)
    }

    fn from_value(value: &Value) -> Result<Self, worth_query_decl::Error> {
        decode_atomic(value)
    }
}

#[derive(WorthSchema)]
#[worth(entity = "sketch.sketch")]
pub struct Sketch {
    pub outline: Outline,
}

/// No outline nests past 1000 levels.
pub struct OutlineDepth;

impl WorthInvariant for OutlineDepth {
    const NAME: &'static str = "sketch.outline_depth";
    type Entity = Sketch;

    fn prepare_scope(changed: ChangedKey<'_, Sketch>) -> Scope<Sketch> {
        Scope::row(changed.entity())
    }

    fn check(_: &Scope<Sketch>, sketches: ScopeRows<'_, Sketch>) -> Result<(), Violation> {
        for sketch in sketches.iter() {
            if sketch.get(Sketch::OUTLINE)?.0 > 1000 {
                return Err(Violation::new("an outline nests past 1000 levels"));
            }
        }
        Ok(())
    }
}

#[derive(WorthAction)]
#[worth(action = "sketch.draw", writes(Sketch))]
pub struct Draw {}

worth_program! {
    pub struct Sketching;
    name: "sketch.core",
    version: 1,
    entities: [Sketch],
    rules: [OutlineDepth],
    actions: [Draw],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn drawer() -> Session<Sketching> {
    let media = worth_query_host::RamMedia::new(&worth_query_host::RamDisk::new());
    let home = Home::<Sketching>::open(media, config()).unwrap().0;
    let who = home.governance().register_principal(b"drawer").unwrap();
    grant(&home, ("drawer", who), EDITOR, GrantTarget::Scope(SCOPE));
    grant(
        &home,
        ("drawer@main", who),
        EDITOR,
        GrantTarget::Branch(MAIN),
    );
    home.session(who).unwrap()
}

fn draw(session: &Session<Sketching>, depth: u32) -> Result<EntityRef<Sketch>, Error> {
    session
        .act::<Draw, _>(Run::Fresh, session.principal(), None, |w| {
            w.insert(Sketch {
                outline: Outline(depth),
            })
        })
        .and_then(Acted::executed)
        .map(|(sketch, _)| sketch)
}

#[test]
fn an_invariant_reading_a_payload_past_the_decode_budget_refuses_the_commit() {
    let session = drawer();
    let held = draw(&session, 63).expect("64 levels decode within the stored budget");
    let head = session.pin().unwrap().commit();
    match draw(&session, 100) {
        Err(Error::Invariant { rule, message }) => {
            assert_eq!(rule, OutlineDepth::NAME);
            assert!(message.contains("depth budget of 64"), "{message}");
        }
        other => panic!("an over-budget outline must be refused, got {other:?}"),
    }
    let pinned = session.pin().unwrap();
    assert_eq!(pinned.commit(), head, "the refused commit left the head");
    assert_eq!(pinned.get(held).unwrap().outline, Outline(63));
}
