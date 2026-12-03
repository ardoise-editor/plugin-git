//! The Git panel as the design draws it: a toolbar (the branch, what is
//! ahead and behind, the four views, the actions of the remote, "More"),
//! then the view: Changes (the files with their boxes, the message, the
//! diff), Log (the history, the files of a commit, the diff), Branches (the
//! list, the card of the one picked) and Stash (the list, the files, the
//! diff). The rare tools open in a dialog from "More".

use std::collections::BTreeMap;

use ardoise_plugin::protocol::DiffMode;
use ardoise_plugin::ui::*;

use crate::git::{Change, Kind, Operation, Source};
use crate::state::{self, Git, Tab, Tool};

/// The width the list of files, of commits or of branches takes, as a share
/// of the panel.
const LIST_SHARE: f32 = 0.28;

/// A square button with a picto, its label as tooltip.
fn icon(label: impl Into<String>, action: &str, picto: &str, enabled: bool) -> Node {
    button(label, action)
        .icon(picto)
        .button_style(ButtonStyle::Ghost)
        .enabled(enabled)
}

/// A button with a picto and its label.
fn labelled(label: impl Into<String>, action: &str, picto: &str, enabled: bool) -> Node {
    button(label, action)
        .icon(picto)
        .with_label()
        .enabled(enabled)
}

/// A small title over a part: grey capitals.
fn caption(label: String) -> Node {
    text(label).style(TextStyle::Caption)
}

/// The tone of the letter of a change.
fn tone_of(kind: Kind) -> Tone {
    match kind {
        Kind::Added | Kind::Untracked => Tone::Good,
        Kind::Deleted | Kind::Conflict => Tone::Warn,
        Kind::Modified | Kind::Renamed => Tone::Accent,
    }
}

/// The whole panel.
pub fn panel(g: &Git) -> Node {
    let mut body = vec![toolbar(g)];
    if let Some(busy) = &g.busy {
        body.push(text(format!("{busy}…")).style(TextStyle::Muted));
    }
    if let Some((notice, error)) = &g.notice {
        body.push(
            row([
                text(notice.clone()).style(if *error {
                    TextStyle::Error
                } else {
                    TextStyle::Muted
                }),
                Node::Fill,
                icon(t!("git.dismiss").to_string(), "dismiss", "x", true),
            ])
            .spacing(6.0),
        );
    }
    body.push(separator());
    let content = match (&g.repo, g.tab) {
        (None, _) if g.searched => crate::ui::no_repository(g),
        (None, _) => space(0.0),
        (Some(_), Tab::Log) => log_view(g),
        (Some(_), Tab::Branches) => branches_view(g),
        (Some(_), Tab::Stash) => stash_view(g),
        (Some(_), _) => changes_view(g),
    };
    body.push(content);
    column(body).spacing(6.0).padding(8.0)
}

// ─── The toolbar ────────────────────────────────────────────────────────────

fn toolbar(g: &Git) -> Node {
    let free = g.busy.is_none();
    let in_repo = g.repo.is_some();
    let mut parts = Vec::new();
    if let Some(status) = &g.status {
        // The branch: a menu of the local ones to go to, and a new one.
        let mut menu: Vec<MenuItem> = g
            .refs
            .branches
            .iter()
            .filter(|b| !b.remote && !b.current && b.name != status.branch)
            .take(30)
            .map(|b| {
                MenuItem::new(b.name.clone(), format!("branch:checkout:{}", b.name))
                    .icon("git-branch")
            })
            .collect();
        menu.push(MenuItem::separator());
        menu.push(
            MenuItem::new(t!("git.new_branch_here").to_string(), "ref:create")
                .icon("git-branch-plus"),
        );
        let name = if status.branch.is_empty() {
            t!("git.detached").to_string()
        } else {
            status.branch.clone()
        };
        parts.push(
            button(name, "")
                .icon("git-branch")
                .with_label()
                .tooltip(t!("git.branch_picker").to_string())
                .dropdown(menu)
                .enabled(free),
        );
        if status.ahead > 0 {
            parts.push(badge(format!("↑ {}", status.ahead), Tone::Accent));
        }
        if status.behind > 0 {
            parts.push(badge(format!("↓ {}", status.behind), Tone::Quiet));
        }
        parts.push(divider());
    }
    // The four views, the one shown lit.
    let changes = g.status.as_ref().map_or(0, |s| changes_of(s).len());
    let view = |label: String, action: &str, picto: &str, this: Tab, count: usize| {
        let mut b = button(label, action)
            .icon(picto)
            .with_label()
            .button_style(ButtonStyle::Ghost)
            .active(g.tab == this || (this == Tab::Commit && g.tab == Tab::Tools))
            .enabled(in_repo);
        if count > 0 {
            b = b.count(count.to_string(), Tone::Quiet);
        }
        b
    };
    parts.push(group([
        view(
            t!("git.view_changes").to_string(),
            "tab:commit",
            "file-diff",
            Tab::Commit,
            changes,
        ),
        view(
            t!("git.view_log").to_string(),
            "tab:log",
            "history",
            Tab::Log,
            0,
        ),
        view(
            t!("git.view_branches").to_string(),
            "tab:branches",
            "git-branch",
            Tab::Branches,
            0,
        ),
        view(
            t!("git.view_stash").to_string(),
            "tab:stash",
            "archive",
            Tab::Stash,
            g.stashes.len(),
        ),
    ]));
    parts.push(Node::Fill);

    if in_repo {
        let (ahead, behind) = g.status.as_ref().map_or((0, 0), |s| (s.ahead, s.behind));
        let mut pull = button(t!("git.pull").to_string(), "pull")
            .icon("download")
            .button_style(ButtonStyle::Ghost)
            .tooltip(t!("git.pull_tip").to_string())
            .dropdown(crate::ui::PULL_MODES.iter().map(|(mode, label)| {
                MenuItem::new(label(), format!("pull:{mode}")).icon("download")
            }))
            .enabled(free);
        // Its badge on its corner: blue, what there is to get.
        if behind > 0 {
            pull = pull.count(format!("↓{behind}"), Tone::Info);
        }
        let mut push = button(t!("git.push").to_string(), "push")
            .icon("upload")
            .button_style(ButtonStyle::Accent)
            .tooltip(t!("git.push_tip").to_string())
            .dropdown([
                MenuItem::new(t!("git.push_force_lease").to_string(), "push:force").icon("upload"),
                MenuItem::new(t!("git.push_with_tags").to_string(), "push:tags").icon("tags"),
            ])
            .enabled(free);
        if ahead > 0 {
            push = push.count(format!("↑{ahead}"), Tone::Accent);
        }
        let preview = g.settings.preview_commands;
        parts.extend([
            button(t!("git.preview_toggle").to_string(), "preview:toggle")
                .icon(if preview { "eye" } else { "eye-off" })
                .button_style(ButtonStyle::Ghost)
                .active(preview)
                .tooltip(
                    if preview {
                        t!("git.preview_on")
                    } else {
                        t!("git.preview_off")
                    }
                    .to_string(),
                ),
            icon(t!("git.refresh").to_string(), "refresh", "refresh-cw", free),
            icon(t!("git.fetch").to_string(), "fetch", "cloud-download", free),
            pull,
            push,
        ]);
    }
    // The rare tools, each in a dialog; then the settings of the plugin.
    let mut more: Vec<MenuItem> = Tool::ALL
        .iter()
        .filter(|tool| in_repo || matches!(tool, Tool::Clone | Tool::Repos))
        .map(|tool| {
            MenuItem::new(format!("{}…", tool.label()), format!("tools:{}", tool.id()))
                .icon(tool.icon())
        })
        .collect();
    more.push(MenuItem::separator());
    more.push(
        MenuItem::new(t!("git.plugin_settings").to_string(), "settings:open").icon("settings"),
    );
    parts.push(divider());
    parts.push(
        button(t!("git.more").to_string(), "")
            .icon("ellipsis")
            .button_style(ButtonStyle::Ghost)
            .dropdown(more),
    );
    row(parts).spacing(6.0)
}

