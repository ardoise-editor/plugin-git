//! What the buttons, lists and fields of the panel, the commands and the
//! buttons of the diff tabs do.

use std::future::Future;
use std::path::PathBuf;

use ardoise_plugin::protocol::TreeAction;
use ardoise_plugin::protocol::{Context, DiffAction, DiffActionParams, UiEvent};
use ardoise_plugin::Host;

use crate::git::{self, history, tools, Change, Source};
use crate::state::{Dialog, DiffTab, RefDialog, RepoLine, Tab, Tool};
use crate::{relative, source_of, Ctx, GitPlugin, PANEL};

/// What a git call that answers nothing says once done.
fn ok(result: Result<(), String>, said: impl Into<String>) -> Result<String, String> {
    result.map(|()| said.into())
}

/// Runs a git operation on the repository shown, in the background.
fn act<F>(p: &GitPlugin, ctx: &Ctx, label: String, op: impl FnOnce(PathBuf) -> F)
where
    F: Future<Output = Result<String, String>> + Send + 'static,
{
    let Some(repo) = ctx.repo() else {
        return;
    };
    let fut = op(repo);
    let ctx = ctx.clone();
    p.spawn(async move { ctx.act(label, fut).await });
}

fn refresh(p: &GitPlugin, ctx: &Ctx) {
    let ctx = ctx.clone();
    p.spawn(async move { ctx.refresh().await });
}

pub fn command(p: &GitPlugin, ctx: &Ctx, host: &Host, command: &str, context: &Context) {
    let show = |tab: Tab| {
        ctx.with(|g| g.tab = tab);
        host.show_panel(PANEL);
        ctx.render();
    };
    match command {
        "git.show" => show(Tab::Commit),
        "git.commit" => show(Tab::Commit),
        "git.branches" => show(Tab::Branches),
        "git.log" => {
            ctx.with(|g| g.log_path = None);
            show(Tab::Log);
            refresh(p, ctx);
        }
        "git.stash" => show(Tab::Stash),
        "git.push" => push_current(p, ctx),
        "git.pull" => {
            let mode = ctx.with(|g| g.settings.pull());
            act(p, ctx, t!("git.pull").to_string(), move |repo| async move {
                ok(git::pull(&repo, mode, None).await, t!("git.pulled"))
            });
        }
        "git.fetch" => act(p, ctx, t!("git.fetch").to_string(), |repo| async move {
            ok(git::fetch(&repo).await, t!("git.fetched"))
        }),
        "git.blame" => p.blame(),
        "git.blame_close" => {
            if let Some(blame) = ctx.with(|g| g.blame.take()) {
                host.annotate(&blame.path, None);
            }
        }
        "git.blame_blanks" | "git.blame_moves" | "git.blame_across" | "git.blame_show_hidden" => {
            ctx.with(|g| {
                let o = &mut g.blame_options;
                match command {
                    "git.blame_blanks" => o.ignore_blanks = !o.ignore_blanks,
                    "git.blame_moves" => o.moves_in_file = !o.moves_in_file,
                    "git.blame_across" => o.moves_across = !o.moves_across,
                    _ => o.hidden.clear(),
                }
            });
            p.blame();
        }
        "git.file_history" | "git.folder_history" => {
            let Some(file) = context.file.clone() else {
                return;
            };
            let ctx = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                let Some(root) = git::repo_root(&file).await else {
                    host.error(t!("git.file_no_repo"));
                    return;
                };
                ctx.with(|g| {
                    g.repo = Some(root.clone());
                    // The whole project: its history, with no path.
                    g.log_path = relative(&root, &file).filter(|p| !p.is_empty());
                    g.log_rev = "HEAD".into();
                    g.tab = Tab::Log;
                    g.selected.clear();
                });
                host.show_panel(PANEL);
                ctx.refresh().await;
            });
        }
        "git.file_diff" => {
            let Some(file) = context.file.clone() else {
                return;
            };
            let ctx = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                let Some(root) = git::repo_root(&file).await else {
                    host.error(t!("git.file_no_repo"));
                    return;
                };
                let Some(path) = relative(&root, &file) else {
                    return;
                };
                let change = Change {
                    path: path.clone(),
                    from: None,
                    kind: git::Kind::Modified,
                };
                let tab = DiffTab {
                    title: t!("git.diff_with_tree", name = "HEAD").to_string(),
                    files: vec![(Source::Tree("HEAD".into()), change)],
                    options: Default::default(),
                    start: 0,
                };
                ctx.with(|g| g.repo = Some(root));
                ctx.show_diffs(format!("file:{path}"), tab).await;
            });
        }
        "git.folder_diff" => {
            // What changed in a folder since the last commit, in a tab.
            let Some(folder) = context.file.clone() else {
                return;
            };
            let ctx = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                let Some(root) = git::repo_root(&folder).await else {
                    host.error(t!("git.file_no_repo"));
                    return;
                };
                let scope = relative(&root, &folder).filter(|p| !p.is_empty());
                ctx.with(|g| g.repo = Some(root.clone()));
                compare_tree(&ctx, &root, "HEAD", scope).await;
            });
        }
        "git.file_compare" | "git.file_get" | "git.folder_compare" => {
            // The tool of the file in its dialog, on the repository of the
            // file, its branches and tags offered.
            let file = context
                .file
                .clone()
                .or_else(|| ctx.with(|g| g.current_file.clone()));
            let Some(file) = file else {
                return;
            };
            let ctx = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                let Some(root) = git::repo_root(&file).await else {
                    host.error(t!("git.file_no_repo"));
                    return;
                };
                let title = if file.is_dir() {
                    t!("git.tool_folder").to_string()
                } else {
                    Tool::File.label()
                };
                ctx.with(|g| {
                    g.file_target = Some(file);
                    g.tool = Tool::File;
                    g.tools_open = true;
                    g.repo = Some(root);
                });
                // The dialog first: the editor drops what is drawn for a
                // dialog that is not open yet, and it would stay "loading".
                let _ = host.open_dialog_with(
                    crate::TOOLS,
                    title,
                    Tool::File.icon(),
                    Tool::File.subtitle(),
                );
                ctx.render();
                // Its branches and tags read now: with the panel closed
                // (just started), they were never read.
                ctx.refresh().await;
            });
        }
        "git.file_history_selection" => {
            let ctx = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                let Ok(file) = host.active_file() else {
                    return;
                };
                let (Some(path), Some((first, last))) = (file.path, file.lines) else {
                    return;
                };
                let Some(root) = git::repo_root(&path).await else {
                    host.error(t!("git.file_no_repo"));
                    return;
                };
                let Some(inner) = relative(&root, &path) else {
                    return;
                };
                ctx.with(|g| {
                    g.repo = Some(root);
                    g.log_path = None;
                    g.filter.lines = Some((inner, first, last));
                    g.show_filters = true;
                    g.log_rev = "HEAD".into();
                    g.tab = Tab::Log;
                    g.selected.clear();
                });
                host.show_panel(PANEL);
                ctx.refresh().await;
            });
        }
        "git.blame_hide" => {
            let ctx = ctx.clone();
            p.spawn(async move {
                let Ok(file) = ctx.host.active_file() else {
                    return;
                };
                let line = file.lines.map_or(0, |(first, _)| first.saturating_sub(1));
                let hidden = ctx.with(|g| {
                    let sha = g.blame.as_ref()?.shas.get(line)?.clone();
                    if sha.chars().all(|c| c == '0') {
                        return None;
                    }
                    g.blame_options.hidden.push(sha);
                    Some(())
                });
                if hidden.is_some() {
                    crate::blame_now(&ctx).await;
                }
            });
        }
        "git.blame_previous" => {
            let ctx = ctx.clone();
            let host = host.clone();
            p.spawn(async move { blame_previous(&ctx, &host).await });
        }
        "git.init" => init(p, ctx),
        "git.push_options" => {
            ctx.with(|g| {
                g.tab = Tab::Tools;
                g.tool = Tool::Push;
            });
            host.show_panel(PANEL);
            ctx.render();
            tool_opened(p, ctx);
        }
        "git.clone" => {
            ctx.with(|g| {
                g.tab = Tab::Tools;
                g.tool = Tool::Clone;
            });
            host.show_panel(PANEL);
            ctx.render();
        }
        _ => {}
    }
}

fn init(p: &GitPlugin, ctx: &Ctx) {
    let Some(dir) = ctx.with(|g| g.init_dir.clone()) else {
        return;
    };
    let ctx2 = ctx.clone();
    p.spawn(async move {
        let result = git::run(&dir, &["init"]).await.map(|_| String::new());
        ctx2.with(|g| {
            if result.is_ok() {
                g.repo = Some(dir.clone());
            }
            g.say(result);
        });
        ctx2.refresh().await;
    });
}

/// Pushes the current branch (its upstream made the first time).
fn push_current(p: &GitPlugin, ctx: &Ctx) {
    let Some((branch, upstream)) = ctx.with(|g| {
        g.status
            .as_ref()
            .map(|s| (s.branch.clone(), s.upstream.is_some()))
    }) else {
        return;
    };
    if branch.is_empty() || branch == "HEAD" {
        ctx.with(|g| g.say(Err(t!("git.err_detached_push").to_string())));
        ctx.render();
        return;
    }
    act(p, ctx, t!("git.push").to_string(), move |repo| async move {
        ok(git::push(&repo, &branch, upstream).await, t!("git.pushed"))
    });
}

/// The settings panel (Preferences › Plugins).
pub fn settings_event(ctx: &Ctx, event: &UiEvent) {
    let text = event.text().unwrap_or_default().to_string();
    ctx.with(|g| match event.action.as_str() {
        "pull_mode" => {
            if let Some(mode) = crate::ui::PULL_MODES.iter().find(|(_, l)| l() == text) {
                g.draft_settings.pull_mode = mode.0.to_string();
            }
        }
        "merge_mode" => {
            if let Some(mode) = crate::ui::MERGE_MODES.iter().find(|(_, l)| l() == text) {
                g.draft_settings.merge_mode = mode.0.to_string();
            }
        }
        "sign_commits" => g.draft_settings.sign_commits = event.checked().unwrap_or(false),
        "fetch_prune" => g.draft_settings.fetch_prune = event.checked().unwrap_or(false),
        "pull_autostash" => g.draft_settings.pull_autostash = event.checked().unwrap_or(false),
        "auto_fetch" => {
            g.draft_settings.auto_fetch_minutes = text.trim().parse().unwrap_or(0).min(24 * 60);
        }
        _ => {}
    });
    // With an editor that keeps the changes waiting, they wait; otherwise
    // they are kept at once.
    if ctx.with(|g| g.settings_waits) {
        ctx.host
            .settings_pending(crate::SETTINGS, ctx.pending_settings());
    } else {
        ctx.with(|g| g.settings = g.draft_settings.clone());
        ctx.with(|g| g.settings.publish());
        ctx.save_settings();
    }
    ctx.render_settings();
}

/// A file of the Commit tab shown in a diff tab, with the others of its list.
fn show_change(p: &GitPlugin, ctx: &Ctx, staged: bool, path: &str) {
    let tab = ctx.with(|g| {
        let status = g.status.as_ref()?;
        let list = if staged {
            &status.staged
        } else {
            &status.unstaged
        };
        let start = list.iter().position(|c| c.path == path)?;
        Some(DiffTab {
            title: if staged {
                t!("git.diff_staged").to_string()
            } else {
                t!("git.diff_changes").to_string()
            },
            files: list
                .iter()
                .map(|c| (source_of(false, c, staged), c.clone()))
                .collect(),
            options: Default::default(),
            start,
        })
    });
    let Some(tab) = tab else {
        return;
    };
    let id = if staged {
        "changes:staged"
    } else {
        "changes:unstaged"
    };
    let ctx = ctx.clone();
    p.spawn(async move { ctx.show_diffs(id.to_string(), tab).await });
}

/// The files of a commit (or a stash, or between two revisions) in a diff tab.
fn show_files(
    p: &GitPlugin,
    ctx: &Ctx,
    id: String,
    title: String,
    files: Vec<(Source, Change)>,
    start: usize,
) {
    let tab = DiffTab {
        title,
        files,
        options: Default::default(),
        start,
    };
    let ctx = ctx.clone();
    p.spawn(async move { ctx.show_diffs(id, tab).await });
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(8)]
}

