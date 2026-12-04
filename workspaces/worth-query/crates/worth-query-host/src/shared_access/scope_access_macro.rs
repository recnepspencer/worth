//! `worth_query_scope_access!`: one declaration owns a schema's stock scope
//! grants, read/watch capabilities, governed disclosure and grant/revoke
//! actions, all over typed vocabulary.

/// Why a stock scope grant refused before any effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorthQueryScopeGrantRefusal {
    /// The grantee's principal mapping is disabled.
    GranteeMappingDisabled,
    /// The grantee's mapping links no principal, or more than one.
    GranteeUnmapped,
    /// The grant identifier is not a valid entity key.
    InvalidGrantKey,
}

/// Declares a schema's stock scope access in module `module`.
///
/// ```text
/// worth_query_scope_access! {
///     pub mod project_access for Schema {
///         context: DesktopContext,
///         scope: Inbox => InboxRow::COL.inbox_id,
///         principal: Owner => OwnerRow::COL.owner_id,
///         mapping: Mapping {
///             identity: MappingRow::COL.external_identity,
///             status: MappingRow::COL.mapping_status,
///         } => MappingOwner,
///         reads: [InboxRow::COL.inbox_id, InboxRow::COL.inbox_name],
///     }
/// }
/// ```
///
/// The scope key is a `String` field; `principal` names the principal
/// binding's identity field; `mapping` names the external-identity mapping and
/// its relation to the principal; `reads` lists the scope fields a governed
/// read or watch may observe. The module contains:
///
/// - `ScopeAccessMembers`: the grant records, capability contexts, read/watch
///   operations and capability contracts. Add it to the contribution members.
/// - `GrantScopeAccess`/`GrantScopeAccessBinding`/`ScopeAccessGranted` with
///   `ScopeGrantHandler`, and `RevokeScopeAccess`/`RevokeScopeAccessBinding`/
///   `ScopeAccessRevoked` with `ScopeRevokeHandler`: register both as
///   contribution `action` members (each declares its pure operation).
/// - `disclosure()` and `scope_view()`: the governed disclosure of a shared
///   query, so `disclose_field_by(field, scope_view(), influence)` names no
///   classification or disclosure string.
///
/// Every grant dimension is typed: access is [`super::ScopeAccess`], action,
/// purpose and disclosure are [`super::ScopeGrantAction`],
/// [`super::ScopeGrantPurpose`] and [`super::ScopeGrantDisclosure`]. Stock
/// item names are fixed, so a schema declares one stock scope access.
#[macro_export]
macro_rules! worth_query_scope_access {
    (
        $vis:vis mod $module:ident for $Schema:ident {
            context: $Context:ident,
            scope: $Scope:ident => $ScopeRow:ident :: COL . $scope_key:ident,
            principal: $Principal:ident => $PrincipalRow:ident :: COL . $principal_id:ident,
            mapping: $Mapping:ident {
                identity: $IdentityRow:ident :: COL . $mapping_identity:ident,
                status: $StatusRow:ident :: COL . $mapping_status:ident $(,)?
            } => $MappingTarget:ident,
            reads: [$($ReadRow:ident :: COL . $read:ident),+ $(,)?] $(,)?
        }
    ) => {
        $vis mod $module {
            #![allow(unused_imports, dead_code)]
            use super::*;
            use $crate::facade::declaration::application_capability::*;
            use $crate::facade::declaration::application_schema::{fragment::*, *};
            use $crate::facade::shared_access::{
                ScopeAccess, ScopeAccessBinding, ScopeGrantAction, ScopeGrantActionBinding,
                ScopeGrantDisclosure, ScopeGrantDisclosureBinding, ScopeGrantPurpose,
                ScopeGrantPurposeBinding,
            };

            $crate::__worth_query_scope_access_schema!($Schema, $Scope, $Principal);
            $crate::__worth_query_scope_access_contracts!(
                $Schema, $Scope, $Principal, $ScopeRow::COL.$scope_key,
                [$($ReadRow::COL.$read),+]
            );
            $crate::__worth_query_scope_access_actions!(
                $Schema, $Context, $Scope, $ScopeRow::COL.$scope_key,
                $Principal, $PrincipalRow::COL.$principal_id,
                $Mapping, $IdentityRow::COL.$mapping_identity, $StatusRow::COL.$mapping_status,
                $MappingTarget
            );
        }
    };
}

worth_query_admission::query_denial_report!(
    WorthQueryScopeGrantRefusal, "query.host.scope_grant", "The scope grant could not be prepared.",
    match {
        Self::GranteeMappingDisabled | Self::GranteeUnmapped => (NotFound),
        Self::InvalidGrantKey => (InvalidInput),
    }
);
