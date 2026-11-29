//! An invariant's name reads are charged to its work meter: once the budget
//! is spent a read refuses `WorkExhausted` and never reaches the names.
use std::num::NonZeroU64;

use super::{
    admit_name_source, CustomInvariantNamePosture, CustomInvariantNameReadDenial,
    CustomInvariantNameSource, CustomInvariantNameView, CustomInvariantRecordName,
};
use crate::contracts::lineage::data::name_resolution::PersistentNameKey;
use crate::contracts::lineage::data::{
    LineageRecordTarget, PersistentNameBirthParts, PersistentNameSubjectKind,
};
use crate::validation::custom_rule::CustomInvariantWorkMeter;

struct NoNames;
impl CustomInvariantNameView for NoNames {
    fn record_name(&self, _: LineageRecordTarget) -> CustomInvariantRecordName {
        CustomInvariantRecordName::Unnamed
    }
    fn recorded_name(
        &self,
        _: PersistentNameSubjectKind,
        _: &[u8; 32],
    ) -> Option<PersistentNameKey> {
        None
    }
    fn scheme_of(&self, _: PersistentNameKey) -> Option<&str> {
        None
    }
    fn birth_of(&self, _: PersistentNameKey) -> Option<&PersistentNameBirthParts> {
        None
    }
    fn born_record(&self, _: PersistentNameKey) -> Option<LineageRecordTarget> {
        None
    }
}

impl CustomInvariantNameSource for NoNames {
    fn read_with_budget(
        &self,
        _: CustomInvariantNamePosture,
        _: Option<&crate::validation::custom_rule::CustomInvariantReadBudget<'_>>,
        read: &mut dyn FnMut(&dyn CustomInvariantNameView),
    ) -> Result<(), CustomInvariantNameReadDenial> {
        read(self);
        Ok(())
    }

    fn scheme_subject(&self, _: &str) -> Option<(PersistentNameSubjectKind, String)> {
        None
    }
}

#[test]
fn a_spent_work_budget_refuses_name_reads_with_work_exhausted() {
    let meter = CustomInvariantWorkMeter::new(NonZeroU64::new(1));
    assert!(admit_name_source(Some(&NoNames), &meter).is_ok());
    assert!(matches!(
        admit_name_source(Some(&NoNames), &meter),
        Err(CustomInvariantNameReadDenial::WorkExhausted)
    ));
}

#[test]
fn a_validation_without_names_refuses_unavailable_without_spending_work() {
    let meter = CustomInvariantWorkMeter::new(NonZeroU64::new(1));
    assert!(matches!(
        admit_name_source(None, &meter),
        Err(CustomInvariantNameReadDenial::Unavailable)
    ));
    assert!(admit_name_source(Some(&NoNames), &meter).is_ok());
}
