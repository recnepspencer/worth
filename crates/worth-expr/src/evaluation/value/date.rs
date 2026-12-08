//! Calendar-day values. The day count is the whole representation, so its
//! integer order is date order.
use worth_value::CivilDate;

use super::{ExpressionValue, Repr};

impl ExpressionValue {
    pub fn date(value: CivilDate) -> Self {
        Self(Repr::Date(value.days_since_unix_epoch()))
    }

    pub fn as_date(&self) -> Option<CivilDate> {
        match self.0 {
            Repr::Date(days) => Some(CivilDate::from_days_since_unix_epoch(days)),
            _ => None,
        }
    }
}
