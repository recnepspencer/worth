//! The anchored world: the shared persistent-naming program plus the `touch`
//! edit, its capturing producer pair and output tree, on its own installed
//! program in a Memory or a Directory Home. The schema declares the anchored
//! operations only while this world installs (`installing`), so every other
//! program is unchanged.
use super::*;
use crate::persistent_naming::world::home::{checkpoint, location, open_program};
use std::cell::Cell;
use std::path::PathBuf;
use worth_query_host::facade::{WorthQueryApplicationHome, WorthQueryApplicationHomeLocation};

thread_local! {
    static INSTALLING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the installation running on this thread is an anchored world's.
pub fn installing() -> bool {
    INSTALLING.with(Cell::get)
}

pub struct AnchoredProgram;
impl ApplicationProgramDefinition<Schema> for AnchoredProgram {
    type Contributions = (Contribution,);
    type Outputs = ApplicationProgramOutputs<(super::super::Graph, Graph)>;
    type Rules = ApplicationRuleLeaf;
    const IDENTITY: ApplicationProgramIdentity =
        ApplicationProgramIdentity::new("persistent-naming.anchored-program.v1");
    fn feature_specs() -> Vec<ApplicationFeatureSpec> {
        let entry = crate::persistent_naming::entry()
            .action::<super::super::successor::Binding, Completion>()
            .finish_action()
            .action::<Binding, Delivery>()
            .finish_action()
            .finish();
        vec![entry, super::super::feature(), feature()]
    }
}

/// Runs `intent` as one installed operation without a source.
macro_rules! run {
    ($world:expr, $intent:expr, $idempotency:expr) => {
        $world
            .request()
            .advanced()
            .mutate($intent)
            .without_source()
            .idempotency(&$idempotency)
            .execute_in_program(
                $world.host(),
                worth_query_host::facade::runtime::ExecutionAllocationPolicy::SystemAllocation,
            )
            .map_err(|cause| format!("{cause:?}"))
    };
}

const BUILD: &str = "91820000-0000-0000-0000-00000000a720";
type Home = WorthQueryApplicationHome<Schema, AnchoredProgram>;

fn open(location: WorthQueryApplicationHomeLocation) -> Home {
    INSTALLING.with(|installing| installing.set(true));
    let home = open_program::<AnchoredProgram>(location, BUILD);
    INSTALLING.with(|installing| installing.set(false));
    home
}

/// One live anchored world and its operator's request.
pub struct AnchoredWorld {
    home: Option<Home>,
    directory: Option<PathBuf>,
    scope: worth_query_host::facade::admission::authenticated_principal::WorthQueryRequestScope,
    principal: WorthQueryAuthenticatedExternalPrincipal<Schema>,
}

impl AnchoredWorld {
    /// The seeded world in a Memory and in a new Directory Home, each with
    /// the label it is reported under.
    pub fn homes() -> [(Self, &'static str); 2] {
        let directory = location();
        [
            (
                Self::over(open(WorthQueryApplicationHomeLocation::MemoryOnly), None),
                "memory",
            ),
            (
                Self::over(
                    open(WorthQueryApplicationHomeLocation::Directory(
                        directory.clone(),
                    )),
                    Some(directory),
                ),
                "directory",
            ),
        ]
    }

    fn over(home: Home, directory: Option<PathBuf>) -> Self {
        let scope = request_scope();
        let principal = authenticate_operator(home.runtime().installed_schema(), &scope);
        Self {
            home: Some(home),
            directory,
            scope,
            principal,
        }
    }

    pub fn host(&self) -> &WorthQueryProgramApplicationRuntime<Schema, AnchoredProgram> {
        self.home.as_ref().expect("the Home is open").runtime()
    }

    pub fn request(&self) -> WorthQueryApplicationRequest<'_, '_, '_, Schema> {
        self.host().request(&self.principal, &self.scope)
    }

    /// Captures a checkpoint now, so a later reopen restores it plus the tail.
    pub fn checkpoint(&self) {
        checkpoint(self.home.as_ref().expect("the Home is open"));
    }

    /// Crashes the Directory Home (drops it still owned) and reopens the
    /// directory as a fresh installation; the operator authenticates anew.
    pub fn crash_and_reopen(&mut self) {
        let directory = self
            .directory
            .clone()
            .expect("only a Directory Home reopens");
        drop(self.home.take());
        *self = Self::over(
            open(WorthQueryApplicationHomeLocation::Directory(
                directory.clone(),
            )),
            Some(directory),
        );
    }

    /// Runs `plan` as one committed sculpt operation.
    pub fn committed(&self, token: &str, plan: Plan) {
        sculpt::author(token, plan);
        let intent = sculpt::Intent {
            token: token.to_owned(),
        };
        let outcome = run!(self, intent, format!("sculpt:{token}"));
        assert!(
            matches!(outcome, Ok(outputs::Outcome::Committed { .. })),
            "{token}: {outcome:?}"
        );
    }

    /// Edits member `key` to `value`.
    pub fn edit_member(&self, key: &str, value: u64) {
        let edit = edit::Edit {
            key: key.to_owned(),
            value,
        };
        let outcome = run!(
            self,
            edit::member::Intent(edit),
            format!("member:{key}:{value}")
        );
        assert!(
            matches!(outcome, Ok(outputs::Outcome::Committed { .. })),
            "{key}: {outcome:?}"
        );
    }

    /// The names `keys` carry now, read by one probe. The probe writes model
    /// `a`'s value, the anchored output's source.
    pub fn names(&self, token: &str, keys: &[&str], ordinal: u64) -> Vec<WorthQueryName<Member>> {
        let intent = probe::Intent {
            token: token.to_owned(),
            keys: outputs::keys(keys),
            value: 200 + ordinal,
        };
        let _ = run!(self, intent, format!("probe:{token}:{ordinal}"));
        let observed = probe::take(token);
        keys.iter().map(|key| named(&observed, key)).collect()
    }

    /// `body` and the `tool` that will cut it, each under its own occurrence.
    pub fn authored(&self, token: &str) -> [WorthQueryName<Member>; 2] {
        self.committed(
            token,
            Plan {
                creates: keys(&["body", "tool"]),
                steps: vec![
                    Step::Birth("body".into(), birth(&format!("{token}-body"), "authored")),
                    Step::Birth("tool".into(), birth(&format!("{token}-tool"), "authored")),
                ],
                ..Plan::default()
            },
        );
        let [body, tool] = self.names(token, &["body", "tool"], 0)[..] else {
            unreachable!("two keys read two names")
        };
        [body, tool]
    }

    pub fn member_value(&self, key: &str) -> u64 {
        self.request()
            .query(query::member::Read(key.to_owned()))
            .execute()
            .unwrap()
            .rows()[0]
            .value
    }

    pub fn model_value(&self, key: &str) -> u64 {
        self.request()
            .query(query::model::Read(key.to_owned()))
            .execute()
            .unwrap()
            .rows()[0]
            .value
    }
}
