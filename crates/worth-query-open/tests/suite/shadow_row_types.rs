//! A row type that only shares a registered entity's name shares its
//! table, yet never reaches the registered fields' stored bytes through
//! field references of its own. Here the shadow holds bytes where the
//! registered sensor holds an evolving reading, so its references would
//! dodge the compile-time refusal of byte uses on evolving fields (a
//! grouped key), and an unsigned label where the sensor's is signed. The
//! program declares one type per name, so no write or precondition over the
//! shadow compiles. A declared query may still read one: it is evaluated
//! over the sensors, so a live view over it does not open, whether its row
//! is the shadow or a hand-written one claiming the sensor's declaration
//! over other fields.

use worth_query_decl::lowering::{EntityDecl, Reads, WorthEntity, WorthRow};
use worth_query_decl::{
    lowering::DisclosedField, lowering::FieldDecl, lowering::Openness, worth_program,
    BranchAuthorization, Error as DeclError, InlineBytes, RebacPolicy, WorthBinaryValue,
    WorthEntity, WorthQuery,
};
use worth_query_host::SnapshotRead;
use worth_query_host::{Draft, Error, Home, Pace, Session};
use worth_query_open::{RamDisk, RamMedia};

use worth_value::Value;

use super::fixture::{config, principal, EDITOR};

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthBinaryValue)]
#[worth(name = "shadow.reading", version = 2)]
pub struct Reading {
    pub celsius: i32,
    #[worth(since = 2)]
    pub humidity: u8,
}

#[derive(WorthEntity)]
#[worth(name = "shadow.sensor")]
pub struct Sensor {
    pub rank: i64,
    pub reading: Reading,
    pub label: i32,
}

/// The sensor's name, with bytes where its reading is; never registered.
#[derive(WorthEntity)]
#[worth(name = "shadow.sensor")]
pub struct Shadow {
    pub rank: i64,
    pub reading: InlineBytes<64>,
    pub label: u32,
}

#[derive(WorthQuery)]
#[worth(name = "shadow.sensors", from = Sensor, public)]
pub struct Sensors;

#[derive(WorthQuery)]
#[worth(name = "shadow.shadows", from = Shadow, public)]
pub struct Shadows;

/// The sensor's declaration over the shadow's fields, which its field
/// references would check against.
pub enum Forged {}

impl WorthRow for Forged {
    type Kind = ();
    const ROW_NAME: &'static str = "shadow.sensor";
    const VERSION: u16 = 1;
    const FIELDS: &'static [FieldDecl] = <Shadow as WorthRow>::FIELDS;

    fn into_slots(self) -> Result<Vec<Option<Value>>, DeclError> {
        match self {}
    }

    fn from_slots(_: &[Option<Value>]) -> Result<Self, DeclError> {
        Err(DeclError::MissingField {
            field: "rank".into(),
        })
    }
}

impl WorthEntity for Forged {
    type Profile = worth_query_decl::lowering::Ordinary;
    type Origin = worth_query_decl::lowering::Authored;
    type Key = ();
    const ENTITY: EntityDecl = <Sensor as WorthEntity>::ENTITY;
    type View = ();
    type Openness = Openness<true>;

    fn view(_: &[Option<DisclosedField>]) -> Result<(), DeclError> {
        Ok(())
    }
}

#[derive(WorthQuery)]
#[worth(name = "shadow.forgeries", from = Forged, public)]
pub struct Forgeries;

/// The row type of the query a door is asked for.
#[derive(Clone, Copy, Debug, WorthBinaryValue, worth_query_decl::WorthQuestion)]
#[worth(name = "shadow.over")]
#[repr(u8)]
pub enum Over {
    Shadow = 1,
    Forged = 2,
    Sensor = 3,
}

/// Counts rows of a query over the sensors; it reads no other table.
#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shadow.tally", question = Over, output = u64, reads(Sensor::RANK), memo = none)]
pub struct Tally;

#[worth_query_host::action(ephemeral, name = "shadow.record", writes(Sensor))]
pub fn record(w: &mut Draft<'_, Station, Record>, query: Option<Over>) -> Result<usize, Error> {
    match query {
        None => {
            w.insert(Sensor {
                rank: 1,
                reading: Reading {
                    celsius: 20,
                    humidity: 40,
                },
                label: 7,
            })?;
            Ok(0)
        }
        Some(Over::Shadow) => Ok(w.query(Shadows)?.rows().len()),
        Some(Over::Forged) => Ok(w.query(Forgeries)?.rows().len()),
        Some(Over::Sensor) => Ok(w.query(Sensors)?.rows().len()),
    }
}

impl Reads<Shadow> for Record {}
impl Reads<Forged> for Record {}

worth_program! {
    pub struct Station;
    name: "shadow.station",


    declare: [Sensor, Record, Sensors, Shadows, Forgeries, Tally],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

pub(super) fn station() -> (Home<Station>, Session<Station>) {
    let home =
        worth_query_open::HomeBuilder::<Station>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_recipe::<Tally>(|reads, over| {
            Ok(match over {
                Over::Shadow => reads.query(Shadows)?.rows().len(),
                Over::Forged => reads.query(Forgeries)?.rows().len(),
                Over::Sensor => reads.query(Sensors)?.rows().len(),
            } as u64)
        });
    let home = home.open().unwrap().0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    (home, editor)
}

#[test]
fn a_live_view_over_a_row_type_that_only_shares_the_sensors_name_does_not_open() {
    let (_home, editor) = station();
    let refused = |opened: Result<(), Error>| {
        assert!(
            matches!(
                opened,
                Err(ref __e) if __e.code() == "HOST_UNSUPPORTED"
            ),
            "{opened:?}"
        );
    };
    refused(editor.live(Shadows, Pace::immediate()).map(|_| ()));
    refused(editor.live(Forgeries, Pace::immediate()).map(|_| ()));
    assert!(editor.live(Sensors, Pace::immediate()).is_ok());
}
