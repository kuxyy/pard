//! The merge of two copies of the pard projects (ADR-0013 decision 7). It is pure: two copies in,
//! one out, no clock and no I/O.
//!
//! Per project the newest `updated_at` wins. On a tie the deleted one wins, then a fixed
//! comparison of the content decides, so every computer picks the same one. The order is the
//! newest of the two orders (a tie goes to the larger list). Each rule picks the maximum of a
//! total order, so merging is commutative, associative and idempotent: computers that saw the
//! same changes end equal, in whatever order they met.
//!
//! The merged order is the winning list as it was written. What it leaves out, or names after
//! its project is gone, is settled when the order is read ([`effective_order`]): expanding it at
//! each merge would make the result depend on which pairs merged first.

use std::collections::{BTreeMap, BTreeSet};

use crate::pard_projects::ProjectSource;

/// One project as it is kept, locally and in the file. `icon` and `color` are the plain names, so
/// ones this build does not know go through a merge unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyncedProject {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) icon: String,
    pub(crate) color: Option<String>,
    pub(crate) sources: Vec<ProjectSource>,
    pub(crate) updated_at: i64,
    /// Set when the project was deleted: the mark that keeps it from coming back.
    pub(crate) deleted_at: Option<i64>,
}

/// The user's order, with its own date.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Order {
    pub(crate) updated_at: i64,
    pub(crate) ids: Vec<String>,
}

/// Everything that is synced: the projects (deleted ones included) and their order.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Doc {
    pub(crate) order: Order,
    pub(crate) projects: BTreeMap<String, SyncedProject>,
}

type SourceKey<'a> = (&'a str, &'a str, Option<&'a str>);
type Rank<'a> = (
    i64,
    bool,
    Option<i64>,
    &'a str,
    &'a str,
    Option<&'a str>,
    Vec<SourceKey<'a>>,
);

/// What decides between two versions of one project: newest first, a deleted one over a live one
/// on the same date, then the content, which only has to be the same on every computer.
fn rank(project: &SyncedProject) -> Rank<'_> {
    (
        project.updated_at,
        project.deleted_at.is_some(),
        project.deleted_at,
        &project.name,
        &project.icon,
        project.color.as_deref(),
        project
            .sources
            .iter()
            .map(|s| {
                (
                    s.repo.owner.as_str(),
                    s.repo.name.as_str(),
                    s.label.as_deref(),
                )
            })
            .collect(),
    )
}

/// The copy of `a` and `b` that holds what both knew.
pub(crate) fn merge(a: &Doc, b: &Doc) -> Doc {
    let mut projects = a.projects.clone();
    for (id, theirs) in &b.projects {
        match projects.get(id) {
            Some(mine) if rank(mine) >= rank(theirs) => {}
            _ => {
                projects.insert(id.clone(), theirs.clone());
            }
        }
    }
    let order = if (a.order.updated_at, &a.order.ids) >= (b.order.updated_at, &b.order.ids) {
        a.order.clone()
    } else {
        b.order.clone()
    };
    Doc { order, projects }
}

/// The ids of the live projects in the order to show them: the order's list without what is not
/// a live project (and without repeats), then the live projects it does not name, by id.
pub(crate) fn effective_order(doc: &Doc) -> Vec<String> {
    let live = |id: &String| {
        doc.projects
            .get(id)
            .is_some_and(|project| project.deleted_at.is_none())
    };
    let mut seen = BTreeSet::new();
    let mut ids: Vec<String> = doc
        .order
        .ids
        .iter()
        .filter(|id| live(id) && seen.insert((*id).clone()))
        .cloned()
        .collect();
    ids.extend(
        doc.projects
            .values()
            .filter(|p| p.deleted_at.is_none() && !seen.contains(&p.id))
            .map(|p| p.id.clone()),
    );
    ids
}

