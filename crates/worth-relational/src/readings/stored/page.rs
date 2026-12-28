//! Keep the exact reverse routes with the page across a cold reopen.
use super::*;
use crate::readings::{recorded::Route, PageRoutes};
use Value::{Entity, UInt};

impl PageRoutes {
    pub(super) fn encode(&self, out: &mut Vec<Value>) {
        out.push(UInt(usize_to_u64(self.projection.len())));
        for (table, aspect) in &self.projection {
            out.extend([UInt(table.get().into()), UInt(aspect.get().into())]);
        }
        out.push(UInt(usize_to_u64(self.exact.len())));
        for route in &self.exact {
            match *route {
                Route::Posting(aspect, key) => {
                    out.extend([UInt(0), UInt(aspect.get().into()), Entity(key)])
                }
                Route::Row(row) => out.extend([UInt(1), Entity(row)]),
                Route::Field(row, aspect) => {
                    out.extend([UInt(2), Entity(row), UInt(aspect.get().into())])
                }
            }
        }
    }
}

impl StoredReads<'_> {
    pub(super) fn pairs(&mut self, name: Option<&'static str>) -> Option<Option<Read>> {
        let operands = self.bytes()?;
        let routes = self.routes(true)?;
        Some(name.map(|producer| Read::Pairs {
            producer,
            operands,
            routes,
        }))
    }

    pub(super) fn coverage(&mut self, name: Option<&'static str>) -> Option<Option<Read>> {
        let partition = if self.flag()? {
            Some((self.len()?, self.entity()?))
        } else {
            None
        };
        let routes = self.routes(partition.is_some())?;
        Some(name.map(|producer| Read::Coverage {
            producer,
            partition,
            routes,
        }))
    }

    fn routes(&mut self, exact: bool) -> Option<PageRoutes> {
        let mut routes = PageRoutes::default();
        for _ in 0..self.len()? {
            let field = (TableId::new(self.id()?), SchemaAspectId::new(self.id()?));
            if !routes.projection.insert(field) {
                return None;
            }
        }
        for _ in 0..self.len()? {
            let route = match self.uint()? {
                0 => Route::Posting(SchemaAspectId::new(self.id()?), self.entity()?),
                1 => Route::Row(self.entity()?),
                2 => Route::Field(self.entity()?, SchemaAspectId::new(self.id()?)),
                _ => return None,
            };
            if !routes.exact.insert(route) {
                return None;
            }
        }
        (!routes.projection.is_empty() && routes.exact.is_empty() != exact).then_some(routes)
    }
}