/// What the new panel adds: the list of changes and its boxes, the diff of
/// the panel, the menus of the toolbar. True when it was one of those.
fn panel_event(p: &GitPlugin, ctx: &Ctx, host: &Host, action: &str, event: &UiEvent) -> bool {
    let text = event.text().unwrap_or_default().to_string();
    if let Some(name) = action.strip_prefix("branch:checkout:") {
        ctx.with(|g| g.reference = Some(format!("b:{name}")));
        let inner = UiEvent {
            panel: event.panel.clone(),
            action: "ref:checkout".into(),
            value: None,
        };
        self::event(p, ctx, host, &inner);
        return true;
    }
    // ── The files of Changes: the filter, flat or by folder, all folded ──
    match action {
        "files:filter" => {
            ctx.with(|g| {
                g.files_filter = match g.files_filter {
                    Some(_) => None,
                    None => Some(String::new()),
                }
            });
            ctx.render();
            return true;
        }
        "files_filter" => {
            ctx.with(|g| g.files_filter = Some(text));
            ctx.render();
            return true;
        }
        "files:group" => {
            ctx.with(|g| g.files_flat = !g.files_flat);
            ctx.render();
            return true;
        }
        "files:fold" => {
            ctx.with(|g| {
                // Any folder open: all folded; else all open again.
                let folders: Vec<String> = g
                    .status
                    .as_ref()
                    .map(|s| {
                        crate::view::changes_of(s)
                            .iter()
                            .filter_map(|(_, c)| {
                                c.path.rsplit_once('/').map(|(d, _)| d.to_string())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if folders.iter().any(|d| !g.collapsed.contains(d)) {
                    g.collapsed.extend(folders);
                } else {
                    g.collapsed.clear();
                }
            });
            ctx.render();
            return true;
        }
        "settings:open" => {
            host.show_panel("settings");
            return true;
        }
        _ => {}
    }
    if let Some(kind) = action.strip_prefix("template:") {
        if kind == "repo" {
            // The repository's own template (`commit.template`), as git reads it.
            let ctx = ctx.clone();
            p.spawn(async move {
                let Some(repo) = ctx.repo() else {
                    return;
                };
                let path =
                    crate::git::run(&repo, &["config", "--path", "--get", "commit.template"])
                        .await
                        .unwrap_or_default();
                let path = path.trim();
                let found = if path.is_empty() {
                    None
                } else {
                    let file = std::path::Path::new(path);
                    let file = if file.is_absolute() {
                        file.to_path_buf()
                    } else {
                        repo.join(file)
                    };
                    tokio::fs::read_to_string(file).await.ok()
                };
                ctx.with(|g| match found {
                    Some(text) => g.message = text,
                    None => g.notice = Some((t!("git.template_none").to_string(), false)),
                });
                ctx.render();
            });
        } else {
            // `kind: ` before the message, in place of the kind it had.
            let kind = kind.to_string();
            ctx.with(|g| {
                let rest = match g.message.split_once(':') {
                    Some((head, rest))
                        if crate::view::TEMPLATE_KINDS
                            .iter()
                            .any(|k| head.trim_end_matches('!').split('(').next() == Some(*k)) =>
                    {
                        rest.trim_start().to_string()
                    }
                    _ => g.message.clone(),
                };
                g.message = format!("{kind}: {rest}");
            });
            ctx.render();
        }
        return true;
    }
    // A tag of a commit, deleted from its menu (as from Branches: asked first).
    if let Some(tag) = action.strip_prefix("log:tag_delete:") {
        ctx.with(|g| g.reference = Some(format!("t:{tag}")));
        let inner = UiEvent {
            panel: event.panel.clone(),
            action: "confirm:ref:delete".into(),
            value: None,
        };
        self::event(p, ctx, host, &inner);
        return true;
    }
    if let Some(id) = action.strip_prefix("tools:") {
        let Some(tool) = crate::state::Tool::from_id(id) else {
            return true;
        };
        ctx.with(|g| {
            g.tool = tool;
            g.tools_open = true;
        });
        ctx.render();
        // Its own picto and what it is for, as the other dialogs.
        let _ = host.open_dialog_with(crate::TOOLS, tool.label(), tool.icon(), tool.subtitle());
        tool_opened(p, ctx);
        return true;
    }
    if let Some(i) = action.strip_prefix("recent:") {
        if let Some(message) = i
            .parse::<usize>()
            .ok()
            .and_then(|i| ctx.with(|g| g.recent.get(i).cloned()))
        {
            ctx.with(|g| g.message = message);
            ctx.render();
        }
        return true;
    }
    if let Some(mode) = action.strip_prefix("pull:") {
        let Some(mode) = crate::ui::PULL_MODES.iter().find(|(m, _)| *m == mode) else {
            return true;
        };
        let mode = crate::state::Settings {
            pull_mode: mode.0.to_string(),
            ..Default::default()
        }
        .pull();
        act(p, ctx, t!("git.pull").to_string(), move |repo| async move {
            ok(git::pull(&repo, mode, None).await, t!("git.pulled"))
        });
        return true;
    }
    match action {
        "files" => {
            let Some((item, how)) = event.tree_item() else {
                return true;
            };
            let item = item.to_string();
            match how {
                ardoise_plugin::protocol::TreeAction::Toggle => {
                    let folder = item.strip_prefix("d:").unwrap_or(&item).to_string();
                    ctx.with(|g| {
                        if !g.collapsed.remove(&folder) {
                            g.collapsed.insert(folder);
                        }
                    });
                    ctx.render();
                }
                ardoise_plugin::protocol::TreeAction::Click => {
                    if let Some(path) = item.strip_prefix("f:") {
                        show_change_in_panel(p, ctx, path);
                    }
                }
                ardoise_plugin::protocol::TreeAction::Check => check_files(p, ctx, &item),
            }
        }
        "pdiff:nav" => {
            // The file of the diff, opened in the editor.
            if text == "open" {
                let path = ctx.with(|g| {
                    g.panel_diff()
                        .and_then(|d| d.current())
                        .map(|(_, c)| c.path.clone())
                });
                if let (Some(repo), Some(path)) = (ctx.repo(), path) {
                    let _ = host.open_file(repo.join(path), None);
                }
                return true;
            }
            ctx.with(|g| {
                if let Some(d) = g.panel_diffs.get_mut(&g.view()) {
                    if text == "prev" {
                        d.index = d.index.saturating_sub(1);
                    } else if d.index + 1 < d.files.len() {
                        d.index += 1;
                    }
                }
                if g.tab == Tab::Log {
                    g.commit_file = g
                        .panel_diff()
                        .and_then(|d| d.current())
                        .map(|(_, c)| c.path.clone());
                }
            });
            let ctx = ctx.clone();
            let tab = ctx.with(|g| g.view());
            p.spawn(async move { ctx.send_panel_diff(tab).await });
        }
        "pdiff:opts" => {
            let value = event.value.clone().unwrap_or_default();
            ctx.with(|g| {
                if let Some(d) = g.panel_diffs.get_mut(&g.view()) {
                    if let Some(b) = value.get("ignore_blanks").and_then(|v| v.as_bool()) {
                        d.options.ignore_blanks = b;
                    }
                    if let Some(c) = value.get("context").and_then(|v| v.as_u64()) {
                        d.options.context = c as u32;
                    }
                }
            });
            let ctx = ctx.clone();
            let tab = ctx.with(|g| g.view());
            p.spawn(async move { ctx.send_panel_diff(tab).await });
        }
        "pdiff:stage" => {
            let value = event.value.clone().unwrap_or_default();
            let Some(patch) = value
                .get("patch")
                .and_then(|v| v.as_str())
                .map(str::to_string)
            else {
                ctx.with(|g| g.say(Err(t!("git.err_block_patch").to_string())));
                ctx.render();
                return true;
            };
            let reverse = value
                .get("reverse")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            act(
                p,
                ctx,
                t!("git.stage").to_string(),
                move |repo| async move { ok(git::apply_patch(&repo, &patch, reverse).await, "") },
            );
        }
        "pdiff:rollback" => {
            let Some(block) = text.parse::<usize>().ok() else {
                return true;
            };
            let Some((source, change, options)) = ctx.with(|g| {
                let d = g.panel_diff()?;
                let (s, c) = d.current()?.clone();
                Some((s, c, d.options))
            }) else {
                return true;
            };
            act(
                p,
                ctx,
                t!("git.rollback").to_string(),
                move |repo| async move {
                    let diff = git::diff_with(
                        &repo,
                        &source,
                        &change.path,
                        change.from.as_deref(),
                        options,
                    )
                    .await?;
                    ok(
                        git::rollback_block(&repo, &change.path, &diff, block).await,
                        "",
                    )
                },
            );
        }
        "stash:new" => {
            ctx.with(|g| g.stash_form = !g.stash_form);
            ctx.render();
        }
        "stash:branch_ask" => {
            ctx.with(|g| g.stash_branch_asked = !g.stash_branch_asked);
            ctx.render();
        }
        "confirm:push:force" => {
            let Some((branch, upstream)) = ctx.with(|g| {
                g.status
                    .as_ref()
                    .map(|s| (s.branch.clone(), s.upstream.clone()))
            }) else {
                return true;
            };
            act(p, ctx, t!("git.push").to_string(), move |repo| async move {
                ok(
                    history::push_branch(&repo, &branch, upstream.as_deref(), true).await,
                    t!("git.pushed"),
                )
            });
        }
        "push:tags" => {
            let Some((branch, upstream)) = ctx.with(|g| {
                g.status
                    .as_ref()
                    .map(|s| (s.branch.clone(), s.upstream.clone()))
            }) else {
                return true;
            };
            act(p, ctx, t!("git.push").to_string(), move |repo| async move {
                let (remote, target, set_upstream) =
                    match upstream.as_deref().and_then(|u| u.split_once('/')) {
                        Some((r, b)) => (r.to_string(), b.to_string(), false),
                        None => (git::default_remote(&repo).await, branch.clone(), true),
                    };
                let spec = tools::PushSpec {
                    remote,
                    source: branch,
                    target,
                    set_upstream,
                    tags: tools::PushTags::Current,
                    force: false,
                };
                ok(tools::push(&repo, &spec).await, t!("git.pushed"))
            });
        }
        "confirm:rollback_staged" => {
            let changes = ctx.with(|g| {
                g.status
                    .as_ref()
                    .map(|s| s.staged.clone())
                    .unwrap_or_default()
            });
            act(
                p,
                ctx,
                t!("git.rollback").to_string(),
                move |repo| async move {
                    for change in &changes {
                        git::rollback(&repo, change, true).await?;
                    }
                    Ok(String::new())
                },
            );
        }
        _ => return false,
    }
    true
}

/// A file of the list of changes, in the panel's diff (the list its arrows walk).
fn show_change_in_panel(p: &GitPlugin, ctx: &Ctx, path: &str) {
    let files = ctx.with(|g| {
        g.picked = g
            .change(false, path)
            .map(|_| (false, path.to_string()))
            .or_else(|| g.change(true, path).map(|_| (true, path.to_string())));
        g.status
            .as_ref()
            .map(crate::view::changes_of)
            .unwrap_or_default()
    });
    let Some(index) = files.iter().position(|(_, c)| c.path == path) else {
        return;
    };
    ctx.render();
    let ctx = ctx.clone();
    p.spawn(async move { ctx.show_in_panel(Tab::Commit, files, index).await });
}

/// A box of the list of changes: the file (or all those of the folder, or
/// all) goes to the index, or out of it when it is all there.
fn check_files(p: &GitPlugin, ctx: &Ctx, item: &str) {
    let Some(status) = ctx.with(|g| g.status.clone()) else {
        return;
    };
    let files = crate::view::changes_of(&status);
    let paths: Vec<String> = files
        .iter()
        .map(|(_, c)| c.path.clone())
        .filter(|path| match item.split_once(':') {
            Some(("f", p)) => path == p,
            Some(("d", dir)) => path.starts_with(&format!("{dir}/")),
            _ => true,
        })
        .collect();
    if paths.is_empty() {
        return;
    }
    let all_in = paths.iter().all(|path| {
        status.staged.iter().any(|c| &c.path == path)
            && !status.unstaged.iter().any(|c| &c.path == path)
    });
    if all_in {
        let paths: Vec<String> = status
            .staged
            .iter()
            .filter(|c| paths.contains(&c.path))
            .flat_map(git::index_paths)
            .collect();
        act(
            p,
            ctx,
            t!("git.unstage").to_string(),
            move |repo| async move { ok(git::unstage(&repo, &paths).await, "") },
        );
    } else {
        act(
            p,
            ctx,
            t!("git.stage").to_string(),
            move |repo| async move { ok(git::stage(&repo, &paths).await, "") },
        );
    }
}

/// What a destructive action is called, for its confirmation.
fn confirm_label(action: &str) -> String {
    let key = match action {
        "confirm:file:rollback" => "git.rollback",
        "confirm:file:delete" => "git.delete",
        "confirm:rollback_staged" => "git.rollback_checked",
        "confirm:undo_commit" => "git.undo_commit",
        "confirm:op:abort" => "git.abort",
        "confirm:log:revert" => "git.revert",
        "confirm:log:cherry_pick" => "git.cherry_pick",
        "confirm:log:drop" => "git.drop",
        "confirm:ref:delete" => "git.branch_delete",
        "confirm:ref:force_delete" => "git.branch_force_delete",
        "confirm:ref:force_push" | "confirm:push:force" => "git.push_force_lease",
        "confirm:ref:delete_remote_tag" => "git.delete_remote_tag",
        "confirm:stash:drop" => "git.stash_drop",
        "confirm:cfile:remove" => "git.file_remove",
        "confirm:rebase:run" => "git.rebase_run",
        _ => "git.confirm_generic",
    };
    t!(key).to_string()
}

/// What a row of a list or a tree is, when one of its menu's items is picked
/// (`{"item": id}`): the file or the commit it acts on.
fn take_row_of_menu(ctx: &Ctx, action: &str, event: &UiEvent) {
    let Some(id) = event
        .value
        .as_ref()
        .and_then(|v| v.get("item"))
        .and_then(|v| v.as_str())
    else {
        return;
    };
    let file = action.starts_with("file:") || action.starts_with("confirm:file:");
    let commit = action.starts_with("log:") || action.starts_with("confirm:log:");
    let stash = action.starts_with("stash:") || action.starts_with("confirm:stash:");
    let reference = action.starts_with("ref:") || action.starts_with("confirm:ref:");
    ctx.with(|g| {
        if stash {
            if let Ok(i) = id.parse::<usize>() {
                g.stash = Some(i);
            }
        } else if reference {
            g.reference = Some(id.to_string());
        } else if file {
            let path = id.strip_prefix("f:").unwrap_or(id).to_string();
            let staged = g.change(false, &path).is_none() && g.change(true, &path).is_some();
            g.picked = Some((staged, path));
        } else if commit {
            g.selected = vec![id.to_string()];
        }
    });
}

pub fn event(p: &GitPlugin, ctx: &Ctx, host: &Host, event: &UiEvent) {
    let action = event.action.as_str();
    let text = event.text().unwrap_or_default().to_string();
    let checked = event.checked().unwrap_or(false);
    take_row_of_menu(ctx, action, event);
    // What cannot be undone asks first (a popin of the editor); the answer
    // arms the action, which then runs.
    if action.starts_with("confirm:") {
        let what = confirm_label(action);
        let yes = host
            .confirm(t!("git.confirm_question", what = what.as_str()).to_string())
            .unwrap_or(false);
        if !yes {
            ctx.with(|g| g.armed = None);
            return;
        }
        ctx.with(|g| {
            g.armed = Some(action.to_string());
            // The force push offered after a rebase is done now.
            if action == "confirm:ref:force_push" {
                g.force_push_offer = None;
            }
        });
    } else {
        ctx.with(|g| g.armed = None);
    }
    if panel_event(p, ctx, host, action, event) {
        return;
    }
    match action {
        // ── The panel ──────────────────────────────────────────────────
        "tab:commit" | "tab:stash" | "tab:log" | "tab:branches" | "tab:tools" => {
            ctx.with(|g| {
                g.tab = match action {
                    "tab:stash" => Tab::Stash,
                    "tab:log" => Tab::Log,
                    "tab:branches" => Tab::Branches,
                    "tab:tools" => Tab::Tools,
                    _ => Tab::Commit,
                }
            });
            ctx.render();
            if action == "tab:tools" {
                tool_opened(p, ctx);
            }
        }
        "refresh" => refresh(p, ctx),
        "preview:toggle" => {
            ctx.with(|g| {
                g.settings.preview_commands = !g.settings.preview_commands;
                g.draft_settings.preview_commands = g.settings.preview_commands;
                g.settings.publish();
            });
            ctx.save_settings();
            ctx.render();
        }
        "dismiss" => {
            ctx.with(|g| g.notice = None);
            ctx.render();
        }
        "init" => init(p, ctx),
        "fetch" | "pull" | "push" => {
            command(p, ctx, host, &format!("git.{action}"), &Context::default())
        }
        "confirm:undo_commit" => {
            if !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            act(
                p,
                ctx,
                t!("git.undo_commit").to_string(),
                |repo| async move { git::undo_last_commit(&repo).await },
            );
        }

        // ── Commit: the files ──────────────────────────────────────────
        "staged" | "unstaged" => {
            let staged = action == "staged";
            ctx.with(|g| g.picked = Some((staged, text.clone())));
            ctx.render();
            show_change(p, ctx, staged, &text);
        }
        "stage_all" => {
            let paths = ctx.with(|g| {
                g.status.as_ref().map_or_else(Vec::new, |s| {
                    s.unstaged
                        .iter()
                        .filter(|c| c.kind != git::Kind::Conflict)
                        .map(|c| c.path.clone())
                        .collect::<Vec<_>>()
                })
            });
            act(
                p,
                ctx,
                t!("git.stage").to_string(),
                move |repo| async move { ok(git::stage(&repo, &paths).await, "") },
            );
        }
        "unstage_all" => {
            let paths = ctx.with(|g| {
                g.status.as_ref().map_or_else(Vec::new, |s| {
                    s.staged
                        .iter()
                        .flat_map(git::index_paths)
                        .collect::<Vec<_>>()
                })
            });
            act(
                p,
                ctx,
                t!("git.unstage").to_string(),
                move |repo| async move { ok(git::unstage(&repo, &paths).await, "") },
            );
        }
        "file:stage"
        | "file:unstage"
        | "confirm:file:rollback"
        | "confirm:file:delete"
        | "file:stash"
        | "file:ignore"
        | "file:open"
        | "file:diff"
        | "file:history"
        | "file:commit_only" => {
            let Some((staged, path)) = ctx.with(|g| g.picked.clone()) else {
                return;
            };
            let Some(change) = ctx.with(|g| g.change(staged, &path).cloned()) else {
                return;
            };
            file_action(p, ctx, host, action, staged, change);
        }

        // ── Commit: the message ────────────────────────────────────────
        "message" => ctx.with(|g| g.message = text),
        "amend" => {
            ctx.with(|g| g.amend = checked);
            if checked && ctx.with(|g| g.message.trim().is_empty()) {
                let ctx = ctx.clone();
                p.spawn(async move {
                    let Some(repo) = ctx.repo() else {
                        return;
                    };
                    if let Ok(message) = git::last_message(&repo).await {
                        ctx.with(|g| g.message = message);
                    }
                    ctx.render();
                });
            } else {
                ctx.render();
            }
        }
        "show_options" => {
            ctx.with(|g| g.show_options = !g.show_options);
            ctx.render();
        }
        "signoff" => {
            ctx.with(|g| g.options.signoff = checked);
            ctx.render();
        }
        "no_verify" => {
            ctx.with(|g| g.options.no_verify = checked);
            ctx.render();
        }
        "sign" => {
            ctx.with(|g| g.options.sign = checked);
            ctx.render();
        }
        "author" => ctx.with(|g| g.options.author = text),
        "recent" => {
            ctx.with(|g| {
                if let Some(m) = g.recent.iter().find(|m| first_line(m) == text) {
                    g.message = m.clone();
                }
            });
            ctx.render();
        }
        "commit" | "commit_push" => commit(p, ctx, action == "commit_push", None),

        // ── Conflicts ──────────────────────────────────────────────────
        "conflicts" => {
            ctx.with(|g| g.picked = Some((false, text)));
            ctx.render();
        }
        "accept_yours" | "accept_theirs" | "merge_file" => {
            let Some((_, path)) = ctx.with(|g| g.picked.clone()) else {
                return;
            };
            if action == "merge_file" {
                let ctx = ctx.clone();
                let host = host.clone();
                p.spawn(async move {
                    let Some(repo) = ctx.repo() else {
                        return;
                    };
                    // As git rebuilds it (with its base), unless the file on
                    // disk was worked on: that work is kept.
                    let rebuilt = git::merge_text(&repo, &path).await;
                    let disk = tokio::fs::read_to_string(repo.join(&path)).await.ok();
                    let rebasing = git::operation(&repo).await == Some(git::Operation::Rebase);
                    match git::conflicts::choose_text(rebuilt.as_deref(), disk.as_deref(), rebasing)
                    {
                        Ok(text) => {
                            let tab = format!("merge:{path}");
                            if let Err(e) = host.open_merge(&tab, repo.join(&path), text, rebasing)
                            {
                                host.error(e.message);
                            }
                        }
                        Err(git::conflicts::Unavailable::Settled) => {
                            host.notify(t!("git.already_resolved"))
                        }
                        Err(git::conflicts::Unavailable::NotMergeable) => {
                            host.error(t!("git.not_mergeable"))
                        }
                    }
                });
                return;
            }
            let yours = action == "accept_yours";
            let rebasing = ctx.with(|g| {
                g.status.as_ref().and_then(|s| s.operation) == Some(git::Operation::Rebase)
            });
            act(
                p,
                ctx,
                t!("git.resolve").to_string(),
                move |repo| async move { ok(git::accept(&repo, &path, yours, rebasing).await, "") },
            );
        }
        "op:continue" | "op:skip" | "confirm:op:abort" => {
            let Some(operation) = ctx.with(|g| g.status.as_ref().and_then(|s| s.operation)) else {
                return;
            };
            if action == "confirm:op:abort" && !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let label = match action {
                "op:continue" => t!("git.continue"),
                "op:skip" => t!("git.skip"),
                _ => t!("git.abort"),
            }
            .to_string();
            let action = action.to_string();
            act(p, ctx, label, move |repo| async move {
                let result = match action.as_str() {
                    "op:continue" => git::continue_operation(&repo, operation).await,
                    "op:skip" => git::skip_operation(&repo, operation).await,
                    _ => git::abort_operation(&repo, operation).await,
                };
                ok(result, "")
            });
        }

        // ── Stash ──────────────────────────────────────────────────────
        "stashes" => {
            let index: Option<usize> = text.parse().ok();
            ctx.with(|g| {
                g.stash = index;
                g.stash_files.clear();
            });
            ctx.render();
            if let Some(index) = index {
                let ctx = ctx.clone();
                p.spawn(async move {
                    let Some(repo) = ctx.repo() else {
                        return;
                    };
                    let files = history::stash_files(&repo, index).await.unwrap_or_default();
                    let shown: Vec<(Source, Change)> = files
                        .iter()
                        .map(|c| (Source::Stash(index), c.clone()))
                        .collect();
                    ctx.with(|g| {
                        if g.stash == Some(index) {
                            g.stash_files = files;
                        }
                    });
                    ctx.render();
                    if !shown.is_empty() {
                        ctx.show_in_panel(Tab::Stash, shown, 0).await;
                    }
                });
            }
        }
        "stash_files" => {
            let (Some(index), files) = ctx.with(|g| (g.stash, g.stash_files.clone())) else {
                return;
            };
            let start = files.iter().position(|c| c.path == text).unwrap_or(0);
            let files = files
                .into_iter()
                .map(|c| (Source::Stash(index), c))
                .collect();
            let ctx = ctx.clone();
            p.spawn(async move { ctx.show_in_panel(Tab::Stash, files, start).await });
        }
        "stash_message" => ctx.with(|g| g.stash_message = text),
        "stash_branch" => ctx.with(|g| g.stash_branch = text),
        "stash_keep_index" => {
            ctx.with(|g| g.stash_keep_index = checked);
            ctx.render();
        }
        "stash_staged" => {
            ctx.with(|g| g.stash_staged = checked);
            ctx.render();
        }
        "stash:push" => {
            let (message, keep, staged) = ctx.with(|g| {
                (
                    std::mem::take(&mut g.stash_message),
                    g.stash_keep_index,
                    g.stash_staged,
                )
            });
            act(
                p,
                ctx,
                t!("git.stash_push").to_string(),
                move |repo| async move {
                    ok(history::stash_push(&repo, &message, keep, staged).await, "")
                },
            );
        }
        "stash:apply" | "stash:pop" | "confirm:stash:drop" | "stash:branch" => {
            let Some(index) = ctx.with(|g| g.stash) else {
                return;
            };
            if action == "confirm:stash:drop" && !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let name = ctx.with(|g| g.stash_branch.clone());
            let action = action.to_string();
            act(
                p,
                ctx,
                t!("git.tab_stash").to_string(),
                move |repo| async move {
                    let result = match action.as_str() {
                        "stash:apply" => history::stash_apply(&repo, index).await,
                        "stash:pop" => history::stash_pop(&repo, index).await,
                        "stash:branch" => history::stash_branch(&repo, &name, index).await,
                        _ => history::stash_drop(&repo, index).await,
                    };
                    ok(result, "")
                },
            );
        }

        // ── Log ────────────────────────────────────────────────────────
        "search" => ctx.with(|g| g.search = text),
        "search_run" => {
            ctx.with(|g| g.limit = crate::state::PAGE);
            refresh(p, ctx);
        }
        "search_mode" => {
            ctx.with(|g| {
                if let Some((mode, _)) = crate::ui::search_modes()
                    .into_iter()
                    .find(|(_, l)| *l == text)
                {
                    g.search_mode = mode;
                }
            });
            refresh(p, ctx);
        }
        "merge_pick" => ctx.with(|g| g.merge_pick = Some(text)),
        "merge:in" => {
            // The branch of the card's list, merged into the current one.
            let (pick, mode) = ctx.with(|g| {
                let first = g
                    .refs
                    .branches
                    .iter()
                    .find(|b| !b.current)
                    .map(|b| b.name.clone());
                (g.merge_pick.clone().or(first), g.settings.merge())
            });
            if let Some(name) = pick {
                act(
                    p,
                    ctx,
                    t!("git.merge_button").to_string(),
                    move |repo| async move {
                        let said = t!("git.merged_into_current", name = name.as_str()).to_string();
                        ok(git::merge_branch(&repo, &name, mode).await, said)
                    },
                );
            }
        }
        "log_author" => {
            ctx.with(|g| {
                g.filter.author = if text == t!("git.author_any") {
                    String::new()
                } else {
                    text
                };
                g.limit = crate::state::PAGE;
            });
            refresh(p, ctx);
        }
        "log:order" => {
            ctx.with(|g| g.filter.date_order = !g.filter.date_order);
            refresh(p, ctx);
        }
        "log_rev" => {
            ctx.with(|g| {
                g.log_rev = if text == crate::ui::all_branches() {
                    history::ALL.into()
                } else if text == t!("git.reflog") {
                    history::REFLOG.into()
                } else if text == t!("git.head_current") {
                    "HEAD".into()
                } else {
                    text
                };
                g.limit = crate::state::PAGE;
                g.selected.clear();
            });
            refresh(p, ctx);
        }
        "log:clear_file" => {
            ctx.with(|g| g.log_path = None);
            refresh(p, ctx);
        }
        "load_more" => {
            ctx.with(|g| g.limit += crate::state::PAGE);
            refresh(p, ctx);
        }
        "several" => {
            ctx.with(|g| {
                g.several = checked;
                if !checked {
                    let last = g.selected.pop();
                    g.selected = last.into_iter().collect();
                }
                g.dialog = None;
            });
            ctx.render();
        }
        "commits" => {
            if ctx.with(|g| g.several) {
                ctx.with(|g| {
                    if let Some(i) = g.selected.iter().position(|s| *s == text) {
                        g.selected.remove(i);
                    } else {
                        g.selected.push(text.clone());
                    }
                });
            } else {
                ctx.with(|g| g.selected = vec![text.clone()]);
            }
            ctx.with(|g| g.dialog = None);
            let ctx = ctx.clone();
            p.spawn(async move { ctx.pick_commit(text).await });
        }
        "commit_files" => {
            let (commit, files) = ctx.with(|g| (g.commit().cloned(), g.commit_files.clone()));
            let Some(commit) = commit else {
                return;
            };
            let start = files.iter().position(|c| c.path == text).unwrap_or(0);
            ctx.with(|g| g.commit_file = Some(text.clone()));
            let files = files
                .into_iter()
                .map(|c| (Source::Commit(commit.sha.clone()), c))
                .collect();
            let ctx = ctx.clone();
            p.spawn(async move { ctx.show_in_panel(Tab::Log, files, start).await });
        }
        "show_filters" => {
            ctx.with(|g| g.show_filters = !g.show_filters);
            ctx.render();
        }
        "filter_author" => ctx.with(|g| g.filter.author = text),
        "filter_since" => ctx.with(|g| g.filter.since = text),
        "filter_until" => ctx.with(|g| g.filter.until = text),
        "filter_path" => ctx.with(|g| g.filter.path = text),
        "filter_first_parent" | "filter_no_merges" => {
            ctx.with(|g| {
                if action == "filter_first_parent" {
                    g.filter.first_parent = checked;
                } else {
                    g.filter.no_merges = checked;
                }
            });
            refresh(p, ctx);
        }
        "filter:apply" => {
            ctx.with(|g| g.limit = crate::state::PAGE);
            refresh(p, ctx);
        }
        "filter:clear" => {
            ctx.with(|g| g.filter = Default::default());
            refresh(p, ctx);
        }
        "cfile:get" | "cfile:apply" | "confirm:cfile:remove" | "cfile:extract" => {
            let (commit, file) =
                ctx.with(|g| (g.commit().map(|c| c.sha.clone()), g.commit_file.clone()));
            let (Some(sha), Some(file)) = (commit, file) else {
                return;
            };
            if action == "cfile:extract" {
                ctx.with(|g| {
                    g.dialog = Some(Dialog::Extract);
                    g.dialog_text.clear();
                });
                ctx.render();
                return;
            }
            if action == "confirm:cfile:remove" && !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let action = action.to_string();
            act(
                p,
                ctx,
                t!("git.tab_log").to_string(),
                move |repo| async move {
                    match action.as_str() {
                        "cfile:get" => ok(
                            tools::get_from_revision(&repo, &sha, &file).await,
                            t!("git.file_got"),
                        ),
                        "cfile:apply" => ok(
                            tools::apply_from_commit(&repo, &sha, &[file]).await,
                            t!("git.patch_applied"),
                        ),
                        _ => ok(tools::remove_from_commit(&repo, &sha, &[file]).await, ""),
                    }
                },
            );
        }
        a if a.starts_with("log:") || a.starts_with("confirm:log:") => log_action(p, ctx, host, a),
        "dialog_text" => ctx.with(|g| g.dialog_text = text),
        "reset_mode" => {
            ctx.with(|g| {
                if let Some((mode, _)) = crate::ui::reset_modes()
                    .into_iter()
                    .find(|(_, l)| *l == text)
                {
                    g.reset_mode = mode.to_string();
                }
            });
            ctx.render();
        }
        "dialog:cancel" => {
            ctx.with(|g| g.dialog = None);
            ctx.render();
        }
        "dialog:ok" => dialog_ok(p, ctx),
        a if a.starts_with("plan_action:") => {
            let i: usize = a["plan_action:".len()..].parse().unwrap_or(usize::MAX);
            ctx.with(|g| {
                if let Some((_, plan)) = &mut g.plan {
                    if let (Some(item), Some((action, _))) = (
                        plan.get_mut(i),
                        crate::ui::plan_actions()
                            .into_iter()
                            .find(|(_, l)| *l == text),
                    ) {
                        item.action = action;
                    }
                }
            });
            ctx.render();
        }
        a if a.starts_with("plan_up:") || a.starts_with("plan_down:") => {
            let up = a.starts_with("plan_up:");
            let i: usize = a
                .split(':')
                .nth(1)
                .and_then(|n| n.parse().ok())
                .unwrap_or(usize::MAX);
            ctx.with(|g| {
                if let Some((_, plan)) = &mut g.plan {
                    if up && i > 0 && i < plan.len() {
                        plan.swap(i, i - 1);
                    } else if !up && i + 1 < plan.len() {
                        plan.swap(i, i + 1);
                    }
                }
            });
            ctx.render();
        }
        a if a.starts_with("plan_subject:") => {
            let i: usize = a["plan_subject:".len()..].parse().unwrap_or(usize::MAX);
            ctx.with(|g| {
                if let Some((_, plan)) = &mut g.plan {
                    if let Some(item) = plan.get_mut(i) {
                        item.message = text;
                    }
                }
            });
        }
        "plan:cancel" => {
            ctx.with(|g| g.plan = None);
            ctx.render();
        }
        "plan:run" => {
            let Some((base, plan)) = ctx.with(|g| g.plan.take()) else {
                return;
            };
            act(
                p,
                ctx,
                t!("git.rebase").to_string(),
                move |repo| async move {
                    ok(
                        history::interactive_rebase(&repo, base.as_deref(), &plan).await,
                        "",
                    )
                },
            );
        }

        // ── Branches ───────────────────────────────────────────────────
        "refs" => {
            if let Some((item, how)) = event.tree_item() {
                if how == TreeAction::Click && !item.starts_with("g:") {
                    let reference = item.to_string();
                    ctx.with(|g| {
                        g.reference = Some(reference.clone());
                        g.ref_dialog = None;
                        g.branch_log.clear();
                        g.branch_rows.clear();
                        g.branch_files.clear();
                        g.branch_pick = None;
                        g.panel_diffs.remove(&Tab::Branches);
                    });
                    ctx.render();
                    let ctx = ctx.clone();
                    p.spawn(async move { ctx.load_branch_log(reference).await });
                } else if how == TreeAction::Toggle {
                    let group = item.to_string();
                    ctx.with(|g| {
                        if !g.collapsed.remove(&group) {
                            g.collapsed.insert(group);
                        }
                    });
                    ctx.render();
                }
            }
        }
        "branch_base" => {
            let whole = t!("git.whole_history").to_string();
            let reference = ctx.with(|g| {
                g.branch_compare = Some(if text == whole {
                    String::new()
                } else {
                    text.clone()
                });
                g.reference.clone()
            });
            if let Some(reference) = reference {
                let ctx = ctx.clone();
                p.spawn(async move { ctx.load_branch_log(reference).await });
            }
        }
        "branch_commits" => {
            let value = event.value.clone().unwrap_or_default();
            let item = value
                .get("item")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or(text);
            if value.get("kind").and_then(|v| v.as_str()) == Some("move") {
                // A commit dropped on another: the plan follows.
                let to = value.get("to").and_then(|v| v.as_str()).unwrap_or_default();
                ctx.with(|g| {
                    if let Some(plan) = &mut g.branch_plan {
                        crate::plan_edit::move_item(plan, &item, to);
                    }
                });
                ctx.render();
                return;
            }
            let ctrl = value.get("ctrl").and_then(|v| v.as_bool()).unwrap_or(false);
            let shift = value
                .get("shift")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let pick = ctx.with(|g| {
                let movable = |g: &crate::state::Git, sha: &str| {
                    g.branch_plan
                        .as_ref()
                        .is_some_and(|p| p.iter().any(|i| i.sha == sha))
                };
                if (ctrl || shift) && !movable(g, &item) {
                    return false;
                }
                if ctrl {
                    if let Some(i) = g.branch_marked.iter().position(|s| *s == item) {
                        g.branch_marked.remove(i);
                    } else {
                        g.branch_marked.push(item.clone());
                    }
                    g.branch_anchor = Some(item.clone());
                    false
                } else if shift {
                    let shown = crate::view::branch_shown(g);
                    let anchor = g.branch_anchor.clone().unwrap_or_else(|| item.clone());
                    let mut range = crate::plan_edit::range(&shown, &anchor, &item);
                    range.retain(|sha| movable(g, sha));
                    g.branch_marked = range;
                    false
                } else {
                    g.branch_marked = vec![item.clone()];
                    g.branch_anchor = Some(item.clone());
                    true
                }
            });
            ctx.render();
            if pick {
                let ctx = ctx.clone();
                p.spawn(async move { ctx.pick_branch_commit(item).await });
            }
        }
        "rebase:squash" | "rebase:fixup" | "rebase:drop" | "rebase:reset" => {
            // From the menu of a row that is not among those picked: that
            // row alone.
            if let Some(row) = event
                .value
                .as_ref()
                .and_then(|v| v.get("item"))
                .and_then(|v| v.as_str())
            {
                let row = row.to_string();
                ctx.with(|g| {
                    if !g.branch_marked.contains(&row) {
                        g.branch_marked = vec![row.clone()];
                        g.branch_anchor = Some(row);
                    }
                });
            }
            ctx.with(|g| {
                let marked = g.branch_marked.clone();
                let orig = g.branch_plan_orig.clone();
                let Some(plan) = &mut g.branch_plan else {
                    return;
                };
                match action {
                    "rebase:squash" => {
                        crate::plan_edit::fold(plan, &marked, history::PlanAction::Squash);
                    }
                    "rebase:fixup" => {
                        crate::plan_edit::fold(plan, &marked, history::PlanAction::Fixup);
                    }
                    "rebase:drop" => crate::plan_edit::toggle_drop(plan, &marked),
                    _ => *plan = orig,
                }
            });
            ctx.render();
        }
        "confirm:rebase:run" => {
            let Some((base, plan, reference, current)) = ctx.with(|g| {
                Some((
                    g.branch_plan_base.clone(),
                    g.branch_plan.clone()?,
                    g.reference.clone()?,
                    g.status
                        .as_ref()
                        .map(|s| s.branch.clone())
                        .unwrap_or_default(),
                ))
            }) else {
                return;
            };
            let name = reference
                .strip_prefix("b:")
                .unwrap_or(&reference)
                .to_string();
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let ok_flag = done.clone();
                let target = name.clone();
                ctx2.act(t!("git.rebase").to_string(), async {
                    let repo = ctx2.repo().ok_or_else(String::new)?;
                    // Another branch: gone to for the rebase, then left.
                    let elsewhere = !current.is_empty() && current != target;
                    if elsewhere {
                        history::checkout_ref(&repo, &target).await?;
                    }
                    history::interactive_rebase(&repo, base.as_deref(), &plan).await?;
                    if elsewhere {
                        history::checkout_ref(&repo, &current).await?;
                    }
                    ok_flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    Ok(t!("git.rebased_push", name = target.as_str()).to_string())
                })
                .await;
                if done.load(std::sync::atomic::Ordering::SeqCst) {
                    ctx2.with(|g| g.force_push_offer = Some(name));
                }
                ctx2.load_branch_log(reference).await;
            });
        }
        "branch_files" => {
            let (Some(sha), files) = ctx.with(|g| (g.branch_pick.clone(), g.branch_files.clone()))
            else {
                return;
            };
            let start = files.iter().position(|c| c.path == text).unwrap_or(0);
            let files = files
                .into_iter()
                .map(|c| (Source::Commit(sha.clone()), c))
                .collect();
            let ctx = ctx.clone();
            p.spawn(async move { ctx.show_in_panel(Tab::Branches, files, start).await });
        }
        "branch_filter" => {
            ctx.with(|g| g.branch_filter = text);
            ctx.render();
        }
        "ref_name" => ctx.with(|g| g.ref_name = text),
        "tag_message" => ctx.with(|g| g.tag_message = text),
        "ref:create" | "ref:rename" | "ref:tag" => {
            ctx.with(|g| {
                g.ref_dialog = Some(match action {
                    "ref:create" => RefDialog::Create,
                    "ref:rename" => RefDialog::Rename,
                    _ => RefDialog::Tag,
                });
                g.ref_name = if action == "ref:rename" {
                    g.reference
                        .as_deref()
                        .map(ref_name)
                        .unwrap_or_default()
                        .to_string()
                } else {
                    String::new()
                };
                g.tag_message.clear();
            });
            ctx.render();
        }
        "ref_dialog:cancel" => {
            ctx.with(|g| g.ref_dialog = None);
            ctx.render();
        }
        "ref_dialog:ok" => ref_dialog_ok(p, ctx),
        a if a.starts_with("ref:") || a.starts_with("confirm:ref:") => ref_action(p, ctx, a),

        // ── Tools ──────────────────────────────────────────────────────
        "tool" => {
            ctx.with(|g| {
                if let Some(tool) = Tool::ALL.into_iter().find(|t| t.label() == text) {
                    g.tool = tool;
                }
            });
            ctx.render();
            tool_opened(p, ctx);
        }
        a => tool_event(p, ctx, host, a, text, checked),
    }
}

fn first_line(message: &str) -> &str {
    message.lines().next().unwrap_or_default()
}

fn ref_name(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, n)| n)
}