// ─── Changes ────────────────────────────────────────────────────────────────

/// The files of the working tree, once each: as the working tree has them
/// (the index too, if it differs), else as the index has them.
pub fn changes_of(status: &crate::git::Status) -> Vec<(Source, Change)> {
    let mut out: BTreeMap<String, (Source, Change)> = BTreeMap::new();
    for c in &status.staged {
        out.insert(c.path.clone(), (Source::Staged, c.clone()));
    }
    for c in status.unstaged.iter().filter(|c| c.kind != Kind::Conflict) {
        out.insert(
            c.path.clone(),
            (crate::source_of(false, c, false), c.clone()),
        );
    }
    out.into_values().collect()
}

/// How far a file is in the index: all of it, part of it, none.
fn check_of(status: &crate::git::Status, path: &str) -> Check {
    let staged = status.staged.iter().any(|c| c.path == path);
    let unstaged = status.unstaged.iter().any(|c| c.path == path);
    match (staged, unstaged) {
        (true, false) => Check::On,
        (true, true) => Check::Mixed,
        _ => Check::Off,
    }
}

/// The box of a folder (or of all): from those of its files.
fn check_of_all(checks: &[Check]) -> Check {
    if checks.iter().all(|c| *c == Check::On) {
        Check::On
    } else if checks.iter().all(|c| *c == Check::Off) {
        Check::Off
    } else {
        Check::Mixed
    }
}

/// The actions of a file of the list (a right click).
fn file_menu(change: &Change, check: Check) -> Vec<MenuItem> {
    let untracked = change.kind == Kind::Untracked;
    let item = |label: &str, action: &str, icon: &str| {
        MenuItem::new(t!(label).to_string(), action).icon(icon)
    };
    let mut menu = Vec::new();
    // Into the index or out of it, as the box of the row does.
    if check != Check::On {
        menu.push(item("git.stage_file", "file:stage", "plus"));
    }
    if check != Check::Off {
        menu.push(item("git.unstage", "file:unstage", "minus"));
    }
    menu.push(MenuItem::separator());
    menu.extend([
        item("git.open_file", "file:open", "file"),
        item("git.file_history", "file:history", "history").enabled(!untracked),
        MenuItem::separator(),
        item(
            "git.file_commit",
            "file:commit_only",
            "git-commit-horizontal",
        ),
    ]);
    if untracked {
        menu.push(item("git.ignore_file", "file:ignore", "eye-off"));
        menu.push(MenuItem::separator());
        menu.push(item("git.delete", "confirm:file:delete", "trash-2").danger());
    } else {
        menu.push(item("git.stash_file", "file:stash", "archive"));
        menu.push(MenuItem::separator());
        menu.push(item("git.rollback", "confirm:file:rollback", "undo-2").danger());
    }
    menu
}

/// The files as a tree of their folders, each with its box.
fn files_tree(g: &Git, status: &crate::git::Status) -> Node {
    let mut files = changes_of(status);
    let total = files.len();
    // The filter: the files whose path has what is typed, case aside.
    if let Some(filter) = g.files_filter.as_deref().filter(|f| !f.trim().is_empty()) {
        let filter = filter.trim().to_lowercase();
        files.retain(|(_, c)| c.path.to_lowercase().contains(&filter));
    }
    let shown = g
        .panel_diff()
        .as_ref()
        .and_then(|d| d.current())
        .map(|(_, c)| c.path.clone());
    // By folder, in order.
    let mut folders: BTreeMap<String, Vec<&Change>> = BTreeMap::new();
    for (_, change) in &files {
        let dir = change
            .path
            .rsplit_once('/')
            .map_or(String::new(), |(d, _)| d.to_string());
        folders.entry(dir).or_default().push(change);
    }
    let file_item = |change: &Change| {
        let name = change
            .path
            .rsplit_once('/')
            .map_or(change.path.as_str(), |(_, n)| n);
        let label = match &change.from {
            Some(from) => format!("{from} → {name}"),
            None => name.to_string(),
        };
        let mut it = tree_item(format!("f:{}", change.path), label).icon("file");
        // Flat: each file says its folder.
        if g.files_flat {
            if let Some((dir, _)) = change.path.rsplit_once('/') {
                it = it.detail(format!("{dir}/"));
            }
        }
        it.check(check_of(status, &change.path))
            .status(change.kind.letter(), tone_of(change.kind))
            .selected(shown.as_deref() == Some(change.path.as_str()))
            .menu(file_menu(change, check_of(status, &change.path)))
    };
    let mut top = Vec::new();
    if g.files_flat {
        top.extend(files.iter().map(|(_, c)| file_item(c)));
        folders.clear();
    }
    for (dir, changes) in &folders {
        let children: Vec<TreeItem> = changes.iter().map(|c| file_item(c)).collect();
        if dir.is_empty() {
            top.extend(children);
            continue;
        }
        let checks: Vec<Check> = changes.iter().map(|c| check_of(status, &c.path)).collect();
        let (name, parent) = match dir.rsplit_once('/') {
            Some((parent, name)) => (name.to_string(), Some(format!("{parent}/"))),
            None => (dir.clone(), None),
        };
        let mut folder = tree_item(format!("d:{dir}"), name)
            .icon("folder-tree")
            .check(check_of_all(&checks))
            .expandable()
            .expanded(!g.collapsed.contains(dir))
            .children(children);
        if let Some(parent) = parent {
            folder = folder.detail(parent);
        }
        top.push(folder);
    }
    let all: Vec<Check> = files
        .iter()
        .map(|(_, c)| check_of(status, &c.path))
        .collect();
    let free = g.busy.is_none() && !status.staged.is_empty();
    // The heading row: bold, its count, then roll back what is checked and
    // the files flat or by folder.
    let root = tree_item("all", t!("git.changes_heading").to_string())
        .strong()
        .status(total.to_string(), Tone::Quiet)
        .tools([
            MenuItem::new(
                t!("git.rollback_checked").to_string(),
                "confirm:rollback_staged",
            )
            .icon("undo-2")
            .enabled(free),
            MenuItem::new(
                if g.files_flat {
                    t!("git.files_by_folder")
                } else {
                    t!("git.files_flat")
                }
                .to_string(),
                "files:group",
            )
            .icon(if g.files_flat {
                "folder-tree"
            } else {
                "list-tree"
            }),
        ])
        .check(check_of_all(&all))
        .expandable()
        .expanded(!g.collapsed.contains("all"))
        .children(top);
    tree("files", [root])
}

