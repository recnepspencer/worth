//! A producer that rests on fields an actor may not read can still refuse
//! that actor's commit. The actor learns that nothing was released, and not
//! which output refused, why, or what else had failed beside it.

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, ProducerRefusal, RebacPolicy,
    WorthEntity, WorthProducer,
};
use worth_query_host::{Acted, Draft, Error, Home, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};
use worth_query_ops::CancellationSource;
use worth_query_ops::PinnedSnapshotOpsExt;

use super::fixture::{budget, config, principal, OWNER};

#[derive(WorthEntity)]
#[worth(name = "mill.casting")]
pub struct Casting {
    pub size: i64,
    #[worth(sensitive)]
    pub cost: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "mill.unquoted")]
pub enum Unquoted {
    #[worth(say = "nothing of size 0 is worth {cost}")]
    Loss { cost: i64 },
    #[worth(say = "a cost over {limit} needs a buyer")]
    TooDear { limit: i64 },
}

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "mill.unlabelled")]
pub enum Unlabelled {
    #[worth(say = "no quote")]
    NoQuote,
}

#[derive(WorthProducer)]
#[worth(
    name = "mill.quote", subject = Casting, output = i64, refusal = Unquoted,
    reads(Casting::{SIZE, COST})
)]
pub struct Quote;

/// Prints the quote, and speaks for itself when there is none.
#[derive(WorthProducer)]
#[worth(
    name = "mill.label", subject = Casting, output = i64, refusal = Unlabelled, uses(Quote)
)]
pub struct Label;

#[worth_query_host::action(name = "mill.insert_casting", writes(Casting))]
pub fn insert_casting(
    d: &mut Draft<'_, Mill, InsertCasting>,
    size: i64,
    cost: i64,
) -> Result<EntityRef<Casting>, Error> {
    d.insert(Casting { size, cost })
}

#[worth_query_host::action(name = "mill.set_size", writes(Casting))]
pub fn set_size(
    d: &mut Draft<'_, Mill, SetSize>,
    casting: EntityRef<Casting>,
    size: i64,
) -> Result<(), Error> {
    d.set(casting, Casting::SIZE, size)
}

worth_program! {
    pub struct Mill;
    name: "mill.quotes",

    declare: [Casting, Quote, Label, InsertCasting, SetSize],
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
    let home = worth_query_open::HomeBuilder::<Mill>::new(RamMedia::new(&RamDisk::new()), config())
        .bind_producer::<Quote>(|reads, casting| {
            let cost = reads.read_field(casting, Casting::COST)?;
            match reads.read_field(casting, Casting::SIZE)? {
                0 if cost > LIMIT => Err(Unquoted::TooDear { limit: LIMIT }.into()),
                0 => Err(Unquoted::Loss { cost }.into()),
                size => Ok(size * cost),
            }
        })
        .bind_producer::<Label>(|reads, casting| match reads.output::<Quote>(casting) {
            Ok(quote) => quote.ok_or_else(|| Unlabelled::NoQuote.into()),
            Err(_) => Err(Unlabelled::NoQuote.into()),
        })
        .open()
        .unwrap()
        .0;
    let buyer = home.session(principal(&home, "buyer", OWNER)).unwrap();
    let plain = [Ability::Read, Ability::Write];
    let caster = home.session(principal(&home, "caster", &plain)).unwrap();
    let casting = buyer
        .act(Run::fresh(InsertCasting { size: 1, cost }))
        .and_then(Acted::executed)
        .unwrap()
        .0;
    World {
        _home: home,
        buyer,
        caster,
        casting,
    }
}

impl World {
    fn shrink(&self, by: &Session<Mill>) -> Error {
        by.act(Run::fresh(SetSize {
            casting: self.casting,
            size: 0,
        }))
        .and_then(Acted::executed)
        .unwrap_err()
    }

    /// All the caster can come by: what its commit and its preview were
    /// refused with, the row and outputs as it reads them after, and the
    /// work those reads were charged.
    fn told(&self) -> String {
        let refused = self.shrink(&self.caster);
        assert!(
            matches!(refused, ref e if e.code() == "HOST_RELEASE_UNAVAILABLE"),
            "{refused:?}"
        );
        let previewed = self.caster.preview(
            Run::fresh(SetSize {
                casting: self.casting,
                size: 0,
            }),
            |(), preview| {
                use worth_query_host::SnapshotRead;
                let quote = preview.output::<Quote>(self.casting);
                Ok(format!("{quote:?}"))
            },
        );
        let read = self
            .caster
            .pin()
            .unwrap()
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
    let missing = Error::not_found_entity(worlds[0].casting.id());
    let withheld = Error::from(worth_query_decl::Error::Withheld { field: "cost" });
    let expected = (Error::NOT_AVAILABLE, None);
    assert_eq!(missing.external_refusal(), expected);
    assert_eq!(withheld.external_refusal(), expected);
    for world in &worlds {
        assert_eq!(world.shrink(&world.caster).external_refusal(), expected);
    }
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
        assert_eq!(
            refused.producer_refusal_meta(),
            Some(("mill.quote", world.casting.id()))
        );
        assert_eq!(
            refused
                .producer_refusal_checked::<Quote>()
                .unwrap()
                .unwrap(),
            evidence
        );
        assert!(refused.producer_refusal_checked::<Label>().is_none());
        let (spec, declared) = refused.external_refusal();
        assert_eq!(spec.code, "HOST_PRODUCER_REFUSED");
        assert_eq!(
            declared,
            Some(("mill.quote", evidence.to_string().as_str()))
        );
        assert_eq!(world.buyer.pin().unwrap().commit(), head);
    }
}
