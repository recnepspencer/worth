//! Lower each statically declared summary into its own relational tree.
use super::{aspect_id, EntityLayout, IndexPlan, LoweredIndex};
use crate::Error;
use std::{collections::BTreeMap, marker::PhantomData};
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{
    lowering::ReductionDecl, lowering::ReductionRegistry, ProgramDecl, ReductionLeaf,
    WorthReduction,
};
use worth_relational::{ReductionPlan, ReductionSource, SchemaBuilder};

struct Source<R>(PhantomData<R>);
impl<R: WorthReduction> ReductionSource for Source<R> {
    type Summary = R::Summary;
    const SIGNED: Option<fn(&R::Summary) -> Option<(u64, i128)>> = R::Summary::SIGNED;
    fn leaf(values: &[worth_value::Value]) -> Result<R::Summary, worth_relational::Error> {
        R::project(values).map_err(|_| worth_relational::Error::Schema("invalid reduction leaf"))
    }
}
type Install = fn(SchemaAspectId, Vec<SchemaAspectId>) -> Result<ReductionPlan, Error>;
#[derive(Default)]
pub(crate) struct Registry(BTreeMap<&'static str, (ReductionDecl, Install)>);
impl ReductionRegistry for Registry {
    fn register<R: WorthReduction>(&mut self) {
        self.0.insert(
            R::NAME,
            (ReductionDecl::of::<R>(), |aspect, sources| {
                worth_query_decl::lowering::validate_summary::<R::Summary>().map_err(|error| {
                    if let worth_query_decl::Error::UnlawfulSummary { law, .. } = error {
                        Error::UnlawfulSummary {
                            reduction: R::NAME,
                            law,
                        }
                    } else {
                        error.into()
                    }
                })?;
                let decl = ReductionDecl::of::<R>();
                Ok(ReductionPlan::new::<Source<R>>(
                    aspect,
                    decl.group,
                    sources,
                    decl.keys.len(),
                    decl.order.len(),
                ))
            }),
        );
    }
}

impl Registry {
    pub(super) fn install(
        &self,
        program: &ProgramDecl,
        layouts: &BTreeMap<TableId, EntityLayout>,
        indexes: &mut BTreeMap<&'static str, LoweredIndex>,
        mut builder: SchemaBuilder,
    ) -> Result<SchemaBuilder, Error> {
        for (logical, d) in program.parts().reductions.iter().enumerate() {
            let name = d.name;
            let Some((registered, install)) = self.0.get(name) else {
                return Err(Error::Undeclared { name });
            };
            let table = d.row.table();
            let layout = layouts.get(&table).ok_or(Error::Undeclared { name })?;
            if registered != d {
                return Err(Error::unsupported(name, "foreign reduction"));
            }
            let sources = std::iter::once(&d.via)
                .chain(d.keys)
                .chain(d.order)
                .chain(d.leaf)
                .map(|&i| layout.aspect_of(usize::from(i)))
                .collect::<Result<_, _>>()?;
            let aspect = aspect_id(name, "reduction", 0);
            builder = builder.reduction(install(aspect, sources)?);
            let plan = IndexPlan::Reduction {
                aspect,
                logical,
                owner: d.owner.table(),
                slot: 0,
            };
            indexes.insert(
                name,
                LoweredIndex {
                    table,
                    plan,
                    derived_input: true,
                },
            );
        }
        Ok(builder)
    }
}
