//! Keeps the history of a project with git: what changed, commits, branches, and sending all that to others.
//!
//! This runs the `git` program, so it does what people set up for it: keys, helpers for passwords, hooks, large
//! files. It never runs on the thread of the interface.

use crate::{core::*, theme::*, tr::*, ui::*};
use egui::{Align, Color32, Frame, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2 as evec2};
use std::{
    collections::HashSet,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{Receiver, Sender, channel},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    New,
    Changed,
    Deleted,
    Renamed,
    Conflict,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    /// In the project.
    pub path: String,
    pub kind: Kind,
    /// All paths in the repository that this is about: two if something was renamed.
    paths: Vec<String>,
}

/// The repository that a project is in. It can have other things in it too, which are left alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Repo {
    top: PathBuf,
    /// Where the project is in it: empty, or ending with a slash.
    prefix: String,
    /// Empty if none is checked out.
    pub branch: String,
    upstream: bool,
    ahead: u32,
    behind: u32,
    /// Nothing was committed yet.
    empty: bool,
    merging: bool,
    branches: Vec<String>,
    remotes: Vec<String>,
    pub changes: Vec<Change>,
}

enum State {
    Unknown,
    NotInstalled,
    NoRepo,
    Repo(Repo),
}

struct Commit {
    hash: String,
    author: String,
    date: String,
    title: String,
}

enum Reply {
    State(Result<State, String>),
    Done(Result<(), String>),
    Log(Result<Vec<Commit>, String>),
    /// Something to look at, with its name.
    Text(String, Result<String, String>),
}

/// Something that is typed before it can go on.
enum Naming {
    Branch,
    Remote,
}

type Job = Box<dyn FnOnce() -> Reply + Send>;

pub struct Git {
    state: State,
    /// Files that are not to be committed.
    off: HashSet<String>,
    message: String,
    /// The message belongs to a commit that is being made, and goes away once that worked.
    committing: bool,
    error: Option<String>,
    log: Vec<Commit>,
    show_log: bool,
    /// Something that changes the repository is running.
    busy: bool,
    looking: bool,
    again: bool,
    seen: Option<u32>,
    focused: bool,
    /// To be started by the interface, after saving everything if it is about files.
    next: Option<(bool, Job)>,
    /// A name and what [`Diff`] shows.
    pub show: Option<(String, String)>,
    naming: Option<(Naming, String)>,
    discarding: Option<Change>,
    tx: Sender<Reply>,
    rx: Receiver<Reply>,
}

impl Default for Git {
    fn default() -> Self {
        let (tx, rx) = channel();
        Git {
            state: State::Unknown,
            off: HashSet::new(),
            message: String::new(),
            committing: false,
            error: None,
            log: vec![],
            show_log: false,
            busy: false,
            looking: false,
            again: false,
            seen: None,
            focused: true,
            next: None,
            show: None,
            naming: None,
            discarding: None,
            tx,
            rx,
        }
    }
}

// ---- running git -------------------------------------------------------------------------------

const NOT_INSTALLED: &str = "git is not installed";

/// `input` is what it reads. Errors are what git says about them.
fn git(dir: &Path, args: &[&str], input: &str) -> Result<String, String> {
    let mut c = Command::new("git");
    c.current_dir(dir).args(args);
    // Nobody could answer, so failing is better than waiting forever.
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0").env("GIT_LITERAL_PATHSPECS", "1");
    let set = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty());
    if ["push", "pull", "fetch"].contains(&args[0]) && !["GIT_SSH_COMMAND", "GIT_SSH", "SSH_ASKPASS"].iter().any(|k| set(k)) && git(dir, &["config", "core.sshCommand"], "").is_err() {
        c.env("GIT_SSH_COMMAND", "ssh -oBatchMode=yes");
    }
    // If the editor itself was started by git.
    ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"].iter().for_each(|k| _ = c.env_remove(k));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x08000000); // no console window
    let mut p = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { NOT_INSTALLED.into() } else { e.to_string() })?;
    // Git reads all of this before it writes anything. If it ends early, its message says why.
    let _ = p.stdin.take().unwrap().write_all(input.as_bytes());
    let out = p.wait_with_output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        return Ok(text);
    }
    let error = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(if error.is_empty() { text.trim().into() } else { error })
}

