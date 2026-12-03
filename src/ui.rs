//! The Git panel as nodes the editor draws.

use ardoise_plugin::ui::{
    button, card, checkbox, column, editor, help, input, item, list, row, scroll, select,
    separator, text, ButtonStyle, Node, TextStyle,
};

use crate::git::history::{PlanAction, SearchMode};
use crate::git::tools::PushTags;
use crate::state::{self, Dialog, Git, RefDialog, Settings, Tool};

type Label = fn() -> String;

pub const PULL_MODES: [(&str, Label); 3] = [
    ("merge", || t!("git.pull_merge").to_string()),
    ("rebase", || t!("git.pull_rebase").to_string()),
    ("ff-only", || t!("git.pull_ff_only").to_string()),
];

pub const MERGE_MODES: [(&str, Label); 4] = [
    ("default", || t!("git.merge_default").to_string()),
    ("no-ff", || t!("git.merge_no_ff").to_string()),
    ("ff-only", || t!("git.merge_ff_only").to_string()),
    ("squash", || t!("git.merge_squash").to_string()),
];

pub fn search_modes() -> Vec<(SearchMode, String)> {
    vec![
        (SearchMode::Any, t!("git.search_any").to_string()),
        (SearchMode::Message, t!("git.search_message").to_string()),
        (SearchMode::Author, t!("git.search_author").to_string()),
        (SearchMode::Content, t!("git.search_content").to_string()),
        (SearchMode::File, t!("git.search_file").to_string()),
        (SearchMode::Since, t!("git.search_since").to_string()),
    ]
}

pub fn reset_modes() -> Vec<(&'static str, String)> {
    vec![
        ("soft", t!("git.reset_text_soft").to_string()),
        ("mixed", t!("git.reset_text_mixed").to_string()),
        ("hard", t!("git.reset_text_hard").to_string()),
    ]
}

pub fn plan_actions() -> Vec<(PlanAction, String)> {
    vec![
        (PlanAction::Pick, t!("git.plan_pick").to_string()),
        (PlanAction::Reword, t!("git.plan_reword").to_string()),
        (PlanAction::Edit, t!("git.plan_edit").to_string()),
        (PlanAction::Squash, t!("git.plan_squash").to_string()),
        (PlanAction::Fixup, t!("git.plan_fixup").to_string()),
        (PlanAction::Drop, t!("git.plan_drop").to_string()),
    ]
}

pub fn push_tags() -> Vec<(PushTags, String)> {
    vec![
        (PushTags::None, t!("git.push_tags_none").to_string()),
        (PushTags::Current, t!("git.push_tags_current").to_string()),
        (PushTags::All, t!("git.push_tags_all").to_string()),
    ]
}

pub fn all_branches() -> String {
    t!("git.all_branches").to_string()
}

fn label_of<T: PartialEq>(options: &[(T, String)], value: &T) -> Option<String> {
    options
        .iter()
        .find(|(v, _)| v == value)
        .map(|(_, l)| l.clone())
}

fn tool_button(label: impl Into<String>, action: &str, enabled: bool) -> Node {
    button(label, action)
        .button_style(ButtonStyle::Ghost)
        .enabled(enabled)
}

/// A button that asks to be clicked twice: the second click is told.
fn armed_button(g: &Git, label: String, action: &str, enabled: bool) -> Node {
    if g.armed.as_deref() == Some(action) {
        button(t!("git.branch_confirm").to_string(), action)
            .button_style(ButtonStyle::Danger)
            .enabled(enabled)
    } else {
        tool_button(label, action, enabled)
    }
}

pub(crate) fn no_repository(g: &Git) -> Node {
    let init = match &g.init_dir {
        Some(dir) => t!("git.init_in", dir = dir.display().to_string()).to_string(),
        None => t!("git.init").to_string(),
    };
    let free = g.busy.is_none();
    column([
        text(t!("git.no_repo").to_string()).style(TextStyle::Muted),
        button(init, "init").enabled(free && g.init_dir.is_some()),
        separator(),
        text(t!("git.clone_action").to_string()).style(TextStyle::Bold),
        input(
            "clone_url",
            g.clone_url.clone(),
            t!("git.clone_url").to_string(),
        ),
        input(
            "clone_dest",
            g.clone_dest.clone(),
            t!("git.clone_dest").to_string(),
        ),
        button(t!("git.clone").to_string(), "clone:run")
            .button_style(ButtonStyle::Primary)
            .enabled(free && !g.clone_url.trim().is_empty()),
    ])
    .spacing(8.0)
}

