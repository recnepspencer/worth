//! Fixed-work move and seeded scratch reconstruction on the scalar program.
use super::{
    config, insert_line_op, principal, Edit, Order, PickLine, Units, Wave, WaveOp, WaveOut,
    WaveSeedLine, OWNER,
};
use worth_query_decl::{worth_program, BranchAuthorization, RebacPolicy};
use worth_query_host::{Acted, Home, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

worth_program! {
    pub struct Picking;
    name:"stock.scale",

    declare: [Order,PickLine, Units, Edit],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn picking() -> (Home<Picking>, Session<Picking>) {
    let home =
        worth_query_open::HomeBuilder::<Picking>::new(RamMedia::new(&RamDisk::new()), config())
            .bind_producer::<Units>(|reads, wave| {
                reads.members(&wave)?.into_iter().try_fold(0, |sum, id| {
                    Ok(sum + reads.read_field(id, PickLine::UNITS)?)
                })
            })
            .open()
            .unwrap()
            .0;
    let s = home.session(principal(&home, "picker", OWNER)).unwrap();
    (home, s)
}

fn pick(s: &Session<Picking>, ops: Vec<WaveOp>) -> WaveOut {
    s.act(Run::fresh(Edit {
        ops: worth_query_decl::BoundedVec::new(ops).unwrap(),
    }))
    .and_then(Acted::executed)
    .unwrap()
    .0
}

#[test]
fn moving_one_member_visits_two_keys_at_both_scales() {
    for size in [10, 10_000] {
        let (home, s) = picking();
        let seeded = pick(&s, vec![WaveOp::SeedRange { count: size }]);
        let (order, id) = (seeded.orders[0], seeded.lines[0]);
        let stats = || {
            worth_query_ops::OpsHome::new(&home)
                .diagnostics()
                .settlement_stats::<Units>(None)
                .unwrap()
        };
        let before = stats();
        pick(
            &s,
            vec![WaveOp::SetCarrier {
                line: id,
                carrier: 2,
            }],
        );
        let work = stats().since(before).unwrap();
        assert_eq!(
            (work.settlement.group_key_visits, work.settlement.executions),
            (2, 2)
        );
        assert_eq!(
            s.pin()
                .unwrap()
                .output::<Units>(&worth_query_decl::lowering::GroupRef::<Wave>::new(
                    order,
                    (2, 8)
                ))
                .unwrap(),
            Some(2)
        );
    }
}

#[test]
fn seeded_edits_agree_with_a_fresh_home_and_a_cold_sum() {
    let (_home, s) = picking();
    let owners_out = pick(
        &s,
        vec![
            WaveOp::InsertOrder { number: 1 },
            WaveOp::InsertOrder { number: 2 },
        ],
    );
    let owners = [owners_out.orders[0], owners_out.orders[1]];
    let mut state = 0xbeef_5497_1135_u64;
    let mut next = || {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
        state >> 32
    };
    let mut live = Vec::new();
    for _ in 0..60 {
        let carrier = next() % 4;
        let owner = (next() % 2) as usize;
        let value = 1 + next() % 50;
        let i = next() as usize % live.len().max(1);
        match next() % 5 {
            0..=1 if !live.is_empty() => {
                let (id, _, _, _) = live.swap_remove(i);
                pick(&s, vec![WaveOp::DeleteLine { line: id }]);
            }
            2 if !live.is_empty() => {
                let (id, _, key, _) = &mut live[i];
                *key = carrier;
                pick(&s, vec![WaveOp::SetCarrier { line: *id, carrier }]);
            }
            3 if !live.is_empty() => {
                let (id, _, _, units) = &mut live[i];
                *units = value;
                pick(
                    &s,
                    vec![WaveOp::SetUnits {
                        line: *id,
                        units: value,
                    }],
                );
            }
            _ => {
                let id = pick(&s, vec![insert_line_op(owners[owner], carrier)]).lines[0];
                live.push((id, owner, carrier, 1u64));
            }
        }
        let (_scratch, other) = picking();
        let fresh_out = pick(
            &other,
            vec![WaveOp::SeedTwoOrdersAndLines {
                lines: live
                    .iter()
                    .map(|&(_, owner, carrier, units)| WaveSeedLine {
                        owner_idx: owner as u8,
                        carrier,
                        units,
                    })
                    .collect(),
            }],
        );
        let fresh = [fresh_out.orders[0], fresh_out.orders[1]];
        for owner in 0..2 {
            for key in 0..4 {
                let sum: u64 = live
                    .iter()
                    .filter(|(_, o, k, _)| (*o, *k) == (owner, key))
                    .map(|entry| entry.3)
                    .sum();
                let actual = s
                    .pin()
                    .unwrap()
                    .output::<Units>(&worth_query_decl::lowering::GroupRef::<Wave>::new(
                        owners[owner],
                        (key, 8),
                    ))
                    .unwrap();
                assert_eq!(actual, (sum > 0).then_some(sum));
                assert_eq!(
                    actual,
                    other
                        .pin()
                        .unwrap()
                        .output::<Units>(&worth_query_decl::lowering::GroupRef::<Wave>::new(
                            fresh[owner],
                            (key, 8)
                        ))
                        .unwrap()
                );
            }
        }
    }
}