fn look(root: &Path) -> Result<State, String> {
    let about = match git(root, &["rev-parse", "--show-toplevel", "--absolute-git-dir", "--show-prefix"], "") {
        Ok(a) => a,
        Err(e) if e == NOT_INSTALLED => return Ok(State::NotInstalled),
        Err(e) if e.contains("not a git repository") => return Ok(State::NoRepo),
        Err(e) => return Err(e),
    };
    let mut lines = about.lines();
    let mut line = || lines.next().unwrap_or("");
    let mut r = Repo { top: line().into(), ..Default::default() };
    r.merging = Path::new(line()).join("MERGE_HEAD").exists();
    r.prefix = line().into();
    r.read(&git(root, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all", "--", "."], "")?);
    r.branches = git(root, &["for-each-ref", "--format=%(refname:short)", "refs/heads"], "")?.lines().map(String::from).collect();
    r.remotes = git(root, &["remote"], "")?.lines().map(String::from).collect();
    Ok(State::Repo(r))
}

impl Repo {
    /// From what `git status --porcelain=v2 --branch -z` writes.
    fn read(&mut self, status: &str) {
        let mut parts = status.split('\0');
        while let Some(s) = parts.next() {
            let (kind, rest) = s.split_once(' ').unwrap_or((s, ""));
            // Fields before the path, which may have spaces itself.
            let path = |n: usize| rest.splitn(n + 1, ' ').nth(n).unwrap_or("").to_string();
            match kind {
                "#" => match rest.split_once(' ') {
                    Some(("branch.oid", id)) => self.empty = id == "(initial)",
                    Some(("branch.head", b)) => self.branch = if b == "(detached)" { String::new() } else { b.into() },
                    Some(("branch.upstream", _)) => self.upstream = true,
                    Some(("branch.ab", n)) => {
                        let mut n = n.split(' ').map(|n| n[1..].parse().unwrap_or(0));
                        (self.ahead, self.behind) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
                    }
                    _ => {}
                },
                "1" => {
                    let kind = match rest.as_bytes() {
                        [_, b'D', ..] | [b'D', _, ..] => Kind::Deleted,
                        [b'A', ..] => Kind::New,
                        _ => Kind::Changed,
                    };
                    self.add(kind, vec![path(7)]);
                }
                "2" => self.add(Kind::Renamed, vec![path(8), parts.next().unwrap_or("").into()]),
                "u" => self.add(Kind::Conflict, vec![path(9)]),
                "?" => self.add(Kind::New, vec![rest.into()]),
                _ => {}
            }
        }
        self.changes.sort_by(|a, b| a.path.cmp(&b.path));
    }
    fn add(&mut self, kind: Kind, paths: Vec<String>) {
        if let Some(path) = paths[0].strip_prefix(&self.prefix).filter(|p| !p.is_empty()) {
            self.changes.push(Change { path: path.into(), kind, paths });
        }
    }

    /// Runs git on some files.
    fn on(&self, args: &[&str], paths: &[String]) -> Result<(), String> {
        let args = [args, &["--pathspec-from-file=-", "--pathspec-file-nul"]].concat();
        git(&self.top, &args, &paths.join("\0")).map(drop)
    }

    fn commit(&self, changes: &[Change], message: &str) -> Result<(), String> {
        let paths: Vec<String> = changes.iter().flat_map(|c| c.paths.clone()).collect();
        self.on(&["add", "--all"], &paths)?;
        if self.merging {
            // This is about everything that was merged.
            return git(&self.top, &["commit", "--quiet", "-m", message], "").map(drop);
        }
        // Not what may have been put into the index for some other commit.
        self.on(&["commit", "--quiet", "--only", "-m", message], &paths)
    }

    /// Everything as it was committed last. What was there goes to the trash of the project.
    fn discard(&self, root: &Path, c: &Change) -> Result<(), String> {
        let file = root.join(&c.path);
        if file.exists() {
            let to = root.join(free_path(root, &format!("{TRASH}/{}", c.path)));
            std::fs::create_dir_all(to.parent().unwrap()).and_then(|()| std::fs::copy(&file, &to)).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        if c.kind != Kind::New {
            // The new name of something renamed is not in the last commit, which makes it go away.
            return self.on(&["restore", "--source=HEAD", "--staged", "--worktree"], &c.paths);
        }
        git(&self.top, &["rm", "--cached", "--quiet", "--ignore-unmatch", "--", &c.paths[0]], "")?;
        std::fs::remove_file(&file).map_err(|e| format!("{}: {e}", file.display()))
    }

    /// Takes one side of a conflict.
    fn resolve(&self, c: &Change, side: &str) -> Result<(), String> {
        self.on(&["checkout", side], &c.paths)?;
        self.on(&["add"], &c.paths)
    }

    fn push(&self) -> Result<(), String> {
        match self.remotes.iter().find(|r| *r == "origin").or(self.remotes.first()) {
            Some(r) if !self.upstream => git(&self.top, &["push", "--quiet", "--set-upstream", r, &self.branch], ""),
            _ => git(&self.top, &["push", "--quiet"], ""),
        }
        .map(drop)
    }

    fn diff(&self, root: &Path, c: &Change) -> Result<String, String> {
        if c.kind == Kind::New || self.empty {
            let b = std::fs::read(root.join(&c.path)).map_err(|e| format!("{}: {e}", c.path))?;
            if b.contains(&0) {
                return Ok(format!("{}: {}", c.path, bytes(b.len() as u64)));
            }
            return Ok(String::from_utf8_lossy(&b).lines().map(|l| format!("+{l}\n")).collect());
        }
        let mut args = vec!["diff", "HEAD", "--no-color", "--no-ext-diff", "--find-renames", "--"];
        args.extend(c.paths.iter().map(String::as_str));
        git(&self.top, &args, "")
    }
}

/// `part` if the project is only a part of the repository. With a path, git leaves out merges, so it is not used
/// without need.
fn read_log(root: &Path, part: bool) -> Result<Vec<Commit>, String> {
    let mut args = vec!["log", "-z", "--max-count=300", "--format=%H%x1f%an%x1f%cs%x1f%s"];
    if part {
        args.extend(["--", "."]);
    }
    let all = git(root, &args, "")?;
    let commit = |l: &str| {
        let mut f = l.split('\x1f').map(String::from);
        Some(Commit { hash: f.next()?, author: f.next()?, date: f.next()?, title: f.next()? })
    };
    Ok(all.split('\0').filter_map(commit).collect())
}

// ---- the page ----------------------------------------------------------------------------------

impl Git {
    /// Handles what is done, and looks again when files changed. Without `ed.live` nothing runs in the
    /// background, so then it only looks when the page is `visible`.
    pub fn update(&mut self, ed: &Editor, ctx: &egui::Context, visible: bool) {
        if !dumb_export::CAN_BUILD {
            self.state = State::NotInstalled; // Android has none
            return;
        }
        let focused = ctx.input(|i| i.focused);
        // Something else may have used git in the meantime.
        let back = focused && !std::mem::replace(&mut self.focused, focused);
        if (visible || ed.live) && (self.seen != Some(ed.files_version) || back) {
            self.seen = Some(ed.files_version);
            self.look(ed);
        }
        while let Ok(r) = self.rx.try_recv() {
            match r {
                Reply::State(r) => {
                    self.looking = false;
                    match r {
                        Ok(s) => self.state = s,
                        Err(e) => self.error = Some(e),
                    }
                    if std::mem::take(&mut self.again) {
                        self.look(ed);
                    }
                }
                Reply::Done(r) => {
                    self.busy = false;
                    if std::mem::take(&mut self.committing) && r.is_ok() {
                        self.message.clear();
                        self.off.clear();
                    }
                    self.error = r.err();
                    self.look(ed);
                }
                Reply::Log(Ok(l)) => self.log = l,
                Reply::Text(name, Ok(text)) => self.show = Some((name, text)),
                Reply::Log(Err(e)) | Reply::Text(_, Err(e)) => self.error = Some(e),
            }
        }
    }

    fn start(&self, ed: &Editor, job: impl FnOnce() -> Reply + Send + 'static) {
        if !ed.live {
            return drop(self.tx.send(job()));
        }
        let (tx, wake) = (self.tx.clone(), ed.wake());
        std::thread::spawn(move || {
            let _ = tx.send(job());
            wake();
        });
    }

    fn look(&mut self, ed: &Editor) {
        if self.looking {
            self.again = true;
            return;
        }
        self.looking = true;
        let root = ed.project.root.clone();
        self.start(ed, move || Reply::State(look(&root)));
        if self.show_log {
            self.read_log(ed);
        }
    }
    fn read_log(&self, ed: &Editor) {
        if let Some(r) = self.repo().filter(|r| !r.empty) {
            let (root, part) = (ed.project.root.clone(), !r.prefix.is_empty());
            self.start(ed, move || Reply::Log(read_log(&root, part)));
        }
    }

    /// Something that changes the repository. With `save`, it is about files.
    fn plan(&mut self, save: bool, job: impl FnOnce() -> Result<(), String> + Send + 'static) {
        self.next = Some((save, Box::new(|| Reply::Done(job()))));
    }
    /// Whether to save everything and then call [`Git::go`].
    pub fn wants_save(&self) -> Option<bool> {
        self.next.as_ref().map(|n| n.0)
    }
    pub fn go(&mut self, ed: &Editor) {
        if let Some((_, job)) = self.next.take() {
            (self.busy, self.error) = (true, None);
            self.start(ed, job);
        }
    }

    fn repo(&self) -> Option<&Repo> {
        if let State::Repo(r) = &self.state { Some(r) } else { None }
    }
    /// What happened to a file of the project.
    pub fn change(&self, path: &str) -> Option<Kind> {
        let c = &self.repo()?.changes;
        c.binary_search_by(|c| c.path.as_str().cmp(path)).ok().map(|i| c[i].kind)
    }
    /// How many files are different, for the icon.
    pub fn count(&self) -> usize {
        self.repo().map_or(0, |r| r.changes.len())
    }

    /// Returns a file to open.
    pub fn ui(&mut self, ui: &mut Ui, ed: &Editor, p: &Palette) -> Option<String> {
        self.dialogs(ui, ed);
        let Some(r) = self.repo().cloned() else {
            let (text, start) = match self.state {
                State::NoRepo => (t("This project has no history yet. Git can keep one, to go back to and to share."), true),
                State::NotInstalled => (t("This needs git, which is not on this device."), false),
                _ => ("", false),
            };
            ui.take_available_width();
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(ui.available_width() - 24.0);
                ui.label(RichText::new(text).color(p.dim));
                ui.add_space(8.0);
                if start && ui.button(t("Keep History")).clicked() {
                    let root = ed.project.root.clone();
                    self.plan(false, move || git(&root, &["init", "--quiet"], "").map(drop));
                }
            });
            self.error_box(ui, p);
            return None;
        };
        self.top_row(ui, &r, p);
        self.error_box(ui, p);
        if self.show_log {
            self.history(ui, ed, &r, p);
            return None;
        }
        self.commit_box(ui, &r, p);
        self.changes(ui, ed, &r, p)
    }

    fn error_box(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(e) = &self.error else { return };
        let inner = Frame::new().fill(p.card).corner_radius(9).inner_margin(8).outer_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| ui.label(RichText::new(e).size(11.5).color(p.red)));
            ui.button(t("Close")).clicked()
        });
        if inner.inner {
            self.error = None;
        }
    }

    fn top_row(&mut self, ui: &mut Ui, r: &Repo, p: &Palette) {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.add_enabled_ui(!self.busy, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    let count = |ui: &mut Ui, n: u32| if n > 0 { ui.label(RichText::new(n.to_string()).size(11.0).color(p.accent)); };
                    ui.spacing_mut().item_spacing.x = 2.0;
                    count(ui, r.ahead);
                    if icon_button(ui, "arrow_up", false, t("Push")).clicked() {
                        if r.remotes.is_empty() {
                            self.naming = Some((Naming::Remote, String::new()));
                        } else {
                            let r = r.clone();
                            self.plan(false, move || r.push());
                        }
                    }
                    count(ui, r.behind);
                    ui.add_enabled_ui(!r.remotes.is_empty(), |ui| {
                        if icon_button(ui, "arrow_down", false, t("Pull")).clicked() {
                            let top = r.top.clone();
                            self.plan(true, move || git(&top, &["pull", "--quiet", "--no-rebase", "--no-edit"], "").map(drop));
                        }
                    });
                    if icon_button(ui, "clock", self.show_log, t("History")).clicked() {
                        self.show_log = !self.show_log;
                        self.seen = None; // read it
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let name = if r.branch.is_empty() { "HEAD" } else { &r.branch };
                        let button = egui::Button::new(RichText::new(name).size(12.5)).truncate();
                        let resp = ui.add(button).on_hover_text(t("Branch"));
                        egui::Popup::menu(&resp).show(|ui| {
                            for b in &r.branches {
                                if ui.radio(*b == r.branch, b).clicked() && *b != r.branch {
                                    let (top, b) = (r.top.clone(), b.clone());
                                    self.plan(true, move || git(&top, &["switch", "--quiet", &b], "").map(drop));
                                }
                            }
                            ui.separator();
                            if menu_entry(ui, "plus", t("New Branch..."), "") {
                                self.naming = Some((Naming::Branch, String::new()));
                            }
                        });
                    });
                });
            });
        });
        if self.busy {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new(t("Git is working")).size(11.5).color(p.dim));
            });
        }
    }

    fn commit_box(&mut self, ui: &mut Ui, r: &Repo, p: &Palette) {
        let frame = Frame::new().inner_margin(Margin::symmetric(8, 7));
        egui::Panel::bottom("commit").frame(frame).show_separator_line(false).show(ui, |ui| {
            if r.merging {
                ui.label(RichText::new(t("Others changed the same files. Choose for each conflict, then commit.")).size(11.5).color(p.yellow));
                if ui.add_enabled(!self.busy, egui::Button::new(t("Undo Merge"))).clicked() {
                    let top = r.top.clone();
                    self.plan(true, move || git(&top, &["merge", "--abort"], "").map(drop));
                }
            }
            ui.add(egui::TextEdit::multiline(&mut self.message).hint_text(t("What did you change?")).desired_rows(2).desired_width(f32::INFINITY));
            ui.add_space(4.0);
            let chosen: Vec<Change> = r.changes.iter().filter(|c| r.merging || !self.off.contains(&c.path)).cloned().collect();
            let conflict = chosen.iter().any(|c| c.kind == Kind::Conflict);
            let ready = !self.busy && !self.message.trim().is_empty() && !conflict && (r.merging || !chosen.is_empty());
            let button = egui::Button::new(RichText::new(t("Commit")).color(if ready { Color32::WHITE } else { p.dim })).fill(if ready { p.accent } else { p.field });
            let commit = ui.vertical_centered_justified(|ui| ui.add_enabled(ready, button.min_size(evec2(0.0, 27.0)))).inner;
            if commit.clicked() {
                let (r, message) = (r.clone(), self.message.trim().to_string());
                self.committing = true;
                self.plan(true, move || r.commit(&chosen, &message));
            }
        });
    }

    fn changes(&mut self, ui: &mut Ui, ed: &Editor, r: &Repo, p: &Palette) -> Option<String> {
        let mut open = None;
        if r.changes.is_empty() {
            ui.add_space(16.0);
            ui.vertical_centered(|ui| ui.label(RichText::new(t("No changes")).color(p.dim)));
            return None;
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        // Whether a row's box was clicked. The whole left end counts, for fingers.
        let tick = |ui: &Ui, row: Rect, id: egui::Id, on: Option<bool>| {
            let area = Rect::from_min_size(row.min, evec2(30.0, row.height()));
            let resp = ui.interact(area, id.with("tick"), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on == Some(true), ""));
            let b = Rect::from_center_size(area.center() + evec2(1.0, 0.0), evec2(14.0, 14.0));
            ui.painter().add(squircle_shape(b, 4.0, if on == Some(false) { p.field } else { p.accent }, Stroke::new(1.0, if resp.hovered() { p.text } else { p.line })));
            if let Some(name) = [Some("minus"), None, Some("check")][on.map_or(0, |o| 1 + o as usize)] {
                icon(ui.painter(), b.shrink(1.5), name, Color32::WHITE);
            }
            resp.clicked()
        };
        if !r.merging {
            let off = r.changes.iter().filter(|c| self.off.contains(&c.path)).count();
            let (row, resp) = ui.allocate_exact_size(evec2(ui.available_width(), 24.0), Sense::hover());
            if tick(ui, row, resp.id, if off == 0 { Some(true) } else if off == r.changes.len() { Some(false) } else { None }) {
                self.off = if off == 0 { r.changes.iter().map(|c| c.path.clone()).collect() } else { HashSet::new() };
            }
            ui.painter().text(row.left_center() + evec2(33.0, 0.0), egui::Align2::LEFT_CENTER, tn("{n} changes", r.changes.len()), egui::FontId::proportional(11.5), p.dim);
        }
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, 24.0, r.changes.len(), |ui, range| {
            for c in &r.changes[range] {
                let (row, resp) = ui.allocate_exact_size(evec2(ui.available_width(), 24.0), Sense::click());
                let body = row.shrink2(evec2(6.0, 0.5));
                if resp.hovered() {
                    ui.painter().rect_filled(body, 7.0, p.card);
                }
                if !r.merging && tick(ui, row, egui::Id::unique(&c.path), Some(!self.off.contains(&c.path))) && !self.off.remove(&c.path) {
                    self.off.insert(c.path.clone());
                }
                let (dir, name) = c.path.rsplit_once('/').unwrap_or(("", &c.path));
                let (i, color) = file_icon(&c.path, p);
                icon(ui.painter(), Rect::from_center_size(pos2(row.left() + 40.0, row.center().y), evec2(14.0, 14.0)), i, color);
                let (letter, color) = mark(c.kind, p);
                let font = egui::FontId::proportional;
                ui.painter().text(body.right_center() - evec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, letter, font(12.0), color);
                let q = ui.painter_at(Rect::from_min_max(body.min, body.max - evec2(24.0, 0.0)));
                let at = q.text(pos2(row.left() + 52.0, row.center().y), egui::Align2::LEFT_CENTER, name, font(12.5), if c.kind == Kind::Deleted { p.dim } else { p.text });
                q.text(at.right_center() + evec2(7.0, 0.0), egui::Align2::LEFT_CENTER, dir, font(11.0), p.faint);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if resp.clicked() {
                    let (r, c, root) = (r.clone(), c.clone(), ed.project.root.clone());
                    self.start(ed, move || Reply::Text(c.path.rsplit('/').next().unwrap_or("").into(), r.diff(&root, &c)));
                }
                context_menu(&resp.on_hover_text(&c.path), |ui| {
                    if c.kind != Kind::Deleted && can_open(&c.path) && menu_entry(ui, "file", t("Open"), "") {
                        open = Some(c.path.clone());
                    }
                    ui.add_enabled_ui(!self.busy, |ui| {
                        if c.kind != Kind::Conflict {
                            if menu_entry(ui, "undo", t("Discard Changes..."), "") {
                                self.discarding = Some(c.clone());
                            }
                            return;
                        }
                        for (label, side) in [(k("Take My Version"), "--ours"), (k("Take the Other Version"), "--theirs")] {
                            if menu_entry(ui, "check", t(label), "") {
                                let (r, c) = (r.clone(), c.clone());
                                self.plan(false, move || r.resolve(&c, side));
                            }
                        }
                    });
                });
            }
        });
        open
    }

    fn history(&mut self, ui: &mut Ui, ed: &Editor, r: &Repo, p: &Palette) {
        const ROW: f32 = 38.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW, self.log.len(), |ui, range| {
            for c in &self.log[range] {
                let (row, resp) = ui.allocate_exact_size(evec2(ui.available_width(), ROW), Sense::click());
                let body = row.shrink2(evec2(6.0, 1.0));
                if resp.hovered() {
                    ui.painter().rect_filled(body, 7.0, p.card);
                }
                let q = ui.painter_at(body.shrink2(evec2(6.0, 0.0)));
                let x = body.left() + 7.0;
                q.text(pos2(x, body.top() + 11.0), egui::Align2::LEFT_CENTER, &c.title, egui::FontId::proportional(12.5), p.text);
                q.text(pos2(x, body.top() + 26.0), egui::Align2::LEFT_CENTER, format!("{}  {}", c.date, c.author), egui::FontId::proportional(11.0), p.dim);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.title));
                if resp.on_hover_text(&c.title).clicked() {
                    let (dir, hash) = (r.top.join(&r.prefix), c.hash.clone());
                    self.start(ed, move || Reply::Text(hash[..hash.len().min(8)].into(), git(&dir, &["show", "--no-color", "--no-ext-diff", "--find-renames", &hash, "--", "."], "")));
                }
            }
        });
    }

    fn dialogs(&mut self, ui: &mut Ui, ed: &Editor) {
        if let Some(c) = &self.discarding {
            let file = c.path.rsplit('/').next().unwrap_or("");
            let text = tf("What it is now goes to {folder} in the project, where you can get it back.", &[("folder", &TRASH)]);
            if let Some(yes) = confirm(ui, &tf("Discard the changes to {file}?", &[("file", &file)]), t("Discard"), true, |ui| _ = ui.label(text))
                && let Some(c) = self.discarding.take()
                && yes
                && let Some(r) = self.repo().cloned()
            {
                let root = ed.project.root.clone();
                self.plan(true, move || r.discard(&root, &c));
            }
        }
        if let Some((what, name)) = &mut self.naming {
            let title = t(if matches!(what, Naming::Branch) { k("Name of the new branch") } else { k("Address of the repository to push to") });
            let done = confirm(ui, title, t("OK"), false, |ui| {
                ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY)).request_focus();
            });
            let Some(yes) = done else { return };
            let Some((what, name)) = self.naming.take() else { return };
            let (Some(mut r), name) = (self.repo().cloned(), name.trim().to_string()) else { return };
            if yes && !name.is_empty() {
                match what {
                    Naming::Branch => self.plan(true, move || git(&r.top, &["switch", "--quiet", "-c", &name], "").map(drop)),
                    Naming::Remote => self.plan(false, move || {
                        git(&r.top, &["remote", "add", "--", "origin", &name], "")?;
                        r.remotes = vec!["origin".into()];
                        r.push()
                    }),
                }
            }
        }
    }
}