/// The filters of the history: author, dates, path, first parent, merges.
pub(crate) fn filters_part(g: &Git) -> Node {
    let mut parts = Vec::new();
    let f = &g.filter;
    // What the search looks at: everything (message, author, hash) or one.
    let modes = search_modes();
    parts.push(
        row([
            text(t!("git.search_in").to_string()).style(TextStyle::Muted),
            select(
                "search_mode",
                modes.iter().map(|(_, l)| l.clone()),
                modes
                    .iter()
                    .find(|(m, _)| *m == g.search_mode)
                    .map(|(_, l)| l.clone()),
            ),
        ])
        .spacing(6.0),
    );
    parts.push(
        row([
            input(
                "filter_author",
                f.author.clone(),
                t!("git.filter_author").to_string(),
            )
            .on_submit("filter:apply"),
            input(
                "filter_since",
                f.since.clone(),
                t!("git.filter_since").to_string(),
            )
            .on_submit("filter:apply"),
            input(
                "filter_until",
                f.until.clone(),
                t!("git.filter_until").to_string(),
            )
            .on_submit("filter:apply"),
            input(
                "filter_path",
                f.path.clone(),
                t!("git.filter_path").to_string(),
            )
            .on_submit("filter:apply"),
        ])
        .spacing(6.0),
    );
    let mut line = vec![
        checkbox(
            "filter_first_parent",
            t!("git.filter_first_parent").to_string(),
            f.first_parent,
        ),
        checkbox(
            "filter_no_merges",
            t!("git.filter_no_merges").to_string(),
            f.no_merges,
        ),
        tool_button(t!("git.filter_apply").to_string(), "filter:apply", true),
        tool_button(t!("git.filter_clear").to_string(), "filter:clear", true),
    ];
    if let Some((path, first, last)) = &f.lines {
        let lines = format!("{path}:{first}-{last}");
        line.push(
            text(t!("git.lines_history_of", lines = lines.as_str()).to_string())
                .style(TextStyle::Bold),
        );
    }
    parts.push(row(line).spacing(8.0));
    column(parts).spacing(6.0)
}

pub(crate) fn log_dialog(g: &Git, dialog: &Dialog, sha: &str) -> Node {
    let short = &sha[..sha.len().min(8)];
    let field = match dialog {
        Dialog::Branch => column([
            text(t!("git.name_branch_title", sha = short).to_string()).style(TextStyle::Bold),
            input(
                "dialog_text",
                g.dialog_text.clone(),
                t!("git.new_branch_name").to_string(),
            )
            .on_submit("dialog:ok"),
        ]),
        Dialog::Tag => column([
            text(t!("git.name_tag_title", sha = short).to_string()).style(TextStyle::Bold),
            editor("dialog_text", g.dialog_text.clone(), "")
                .placeholder(t!("git.tag_with_message").to_string())
                .height(70.0),
        ]),
        Dialog::Reword | Dialog::Squash | Dialog::Extract => {
            let title = match dialog {
                Dialog::Reword => t!("git.reword_title"),
                Dialog::Squash => t!("git.squash_title"),
                _ => t!("git.extract_message"),
            };
            let mut nodes = vec![
                text(title.to_string()).style(TextStyle::Bold),
                text(t!("git.rewrite_text").to_string()).style(TextStyle::Muted),
            ];
            if g.pushed {
                nodes.push(text(t!("git.pushed_warning").to_string()).style(TextStyle::Error));
            }
            nodes.push(editor("dialog_text", g.dialog_text.clone(), "").height(110.0));
            column(nodes)
        }
        Dialog::Reset => {
            let modes = reset_modes();
            let shown = modes
                .iter()
                .find(|(m, _)| *m == g.reset_mode)
                .map(|(_, l)| l.clone());
            column([
                text(t!("git.reset_title", sha = short).to_string()).style(TextStyle::Bold),
                select("reset_mode", modes.iter().map(|(_, l)| l.clone()), shown),
            ])
        }
    };
    column([
        field.spacing(4.0),
        row([
            button(t!("git.ok").to_string(), "dialog:ok")
                .button_style(ButtonStyle::Primary)
                .enabled(g.busy.is_none()),
            button(t!("git.cancel").to_string(), "dialog:cancel"),
        ])
        .spacing(6.0),
    ])
    .spacing(6.0)
}

pub(crate) fn rebase_plan(plan: &[crate::git::history::PlanItem], free: bool) -> Node {
    let actions = plan_actions();
    let mut rows = vec![text(t!("git.rebase_help").to_string()).style(TextStyle::Muted)];
    for (i, item) in plan.iter().enumerate() {
        let mut line = vec![
            tool_button("↑", &format!("plan_up:{i}"), i > 0),
            tool_button("↓", &format!("plan_down:{i}"), i + 1 < plan.len()),
            select(
                format!("plan_action:{i}"),
                actions.iter().map(|(_, l)| l.clone()),
                label_of(&actions, &item.action),
            ),
            text(item.sha[..item.sha.len().min(8)].to_string()).style(TextStyle::Mono),
        ];
        if item.action == PlanAction::Reword {
            line.push(input(format!("plan_subject:{i}"), item.message.clone(), ""));
        } else {
            line.push(text(item.subject.clone()));
        }
        rows.push(row(line).spacing(4.0));
    }
    rows.push(
        row([
            button(t!("git.rebase_start").to_string(), "plan:run")
                .button_style(ButtonStyle::Primary)
                .enabled(free),
            button(t!("git.cancel").to_string(), "plan:cancel"),
        ])
        .spacing(6.0),
    );
    scroll(column(rows).spacing(4.0))
}

