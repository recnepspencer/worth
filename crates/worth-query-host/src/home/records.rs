//! Program records and home entities use keyed global rows, read through
//! one view's own root ([`worth_relational::ReadView::keyed_record`]).

use worth_relational::Tx;
use worth_value::Value;

use crate::schema::HomeLayout;
use crate::Error;

/// A record that does not decode.
pub(crate) fn corrupt(what: &'static str) -> Error {
    worth_relational::Error::Corrupt(what).into()
}

/// The space program keyed records of `home` live in.
pub(crate) fn program_space(home: &HomeLayout) -> String {
    format!("worth.record.{}", home.name)
}

/// Keyed record `key` of `home` as `tx` leaves it; the read joins its
/// read set.
pub(crate) fn read_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
) -> Result<Option<Vec<Value>>, Error> {
    let key = home.key_bytes(key)?;
    let id = worth_relational::record_id(&program_space(home), &key);
    Ok(worth_relational::keyed_fields(tx.record(id)?, &key)?)
}

/// Writes keyed record `key` of `home` in `tx`, or deletes it on `None`.
pub(crate) fn write_keyed(
    tx: &mut Tx,
    home: &HomeLayout,
    key: &[Value],
    fields: Option<Vec<Value>>,
) -> Result<(), Error> {
    let key = home.key_bytes(key)?;
    Ok(tx.write_program_record(&program_space(home), &key, fields)?)
}
