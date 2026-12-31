use super::EntityLayout;
use crate::{kernel::fold_installed, Error};
use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::lowering::WorthFold;
use worth_query_decl::{lowering::FoldDecl, lowering::FoldMode, ProgramDecl};

pub fn installed_fold<F: WorthFold>(
    program: &ProgramDecl,
    release: bool,
) -> Result<FoldDecl, Error> {
    let decl = F::FOLD;
    if !fold_installed(
        program.parts().folds.contains(&decl),
        decl.binds::<F>(),
        matches!(decl.mode(), FoldMode::Releases { .. }),
        release,
    ) {
        return Err(Error::Undeclared { name: decl.name() });
    }
    Ok(decl)
}

pub fn fold_fields<'a>(
    decl: FoldDecl,
    layout: impl Fn(TableId) -> Result<&'a EntityLayout, Error>,
) -> Result<(Vec<SchemaAspectId>, Vec<SchemaAspectId>), Error> {
    let fields = |table, positions: &[usize]| {
        positions
            .iter()
            .map(|&i| layout(table)?.aspect_of(i))
            .collect::<Result<Vec<_>, Error>>()
    };
    Ok((
        fields(TableId::derive(decl.along().from()), decl.node())?,
        fields(decl.along().table(), decl.edge())?,
    ))
}
