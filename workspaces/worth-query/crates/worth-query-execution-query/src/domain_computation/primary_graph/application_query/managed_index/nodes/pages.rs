//! Relational node backing used by genuine Query Source and provider writers.
pub use worth_relational::facade::indexes::{NodePages, PageEdit};

pub mod inspection {
    pub use worth_relational::facade::indexes::PageInspection;
}

#[cfg(test)]
mod edit;
#[cfg(test)]
mod tests;