fn file_action(p: &GitPlugin, ctx: &Ctx, host: &Host, action: &str, staged: bool, change: Change) {
    let path = change.path.clone();
    match action {
        "file:stage" => act(
            p,
            ctx,
            t!("git.stage").to_string(),
            move |repo| async move { ok(git::stage(&repo, &[path]).await, t!("git.file_staged")) },
        ),
        "file:unstage" => {
            let paths = git::index_paths(&change);
            act(
                p,
                ctx,
                t!("git.unstage").to_string(),
                move |repo| async move {
                    ok(git::unstage(&repo, &paths).await, t!("git.file_unstaged"))
                },
            );
        }
        "confirm:file:rollback" => {
            if !ctx.with(|g| g.confirm(action)) {
                // Rolled back from the index, the file goes back to HEAD:
                // what was changed since it was staged goes too, and that is
                // said before the yes.
                ctx.with(|g| {
                    if staged && g.change(false, &path).is_some() {
                        g.notice = Some((
                            t!("git.rollback_both", file = path.as_str()).to_string(),
                            true,
                        ));
                    }
                });
                ctx.render();
                return;
            }
            act(
                p,
                ctx,
                t!("git.rollback").to_string(),
                move |repo| async move { ok(git::rollback(&repo, &change, staged).await, "") },
            );
        }
        "confirm:file:delete" => {
            if !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            act(
                p,
                ctx,
                t!("git.delete").to_string(),
                move |repo| async move { ok(git::delete(&repo, &change).await, "") },
            );
        }
        "file:stash" => act(
            p,
            ctx,
            t!("git.stash_file").to_string(),
            move |repo| async move { ok(git::stash_file(&repo, &path, &path).await, "") },
        ),
        "file:ignore" => act(
            p,
            ctx,
            t!("git.ignore_file").to_string(),
            move |repo| async move {
                git::ignore_file(&repo, &path).await.map(|untracked| {
                    if untracked {
                        t!("git.file_ignored_untracked").to_string()
                    } else {
                        t!("git.file_ignored").to_string()
                    }
                })
            },
        ),
        "file:open" => {
            if let Some(repo) = ctx.repo() {
                let file = repo.join(&path);
                if file.is_file() {
                    let _ = host.open_file(file, None);
                } else {
                    host.error(t!("git.file_gone"));
                }
            }
        }
        "file:diff" => show_change(p, ctx, staged, &path),
        "file:history" => {
            ctx.with(|g| {
                g.log_path = Some(path);
                g.log_rev = "HEAD".into();
                g.tab = Tab::Log;
                g.selected.clear();
            });
            refresh(p, ctx);
        }
        "file:commit_only" => commit(p, ctx, false, Some(path)),
        _ => {}
    }
}

