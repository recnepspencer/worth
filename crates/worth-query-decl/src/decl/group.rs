//! Producer subject declarations and the fields determining membership.
use crate::decl::WorthEntity;
use crate::{decl::EntityDecl, EntityId, Error};
use worth_value::Value;

/// A producer ranges over a row type or its occupied groups.
// v2-guard: law-trait
pub trait WorthSubject: 'static {
    type Ref: Clone + Ord + Send + Sync + 'static;
    type Input: WorthEntity;
    const GROUP: Option<GroupDecl>;
    #[doc(hidden)]
    fn bind(owner: EntityId, key: &[Value]) -> Result<Self::Ref, Error>;
}

/// One schema identity, shared by every producer over this group.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupDecl {
    pub name: &'static str,
    pub owner: EntityDecl,
    pub fields: &'static [u16],
    pub components: Option<ComponentDecl>,
}

impl GroupDecl {
    /// Occupancy and connectivity are visible with the owner. The same
    /// check applies to the declared subject and the registered writer.
    #[doc(hidden)]
    pub fn check_fields(&self, member: &EntityDecl, entities: &[EntityDecl]) -> Result<(), Error> {
        // A same-named declaration may give a field a different policy.
        let registered = |row: &EntityDecl| {
            if entities.contains(row) {
                Ok(())
            } else {
                Err(Error::invalid(
                    self.name,
                    "group inputs must match the registered entities",
                ))
            }
        };
        registered(member)?;
        let open = |row: &EntityDecl, pos: u16| {
            row.field_decls()
                .get(usize::from(pos))
                .map(|f| f.shape())
                .filter(|shape| shape.policy().is_open())
                .ok_or_else(|| Error::invalid(self.name, "group membership requires open fields"))
        };
        for &pos in self.fields {
            let shape = open(member, pos)?;
            if shape.is_optional() || !shape.is_key() || !shape.kind().is_ordered() {
                return Err(Error::invalid(
                    self.name,
                    "group keys must be required ordered fields",
                ));
            }
        }
        if let Some(components) = self.components {
            if let Some(pos) = components.prescribed {
                open(member, pos)?;
            }
            for &join in components.joins {
                if let ComponentJoin::Link {
                    row,
                    from,
                    to,
                    participates,
                } = join
                {
                    registered(&row)?;
                    for pos in [from, to].into_iter().chain(participates) {
                        open(&row, pos)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Connectivity is independent of the payload of a member or link.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentDecl {
    pub prescribed: Option<u16>,
    pub joins: &'static [ComponentJoin],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentJoin {
    Relation(crate::decl::RelationDecl),
    Link {
        row: EntityDecl,
        from: u16,
        to: u16,
        participates: Option<u16>,
    },
}