/// The kinds of a commit message a template starts with.
pub const TEMPLATE_KINDS: &[&str] = &[
    "feat", "fix", "refactor", "docs", "test", "chore", "perf", "style", "build", "ci",
];

/// The message, the boxes of the commit and its two buttons.
fn message_part(g: &Git) -> Node {
    let free = g.busy.is_none();
    let mut head = vec![
        text(t!("git.commit_message_title").to_string()).style(TextStyle::Bold),
        Node::Fill,
        // The kinds of a message (conventional commits), or the repository's
        // own template.
        button(t!("git.template").to_string(), "")
            .button_style(ButtonStyle::Ghost)
            .tooltip(t!("git.template_tip").to_string())
            .dropdown(
                [
                    MenuItem::new(t!("git.template_repo").to_string(), "template:repo")
                        .icon("file-text"),
                    MenuItem::separator(),
                ]
                .into_iter()
                .chain(TEMPLATE_KINDS.iter().map(|k| {
                    MenuItem::new(format!("{k}:"), format!("template:{k}")).icon("pencil")
                })),
            ),
    ];
    if !g.recent.is_empty() {
        head.push(
            button(t!("git.recent_messages").to_string(), "")
                .icon("history")
                .button_style(ButtonStyle::Ghost)
                .dropdown(g.recent.iter().take(15).enumerate().map(|(i, m)| {
                    MenuItem::new(
                        m.lines().next().unwrap_or_default().to_string(),
                        format!("recent:{i}"),
                    )
                })),
        );
    }
    column([
        row(head).spacing(6.0),
        editor("message", g.message.clone(), "")
            .placeholder(t!("git.message_placeholder").to_string())
            .height(70.0),
        // As the design: the two boxes, then the two buttons, on one line.
        row([
            checkbox("amend", t!("git.amend_short").to_string(), g.amend),
            checkbox("sign", t!("git.sign_short").to_string(), g.options.sign),
            Node::Fill,
            button(t!("git.commit").to_string(), "commit").enabled(free),
            button(t!("git.commit_push").to_string(), "commit_push")
                .icon("upload")
                .with_label()
                .button_style(ButtonStyle::Primary)
                .enabled(free),
        ])
        .spacing(8.0),
    ])
    .spacing(6.0)
}

/// What a merge, a rebase… stopped on: the conflicts, and how to go on.
fn operation_part(g: &Git, status: &crate::git::Status) -> Option<Node> {
    let operation = status.operation?;
    let free = g.busy.is_none();
    let conflicts = g.conflicts();
    let op = match operation {
        Operation::Merge => t!("git.op_merge"),
        Operation::Rebase => t!("git.op_rebase"),
        Operation::CherryPick => t!("git.op_cherry_pick"),
        Operation::Revert => t!("git.op_revert"),
    }
    .to_string();
    let said = if conflicts.is_empty() {
        t!("git.op_ready", op = op.as_str()).to_string()
    } else {
        t!("git.op_conflicts", op = op.as_str(), n = conflicts.len()).to_string()
    };
    let mut parts = vec![row([
        notice(said, Tone::Warn),
        button(t!("git.continue").to_string(), "op:continue")
            .button_style(ButtonStyle::Accent)
            .enabled(free && conflicts.is_empty()),
        button(t!("git.skip").to_string(), "op:skip").enabled(free),
        button(t!("git.abort").to_string(), "confirm:op:abort")
            .button_style(ButtonStyle::Danger)
            .enabled(free),
    ])
    .spacing(6.0)];
    if !conflicts.is_empty() {
        let picked = g.picked.as_ref().map(|(_, p)| p.clone());
        let on = picked
            .as_ref()
            .is_some_and(|p| conflicts.iter().any(|c| &c.path == p));
        let mut files = list(
            "conflicts",
            conflicts
                .iter()
                .map(|c| item(c.path.clone(), c.path.clone()).badge("!", Tone::Warn)),
        );
        if let Some(p) = picked {
            files = files.selected(p);
        }
        parts.push(caption(
            t!("git.conflicts_title", n = conflicts.len()).to_string(),
        ));
        parts.push(files);
        parts.push(
            row([
                button(t!("git.accept_yours").to_string(), "accept_yours").enabled(free && on),
                button(t!("git.accept_theirs").to_string(), "accept_theirs").enabled(free && on),
                button(t!("git.merge_manually").to_string(), "merge_file").enabled(free && on),
            ])
            .spacing(6.0),
        );
    }
    Some(column(parts).spacing(6.0))
}

fn changes_view(g: &Git) -> Node {
    let Some(status) = &g.status else {
        return space(0.0);
    };
    let free = g.busy.is_none();
    let any = !status.staged.is_empty() || !status.unstaged.is_empty();
    let _ = free;
    let mut left = vec![row([
        caption(t!("git.files_title").to_string()),
        Node::Fill,
        button(t!("git.files_filter").to_string(), "files:filter")
            .icon("funnel")
            .button_style(ButtonStyle::Ghost)
            .active(g.files_filter.is_some()),
        icon(
            t!("git.fold_all").to_string(),
            "files:fold",
            "chevrons-up-down",
            any,
        ),
    ])
    .spacing(4.0)];
    if let Some(filter) = &g.files_filter {
        left.push(
            input(
                "files_filter",
                filter.clone(),
                t!("git.files_filter_placeholder").to_string(),
            )
            .icon("search"),
        );
    }
    if let Some(op) = operation_part(g, status) {
        left.push(op);
    }
    if any {
        left.push(scroll(files_tree(g, status)));
    } else {
        left.push(text(t!("git.nothing_to_commit").to_string()).style(TextStyle::Muted));
        left.push(Node::Fill);
    }
    left.push(separator());
    left.push(message_part(g));
    let left = column(left).spacing(6.0);
    split(left, diff_part(g), LIST_SHARE + 0.02).resizable("changes")
}

// ─── The diff ───────────────────────────────────────────────────────────────