fn commit(p: &GitPlugin, ctx: &Ctx, then_push: bool, only: Option<String>) {
    let (message, amend, options, staged) = ctx.with(|g| {
        (
            g.message.trim().to_string(),
            g.amend,
            g.options.clone(),
            g.status.as_ref().is_some_and(|s| !s.staged.is_empty()),
        )
    });
    if message.is_empty() {
        ctx.with(|g| g.say(Err(t!("git.empty_message").to_string())));
        ctx.render();
        return;
    }
    if !staged && !amend && only.is_none() {
        ctx.with(|g| g.say(Err(t!("git.err_nothing_staged").to_string())));
        ctx.render();
        return;
    }
    let branch = ctx.with(|g| {
        g.status
            .as_ref()
            .map(|s| (s.branch.clone(), s.upstream.is_some()))
    });
    let ctx2 = ctx.clone();
    act(
        p,
        ctx,
        t!("git.commit").to_string(),
        move |repo| async move {
            let done = match &only {
                Some(path) => git::commit_only(&repo, &message, amend, path, &options).await,
                None => git::commit(&repo, &message, amend, &options).await,
            };
            done?;
            ctx2.with(|g| {
                g.message.clear();
                g.amend = false;
            });
            if !then_push {
                return Ok(t!("git.committed").to_string());
            }
            let Some((branch, upstream)) = branch else {
                return Ok(t!("git.committed").to_string());
            };
            match git::push(&repo, &branch, upstream).await {
                Ok(()) => Ok(t!("git.committed_pushed").to_string()),
                Err(e) => Err(format!("{} {e}", t!("git.commit_push_failed"))),
            }
        },
    );
}

