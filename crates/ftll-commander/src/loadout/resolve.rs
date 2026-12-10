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

#[cfg(test)]
mod tests {
    use super::*;
    use ftll_protocol::config::{Rule, Scope, Setting};

    fn rule(name: &str, text: &str) -> Item {
        Item::Rule(Rule {
            name: name.into(),
            text: text.into(),
        })
    }

    fn loadout(name: &str, extends: &[&str], items: Vec<Item>) -> Loadout {
        Loadout {
            extends: extends.iter().map(|s| (*s).to_owned()).collect(),
            items,
            ..Loadout::new(name)
        }
    }

    fn catalog(loadouts: Vec<Loadout>) -> BTreeMap<String, Loadout> {
        loadouts.into_iter().map(|l| (l.name.clone(), l)).collect()
    }

    fn names(items: &[(Item, String)]) -> Vec<String> {
        items
            .iter()
            .map(|(item, from)| format!("{}@{from}", item.reference()))
            .collect()
    }

    #[test]
    fn extends_chains_take_parents_first_and_own_items_win() {
        let all = catalog(vec![
            loadout("base", &[], vec![rule("style", "base"), rule("tests", "base")]),
            loadout("coding", &["base"], vec![rule("review", "coding")]),
            loadout("python", &["coding"], vec![rule("style", "python")]),
        ]);
        let items = expand("python", &all).unwrap();
        assert_eq!(
            names(&items),
            ["rule:style@python", "rule:tests@base", "rule:review@coding"]
        );
        assert_eq!(items[0].0, rule("style", "python"));
    }

    #[test]
    fn cycles_and_missing_parents_are_refused() {
        let all = catalog(vec![
            loadout("a", &["b"], vec![]),
            loadout("b", &["c"], vec![]),
            loadout("c", &["a"], vec![]),
        ]);
        let error = expand("a", &all).unwrap_err();
        assert!(error.contains("a → b → c → a"), "{error}");
        assert!(check(&all).is_err());
        let missing = catalog(vec![loadout("a", &["ghost"], vec![])]);
        assert!(expand("a", &missing).unwrap_err().contains("ghost"));
        assert!(expand("nope", &missing).is_err());
        // A diamond is not a cycle.
        let diamond = catalog(vec![
            loadout("root", &[], vec![rule("r", "root")]),
            loadout("left", &["root"], vec![]),
            loadout("right", &["root"], vec![]),
            loadout("top", &["left", "right"], vec![]),
        ]);
        assert_eq!(names(&expand("top", &diamond).unwrap()), ["rule:r@root"]);
    }

    #[test]
    fn deep_chains_are_refused() {
        let mut all = vec![loadout("l0", &[], vec![rule("x", "0")])];
        for depth in 1..=MAX_EXTENDS + 1 {
            all.push(loadout(
                &format!("l{depth}"),
                &[&format!("l{}", depth - 1)],
                vec![],
            ));
        }
        let all = catalog(all);
        assert!(expand(&format!("l{}", MAX_EXTENDS - 1), &all).is_ok());
        assert!(
            expand(&format!("l{}", MAX_EXTENDS + 1), &all)
                .unwrap_err()
                .contains("deep")
        );
    }

    #[test]
    fn include_narrows_and_exclude_drops_inherited_items_only() {
        let mut child = loadout("child", &["parent"], vec![rule("own", "child")]);
        child.include = vec!["rule:keep-*".into(), "setting:*".into()];
        child.exclude = vec!["keep-not".into(), "own".into()];
        let all = catalog(vec![
            loadout(
                "parent",
                &[],
                vec![
                    rule("keep-a", "p"),
                    rule("keep-not", "p"),
                    rule("drop", "p"),
                    Item::Setting(Setting {
                        name: "model".into(),
                        value: "a/b".into(),
                    }),
                ],
            ),
            child,
        ]);
        assert_eq!(
            names(&expand("child", &all).unwrap()),
            ["rule:keep-a@parent", "setting:model@parent", "rule:own@child"]
        );
    }

    #[test]
    fn closer_scopes_win_and_duplicates_are_kept_once() {
        let all = catalog(vec![
            loadout(
                "everyone",
                &[],
                vec![rule("style", "global"), rule("shared", "same")],
            ),
            loadout(
                "team",
                &[],
                vec![rule("style", "project"), rule("shared", "same")],
            ),
            loadout("laptop", &[], vec![rule("style", "machine")]),
        ]);
        let assign = |loadout: &str, scope: Scope| Assignment {
            loadout: loadout.into(),
            scope,
        };
        // Given in the wrong order on purpose.
        let effective = effective(
            &[
                assign("laptop", Scope::Machine { machine: "m".into() }),
                assign("team", Scope::Project { project: "p".into() }),
                assign("everyone", Scope::Global),
            ],
            &all,
        )
        .unwrap();
        let got: Vec<_> = effective
            .items
            .iter()
            .map(|r| (r.item.reference(), r.loadout.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("rule:style".to_owned(), "laptop".to_owned()),
                ("rule:shared".to_owned(), "team".to_owned())
            ]
        );
        assert_eq!(effective.items[0].item, rule("style", "machine"));
        // `shared` is the same item in both, so only `style` counts as replaced, twice.
        assert_eq!(effective.overridden.len(), 2, "{:?}", effective.overridden);
        assert_eq!(effective.applied[0].scope, Scope::Global);
    }
}