/// The diff of the panel: what is shown of the list it walks, or a hint.
fn diff_part(g: &Git) -> Node {
    let Some(d) = g.panel_diff() else {
        return column([text(t!("git.pick_a_file").to_string()).style(TextStyle::Muted)]);
    };
    let Some((source, _)) = d.current() else {
        return column([text(t!("git.pick_a_file").to_string()).style(TextStyle::Muted)]);
    };
    let (mode, stage, rollback) = match source {
        Source::Unstaged => (
            DiffMode::Unstaged,
            Some("pdiff:stage"),
            Some("pdiff:rollback"),
        ),
        // A block staged can be put back too: the file goes back to what
        // the last commit had there.
        Source::Staged => (
            DiffMode::Staged,
            Some("pdiff:stage"),
            Some("pdiff:rollback"),
        ),
        Source::Commit(_) => (DiffMode::Commit, None, None),
        _ => (DiffMode::Plain, None, None),
    };
    let mut node = diff("panel-diff", d.patch.clone())
        .diff_mode(mode, stage.map(str::to_string))
        .diff_files(d.index, d.files.len(), "pdiff:nav")
        .diff_options(d.options.ignore_blanks, d.options.context, "pdiff:opts");
    if let Some(action) = rollback {
        node = node.on_rollback(action);
    }
    // Its right side is the file now: the editor shows its problems there.
    if matches!(
        source,
        Source::Unstaged | Source::Untracked | Source::Tree(_)
    ) {
        if let (Some(repo), Some((_, change))) = (&g.repo, d.current()) {
            node = node.diff_file(repo.join(&change.path));
        }
    }
    // What it is of, on its line of arrows (the design's pill).
    let tone = match source {
        Source::Unstaged | Source::Untracked => Tone::Warn,
        Source::Staged => Tone::Good,
        Source::Stash(_) => Tone::Quiet,
        _ => Tone::Accent,
    };
    node.diff_badge(d.label.clone(), tone)
}

// ─── Log ────────────────────────────────────────────────────────────────────

/// The rows of a history: the graph, the branches and tags as pills, the
/// subject, the author, the date and the hash.
fn commit_rows(
    g: &Git,
    list: &[crate::git::graph::Commit],
    graph: &[crate::git::graph::GraphRow],
) -> Vec<CommitRow> {
    let local: std::collections::HashSet<&str> = g
        .refs
        .branches
        .iter()
        .filter(|b| !b.remote)
        .map(|b| b.name.as_str())
        .collect();
    let tags: std::collections::HashSet<&str> = g.refs.tags.iter().map(String::as_str).collect();
    let pairs = |v: &[(usize, usize)]| -> Vec<(u16, u16)> {
        v.iter().map(|(l, c)| (*l as u16, *c as u16)).collect()
    };
    list.iter()
        .enumerate()
        .map(|(i, c)| {
            let cell = graph.get(i).cloned().unwrap_or_default();
            let refs = c
                .refs
                .iter()
                .map(|r| {
                    let name = r.trim_start_matches("HEAD -> ").trim_start_matches("tag: ");
                    // As the design: a tag amber, a local branch coral, a
                    // remote one blue.
                    let tone = if tags.contains(name) || r.starts_with("tag: ") {
                        Tone::Warn
                    } else if local.contains(name) {
                        Tone::Accent
                    } else if name == "HEAD" {
                        Tone::Quiet
                    } else {
                        Tone::Info
                    };
                    Badge {
                        text: name.to_string(),
                        tone,
                    }
                })
                .collect();
            let tags_here: Vec<String> = c
                .refs
                .iter()
                .filter_map(|r| r.strip_prefix("tag: "))
                .map(str::to_string)
                .collect();
            CommitRow {
                menu: if tags_here.is_empty() || g.tab != Tab::Log {
                    Vec::new()
                } else {
                    commit_menu_with(&tags_here)
                },
                id: c.sha.clone(),
                subject: c.subject.clone(),
                author: c.author.clone(),
                date: state::relative_date(c.time),
                hash: c.sha[..c.sha.len().min(7)].to_string(),
                refs,
                graph: GraphCell {
                    lane: cell.lane as u16,
                    color: cell.color as u16,
                    through: pairs(&cell.through),
                    from_above: pairs(&cell.from_above),
                    to_below: pairs(&cell.to_below),
                },
                dim: false,
            }
        })
        .collect()
}

/// The ids of the history of the branch as it is shown (newest first).
pub fn branch_shown(g: &Git) -> Vec<String> {
    match &g.branch_plan {
        Some(plan) => plan
            .iter()
            .rev()
            .map(|p| p.sha.clone())
            .chain(
                g.branch_log[plan.len().min(g.branch_log.len())..]
                    .iter()
                    .map(|c| c.sha.clone()),
            )
            .collect(),
        None => g.branch_log.iter().map(|c| c.sha.clone()).collect(),
    }
}

/// The rows of the rebase being drawn, newest first: one lane, each with
/// what is done to it.
fn plan_rows(g: &Git, plan: &[crate::git::history::PlanItem]) -> Vec<CommitRow> {
    use crate::git::history::PlanAction;
    let n = plan.len();
    plan.iter()
        .rev()
        .enumerate()
        .map(|(i, item)| {
            let commit = g.branch_log.iter().find(|c| c.sha == item.sha);
            let mut refs = Vec::new();
            let (word, tone) = match item.action {
                PlanAction::Squash => (Some(t!("git.pill_squash")), Tone::Accent),
                PlanAction::Fixup => (Some(t!("git.pill_fixup")), Tone::Accent),
                PlanAction::Drop => (Some(t!("git.pill_drop")), Tone::Warn),
                PlanAction::Reword => (Some(t!("git.pill_reword")), Tone::Quiet),
                PlanAction::Edit => (Some(t!("git.pill_edit")), Tone::Quiet),
                PlanAction::Pick => (None, Tone::Quiet),
            };
            if let Some(word) = word {
                refs.push(Badge {
                    text: word.to_string(),
                    tone,
                });
            }
            let mut cell = GraphCell::default();
            if i > 0 {
                cell.from_above = vec![(0, 0)];
            }
            if i + 1 < n || g.branch_log.len() > n {
                cell.to_below = vec![(0, 0)];
            }
            CommitRow {
                id: item.sha.clone(),
                subject: item.subject.clone(),
                author: commit.map(|c| c.author.clone()).unwrap_or_default(),
                date: commit
                    .map(|c| state::relative_date(c.time))
                    .unwrap_or_default(),
                hash: item.sha[..item.sha.len().min(7)].to_string(),
                refs,
                graph: cell,
                dim: item.action == PlanAction::Drop,
                menu: Vec::new(),
            }
        })
        .collect()
}

/// The actions of a commit of the history (a right click).
fn commit_menu() -> Vec<MenuItem> {
    commit_menu_with(&[])
}

/// The menu of a commit as the design orders it; a commit with tags offers
/// to delete each.
fn commit_menu_with(tags: &[String]) -> Vec<MenuItem> {
    let item = |label: &str, action: &str, icon: &str| {
        MenuItem::new(t!(label).to_string(), action).icon(icon)
    };
    let mut menu = vec![
        item("git.menu_copy_hash", "log:copy", "copy"),
        item("git.menu_compare", "log:diff_tree", "git-compare"),
        item("git.patch_copy", "log:patch", "file-diff"),
        MenuItem::separator(),
        item("git.log_branch_here", "log:branch", "git-branch-plus"),
        item("git.menu_tag", "log:tag", "tag"),
        item("git.cherry_pick", "confirm:log:cherry_pick", "cherry"),
        item("git.menu_revert", "confirm:log:revert", "undo-2"),
        item("git.checkout", "log:checkout", "log-in"),
        MenuItem::separator(),
        item("git.menu_reset", "log:reset", "rotate-ccw"),
        item("git.menu_rebase_from", "log:rebase_from", "list-ordered"),
        item("git.reword", "log:reword", "pencil"),
        item("git.fixup", "log:fixup", "git-commit-horizontal"),
        item("git.squash_into", "log:squash_into", "git-merge"),
        MenuItem::separator(),
    ];
    for tag in tags {
        menu.push(
            MenuItem::new(
                t!("git.menu_delete_tag", tag = tag.as_str()).to_string(),
                format!("log:tag_delete:{tag}"),
            )
            .icon("trash-2")
            .danger(),
        );
    }
    menu.push(item("git.drop", "confirm:log:drop", "trash-2").danger());
    menu
}

