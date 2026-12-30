//! A release is a required scalar output. The reader door can never
//! request this calculation, nor inspect the tracked operands behind it.
use super::{ProducedOutput, ProducerRegistry};
use crate::{schema::aspect_id, Error};
use worth_query_decl::{
    decode_atomic, encode_atomic, FoldSubject, ReleasedFold, WorthEntity, WorthFold,
};
use worth_relational::{AspectDecl, DerivedDecl, FoldLine, FoldNode, Unproduced};

impl ProducerRegistry {
    pub(crate) fn fold<F: WorthFold<Audience = ReleasedFold>>(&mut self) {
        let settlement = self.settlement.clone();
        let name = F::FOLD.name();
        self.install_settled(
            name,
            Box::new(move |program, layouts, _| {
                let decl = crate::schema::installed_fold::<F>(program, true)?;
                let table = FoldSubject::<F>::ENTITY.table();
                let (node, edge) = crate::schema::fold_fields(decl, |table| {
                    layouts.get(&table).ok_or(Error::Undeclared { name })
                })?;
                let aspect = aspect_id(name, "produced", 0);
                let settlement = settlement.clone();
                let derived = DerivedDecl::released_fold::<F>(
                    aspect,
                    decl.along().kind().get(),
                    node,
                    edge,
                    move |driver, inputs| {
                        let denied = || Unproduced::refused("release unavailable");
                        settlement.confine(
                            |_| denied(),
                            || {
                                let mut lines = Vec::with_capacity(inputs.lines.len());
                                for line in inputs.lines {
                                    let (fields, value) = line.row;
                                    let answer = decode_atomic::<F::Summary>(&value)
                                        .map_err(|_| denied())?;
                                    lines.push(FoldLine {
                                        id: line.id,
                                        target: line.target,
                                        visible: line.visible,
                                        readable: line.readable,
                                        row: (fields, answer),
                                    });
                                }
                                let node = FoldNode {
                                    readable: inputs.readable,
                                    row: inputs.row,
                                    lines,
                                };
                                let unavailable = |_| worth_relational::Error::ReleaseUnavailable;
                                let answer = driver
                                    .released(
                                        node,
                                        |v| F::project_node(v).map_err(unavailable),
                                        |v| F::project_edge(v).map_err(unavailable),
                                    )
                                    .map_err(|_| denied())?;
                                encode_atomic(&answer).map_err(|_| denied())
                            },
                        )
                    },
                )
                .with_version(decl.producer().version());
                Ok(ProducedOutput {
                    producer: name,
                    table,
                    aspect: AspectDecl::field(aspect, table, worth_authz::FieldPolicy::Open),
                    derived,
                    group: None,
                    meter: None,
                })
            }),
        );
    }
}
