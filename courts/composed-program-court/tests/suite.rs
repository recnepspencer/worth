//! The application has two independent homes with the same identity and inputs.
//! Only the flat reference program binds and reads the declarations directly.
#![forbid(unsafe_code)]

mod suite {
    mod recovery;
    mod supplier_quotes;

    use std::sync::Arc;

    use cad_assembly::{
        clearance, install_assembly, AssemblyPart, AssemblyRead, Clearance, Quote, Seat,
    };
    use cad_model::{diameter, install_model, Body, ByRadius, Diameter, ModelPart, PositiveRadius};
    use worth_query_decl::{
        worth_program, Action, BranchAuthorization, Declares, EntityRef, RebacPolicy, Value,
        WorthAction, WorthProgram,
    };
    use worth_query_decl::{Ability, Disclosed, IndexProbe, Rights, ScopeKey, Timestamp};
    use worth_query_host::{
        Draft, Error, Grant, GrantTarget, Home, HomeId, Run, Session, SnapshotRead, MAIN,
    };
    use worth_query_open::{
        BirthKey, CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia,
    };
    use worth_query_ops::OpsHome;

    #[derive(WorthAction)]
    #[worth(name = "cad.edit", writes(Body, Seat))]
    pub struct Edit {}

    worth_program! {
        pub struct ComposedCadApp;
        name: "cad.app",
        parts: [ModelPart, AssemblyPart],
        actions: [Edit],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    worth_program! {
        pub struct FlatCadApp;
        name: "cad.app",
        entities: [Body, Seat],
        indexes: [ByRadius],
        rules: [PositiveRadius],
        producers: [Diameter, Clearance], recipes: [Quote],
        actions: [Edit],
        authorization: BranchAuthorization::all_from(RebacPolicy::new()),
    }

    fn config() -> HomeConfig {
        let Some(key) = BirthKey::new([19; 32]) else {
            unreachable!("the paired simulation key is nonzero")
        };
        HomeConfig::new(
            HomeId::from_bytes([42; 16]),
            Arc::new(ManualClock::new(Timestamp::from_unix_micros(1_000_000))),
            CursorKey::new([7; 32]),
        )
        .birth_key(key)
    }

    struct Homes {
        composed: Home<ComposedCadApp>,
        flat: Home<FlatCadApp>,
    }

    impl Homes {
        fn open(
            composed: HomeBuilder<ComposedCadApp>,
            flat: HomeBuilder<FlatCadApp>,
        ) -> Result<Self, Error> {
            // Bind the consumer first. Settlement must follow the declared
            // dependency even when the flat program binds in the opposite order.
            let (composed, _) = composed
                .bind_part::<AssemblyPart>(install_assembly)
                .bind_part::<ModelPart>(install_model)
                .open()?;
            let (flat, _) = flat
                .bind_producer::<Diameter>(diameter)
                .bind_producer::<Clearance>(clearance)
                .bind_recipe::<Quote>(|reads, &body| {
                    Ok(cad_assembly::quote_bytes(
                        reads.view(body)?.radius,
                        reads.field(body, Body::COST)?,
                    ))
                })
                .open()?;
            Ok(Self { composed, flat })
        }

        fn ram() -> Result<Self, Error> {
            Self::open(
                HomeBuilder::new(RamMedia::new(&RamDisk::new()), config()),
                HomeBuilder::new(RamMedia::new(&RamDisk::new()), config()),
            )
        }

        fn seed(&self, cost: i64) -> Result<Drawing, Error> {
            let composed = enroll(&self.composed, "editor", EDITOR)?;
            let flat = enroll(&self.flat, "editor", EDITOR)?;
            assert_eq!(composed.principal(), flat.principal());
            let (body, seat) = edit(&composed, |draft| {
                let body = draft.part::<ModelPart>().insert(Body { radius: 4, cost })?;
                let seat = draft
                    .part::<AssemblyPart>()
                    .insert(Seat { body, bore: 15 })?;
                Ok((body, seat))
            })?;
            let reference = edit(&flat, |draft| {
                let body = draft.insert(Body { radius: 4, cost })?;
                Ok((body, draft.insert(Seat { body, bore: 15 })?))
            })?;
            assert_eq!((body, seat), reference);
            Ok(Drawing {
                composed,
                flat,
                body,
                seat,
            })
        }
    }

    const EDITOR: &[Ability] = &[
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Write,
        Ability::Enter,
        Ability::Commit,
        Ability::Fork,
        Ability::Merge,
    ];

    fn enroll<P: WorthProgram>(
        home: &Home<P>,
        name: &str,
        abilities: &[Ability],
    ) -> Result<Session<P>, Error> {
        let actor = home.govern(|tx| tx.set_principal(name.as_bytes(), true))?.0;
        for (label, target) in [
            ("rows", GrantTarget::Scope(ScopeKey::DEFAULT)),
            ("main", GrantTarget::Branch(MAIN)),
        ] {
            let id = worth_query_host::grant_named(format!("{name}-{label}").as_bytes());
            home.govern(|tx| tx.grant(&Grant::allow(id, actor, Rights::of(abilities), target)))?;
        }
        home.session(actor)
    }

    fn edit<P: WorthProgram + Declares<Action, Edit>, T>(
        session: &Session<P>,
        mut write: impl FnMut(&mut Draft<'_, P, Edit>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        Ok(session
            .act(Run::fresh(session.principal(), Edit {}), |draft, _| {
                write(draft)
            })?
            .executed()?
            .0)
    }

    struct Drawing {
        composed: Session<ComposedCadApp>,
        flat: Session<FlatCadApp>,
        body: EntityRef<Body>,
        seat: EntityRef<Seat>,
    }

    impl Drawing {
        fn resize(&self, radius: i64) -> Result<(), Error> {
            edit(&self.composed, |d| {
                d.part::<ModelPart>().set(self.body, Body::RADIUS, radius)
            })?;
            edit(&self.flat, |d| d.set(self.body, Body::RADIUS, radius))
        }

        fn rebore(&self, bore: i64) -> Result<(), Error> {
            edit(&self.composed, |d| {
                d.part::<AssemblyPart>().set(self.seat, Seat::BORE, bore)
            })?;
            edit(&self.flat, |d| d.set(self.seat, Seat::BORE, bore))
        }

        fn check(
            &self,
            radius: i64,
            bore: i64,
            diameter: i64,
            clearance: i64,
        ) -> Result<(), Error> {
            let assembly = AssemblyRead::new(self.composed.pin()?.program_part::<AssemblyPart>());
            let model = assembly.model();
            let body = model.body(self.body)?;
            let seat = assembly.seat(self.seat)?;
            let flat = self.flat.pin()?;
            let flat_body = flat.view(self.body)?;
            let flat_seat = flat.view(self.seat)?;
            assert_eq!((body.radius, body.cost), (flat_body.radius, flat_body.cost));
            assert_eq!((seat.body, seat.bore), (flat_seat.body, flat_seat.bore));
            assert_eq!(
                (body.radius, seat.body, seat.bore),
                (radius, self.body, bore)
            );
            let outputs = (model.diameter(self.body)?, assembly.clearance(self.seat)?);
            assert_eq!(
                outputs,
                (
                    flat.output::<Diameter>(self.body)?,
                    flat.output::<Clearance>(self.seat)?
                )
            );
            assert_eq!(outputs, (Some(diameter), Some(clearance)));
            let hits = model.by_radius(radius)?;
            let reference = flat
                .probe::<ByRadius>(&IndexProbe::Successor {
                    key: vec![Value::Int(radius)],
                    inclusive: true,
                    upper: Some(vec![Value::Int(radius)]),
                })?
                .iter()
                .map(|row| row.id())
                .collect::<Result<Vec<_>, _>>()?;
            assert_eq!(hits, reference);
            assert_eq!(hits, [self.body]);
            Ok(())
        }
    }

    #[test]
    fn edits_settle_only_dependent_outputs_and_reject_invalid_dimensions() -> Result<(), Error> {
        fn executions<P: WorthProgram>(home: &Home<P>) -> Result<(u64, u64), Error> {
            let stats = OpsHome::new(home).diagnostics();
            Ok((
                stats
                    .settlement_stats::<Diameter>(None)?
                    .settlement
                    .executions,
                stats
                    .settlement_stats::<Clearance>(None)?
                    .settlement
                    .executions,
            ))
        }

        let homes = Homes::ram()?;
        let drawing = homes.seed(17)?;
        drawing.check(4, 15, 8, 7)?;
        let check_runs = |expected| -> Result<(), Error> {
            assert_eq!(executions(&homes.composed)?, expected);
            assert_eq!(executions(&homes.flat)?, expected);
            Ok(())
        };
        check_runs((0, 0))?;
        drawing.rebore(19)?;
        drawing.check(4, 19, 8, 11)?;
        check_runs((0, 1))?;
        drawing.resize(6)?;
        drawing.check(6, 19, 12, 7)?;
        check_runs((1, 2))?;

        let body = drawing.body;
        for result in [
            edit(&drawing.composed, |d| {
                d.part::<ModelPart>().set(body, Body::RADIUS, 0)
            }),
            edit(&drawing.flat, |d| d.set(body, Body::RADIUS, 0)),
        ] {
            assert!(matches!(
                result,
                Err(ref err) if err.invariant().map(|v| v.rule()) == Some("cad.positive_radius")
            ));
        }
        drawing.check(6, 19, 12, 7)
    }

    #[test]
    fn merging_independent_edits_recomputes_clearance_from_both_heads() -> Result<(), Error> {
        let homes = Homes::ram()?;
        let drawing = homes.seed(17)?;
        let composed = drawing.composed.branches();
        let flat = drawing.flat.branches();
        let branch = composed.create("fit")?;
        assert_eq!(branch, flat.create("fit")?);
        composed.switch(branch)?;
        flat.switch(branch)?;
        drawing.rebore(20)?;
        drawing.check(4, 20, 8, 12)?;
        composed.switch(MAIN)?;
        flat.switch(MAIN)?;
        drawing.resize(6)?;
        drawing.check(6, 15, 12, 3)?;
        composed.merge_branch(branch, None, None)?;
        flat.merge_branch(branch, None, None)?;
        drawing.check(6, 20, 12, 8)
    }
}