/// What a right click on the commits picked of a branch offers: what the
/// rebase drawn does to them.
fn rebase_menu(picked: usize) -> Vec<MenuItem> {
    vec![
        MenuItem::new(t!("git.rb_squash").to_string(), "rebase:squash")
            .icon("git-merge")
            .enabled(picked >= 2),
        MenuItem::new(t!("git.rb_fixup").to_string(), "rebase:fixup")
            .icon("git-commit-horizontal")
            .enabled(picked >= 2),
        MenuItem::separator(),
        MenuItem::new(t!("git.rb_drop").to_string(), "rebase:drop")
            .icon("trash-2")
            .danger(),
    ]
}

/// The actions of a stash (a right click).
fn stash_menu() -> Vec<MenuItem> {
    let item = |label: &str, action: &str, icon: &str| {
        MenuItem::new(t!(label).to_string(), action).icon(icon)
    };
    vec![
        item("git.stash_apply", "stash:apply", "rotate-ccw"),
        item("git.stash_pop", "stash:pop", "download"),
        item("git.stash_branch_short", "stash:branch_ask", "git-fork"),
        MenuItem::separator(),
        item("git.stash_drop", "confirm:stash:drop", "trash-2").danger(),
    ]
}

/// The actions of a branch or a tag of the list (a right click).
fn ref_menu(kind: &str, current: bool) -> Vec<MenuItem> {
    let item = |label: &str, action: &str, icon: &str| {
        MenuItem::new(t!(label).to_string(), action).icon(icon)
    };
    let mut menu = vec![
        item("git.branch_checkout", "ref:checkout", "log-in").enabled(!current),
        item("git.tab_log", "ref:log", "history"),
        item("git.compare_local", "ref:compare", "git-compare"),
        MenuItem::separator(),
    ];
    match kind {
        "t" => menu.push(item("git.push_tag", "ref:push_tag", "upload")),
        _ => {
            menu.push(item("git.branch_merge_short", "ref:merge", "git-merge").enabled(!current));
            menu.push(
                item("git.branch_rebase_short", "ref:rebase", "git-pull-request").enabled(!current),
            );
            menu.push(item("git.pull", "ref:pull", "download"));
            if kind == "b" {
                menu.push(item("git.push", "ref:push", "upload"));
                menu.push(item("git.rename", "ref:rename", "pencil"));
            } else {
                menu.push(item("git.fetch", "ref:fetch", "cloud-download"));
            }
            menu.push(item("git.new_branch_here", "ref:create", "git-fork"));
        }
    }
    menu.push(item("git.log_tag_here", "ref:tag", "tag"));
    menu.push(MenuItem::separator());
    menu.push(
        item(
            if kind == "t" {
                "git.delete"
            } else {
                "git.branch_delete"
            },
            "confirm:ref:delete",
            "trash-2",
        )
        .danger()
        .enabled(!current),
    );
    menu
}

fn log_view(g: &Git) -> Node {
    let free = g.busy.is_none();
    if let Some((_, plan)) = &g.plan {
        return crate::ui::rebase_plan(plan, free);
    }
    let mut revs = vec![
        t!("git.head_current").to_string(),
        crate::ui::all_branches(),
        t!("git.reflog").to_string(),
    ];
    revs.extend(
        g.refs
            .branches
            .iter()
            .map(|b| b.name.clone())
            .chain(g.refs.tags.iter().cloned()),
    );
    let shown = match g.log_rev.as_str() {
        "HEAD" => t!("git.head_current").to_string(),
        crate::git::history::ALL => crate::ui::all_branches(),
        crate::git::history::REFLOG => t!("git.reflog").to_string(),
        other => other.to_string(),
    };
    // One line, as the design: the search, the branch, the author; the
    // other filters and the order behind their buttons.
    let mut authors: Vec<String> = g.commits.iter().map(|c| c.author.clone()).collect();
    authors.sort_unstable();
    authors.dedup();
    if !g.filter.author.trim().is_empty() && !authors.contains(&g.filter.author) {
        authors.insert(0, g.filter.author.clone());
    }
    let any_author = t!("git.author_any").to_string();
    let author_shown = if g.filter.author.trim().is_empty() {
        any_author.clone()
    } else {
        g.filter.author.clone()
    };
    let mut list_part = vec![row([
        input(
            "search",
            g.search.clone(),
            t!("git.search_placeholder").to_string(),
        )
        .icon("search")
        .width(220.0)
        .on_submit("search_run"),
        select("log_rev", revs, Some(shown)).width(170.0),
        select(
            "log_author",
            std::iter::once(any_author).chain(authors),
            Some(author_shown),
        )
        .width(140.0),
        Node::Fill,
        button(t!("git.filters").to_string(), "show_filters")
            .icon("funnel")
            .button_style(ButtonStyle::Ghost)
            .active(g.show_filters || g.filter.is_set()),
        button(
            if g.filter.date_order {
                t!("git.order_date")
            } else {
                t!("git.order_topo")
            }
            .to_string(),
            "log:order",
        )
        .icon("list-ordered")
        .button_style(ButtonStyle::Ghost)
        .active(!g.filter.date_order),
        icon(t!("git.refresh").to_string(), "refresh", "refresh-cw", free),
    ])
    .spacing(6.0)];
    if g.show_filters {
        list_part.push(crate::ui::filters_part(g));
    }
    if let Some(path) = &g.log_path {
        list_part.push(
            row([
                text(t!("git.file_history_of", file = path.as_str()).to_string())
                    .style(TextStyle::Bold),
                icon(
                    t!("git.filter_clear").to_string(),
                    "log:clear_file",
                    "x",
                    true,
                ),
            ])
            .spacing(6.0),
        );
    }
    if let Some(commit) = g.commit() {
        if let Some(dialog) = &g.dialog {
            list_part.push(crate::ui::log_dialog(g, dialog, &commit.sha));
        }
    }
    if g.commits.is_empty() {
        list_part.push(text(t!("git.no_commits").to_string()).style(TextStyle::Muted));
    } else {
        let mut rows = commit_rows(g, &g.commits, &g.rows);
        for r in &mut rows {
            r.dim = !(g.in_head.is_empty() || g.in_head.contains(&r.id));
        }
        let mut history = commits("commits", rows).row_menu(commit_menu());
        if let Some(sha) = g.selected.last() {
            history = history.selected(sha.clone());
        }
        let mut shown = vec![history];
        if g.commits.len() >= g.limit {
            shown.push(
                button(t!("git.load_more").to_string(), "load_more")
                    .button_style(ButtonStyle::Ghost),
            );
        }
        list_part.push(scroll(column(shown)));
    }
    // The commit picked: its message, its files.
    let middle = match g.commit() {
        None => column([text(t!("git.pick_a_commit").to_string()).style(TextStyle::Muted)]),
        Some(commit) => {
            let mut parts = vec![
                text(commit.subject.clone()).style(TextStyle::Bold),
                row([
                    text(commit.sha[..commit.sha.len().min(7)].to_string()).style(TextStyle::Mono),
                    icon(t!("git.copy_hash").to_string(), "log:copy", "copy", true),
                    text(format!(
                        "{} · {}",
                        commit.author,
                        state::relative_date(commit.time)
                    ))
                    .style(TextStyle::Muted),
                ])
                .spacing(6.0),
            ];
            if let Some(signature) = &g.signature {
                parts.push(text(signature.clone()).style(TextStyle::Muted));
            }
            let body = g
                .commit_message
                .split_once('\n')
                .map(|(_, rest)| rest.trim())
                .unwrap_or_default();
            if !body.is_empty() {
                parts.push(text(body.to_string()).style(TextStyle::Muted));
            }
            parts.push(caption(
                t!("git.n_files", n = g.commit_files.len()).to_string(),
            ));
            let mut files = list(
                "commit_files",
                g.commit_files.iter().map(|c| {
                    item(c.path.clone(), name_of(&c.path))
                        .icon("file")
                        .detail(dir_of(&c.path))
                        .badge(c.kind.letter(), tone_of(c.kind))
                }),
            );
            if let Some(f) = &g.commit_file {
                files = files.selected(f.clone());
            }
            parts.push(scroll(files));
            column(parts).spacing(6.0)
        }
    };
    split(
        column(list_part).spacing(6.0),
        split(middle, diff_part(g), 0.3).resizable("log-files"),
        0.48,
    )
    .resizable("log")
}

