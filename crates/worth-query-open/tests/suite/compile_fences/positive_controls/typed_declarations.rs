use super::*;

#[test]
fn inspected_revert_and_merge_keep_distinct_doors() {
    fn lawful<P: WorthProgram>(
        s: &Session<P>,
        id: worth_query_host::CommitId,
        source: worth_query_host::BranchId,
    ) -> Result<(), Error> {
        let b = s.branches();
        let r = b.review(worth_query_host::ReviewTarget::Revert(id))?;
        use worth_query_ops::OpsConflictReviewExt;
        r.inspect_revert_sides(|_, _, _| Ok(()))?;
        r.with_candidate(|_| Ok(()))?;
        r.commit(None, None)?;
        let mut merge: worth_query_host::ConflictReview<P> =
            b.review(worth_query_host::ReviewTarget::Merge(source))?;
        if let Some(field) = merge.conflicts().first().cloned() {
            merge.resolve(&field, worth_query_host::Side::Target)?;
        }
        let _ = merge.digest();
        merge.commit(None, None)?;
        Ok(())
    }
    let _ = lawful::<move_scope_door::Records>;
}

#[test]
fn positive_controls_compile_for_pair_producers() {
    #[derive(WorthEntity)]
    #[worth(name = "fence.part")]
    pub struct Part {
        pub size: u64,
    }

    #[derive(worth_query_decl::WorthSettledRow)]
    #[worth(name = "fence.pair", key(left, right), witnessed_by(left, right))]
    pub struct Pair {
        pub left: EntityRef<Part>,
        pub right: EntityRef<Part>,
        pub gap: u64,
        #[worth(sensitive)]
        pub price: Detailed<i64, NoRefusal>,
    }

    fn reads_each_side<
        W: WorthPairProducer<Left = Part, Right = Part>
            + worth_query_decl::lowering::ReadsField<
                Part,
                <Part as worth_query_decl::lowering::GroupField<0>>::Marker,
            >,
    >(
        reads: &mut ProducerReads<'_, W>,
        (left, right): (EntityRef<Part>, EntityRef<Part>),
        size: FieldRef<Part, u64, <Part as worth_query_decl::lowering::GroupField<0>>::Marker>,
    ) -> Result<u64, ProducerStop> {
        Ok(reads.read_field(left, size)? + reads.read_field(right, size)?)
    }

    fn installs<P, W>(builder: HomeBuilder<P>) -> HomeBuilder<P>
    where
        P: WorthProgram + Declares<PairProducer, W> + Declares<Settled, Pair>,
        W: WorthPairProducer<Left = Part, Right = Part, Row = Pair>
            + worth_query_decl::lowering::ReadsField<
                Part,
                <Part as worth_query_decl::lowering::GroupField<0>>::Marker,
            >,
    {
        builder.bind_pair_producer::<W>(
            |reads, left, right| {
                let gap = reads_each_side(reads, (left, right), Part::SIZE)?;
                Ok::<Option<OpenOf<Pair>>, _>(Some(PairOpen { gap }))
            },
            Box::new(|_, _, _, _| Ok(0)),
        )
    }

    #[allow(dead_code)]
    fn check<P, W>(builder: HomeBuilder<P>)
    where
        P: WorthProgram + Declares<PairProducer, W> + Declares<Settled, Pair>,
        W: WorthPairProducer<Left = Part, Right = Part, Row = Pair>
            + worth_query_decl::lowering::ReadsField<
                Part,
                <Part as worth_query_decl::lowering::GroupField<0>>::Marker,
            >,
    {
        let _ = installs::<P, W>(builder);
    }
}

#[test]
fn strict_name_controls() {
    use pick_parts::*;
    use worth_query_decl::lowering::*;
    use worth_query_decl::*;
    #[derive(WorthEntity)]
    #[worth(name = "pick.assembly", structural)]
    pub struct Assembly {
        pub version: u64,
    }
    #[derive(WorthEntity)]
    #[worth(name = "pick.use", disclosed_with = Assembly)]
    pub struct Pick {
        pub assembly: EntityRef<Assembly>,
        #[worth(link = Uses)]
        pub part: EntityRef<Part>,
        #[worth(within = part, on_broken = clear, standing = state)]
        pub face: Option<NamedRef<Names>>,
        pub state: Option<NameStanding>,
    }
    #[derive(WorthRelation)]
    #[worth(name = "pick.uses", from = Pick, to = Part, max_out = 1, on_delete = block)]
    pub struct Uses;
    let parts = worth_query_decl::lowering::ProgramParts::new()
        .entities(&[Assembly::ENTITY, Part::ENTITY, Face::ENTITY, Pick::ENTITY])
        .naming(&[Names::SCHEME])
        .relations(&[Uses::RELATION]);
    ProgramDecl::assemble("pick", 1, &parts).unwrap();
}

#[test]
fn imported_ask_is_discovered_without_a_field_list() {
    use pick_parts::{Face, Imported, Names, Part};
    use worth_query_decl::lowering::*;
    use worth_query_decl::*;
    #[derive(WorthReferenceGate)]
    #[worth(name = "release.references")]
    struct ReleaseReferences;

    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "release.policy",
        &[BranchGateDecl::reference::<ReleaseReferences>()],
        &[],
    );
    let parts = worth_query_decl::lowering::ProgramParts::new()
        .entities(&[Part::ENTITY, Face::ENTITY, Imported::ENTITY])
        .naming(&[Names::SCHEME])
        .policies(&[POLICY]);
    let program = ProgramDecl::assemble("pick", 1, &parts).unwrap();
    assert_eq!(
        program.reference_fields(ReleaseReferences::NAME),
        Some([(Imported::ENTITY.table(), Imported::FACE.index())].as_slice())
    );
}

#[test]
fn structural_labels_and_nested_typed_values_compile() {
    use worth_query_decl::lowering::{WorthEntity, WorthProducer};
    use worth_query_decl::{
        lowering::AdmittedIn, lowering::Structural, BoundedVec, Label, WorthEntity, WorthRecipe,
    };
    #[derive(WorthBinaryValue)]
    #[worth(name = "stock.point", structural)]
    struct Point {
        coordinates: [i32; 3],
    }
    #[derive(WorthBinaryValue)]
    #[repr(u8)]
    #[worth(name = "stock.status")]
    enum Status {
        Open = 1,
        Closed = 2,
    }
    #[derive(WorthEntity)]
    #[worth(name = "stock.pick", structural)]
    struct Pick {
        title: Label<80>,
        status: Status,
        points: BoundedVec<Option<Point>, 8>,
    }
    #[derive(WorthRecipe)]
    #[worth(name = "stock.show", question = EntityRef<Pick>, output = bool, labels(Pick::TITLE), reads(Pick::TITLE))]
    struct Show;
    fn admitted<T: AdmittedIn<Structural>>() {}
    admitted::<BoundedVec<Option<Point>, 8>>();
    assert!(Pick::ENTITY.is_structural());
    assert_eq!(Show::PRODUCER.label_fields(), &[Pick::TITLE.id()]);
}
