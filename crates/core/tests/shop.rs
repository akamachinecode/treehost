//! The example recipe of ADR-0033, end to end through the public API.

use portplane_core::address::{host, unique_labels};
use portplane_core::launch::{PackageManager, argv};
use portplane_core::order::{columns, plan};
use portplane_core::{Port, Recipe, StepId, check};

fn shop() -> Recipe {
    serde_json::from_str(include_str!("fixtures/shop.json")).expect("the fixture parses")
}

fn names(cols: &[Vec<StepId>]) -> Vec<Vec<&str>> {
    cols.iter()
        .map(|c| c.iter().map(StepId::as_str).collect())
        .collect()
}

#[test]
fn the_example_recipe_is_valid() {
    assert_eq!(check(&shop()), vec![]);
}

#[test]
fn it_round_trips_through_json() {
    let r = shop();
    let again: Recipe = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(r, again);
    assert_eq!(r.step(&"db".into()).unwrap().port, Port::Fixed(5432));
}

#[test]
fn it_starts_in_the_drawn_order() {
    assert_eq!(
        names(&columns(&shop()).unwrap()),
        vec![vec!["install", "db"], vec!["api"], vec!["web"]]
    );
}

#[test]
fn e2e_tests_start_the_web_app_first() {
    let r = shop();
    let e2e = r.action(&"e2e".into()).unwrap();
    assert_eq!(
        names(&plan(&r, &e2e.needs).unwrap()),
        vec![vec!["install", "db"], vec!["api"], vec!["web"]]
    );
    let migrate = r.action(&"db-migrate".into()).unwrap();
    assert_eq!(names(&plan(&r, &migrate.needs).unwrap()), vec![vec!["db"]]);
}

#[test]
fn a_worktree_gets_its_addresses_and_commands() {
    let r = shop();
    let labels = unique_labels(&["main", "redesign/checkout", "fix-cart-totals"]);
    let web = r.main_step().unwrap();
    assert_eq!(
        host("shop", Some(&labels[1]), web.id.as_str(), true),
        "redesign-checkout.shop.localhost"
    );
    assert_eq!(
        host("shop", Some(&labels[1]), "api", false),
        "api.redesign-checkout.shop.localhost"
    );
    assert_eq!(
        argv(&web.command, PackageManager::Pnpm, Some("vite"), Some(4312)),
        [
            "pnpm",
            "run",
            "dev",
            "--port",
            "4312",
            "--strictPort",
            "--host",
            "127.0.0.1"
        ]
    );
}
