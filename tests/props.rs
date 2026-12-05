//! Property tests: random operation sequences must keep every invariant.

mod common;

use std::collections::{BTreeMap, BTreeSet};

use common::registry;
use gridstash::*;
use proptest::prelude::*;

type Inv = Inventory<u8>;

const DEFS: &[&str] = &[
    "ammo", "med", "rifle", "pistol", "armor", "backpack", "pouch", "case",
];

#[derive(Debug, Clone)]
enum Op {
    Add {
        def: usize,
        count: u32,
        data: u8,
        c: usize,
        best: bool,
    },
    Insert {
        def: usize,
        count: u32,
        data: u8,
        c: usize,
        x: u16,
        y: u16,
        rot: bool,
    },
    Move {
        i: usize,
        c: usize,
        x: u16,
        y: u16,
        rot: bool,
    },
    MoveAuto {
        i: usize,
        c: usize,
        best: bool,
    },
    Rotate {
        i: usize,
    },
    Swap {
        i: usize,
        j: usize,
    },
    Split {
        i: usize,
        amount: u32,
        c: usize,
        best: bool,
    },
    Merge {
        i: usize,
        j: usize,
    },
    Take {
        i: usize,
        n: u32,
    },
    Remove {
        i: usize,
    },
    Compact {
        c: usize,
    },
    Consolidate {
        c: usize,
    },
}

impl Op {
    /// Ops that never create or destroy units.
    fn conserves_units(&self) -> bool {
        !matches!(
            self,
            Op::Add { .. } | Op::Insert { .. } | Op::Take { .. } | Op::Remove { .. }
        )
    }
}

fn op_strategy() -> impl Strategy<Value = Op> {
    let def = 0..DEFS.len();
    let idx = 0usize..64;
    let coord = 0u16..9;
    prop_oneof![
        3 => (def.clone(), 1u32..150, 0u8..2, idx.clone(), any::<bool>())
            .prop_map(|(def, count, data, c, best)| Op::Add { def, count, data, c, best }),
        2 => (def, 1u32..70, 0u8..2, idx.clone(), coord.clone(), coord.clone(), any::<bool>())
            .prop_map(|(def, count, data, c, x, y, rot)| Op::Insert { def, count, data, c, x, y, rot }),
        3 => (idx.clone(), idx.clone(), coord.clone(), coord, any::<bool>())
            .prop_map(|(i, c, x, y, rot)| Op::Move { i, c, x, y, rot }),
        2 => (idx.clone(), idx.clone(), any::<bool>()).prop_map(|(i, c, best)| Op::MoveAuto { i, c, best }),
        1 => idx.clone().prop_map(|i| Op::Rotate { i }),
        2 => (idx.clone(), idx.clone()).prop_map(|(i, j)| Op::Swap { i, j }),
        2 => (idx.clone(), 0u32..70, idx.clone(), any::<bool>())
            .prop_map(|(i, amount, c, best)| Op::Split { i, amount, c, best }),
        2 => (idx.clone(), idx.clone()).prop_map(|(i, j)| Op::Merge { i, j }),
        1 => (idx.clone(), 0u32..70).prop_map(|(i, n)| Op::Take { i, n }),
        1 => idx.clone().prop_map(|i| Op::Remove { i }),
        1 => idx.clone().prop_map(|c| Op::Compact { c }),
        1 => idx.prop_map(|c| Op::Consolidate { c }),
    ]
}

fn fresh() -> Inv {
    let mut inv = Inventory::new(registry());
    inv.create_container(ContainerSpec::new(8, 6));
    inv.create_container(ContainerSpec::new(4, 4).with_rules(Rules::new().max_weight(6_000)));
    inv.clear_events();
    inv
}

fn auto(best: bool) -> AutoPlace {
    if best {
        AutoPlace::BEST_FIT
    } else {
        AutoPlace::FIRST_FIT
    }
}

fn rot(r: bool) -> Rotation {
    if r { Rotation::R90 } else { Rotation::R0 }
}

