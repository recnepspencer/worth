# Memoized readings

A fresh producer names its inputs, declared tables and optional fields.
Choose the narrowest direct reading that covers the callback's own reads.
Include every other input that can change its answer in the recipe bytes.
Use the supplied `Confined` for all snapshot work.

```rust
let owners = [assembly.id()];
let members = Reading::for_relation_owners(Member::RELATION, &owners);
let total = pin.produce::<Summary>(Reading::for_rows(&assembly.id().to_le_bytes(), &[]), |parent| {
    parent.produce::<Mass, _, _>(members, |child| {
        let batch = child.neighbors_in_many::<Member, Weight>(&[assembly], 500)?;
        Ok(batch.unique_targets().iter()
            .filter_map(|&id| batch.target(id))
            .map(|row| row.weight)
            .sum::<u64>())
    })
})?;
```

Here the result covers up to 500 neighbors. Include the bound in the inputs
if it varies. Declare the relation and both endpoint types in `reads(..)`.
With `memo(Occurrence::WEIGHT)`, the projection may include only weight.
`neighbors` and `neighbors_in` return typed IDs without disclosing fields.
An empty incident range counts. Adding, removing or moving its first or last
edge changes the reading. Editing a neighbor's transform leaves it reusable.

Use `confined.produced::<Placed, _>(subject)?` to read a required producer's
settled output on a declared, admitted subject. This tracks the output aspect
even when its inputs fall outside the memo's declared fields. A subject
outside the footprint or a projection containing an undeclared field returns
`Error::OutsideFootprint`.

Every nested call runs on the same pin. The parent retains child footprints
through all levels, including a child's reads before a handled error.
Resident, shared and durable hits validate those dependencies even after
child eviction. If a bounded diff cannot establish reuse, the host recomputes.
The Home release fence covers the full answer. Only answers disclosed through
one stable posture can be cached. A hit requires that exact posture again.

`MemoWriter::produce_persisted` propagates persistence to nested demands.
A plain pin never writes durable entries. Change the producer version when
its computation changes and the program version when disclosure rules change.
Demanding an ancestor or closing a wait cycle returns
`Error::CyclicProducerDependency`. A seventeenth active demand stops with
`ExecutionStop::BudgetExceeded`, even when every key differs.
