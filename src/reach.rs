// SPDX-FileCopyrightText: 2026 FastYoke, Inc.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The one graph walk every `fsm/*` rule shares: forward reachability from
//! the initial state, which states any edge references, and each state's
//! outgoing edges.
//!
//! Computing this once per board in [`Reachability::new`] keeps every
//! workflow rule agreeing on what "reachable" and "referenced" mean,
//! instead of each rule carrying its own walk.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The transition graph of one board, indexed for the rules.
#[derive(Debug, Clone, Default)]
pub struct Reachability {
    /// The declared state names, in declaration order.
    states: Vec<String>,
    /// The initial state, when the board names one.
    initial: Option<String>,
    /// Each source state's edge targets, in edge order, duplicates kept.
    outgoing: BTreeMap<String, Vec<String>>,
    /// Every state named as a `from` or `to` of some edge, declared or not.
    referenced: BTreeSet<String>,
    /// The states a breadth-first walk from `initial` reaches, `initial`
    /// included. Empty when there is no initial state.
    reachable: BTreeSet<String>,
}

impl Reachability {
    /// Index `states` with `initial` and the `(from, to)` edges.
    #[must_use]
    pub fn new(states: &[String], initial: Option<&str>, edges: &[(String, String)]) -> Self {
        let mut outgoing: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut referenced = BTreeSet::new();
        for (from, to) in edges {
            outgoing.entry(from.clone()).or_default().push(to.clone());
            referenced.insert(from.clone());
            referenced.insert(to.clone());
        }
        let mut reachable = BTreeSet::new();
        if let Some(initial) = initial {
            let mut queue = VecDeque::from([initial.to_owned()]);
            while let Some(state) = queue.pop_front() {
                if !reachable.insert(state.clone()) {
                    continue;
                }
                if let Some(next) = outgoing.get(&state) {
                    for n in next {
                        if !reachable.contains(n) {
                            queue.push_back(n.clone());
                        }
                    }
                }
            }
        }
        Self {
            states: states.to_vec(),
            initial: initial.map(str::to_owned),
            outgoing,
            referenced,
            reachable,
        }
    }

    /// The declared states.
    #[must_use]
    pub fn states(&self) -> &[String] {
        &self.states
    }

    /// The initial state.
    #[must_use]
    pub fn initial(&self) -> Option<&str> {
        self.initial.as_deref()
    }

    /// Whether `state` is the initial state or appears in any edge.
    #[must_use]
    pub fn is_referenced(&self, state: &str) -> bool {
        self.initial.as_deref() == Some(state) || self.referenced.contains(state)
    }

    /// Whether forward edges from the initial state reach `state`.
    #[must_use]
    pub fn is_reachable(&self, state: &str) -> bool {
        self.reachable.contains(state)
    }

    /// The states `state` transitions to.
    #[must_use]
    pub fn outgoing(&self, state: &str) -> &[String] {
        self.outgoing.get(state).map_or(&[], Vec::as_slice)
    }

    /// Whether `state` has an outgoing edge to a different state.
    #[must_use]
    pub fn exits(&self, state: &str) -> bool {
        self.outgoing(state).iter().any(|to| to != state)
    }

    /// Whether forward edges from `from` reach any name in `goals`
    /// (`from` itself counts).
    #[must_use]
    pub fn reaches_one_of(&self, from: &str, goals: &BTreeSet<String>) -> bool {
        if goals.contains(from) {
            return true;
        }
        let mut seen = BTreeSet::new();
        let mut queue = VecDeque::from([from.to_owned()]);
        while let Some(state) = queue.pop_front() {
            if !seen.insert(state.clone()) {
                continue;
            }
            if goals.contains(&state) {
                return true;
            }
            let next: Vec<String> = self.outgoing(&state).to_vec();
            for n in next {
                if !seen.contains(&n) {
                    queue.push_back(n);
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| (*i).to_owned()).collect()
    }

    #[test]
    fn single_state_is_reachable_and_unreferenced() {
        let r = Reachability::new(&s(&["A"]), Some("A"), &[]);
        assert!(r.is_reachable("A"));
        assert!(
            r.is_referenced("A"),
            "the initial state counts as referenced"
        );
        assert!(!r.exits("A"));
    }

    #[test]
    fn cycle_without_terminal_is_reachable_everywhere() {
        let edges = vec![("A".into(), "B".into()), ("B".into(), "A".into())];
        let r = Reachability::new(&s(&["A", "B"]), Some("A"), &edges);
        assert!(r.is_reachable("B"));
        assert!(r.exits("B"));
    }

    #[test]
    fn disconnected_component_is_unreachable() {
        let edges = vec![("A".into(), "B".into()), ("C".into(), "D".into())];
        let r = Reachability::new(&s(&["A", "B", "C", "D"]), Some("A"), &edges);
        assert!(!r.is_reachable("C"));
        assert!(!r.is_reachable("D"));
        assert!(
            r.is_referenced("C"),
            "an edge references it, even unreachable"
        );
    }

    #[test]
    fn a_fifty_state_chain_reaches_its_end() {
        let states: Vec<String> = (0..50).map(|i| format!("S{i}")).collect();
        let edges: Vec<(String, String)> = (0..49)
            .map(|i| (format!("S{i}"), format!("S{}", i + 1)))
            .collect();
        let r = Reachability::new(&states, Some("S0"), &edges);
        assert!(r.is_reachable("S49"));
        assert!(!r.exits("S49"));
    }

    #[test]
    fn a_self_loop_is_not_an_exit() {
        let edges = vec![("A".into(), "A".into())];
        let r = Reachability::new(&s(&["A"]), Some("A"), &edges);
        assert!(!r.exits("A"));
        assert_eq!(r.outgoing("A"), &["A".to_owned()]);
    }
}
