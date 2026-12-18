//! Resolution: from loadouts and assignments to the items a machine runs. Pure.
//!
//! 1. **A loadout expands** to the items of what it `extends`, in order, a later parent winning
//!    over an earlier one for the same reference; then, if it has `include` patterns, only
//!    inherited items matching one stay; then inherited items matching an `exclude` go; then its
//!    own items go on top, replacing inherited ones with the same reference. A cycle, or a chain
//!    deeper than [`MAX_EXTENDS`], is refused.
//! 2. **Assignments apply** from the farthest scope to the closest (global, project, machine),
//!    and within a scope in loadout-name order. Each reference is kept once: a later assignment's
//!    item replaces an earlier one's, which is noted when they differ.

use std::collections::BTreeMap;

use ftll_protocol::config::{Assignment, Effective, Item, Loadout, MAX_EXTENDS, Resolved, matches};

/// A loadout's items once its extends, includes and excludes are applied, each with the loadout
/// that defined it.
pub fn expand(name: &str, loadouts: &BTreeMap<String, Loadout>) -> Result<Vec<(Item, String)>, String> {
    let mut stack = Vec::new();
    expand_in(name, loadouts, &mut stack)
}

fn expand_in(
    name: &str,
    loadouts: &BTreeMap<String, Loadout>,
    stack: &mut Vec<String>,
) -> Result<Vec<(Item, String)>, String> {
    let Some(loadout) = loadouts.get(name) else {
        return Err(match stack.last() {
            Some(child) => format!("{child} extends {name}, which doesn't exist"),
            None => format!("there is no loadout {name}"),
        });
    };
    if stack.iter().any(|seen| seen == name) {
        let mut chain = stack.clone();
        chain.push(name.to_owned());
        return Err(format!(
            "loadouts can't extend in a circle: {}",
            chain.join(" → ")
        ));
    }
    if stack.len() >= MAX_EXTENDS {
        return Err(format!(
            "{name} is more than {MAX_EXTENDS} loadouts deep in an extends chain"
        ));
    }
    stack.push(name.to_owned());
    let mut items: Vec<(Item, String)> = Vec::new();
    for parent in &loadout.extends {
        for (item, from) in expand_in(parent, loadouts, stack)? {
            upsert(&mut items, item, from);
        }
    }
    stack.pop();
    if !loadout.include.is_empty() {
        items.retain(|(item, _)| {
            let reference = item.reference();
            loadout.include.iter().any(|pattern| matches(pattern, &reference))
        });
    }
    items.retain(|(item, _)| {
        let reference = item.reference();
        !loadout.exclude.iter().any(|pattern| matches(pattern, &reference))
    });
    for item in &loadout.items {
        upsert(&mut items, item.clone(), name.to_owned());
    }
    Ok(items)
}

/// Puts `item` in place of the one with its reference, or at the end.
fn upsert(items: &mut Vec<(Item, String)>, item: Item, from: String) {
    let reference = item.reference();
    match items.iter_mut().find(|(known, _)| known.reference() == reference) {
        Some(slot) => *slot = (item, from),
        None => items.push((item, from)),
    }
}

/// Checks every loadout expands: what each extends exists, with no cycle.
pub fn check(loadouts: &BTreeMap<String, Loadout>) -> Result<(), String> {
    for name in loadouts.keys() {
        expand(name, loadouts)?;
    }
    Ok(())
}

/// The effective set of `assignments`, which are those that apply (to one machine, or to a
/// preview), in any order.
pub fn effective(
    assignments: &[Assignment],
    loadouts: &BTreeMap<String, Loadout>,
) -> Result<Effective, String> {
    let mut applied = assignments.to_vec();
    applied
        .sort_by(|a, b| (a.scope.rank(), &a.scope, &a.loadout).cmp(&(b.scope.rank(), &b.scope, &b.loadout)));
    applied.dedup();
    let mut effective = Effective::default();
    for assignment in &applied {
        for (item, defined_in) in expand(&assignment.loadout, loadouts)? {
            let reference = item.reference();
            let resolved = Resolved {
                item,
                loadout: assignment.loadout.clone(),
                defined_in,
                scope: assignment.scope.clone(),
            };
            match effective
                .items
                .iter_mut()
                .find(|known| known.item.reference() == reference)
            {
                Some(known) => {
                    if known.item != resolved.item {
                        effective.overridden.push(format!(
                            "{reference} from {} ({}) is replaced by the one from {} ({})",
                            known.loadout, known.scope, resolved.loadout, resolved.scope
                        ));
                    }
                    *known = resolved;
                }
                None => effective.items.push(resolved),
            }
        }
    }
    effective.applied = applied;
    Ok(effective)
}
