use worth_relational::facade::indexes::BoundedEntityFieldLookupDenialKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndexedSelectionReobserveDenial {
    UnexpectedFact,
    Lookup(BoundedEntityFieldLookupDenialKind),
    Overflow,
    WorkBudgetExceeded,
}
