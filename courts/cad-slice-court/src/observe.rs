//! What a reader observes of the slice, in forms gates compare across
//! media, reboots and principals: every body field as disclosed, the keys
//! a spatial probe answers, each body's mesh reference and mesh bytes.

use std::io::{self, Read};

use worth_query_decl::{SpatialBox, WorthProgram};
use worth_query_host::{BlobRef, DisclosedField, EntityId, Error, Probe, ReadAccess, Session};

use crate::assembly::Placed;
use crate::model::{BodiesInBounds, Body};

/// One body as one reader observes it: its id and every field as
/// disclosed; `None` when the body is hidden from (or absent for) the
/// reader.
pub type Observed = Option<(EntityId, [Option<DisclosedField>; 5])>;

/// Every placed body as `reader` observes it, from one pinned snapshot.
pub fn survey<P, R: ReadAccess<P>>(reader: &R, placed: &[Placed]) -> Result<Vec<Observed>, Error> {
    let snapshot = reader.pin()?;
    let mut seen = Vec::with_capacity(placed.len());
    for body in placed {
        seen.push(match snapshot.read(body.body) {
            Ok(row) => Some((
                row.entity(),
                [
                    row.field(Body::KEY).cloned(),
                    row.field(Body::BOUNDS).cloned(),
                    row.field(Body::VOLUME).cloned(),
                    row.field(Body::MESH).cloned(),
                    row.field(Body::SETTLED_BY).cloned(),
                ],
            )),
            Err(Error::NotFound(_)) => None,
            Err(other) => return Err(other),
        });
    }
    Ok(seen)
}

/// The keys of the bodies whose bounds meet `[min, max]`, as `reader`'s
/// spatial probe answers them, in key order.
pub fn keys_meeting<P, R: ReadAccess<P>>(
    reader: &R,
    (min, max): ([f64; 3], [f64; 3]),
) -> Result<Vec<u32>, Error> {
    let probe = Probe::overlapping(SpatialBox::new(min, max)?)?;
    let mut keys = Vec::new();
    for row in reader.probe::<BodiesInBounds>(&probe)? {
        keys.extend(row.value(Body::KEY)?);
    }
    keys.sort_unstable();
    Ok(keys)
}

/// The probe areas parity and reboot gates compare: one body's cell, a
/// grid row, a block straddling restricted bodies, and the whole assembly.
pub const PROBES: [([f64; 3], [f64; 3]); 4] = [
    ([0.0, 0.0, 0.0], [5.0, 5.0, 5.0]),
    ([0.0, 50.0, 0.0], [1000.0, 60.0, 100.0]),
    ([380.0, 0.0, 0.0], [520.0, 160.0, 100.0]),
    ([-1.0, -1.0, -1.0], [2000.0, 2000.0, 2000.0]),
];

/// Every probe of [`PROBES`] as `reader` answers it.
pub fn spatial_answers<P, R: ReadAccess<P>>(reader: &R) -> Result<Vec<Vec<u32>>, Error> {
    PROBES
        .iter()
        .map(|area| keys_meeting(reader, *area))
        .collect()
}

/// Each placed body's mesh reference — its content digest — as the
/// designer reads it; `None` when the row holds none.
pub fn mesh_digests<P, R: ReadAccess<P>>(
    reader: &R,
    placed: &[Placed],
) -> Result<Vec<Option<BlobRef>>, Error> {
    let snapshot = reader.pin()?;
    let mut digests = Vec::with_capacity(placed.len());
    for body in placed {
        let mesh = snapshot.read(body.body)?.value(Body::MESH)?.flatten();
        digests.push(mesh.map(|field| *field.blob()));
    }
    Ok(digests)
}

/// The bytes of `body`'s mesh: the outer refusal is the front door's (a
/// hidden row, a withheld field), the inner one a failed read of the
/// stored bytes, such as a chunk that no longer matches its digest.
pub fn read_mesh<P: WorthProgram>(
    session: &Session<P>,
    body: &Placed,
) -> Result<io::Result<Vec<u8>>, Error> {
    let Some(mut reader) = session.blobs().open(body.body, Body::MESH)? else {
        return Ok(Err(io::Error::new(io::ErrorKind::NotFound, "no mesh")));
    };
    let mut bytes = Vec::new();
    Ok(reader.read_to_end(&mut bytes).map(|_| bytes))
}
