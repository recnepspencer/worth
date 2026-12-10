//! Calendar-day values. The day count is the whole representation, so its
//! integer order is date order.
use worth_value::CivilDate;

use super::{ExpressionValue, Repr};

impl ExpressionValue {
    pub fn date(value: CivilDate) -> Self {
        Self(Repr::Date(value.days_since_unix_epoch()))
    }

    pub fn as_date(&self) -> Option<CivilDate> {
        let Repr::Date(days) = self.0 else {
            return None;
        };
        Some(CivilDate::from_days_since_unix_epoch(days))
    }
}