/// The form of a new branch, a new name, a new tag.
pub(crate) fn ref_dialog_part(g: &Git, dialog: &RefDialog) -> Node {
    let free = g.busy.is_none();
    let title = match dialog {
        RefDialog::Create => match &g.reference {
            Some(r) => t!(
                "git.new_branch_from",
                from = r.split_once(':').map_or(r.as_str(), |x| x.1)
            )
            .to_string(),
            None => t!("git.new_branch_here").to_string(),
        },
        RefDialog::Rename => t!("git.rename").to_string(),
        RefDialog::Tag => t!("git.new_tag_name").to_string(),
    };
    let mut fields = vec![
        text(title).style(TextStyle::Bold),
        input(
            "ref_name",
            g.ref_name.clone(),
            t!("git.new_branch_name").to_string(),
        )
        .on_submit("ref_dialog:ok"),
    ];
    if *dialog == RefDialog::Tag {
        fields.push(input(
            "tag_message",
            g.tag_message.clone(),
            t!("git.new_tag_message").to_string(),
        ));
    }
    fields.push(
        row([
            button(t!("git.ok").to_string(), "ref_dialog:ok")
                .button_style(ButtonStyle::Primary)
                .enabled(free),
            button(t!("git.cancel").to_string(), "ref_dialog:cancel"),
        ])
        .spacing(6.0),
    );
    column(fields).spacing(4.0)
}

/// The worktrees: open one, make one, remove one.
fn worktree_parts(g: &Git, free: bool, parts: &mut Vec<Node>) {
    parts.push(text(t!("git.worktrees").to_string()).style(TextStyle::Heading));
    parts.push(list(
        "worktrees",
        g.worktrees.iter().map(|w| {
            item(w.path.display().to_string(), w.path.display().to_string())
                .detail(w.branch.clone())
        }),
    ));
    // Neither the main one nor the one on show can be removed.
    for w in g.worktrees.iter().skip(1) {
        if g.repo.as_ref() == Some(&w.path) {
            continue;
        }
        let path = w.path.display().to_string();
        let mut line = vec![
            text(path.clone()).style(TextStyle::Mono),
            armed_button(
                g,
                t!("git.worktree_remove").to_string(),
                &format!("confirm:worktree:rm:{path}"),
                free,
            ),
        ];
        if g.worktree_kept.as_ref() == Some(&w.path) {
            line.push(armed_button(
                g,
                t!("git.worktree_force").to_string(),
                &format!("confirm:worktree:force:{path}"),
                free,
            ));
        }
        parts.push(row(line).spacing(6.0));
    }
    parts.push(
        row([
            input(
                "worktree_folder",
                g.worktree_folder.clone(),
                t!("git.worktree_folder").to_string(),
            ),
            input(
                "worktree_branch",
                g.worktree_branch.clone(),
                t!("git.new_branch_name").to_string(),
            ),
            checkbox(
                "worktree_new",
                t!("git.worktree_new").to_string(),
                g.worktree_new,
            ),
            tool_button(t!("git.worktree_add").to_string(), "worktree:add", free),
        ])
        .spacing(6.0),
    );
}

fn bisect_parts(g: &Git, free: bool, parts: &mut Vec<Node>) {
    parts.push(text(t!("git.bisect_help").to_string()).style(TextStyle::Muted));
    let Some(bisect) = &g.bisect else {
        parts.extend([
            input(
                "bisect_good",
                g.bisect_good.clone(),
                t!("git.bisect_good_rev").to_string(),
            ),
            input(
                "bisect_bad",
                g.bisect_bad.clone(),
                t!("git.bisect_bad_rev").to_string(),
            ),
            button(t!("git.bisect_start").to_string(), "bisect:start")
                .button_style(ButtonStyle::Primary)
                .enabled(free && !g.bisect_good.trim().is_empty()),
        ]);
        return;
    };
    match &bisect.found {
        Some(sha) => {
            parts.push(
                text(t!("git.bisect_found", sha = &sha[..sha.len().min(10)]).to_string())
                    .style(TextStyle::Bold),
            );
        }
        None => {
            parts.push(
                text(t!("git.bisect_try", commit = bisect.current.as_str()).to_string())
                    .style(TextStyle::Bold),
            );
        }
    }
    if !bisect.said.is_empty() {
        parts.push(text(bisect.said.clone()).style(TextStyle::Mono));
    }
    let on = free && bisect.found.is_none();
    parts.push(
        row([
            tool_button(t!("git.bisect_good").to_string(), "bisect:good", on),
            tool_button(t!("git.bisect_bad").to_string(), "bisect:bad", on),
            tool_button(t!("git.bisect_skip").to_string(), "bisect:skip", on),
            tool_button(t!("git.bisect_stop").to_string(), "bisect:stop", free),
        ])
        .spacing(6.0),
    );
}

fn identity_parts(g: &Git, free: bool, parts: &mut Vec<Node>) {
    let who = &g.identity;
    let now = if who.name.is_empty() && who.email.is_empty() {
        t!("git.identity_none").to_string()
    } else {
        format!("{} <{}>", who.name, who.email)
    };
    parts.push(text(now).style(TextStyle::Bold));
    parts.push(
        text(if who.own {
            t!("git.identity_own").to_string()
        } else {
            t!("git.identity_global").to_string()
        })
        .style(TextStyle::Muted),
    );
    parts.extend([
        input(
            "identity_name",
            g.identity_name.clone(),
            t!("git.identity_name").to_string(),
        ),
        input(
            "identity_email",
            g.identity_email.clone(),
            t!("git.identity_email").to_string(),
        ),
        row([
            tool_button(t!("git.identity_save").to_string(), "identity:save", free),
            tool_button(
                t!("git.identity_clear").to_string(),
                "identity:clear",
                free && who.own,
            ),
        ])
        .spacing(6.0),
        separator(),
        text(t!("git.signing").to_string()).style(TextStyle::Heading),
        row([
            input(
                "identity_key",
                g.identity_key.clone(),
                t!("git.signing_key").to_string(),
            ),
            tool_button(t!("git.signing_key_save").to_string(), "identity:key", free),
        ])
        .spacing(6.0),
        checkbox(
            "identity_sign_all",
            t!("git.sign_all").to_string(),
            who.sign_all,
        ),
    ]);
}

