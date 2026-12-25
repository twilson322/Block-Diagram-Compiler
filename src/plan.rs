//! Splits a program into groups that run together, and finds the results that have to be kept in
//! memory because a slower group makes them and another group reads them.

use crate::program::{Id, Program};

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub every: u32,
    pub values: Vec<Id>,
    /// States to renew at the end of the group.
    pub renews: Vec<usize>,
    pub writes_outputs: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub groups: Vec<Group>,
    pub held: Vec<Id>,
    /// The slower rates, each of which needs a counter.
    pub counters: Vec<u32>,
}

impl Plan {
    pub fn of(program: &Program) -> Plan {
        let mut groups = Vec::new();
        let mut home = vec![usize::MAX; program.values.len()];
        for (id, value) in program.values.iter().enumerate() {
            if !value.op.is_free() {
                let group = group_at(&mut groups, value.every);
                groups[group].values.push(id);
                home[id] = group;
            }
        }
        // Renewing a state is the last thing in a tick, after every group has read the old one.
        let last = groups.last().map_or(1, |group: &Group| group.every);
        let mut rates: Vec<u32> = program.states.iter().map(|state| state.every).collect();
        rates.push(1);
        rates.sort_by_key(|&every| (every != last, every));
        rates.dedup();
        for every in rates {
            let group = group_at(&mut groups, every);
            groups[group].writes_outputs = every == 1;
            let same = program.states.iter().enumerate().filter(|(_, state)| state.every == every);
            groups[group].renews = same.map(|(k, _)| k).collect();
        }
        let mut counters: Vec<u32> = groups.iter().map(|group| group.every).collect();
        counters.retain(|&every| every > 1);
        counters.sort_unstable();
        counters.dedup();
        Plan { held: held(program, &groups, &home), groups, counters }
    }

    pub fn holds(&self, id: Id) -> bool {
        self.held.binary_search(&id).is_ok()
    }
}

fn group_at(groups: &mut Vec<Group>, every: u32) -> usize {
    if groups.last().is_none_or(|group| group.every != every) {
        let (values, renews) = (Vec::new(), Vec::new());
        groups.push(Group { every, values, renews, writes_outputs: false });
    }
    groups.len() - 1
}

fn held(program: &Program, groups: &[Group], home: &[usize]) -> Vec<Id> {
    let mut held = Vec::new();
    for (place, group) in groups.iter().enumerate() {
        let by_values = group.values.iter().flat_map(|&id| program.values[id].op.reads());
        let by_states = group.renews.iter().map(|&state| program.states[state].next);
        let by_outputs = program.outputs.iter().filter(|_| group.writes_outputs).map(|(_, id)| *id);
        let reads = by_values
            .chain(by_states)
            .chain(by_outputs)
            .filter(|&id| !program.values[id].op.is_free());
        // Groups that run on every tick leave their results in plain variables.
        held.extend(reads.filter(|&id| groups[home[id]].every > 1 && home[id] != place));
    }
    held.sort_unstable();
    held.dedup();
    held
}