fn log_action(p: &GitPlugin, ctx: &Ctx, host: &Host, action: &str) {
    let Some(commit) = ctx.with(|g| g.commit().cloned()) else {
        return;
    };
    let shas = ctx.with(|g| g.selected.clone());
    let sha = commit.sha.clone();
    let open = |dialog: Dialog, text: String| {
        ctx.with(|g| {
            g.dialog = Some(dialog);
            g.dialog_text = text;
        });
        ctx.render();
    };
    match action {
        "log:checkout" => act(
            p,
            ctx,
            t!("git.checkout").to_string(),
            move |repo| async move { ok(history::checkout_ref(&repo, &sha).await, "") },
        ),
        "log:branch" => open(Dialog::Branch, String::new()),
        "log:tag" => open(Dialog::Tag, String::new()),
        "log:reset" => open(Dialog::Reset, String::new()),
        "log:reword" => {
            let message = ctx.with(|g| g.commit_message.clone());
            open(Dialog::Reword, message);
        }
        "log:squash" => {
            let message = ctx.with(|g| {
                g.selected
                    .iter()
                    .filter_map(|s| g.commits.iter().find(|c| &c.sha == s))
                    .map(|c| c.subject.clone())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            });
            open(Dialog::Squash, message);
        }
        "log:copy" => host.copy(sha),
        "log:diff_tree" => {
            let files = ctx.with(|g| g.commit_files.clone());
            let files = files
                .into_iter()
                .map(|c| (Source::Tree(sha.clone()), c))
                .collect();
            show_files(
                p,
                ctx,
                format!("tree:{sha}"),
                t!("git.diff_with_tree", name = short(&sha)).to_string(),
                files,
                0,
            );
        }
        "log:compare_two" => {
            if shas.len() != 2 {
                return;
            }
            let (a, b) = (shas[0].clone(), shas[1].clone());
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let Some(repo) = ctx2.repo() else {
                    return;
                };
                match history::range_files(&repo, &a, &b).await {
                    Ok(files) => {
                        let files = files
                            .into_iter()
                            .map(|c| (Source::Range(a.clone(), b.clone()), c))
                            .collect();
                        let tab = DiffTab {
                            title: format!("{} ↔ {}", short(&a), short(&b)),
                            files,
                            options: Default::default(),
                            start: 0,
                        };
                        ctx2.show_diffs(format!("range:{a}..{b}"), tab).await;
                    }
                    Err(e) => ctx2.host.error(e),
                }
            });
        }
        "confirm:log:revert" | "confirm:log:cherry_pick" | "confirm:log:drop" => {
            if !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let action = action.to_string();
            act(
                p,
                ctx,
                t!("git.tab_log").to_string(),
                move |repo| async move {
                    let result = match action.as_str() {
                        "confirm:log:revert" => history::revert(&repo, &shas).await,
                        "confirm:log:cherry_pick" => history::cherry_pick(&repo, &shas).await,
                        _ => history::drop_commits(&repo, &shas).await,
                    };
                    ok(result, "")
                },
            );
        }
        "log:fixup" | "log:squash_into" => {
            let squash = action == "log:squash_into";
            act(
                p,
                ctx,
                t!("git.fixup").to_string(),
                move |repo| async move { ok(tools::fixup(&repo, &sha, squash).await, "") },
            );
        }
        "log:rebase_from" => {
            let ctx2 = ctx.clone();
            let base = commit.parents.first().cloned();
            p.spawn(async move {
                let Some(repo) = ctx2.repo() else {
                    return;
                };
                match history::plan_from(&repo, base.as_deref()).await {
                    Ok(plan) => ctx2.with(|g| g.plan = Some((base, plan))),
                    Err(e) => ctx2.with(|g| g.say(Err(e))),
                }
                ctx2.render();
            });
        }
        "log:patch" => {
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let Some(repo) = ctx2.repo() else {
                    return;
                };
                match tools::commits_patch(&repo, &shas).await {
                    Ok(patch) => {
                        ctx2.with(|g| {
                            g.patch = patch;
                            g.tab = Tab::Tools;
                            g.tool = Tool::Patch;
                        });
                    }
                    Err(e) => ctx2.with(|g| g.say(Err(e))),
                }
                ctx2.render();
            });
        }
        _ => {}
    }
}