/// The tool of a file: its name, a branch to compare it with or take it
/// from, its history.
fn file_tool(g: &Git, file: &std::path::Path, branches: Vec<String>, free: bool) -> Vec<Node> {
    // Its name in bold, its folder in the repository beside it.
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let inside = g
        .repo
        .as_deref()
        .and_then(|r| file.strip_prefix(r).ok())
        .unwrap_or(file);
    let dir = inside
        .parent()
        .map(|d| d.display().to_string())
        .filter(|d| !d.is_empty())
        .map(|d| format!("{d}/"))
        .unwrap_or_default();
    // A folder, or the whole project: compared and taken whole.
    let folder = file.is_dir();
    // A branch or a tag to pick, or any commit to type.
    let mut revs = branches;
    revs.extend(g.refs.tags.iter().cloned());
    let rev = g.file_rev.trim();
    let picked = revs.iter().find(|r| *r == rev).cloned();
    let chosen = !rev.is_empty();
    let take = if g.armed.as_deref() == Some("confirm:rev:get") {
        button(t!("git.branch_confirm").to_string(), "confirm:rev:get")
            .icon("archive-restore")
            .with_label()
            .button_style(ButtonStyle::Danger)
    } else {
        button(t!("git.file_take").to_string(), "confirm:rev:get")
            .icon("archive-restore")
            .with_label()
    };
    let history =
        |label: String, action: &str, picto: &str| button(label, action).icon(picto).with_label();
    vec![
        row([
            text(name)
                .style(TextStyle::Bold)
                .icon(if folder { "folder" } else { "file-code" }),
            text(dir).style(TextStyle::Muted),
        ])
        .spacing(6.0),
        separator(),
        text(t!("git.file_compare_with").to_string()).style(TextStyle::Caption),
        row([
            select("file_rev_pick", revs, picked.clone())
                .placeholder(t!("git.file_rev_pick").to_string())
                .width(240.0),
            // Typed only: a branch picked is not said twice.
            input(
                "file_rev",
                if picked.is_some() {
                    String::new()
                } else {
                    g.file_rev.clone()
                },
                t!("git.file_rev_typed").to_string(),
            )
            .icon("hash")
            .on_submit("rev:compare"),
        ])
        .spacing(8.0),
        text(if folder {
            t!("git.folder_compare_hint").to_string()
        } else {
            t!("git.file_compare_hint").to_string()
        })
        .style(TextStyle::Muted),
        row([
            button(t!("git.file_compare_button").to_string(), "rev:compare")
                .icon("git-compare")
                .with_label()
                .button_style(ButtonStyle::Primary)
                .enabled(free && chosen),
            take.enabled(free && chosen),
        ])
        .spacing(8.0),
        separator(),
        text(t!("git.file_history_caption").to_string()).style(TextStyle::Caption),
        if folder {
            row([history(
                t!("git.folder_history").to_string(),
                "rev:history",
                "history",
            )])
        } else {
            row([
                history(t!("git.file_history").to_string(), "rev:history", "history"),
                history(
                    t!("git.file_history_selection").to_string(),
                    "rev:lines",
                    "text-cursor-input",
                ),
                history(t!("git.blame_short").to_string(), "rev:blame", "user"),
            ])
        }
        .spacing(8.0),
    ]
}

