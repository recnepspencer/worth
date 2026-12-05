use super::{
    WorthQueryDomainOperationGraphReadRole, WorthQueryOperationGraphReadRole,
    WorthQueryOperationGraphReadScope,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum WorthQueryOperationGraphReadContract {
    NotRequired,
    Declared {
        roles: Vec<WorthQueryOperationGraphReadRole>,
    },
    DeclaredDomain {
        roles: Vec<WorthQueryDomainOperationGraphReadRole>,
    },
}

impl WorthQueryOperationGraphReadContract {
    pub fn roles(&self) -> &[WorthQueryOperationGraphReadRole] {
        match self {
            Self::Declared { roles } => roles,
            Self::NotRequired | Self::DeclaredDomain { .. } => &[],
        }
    }

    pub fn read_scopes_with_positions(
        &self,
    ) -> impl Iterator<Item = (usize, usize, &WorthQueryOperationGraphReadScope)> {
        self.roles()
            .iter()
            .enumerate()
            .flat_map(|(role_index, role)| {
                role.read_scopes()
                    .iter()
                    .enumerate()
                    .map(move |(scope_index, scope)| (role_index, scope_index, scope))
            })
    }

    /// Field projections at one locus, in the same order as the declared roles and scopes.
    pub fn field_read_scopes<'a>(
        &'a self,
        entity: &str,
        aspect: &str,
    ) -> impl Iterator<Item = (usize, usize, &'a WorthQueryOperationGraphReadScope)> {
        self.roles()
            .iter()
            .enumerate()
            .flat_map(move |(role_index, role)| {
                role.field_read_scopes(entity, aspect)
                    .map(move |(scope_index, scope)| (role_index, scope_index, scope))
            })
    }

    pub fn domain_roles(&self) -> &[WorthQueryDomainOperationGraphReadRole] {
        match self {
            Self::DeclaredDomain { roles } => roles,
            Self::NotRequired | Self::Declared { .. } => &[],
        }
    }
}