/// What a successful op did, for conservation checks.
enum Outcome {
    /// Units removed from the inventory (a detached tree).
    Removed(ItemStack<u8>),
    /// Units added: (def, count).
    Added(&'static str, u32),
    /// Change in number of stacks for unit-conserving ops.
    StackDelta(i64),
}

fn apply(inv: &mut Inv, op: &Op) -> Result<Outcome> {
    let items: Vec<ItemId> = inv.items().map(|v| v.id).collect();
    let conts: Vec<ContainerId> = inv.containers().map(|c| c.id).collect();
    let item = |i: usize| {
        items
            .get(i % items.len().max(1))
            .copied()
            .unwrap_or(ItemId::from_raw(999_999).unwrap())
    };
    let cont = |c: usize| conts[c % conts.len()];
    Ok(match *op {
        Op::Add {
            def,
            count,
            data,
            c,
            best,
        } => {
            inv.add(
                cont(c),
                ItemStack::with_data(DEFS[def], count, data),
                auto(best),
            )?;
            Outcome::Added(DEFS[def], count)
        }
        Op::Insert {
            def,
            count,
            data,
            c,
            x,
            y,
            rot: r,
        } => {
            inv.insert(
                cont(c),
                ItemStack::with_data(DEFS[def], count, data),
                (x, y),
                rot(r),
            )?;
            Outcome::Added(DEFS[def], count)
        }
        Op::Move { i, c, x, y, rot: r } => {
            inv.move_item(item(i), cont(c), (x, y), rot(r))?;
            Outcome::StackDelta(0)
        }
        Op::MoveAuto { i, c, best } => {
            inv.move_auto(item(i), cont(c), auto(best))?;
            Outcome::StackDelta(0)
        }
        Op::Rotate { i } => {
            inv.rotate(item(i))?;
            Outcome::StackDelta(0)
        }
        Op::Swap { i, j } => {
            inv.swap(item(i), item(j))?;
            Outcome::StackDelta(0)
        }
        Op::Split { i, amount, c, best } => {
            inv.split_auto(item(i), amount, cont(c), auto(best))?;
            Outcome::StackDelta(1)
        }
        Op::Merge { i, j } => {
            let r = inv.merge(item(i), item(j))?;
            Outcome::StackDelta(if r.source_remaining == 0 { -1 } else { 0 })
        }
        Op::Take { i, n } => Outcome::Removed(inv.take(item(i), n)?),
        Op::Remove { i } => Outcome::Removed(inv.remove(item(i))?),
        Op::Compact { c } => {
            inv.compact(cont(c))?;
            Outcome::StackDelta(0)
        }
        Op::Consolidate { c } => Outcome::StackDelta(-(inv.consolidate_stacks(cont(c))? as i64)),
    })
}

fn unit_totals(inv: &Inv) -> BTreeMap<String, u64> {
    let mut m = BTreeMap::new();
    for v in inv.items() {
        *m.entry(v.def.id().to_string()).or_insert(0) += v.count as u64;
    }
    m
}

fn tree_totals(s: &ItemStack<u8>, m: &mut BTreeMap<String, u64>) {
    *m.entry(s.def.to_string()).or_insert(0) += s.count as u64;
    for c in &s.contents {
        tree_totals(&c.stack, m);
    }
}

/// Mirror of the inventory rebuilt purely from events.
#[derive(Default, Debug, PartialEq)]
struct Mirror {
    items: BTreeMap<ItemId, (DefId, u32, Placement)>,
    containers: BTreeSet<ContainerId>,
}

impl Mirror {
    fn of(inv: &Inv) -> Self {
        Mirror {
            items: inv
                .items()
                .map(|v| (v.id, (v.def.id().clone(), v.count, v.placement)))
                .collect(),
            containers: inv.containers().map(|c| c.id).collect(),
        }
    }

