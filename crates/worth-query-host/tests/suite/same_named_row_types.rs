//! Every typed door types a declared query's rows as the query's `from`,
//! which may only share the registered sensor's name: the shadow (other
//! fields) or the forged row (the sensor's declaration over other fields).
//! Such a query is refused at each door before it reads, records a read or
//! admits a memo footprint: a pinned snapshot's query, a query inside an
//! action, a memo reading's query and a stream controller's relayed
//! pages. The query over the sensor itself reads it at each.

use crate::suite::one_job::DemandOnce;
use std::sync::Arc;

use worth_query_host::{Acted, Error, QueryPage, Reading, Run, Session};

use super::shadow_row_types::{
    station, Forgeries, Reading as SensorReading, Record, Sensor, Sensors, Shadows, Station, Tally,
};

/// The rows `door` finds for each query, the sensors' own last.
fn through(door: impl Fn(&Session<Station>, Over) -> Result<usize, Error>) {
    let (_home, editor) = station();
    editor
        .act::<Record, _>(Run::Fresh, editor.principal(), None, |w| {
            w.insert(Sensor {
                rank: 1,
                reading: SensorReading {
                    celsius: 20,
                    humidity: 40,
                },
                label: 7,
            })
        })
        .and_then(Acted::executed)
        .unwrap();
    for twin in [Over::Shadow, Over::Forged] {
        let found = door(&editor, twin);
        assert!(
            matches!(
                found,
                Err(Error::Unsupported {
                    item: "shadow.sensor",
                    ..
                })
            ),
            "{twin:?}: {found:?}"
        );
    }
    assert_eq!(door(&editor, Over::Sensor).unwrap(), 1);
}

/// The row type of the query a door is asked for.
#[derive(Clone, Copy, Debug)]
enum Over {
    Shadow,
    Forged,
    Sensor,
}

/// Calls `run` with the query `which` names.
macro_rules! with_query {
    ($which:expr, $run:expr) => {
        match $which {
            Over::Shadow => $run(Shadows),
            Over::Forged => $run(Forgeries),
            Over::Sensor => $run(Sensors),
        }
    };
}

fn rows<E>(page: QueryPage<E>) -> usize {
    page.rows().len()
}

#[test]
fn a_pinned_query_over_a_same_named_row_type_refuses() {
    through(|editor, which| {
        let pin = editor.pin()?;
        with_query!(which, |q| pin.query(q).map(rows))
    });
}

#[test]
fn a_query_in_an_action_over_a_same_named_row_type_refuses_before_reading() {
    through(|editor, which| {
        editor
            .act::<Record, _>(Run::Fresh, editor.principal(), None, |w| {
                with_query!(which, |q| w.query(q).map(rows))
            })
            .and_then(Acted::executed)
            .map(|(found, _)| found)
    });
}

#[test]
fn a_memo_query_over_a_same_named_row_type_refuses_before_admitting_its_footprint() {
    through(|editor, which| {
        editor
            .pin()?
            .ask_once::<Tally>(Reading::whole_tables(b"tally"), |reads, _| {
                let found: Result<usize, Error> = with_query!(which, |q| reads.query(q).map(rows));
                Ok(found? as u64)
            })
            .map(|found| found as usize)
    });
}

#[test]
fn a_relayed_page_of_a_query_over_a_same_named_row_type_does_not_open() {
    through(|editor, which| {
        let streams = Arc::new(editor.live_streams()?);
        with_query!(which, |q| {
            let mut page = streams.relayed(q, || {})?;
            page.evaluate(None).map(|(_, rows)| rows.len())
        })
    });
}
