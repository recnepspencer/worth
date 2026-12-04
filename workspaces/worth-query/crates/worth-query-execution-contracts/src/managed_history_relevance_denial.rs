use worth_relational::facade::history::RelationalAuthoredWriteDenial;

#[derive(Debug)]
pub enum ManagedHistoryRelevanceDenial {
    Native(RelationalAuthoredWriteDenial),
    Provider(crate::managed_index_denial::WorthQueryManagedIndexWorkDenial),
}