fn name_of(path: &str) -> String {
    path.rsplit_once('/').map_or(path, |(_, n)| n).to_string()
}

fn dir_of(path: &str) -> String {
    path.rsplit_once('/')
        .map_or(String::new(), |(d, _)| format!("{d}/"))
}

// ─── Branches ───────────────────────────────────────────────────────────────

fn branches_view(g: &Git) -> Node {
    let free = g.busy.is_none();
    let filter = g.branch_filter.to_lowercase();
    let keep = |name: &str| filter.is_empty() || name.to_lowercase().contains(&filter);
    let current = g
        .status
        .as_ref()
        .map(|s| s.branch.clone())
        .unwrap_or_default();
    let branch_item = |prefix: &str, b: &crate::git::history::Branch| -> TreeItem {
        let id = format!("{prefix}:{}", b.name);
        // The current one: ticked and bold, as the design.
        let mut it = tree_item(id.clone(), b.name.clone())
            .icon(if b.current { "check" } else { "git-branch" })
            .menu(ref_menu(prefix, b.current))
            .selected(g.reference.as_deref() == Some(id.as_str()));
        let mut counts = String::new();
        if b.ahead > 0 {
            counts.push_str(&format!("↑{} ", b.ahead));
        }
        if b.behind > 0 {
            counts.push_str(&format!("↓{}", b.behind));
        }
        if !counts.is_empty() {
            it = it.status(counts.trim().to_string(), Tone::Accent);
        }
        if b.current {
            it.strong = true;
        }
        it
    };
    let local: Vec<TreeItem> = g
        .refs
        .branches
        .iter()
        .filter(|b| !b.remote && keep(&b.name))
        .map(|b| branch_item("b", b))
        .collect();
    let remote: Vec<TreeItem> = g
        .refs
        .branches
        .iter()
        .filter(|b| b.remote && keep(&b.name))
        .map(|b| branch_item("r", b))
        .collect();
    let tags: Vec<TreeItem> = g
        .refs
        .tags
        .iter()
        .filter(|t| keep(t))
        .map(|t| {
            let id = format!("t:{t}");
            tree_item(id.clone(), t.clone())
                .icon("tag")
                .menu(ref_menu("t", false))
                .selected(g.reference.as_deref() == Some(id.as_str()))
        })
        .collect();
    // A heading: bold, its count in a pill; the local ones offer a new branch.
    let group = |id: &str, label: String, children: Vec<TreeItem>| {
        let n = children.len();
        let mut it = tree_item(id, label)
            .strong()
            .status(n.to_string(), Tone::Quiet);
        if id == "g:local" {
            it = it.tools([
                MenuItem::new(t!("git.new_branch_dots").to_string(), "ref:create")
                    .icon("git-branch-plus")
                    .enabled(free),
            ]);
        }
        it.expandable()
            .expanded(!g.collapsed.contains(id))
            .children(children)
    };
    // The remotes by name: "Distantes · origin" when there is one.
    let mut remotes: Vec<&str> = g
        .refs
        .branches
        .iter()
        .filter(|b| b.remote)
        .filter_map(|b| b.name.split_once('/').map(|(r, _)| r))
        .collect();
    remotes.dedup();
    let remote_label = match remotes[..] {
        [one] => format!("{} · {one}", t!("git.branches_remote")),
        _ => t!("git.branches_remote").to_string(),
    };
    let left = column([
        input(
            "branch_filter",
            g.branch_filter.clone(),
            t!("git.branch_filter_ph").to_string(),
        )
        .icon("search"),
        scroll(tree(
            "refs",
            [
                group("g:local", t!("git.branches_local").to_string(), local),
                group("g:remote", remote_label, remote),
                group("g:tags", t!("git.branches_tags").to_string(), tags),
            ],
        )),
    ])
    .spacing(6.0);
    split(left, branch_card(g, &current), LIST_SHARE).resizable("branches")
}