/// The tool picked, in the dialog of the tools (its title says which).
pub(crate) fn tool_parts(g: &Git) -> Node {
    let free = g.busy.is_none();
    let has_repo = g.repo.is_some();
    let mut parts = Vec::new();
    let needs_repo = !matches!(g.tool, Tool::Clone | Tool::Repos);
    if needs_repo && !has_repo {
        parts.push(text(t!("git.no_repo").to_string()).style(TextStyle::Muted));
        return column(parts).spacing(6.0);
    }
    let branches: Vec<String> = g.refs.branches.iter().map(|b| b.name.clone()).collect();
    match g.tool {
        Tool::File => match g.file_target.as_ref().or(g.current_file.as_ref()) {
            None => parts.push(text(t!("git.tool_file_none").to_string()).style(TextStyle::Muted)),
            Some(file) => parts.extend(file_tool(g, file, branches, free)),
        },
        Tool::Push => {
            let tags = push_tags();
            parts.extend([
                text(t!("git.push_title", source = g.push.source.as_str()).to_string())
                    .style(TextStyle::Bold),
                row([
                    select(
                        "push_remote",
                        g.remotes.iter().map(|r| r.name.clone()),
                        Some(g.push.remote.clone()),
                    ),
                    input(
                        "push_target",
                        g.push.target.clone(),
                        t!("git.push_target").to_string(),
                    ),
                    checkbox(
                        "push_upstream",
                        t!("git.push_set_upstream").to_string(),
                        g.push.set_upstream,
                    ),
                    text(t!("git.push_tags").to_string()),
                    select(
                        "push_tags",
                        tags.iter().map(|(_, l)| l.clone()),
                        label_of(&tags, &g.push.tags),
                    ),
                ])
                .spacing(6.0),
                row([
                    button(t!("git.push").to_string(), "push:run")
                        .button_style(ButtonStyle::Primary)
                        .enabled(free),
                    armed_button(
                        g,
                        t!("git.force_push").to_string(),
                        "confirm:push:force",
                        free,
                    ),
                ])
                .spacing(6.0),
            ]);
            if g.outgoing.is_empty() {
                parts.push(text(t!("git.push_nothing").to_string()).style(TextStyle::Muted));
            } else {
                let commits: Vec<Node> = g
                    .outgoing
                    .iter()
                    .map(|c| {
                        text(format!("{}  {}", &c.sha[..c.sha.len().min(8)], c.subject))
                            .style(TextStyle::Mono)
                    })
                    .collect();
                parts.push(scroll(column(commits)).height(120.0));
            }
            if g.armed.as_deref() == Some("rejected") {
                parts.push(
                    row([
                        text(t!("git.rejected_title").to_string()).style(TextStyle::Error),
                        tool_button(t!("git.rejected_merge").to_string(), "push:merge", free),
                        tool_button(t!("git.rejected_rebase").to_string(), "push:rebase", free),
                    ])
                    .spacing(6.0),
                );
            }
        }
        Tool::Remotes => {
            if g.remotes.is_empty() {
                parts.push(text(t!("git.no_remote").to_string()).style(TextStyle::Muted));
            }
            let mut remotes = list(
                "remotes",
                g.remotes
                    .iter()
                    .map(|r| item(r.name.clone(), r.name.clone()).detail(r.url.clone())),
            );
            if let Some(r) = &g.remote_edit {
                remotes = remotes.selected(r.clone());
            }
            parts.push(remotes);
            let mut fields = vec![
                input(
                    "remote_name",
                    g.remote_name.clone(),
                    t!("git.remote_name").to_string(),
                ),
                input(
                    "remote_url",
                    g.remote_url.clone(),
                    t!("git.remote_url").to_string(),
                ),
            ];
            if g.remote_edit.is_some() {
                fields.extend([
                    button(t!("git.remote_save").to_string(), "remote:save")
                        .button_style(ButtonStyle::Primary)
                        .enabled(free),
                    armed_button(
                        g,
                        t!("git.delete").to_string(),
                        "confirm:remote:remove",
                        free,
                    ),
                    tool_button(t!("git.remote_add").to_string(), "remote:new", true),
                ]);
            } else {
                fields.push(
                    button(t!("git.remote_add").to_string(), "remote:save")
                        .button_style(ButtonStyle::Primary)
                        .enabled(free),
                );
            }
            parts.push(row(fields).spacing(6.0));
        }
        Tool::Patch => {
            parts.extend([
                row([
                    tool_button(t!("git.patch_local").to_string(), "patch:local", free),
                    tool_button(
                        t!("git.patch_of_commits").to_string(),
                        "patch:commits",
                        free && !g.selected.is_empty(),
                    ),
                    tool_button(
                        t!("git.patch_save").to_string(),
                        "patch:save",
                        !g.patch.is_empty(),
                    ),
                    tool_button(
                        t!("git.patch_copy").to_string(),
                        "patch:copy",
                        !g.patch.is_empty(),
                    ),
                ])
                .spacing(4.0),
                editor("patch_text", g.patch.clone(), "diff")
                    .placeholder(t!("git.patch_paste").to_string())
                    .height(200.0),
                row([
                    text(t!("git.patch_apply").to_string()),
                    tool_button(
                        t!("git.patch_from_text").to_string(),
                        "patch:apply",
                        free && !g.patch.trim().is_empty(),
                    ),
                    tool_button(
                        t!("git.patch_from_file").to_string(),
                        "patch:apply_file",
                        free,
                    ),
                ])
                .spacing(4.0),
            ]);
        }
        Tool::Merge => {
            let mode = match g.merge.mode {
                crate::git::MergeMode::NoFastForward => "no-ff",
                crate::git::MergeMode::FastForwardOnly => "ff-only",
                crate::git::MergeMode::Squash => "squash",
                crate::git::MergeMode::Default => "default",
            };
            parts.extend([
                row([
                    select(
                        "merge_branch",
                        branches.clone(),
                        (!g.merge_branch.is_empty()).then(|| g.merge_branch.clone()),
                    )
                    .placeholder(t!("git.branch_pick").to_string()),
                    select(
                        "merge_mode",
                        MERGE_MODES.iter().map(|(_, l)| l()),
                        MERGE_MODES
                            .iter()
                            .find(|(m, _)| *m == mode)
                            .map(|(_, l)| l()),
                    ),
                ])
                .spacing(6.0),
                row([
                    checkbox(
                        "merge_no_commit",
                        t!("git.merge_no_commit").to_string(),
                        g.merge.no_commit,
                    ),
                    checkbox(
                        "merge_no_verify",
                        t!("git.no_verify").to_string(),
                        g.merge.no_verify,
                    ),
                    checkbox(
                        "merge_unrelated",
                        t!("git.merge_unrelated").to_string(),
                        g.merge.allow_unrelated,
                    ),
                ])
                .spacing(8.0),
                input(
                    "merge_message",
                    g.merge.message.clone(),
                    t!("git.merge_message").to_string(),
                ),
                button(t!("git.merge").to_string(), "merge:run")
                    .button_style(ButtonStyle::Primary)
                    .enabled(free && !g.merge_branch.is_empty()),
            ]);
        }
        Tool::Rebase => {
            let o = &g.rebase;
            parts.extend([
                row([
                    select(
                        "rebase_branch",
                        branches,
                        (!g.rebase_branch.is_empty()).then(|| g.rebase_branch.clone()),
                    )
                    .placeholder(t!("git.branch_pick").to_string()),
                    input(
                        "rebase_onto",
                        o.onto.clone(),
                        t!("git.rebase_onto_field").to_string(),
                    ),
                ])
                .spacing(6.0),
                row([
                    checkbox(
                        "rebase_merges",
                        t!("git.rebase_merges").to_string(),
                        o.rebase_merges,
                    ),
                    checkbox(
                        "rebase_keep_empty",
                        t!("git.rebase_keep_empty").to_string(),
                        o.keep_empty,
                    ),
                    checkbox("rebase_root", t!("git.rebase_root").to_string(), o.root),
                    checkbox(
                        "rebase_update_refs",
                        t!("git.rebase_update_refs").to_string(),
                        o.update_refs,
                    ),
                    checkbox(
                        "rebase_autosquash",
                        t!("git.rebase_autosquash").to_string(),
                        o.autosquash,
                    ),
                ])
                .spacing(8.0),
                button(t!("git.rebase_start").to_string(), "rebase:run")
                    .button_style(ButtonStyle::Primary)
                    .enabled(free && (!g.rebase_branch.is_empty() || o.root)),
            ]);
        }
        Tool::Clean => {
            parts.push(
                row([
                    checkbox(
                        "clean_ignored",
                        t!("git.clean_ignored").to_string(),
                        g.clean_ignored,
                    ),
                    tool_button(t!("git.clean_action").to_string(), "clean:preview", free),
                ])
                .spacing(6.0),
            );
            if !g.clean.is_empty() {
                parts.push(text(t!("git.clean_text", n = g.clean.len()).to_string()));
                let shown: Vec<Node> = g
                    .clean
                    .iter()
                    .take(50)
                    .map(|f| text(f.clone()).style(TextStyle::Mono))
                    .collect();
                parts.push(scroll(column(shown)).height(140.0));
                if g.clean.len() > 50 {
                    parts.push(text(
                        t!("git.clean_more", n = g.clean.len() - 50).to_string(),
                    ));
                }
                parts.push(armed_button(
                    g,
                    t!("git.clean_run").to_string(),
                    "confirm:clean:run",
                    free,
                ));
            }
        }
        Tool::Trees => {
            parts.push(
                row([
                    text(t!("git.submodules").to_string()).style(TextStyle::Heading),
                    tool_button(
                        t!("git.submodules_update").to_string(),
                        "trees:update",
                        free,
                    ),
                ])
                .spacing(6.0),
            );
            if g.submodules.is_empty() {
                parts.push(text(t!("git.no_submodules").to_string()).style(TextStyle::Muted));
            }
            for s in &g.submodules {
                let state = match s.state {
                    '-' => t!("git.submodule_missing").to_string(),
                    '+' => t!("git.submodule_moved").to_string(),
                    'U' => t!("git.submodule_conflict").to_string(),
                    _ => String::new(),
                };
                parts.push(
                    text(format!(
                        "{}  {}  {state}",
                        s.path,
                        &s.sha[..s.sha.len().min(8)]
                    ))
                    .style(TextStyle::Mono),
                );
            }
            parts.push(
                row([
                    input(
                        "submodule_url",
                        g.submodule_url.clone(),
                        t!("git.clone_url").to_string(),
                    ),
                    input(
                        "submodule_path",
                        g.submodule_path.clone(),
                        t!("git.submodule_path").to_string(),
                    ),
                    tool_button(t!("git.submodule_add").to_string(), "submodule:add", free),
                ])
                .spacing(6.0),
            );
            worktree_parts(g, free, &mut parts);
        }
        Tool::Bisect => bisect_parts(g, free, &mut parts),
        Tool::Identity => identity_parts(g, free, &mut parts),
        Tool::Clone => {
            parts.extend([
                input(
                    "clone_url",
                    g.clone_url.clone(),
                    t!("git.clone_url").to_string(),
                ),
                input(
                    "clone_dest",
                    g.clone_dest.clone(),
                    t!("git.clone_dest").to_string(),
                ),
                button(t!("git.clone").to_string(), "clone:run")
                    .button_style(ButtonStyle::Primary)
                    .enabled(free),
            ]);
        }
        Tool::Repos => {
            if g.repos.is_empty() {
                parts.push(text(t!("git.no_repos").to_string()).style(TextStyle::Muted));
            } else {
                parts.push(
                    row([
                        tool_button(t!("git.fetch").to_string(), "repos:fetch", free),
                        tool_button(t!("git.pull").to_string(), "repos:pull", free),
                        tool_button(t!("git.push").to_string(), "repos:push", free),
                    ])
                    .spacing(4.0),
                );
                let mut repos = list(
                    "repos",
                    g.repos.iter().map(|r| {
                        let name = r
                            .root
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        item(r.root.display().to_string(), name).detail(format!(
                            "{} · {}",
                            state::branch_label(&r.branch, r.ahead, r.behind),
                            t!("git.repo_changes", n = r.changes)
                        ))
                    }),
                );
                if let Some(repo) = &g.repo {
                    repos = repos.selected(repo.display().to_string());
                }
                parts.push(repos);
            }
        }
    }
    column(parts).spacing(6.0)
}

