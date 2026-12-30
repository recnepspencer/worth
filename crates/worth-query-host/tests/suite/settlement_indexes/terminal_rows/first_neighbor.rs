use super::*;
use worth_query_host::{ProducerReads, Unproduced};

fn election<
    C: worth_query_decl::ReadsField<Marker, { Marker::TIME.position() }>
        + worth_query_decl::ReadsField<Marker, { Marker::TRACK.position() }>
        + worth_query_decl::Probes<Moments>,
>(
    reads: &mut ProducerReads<'_, C>,
    id: EntityRef<Marker>,
    expected: [i64; 2],
) -> Result<u64, Unproduced> {
    if reads.field(id, Marker::TIME)? != 15 {
        return Ok(0);
    }
    let track = reads.field(id, Marker::TRACK)?;
    assert!(reads
        .probe_first::<Moments>(track, &IndexProbe::Exact(Value::Int(12)))
        .is_err());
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
        assert_eq!(reads.field(first, Marker::TIME)?, time);
    }
    Ok(1)
}

#[test]
fn ranked_and_terminal_readers_elect_the_minimum_id_at_their_nearest_visible_key() {
    let home = builder(&RamDisk::new(), 8)
        .produce::<Label>(|reads, id| election(reads, id, [10, 20]))
        .produce_rows::<Partition>(|reads, id, _| {
            if reads.field(id, Marker::TIME)? == 15 {
                let track = reads.field(id, Marker::TRACK)?;
                assert!(reads
                    .probe_first::<Windows>(track, &IndexProbe::Stab(Value::Int(12)))
                    .is_err());
            }
            election(reads, id, [11, 19])
        })
        .open()
        .unwrap()
        .0;
    let who = principal(&home, "writer", EDITOR);
    let s = home.session(who).unwrap();
    s.act::<Edit, _>(Run::Fresh, who, None, |d| {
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
    assert_eq!(pin.produced::<Label, _>(reader).unwrap(), Some(1));
    assert_eq!(pin.produced::<Partition, _>(reader).unwrap(), Some(1));
}