/// The card of the branch (or tag) picked, with what can be done to it.
fn branch_card(g: &Git, current: &str) -> Node {
    let free = g.busy.is_none();
    let Some(id) = &g.reference else {
        return column([text(t!("git.pick_a_branch").to_string()).style(TextStyle::Muted)]);
    };
    let (kind, name) = id.split_once(':').unwrap_or(("", id));
    let branch = g.refs.branches.iter().find(|b| b.name == name);
    let is_current = kind == "b" && name == current;
    let mut title = vec![text(name.to_string())
        .style(TextStyle::Heading)
        .icon(if kind == "t" { "tag" } else { "git-branch" })];
    if is_current {
        title.push(badge(t!("git.current_branch").to_string(), Tone::Good));
    }
    let mut parts = vec![row(title).spacing(10.0)];
    if let Some(b) = branch {
        if let Some(up) = &b.upstream {
            parts.push(
                text(
                    t!(
                        "git.tracks",
                        upstream = up.as_str(),
                        ahead = b.ahead,
                        behind = b.behind
                    )
                    .to_string(),
                )
                .style(TextStyle::Muted),
            );
        }
    }
    let mut actions = Vec::new();
    match kind {
        "b" | "r" => {
            if !is_current {
                actions.push(
                    labelled(
                        t!("git.branch_checkout").to_string(),
                        "ref:checkout",
                        "log-in",
                        free,
                    )
                    .button_style(ButtonStyle::Primary),
                );
            }
            // As the design: Pull the main action of the current branch,
            // Push beside it in the accent.
            actions.push(
                labelled(t!("git.pull").to_string(), "ref:pull", "download", free).button_style(
                    if is_current {
                        ButtonStyle::Primary
                    } else {
                        ButtonStyle::Outline
                    },
                ),
            );
            if kind == "b" {
                actions.push(
                    labelled(t!("git.push").to_string(), "ref:push", "upload", free).button_style(
                        if is_current {
                            ButtonStyle::Accent
                        } else {
                            ButtonStyle::Outline
                        },
                    ),
                );
                actions.push(labelled(
                    t!("git.rename_dots").to_string(),
                    "ref:rename",
                    "pencil",
                    free,
                ));
            } else {
                actions.push(labelled(
                    t!("git.fetch").to_string(),
                    "ref:fetch",
                    "cloud-download",
                    free,
                ));
            }
            actions.push(labelled(
                t!("git.new_branch_dots").to_string(),
                "ref:create",
                "git-branch-plus",
                free,
            ));
            actions.push(
                labelled(
                    t!("git.compare_with").to_string(),
                    "ref:compare",
                    "git-compare",
                    true,
                )
                .tooltip(t!("git.compare_local").to_string()),
            );
            actions.push(
                labelled(
                    t!("git.branch_delete").to_string(),
                    "confirm:ref:delete",
                    "trash-2",
                    free && !is_current,
                )
                .button_style(ButtonStyle::Danger),
            );
        }
        "t" => {
            actions.extend([
                labelled(
                    t!("git.checkout").to_string(),
                    "ref:checkout",
                    "log-in",
                    free,
                ),
                labelled(t!("git.tab_log").to_string(), "ref:log", "history", true),
                labelled(
                    t!("git.compare_local").to_string(),
                    "ref:compare",
                    "git-compare",
                    true,
                ),
                labelled(
                    t!("git.push_tag").to_string(),
                    "ref:push_tag",
                    "upload",
                    free,
                ),
                labelled(
                    t!("git.delete").to_string(),
                    "confirm:ref:delete",
                    "trash-2",
                    free,
                )
                .button_style(ButtonStyle::Danger),
            ]);
        }
        _ => {}
    }
    // On one line, as the design.
    parts.push(row(actions).spacing(6.0));
    if g.notice
        .as_ref()
        .is_some_and(|(n, _)| t!("git.branch_not_merged", name = name) == n.as_str())
    {
        parts.push(
            button(
                t!("git.branch_force_delete").to_string(),
                "confirm:ref:force_delete",
            )
            .button_style(ButtonStyle::Danger)
            .enabled(free),
        );
    }
    if let Some(dialog) = &g.ref_dialog {
        parts.push(crate::ui::ref_dialog_part(g, dialog));
    }
    if is_current {
        // Another branch merged into this one, as the design's card.
        let others: Vec<String> = g
            .refs
            .branches
            .iter()
            .filter(|b| b.name != name)
            .map(|b| b.name.clone())
            .collect();
        if !others.is_empty() {
            let picked = g
                .merge_pick
                .clone()
                .filter(|p| others.contains(p))
                .unwrap_or_else(|| others[0].clone());
            parts.push(card([row([
                text(t!("git.merge_other_into", current = name).to_string()).icon("git-merge"),
                Node::Fill,
                select("merge_pick", others, Some(picked)),
                button(t!("git.merge_button").to_string(), "merge:in")
                    .button_style(ButtonStyle::Accent)
                    .enabled(free),
            ])
            .spacing(8.0)]));
        }
    }
    if kind == "b" && !is_current {
        // Bring this branch into the current one.
        parts.push(card([row([
            text(t!("git.merge_into_current", name = name, current = current).to_string()),
            Node::Fill,
            labelled(
                t!("git.branch_merge_short").to_string(),
                "ref:merge",
                "git-merge",
                free,
            )
            .button_style(ButtonStyle::Accent),
            labelled(
                t!("git.branch_rebase_short").to_string(),
                "ref:rebase",
                "git-pull-request",
                free,
            ),
        ])
        .spacing(8.0)]));
    }
    // Its history: the commits, the files of the one picked, its diff.
    // What its history is compared with: a branch picked, or all of it.
    let whole = t!("git.whole_history").to_string();
    let mut bases = vec![whole.clone()];
    bases.extend(
        g.refs
            .branches
            .iter()
            .filter(|b| b.name != name)
            .map(|b| b.name.clone()),
    );
    let shown = g.branch_base.clone().unwrap_or(whole);
    let said = match &g.branch_base {
        Some(base) if g.branch_log.is_empty() => {
            t!("git.branch_nothing_new", base = base.as_str()).to_string()
        }
        Some(base) => t!(
            "git.branch_new_commits",
            n = g.branch_log.len(),
            base = base.as_str()
        )
        .to_string(),
        None => t!("git.branch_all_commits", n = g.branch_log.len()).to_string(),
    };
    parts.push(
        row([
            text(t!("git.compare_to").to_string()),
            select("branch_base", bases, Some(shown)),
            text(said).style(TextStyle::Muted),
        ])
        .spacing(8.0),
    );
    if let Some(error) = &g.branch_plan_error {
        parts.push(
            text(t!("git.rebase_not_here", why = error.as_str()).to_string())
                .style(TextStyle::Muted),
        );
    }
    if g.force_push_offer.as_deref() == Some(name) {
        // Rewritten here: the remote has the old commits until a force push.
        parts.push(
            row([
                notice(t!("git.force_push_hint").to_string(), Tone::Accent),
                labelled(
                    t!("git.force_push").to_string(),
                    "confirm:ref:force_push",
                    "upload",
                    free,
                )
                .button_style(ButtonStyle::Primary),
            ])
            .spacing(8.0),
        );
    }
    if let Some(plan) = &g.branch_plan {
        // The rebase drawn on the history: undone or run.
        let changed = *plan != g.branch_plan_orig;
        if plan.len() < g.branch_log.len() {
            parts.push(text(t!("git.rebase_until_merge").to_string()).style(TextStyle::Muted));
        }
        let mut line = vec![
            text(t!("git.rebase_hint").to_string()).style(TextStyle::Muted),
            Node::Fill,
        ];
        if changed {
            line.push(button(t!("git.rebase_cancel").to_string(), "rebase:reset"));
            line.push(
                labelled(
                    t!("git.rebase_validate").to_string(),
                    "confirm:rebase:run",
                    "check",
                    free,
                )
                .button_style(ButtonStyle::Primary),
            );
        }
        parts.push(row(line).spacing(6.0));
    }
    if !g.branch_log.is_empty() {
        let rows = match &g.branch_plan {
            // What can be reordered, then the merge and what is under it.
            Some(plan) => {
                let rest = plan.len().min(g.branch_log.len());
                let mut rows = plan_rows(g, plan);
                rows.extend(commit_rows(
                    g,
                    &g.branch_log[rest..],
                    g.branch_rows.get(rest..).unwrap_or_default(),
                ));
                rows
            }
            None => commit_rows(g, &g.branch_log, &g.branch_rows),
        };
        let mut history = commits("branch_commits", rows);
        if g.branch_plan.is_some() {
            history = history
                .reorderable(g.branch_marked.clone())
                .row_menu(rebase_menu(g.branch_marked.len()));
        }
        if let Some(sha) = &g.branch_pick {
            history = history.selected(sha.clone());
        }
        let mut files = list(
            "branch_files",
            g.branch_files.iter().map(|c| {
                item(c.path.clone(), name_of(&c.path))
                    .icon("file")
                    .detail(dir_of(&c.path))
                    .badge(c.kind.letter(), tone_of(c.kind))
            }),
        );
        if let Some((_, c)) = g.panel_diff().and_then(|d| d.current()) {
            files = files.selected(c.path.clone());
        }
        parts.push(
            split(
                scroll(history),
                split(
                    column([
                        caption(t!("git.n_files", n = g.branch_files.len()).to_string()),
                        scroll(files),
                    ])
                    .spacing(6.0),
                    diff_part(g),
                    0.3,
                )
                .resizable("branch-files"),
                0.45,
            )
            .resizable("branch-log"),
        );
    }
    column(parts).spacing(10.0).padding(8.0)
}

