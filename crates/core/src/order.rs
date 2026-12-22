//! The start order of a recipe: which steps start together, and which wait.
//!
//! The order is a list of columns. Every step in a column waits only for steps
//! in earlier columns, and starts as early as it can. The recipe page draws
//! these columns; the supervisor starts them.

use crate::recipe::{Recipe, StepId};
use std::collections::{BTreeMap, BTreeSet};

/// Columns of steps, first to last. Within a column, steps keep the recipe's
/// order.
pub type Columns = Vec<Vec<StepId>>;

/// A loop of steps that wait for each other, first step repeated at the end:
/// `[api, web, api]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cycle(pub Vec<StepId>);

/// The start order of the whole recipe. Needs that name no step are ignored
/// here; [`crate::check`] reports them.
pub fn columns(recipe: &Recipe) -> Result<Columns, Cycle> {
    let all: Vec<StepId> = recipe.steps.iter().map(|s| s.id.clone()).collect();
    layer(recipe, &all)
}

/// The start order of what `targets` need, targets included: what starts when
/// someone opens the web app's address, or runs an action that needs it.
pub fn plan(recipe: &Recipe, targets: &[StepId]) -> Result<Columns, Cycle> {
    let wanted = with_needs(recipe, targets);
    let ordered: Vec<StepId> = recipe
        .steps
        .iter()
        .filter(|s| wanted.contains(&s.id))
        .map(|s| s.id.clone())
        .collect();
    layer(recipe, &ordered)
}

/// The order to stop `running` steps in: the reverse of their start order, so
/// a web app stops before the API it calls.
pub fn stop_order(recipe: &Recipe, running: &[StepId]) -> Result<Columns, Cycle> {
    let set: BTreeSet<&StepId> = running.iter().collect();
    let ordered: Vec<StepId> = recipe
        .steps
        .iter()
        .filter(|s| set.contains(&s.id))
        .map(|s| s.id.clone())
        .collect();
    let mut cols = layer(recipe, &ordered)?;
    cols.reverse();
    Ok(cols)
}

/// The steps that wait for `step`, directly or through others, in recipe order.
/// When `step` fails they are blocked; when it stops they stop first.
pub fn dependents(recipe: &Recipe, step: &StepId) -> Vec<StepId> {
    let mut found: BTreeSet<StepId> = BTreeSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        for s in &recipe.steps {
            if found.contains(&s.id) {
                continue;
            }
            if s.needs.iter().any(|n| n == step || found.contains(n)) {
                found.insert(s.id.clone());
                changed = true;
            }
        }
    }
    recipe
        .steps
        .iter()
        .filter(|s| found.contains(&s.id))
        .map(|s| s.id.clone())
        .collect()
}

/// Whether making `step` wait for `need` would create a loop. The recipe page
/// disables that choice and says why.
pub fn would_cycle(recipe: &Recipe, step: &StepId, need: &StepId) -> bool {
    step == need || with_needs(recipe, std::slice::from_ref(need)).contains(step)
}

/// Finds a loop, if the recipe has one.
pub fn find_cycle(recipe: &Recipe) -> Option<Cycle> {
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Open,
        Done,
    }
    fn visit(
        recipe: &Recipe,
        id: &StepId,
        marks: &mut BTreeMap<StepId, Mark>,
        path: &mut Vec<StepId>,
    ) -> Option<Cycle> {
        match marks.get(id) {
            Some(Mark::Done) => return None,
            Some(Mark::Open) => {
                let start = path.iter().position(|p| p == id).unwrap_or(0);
                let mut cycle = path[start..].to_vec();
                cycle.push(id.clone());
                return Some(Cycle(cycle));
            }
            None => {}
        }
        let step = recipe.step(id)?;
        marks.insert(id.clone(), Mark::Open);
        path.push(id.clone());
        for need in &step.needs {
            if recipe.step(need).is_some()
                && let Some(c) = visit(recipe, need, marks, path)
            {
                return Some(c);
            }
        }
        path.pop();
        marks.insert(id.clone(), Mark::Done);
        None
    }
    let mut marks = BTreeMap::new();
    for s in &recipe.steps {
        if let Some(c) = visit(recipe, &s.id, &mut marks, &mut Vec::new()) {
            return Some(c);
        }
    }
    None
}

/// `targets` and every step they need, directly or not.
fn with_needs(recipe: &Recipe, targets: &[StepId]) -> BTreeSet<StepId> {
    let mut seen: BTreeSet<StepId> = BTreeSet::new();
    let mut todo: Vec<StepId> = targets.to_vec();
    while let Some(id) = todo.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if let Some(step) = recipe.step(&id) {
            todo.extend(step.needs.iter().cloned());
        }
    }
    seen
}

