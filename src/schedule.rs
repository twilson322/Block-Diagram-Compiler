//! Groups ops by rate and finds the values that have to be held between runs of a slow group.

use crate::program::{Id, Program};

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub every: u32,
    pub values: Vec<Id>,
    pub updates: Vec<usize>,
    pub writes_outputs: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    pub groups: Vec<Group>,
    pub held: Vec<Id>,
    pub counters: Vec<u32>,
}

impl Schedule {
    pub fn of(program: &Program) -> Schedule {
        let mut groups = Vec::new();
        let mut home = vec![usize::MAX; program.values.len()];
        for (id, value) in program.values.iter().enumerate() {
            if !value.op.is_leaf() {
                let group = group_at(&mut groups, value.every);
                groups[group].values.push(id);
                home[id] = group;
            }
        }
        // States update last, after every group has read the old value.
        let last = groups.last().map_or(1, |group: &Group| group.every);
        let mut rates: Vec<u32> = program.states.iter().map(|state| state.every).collect();
        rates.push(1);
        rates.sort_by_key(|&every| (every != last, every));
        rates.dedup();
        for every in rates {
            let group = group_at(&mut groups, every);
            groups[group].writes_outputs = every == 1;
            let same = program.states.iter().enumerate().filter(|(_, state)| state.every == every);
            groups[group].updates = same.map(|(k, _)| k).collect();
        }
        let mut counters: Vec<u32> = groups.iter().map(|group| group.every).collect();
        counters.retain(|&every| every > 1);
        counters.sort_unstable();
        counters.dedup();
        Schedule { held: held(program, &groups, &home), groups, counters }
    }

    pub fn holds(&self, id: Id) -> bool {
        self.held.binary_search(&id).is_ok()
    }
}

fn group_at(groups: &mut Vec<Group>, every: u32) -> usize {
    if groups.last().is_none_or(|group| group.every != every) {
        let (values, updates) = (Vec::new(), Vec::new());
        groups.push(Group { every, values, updates, writes_outputs: false });
    }
    groups.len() - 1
}

fn held(program: &Program, groups: &[Group], home: &[usize]) -> Vec<Id> {
    let mut held = Vec::new();
    for (idx, group) in groups.iter().enumerate() {
        let by_values = group.values.iter().flat_map(|&id| program.values[id].op.reads());
        let by_states = group.updates.iter().map(|&state| program.states[state].next);
        let by_outputs = program.outputs.iter().filter(|_| group.writes_outputs).map(|(_, id)| *id);
        let reads = by_values
            .chain(by_states)
            .chain(by_outputs)
            .filter(|&id| !program.values[id].op.is_leaf());
        // Values used only at the base rate stay local variables.
        held.extend(reads.filter(|&id| groups[home[id]].every > 1 && home[id] != idx));
    }
    held.sort_unstable();
    held.dedup();
    held
}
