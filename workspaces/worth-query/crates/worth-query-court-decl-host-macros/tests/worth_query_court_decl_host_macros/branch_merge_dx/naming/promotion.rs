use worth_query_host::facade::forks::{AuthContext, ForkSpec};

use super::reconciliation::{at, birth, part};
use super::*;

#[test]
fn a_promoted_birth_keeps_its_name_after_the_fork_is_discarded() {
    let clock = WorthQueryAdmissionClock::system();
    let path = super::super::home_path("named-promotion");
    for directory in [None, Some(path.as_path())] {
        let home = open(directory, &clock);
        let principal = authenticated(&home, &clock);
        let agent = home.session(principal.clone());
        let main = agent.branch();
        let fork = agent
            .branches()
            .fork_environment(ForkSpec::sandbox("named/part"))
            .unwrap();
        let request = WorthQueryRequestScope::new(
            None,
            WorthQueryCancellationSource::new().token(),
            clock.clone(),
        );
        let inside = fork.session(&principal, &request).unwrap();
        let branch = inside.branch();
        birth(&inside, branch, "promoted", "promoted");
        let name = part(&inside, branch, "promoted").unwrap()[0].name;
        drop(inside);
        let previous = at(&agent, main);
        let key = agent
            .branches()
            .allocate_promotion_key(&fork, main, previous)
            .unwrap();
        agent
            .branches()
            .promote_from_fork(&fork, main, previous, key)
            .unwrap();
        fork.discard(&AuthContext::new(principal, &request))
            .map_err(|(_, denial)| denial)
            .unwrap();
        assert_eq!(part(&agent, main, "promoted").unwrap()[0].name, name);
        if let Some(path) = directory {
            drop(home);
            let reopened = open(Some(path), &clock);
            let agent = reopened.session(authenticated(&reopened, &clock));
            assert_eq!(
                part(&agent, agent.branch(), "promoted").unwrap()[0].name,
                name
            );
        }
    }
}