fn dialog_ok(p: &GitPlugin, ctx: &Ctx) {
    let (dialog, text, sha, shas, mode, file) = ctx.with(|g| {
        (
            g.dialog.take(),
            g.dialog_text.trim().to_string(),
            g.commit().map(|c| c.sha.clone()),
            g.selected.clone(),
            g.reset_mode.clone(),
            g.commit_file.clone(),
        )
    });
    let (Some(dialog), Some(sha)) = (dialog, sha) else {
        return;
    };
    act(
        p,
        ctx,
        t!("git.tab_log").to_string(),
        move |repo| async move {
            match dialog {
                Dialog::Branch => ok(
                    history::create_branch(&repo, &text, Some(&sha)).await,
                    t!("git.branch_created", name = text.as_str()),
                ),
                Dialog::Tag => {
                    let (name, message) = match text.split_once('\n') {
                        Some((n, m)) => (n.trim().to_string(), Some(m.trim().to_string())),
                        None => (text.clone(), None),
                    };
                    ok(
                        history::create_tag(&repo, &name, Some(&sha), message.as_deref()).await,
                        t!("git.tag_created", name = name.as_str()),
                    )
                }
                Dialog::Reword => ok(history::reword(&repo, &sha, &text).await, ""),
                Dialog::Extract => {
                    let paths: Vec<String> = file.into_iter().collect();
                    ok(
                        tools::extract_from_commit(&repo, &sha, &paths, &text).await,
                        "",
                    )
                }
                Dialog::Squash => ok(history::squash_commits(&repo, &shas, &text).await, ""),
                Dialog::Reset => {
                    let mode = match mode.as_str() {
                        "soft" => git::ResetMode::Soft,
                        "hard" => git::ResetMode::Hard,
                        _ => git::ResetMode::Mixed,
                    };
                    ok(git::reset(&repo, &sha, mode).await, "")
                }
            }
        },
    );
}

fn ref_action(p: &GitPlugin, ctx: &Ctx, action: &str) {
    let Some(id) = ctx.with(|g| g.reference.clone()) else {
        return;
    };
    let name = ref_name(&id).to_string();
    let kind = id.split(':').next().unwrap_or_default().to_string();
    let branch = ctx.with(|g| g.refs.branches.iter().find(|b| b.name == name).cloned());
    if action.starts_with("confirm:") && !ctx.with(|g| g.confirm(action)) {
        ctx.render();
        return;
    }
    let settings = ctx.with(|g| g.settings.clone());
    match action {
        "ref:log" => {
            ctx.with(|g| {
                g.log_rev = name;
                g.tab = Tab::Log;
                g.selected.clear();
            });
            refresh(p, ctx);
        }
        "ref:compare" => {
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let Some(repo) = ctx2.repo() else {
                    return;
                };
                match history::tree_diff_files(&repo, &name).await {
                    Ok(files) => {
                        let files = files
                            .into_iter()
                            .map(|c| (Source::Tree(name.clone()), c))
                            .collect();
                        let tab = DiffTab {
                            title: t!("git.diff_with_tree", name = name.as_str()).to_string(),
                            files,
                            options: Default::default(),
                            start: 0,
                        };
                        ctx2.show_diffs(format!("tree:{name}"), tab).await;
                    }
                    Err(e) => ctx2.host.error(e),
                }
            });
        }
        _ => {
            let action = action.trim_start_matches("confirm:").to_string();
            act(
                p,
                ctx,
                t!("git.tab_branches").to_string(),
                move |repo| async move {
                    let result = match action.as_str() {
                        "ref:checkout" => match &branch {
                            Some(b) => history::checkout(&repo, b).await,
                            None => history::checkout_ref(&repo, &name).await,
                        },
                        "ref:merge" => git::merge_branch(&repo, &name, settings.merge()).await,
                        "ref:rebase" => git::rebase_onto(&repo, &name).await,
                        "ref:pull" => match name.split_once('/') {
                            Some((remote, b)) if kind == "r" => {
                                git::pull(&repo, settings.pull(), Some((remote, b))).await
                            }
                            _ => git::pull(&repo, settings.pull(), None).await,
                        },
                        "ref:fetch" => git::fetch(&repo).await,
                        "ref:push" | "ref:force_push" => {
                            let upstream = branch.as_ref().and_then(|b| b.upstream.clone());
                            history::push_branch(
                                &repo,
                                &name,
                                upstream.as_deref(),
                                action == "ref:force_push",
                            )
                            .await
                        }
                        "ref:push_tag" => history::push_tag(&repo, &name).await,
                        "ref:delete_remote_tag" => history::delete_remote_tag(&repo, &name).await,
                        "ref:delete" => match kind.as_str() {
                            "t" => history::delete_tag(&repo, &name).await,
                            "r" => history::delete_remote_branch(&repo, &name).await,
                            _ => history::delete_branch(&repo, &name, false).await,
                        },
                        "ref:force_delete" => history::delete_branch(&repo, &name, true).await,
                        _ => Ok(()),
                    };
                    match result {
                        Err(e) if e == history::NOT_MERGED => {
                            Err(t!("git.branch_not_merged", name = name.as_str()).to_string())
                        }
                        other => ok(other, ""),
                    }
                },
            );
        }
    }
}

fn ref_dialog_ok(p: &GitPlugin, ctx: &Ctx) {
    let (dialog, name, message, id) = ctx.with(|g| {
        (
            g.ref_dialog.take(),
            g.ref_name.trim().to_string(),
            g.tag_message.trim().to_string(),
            g.reference.clone(),
        )
    });
    let Some(dialog) = dialog else {
        return;
    };
    if name.is_empty() || name.starts_with('-') {
        ctx.with(|g| g.say(Err(t!("git.err_branch_name").to_string())));
        ctx.render();
        return;
    }
    let from = id.as_deref().map(ref_name).map(str::to_string);
    act(
        p,
        ctx,
        t!("git.tab_branches").to_string(),
        move |repo| async move {
            match dialog {
                RefDialog::Create => ok(
                    history::create_branch(&repo, &name, from.as_deref()).await,
                    t!("git.branch_created", name = name.as_str()),
                ),
                RefDialog::Rename => {
                    let Some(old) = from else {
                        return Ok(String::new());
                    };
                    ok(tools::rename_branch(&repo, &old, &name).await, "")
                }
                RefDialog::Tag => {
                    let message = (!message.is_empty()).then_some(message.as_str());
                    ok(
                        history::create_tag(&repo, &name, from.as_deref(), message).await,
                        t!("git.tag_created", name = name.as_str()),
                    )
                }
            }
        },
    );
}

/// A tool was shown: what it needs is read.
/// The files of the working tree that differ from `reference` (in the folder
/// `scope` only), in a tab of diffs; said when there are none.
async fn compare_tree(ctx: &Ctx, root: &std::path::Path, reference: &str, scope: Option<String>) {
    match history::tree_diff_files_in(root, reference, scope.as_deref()).await {
        Ok(files) if files.is_empty() => {
            ctx.host
                .notify(t!("git.tree_same", name = reference).to_string());
        }
        Ok(files) => {
            let files = files
                .into_iter()
                .map(|c| (Source::Tree(reference.to_string()), c))
                .collect();
            let tab = DiffTab {
                title: t!("git.diff_with_tree", name = reference).to_string(),
                files,
                options: Default::default(),
                start: 0,
            };
            let at = scope.unwrap_or_default();
            ctx.show_diffs(format!("tree:{reference}:{at}"), tab).await;
        }
        Err(e) => ctx.host.error(e),
    }
}

fn tool_opened(p: &GitPlugin, ctx: &Ctx) {
    let tool = ctx.with(|g| g.tool);
    let ctx = ctx.clone();
    p.spawn(async move {
        let repo = ctx.repo();
        match tool {
            Tool::Push | Tool::Remotes => {
                let Some(repo) = repo else {
                    return;
                };
                let remotes = tools::remotes(&repo).await.unwrap_or_default();
                let remote = git::default_remote(&repo).await;
                ctx.with(|g| {
                    g.remotes = remotes;
                    if let Some(status) = &g.status {
                        if g.push.source.is_empty() || g.push.source != status.branch {
                            g.push.source = status.branch.clone();
                            g.push.target = status
                                .upstream
                                .as_deref()
                                .and_then(|u| u.split_once('/'))
                                .map_or(status.branch.clone(), |(_, b)| b.to_string());
                            g.push.set_upstream = status.upstream.is_none();
                        }
                    }
                    if g.push.remote.is_empty() {
                        g.push.remote = remote;
                    }
                });
                let (source, target) = ctx.with(|g| {
                    let target = format!("{}/{}", g.push.remote, g.push.target);
                    let known = g.refs.branches.iter().any(|b| b.remote && b.name == target);
                    (g.push.source.clone(), known.then_some(target))
                });
                if !source.is_empty() {
                    let outgoing = tools::outgoing(&repo, &source, target.as_deref())
                        .await
                        .unwrap_or_default();
                    ctx.with(|g| g.outgoing = outgoing);
                }
            }
            Tool::Merge | Tool::Rebase => {
                if let Some(repo) = repo {
                    let refs = history::refs(&repo).await.unwrap_or_default();
                    ctx.with(|g| g.refs = refs);
                }
            }
            Tool::Trees => {
                let Some(repo) = repo else {
                    return;
                };
                let submodules = tools::submodules(&repo).await.unwrap_or_default();
                let worktrees = tools::worktrees(&repo).await.unwrap_or_default();
                ctx.with(|g| {
                    g.submodules = submodules;
                    g.worktrees = worktrees;
                });
            }
            Tool::Repos => {
                let lines = repo_lines(&ctx.with(|g| g.workspace.clone())).await;
                ctx.with(|g| g.repos = lines);
            }
            Tool::Bisect => {
                let Some(repo) = repo else {
                    return;
                };
                let current = tools::bisect_current(&repo).await;
                ctx.with(|g| {
                    // What was found stays on show until the search ends.
                    let same = matches!(
                        (&g.bisect, &current),
                        (Some(old), Some(new)) if old.current == new.current
                    );
                    if !same {
                        g.bisect = current;
                    }
                });
            }
            Tool::Identity => {
                let Some(repo) = repo else {
                    return;
                };
                let who = tools::identity(&repo).await;
                ctx.with(|g| show_identity(g, who));
            }
            Tool::Patch | Tool::Clean | Tool::Clone | Tool::File => {}
        }
        ctx.render();
    });
}

/// The identity read, in the panel and in its fields.
fn show_identity(g: &mut crate::state::Git, who: tools::Identity) {
    g.identity_name = who.name.clone();
    g.identity_email = who.email.clone();
    g.identity_key = who.signing_key.clone();
    g.identity = who;
}

/// Changes the submodules or the worktrees, then lists them again.
fn trees_action<F>(p: &GitPlugin, ctx: &Ctx, label: String, op: impl FnOnce(PathBuf) -> F)
where
    F: Future<Output = Result<(), String>> + Send + 'static,
{
    let Some(repo) = ctx.repo() else {
        return;
    };
    let work = op(repo.clone());
    let ctx2 = ctx.clone();
    act(p, ctx, label, move |_| async move {
        let result = work.await;
        let submodules = tools::submodules(&repo).await.unwrap_or_default();
        let worktrees = tools::worktrees(&repo).await.unwrap_or_default();
        ctx2.with(|g| {
            g.submodules = submodules;
            g.worktrees = worktrees;
        });
        ok(result, "")
    });
}

/// A step of the search for a fault: what git checked out is shown.
fn bisect_action<F>(p: &GitPlugin, ctx: &Ctx, op: impl FnOnce(PathBuf) -> F)
where
    F: Future<Output = Result<Option<tools::Bisect>, String>> + Send + 'static,
{
    let ctx2 = ctx.clone();
    act(p, ctx, t!("git.bisect_title").to_string(), move |repo| {
        let work = op(repo);
        async move {
            let state = work.await?;
            ctx2.with(|g| g.bisect = state);
            Ok(String::new())
        }
    });
}

