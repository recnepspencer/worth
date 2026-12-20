//! A row type that only shares a registered entity's name shares its
//! table, yet never reaches the registered fields' stored bytes through
//! field references of its own. Here the shadow holds bytes where the
//! registered sensor holds an evolving reading, so its references would
//! dodge the compile-time refusal of byte uses on evolving fields (a
//! grouped key, a precondition), and an unsigned label where the sensor's
//! is signed: a live view over it does not open, so it never groups, and
//! a precondition through any field of another type refuses.

use worth_query_decl::{
    worth_program, BranchAuthorization, Declares, Entity, EntityRef, InlineBytes, RebacPolicy,
    WorthAction, WorthBinaryValue, WorthQuery, WorthSchema,
};
use worth_query_host::{Acted, Error, Home, Pace, RamDisk, RamMedia, Run, Session};

use super::fixture::{config, principal, EDITOR};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(namespace = "shadow.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub humidity: u8,
}

#[derive(WorthSchema)]
#[worth(entity = "shadow.sensor")]
pub struct Sensor {
    pub rank: i64,
    pub reading: Reading,
    pub label: i32,
}

/// The sensor's name, with bytes where its reading is; never registered.
#[derive(WorthSchema)]
#[worth(entity = "shadow.sensor")]
pub struct Shadow {
    pub rank: i64,
    pub reading: InlineBytes<64>,
    pub label: u32,
}

#[derive(WorthQuery)]
#[worth(query(name = "shadow.sensors", from = Sensor, public))]
pub struct Sensors;

#[derive(WorthQuery)]
#[worth(query(name = "shadow.shadows", from = Shadow, public))]
pub struct Shadows;

#[derive(WorthAction)]
#[worth(action = "shadow.record", writes(Sensor))]
pub struct Record {}

worth_program! {
    pub struct Station;
    name: "shadow.station",
    entities: [Sensor],
    queries: [Sensors, Shadows],
    actions: [Record],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

impl Declares<Entity, Shadow> for Station {}

fn station() -> (Home<Station>, Session<Station>) {
    let home = Home::<Station>::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor)
}

#[test]
fn a_live_view_over_a_shadow_row_type_does_not_open() {
    let (_home, editor) = station();
    let shadow = editor.live(Shadows, Pace::immediate()).map(|_| ());
    assert!(
        matches!(
            shadow,
            Err(Error::Unsupported {
                item: "shadow.sensor",
                ..
            })
        ),
        "{shadow:?}"
    );
    assert!(editor.live(Sensors, Pace::immediate()).is_ok());
}

#[test]
fn a_precondition_through_a_shadow_row_type_refuses() {
    let (_home, editor) = station();
    let (sensor, _) = editor
        .act::<Record, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(Sensor {
                rank: 1,
                reading: Reading {
                    celsius: 20,
                    humidity: 40,
                },
                label: 7,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    let shadow = EntityRef::<Shadow>::new(sensor.id()).unwrap();
    let refused = |result: Result<(), Error>, field: &str| {
        assert!(
            matches!(&result, Err(Error::Unsupported { item, .. }) if *item == field),
            "{result:?}"
        );
    };
    let expect = |which: &str| {
        editor
            .act::<Record, _>(Run::Fresh, editor.principal(), None, |w| {
                match which {
                    "reading" => w.expect_field(shadow, Shadow::READING, None),
                    "label" => w.expect_field(shadow, Shadow::LABEL, Some(7)),
                    _ => w.expect_field(shadow, Shadow::RANK, Some(1)),
                }
                .map(|_| ())
            })
            .and_then(Acted::executed)
            .map(|_| ())
    };
    refused(expect("reading"), "reading");
    refused(expect("label"), "label");
    // A shadow field of the registered field's own type is that field.
    expect("rank").unwrap();
}