/// Puts `ids` (in recipe order) into columns, considering only needs among them.
fn layer(recipe: &Recipe, ids: &[StepId]) -> Result<Columns, Cycle> {
    if let Some(cycle) = find_cycle(recipe)
        && cycle.0.iter().any(|c| ids.contains(c))
    {
        return Err(cycle);
    }
    let set: BTreeSet<&StepId> = ids.iter().collect();
    let mut level: BTreeMap<&StepId, usize> = BTreeMap::new();
    // Without loops, every level settles in as many passes as there are steps
    // at most, and in one or two when the recipe lists them in order.
    for _ in 0..=ids.len() {
        let mut moved = false;
        for id in ids {
            let Some(step) = recipe.step(id) else {
                continue;
            };
            let l = step
                .needs
                .iter()
                .filter(|n| set.contains(n))
                .map(|n| level.get(n).copied().unwrap_or(0) + 1)
                .max()
                .unwrap_or(0);
            moved |= level.insert(id, l) != Some(l);
        }
        if !moved {
            break;
        }
    }
    let depth = level.values().copied().max().map_or(0, |m| m + 1);
    let mut cols: Columns = vec![Vec::new(); depth];
    for id in ids {
        if let Some(&l) = level.get(id) {
            cols[l].push(id.clone());
        }
    }
    Ok(cols)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::{Command, Kind, Port, Ready, Step, When};

    fn step(id: &str, needs: &[&str]) -> Step {
        Step {
            id: id.into(),
            folder: ".".into(),
            command: Command::Script { name: "dev".into() },
            kind: Kind::Service,
            ready: Ready::Port,
            needs: needs.iter().map(|n| StepId::new(*n)).collect(),
            main: false,
            port: Port::Auto,
            when: When::EveryStart,
            env: Default::default(),
        }
    }

    fn shop() -> Recipe {
        Recipe {
            steps: vec![
                step("install", &[]),
                step("db", &[]),
                step("api", &["install", "db"]),
                step("web", &["install", "api"]),
                step("docs", &[]),
            ],
            actions: vec![],
        }
    }

    fn ids(cols: &Columns) -> Vec<Vec<&str>> {
        cols.iter()
            .map(|c| c.iter().map(StepId::as_str).collect())
            .collect()
    }

    #[test]
    fn columns_follow_needs_and_keep_recipe_order() {
        let cols = columns(&shop()).unwrap();
        assert_eq!(
            ids(&cols),
            vec![vec!["install", "db", "docs"], vec!["api"], vec!["web"]]
        );
    }

    #[test]
    fn plan_starts_only_what_the_target_needs() {
        let cols = plan(&shop(), &["web".into()]).unwrap();
        assert_eq!(
            ids(&cols),
            vec![vec!["install", "db"], vec!["api"], vec!["web"]]
        );
        let cols = plan(&shop(), &["db".into()]).unwrap();
        assert_eq!(ids(&cols), vec![vec!["db"]]);
    }

    #[test]
    fn stop_order_is_the_reverse() {
        let cols = stop_order(&shop(), &["db".into(), "api".into(), "web".into()]).unwrap();
        assert_eq!(ids(&cols), vec![vec!["web"], vec!["api"], vec!["db"]]);
    }

    #[test]
    fn dependents_are_transitive() {
        let d = dependents(&shop(), &"db".into());
        assert_eq!(d, vec![StepId::new("api"), StepId::new("web")]);
        assert!(dependents(&shop(), &"web".into()).is_empty());
    }

    #[test]
    fn would_cycle_spots_loops_before_they_exist() {
        let r = shop();
        assert!(would_cycle(&r, &"db".into(), &"web".into()));
        assert!(would_cycle(&r, &"api".into(), &"api".into()));
        assert!(!would_cycle(&r, &"docs".into(), &"web".into()));
    }

    #[test]
    fn a_loop_is_reported_with_its_path() {
        let mut r = shop();
        r.steps[1].needs.push("web".into());
        let Cycle(path) = find_cycle(&r).unwrap();
        assert_eq!(path.first(), path.last());
        assert!(path.len() >= 3);
        assert!(columns(&r).is_err());
        // Steps outside the loop can still be planned.
        assert_eq!(
            ids(&plan(&r, &["docs".into()]).unwrap()),
            vec![vec!["docs"]]
        );
    }

    #[test]
    fn unknown_needs_are_ignored_by_the_order() {
        let mut r = shop();
        r.steps[4].needs.push("ghost".into());
        assert_eq!(columns(&r).unwrap()[0].len(), 3);
    }

    #[test]
    fn empty_recipe_has_no_columns() {
        assert!(columns(&Recipe::default()).unwrap().is_empty());
    }
}
