//! The interactive rebase of the branch in front, done on its history in
//! Branches: commits moved by dragging, folded together, dropped. The plan is
//! the commits oldest first, as git replays them; the list shows them newest
//! first.

use crate::git::history::{PlanAction, PlanItem};

/// `from` dropped on the row of `to`: in the list (newest first) it goes
/// just above it, so in the plan just after it.
pub fn move_item(plan: &mut Vec<PlanItem>, from: &str, to: &str) {
    if from == to {
        return;
    }
    let Some(i) = plan.iter().position(|p| p.sha == from) else {
        return;
    };
    let item = plan.remove(i);
    // Dropped on a row that cannot move (under the last merge): the
    // oldest place of those that can.
    let at = plan.iter().position(|p| p.sha == to).map_or(0, |j| j + 1);
    plan.insert(at, item);
}

/// The commits picked folded into the oldest of them: the others go right
/// after it, in their order, squashed (their messages kept) or fixed up.
/// False when fewer than two are picked.
pub fn fold(plan: &mut Vec<PlanItem>, picked: &[String], action: PlanAction) -> bool {
    let mut at: Vec<usize> = plan
        .iter()
        .enumerate()
        .filter(|(_, p)| picked.contains(&p.sha))
        .map(|(i, _)| i)
        .collect();
    if at.len() < 2 {
        return false;
    }
    at.sort_unstable();
    let target = plan[at[0]].sha.clone();
    let mut moved: Vec<PlanItem> = Vec::new();
    for i in at[1..].iter().rev() {
        moved.insert(0, plan.remove(*i));
    }
    let base = plan.iter().position(|p| p.sha == target).unwrap_or(0);
    if plan[base].action.folds() {
        plan[base].action = PlanAction::Pick;
    }
    for (n, mut item) in moved.into_iter().enumerate() {
        item.action = action;
        plan.insert(base + 1 + n, item);
    }
    true
}

/// The commits picked dropped, or kept again if they all were dropped.
pub fn toggle_drop(plan: &mut [PlanItem], picked: &[String]) {
    let all_dropped = plan
        .iter()
        .filter(|p| picked.contains(&p.sha))
        .all(|p| p.action == PlanAction::Drop);
    for item in plan.iter_mut().filter(|p| picked.contains(&p.sha)) {
        item.action = if all_dropped {
            PlanAction::Pick
        } else {
            PlanAction::Drop
        };
    }
}

/// The rows from `anchor` to `item` in the list as shown (Shift+click).
pub fn range(shown: &[String], anchor: &str, item: &str) -> Vec<String> {
    let (Some(a), Some(b)) = (
        shown.iter().position(|s| s == anchor),
        shown.iter().position(|s| s == item),
    ) else {
        return vec![item.to_string()];
    };
    let (from, to) = if a <= b { (a, b) } else { (b, a) };
    shown[from..=to].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(shas: &[&str]) -> Vec<PlanItem> {
        shas.iter()
            .map(|s| PlanItem {
                sha: s.to_string(),
                action: PlanAction::Pick,
                subject: s.to_string(),
                message: s.to_string(),
            })
            .collect()
    }

    fn shas(plan: &[PlanItem]) -> Vec<&str> {
        plan.iter().map(|p| p.sha.as_str()).collect()
    }

    #[test]
    fn a_commit_dropped_on_another_goes_just_above_it_in_the_list() {
        // Oldest first: a, b, c, d. The list shows d, c, b, a.
        let mut p = plan(&["a", "b", "c", "d"]);
        move_item(&mut p, "d", "a");
        assert_eq!(shas(&p), ["a", "d", "b", "c"]);
        move_item(&mut p, "a", "c");
        assert_eq!(shas(&p), ["d", "b", "c", "a"]);
        move_item(&mut p, "x", "a");
        assert_eq!(shas(&p), ["d", "b", "c", "a"]);
        // On a row under the part that moves: at its oldest place.
        move_item(&mut p, "a", "under");
        assert_eq!(shas(&p), ["a", "d", "b", "c"]);
    }

    #[test]
    fn commits_picked_fold_into_the_oldest_of_them() {
        let mut p = plan(&["a", "b", "c", "d"]);
        assert!(fold(&mut p, &["d".into(), "b".into()], PlanAction::Squash));
        assert_eq!(shas(&p), ["a", "b", "d", "c"]);
        assert_eq!(p[1].action, PlanAction::Pick);
        assert_eq!(p[2].action, PlanAction::Squash);
        assert!(!fold(&mut p, &["a".into()], PlanAction::Fixup));
    }

    #[test]
    fn dropping_twice_keeps_them_again_and_a_range_follows_the_list() {
        let mut p = plan(&["a", "b"]);
        toggle_drop(&mut p, &["b".into()]);
        assert_eq!(p[1].action, PlanAction::Drop);
        toggle_drop(&mut p, &["b".into()]);
        assert_eq!(p[1].action, PlanAction::Pick);
        let shown: Vec<String> = ["d", "c", "b", "a"].map(String::from).to_vec();
        assert_eq!(range(&shown, "b", "d"), ["d", "c", "b"]);
    }

    #[test]
    fn each_view_keeps_its_own_diff() {
        use crate::state::{PanelDiff, Tab};
        let mut g = crate::state::Git::new();
        g.panel_diffs.insert(
            Tab::Branches,
            PanelDiff {
                files: Vec::new(),
                index: 0,
                options: Default::default(),
                patch: "branch".into(),
                label: String::new(),
            },
        );
        g.tab = Tab::Branches;
        assert_eq!(g.panel_diff().map(|d| d.patch.as_str()), Some("branch"));
        // Changes and Log do not show the diff picked in Branches.
        g.tab = Tab::Commit;
        assert!(g.panel_diff().is_none());
        g.tab = Tab::Log;
        assert!(g.panel_diff().is_none());
    }

    #[test]
    fn the_history_of_the_branch_in_front_shows_the_plan_and_its_buttons() {
        use crate::git::graph::Commit;
        let mut g = crate::state::Git::new();
        g.repo = Some("/r".into());
        g.tab = crate::state::Tab::Branches;
        g.status = Some(crate::git::Status {
            branch: "topic".into(),
            ..Default::default()
        });
        g.reference = Some("b:topic".into());
        g.branch_log = ["b", "a"]
            .iter()
            .map(|s| Commit {
                sha: s.to_string(),
                subject: s.to_string(),
                ..Commit::default()
            })
            .collect();
        let mut p = plan(&["a", "b"]);
        g.branch_plan_orig = p.clone();
        toggle_drop(&mut p, &["b".into()]);
        g.branch_plan = Some(p);
        g.branch_marked = vec!["b".into()];
        let drawn = serde_json::to_string(&crate::view::panel(&g)).unwrap();
        assert!(drawn.contains("\"reorder\":true") && drawn.contains("confirm:rebase:run"));
        assert!(drawn.contains("\"dim\":true"), "the dropped one is dimmed");
        assert_eq!(crate::view::branch_shown(&g), ["b", "a"]);
    }
}