/// `doc` with its order written out as it shows ([`effective_order`]): what two copies are
/// compared by, and what goes to the file.
pub(crate) fn canonical(doc: &Doc) -> Doc {
    Doc {
        order: Order {
            updated_at: doc.order.updated_at,
            ids: effective_order(doc),
        },
        projects: doc.projects.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RepoRef;

    /// A small deterministic generator (SplitMix64), so the generated states are the same on
    /// every run.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        /// A number below `n`.
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn chance(&mut self, percent: u64) -> bool {
            self.below(100) < percent
        }
    }

    const IDS: [&str; 5] = ["pp_a", "pp_b", "pp_c", "pp_d", "pp_e"];
    const NAMES: [&str; 3] = ["Backend", "Web", "Docs"];
    const ICONS: [&str; 3] = ["Cube", "Rocket", "Sparkle"];

    fn source(n: u64) -> ProjectSource {
        ProjectSource {
            repo: RepoRef::new(
                "acme",
                ["api", "web", "docs"][usize::try_from(n % 3).unwrap()],
            ),
            label: (n % 2 == 1).then(|| "bug".to_string()),
        }
    }

    /// Few ids, few dates, few contents: so the states often meet on the same id with the same
    /// date, which is where the tie rules act.
    fn generate(rng: &mut Rng) -> Doc {
        let mut doc = Doc::default();
        for id in IDS {
            if !rng.chance(65) {
                continue;
            }
            let updated_at = i64::try_from(rng.below(4)).unwrap();
            let deleted_at = rng
                .chance(30)
                .then(|| updated_at + i64::try_from(rng.below(2)).unwrap());
            let sources = (0..=rng.below(2)).map(|_| source(rng.below(6))).collect();
            doc.projects.insert(
                id.to_string(),
                SyncedProject {
                    id: id.to_string(),
                    name: NAMES[usize::try_from(rng.below(3)).unwrap()].to_string(),
                    icon: ICONS[usize::try_from(rng.below(3)).unwrap()].to_string(),
                    color: None,
                    sources,
                    updated_at,
                    deleted_at,
                },
            );
        }
        doc.order.updated_at = i64::try_from(rng.below(4)).unwrap();
        for id in IDS {
            if rng.chance(60) {
                let at = usize::try_from(rng.below(doc.order.ids.len() as u64 + 1)).unwrap();
                doc.order.ids.insert(at, id.to_string());
            }
        }
        doc
    }

    #[test]
    fn merging_is_commutative_associative_and_idempotent_over_many_states() {
        let mut rng = Rng(20_261_217);
        for round in 0..4000 {
            let (a, b, c) = (generate(&mut rng), generate(&mut rng), generate(&mut rng));
            assert_eq!(merge(&a, &b), merge(&b, &a), "commutative, round {round}");
            assert_eq!(
                merge(&merge(&a, &b), &c),
                merge(&a, &merge(&b, &c)),
                "associative, round {round}"
            );
            assert_eq!(merge(&a, &a), a, "idempotent, round {round}");
            assert_eq!(
                merge(&merge(&a, &b), &a),
                merge(&a, &b),
                "a merge already holds what it merged, round {round}"
            );
        }
    }

    #[test]
    fn computers_that_met_in_different_orders_end_with_the_same_projects_and_order() {
        let mut rng = Rng(7);
        for round in 0..2000 {
            let states: Vec<Doc> = (0..4).map(|_| generate(&mut rng)).collect();
            let left = states.iter().fold(Doc::default(), |acc, s| merge(&acc, s));
            let right = states
                .iter()
                .rev()
                .fold(Doc::default(), |acc, s| merge(s, &acc));
            assert_eq!(canonical(&left), canonical(&right), "round {round}");
        }
    }

    fn project(id: &str, name: &str, updated_at: i64, deleted_at: Option<i64>) -> SyncedProject {
        SyncedProject {
            id: id.to_string(),
            name: name.to_string(),
            icon: "Cube".to_string(),
            color: None,
            sources: vec![source(0)],
            updated_at,
            deleted_at,
        }
    }

    fn doc(projects: Vec<SyncedProject>, order_at: i64, order: &[&str]) -> Doc {
        Doc {
            order: Order {
                updated_at: order_at,
                ids: order.iter().map(|s| s.to_string()).collect(),
            },
            projects: projects.into_iter().map(|p| (p.id.clone(), p)).collect(),
        }
    }

    #[test]
    fn the_newest_version_of_a_project_wins() {
        let old = doc(vec![project("pp_a", "Old", 1, None)], 0, &[]);
        let new = doc(vec![project("pp_a", "New", 2, None)], 0, &[]);
        assert_eq!(merge(&old, &new).projects["pp_a"].name, "New");
        assert_eq!(merge(&new, &old).projects["pp_a"].name, "New");
    }

    #[test]
    fn on_a_tie_the_deleted_one_wins_whichever_copy_has_it() {
        let live = doc(vec![project("pp_a", "Zeta", 5, None)], 0, &[]);
        let gone = doc(vec![project("pp_a", "Alpha", 5, Some(5))], 0, &[]);
        assert_eq!(merge(&live, &gone).projects["pp_a"].deleted_at, Some(5));
        assert_eq!(merge(&gone, &live).projects["pp_a"].deleted_at, Some(5));
    }

    #[test]
    fn an_edit_after_a_delete_brings_the_project_back_and_a_delete_after_an_edit_keeps_it_gone() {
        let gone = doc(vec![project("pp_a", "A", 5, Some(5))], 0, &[]);
        let edited_later = doc(vec![project("pp_a", "A2", 6, None)], 0, &[]);
        assert_eq!(merge(&gone, &edited_later).projects["pp_a"].name, "A2");
        let edited_before = doc(vec![project("pp_a", "A2", 4, None)], 0, &[]);
        assert!(
            merge(&gone, &edited_before).projects["pp_a"]
                .deleted_at
                .is_some()
        );
    }

    #[test]
    fn on_a_full_tie_the_content_decides_the_same_way_in_both_directions() {
        let a = doc(vec![project("pp_a", "Alpha", 5, None)], 0, &[]);
        let b = doc(vec![project("pp_a", "Beta", 5, None)], 0, &[]);
        assert_eq!(merge(&a, &b), merge(&b, &a));
        assert_eq!(merge(&a, &b).projects["pp_a"].name, "Beta");
    }

    #[test]
    fn a_project_only_one_side_has_is_kept() {
        let a = doc(vec![project("pp_a", "A", 1, None)], 0, &[]);
        let b = doc(vec![project("pp_b", "B", 1, None)], 0, &[]);
        let merged = merge(&a, &b);
        assert_eq!(merged.projects.len(), 2);
    }

    #[test]
    fn the_newest_order_wins_and_live_projects_it_does_not_name_go_last_by_id() {
        let projects = vec![
            project("pp_a", "A", 1, None),
            project("pp_b", "B", 1, None),
            project("pp_c", "C", 1, None),
            project("pp_d", "D", 1, Some(2)),
        ];
        let old = doc(projects.clone(), 1, &["pp_a", "pp_b"]);
        let new = doc(projects, 2, &["pp_b", "pp_d"]);
        let merged = merge(&old, &new);
        assert_eq!(effective_order(&merged), ["pp_b", "pp_a", "pp_c"]);
        assert_eq!(
            effective_order(&merge(&new, &old)),
            ["pp_b", "pp_a", "pp_c"]
        );
    }

    #[test]
    fn an_order_names_a_project_once() {
        let d = doc(
            vec![project("pp_a", "A", 1, None), project("pp_b", "B", 1, None)],
            1,
            &["pp_b", "pp_a", "pp_b", "pp_gone"],
        );
        assert_eq!(effective_order(&d), ["pp_b", "pp_a"]);
        assert_eq!(canonical(&d).order.ids, ["pp_b", "pp_a"]);
    }
}