/// Preferences › Plugins › Git.
pub fn settings(s: &Settings) -> Node {
    let pull = PULL_MODES
        .iter()
        .find(|(m, _)| *m == s.pull_mode)
        .map(|(_, l)| l());
    let merge = MERGE_MODES
        .iter()
        .find(|(m, _)| *m == s.merge_mode)
        .map(|(_, l)| l());
    // A title with its “?”.
    let field = |title: String, hint: String| {
        row([
            text(title.clone()).style(TextStyle::Bold),
            help(title, hint),
        ])
        .spacing(8.0)
    };
    card([
        field(
            t!("git.settings_pull").to_string(),
            t!("git.settings_pull_hint").to_string(),
        ),
        select("pull_mode", PULL_MODES.iter().map(|(_, l)| l()), pull),
        field(
            t!("git.settings_merge").to_string(),
            t!("git.settings_merge_hint").to_string(),
        ),
        select("merge_mode", MERGE_MODES.iter().map(|(_, l)| l()), merge),
        field(
            t!("git.settings_auto_fetch").to_string(),
            t!("git.settings_auto_fetch_hint").to_string(),
        ),
        input("auto_fetch", s.auto_fetch_minutes.to_string(), "0"),
        field(
            t!("git.settings_prune").to_string(),
            t!("git.settings_prune_hint").to_string(),
        ),
        checkbox(
            "fetch_prune",
            t!("git.settings_on").to_string(),
            s.fetch_prune,
        ),
        field(
            t!("git.settings_autostash").to_string(),
            t!("git.settings_autostash_hint").to_string(),
        ),
        checkbox(
            "pull_autostash",
            t!("git.settings_on").to_string(),
            s.pull_autostash,
        ),
        field(
            t!("git.settings_sign").to_string(),
            t!("git.settings_sign_hint").to_string(),
        ),
        checkbox(
            "sign_commits",
            t!("git.settings_on").to_string(),
            s.sign_commits,
        ),
    ])
    .spacing(10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_say_what_they_are_in_a_bubble_not_under_the_field() {
        let page = serde_json::to_string(&settings(&Settings::default())).unwrap();
        // Six titles, each with its “?”.
        assert_eq!(page.matches("\"type\":\"help\"").count(), 6);
        assert!(page.contains("auto_fetch") && page.contains("pull_mode"));
    }

    /// The `enabled` of the button with this action, in a drawn panel.
    fn enabled_of(node: &Node, action: &str) -> Option<bool> {
        let json = serde_json::to_value(node).unwrap();
        fn find(v: &serde_json::Value, action: &str) -> Option<bool> {
            if v["action"] == action {
                return Some(v.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true));
            }
            match v {
                serde_json::Value::Object(m) => m.values().find_map(|c| find(c, action)),
                serde_json::Value::Array(a) => a.iter().find_map(|c| find(c, action)),
                _ => None,
            }
        }
        find(&json, action)
    }

    #[test]
    fn the_tool_of_a_file_offers_the_branches_and_tags_to_compare_with() {
        let mut g = Git::new();
        g.repo = Some("/repo".into());
        g.tool = crate::state::Tool::File;
        g.current_file = Some("/repo/src/a.rs".into());
        g.refs.branches = ["main", "origin/dev"]
            .iter()
            .map(|n| crate::git::history::Branch {
                name: n.to_string(),
                sha: String::new(),
                upstream: None,
                current: false,
                remote: n.contains('/'),
                ahead: 0,
                behind: 0,
            })
            .collect();
        g.refs.tags = vec!["v1.0".into()];
        let drawn = serde_json::to_value(tool_parts(&g)).unwrap().to_string();
        assert!(drawn.contains("file_rev_pick"));
        assert!(drawn.contains("\"origin/dev\"") && drawn.contains("\"v1.0\""));
        assert!(drawn.contains("rev:compare"));
    }

    #[test]
    fn the_tool_on_a_folder_compares_it_whole_and_offers_its_history() {
        let folder = std::env::temp_dir();
        let mut g = Git::new();
        g.repo = Some("/repo".into());
        g.tool = crate::state::Tool::File;
        g.current_file = Some("/repo/src/a.rs".into());
        g.file_target = Some(folder);
        g.file_rev = "main".into();
        let drawn = serde_json::to_value(tool_parts(&g)).unwrap().to_string();
        assert!(drawn.contains("\"folder\"") && drawn.contains("rev:compare"));
        assert!(drawn.contains("rev:history"));
        assert!(!drawn.contains("rev:blame") && !drawn.contains("rev:lines"));
    }

    #[test]
    fn the_lists_of_changes_leave_room_for_the_message_under_them() {
        // A height of their own would push the commit buttons out of a low
        // panel: they take what is left.
        let mut g = Git::new();
        g.repo = Some("/repo".into());
        g.status = Some(crate::git::Status {
            unstaged: vec![crate::git::Change {
                path: "src/a.rs".into(),
                from: None,
                kind: crate::git::Kind::Modified,
            }],
            ..Default::default()
        });
        let drawn = serde_json::to_string(&crate::view::panel(&g)).unwrap();
        assert!(drawn.contains("\"files\"") && drawn.contains("commit_push"));
        assert!(!drawn.contains(
            "\"type\":\"scroll\",\"child\":{\"type\":\"tree\",\"id\":\"files\"},\"height\""
        ));
    }

    #[test]
    fn outside_of_a_repository_the_tabs_are_off_and_the_panel_offers_init_and_clone() {
        let mut g = Git::new();
        g.searched = true;
        let page = crate::view::panel(&g);
        for tab in ["tab:commit", "tab:stash", "tab:log", "tab:branches"] {
            assert_eq!(enabled_of(&page, tab), Some(false), "{tab}");
        }
        // Cloning does not need a repository: its form is right there, and
        // its button waits for an address.
        let drawn = serde_json::to_string(&crate::view::panel(&g)).unwrap();
        assert!(drawn.contains("clone_url") && drawn.contains("clone:run"));
        assert_eq!(
            enabled_of(&crate::view::panel(&g), "clone:run"),
            Some(false)
        );
        g.clone_url = "https://example.com/a.git".into();
        assert_eq!(enabled_of(&crate::view::panel(&g), "clone:run"), Some(true));
    }

    #[test]
    fn in_a_repository_the_tabs_are_on() {
        let mut g = Git::new();
        g.repo = Some(std::path::PathBuf::from("/repo"));
        let page = crate::view::panel(&g);
        for tab in ["tab:commit", "tab:stash", "tab:log", "tab:branches"] {
            assert_eq!(enabled_of(&page, tab), Some(true), "{tab}");
        }
    }

    #[test]
    fn a_worktree_can_be_removed_but_not_the_main_one_nor_the_one_on_show() {
        use crate::git::tools::Worktree;
        let tree = |path: &str| Worktree {
            path: path.into(),
            branch: "b".into(),
        };
        let mut g = Git::new();
        g.repo = Some("/shown".into());
        g.tool = Tool::Trees;
        g.worktrees = vec![tree("/main"), tree("/shown"), tree("/other")];
        let drawn = serde_json::to_string(&tool_parts(&g)).unwrap();
        assert!(drawn.contains("confirm:worktree:rm:/other"));
        assert!(!drawn.contains("confirm:worktree:rm:/main"));
        assert!(!drawn.contains("confirm:worktree:rm:/shown"));
        // Forcing is offered only after git refused.
        assert!(!drawn.contains("confirm:worktree:force:"));
        g.worktree_kept = Some("/other".into());
        let drawn = serde_json::to_string(&tool_parts(&g)).unwrap();
        assert!(drawn.contains("confirm:worktree:force:/other"));
        assert!(drawn.contains("submodule:add"));
    }

    #[test]
    fn a_bisect_asks_for_its_ends_then_for_a_verdict() {
        use crate::git::tools::Bisect;
        let mut g = Git::new();
        g.repo = Some("/r".into());
        g.tool = Tool::Bisect;
        let drawn = serde_json::to_string(&tool_parts(&g)).unwrap();
        assert!(drawn.contains("bisect:start") && !drawn.contains("bisect:good\""));
        g.bisect = Some(Bisect {
            current: "abc123 a change".into(),
            ..Bisect::default()
        });
        let drawn = serde_json::to_string(&tool_parts(&g)).unwrap();
        assert!(drawn.contains("abc123 a change") && drawn.contains("bisect:skip"));
        g.bisect.as_mut().unwrap().found = Some("0123456789abcdef".into());
        let drawn = serde_json::to_string(&tool_parts(&g)).unwrap();
        assert!(drawn.contains("0123456789") && drawn.contains("bisect:stop"));
    }

    #[test]
    fn the_identity_shows_who_commits_and_the_signing() {
        let mut g = Git::new();
        g.repo = Some("/r".into());
        g.tool = Tool::Identity;
        g.identity.name = "Ada".into();
        g.identity.email = "ada@example.com".into();
        let drawn = serde_json::to_string(&tool_parts(&g)).unwrap();
        assert!(drawn.contains("Ada <ada@example.com>"));
        assert!(drawn.contains("identity:save") && drawn.contains("identity_sign_all"));
        // The signing of one commit is among its options.
        g.status = Some(Default::default());
        assert!(serde_json::to_string(&crate::view::panel(&g))
            .unwrap()
            .contains("\"sign\""));
    }

    #[test]
    fn every_tool_has_a_name_and_the_panel_draws_without_a_repository() {
        for tool in Tool::ALL {
            assert!(!tool.label().is_empty());
        }
        let mut g = Git::new();
        g.searched = true;
        let drawn = serde_json::to_string(&crate::view::panel(&g)).unwrap();
        assert!(drawn.contains("\"init\""));
        for tool in Tool::ALL {
            g.tool = tool;
            let _ = tool_parts(&g);
        }
    }
}