/// A change of the identity, then it is read again.
fn identity_action<F>(p: &GitPlugin, ctx: &Ctx, op: impl FnOnce(PathBuf) -> F)
where
    F: Future<Output = Result<(), String>> + Send + 'static,
{
    let Some(repo) = ctx.repo() else {
        return;
    };
    let work = op(repo.clone());
    let ctx2 = ctx.clone();
    act(
        p,
        ctx,
        t!("git.identity_title").to_string(),
        move |_| async move {
            work.await?;
            let who = tools::identity(&repo).await;
            ctx2.with(|g| show_identity(g, who));
            Ok(t!("git.identity_saved").to_string())
        },
    );
}

/// The repositories of the projects: each project, and the folders right
/// in it that are repositories of their own.
async fn repo_lines(workspace: &[PathBuf]) -> Vec<RepoLine> {
    let mut roots: Vec<PathBuf> = Vec::new();
    for dir in workspace {
        if let Some(root) = git::repo_root(dir).await {
            roots.push(root);
        }
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().join(".git").exists() {
                    roots.push(entry.path());
                }
            }
        }
    }
    roots.sort();
    roots.dedup();
    let mut lines = Vec::new();
    for root in roots {
        if let Ok(status) = git::status(&root, false).await {
            lines.push(RepoLine {
                branch: status.branch.clone(),
                ahead: status.ahead,
                behind: status.behind,
                changes: status.staged.len() + status.unstaged.len(),
                root,
            });
        }
    }
    lines
}

fn tool_event(p: &GitPlugin, ctx: &Ctx, host: &Host, action: &str, text: String, checked: bool) {
    match action {
        // Push
        "push_remote" => ctx.with(|g| g.push.remote = text),
        "push_target" => ctx.with(|g| g.push.target = text),
        "push_upstream" => {
            ctx.with(|g| g.push.set_upstream = checked);
            ctx.render();
        }
        "push_tags" => {
            ctx.with(|g| {
                if let Some((tags, _)) =
                    crate::ui::push_tags().into_iter().find(|(_, l)| *l == text)
                {
                    g.push.tags = tags;
                }
            });
            ctx.render();
        }
        "push:run" | "confirm:push:force" => {
            if action == "confirm:push:force" && !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let mut spec = ctx.with(|g| g.push.clone());
            spec.force = action == "confirm:push:force";
            let ctx2 = ctx.clone();
            act(p, ctx, t!("git.push").to_string(), move |repo| async move {
                match tools::push(&repo, &spec).await {
                    Ok(()) => Ok(t!("git.pushed").to_string()),
                    Err(e) if tools::is_rejected(&e) => {
                        ctx2.with(|g| g.armed = Some("rejected".into()));
                        Err(t!("git.rejected_text").to_string())
                    }
                    Err(e) => Err(e),
                }
            });
        }
        "push:merge" | "push:rebase" => {
            let spec = ctx.with(|g| g.push.clone());
            let mode = if action == "push:rebase" {
                git::PullMode::Rebase
            } else {
                git::PullMode::Merge
            };
            act(p, ctx, t!("git.push").to_string(), move |repo| async move {
                ok(
                    tools::update_and_push(&repo, &spec, mode).await,
                    t!("git.pushed"),
                )
            });
        }

        // The file in front
        "file_rev" | "file_rev_pick" => {
            // Drawn again: the branch shows as picked, Compare wakes up.
            ctx.with(|g| g.file_rev = text);
            ctx.render();
        }
        "rev:compare" | "confirm:rev:get" => {
            if action == "confirm:rev:get" && !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let (file, rev) = ctx.with(|g| {
                (
                    g.file_target.clone().or_else(|| g.current_file.clone()),
                    g.file_rev.trim().to_string(),
                )
            });
            let Some(file) = file else {
                return;
            };
            let get = action == "confirm:rev:get";
            if !get {
                // The diff opens behind: the dialog goes at once.
                ctx.with(|g| g.tools_open = false);
                host.close_tab(crate::TOOLS);
            }
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let Some(root) = git::repo_root(&file).await else {
                    ctx2.host.error(t!("git.file_no_repo"));
                    return;
                };
                let Some(inner) = relative(&root, &file) else {
                    return;
                };
                let rev = match git::verify_rev(&root, &rev).await {
                    Ok(_) => rev,
                    Err(e) if get => {
                        ctx2.with(|g| g.say(Err(e)));
                        ctx2.render();
                        return;
                    }
                    // The dialog is closed: the error is told on its own.
                    Err(e) => {
                        ctx2.host.error(e);
                        return;
                    }
                };
                let folder = file.is_dir();
                if get {
                    // A folder taken whole; the project's root is ".".
                    let what = if inner.is_empty() {
                        "."
                    } else {
                        inner.as_str()
                    };
                    let result = ok(
                        tools::get_from_revision(&root, &rev, what).await,
                        t!("git.file_got"),
                    );
                    ctx2.with(|g| g.say(result));
                    ctx2.refresh().await;
                    return;
                }
                if folder {
                    // Every file of the folder that differs, in one tab.
                    ctx2.with(|g| g.repo = Some(root.clone()));
                    let scope = Some(inner.clone()).filter(|p| !p.is_empty());
                    compare_tree(&ctx2, &root, &rev, scope).await;
                    return;
                }
                let change = Change {
                    path: inner.clone(),
                    from: None,
                    kind: git::Kind::Modified,
                };
                let tab = DiffTab {
                    title: t!("git.diff_with_tree", name = rev.as_str()).to_string(),
                    files: vec![(Source::Tree(rev.clone()), change)],
                    options: Default::default(),
                    start: 0,
                };
                ctx2.with(|g| g.repo = Some(root));
                ctx2.show_diffs(format!("file:{inner}@{rev}"), tab).await;
            });
        }
        "rev:history" => {
            let file = ctx.with(|g| g.file_target.clone().or_else(|| g.current_file.clone()));
            command(
                p,
                ctx,
                host,
                "git.file_history",
                &Context {
                    file,
                    workspace: Vec::new(),
                },
            );
        }
        "rev:lines" => command(
            p,
            ctx,
            host,
            "git.file_history_selection",
            &Context::default(),
        ),
        "rev:blame" => p.blame(),

        // Remotes
        "remotes" => {
            ctx.with(|g| {
                if let Some(r) = g.remotes.iter().find(|r| r.name == text).cloned() {
                    g.remote_edit = Some(r.name.clone());
                    g.remote_name = r.name;
                    g.remote_url = r.url;
                }
            });
            ctx.render();
        }
        "remote:new" => {
            ctx.with(|g| {
                g.remote_edit = None;
                g.remote_name.clear();
                g.remote_url.clear();
            });
            ctx.render();
        }
        "remote_name" => ctx.with(|g| g.remote_name = text),
        "remote_url" => ctx.with(|g| g.remote_url = text),
        "remote:save" | "confirm:remote:remove" => {
            if action == "confirm:remote:remove" && !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let (old, name, url) = ctx.with(|g| {
                (
                    g.remote_edit.clone(),
                    g.remote_name.trim().to_string(),
                    g.remote_url.trim().to_string(),
                )
            });
            let remove = action == "confirm:remote:remove";
            let ctx2 = ctx.clone();
            act(
                p,
                ctx,
                t!("git.remotes").to_string(),
                move |repo| async move {
                    let result = match (&old, remove) {
                        (Some(old), true) => tools::remove_remote(&repo, old).await,
                        (Some(old), false) => tools::edit_remote(&repo, old, &name, &url).await,
                        (None, _) => tools::add_remote(&repo, &name, &url).await,
                    };
                    let remotes = tools::remotes(&repo).await.unwrap_or_default();
                    ctx2.with(|g| {
                        g.remotes = remotes;
                        g.remote_edit = None;
                        g.remote_name.clear();
                        g.remote_url.clear();
                    });
                    ok(result, "")
                },
            );
        }

        // Patches
        "patch:local" | "patch:commits" => {
            let shas = ctx.with(|g| g.selected.clone());
            let local = action == "patch:local";
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let Some(repo) = ctx2.repo() else {
                    return;
                };
                let patch = if local {
                    tools::local_patch(&repo).await
                } else {
                    tools::commits_patch(&repo, &shas).await
                };
                ctx2.with(|g| match patch {
                    Ok(patch) if patch.trim().is_empty() => {
                        g.say(Err(t!("git.err_empty_patch").to_string()))
                    }
                    Ok(patch) => g.patch = patch,
                    Err(e) => g.say(Err(e)),
                });
                ctx2.render();
            });
        }
        "patch_text" => ctx.with(|g| g.patch = text),
        "patch:copy" => {
            host.copy(ctx.with(|g| g.patch.clone()));
            ctx.with(|g| g.say(Ok(t!("git.patch_copied").to_string())));
            ctx.render();
        }
        "patch:save" => {
            let patch = ctx.with(|g| g.patch.clone());
            let ctx2 = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                if let Ok(true) = host.save_file("changes.patch", patch) {
                    ctx2.with(|g| g.say(Ok(t!("git.patch_saved").to_string())));
                    ctx2.render();
                }
            });
        }
        "patch:apply_file" => {
            let ctx2 = ctx.clone();
            let host = host.clone();
            p.spawn(async move {
                let Ok(Some(file)) = host.pick_file(t!("git.patch_apply"), &["patch", "diff"])
                else {
                    return;
                };
                match std::fs::read_to_string(&file) {
                    Ok(text) => {
                        ctx2.with(|g| g.patch = text.clone());
                        apply_patch_now(&ctx2, text).await;
                    }
                    Err(e) => {
                        ctx2.with(|g| g.say(Err(e.to_string())));
                        ctx2.render();
                    }
                }
            });
        }
        "patch:apply" => {
            let text = ctx.with(|g| g.patch.clone());
            let ctx2 = ctx.clone();
            p.spawn(async move { apply_patch_now(&ctx2, text).await });
        }

        // Merge and rebase with options
        "merge_branch" => {
            ctx.with(|g| g.merge_branch = text);
            ctx.render();
        }
        "merge_mode" => {
            ctx.with(|g| {
                if let Some(mode) = crate::ui::MERGE_MODES.iter().find(|(_, l)| l() == text) {
                    g.merge.mode = match mode.0 {
                        "no-ff" => git::MergeMode::NoFastForward,
                        "ff-only" => git::MergeMode::FastForwardOnly,
                        "squash" => git::MergeMode::Squash,
                        _ => git::MergeMode::Default,
                    };
                }
            });
            ctx.render();
        }
        "merge_no_commit" | "merge_no_verify" | "merge_unrelated" => {
            ctx.with(|g| match action {
                "merge_no_commit" => g.merge.no_commit = checked,
                "merge_no_verify" => g.merge.no_verify = checked,
                _ => g.merge.allow_unrelated = checked,
            });
            ctx.render();
        }
        "merge_message" => ctx.with(|g| g.merge.message = text),
        "merge:run" => {
            let (branch, options) = ctx.with(|g| (g.merge_branch.clone(), g.merge.clone()));
            if branch.is_empty() {
                return;
            }
            act(
                p,
                ctx,
                t!("git.merge").to_string(),
                move |repo| async move { ok(tools::merge(&repo, &branch, &options).await, "") },
            );
        }
        "rebase_branch" => {
            ctx.with(|g| g.rebase_branch = text);
            ctx.render();
        }
        "rebase_onto" => ctx.with(|g| g.rebase.onto = text),
        "rebase_merges" | "rebase_keep_empty" | "rebase_root" | "rebase_update_refs"
        | "rebase_autosquash" => {
            ctx.with(|g| {
                let o = &mut g.rebase;
                match action {
                    "rebase_merges" => o.rebase_merges = checked,
                    "rebase_keep_empty" => o.keep_empty = checked,
                    "rebase_root" => o.root = checked,
                    "rebase_update_refs" => o.update_refs = checked,
                    _ => o.autosquash = checked,
                }
            });
            ctx.render();
        }
        "confirm:rebase:run" => {
            let (branch, options) = ctx.with(|g| (g.rebase_branch.clone(), g.rebase.clone()));
            if branch.is_empty() && !options.root {
                return;
            }
            act(
                p,
                ctx,
                t!("git.rebase").to_string(),
                move |repo| async move { ok(tools::rebase(&repo, &branch, &options).await, "") },
            );
        }

        // Clean
        "clean_ignored" => {
            ctx.with(|g| {
                g.clean_ignored = checked;
                g.clean.clear();
            });
            ctx.render();
        }
        "clean:preview" => {
            let ignored = ctx.with(|g| g.clean_ignored);
            let ctx2 = ctx.clone();
            p.spawn(async move {
                let Some(repo) = ctx2.repo() else {
                    return;
                };
                match tools::clean_preview(&repo, ignored).await {
                    Ok(files) if files.is_empty() => {
                        ctx2.with(|g| g.say(Ok(t!("git.clean_nothing").to_string())))
                    }
                    Ok(files) => ctx2.with(|g| g.clean = files),
                    Err(e) => ctx2.with(|g| g.say(Err(e))),
                }
                ctx2.render();
            });
        }
        "confirm:clean:run" => {
            if !ctx.with(|g| g.confirm(action)) {
                ctx.render();
                return;
            }
            let ignored = ctx.with(|g| {
                g.clean.clear();
                g.clean_ignored
            });
            act(
                p,
                ctx,
                t!("git.clean_title").to_string(),
                move |repo| async move { ok(tools::clean_run(&repo, ignored).await, "") },
            );
        }

        // Submodules and worktrees
        "trees:update" => {
            let ctx2 = ctx.clone();
            act(
                p,
                ctx,
                t!("git.submodules_update").to_string(),
                move |repo| async move {
                    let result = tools::submodules_update(&repo).await;
                    let submodules = tools::submodules(&repo).await.unwrap_or_default();
                    ctx2.with(|g| g.submodules = submodules);
                    ok(result, "")
                },
            );
        }
        "submodule_url" => ctx.with(|g| g.submodule_url = text),
        "submodule_path" => ctx.with(|g| g.submodule_path = text),
        "submodule:add" => {
            let (url, path) = ctx.with(|g| (g.submodule_url.clone(), g.submodule_path.clone()));
            trees_action(
                p,
                ctx,
                t!("git.submodule_add").to_string(),
                move |repo| async move { tools::submodule_add(&repo, &url, &path).await },
            );
        }
        "worktree_folder" => ctx.with(|g| g.worktree_folder = text),
        "worktree_branch" => ctx.with(|g| g.worktree_branch = text),
        "worktree_new" => {
            ctx.with(|g| g.worktree_new = checked);
            ctx.render();
        }
        "worktree:add" => {
            let (folder, branch, new) = ctx.with(|g| {
                (
                    g.worktree_folder.clone(),
                    g.worktree_branch.clone(),
                    g.worktree_new,
                )
            });
            trees_action(
                p,
                ctx,
                t!("git.worktree_add").to_string(),
                move |repo| async move { tools::worktree_add(&repo, &folder, &branch, new).await },
            );
        }
        a if a.starts_with("confirm:worktree:") => {
            if !ctx.with(|g| g.confirm(a)) {
                ctx.render();
                return;
            }
            let rest = a.trim_start_matches("confirm:worktree:");
            let Some((how, path)) = rest.split_once(':') else {
                return;
            };
            let force = how == "force";
            let folder = PathBuf::from(path);
            let ctx2 = ctx.clone();
            trees_action(
                p,
                ctx,
                t!("git.worktree_remove").to_string(),
                move |repo| async move {
                    let result = tools::worktree_remove(&repo, &folder, force).await;
                    let kept = result.is_err().then_some(folder);
                    ctx2.with(|g| g.worktree_kept = kept);
                    result
                },
            );
        }

        // Bisect
        "bisect_good" => {
            ctx.with(|g| g.bisect_good = text);
            ctx.render();
        }
        "bisect_bad" => ctx.with(|g| g.bisect_bad = text),
        "bisect:start" => {
            let (bad, good) = ctx.with(|g| (g.bisect_bad.clone(), g.bisect_good.clone()));
            bisect_action(p, ctx, move |repo| async move {
                tools::bisect_start(&repo, &bad, &good).await.map(Some)
            });
        }
        "bisect:good" | "bisect:bad" | "bisect:skip" => {
            let verdict = match action {
                "bisect:good" => tools::Verdict::Good,
                "bisect:bad" => tools::Verdict::Bad,
                _ => tools::Verdict::Skip,
            };
            bisect_action(p, ctx, move |repo| async move {
                tools::bisect_mark(&repo, verdict).await.map(Some)
            });
        }
        "bisect:stop" => bisect_action(p, ctx, |repo| async move {
            tools::bisect_stop(&repo).await.map(|_| None)
        }),

        // Identity
        "identity_name" => ctx.with(|g| g.identity_name = text),
        "identity_email" => ctx.with(|g| g.identity_email = text),
        "identity_key" => ctx.with(|g| g.identity_key = text),
        "identity:save" => {
            let (name, email) = ctx.with(|g| (g.identity_name.clone(), g.identity_email.clone()));
            identity_action(p, ctx, move |repo| async move {
                tools::set_identity(&repo, &name, &email).await
            });
        }
        "identity:clear" => {
            identity_action(
                p,
                ctx,
                |repo| async move { tools::clear_identity(&repo).await },
            )
        }
        "identity:key" => {
            let key = ctx.with(|g| g.identity_key.clone());
            identity_action(p, ctx, move |repo| async move {
                tools::set_signing_key(&repo, &key).await
            });
        }
        "identity_sign_all" => identity_action(p, ctx, move |repo| async move {
            tools::set_sign_all(&repo, checked).await
        }),

        "worktrees" | "repos" => {
            let root = PathBuf::from(&text);
            ctx.with(|g| {
                g.repo = Some(root);
                g.tab = Tab::Commit;
                g.selected.clear();
                g.picked = None;
            });
            refresh(p, ctx);
        }

        // Clone
        "clone_url" => ctx.with(|g| g.clone_url = text),
        "clone_dest" => ctx.with(|g| g.clone_dest = text),
        "clone:run" => {
            let (url, dest) = ctx.with(|g| {
                (
                    g.clone_url.trim().to_string(),
                    g.clone_dest.trim().to_string(),
                )
            });
            if url.is_empty() {
                ctx.with(|g| g.say(Err(t!("git.err_clone_url").to_string())));
                ctx.render();
                return;
            }
            let dest = PathBuf::from(dest);
            if dest.as_os_str().is_empty()
                || dest.exists()
                || !dest
                    .parent()
                    .is_some_and(|p| p.as_os_str().is_empty() || p.is_dir())
            {
                ctx.with(|g| g.say(Err(t!("git.err_clone_dest").to_string())));
                ctx.render();
                return;
            }
            let ctx2 = ctx.clone();
            p.spawn(async move {
                ctx2.with(|g| g.busy = Some(t!("git.cloning").to_string()));
                ctx2.render();
                let result = tools::clone_repo(&url, &dest).await;
                ctx2.with(|g| {
                    g.busy = None;
                    match result {
                        Ok(()) => {
                            g.repo = Some(dest.clone());
                            g.tab = Tab::Commit;
                            g.clone_url.clear();
                            g.clone_dest.clear();
                            g.say(Ok(
                                t!("git.cloned_in", dir = dest.display().to_string()).to_string()
                            ));
                        }
                        Err(e) => g.say(Err(e)),
                    }
                });
                ctx2.refresh().await;
            });
        }

        // Repositories of the projects
        "repos:fetch" | "repos:pull" | "repos:push" => {
            let (lines, mode) = ctx.with(|g| (g.repos.clone(), g.settings.pull()));
            let action = action.to_string();
            let ctx2 = ctx.clone();
            act(p, ctx, t!("git.repos").to_string(), move |_| async move {
                let mut said = Vec::new();
                for line in &lines {
                    let name = line
                        .root
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let result = match action.as_str() {
                        "repos:fetch" => git::fetch(&line.root).await,
                        "repos:pull" => git::pull(&line.root, mode, None).await,
                        _ => {
                            let upstream = git::status(&line.root, false)
                                .await
                                .is_ok_and(|s| s.upstream.is_some());
                            git::push(&line.root, &line.branch, upstream).await
                        }
                    };
                    said.push(match result {
                        Ok(()) => t!("git.repo_done", name = name.as_str()).to_string(),
                        Err(e) => format!("{name}: {e}"),
                    });
                }
                let workspace = ctx2.with(|g| g.workspace.clone());
                let lines = repo_lines(&workspace).await;
                ctx2.with(|g| g.repos = lines);
                Ok(said.join(" · "))
            });
        }
        _ => {}
    }
}