// ─── Stash ──────────────────────────────────────────────────────────────────

fn stash_view(g: &Git) -> Node {
    let free = g.busy.is_none();
    let mut left = vec![row([
        caption(t!("git.stashes_heading").to_string()),
        badge(g.stashes.len().to_string(), Tone::Quiet),
        Node::Fill,
        labelled(t!("git.new_stash").to_string(), "stash:new", "plus", free)
            .button_style(ButtonStyle::Accent)
            .active(g.stash_form),
    ])
    .spacing(6.0)];
    if g.stash_form {
        left.push(
            column([
                input(
                    "stash_message",
                    g.stash_message.clone(),
                    t!("git.stash_message").to_string(),
                )
                .on_submit("stash:push"),
                row([
                    checkbox(
                        "stash_keep_index",
                        t!("git.stash_keep_index").to_string(),
                        g.stash_keep_index,
                    ),
                    checkbox(
                        "stash_staged",
                        t!("git.stash_staged").to_string(),
                        g.stash_staged,
                    ),
                    Node::Fill,
                    button(t!("git.stash_push").to_string(), "stash:push")
                        .button_style(ButtonStyle::Primary)
                        .enabled(free),
                ])
                .spacing(8.0),
            ])
            .spacing(6.0),
        );
    }
    if g.stashes.is_empty() {
        left.push(text(t!("git.no_stash").to_string()).style(TextStyle::Muted));
    } else {
        let mut stashes = list(
            "stashes",
            g.stashes.iter().map(|s| {
                // As the design: its message, then its branch and when.
                item(s.index.to_string(), s.message.clone())
                    .icon("archive")
                    .note(format!("{} · {}", s.branch, state::relative_date(s.time)))
                    .badge(s.index.to_string(), Tone::Quiet)
                    .menu(stash_menu())
            }),
        );
        if let Some(i) = g.stash {
            stashes = stashes.selected(i.to_string());
        }
        left.push(scroll(stashes));
    }
    let right = match g.stash {
        None => column([text(t!("git.pick_a_stash").to_string()).style(TextStyle::Muted)]),
        Some(i) => {
            let head = row([
                text(format!("stash@{{{i}}}")).style(TextStyle::Bold),
                text(t!("git.n_files", n = g.stash_files.len()).to_string())
                    .style(TextStyle::Muted),
                Node::Fill,
                labelled(
                    t!("git.stash_apply").to_string(),
                    "stash:apply",
                    "rotate-ccw",
                    free,
                )
                .button_style(ButtonStyle::Primary),
                labelled(
                    t!("git.stash_pop").to_string(),
                    "stash:pop",
                    "download",
                    free,
                )
                .button_style(ButtonStyle::Accent),
                labelled(
                    t!("git.stash_branch_short").to_string(),
                    "stash:branch_ask",
                    "git-branch-plus",
                    free,
                ),
                labelled(
                    t!("git.stash_drop").to_string(),
                    "confirm:stash:drop",
                    "trash-2",
                    free,
                )
                .button_style(ButtonStyle::Danger),
            ])
            .spacing(6.0);
            let mut top = vec![head];
            if g.ref_dialog.is_none() && g.stash_branch_asked {
                top.push(
                    row([
                        input(
                            "stash_branch",
                            g.stash_branch.clone(),
                            t!("git.stash_branch_name").to_string(),
                        )
                        .on_submit("stash:branch"),
                        button(t!("git.ok").to_string(), "stash:branch")
                            .button_style(ButtonStyle::Primary)
                            .enabled(free),
                    ])
                    .spacing(6.0),
                );
            }
            let mut files = list(
                "stash_files",
                g.stash_files.iter().map(|c| {
                    item(c.path.clone(), name_of(&c.path))
                        .icon("file")
                        .detail(dir_of(&c.path))
                        .badge(c.kind.letter(), tone_of(c.kind))
                }),
            );
            if let Some((_, c)) = g.panel_diff().and_then(|d| d.current()) {
                files = files.selected(c.path.clone());
            }
            top.push(split(scroll(files), diff_part(g), 0.3).resizable("stash-files"));
            column(top).spacing(6.0)
        }
    };
    split(column(left).spacing(6.0), right, LIST_SHARE).resizable("stash")
}

/// The tools, in their dialog (from "More").
pub fn tools_dialog(g: &Git) -> Node {
    crate::ui::tool_parts(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_diff_of_the_working_tree_names_its_file_for_its_problems() {
        let change = Change {
            path: "src/a.ts".into(),
            from: None,
            kind: Kind::Modified,
        };
        let mut g = Git::new();
        g.repo = Some("/repo".into());
        g.tab = crate::state::Tab::Commit;
        let shown = |g: &mut Git, source: Source| {
            g.panel_diffs.insert(
                crate::state::Tab::Commit,
                crate::state::PanelDiff {
                    files: vec![(source, change.clone())],
                    index: 0,
                    options: Default::default(),
                    patch: String::new(),
                    label: String::new(),
                },
            );
            serde_json::to_string(&diff_part(g)).unwrap()
        };
        assert!(shown(&mut g, Source::Unstaged).contains("\"file\":\"/repo/src/a.ts\""));
        // A commit's diff: its right side is not the file now.
        assert!(!shown(&mut g, Source::Commit("abc".into())).contains("\"file\""));
    }

    #[test]
    fn a_file_is_staged_or_unstaged_from_its_menu() {
        let change = Change {
            path: "a.ts".into(),
            from: None,
            kind: Kind::Modified,
        };
        let actions = |check| -> Vec<String> {
            file_menu(&change, check)
                .into_iter()
                .map(|m| m.action)
                .collect()
        };
        assert!(actions(Check::Off).contains(&"file:stage".to_string()));
        assert!(!actions(Check::Off).contains(&"file:unstage".to_string()));
        assert!(actions(Check::On).contains(&"file:unstage".to_string()));
        assert!(!actions(Check::On).contains(&"file:stage".to_string()));
        let both = actions(Check::Mixed);
        assert!(
            both.contains(&"file:stage".to_string()) && both.contains(&"file:unstage".to_string())
        );
    }
}
