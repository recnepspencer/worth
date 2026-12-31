//! A producer that rests on fields an actor may not read can still refuse
//! that actor's commit. The actor learns that nothing was released, and not
//! which output refused, why, or what else had failed beside it.

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy,
    WorthAction, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Acted, CancellationSource, Error, Home, RamDisk, RamMedia, Run, Session, SnapshotRead,
};

use super::fixture::{budget, config, principal, OWNER};

#[derive(WorthSchema)]
#[worth(entity = "mill.casting")]
pub struct Casting {
    pub size: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "mill.unquoted")]
pub enum Unquoted {
    #[worth(say = "nothing of size 0 is worth {cost}")]
    Loss { cost: i64 },
    #[worth(say = "a cost over {limit} needs a buyer")]
    TooDear { limit: i64 },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(namespace = "mill.unlabelled")]
pub enum Unlabelled {
    #[worth(say = "no quote")]
    NoQuote,
}

#[derive(WorthProducer)]
#[worth(
    producer = "mill.quote", subject = Casting, output = i64, refusal = Unquoted,
    reads(Casting::{SIZE, COST})
)]
pub struct Quote;

/// Prints the quote, and speaks for itself when there is none.
#[derive(WorthProducer)]
#[worth(
    producer = "mill.label", subject = Casting, output = i64, refusal = Unlabelled, uses(Quote)
)]
pub struct Label;

#[derive(WorthAction)]
#[worth(action = "mill.cast", writes(Casting))]
pub struct Cast {}

worth_program! {
    pub struct Mill;
    name: "mill.quotes", entities: [Casting], actions: [Cast], producers: [Quote, Label],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const LIMIT: i64 = 100;

struct World {
    _home: Home<Mill>,
    buyer: Session<Mill>,
    caster: Session<Mill>,
    casting: EntityRef<Casting>,
}

fn world(cost: i64) -> World {
    let home = Home::<Mill>::builder(RamMedia::new(&RamDisk::new()), config())
        .produce::<Quote>(|reads, casting| {
            let cost = reads.read_field(casting, Casting::COST)?;
            match reads.read_field(casting, Casting::SIZE)? {
                0 if cost > LIMIT => Err(Unquoted::TooDear { limit: LIMIT }.into()),
                0 => Err(Unquoted::Loss { cost }.into()),
                size => Ok(size * cost),
            }
        })
        .produce::<Label>(|reads, casting| match reads.output::<Quote>(casting) {
            Ok(quote) => quote.ok_or_else(|| Unlabelled::NoQuote.into()),
            Err(_) => Err(Unlabelled::NoQuote.into()),
        })
        .open()
        .unwrap()
        .0;
    let buyer = home.session(principal(&home, "buyer", OWNER)).unwrap();
    let plain = [Ability::Read, Ability::Write];
    let caster = home.session(principal(&home, "caster", &plain)).unwrap();
    let casting = resize(&buyer, |d| d.insert(Casting { size: 1, cost })).unwrap();
    World {
        _home: home,
        buyer,
        caster,
        casting,
    }
}

fn resize<R>(
    session: &Session<Mill>,
    mut write: impl FnMut(&mut worth_query_host::Draft<'_, Mill, Cast>) -> Result<R, Error>,
) -> Result<R, Error> {
    session
        .act(Run::fresh(session.principal(), Cast {}), |draft, _| {
            write(draft)
        })
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

impl World {
    fn shrink(&self, by: &Session<Mill>) -> Error {
        resize(by, |d| d.set(self.casting, Casting::SIZE, 0)).unwrap_err()
    }

    /// All the caster can come by: what its commit and its preview were
    /// refused with, the row and outputs as it reads them after, and the
    /// work those reads were charged.
    fn told(&self) -> String {
        let refused = self.shrink(&self.caster);
        assert!(matches!(refused, Error::ReleaseUnavailable), "{refused:?}");
        let previewed = self.caster.preview_act::<Cast, _, _>(
            self.caster.principal(),
            None,
            |d| d.set(self.casting, Casting::SIZE, 0),
            |(), preview| {
                use worth_query_host::SnapshotRead;
                let quote = preview.output::<Quote>(self.casting);
                Ok(format!("{quote:?}"))
            },
        );
        let read = self
            .caster
            .compute_job(budget(1 << 20, 1 << 20), CancellationSource::new().token())
            .unwrap()
            .run(|ctx| {
                let pin = ctx.snapshot();
                let size = pin.view(self.casting)?.size;
                let quote = pin.output::<Quote>(self.casting);
                let label = pin.output::<Label>(self.casting);
                Ok(format!("{size} {quote:?} {label:?}"))
            });
        format!(
            "{refused:?} {refused} {:?} {previewed:?} {read:?}",
            refused.kind()
        )
    }
}

#[test]
fn a_hidden_refusal_says_nothing() {
    let worlds = [5, 6, LIMIT + 1].map(world);
    let told = worlds.each_ref().map(World::told);
    assert!(told[0].contains("Withheld"), "{}", told[0]);
    for told in &told[1..] {
        assert_eq!(told, &worlds[0].told());
    }
    // Whoever may read the cost is told by the quote, never by the label
    // that caught its refusal and answered for itself.
    let evidence = [
        Unquoted::Loss { cost: 5 },
        Unquoted::Loss { cost: 6 },
        Unquoted::TooDear { limit: LIMIT },
    ];
    for (world, evidence) in worlds.iter().zip(evidence) {
        let head = world.buyer.pin().unwrap().commit();
        let refused = world.shrink(&world.buyer);
        let Error::ProducerRefused(refusal) = &refused else {
            panic!("{refused:?}")
        };
        assert_eq!(refusal.producer(), "mill.quote");
        assert_eq!(refusal.subject(), world.casting.id());
        assert_eq!(refusal.of::<Quote>().unwrap().unwrap(), evidence);
        assert!(refusal.of::<Label>().is_none());
        assert_eq!(world.buyer.pin().unwrap().commit(), head);
    }
}