/// The file as it was before the commit of the line of the cursor, in a
/// tab of its own, with its blame.
async fn blame_previous(ctx: &Ctx, host: &Host) {
    let Ok(file) = host.active_file() else {
        return;
    };
    let line = file.lines.map_or(0, |(first, _)| first.saturating_sub(1));
    let Some(blame) = ctx.with(|g| g.blame.clone()) else {
        return;
    };
    let Some(sha) = blame
        .shas
        .get(line)
        .filter(|s| !s.chars().all(|c| c == '0'))
        .cloned()
    else {
        return;
    };
    let rev = format!("{sha}^");
    let options = ctx.with(|g| g.blame_options.clone());
    let found = async {
        let lines = history::blame_with(&blame.repo, Some(&rev), &blame.relative, &options).await?;
        let text = history::file_at(&blame.repo, &rev, &blame.relative).await?;
        Ok::<_, String>((lines, text))
    };
    match found.await {
        Ok((lines, text)) => {
            let name = blame.relative.rsplit('/').next().unwrap_or(&blame.relative);
            let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
            let title = format!("{name} @ {}", short(&sha));
            match host.open_text(title, text, extension) {
                Ok(path) => {
                    host.annotate(&path, Some(crate::annotations(&lines)));
                    ctx.with(|g| {
                        g.blame = Some(crate::state::Blame {
                            path,
                            repo: blame.repo.clone(),
                            relative: blame.relative.clone(),
                            shas: lines.iter().map(|l| l.sha.clone()).collect(),
                        })
                    });
                }
                Err(e) => host.error(e.message),
            }
        }
        Err(e) => host.error(e),
    }
}

async fn apply_patch_now(ctx: &Ctx, text: String) {
    let Some(repo) = ctx.repo() else {
        return;
    };
    ctx.act(t!("git.patch_apply").to_string(), async move {
        if text.trim().is_empty() {
            return Err(t!("git.err_empty_patch").to_string());
        }
        ok(
            tools::apply_patch(&repo, &text).await,
            t!("git.patch_applied"),
        )
    })
    .await;
}

/// A button of a diff tab of the plugin.
pub async fn diff_action(ctx: &Ctx, params: DiffActionParams) {
    let Some(repo) = ctx.repo() else {
        return;
    };
    let Some(tab) = ctx.with(|g| g.diffs.get(&params.tab).cloned()) else {
        return;
    };
    let Some((source, change)) = tab.files.get(params.file).cloned() else {
        return;
    };
    ctx.with(|g| {
        if let Some(t) = g.diffs.get_mut(&params.tab) {
            t.start = params.file;
        }
    });
    match params.action {
        DiffAction::ApplyToIndex { patch, reverse } => {
            ctx.act(t!("git.stage").to_string(), async {
                ok(git::apply_patch(&repo, &patch, reverse).await, "")
            })
            .await;
        }
        DiffAction::Rollback { block } => {
            let options = tab.options;
            ctx.act(t!("git.rollback").to_string(), async {
                let diff = git::diff_with(
                    &repo,
                    &source,
                    &change.path,
                    change.from.as_deref(),
                    options,
                )
                .await?;
                ok(
                    git::rollback_block(&repo, &change.path, &diff, block).await,
                    "",
                )
            })
            .await;
        }
        DiffAction::Options {
            ignore_blanks,
            context,
        } => {
            ctx.with(|g| {
                if let Some(t) = g.diffs.get_mut(&params.tab) {
                    t.options = git::DiffOptions {
                        context,
                        ignore_blanks,
                    };
                }
            });
            ctx.send_diffs(&params.tab).await;
        }
        DiffAction::ToggleCompare => {
            ctx.with(|g| {
                if let Some(t) = g.diffs.get_mut(&params.tab) {
                    if let Some((s, _)) = t.files.get_mut(params.file) {
                        *s = match s.clone() {
                            Source::Commit(rev) => Source::Tree(rev),
                            Source::Tree(rev) => Source::Commit(rev),
                            other => other,
                        };
                    }
                }
            });
            ctx.send_diffs(&params.tab).await;
        }
    }
}