/// The letter for a file in lists, and its colour.
pub fn mark(k: Kind, p: &Palette) -> (&'static str, Color32) {
    match k {
        Kind::New => ("A", p.green),
        Kind::Changed => ("M", p.yellow),
        Kind::Deleted => ("D", p.red),
        Kind::Renamed => ("R", p.accent),
        Kind::Conflict => ("!", p.red),
    }
}

/// What changed, line by line. Nobody reads more than a few thousand of them.
pub struct Diff {
    pub name: String,
    text: String,
    /// Where each line begins.
    lines: Vec<usize>,
}

impl Diff {
    pub fn new(name: String, mut text: String) -> Diff {
        const MOST: usize = 2 << 20;
        if text.len() > MOST {
            text.truncate(text.floor_char_boundary(MOST));
            text += "\n...";
        }
        let lines = std::iter::once(0).chain(text.match_indices('\n').map(|m| m.0 + 1)).filter(|i| *i < text.len()).collect();
        Diff { name, text, lines }
    }

    pub fn ui(&self, ui: &mut Ui) {
        let p = palette(ui.ctx());
        ui.spacing_mut().item_spacing.y = 0.0;
        let height = 17.0;
        egui::ScrollArea::both().auto_shrink(false).show_rows(ui, height, self.lines.len(), |ui, range| {
            for i in range {
                let end = self.lines.get(i + 1).map_or(self.text.len(), |e| *e);
                let line = self.text[self.lines[i]..end].trim_end_matches(['\n', '\r']);
                let (color, fill) = match line.as_bytes() {
                    [b'+', b'+', b'+', b' ', ..] | [b'-', b'-', b'-', b' ', ..] => (p.dim, None),
                    [b'+', ..] => (p.text, Some(p.green)),
                    [b'-', ..] => (p.text, Some(p.red)),
                    [b'@', ..] => (p.accent, None),
                    [b' ', ..] | [] => (p.text, None),
                    _ => (p.dim, None),
                };
                let g = ui.painter().layout_no_wrap(line.replace('\t', "    "), egui::FontId::monospace(12.0), color);
                let (r, _) = ui.allocate_exact_size(evec2((g.size().x + 20.0).max(ui.available_width()), height), Sense::hover());
                if let Some(c) = fill {
                    ui.painter().rect_filled(r, 0.0, c.gamma_multiply(0.18));
                }
                ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y * 0.5), g, color);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(prefix: &str, s: &str) -> Repo {
        let mut r = Repo { prefix: prefix.into(), ..Default::default() };
        r.read(&s.replace('|', "\0"));
        r
    }

    #[test]
    fn reads_the_status() {
        let id = "0000000000000000000000000000000000000000";
        let r = read(
            "game/",
            &format!(
                "# branch.oid {id}|# branch.head main|# branch.upstream origin/main|# branch.ab +2 -1|1 .M N... 100644 100644 100644 {id} {id} game/my file.txt|1 D. N... 100644 000000 000000 {id} {id} game/b|\
                 2 R. N... 100644 100644 100644 {id} {id} R100 game/new name|old name|u UU N... 100644 100644 100644 100644 {id} {id} {id} game/c|? game/a b/c|? elsewhere|"
            ),
        );
        assert_eq!((r.branch.as_str(), r.upstream, r.ahead, r.behind, r.empty), ("main", true, 2, 1, false));
        let all: Vec<_> = r.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect();
        assert_eq!(all, [("a b/c", Kind::New), ("b", Kind::Deleted), ("c", Kind::Conflict), ("my file.txt", Kind::Changed), ("new name", Kind::Renamed)]);
        assert_eq!(r.changes[4].paths, ["game/new name", "old name"]);
        let r = read("", "# branch.oid (initial)|# branch.head (detached)|1|2 R.|# branch.ab|u");
        assert!(r.empty && r.branch.is_empty() && r.changes.is_empty(), "nonsense does no harm");
    }

    /// A folder with a repository, on its own whatever is set up on this computer.
    fn repo(name: &str) -> Option<(PathBuf, crate::core::tests::Temp)> {
        let d = std::env::temp_dir().join(format!("dumb-git-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("me")).unwrap();
        let temp = crate::core::tests::Temp(d.clone());
        if git(&d, &["--version"], "").is_err() {
            eprintln!("skipped: no git");
            return None;
        }
        setup(&d.join("me"), true);
        Some((d, temp))
    }
    fn setup(d: &Path, init: bool) {
        if init {
            git(d, &["init", "--quiet", "--initial-branch=main"], "").unwrap();
        }
        for (k, v) in [("user.name", "Someone"), ("user.email", "someone@example.com"), ("commit.gpgsign", "false"), ("core.hooksPath", "none"), ("core.autocrlf", "false")] {
            git(d, &["config", k, v], "").unwrap();
        }
    }
    fn now(d: &Path) -> Repo {
        let State::Repo(r) = look(d).unwrap() else { panic!("no repository") };
        r
    }
    fn kinds(r: &Repo) -> Vec<(&str, Kind)> {
        r.changes.iter().map(|c| (c.path.as_str(), c.kind)).collect()
    }

    #[test]
    fn commits_only_what_is_chosen_and_discards_with_a_copy() {
        let Some((d, _t)) = repo("commit") else { return };
        // The project is a folder of a larger repository.
        let (top, p) = (d.join("me"), d.join("me/my game"));
        let put = |f: &str, s: &str| write_file(&p.join(f), s).unwrap();
        put("a.txt", "one\n");
        put("-b [x].txt", "two\n");
        write_file(&top.join("other.txt"), "mine").unwrap();
        let r = now(&p);
        assert!(r.empty && r.branch == "main");
        assert_eq!(kinds(&r), [("-b [x].txt", Kind::New), ("a.txt", Kind::New)]);
        assert_eq!(r.diff(&p, &r.changes[1]).unwrap(), "+one\n");
        r.commit(&r.changes[..1], "-first").unwrap();
        let r = now(&p);
        assert_eq!(kinds(&r), [("a.txt", Kind::New)], "the other one stays");
        r.commit(&r.changes, "second").unwrap();
        assert_eq!(read_log(&p, true).unwrap().iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["second", "-first"]);

        // Changed, deleted, renamed and new.
        put("a.txt", "three\n");
        std::fs::rename(p.join("-b [x].txt"), p.join("c.txt")).unwrap();
        git(&p, &["add", "--all", "--", "."], "").unwrap();
        put("d.txt", "four\n");
        git(&top, &["add", "--", "other.txt"], "").unwrap();
        let r = now(&p);
        assert_eq!(kinds(&r), [("a.txt", Kind::Changed), ("c.txt", Kind::Renamed), ("d.txt", Kind::New)]);
        assert!(r.diff(&p, &r.changes[0]).unwrap().contains("-one\n+three"));
        for c in &r.changes {
            r.discard(&p, c).unwrap();
        }
        assert_eq!(std::fs::read_to_string(p.join("a.txt")).unwrap(), "one\n");
        assert!(p.join("-b [x].txt").exists() && !p.join("c.txt").exists() && !p.join("d.txt").exists());
        for (f, s) in [("a.txt", "three\n"), ("c.txt", "two\n"), ("d.txt", "four\n")] {
            assert_eq!(std::fs::read_to_string(p.join(TRASH).join(f)).unwrap(), s);
        }
        std::fs::remove_dir_all(p.join(".dumb")).unwrap(); // projects ignore it
        std::fs::remove_file(p.join("a.txt")).unwrap();
        let r = now(&p);
        assert_eq!(kinds(&r), [("a.txt", Kind::Deleted)]);
        r.commit(&r.changes, "third").unwrap();
        assert!(now(&p).changes.is_empty());
        assert_eq!(kinds(&now(&top)), [("other.txt", Kind::New)], "what others put into the index is still there, and not committed");
    }

    #[test]
    fn pushes_pulls_and_merges() {
        let Some((d, _t)) = repo("share") else { return };
        let (me, you) = (d.join("me"), d.join("you"));
        let commit = |p: &Path, s: &str| {
            write_file(&p.join("a.txt"), s).unwrap();
            let r = now(p);
            r.commit(&r.changes, s).unwrap();
        };
        commit(&me, "one");
        git(&d, &["init", "--quiet", "--bare", "--initial-branch=main", "server"], "").unwrap();
        git(&me, &["remote", "add", "origin", d.join("server").to_str().unwrap()], "").unwrap();
        now(&me).push().unwrap();
        git(&d, &["clone", "--quiet", "server", "you"], "").unwrap();
        setup(&you, false);
        commit(&you, "yours");
        assert_eq!((now(&you).ahead, now(&you).upstream), (1, true));
        now(&you).push().unwrap();

        commit(&me, "mine");
        assert!(now(&me).push().is_err(), "nothing of others is lost");
        assert!(git(&me, &["pull", "--quiet", "--no-rebase", "--no-edit"], "").is_err());
        let r = now(&me);
        assert!(r.merging && kinds(&r) == [("a.txt", Kind::Conflict)]);
        r.resolve(&r.changes[0], "--theirs").unwrap();
        assert_eq!(std::fs::read_to_string(me.join("a.txt")).unwrap(), "yours");
        let r = now(&me);
        assert!(r.merging && !r.changes.iter().any(|c| c.kind == Kind::Conflict));
        r.commit(&r.changes, "together").unwrap();
        let r = now(&me);
        assert!(!r.merging && r.ahead == 2 && r.behind == 0);
        r.push().unwrap();
        git(&you, &["pull", "--quiet", "--no-rebase", "--no-edit"], "").unwrap();
        assert_eq!(read_log(&you, false).unwrap()[0].title, "together");
    }

    #[test]
    fn the_page_works() {
        let (mut ed, _t) = crate::core::tests::editor("git-page", false);
        if git(&ed.project.root, &["--version"], "").is_err() {
            return eprintln!("skipped: no git");
        }
        let mut g = Git::default();
        let ctx = egui::Context::default();
        let step = |g: &mut Git, ed: &mut Editor| (0..3).for_each(|_| {
            g.update(ed, &ctx, true);
            let mut out = ctx.clone().run_ui(egui::RawInput { focused: true, ..Default::default() }, |ui| _ = g.ui(ui, ed, &palette(ui.ctx())));
            out.textures_delta.clear();
            g.go(ed);
        });
        step(&mut g, &mut ed);
        // Temporary folders may be in a repository themselves.
        if matches!(g.state, State::Repo(_)) {
            return;
        }
        assert!(matches!(g.state, State::NoRepo));
        setup(&ed.project.root, true);
        ed.files_version += 1;
        step(&mut g, &mut ed);
        assert_eq!(g.change("project.toml"), Some(Kind::New));
        assert!(g.repo().unwrap().changes.iter().all(|c| !c.path.starts_with(".dumb")));
        let n = g.count();
        g.off.insert("project.toml".into());
        let (r, all) = (g.repo().unwrap().clone(), g.repo().unwrap().changes[..n - 1].to_vec());
        (g.message, g.committing) = ("All but one".into(), true);
        g.plan(true, move || r.commit(&all, "All but one"));
        step(&mut g, &mut ed);
        assert!(g.message.is_empty() && g.error.is_none() && g.count() == 1);
        g.show_log = true;
        ed.files_version += 1;
        step(&mut g, &mut ed);
        assert_eq!(g.log.len(), 1);
        // Git explains what is wrong, and the message is not lost.
        g.message = "Again".into();
        g.committing = true;
        g.plan(true, || Err("no".into()));
        step(&mut g, &mut ed);
        assert!(g.error.as_deref() == Some("no") && g.message == "Again" && !g.busy);
    }

    #[test]
    fn long_texts_are_cut() {
        let d = Diff::new("x".into(), "\u{e9}\n".repeat(1 << 20));
        assert!(d.text.len() < 3 << 20 && d.text.ends_with("..."));
        assert_eq!(Diff::new("x".into(), "a\nb\n".into()).lines, [0, 2]);
    }
}
