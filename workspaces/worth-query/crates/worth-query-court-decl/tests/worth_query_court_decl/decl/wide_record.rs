use std::convert::Infallible;
use worth_query_testkit_decl::fragment_fixture::*;

#[derive(Debug, Eq, PartialEq)]
struct Wide([u64; 20]);

impl Record<Wide> for Bindings {
    fn record() -> impl Shape<Wide, Self> {
        field("c0", |row: &Wide| row.0[0])
            .and("c1", |row: &Wide| row.0[1])
            .and("c2", |row: &Wide| row.0[2])
            .and("c3", |row: &Wide| row.0[3])
            .and("c4", |row: &Wide| row.0[4])
            .and("c5", |row: &Wide| row.0[5])
            .and("c6", |row: &Wide| row.0[6])
            .and("c7", |row: &Wide| row.0[7])
            .and("c8", |row: &Wide| row.0[8])
            .and("c9", |row: &Wide| row.0[9])
            .then(
                field("c10", |row: &Wide| row.0[10])
                    .and("c11", |row: &Wide| row.0[11])
                    .and("c12", |row: &Wide| row.0[12])
                    .and("c13", |row: &Wide| row.0[13])
                    .and("c14", |row: &Wide| row.0[14])
                    .and("c15", |row: &Wide| row.0[15])
                    .and("c16", |row: &Wide| row.0[16])
                    .and("c17", |row: &Wide| row.0[17])
                    .and("c18", |row: &Wide| row.0[18])
                    .and("c19", |row: &Wide| row.0[19]),
            )
            .build(
                |Then(
                    (c0, c1, c2, c3, c4, c5, c6, c7, c8, c9),
                    (c10, c11, c12, c13, c14, c15, c16, c17, c18, c19),
                ),
                 _: &mut ValueDecodeAdmission<'_>| {
                    Ok::<_, Infallible>(Wide([
                        c0, c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14, c15, c16,
                        c17, c18, c19,
                    ]))
                },
            )
    }
}

#[test]
fn composed_lists_round_trip_twenty_distinct_columns_in_constructor_order() {
    let shape = <Bindings as Record<Wide>>::record();
    let row = Wide(std::array::from_fn(|index| 90 + index as u64));
    let encoded = shape.encode(&row, "wide").unwrap();
    assert_eq!(encoded.len(), 20);
    assert_eq!(
        shape.decode(&encoded, "wide", &mut |_, _| Ok(())).unwrap(),
        row
    );
}
