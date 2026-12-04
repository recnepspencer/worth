#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SelectedQueryBasisRetentionStop {
    Basis,
    Admission(worth_relational::facade::mvcc::CompanionPreflightStop),
}
