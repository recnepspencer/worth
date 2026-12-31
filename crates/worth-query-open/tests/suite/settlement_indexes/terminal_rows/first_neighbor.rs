use super::*;
use worth_query_host::SnapshotRead;
use worth_query_open::{ProducerReads, ProducerStop};

fn election<
    C: worth_query_decl::lowering::ReadsField<Marker, { Marker::TIME.position() }>
        + worth_query_decl::lowering::ReadsField<Marker, { Marker::TRACK.position() }>
        + worth_query_decl::lowering::Probes<Moments>,
>(
    reads: &mut ProducerReads<'_, C>,
    id: EntityRef<Marker>,
    expected: [i64; 2],
) -> Result<u64, ProducerStop> {
    if reads.read_field(id, Marker::TIME)? != 15 {
        return Ok(0);
    }
    let track = reads.read_field(id, Marker::TRACK)?;
    let probes = [
        IndexProbe::pred([Value::Int(14)]),
        IndexProbe::succ([Value::Int(17)]),
    ];
    for (probe, time) in probes.iter().zip(expected) {
        let first = reads.probe_first::<Moments>(track, probe)?.unwrap();
        let all = reads.probe::<Moments>(track, probe)?;
        assert_eq!(all.len(), 48);
        assert_eq!(first.id(), all[0].id());
        assert_eq!(Some(first.id()), all.iter().map(|row| row.id()).min());
        assert_eq!(reads.read_field(first, Marker::TIME)?, time);
    }
    Ok(1)
}

#[test]
fn ranked_and_terminal_readers_elect_the_minimum_id_at_their_nearest_visible_key() {
    let home = builder(&RamDisk::new(), 8)
        .bind_producer::<Label>(|reads, id| Ok(election(reads, id, [10, 20])?))
        .bind_row_producer::<Partition>(|reads, id, _| Ok(election(reads, id, [11, 19])?))
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    s.act(Run::fresh(who, Edit {}), |d, _| {
        let track = d.insert(Track {
            calendar: 1,
            support: 1,
        })?;
        for rank in 1..=48 {
            d.insert(booking(track, rank, 10, 20, 0.1))?;
            d.insert(booking(track, rank + 50, 11, 19, 0.1))?;
        }
        d.insert(booking(track, 50, 15, 16, 0.1))
    })
    .and_then(Acted::executed)
    .unwrap();
    let pin = s.pin().unwrap();
    let rows = pin.query(Markers).unwrap();
    let reader = rows
        .rows()
        .iter()
        .find(|row| row.decode().unwrap().time == 15)
        .unwrap()
        .id()
        .unwrap();
    assert_eq!(pin.output::<Label>(reader).unwrap(), Some(1));
    assert_eq!(pin.output::<Partition>(reader).unwrap(), Some(1));
}

/// Only a neighbour probe has a nearest row to elect. The callback catches
/// every other shape, and its commit still refuses.
#[test]
fn only_a_neighbour_probe_elects_a_first_row() {
    for stab in [false, true] {
        let home = builder(&RamDisk::new(), 8)
            .bind_producer::<Label>(|_, _| Ok(0))
            .bind_row_producer::<Partition>(move |reads, id, _| {
                let track = reads.read_field(id, Marker::TRACK)?;
                let first = if stab {
                    let probe = IndexProbe::Stab(Value::Int(12));
                    reads.probe_first::<Windows>(track, &probe).is_err()
                } else {
                    let probe = IndexProbe::Exact(Value::Int(12));
                    reads.probe_first::<Moments>(track, &probe).is_err()
                };
                assert!(first);
                Ok(0)
            })
            .open()
            .unwrap()
            .0;
        let who = principal(&home, "writer", EDITOR);
        let s = home.session(who).unwrap();
        let before = s.pin().unwrap().commit();
        let refused = s
            .act(Run::fresh(who, Edit {}), |d, _| {
                let track = d.insert(Track {
                    calendar: 1,
                    support: 1,
                })?;
                d.insert(booking(track, 1, 10, 20, 0.1))
            })
            .and_then(Acted::executed);
        assert!(
            matches!(
                refused.as_ref().map_err(worth_query_runtime::error_inner),
                Err(worth_query_runtime::ErrorInner::ProducerDefect {
                    producer,
                    ..
                }) if *producer == Partition::PRODUCER.name()
            ),
            "{refused:?}"
        );
        assert_eq!(s.pin().unwrap().commit(), before);
    }
}