    fn apply(&mut self, e: &Event) {
        match e {
            Event::Added {
                item,
                def,
                count,
                at,
            } => {
                assert!(
                    self.items
                        .insert(*item, (def.clone(), *count, *at))
                        .is_none()
                );
            }
            Event::Removed { item, from, .. } => {
                let (_, _, at) = self.items.remove(item).expect("removed item existed");
                assert_eq!(at, *from);
            }
            Event::Moved { item, from, to } => {
                let e = self.items.get_mut(item).expect("moved item exists");
                assert_eq!(e.2, *from);
                e.2 = *to;
            }
            Event::StackChanged { item, old, new } => {
                let e = self.items.get_mut(item).expect("stack exists");
                assert_eq!(e.1, *old);
                e.1 = *new;
            }
            Event::ContainerCreated { container, .. } => {
                assert!(self.containers.insert(*container));
            }
            Event::ContainerRemoved { container, .. } => {
                assert!(self.containers.remove(container));
            }
            _ => unreachable!("unknown event"),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    /// After every op: no overlaps, everything in bounds, grids consistent;
    /// failed ops change nothing; units are conserved (or change by exactly
    /// what was added/removed); events replay to the same state.
    #[test]
    fn random_ops_keep_invariants(ops in prop::collection::vec(op_strategy(), 1..80)) {
        let mut inv = fresh();
        let mut mirror = Mirror::of(&inv);
        for op in &ops {
            let before = inv.clone();
            let totals_before = unit_totals(&inv);
            let stacks_before = inv.len() as i64;
            match apply(&mut inv, op) {
                Err(_) => {
                    prop_assert!(inv == before, "failed op {:?} mutated state", op);
                    prop_assert!(inv.events().is_empty(), "failed op {:?} emitted events", op);
                }
                Ok(outcome) => {
                    let totals_after = unit_totals(&inv);
                    match outcome {
                        Outcome::StackDelta(d) => {
                            prop_assert!(op.conserves_units());
                            prop_assert_eq!(&totals_after, &totals_before, "units not conserved by {:?}", op);
                            prop_assert_eq!(inv.len() as i64, stacks_before + d, "stack count off after {:?}", op);
                        }
                        Outcome::Added(def, n) => {
                            let mut expected = totals_before.clone();
                            *expected.entry(def.to_string()).or_insert(0) += n as u64;
                            prop_assert_eq!(&totals_after, &expected);
                        }
                        Outcome::Removed(tree) => {
                            let mut sum = totals_after.clone();
                            tree_totals(&tree, &mut sum);
                            sum.retain(|_, v| *v > 0);
                            prop_assert_eq!(&sum, &totals_before);
                        }
                    }
                    for e in inv.drain_events() {
                        mirror.apply(&e);
                    }
                }
            }
            if let Err(msg) = inv.verify_integrity() {
                return Err(TestCaseError::fail(format!("after {op:?}: {msg}")));
            }
        }
        prop_assert_eq!(mirror, Mirror::of(&inv));
    }

    /// Undoing every operation restores the initial state exactly, and the
    /// events emitted by undo keep a mirror in sync.
    #[test]
    fn undo_everything_restores_start(ops in prop::collection::vec(op_strategy(), 1..50)) {
        let mut inv = fresh();
        inv.set_undo_limit(usize::MAX);
        let start = inv.clone();
        let mut mirror = Mirror::of(&inv);
        let mut ok = 0;
        for op in &ops {
            let n = inv.events().len();
            // Successful ops that change nothing are not recorded.
            if apply(&mut inv, op).is_ok() && inv.events().len() > n {
                ok += 1;
            }
        }
        prop_assert_eq!(inv.undo_len(), ok);
        while inv.undo() {
            inv.verify_integrity().map_err(TestCaseError::fail)?;
        }
        prop_assert!(inv == start);
        for e in inv.drain_events() {
            mirror.apply(&e);
        }
        prop_assert_eq!(mirror, Mirror::of(&inv));
    }

    /// A transaction that fails at the end leaves no trace.
    #[test]
    fn failed_transactions_leave_no_trace(ops in prop::collection::vec(op_strategy(), 1..30)) {
        let mut inv = fresh();
        for op in &ops[..ops.len() / 2] {
            let _ = apply(&mut inv, op);
        }
        inv.clear_events();
        let before = inv.clone();
        let res: Result<()> = inv.transaction(|inv| {
            for op in &ops[ops.len() / 2..] {
                let _ = apply(inv, op);
            }
            Err(Error::ZeroCount)
        });
        prop_assert!(res.is_err());
        prop_assert!(inv == before);
        prop_assert!(inv.events().is_empty());
    }
}

#[cfg(feature = "serde")]
proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// Save -> JSON -> load reproduces the inventory exactly, ids included.
    #[test]
    fn serde_round_trip(ops in prop::collection::vec(op_strategy(), 0..60)) {
        let mut inv = fresh();
        for op in &ops {
            let _ = apply(&mut inv, op);
        }
        let save = inv.to_save();
        let json = serde_json::to_string(&save).unwrap();
        let back: gridstash::save::SaveData<u8> = serde_json::from_str(&json).unwrap();
        prop_assert_eq!(&back, &save);
        let loaded = Inventory::from_save(registry(), back).unwrap();
        prop_assert!(loaded == inv);
        loaded.verify_integrity().map_err(TestCaseError::fail)?;
        prop_assert_eq!(loaded.to_save(), save);
    }
}
