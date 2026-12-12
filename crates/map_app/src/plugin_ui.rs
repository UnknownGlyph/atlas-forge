//! The plug-in manager (工具 › 插件…). Plug-ins are installed in a
//! `plugins` folder beside the preferences, or opened for one session.
//! They are checked together for conflicts, each shows its risk, and
//! programs and hooks run only once allowed, by the plug-in's fingerprint.
//! Commands run on a draft in the background with progress and cancel,
//! are previewed, and are applied as one undo step. Their shortcuts and
//! command-palette entries, hooks on opening and saving, and the map
//! styles they offer are wired in here too.

use crate::app::{App, WorkContext};
use crate::i18n::tr;
use eframe::egui::{self, Color32, KeyboardShortcut, Modifiers, RichText};
use map_api::automation::ParameterKind;
use map_api::plugin::{self, Event, Finding, Installed, Level, Outcome, Permission, Progress, Reserved, Risk};
use map_api::Session;
use map_core::Document;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

/// Where installed plug-ins live: a `plugins` folder beside the preferences.
pub(crate) fn plugin_folder(prefs_path: &Path) -> PathBuf {
    prefs_path.parent().map_or_else(|| PathBuf::from("plugins"), |d| d.join("plugins"))
}

/// The version plug-ins are checked against.
const ATLAS: &str = env!("CARGO_PKG_VERSION");

/// A plug-in the manager knows.
struct Entry {
    plugin: Installed,
    /// Opened for this session only, not installed.
    once: bool,
}

/// A command to run, with its parameters.
#[derive(Clone, Debug)]
struct Request {
    plugin: String,
    command: String,
    params: Map<String, Value>,
    /// Run by itself on this event (a hook), not asked for.
    hook: Option<Event>,
}

enum News {
    Progress(Progress),
    Done(Box<Preview>),
}

struct Job {
    rx: mpsc::Receiver<News>,
    cancel: Arc<AtomicBool>,
    progress: Option<Progress>,
    label: String,
    started: std::time::Instant,
}

/// What a command made: its draft (when it changed the map) and how it went.
struct Preview {
    context: WorkContext,
    base: Document,
    label: String,
    hook: Option<Event>,
    outcome: Outcome,
    changes: Vec<String>,
    draft: Option<Document>,
}

/// A question waiting for an answer.
enum Ask {
    /// Allow a plug-in's programs and hooks; then run the request, if any.
    Trust { plugin: String, then: Option<Request> },
    /// Remove an installed plug-in's folder.
    Remove(String),
}

struct Scan {
    found: Vec<Installed>,
    broken: Vec<(PathBuf, String)>,
}

/// A plug-in command as the menus, the palette and the shortcuts list it.
pub(crate) struct PluginCommand {
    pub plugin: String,
    pub command: String,
    /// Where it is listed: its menu path, or the plug-in's name.
    pub place: String,
    pub label: String,
    pub keys: Option<KeyboardShortcut>,
}

#[derive(Default)]
pub struct PluginUi {
    pub open: bool,
    scan: Option<mpsc::Receiver<Scan>>,
    scanned: bool,
    entries: Vec<Entry>,
    broken: Vec<(PathBuf, String)>,
    findings: Vec<Finding>,
    selected: Option<String>,
    command: usize,
    fields: BTreeMap<String, String>,
    job: Option<Job>,
    queue: VecDeque<Request>,
    preview: Option<Preview>,
    /// Changes hooks proposed, waiting to be looked at.
    proposals: Vec<Preview>,
    ask: Option<Ask>,
    error: Option<String>,
    /// Events that came before the plug-ins were read.
    waiting: Vec<Event>,
}

impl PluginUi {
    fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.plugin.manifest.id == id)
    }

    /// Whether a plug-in cannot be used as it is (an error found).
    fn blocked(&self, id: &str) -> bool {
        self.findings.iter().any(|f| f.level == Level::Error && f.plugin == id && f.kind != "duplicate_id")
            || self.entries.iter().filter(|e| e.plugin.manifest.id == id).count() > 1
    }

    /// The fields of the command chosen, from its defaults.
    fn reset_fields(&mut self) {
        self.fields.clear();
        let Some(c) = self.selected.as_deref().and_then(|id| self.entry(id)).and_then(|e| e.plugin.manifest.commands.get(self.command)) else { return };
        let mut fields = BTreeMap::new();
        for (name, p) in &c.parameters {
            let text = match p.default.as_ref() {
                Some(Value::String(s)) if p.kind == ParameterKind::String => s.clone(),
                Some(v) => v.to_string(),
                None => String::new(),
            };
            fields.insert(name.clone(), text);
        }
        self.fields = fields;
    }

    /// The map changed under the manager: drafts made from the old one go.
    pub(crate) fn document_changed(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.queue.clear();
        self.preview = None;
        self.proposals.clear();
        self.ask = None;
    }

    #[cfg(test)]
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some() || !self.queue.is_empty() || self.scan.is_some()
    }
    #[cfg(test)]
    pub(crate) fn proposals(&self) -> usize {
        self.proposals.len()
    }
    #[cfg(test)]
    pub(crate) fn preview_ok(&self) -> Option<(bool, bool, String)> {
        self.preview.as_ref().map(|p| (p.outcome.ok, p.draft.is_some(), p.outcome.message.clone()))
    }
    #[cfg(test)]
    pub(crate) fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

fn needs_trust(p: &Installed) -> bool {
    p.manifest.permissions.contains(&Permission::Program) || p.manifest.permissions.contains(&Permission::Hooks)
}

fn risk_colour(r: Risk) -> Color32 {
    match r {
        Risk::Low => Color32::from_rgb(70, 150, 90),
        Risk::Medium => Color32::from_rgb(190, 150, 40),
        Risk::High => Color32::from_rgb(215, 110, 40),
        Risk::Critical => Color32::from_rgb(205, 50, 50),
    }
}

fn level_colour(l: Level) -> Color32 {
    match l {
        Level::Error => Color32::from_rgb(205, 50, 50),
        Level::Warning => Color32::from_rgb(200, 130, 30),
        Level::Info => Color32::GRAY,
    }
}

fn level_label(l: Level) -> &'static str {
    match l {
        Level::Error => "错误",
        Level::Warning => "警告",
        Level::Info => "提示",
    }
}

/// A shortcut in the plug-ins' spelling (`Ctrl+Alt+Shift+KEY`).
fn canonical(k: &KeyboardShortcut) -> Option<String> {
    let m = k.modifiers;
    let text = format!(
        "{}{}{}{}",
        if m.ctrl || m.command || m.mac_cmd { "Ctrl+" } else { "" },
        if m.alt { "Alt+" } else { "" },
        if m.shift { "Shift+" } else { "" },
        k.logical_key.name()
    );
    plugin::shortcut_key(&text)
}

/// A plug-in's shortcut as egui reads keys (Ctrl is Cmd on a Mac).
fn parse_keys(s: &str) -> Option<KeyboardShortcut> {
    let canonical = plugin::shortcut_key(s)?;
    let mut parts: Vec<&str> = canonical.split('+').collect();
    let key = parts.pop()?;
    let key = egui::Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(key) || k.symbol_or_name().eq_ignore_ascii_case(key))?;
    let mut m = Modifiers::NONE;
    for p in parts {
        match p {
            "Ctrl" => m |= Modifiers::COMMAND,
            "Alt" => m |= Modifiers::ALT,
            "Shift" => m |= Modifiers::SHIFT,
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(m, key))
}

/// The shortcuts and commands of the program itself, for the check.
fn reserved() -> Vec<Reserved> {
    crate::actions::table()
        .iter()
        .flat_map(|a| a.keys.into_iter().chain(a.also).map(move |k| Reserved { label: a.name.to_string(), shortcut: canonical(&k) }))
        .collect()
}

impl App {
    fn plugin_folder(&self) -> PathBuf {
        plugin_folder(&self.prefs_path)
    }

    /// Read the plug-in folder again, in the background.
    pub(crate) fn plugins_rescan(&mut self) {
        let folder = self.plugin_folder();
        let (tx, rx) = mpsc::channel();
        crate::perf_ui::spawn("读取插件", move || {
            let (found, broken) = if folder.is_dir() { plugin::scan(&folder) } else { (vec![], vec![]) };
            let _ = tx.send(Scan { found, broken });
        });
        self.plugins.scan = Some(rx);
    }

    /// Checks the plug-ins known against each other, the program and the
    /// permissions given to them.
    fn plugins_check(&mut self) {
        for e in &mut self.plugins.entries {
            e.plugin.enabled = !self.prefs.plugins_off.contains(&e.plugin.manifest.id);
        }
        let all: Vec<Installed> = self.plugins.entries.iter().map(|e| e.plugin.clone()).collect();
        let mut findings = plugin::check(&all, ATLAS, &reserved());
        for p in all.iter().filter(|p| p.enabled && needs_trust(p)) {
            match self.prefs.plugin_trust.get(&p.manifest.id) {
                None => findings.push(Finding { level: Level::Info, kind: "untrusted", plugin: p.manifest.id.clone(), other: None, text: "运行外部程序或自动运行，需要你先允许".into() }),
                Some(f) if *f != p.fingerprint => findings.push(Finding {
                    level: Level::Warning,
                    kind: "changed",
                    plugin: p.manifest.id.clone(),
                    other: None,
                    text: "插件的文件在你允许之后改变了：再次运行前需要重新允许".into(),
                }),
                _ => {}
            }
        }
        findings.sort_by(|a, b| a.level.cmp(&b.level).then(a.plugin.cmp(&b.plugin)));
        self.plugins.findings = findings;
    }

    fn plugin_trusted(&self, p: &Installed) -> bool {
        !needs_trust(p) || self.prefs.plugin_trust.get(&p.manifest.id) == Some(&p.fingerprint)
    }

    /// Every command of the plug-ins in use, with the shortcuts that work
    /// (none where the program or another plug-in has the same one).
    pub(crate) fn plugin_commands(&self) -> Vec<PluginCommand> {
        let taken: BTreeSet<String> = reserved().into_iter().filter_map(|r| r.shortcut).collect();
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        let usable = |e: &&Entry| e.plugin.enabled && !self.plugins.blocked(&e.plugin.manifest.id);
        for e in self.plugins.entries.iter().filter(usable) {
            for c in &e.plugin.manifest.commands {
                if let Some(k) = c.shortcut.as_deref().and_then(plugin::shortcut_key) {
                    *count.entry(k).or_default() += 1;
                }
            }
        }
        let mut out = Vec::new();
        for e in self.plugins.entries.iter().filter(usable) {
            let m = &e.plugin.manifest;
            for c in &m.commands {
                let keys = c.shortcut.as_deref().and_then(|s| {
                    let k = plugin::shortcut_key(s)?;
                    (!taken.contains(&k) && count.get(&k) == Some(&1)).then(|| parse_keys(&k)).flatten()
                });
                out.push(PluginCommand {
                    plugin: m.id.clone(),
                    command: c.id.clone(),
                    place: c.menu.as_deref().map_or_else(|| m.name.clone(), |p| p.replace('/', " › ")),
                    label: c.label.clone(),
                    keys,
                });
            }
        }
        out
    }

    /// Run a plug-in command from a menu, the palette or a shortcut: with
    /// its defaults when it needs nothing more, else in the manager.
    pub(crate) fn plugin_invoke(&mut self, plugin: &str, command: &str) {
        let Some(e) = self.plugins.entry(plugin) else { return };
        let Some(index) = e.plugin.manifest.commands.iter().position(|c| c.id == command) else { return };
        let c = &e.plugin.manifest.commands[index];
        if c.parameters.values().any(|p| p.default.is_none()) {
            self.plugins.open = true;
            self.plugins.selected = Some(plugin.to_string());
            self.plugins.command = index;
            self.plugins.reset_fields();
            return;
        }
        self.plugin_request(Request { plugin: plugin.into(), command: command.into(), params: Map::new(), hook: None });
    }

    /// The shortcuts of plug-in commands pressed (after the program's own).
    pub(crate) fn plugin_shortcuts(&mut self, ctx: &egui::Context) {
        if self.plugins.entries.is_empty() {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        for c in self.plugin_commands() {
            let Some(k) = c.keys else { continue };
            let plain = !(k.modifiers.ctrl || k.modifiers.command || k.modifiers.mac_cmd || k.modifiers.alt);
            if plain && (typing || self.palette.is_some()) {
                continue;
            }
            if ctx.input_mut(|i| i.consume_shortcut(&k)) {
                self.plugin_invoke(&c.plugin, &c.command);
            }
        }
    }

    /// A map was opened, begun or saved: the hooks of the plug-ins that
    /// may run by themselves.
    pub(crate) fn plugin_event(&mut self, event: Event) {
        if !self.plugins.scanned {
            self.plugins.waiting.push(event);
            return;
        }
        let mut runs = Vec::new();
        for e in &self.plugins.entries {
            let m = &e.plugin.manifest;
            if !e.plugin.enabled || self.plugins.blocked(&m.id) || !m.permissions.contains(&Permission::Hooks) || !self.plugin_trusted(&e.plugin) {
                continue;
            }
            for h in m.hooks.iter().filter(|h| h.event == event) {
                runs.push(Request { plugin: m.id.clone(), command: h.command.clone(), params: Map::new(), hook: Some(event) });
            }
        }
        for r in runs {
            self.plugin_request(r);
        }
    }

    /// Start a command, or queue it behind the one running.
    fn plugin_request(&mut self, req: Request) {
        let Some(e) = self.plugins.entry(&req.plugin) else { return };
        let p = e.plugin.clone();
        let Ok(command) = p.manifest.command(&req.command).cloned() else { return };
        if !p.enabled {
            self.set_status(crate::trf!("插件 {} 已停用", p.manifest.name), true);
            return;
        }
        if self.plugins.blocked(&p.manifest.id) {
            self.plugins.open = true;
            self.plugins.selected = Some(p.manifest.id.clone());
            self.set_status(crate::trf!("插件 {} 有错误，不能运行：见插件窗口", p.manifest.name), true);
            return;
        }
        if command.program.is_some() && !self.plugin_trusted(&p) {
            if req.hook.is_none() {
                self.plugins.open = true;
                self.plugins.selected = Some(p.manifest.id.clone());
                self.plugins.ask = Some(Ask::Trust { plugin: p.manifest.id.clone(), then: Some(req) });
            }
            return;
        }
        if self.plugins.job.is_some() {
            self.plugins.queue.push_back(req);
            return;
        }
        let label = format!("{} · {}", p.manifest.name, command.label);
        let trusted = command.program.as_ref().map(|_| p.fingerprint.clone());
        let doc = self.doc.clone();
        let context = self.work_context();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, rx) = mpsc::channel();
        let job_label = label.clone();
        let hook = req.hook;
        let params = req.params;
        crate::perf_ui::spawn("运行插件", move || {
            let base = doc.clone();
            // a program runs only as it was allowed: its files read again
            if let Some(f) = trusted {
                match Installed::load(&p.file) {
                    Ok(now) if now.fingerprint == f => {}
                    Ok(_) | Err(_) => {
                        let outcome = Outcome { message: "插件的文件在你允许之后改变了：请在插件窗口中重新允许".into(), ..Default::default() };
                        let _ = tx.send(News::Done(Box::new(Preview { context, base, label: job_label, hook, outcome, changes: vec![], draft: None })));
                        return;
                    }
                }
            }
            let mut session = Session::new(doc, "当前地图");
            let news = tx.clone();
            let outcome = plugin::run(&mut session, &p, &command, &params, &stop, &mut |p| {
                let _ = news.send(News::Progress(p));
            });
            let changes = session.edit_log().to_vec();
            let draft = if outcome.ok && !changes.is_empty() { session.draft().cloned() } else { None };
            let _ = tx.send(News::Done(Box::new(Preview { context, base, label: job_label, hook, outcome, changes, draft })));
        });
        self.plugins.error = None;
        self.plugins.job = Some(Job { rx, cancel, progress: None, label, started: std::time::Instant::now() });
    }

    /// Each frame: the plug-ins read, a command's news, the next queued.
    pub(crate) fn poll_plugins(&mut self, ctx: &egui::Context) {
        if !self.plugins.scanned && self.plugins.scan.is_none() {
            self.plugins_rescan();
        }
        if let Some(rx) = &self.plugins.scan {
            match rx.try_recv() {
                Ok(scan) => {
                    self.plugins.scan = None;
                    self.plugins.scanned = true;
                    self.plugins.entries.retain(|e| e.once);
                    let once: BTreeSet<String> = self.plugins.entries.iter().map(|e| e.plugin.manifest.id.clone()).collect();
                    self.plugins.entries.extend(scan.found.into_iter().filter(|p| !once.contains(&p.manifest.id)).map(|plugin| Entry { plugin, once: false }));
                    self.plugins.entries.sort_by(|a, b| a.plugin.manifest.name.cmp(&b.plugin.manifest.name));
                    self.plugins.broken = scan.broken;
                    self.plugins_check();
                    for event in std::mem::take(&mut self.plugins.waiting) {
                        self.plugin_event(event);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.plugins.scan = None;
                    self.plugins.scanned = true;
                }
            }
        }
        let mut done = None;
        if let Some(job) = &mut self.plugins.job {
            loop {
                match job.rx.try_recv() {
                    Ok(News::Progress(p)) => job.progress = Some(p),
                    Ok(News::Done(p)) => {
                        done = Some(p);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        ctx.request_repaint_after(std::time::Duration::from_millis(80));
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        self.plugins.error = Some(tr("插件运行线程已退出").into());
                        self.plugins.job = None;
                        break;
                    }
                }
            }
        }
        if let Some(p) = done {
            self.plugins.job = None;
            self.plugin_done(*p);
        }
        if self.plugins.job.is_none() {
            if let Some(next) = self.plugins.queue.pop_front() {
                self.plugin_request(next);
            }
        }
    }

    fn plugin_done(&mut self, p: Preview) {
        let label = p.label.clone();
        if let Some(event) = p.hook {
            let when = tr(event.label());
            if !p.outcome.ok {
                self.set_status(crate::trf!("{when}运行的插件 {label} 失败：{}", p.outcome.message), true);
            } else if p.draft.is_some() {
                self.set_status(crate::trf!("{when}运行的插件 {label} 提出了修改：在“插件…”中查看并决定是否应用"), false);
                self.plugins.proposals.push(p);
            } else {
                let said = if p.outcome.message.is_empty() { tr("完成").to_string() } else { p.outcome.message.clone() };
                self.set_status(crate::trf!("{when}运行的插件 {label}：{said}"), false);
                self.plugins.preview = Some(p);
            }
            return;
        }
        if !p.outcome.ok {
            self.set_status(crate::trf!("插件 {label} 失败：{}", p.outcome.message), true);
            self.plugins.open = true;
        } else if p.draft.is_some() {
            self.set_status(crate::trf!("插件 {label} 生成了草稿：预览后应用"), false);
            self.plugins.open = true;
        } else {
            let said = if p.outcome.message.is_empty() { tr("完成").to_string() } else { p.outcome.message.clone() };
            self.set_status(crate::trf!("插件 {label}：{said}"), false);
        }
        self.plugins.preview = Some(p);
    }

    /// Apply a draft made from the map as it still is, as one undo step.
    fn plugin_apply(&mut self, p: Preview) {
        if p.context != self.work_context() || p.base != self.doc {
            self.plugins.error = Some(tr("地图已经改变：请重新运行命令生成草稿").into());
            return;
        }
        if let Some(draft) = p.draft {
            let label = format!("{}{}", tr("插件 "), p.label);
            self.edit(&label, move |doc| {
                *doc = draft;
                Ok(())
            });
        }
    }

    /// A style a plug-in offers, set on the map as one undo step.
    fn plugin_style(&mut self, name: &str, style: &Value) {
        let mut s = Session::new(self.doc.clone(), "当前地图");
        let r = s.handle_mut(&json!({"op": "edit.set_style", "args": {"style": style}}));
        if r["ok"] != true {
            self.plugins.error = Some(r["error"]["message"].as_str().unwrap_or("样式无效").to_string());
            return;
        }
        if let Some(draft) = s.draft().cloned() {
            self.edit(&crate::trf!("样式 {name}"), move |doc| {
                *doc = draft;
                Ok(())
            });
        }
    }

    fn plugin_set_enabled(&mut self, id: &str, on: bool) {
        self.prefs.plugins_off.retain(|x| x != id);
        if !on {
            self.prefs.plugins_off.push(id.to_string());
        }
        self.plugins_check();
    }

    fn plugin_trust(&mut self, id: &str) {
        if let Some(e) = self.plugins.entry(id) {
            let f = e.plugin.fingerprint.clone();
            self.prefs.plugin_trust.insert(id.to_string(), f);
        }
        self.plugins_check();
    }

    fn plugin_install(&mut self, from: &Path) {
        let folder = self.plugin_folder();
        if let Err(e) = std::fs::create_dir_all(&folder) {
            self.plugins.error = Some(e.to_string());
            return;
        }
        match plugin::install(from, &folder) {
            Ok(file) => {
                let id = Installed::load(&file).map(|p| p.manifest.id).ok();
                self.set_status(crate::trf!("已安装插件 {}", id.clone().unwrap_or_default()), false);
                self.plugins.selected = id;
                self.plugins.command = 0;
                self.plugins.error = None;
                self.plugins_rescan();
            }
            Err(e) => self.plugins.error = Some(e),
        }
    }

    fn plugin_open_once(&mut self, from: &Path) {
        match Installed::load(from) {
            Ok(p) => {
                let id = p.manifest.id.clone();
                self.plugins.entries.retain(|e| e.plugin.manifest.id != id || !e.once);
                self.plugins.entries.push(Entry { plugin: p, once: true });
                self.plugins.selected = Some(id);
                self.plugins.command = 0;
                self.plugins.error = None;
                self.plugins.reset_fields();
                self.plugins_check();
            }
            Err(e) => self.plugins.error = Some(e),
        }
    }

    fn plugin_remove(&mut self, id: &str) {
        let folder = self.plugin_folder();
        let Some(e) = self.plugins.entry(id) else { return };
        if e.once {
            self.plugins.entries.retain(|e| e.plugin.manifest.id != id);
        } else {
            // only what is inside the plug-in folder is removed: a plug-in's
            // own folder, or a manifest that stands alone (just that file)
            let alone = e.plugin.file.file_name().and_then(|n| n.to_str()) != Some(plugin::MANIFEST);
            let target = if alone { e.plugin.file.clone() } else { e.plugin.dir.clone() };
            let inside = std::fs::canonicalize(&target).ok().zip(std::fs::canonicalize(&folder).ok()).is_some_and(|(d, f)| d.starts_with(&f) && d != f);
            if !inside {
                self.plugins.error = Some(tr("只能移除插件文件夹中的插件").into());
                return;
            }
            let removed = if alone { std::fs::remove_file(&target) } else { std::fs::remove_dir_all(&target) };
            if let Err(e) = removed {
                self.plugins.error = Some(e.to_string());
                return;
            }
            self.plugins.entries.retain(|e| e.plugin.manifest.id != id || e.once);
            self.prefs.plugin_trust.remove(id);
            self.prefs.plugins_off.retain(|x| x != id);
        }
        if self.plugins.selected.as_deref() == Some(id) {
            self.plugins.selected = None;
        }
        self.plugins_check();
        self.set_status(crate::trf!("已移除插件 {id}"), false);
    }

    pub fn plugin_window(&mut self, ctx: &egui::Context) {
        self.plugin_ask(ctx);
        if !self.plugins.open {
            return;
        }
        let mut open = true;
        let mut todo: Vec<Do> = Vec::new();
        let folder = self.plugin_folder();
        egui::Window::new(tr("插件")).id(egui::Id::unique("plugin-manager")).open(&mut open).default_width(760.0).default_height(560.0).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(tr("安装插件…")).on_hover_text(tr("选择插件文件夹中的 plugin.json，或单独的 .atlas-plugin.json；复制到插件文件夹")).clicked() {
                    todo.push(Do::PickInstall);
                }
                if ui.button(tr("打开一次…")).on_hover_text(tr("只在这次使用，不安装")).clicked() {
                    todo.push(Do::PickOnce);
                }
                if ui.button(tr("插件文件夹")).on_hover_text(folder.display().to_string()).clicked() {
                    todo.push(Do::Reveal);
                }
                if ui.add_enabled(self.plugins.scan.is_none(), egui::Button::new(tr("重新读取"))).clicked() {
                    todo.push(Do::Rescan);
                }
                if self.plugins.scan.is_some() {
                    ui.spinner();
                }
            });
            let (errors, warnings) = (
                self.plugins.findings.iter().filter(|f| f.level == Level::Error).count(),
                self.plugins.findings.iter().filter(|f| f.level == Level::Warning).count(),
            );
            ui.label(crate::trf!("{} 个插件 · {errors} 个错误 · {warnings} 个警告", self.plugins.entries.len()));
            if let Some(e) = &self.plugins.error {
                ui.colored_label(Color32::from_rgb(205, 50, 50), e);
            }
            ui.separator();
            ui.columns(2, |cols| {
                self.plugin_list(&mut cols[0], &mut todo);
                self.plugin_details(&mut cols[1], &mut todo);
            });
            self.plugin_results(ui, &mut todo);
        });
        self.plugins.open = open;
        for d in todo {
            self.plugin_do(d);
        }
    }

    fn plugin_list(&self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        egui::ScrollArea::vertical().id_salt("plugin-list").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            if self.plugins.entries.is_empty() {
                ui.weak(tr("还没有插件。用“安装插件…”加入，或看开发手册 docs/PLUGINS.md 写一个。"));
            }
            for e in &self.plugins.entries {
                let m = &e.plugin.manifest;
                let risk = m.risk().level;
                ui.horizontal(|ui| {
                    let mut on = e.plugin.enabled;
                    if ui.checkbox(&mut on, "").on_hover_text(tr("启用")).changed() {
                        todo.push(Do::Enable(m.id.clone(), on));
                    }
                    let mut text = RichText::new(&m.name);
                    if !e.plugin.enabled {
                        text = text.weak();
                    }
                    if ui.selectable_label(self.plugins.selected.as_deref() == Some(&m.id), text).clicked() {
                        todo.push(Do::Select(m.id.clone()));
                    }
                    ui.label(RichText::new(tr(risk.label())).small().color(risk_colour(risk)));
                    if self.plugins.findings.iter().any(|f| f.plugin == m.id && f.level == Level::Error) {
                        ui.label(RichText::new("✖").color(level_colour(Level::Error))).on_hover_text(tr("有错误，不能运行"));
                    } else if self.plugins.findings.iter().any(|f| (f.plugin == m.id || f.other.as_deref() == Some(&m.id)) && f.level == Level::Warning) {
                        ui.label(RichText::new("⚠").color(level_colour(Level::Warning))).on_hover_text(tr("有冲突或需注意之处"));
                    }
                    if e.once {
                        ui.weak(tr("（本次）"));
                    }
                });
            }
            for (file, error) in &self.plugins.broken {
                ui.colored_label(level_colour(Level::Error), format!("✖ {}", file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
                    .on_hover_text(format!("{}\n{error}", file.display()));
            }
        });
        if !self.plugins.findings.is_empty() {
            egui::CollapsingHeader::new(crate::trf!("检查结果（{}）", self.plugins.findings.len())).id_salt("plugin-findings").default_open(true).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("plugin-findings-list").max_height(160.0).show(ui, |ui| {
                    for f in &self.plugins.findings {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(tr(level_label(f.level))).small().color(level_colour(f.level)));
                            ui.label(RichText::new(&f.plugin).small().strong());
                            ui.label(RichText::new(&f.text).small());
                        });
                    }
                });
            });
        }
    }

    fn plugin_details(&self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        let Some(e) = self.plugins.selected.as_deref().and_then(|id| self.plugins.entry(id)) else {
            ui.weak(tr("选择左侧的插件，查看它的权限、风险和命令。"));
            return;
        };
        let p = &e.plugin;
        let m = &p.manifest;
        let busy = self.plugins.job.is_some();
        egui::ScrollArea::vertical().id_salt("plugin-details").max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.label(RichText::new(format!("{}  {}", m.name, m.version)).strong());
            ui.weak(format!("{} · {}", m.id, if m.author.is_empty() { "—" } else { &m.author }));
            if !m.description.is_empty() {
                ui.label(&m.description);
            }
            let a = m.risk();
            ui.horizontal(|ui| {
                ui.label(tr("风险："));
                ui.label(RichText::new(tr(a.level.label())).strong().color(risk_colour(a.level)));
            });
            for r in &a.reasons {
                ui.label(RichText::new(format!("· {r}")).small());
            }
            let perms: Vec<&str> = m.permissions.iter().map(|p| tr(p.label())).collect();
            ui.label(RichText::new(format!("{}{}", tr("权限："), if perms.is_empty() { tr("只读") } else { "" })).small());
            if !perms.is_empty() {
                ui.label(RichText::new(perms.join("、")).small());
            }
            ui.label(RichText::new(format!("{}{}…", tr("指纹："), &p.fingerprint[..16])).small().weak()).on_hover_text(&p.fingerprint);
            if needs_trust(p) {
                if self.plugin_trusted(p) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr("已允许运行程序和自动运行")).small().color(risk_colour(Risk::Low)));
                        if ui.small_button(tr("撤销允许")).clicked() {
                            todo.push(Do::Distrust(m.id.clone()));
                        }
                    });
                } else if ui.button(tr("允许运行…")).clicked() {
                    todo.push(Do::AskTrust(m.id.clone()));
                }
            }
            for h in &m.hooks {
                ui.label(RichText::new(crate::trf!("{}自动运行“{}”", tr(h.event.label()), h.command)).small());
            }
            if !e.once {
                ui.horizontal(|ui| {
                    if ui.small_button(tr("移除…")).clicked() {
                        todo.push(Do::AskRemove(m.id.clone()));
                    }
                    ui.weak(p.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                });
            } else if ui.small_button(tr("关闭")).clicked() {
                todo.push(Do::Remove(m.id.clone()));
            }
            if !m.contributes.styles.is_empty() {
                ui.separator();
                ui.label(RichText::new(tr("地图样式")).strong());
                for s in &m.contributes.styles {
                    ui.horizontal(|ui| {
                        ui.label(&s.name);
                        if ui.add_enabled(p.enabled, egui::Button::new(tr("应用")).small()).clicked() {
                            todo.push(Do::Style(s.name.clone(), s.style.clone()));
                        }
                    });
                }
            }
            if m.commands.is_empty() {
                return;
            }
            ui.separator();
            ui.label(RichText::new(tr("命令")).strong());
            let at = self.plugins.command.min(m.commands.len() - 1);
            egui::ComboBox::from_id_salt("plugin-command").selected_text(&m.commands[at].label).width(260.0).show_ui(ui, |ui| {
                for (i, c) in m.commands.iter().enumerate() {
                    if ui.selectable_label(i == at, &c.label).clicked() && i != at {
                        todo.push(Do::Command(i));
                    }
                }
            });
            let c = &m.commands[at];
            if !c.description.is_empty() {
                ui.label(RichText::new(&c.description).small());
            }
            let writes = m.writes(c);
            ui.label(RichText::new(if writes.is_empty() { tr("只读取地图").to_string() } else { format!("{}{}", tr("会修改："), writes.into_iter().collect::<Vec<_>>().join("、")) }).small().weak());
            if let Some(prog) = &c.program {
                ui.label(RichText::new(format!("{}{}", tr("运行："), prog.run.join(" "))).small().monospace());
            }
            if let Some(k) = &c.shortcut {
                ui.label(RichText::new(format!("{}{k}", tr("快捷键："))).small());
            }
            for (name, param) in &c.parameters {
                ui.horizontal(|ui| {
                    ui.label(&param.label).on_hover_text(name);
                    let mut text = self.plugins.fields.get(name).cloned().unwrap_or_default();
                    let changed = if param.kind == ParameterKind::Boolean {
                        let mut b = text == "true";
                        let r = ui.checkbox(&mut b, "");
                        text = b.to_string();
                        r.changed()
                    } else {
                        ui.add(egui::TextEdit::singleline(&mut text).desired_width(180.0)).changed()
                    };
                    if changed {
                        todo.push(Do::Field(name.clone(), text));
                    }
                });
            }
            ui.add_space(4.0);
            let can = p.enabled && !self.plugins.blocked(&m.id) && !busy;
            if ui.add_enabled(can, egui::Button::new(tr("运行，生成草稿"))).clicked() {
                todo.push(Do::Run);
            }
        });
    }

    fn plugin_results(&self, ui: &mut egui::Ui, todo: &mut Vec<Do>) {
        if let Some(job) = &self.plugins.job {
            ui.separator();
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(&job.label);
                ui.weak(format!("{:.0} s", job.started.elapsed().as_secs_f64()));
                if ui.button(tr("取消")).clicked() {
                    todo.push(Do::Cancel);
                }
            });
            if let Some(p) = &job.progress {
                if let Some(f) = p.fraction {
                    ui.add(egui::ProgressBar::new(f as f32).text(&p.message));
                } else if !p.message.is_empty() {
                    ui.label(&p.message);
                }
            }
            if !self.plugins.queue.is_empty() {
                ui.weak(crate::trf!("还有 {} 个命令排队", self.plugins.queue.len()));
            }
        }
        if !self.plugins.proposals.is_empty() {
            ui.separator();
            ui.label(RichText::new(tr("自动运行提出的修改")).strong());
            let now = self.work_context();
            for (i, p) in self.plugins.proposals.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{} · {}", tr(p.hook.map_or("", Event::label)), p.label));
                    ui.weak(crate::trf!("{} 处修改", p.changes.len()));
                    if ui.small_button(tr("查看")).clicked() {
                        todo.push(Do::Look(i));
                    }
                    if ui.add_enabled(p.context == now, egui::Button::new(tr("应用")).small()).clicked() {
                        todo.push(Do::ApplyProposal(i));
                    }
                    if ui.small_button(tr("放弃")).clicked() {
                        todo.push(Do::Drop(i));
                    }
                });
            }
        }
        let Some(p) = &self.plugins.preview else { return };
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&p.label).strong());
            ui.weak(crate::trf!("{} 个请求 · {:.0} ms", p.outcome.requests, p.outcome.ms));
        });
        if p.outcome.ok {
            if !p.outcome.message.is_empty() {
                ui.label(&p.outcome.message);
            }
        } else {
            let at = p.outcome.failed_at.map(|n| crate::trf!("（第 {n} 个请求）")).unwrap_or_default();
            ui.colored_label(level_colour(Level::Error), format!("{}{at}：{}", tr("失败，地图未改变"), p.outcome.message));
        }
        egui::ScrollArea::vertical().id_salt("plugin-preview").max_height(180.0).show(ui, |ui| {
            if !p.changes.is_empty() {
                ui.label(RichText::new(crate::trf!("修改（{}）", p.changes.len())).small().strong());
                for c in p.changes.iter().take(200) {
                    ui.label(RichText::new(format!("· {c}")).small());
                }
            }
            if !p.outcome.log.is_empty() {
                egui::CollapsingHeader::new(crate::trf!("插件日志（{}）", p.outcome.log.len())).id_salt("plugin-log").show(ui, |ui| {
                    for l in &p.outcome.log {
                        ui.label(RichText::new(l).small().monospace());
                    }
                });
            }
            if !p.outcome.stderr.is_empty() {
                egui::CollapsingHeader::new(tr("程序的错误输出")).id_salt("plugin-stderr").show(ui, |ui| {
                    ui.label(RichText::new(&p.outcome.stderr).small().monospace());
                });
            }
            if !p.outcome.results.is_empty() {
                egui::CollapsingHeader::new(tr("请求结果")).id_salt("plugin-results").show(ui, |ui| {
                    let text = serde_json::to_string_pretty(&p.outcome.results).unwrap_or_default();
                    let short: String = text.chars().take(20_000).collect();
                    ui.label(RichText::new(short).small().monospace());
                });
            }
        });
        if p.draft.is_some() {
            let current = p.context == self.work_context();
            if !current {
                ui.weak(tr("地图已经改变：请重新运行命令生成草稿"));
            }
            ui.horizontal(|ui| {
                if ui.add_enabled(current, egui::Button::new(tr("应用到地图（一步撤销）"))).clicked() {
                    todo.push(Do::Apply);
                }
                if ui.button(tr("放弃")).clicked() {
                    todo.push(Do::Discard);
                }
            });
        }
    }

    /// The questions: allow a plug-in to run programs, remove one.
    fn plugin_ask(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.plugins.ask else { return };
        let mut answer: Option<bool> = None;
        match ask {
            Ask::Trust { plugin, .. } => {
                let Some(e) = self.plugins.entry(plugin) else {
                    self.plugins.ask = None;
                    return;
                };
                let m = &e.plugin.manifest;
                let a = m.risk();
                let programs: Vec<String> = m.commands.iter().filter_map(|c| c.program.as_ref().map(|p| p.run.join(" "))).collect();
                egui::Modal::new(egui::Id::unique("plugin-trust")).show(ctx, |ui| {
                    ui.set_max_width(460.0);
                    ui.heading(crate::trf!("允许 {} 运行？", m.name));
                    ui.label(RichText::new(tr(a.level.label())).strong().color(risk_colour(a.level)));
                    for r in &a.reasons {
                        ui.label(format!("· {r}"));
                    }
                    if !programs.is_empty() {
                        ui.label(tr("它会运行："));
                        for p in &programs {
                            ui.label(RichText::new(p).monospace());
                        }
                        ui.label(RichText::new(tr("外部程序以你的账户权限运行，能读写本机文件、联网；Atlas Forge 只管它对地图的请求。只允许你信任来源的插件。")).small());
                    }
                    ui.label(RichText::new(tr("指纹：")).small());
                    ui.label(RichText::new(&e.plugin.fingerprint).small().monospace());
                    ui.label(RichText::new(tr("插件的文件一旦改变，需要重新允许。")).small().weak());
                    ui.horizontal(|ui| {
                        if ui.button(tr("允许")).clicked() {
                            answer = Some(true);
                        }
                        if ui.button(tr("不允许")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
            }
            Ask::Remove(id) => {
                let name = self.plugins.entry(id).map_or(id.clone(), |e| e.plugin.manifest.name.clone());
                egui::Modal::new(egui::Id::unique("plugin-remove")).show(ctx, |ui| {
                    ui.heading(crate::trf!("移除插件 {name}？"));
                    ui.label(tr("它在插件文件夹中的文件会被删除，不能撤销。"));
                    ui.horizontal(|ui| {
                        if ui.button(tr("移除")).clicked() {
                            answer = Some(true);
                        }
                        if ui.button(tr("取消")).clicked() {
                            answer = Some(false);
                        }
                    });
                });
            }
        }
        let Some(yes) = answer else { return };
        match self.plugins.ask.take() {
            Some(Ask::Trust { plugin, then }) if yes => {
                self.plugin_trust(&plugin);
                if let Some(r) = then {
                    self.plugin_request(r);
                }
            }
            Some(Ask::Remove(id)) if yes => self.plugin_remove(&id),
            _ => {}
        }
    }

    fn plugin_do(&mut self, d: Do) {
        match d {
            Do::PickInstall => {
                if let Some(p) = self.file_dialog().add_filter(tr("Atlas Forge 插件"), &["json"]).pick_file() {
                    self.plugin_install(&p);
                }
            }
            Do::PickOnce => {
                if let Some(p) = self.file_dialog().add_filter(tr("Atlas Forge 插件"), &["json"]).pick_file() {
                    self.plugin_open_once(&p);
                }
            }
            Do::Reveal => {
                let folder = self.plugin_folder();
                if let Err(e) = std::fs::create_dir_all(&folder).and_then(|_| crate::perf_ui::open_report(&folder)) {
                    self.plugins.error = Some(e.to_string());
                }
            }
            Do::Rescan => self.plugins_rescan(),
            Do::Enable(id, on) => self.plugin_set_enabled(&id, on),
            Do::Select(id) => {
                self.plugins.selected = Some(id);
                self.plugins.command = 0;
                self.plugins.reset_fields();
            }
            Do::Command(i) => {
                self.plugins.command = i;
                self.plugins.reset_fields();
            }
            Do::Field(name, text) => {
                self.plugins.fields.insert(name, text);
            }
            Do::Run => {
                let Some(e) = self.plugins.selected.as_deref().and_then(|id| self.plugins.entry(id)) else { return };
                let m = &e.plugin.manifest;
                let Some(c) = m.commands.get(self.plugins.command.min(m.commands.len().saturating_sub(1))) else { return };
                let mut params = Map::new();
                for (name, p) in &c.parameters {
                    let text = self.plugins.fields.get(name).map(String::as_str).unwrap_or("");
                    if text.is_empty() && p.default.is_some() {
                        continue;
                    }
                    match p.kind.parse(text) {
                        Ok(v) => {
                            params.insert(name.clone(), v);
                        }
                        Err(err) => {
                            self.plugins.error = Some(format!("{}：{err}", p.label));
                            return;
                        }
                    }
                }
                let req = Request { plugin: m.id.clone(), command: c.id.clone(), params, hook: None };
                self.plugins.preview = None;
                self.plugin_request(req);
            }
            Do::Cancel => {
                if let Some(job) = &self.plugins.job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            Do::Apply => {
                if let Some(p) = self.plugins.preview.take() {
                    self.plugin_apply(p);
                }
            }
            Do::Discard => self.plugins.preview = None,
            Do::Look(i) => {
                if i < self.plugins.proposals.len() {
                    self.plugins.preview = Some(self.plugins.proposals.remove(i));
                }
            }
            Do::ApplyProposal(i) => {
                if i < self.plugins.proposals.len() {
                    let p = self.plugins.proposals.remove(i);
                    self.plugin_apply(p);
                }
            }
            Do::Drop(i) => {
                if i < self.plugins.proposals.len() {
                    self.plugins.proposals.remove(i);
                }
            }
            Do::Style(name, style) => self.plugin_style(&name, &style),
            Do::AskTrust(id) => self.plugins.ask = Some(Ask::Trust { plugin: id, then: None }),
            Do::Distrust(id) => {
                self.prefs.plugin_trust.remove(&id);
                self.plugins_check();
            }
            Do::AskRemove(id) => self.plugins.ask = Some(Ask::Remove(id)),
            Do::Remove(id) => self.plugin_remove(&id),
        }
    }
}

/// For the interface film: the examples installed.
#[cfg(test)]
pub(crate) fn film_install(app: &mut App, examples: &Path) {
    for dir in ["plugins/capitals", "plugins/physical-map", "plugins/save-check"] {
        app.plugin_install(&examples.join(dir).join(plugin::MANIFEST));
    }
    app.plugin_install(&examples.join("create-city.atlas-plugin.json"));
}

#[cfg(test)]
pub(crate) fn film_select(app: &mut App, id: &str) {
    app.plugin_do(Do::Select(id.into()));
}

#[cfg(test)]
pub(crate) fn film_done(app: &App) -> bool {
    app.plugins.job.is_none() && app.plugins.preview.is_some()
}

/// What the window asked for, done after it is drawn.
enum Do {
    PickInstall,
    PickOnce,
    Reveal,
    Rescan,
    Enable(String, bool),
    Select(String),
    Command(usize),
    Field(String, String),
    Run,
    Cancel,
    Apply,
    Discard,
    Look(usize),
    ApplyProposal(usize),
    Drop(usize),
    Style(String, Value),
    AskTrust(String),
    Distrust(String),
    AskRemove(String),
    Remove(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_read_as_egui_reads_keys() {
        let k = parse_keys("ctrl+alt+k").unwrap();
        assert_eq!(k.logical_key, egui::Key::K);
        assert!(k.modifiers.command && k.modifiers.alt && !k.modifiers.shift);
        assert_eq!(canonical(&k).as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(parse_keys("Shift+F5").unwrap().logical_key, egui::Key::F5);
        assert!(parse_keys("Ctrl+").is_none() && parse_keys("Ctrl+Nothing").is_none());
        // the program's own shortcuts are all known to the check
        let reserved = reserved();
        assert!(reserved.iter().any(|r| r.shortcut.as_deref() == Some("Ctrl+S")), "{:?}", reserved.iter().filter_map(|r| r.shortcut.clone()).collect::<Vec<_>>());
    }

    /// The manager in a running program: plug-ins read from the folder,
    /// checked, allowed, run with progress, applied as one undo step; a
    /// hook's change proposed, not applied; a shortcut that clashes unused.
    #[test]
    fn plugins_are_found_checked_allowed_run_and_applied() {
        if std::env::var_os("ATLAS_PLUGIN_CHILD").is_none() {
            let exe = std::env::current_exe().unwrap();
            let dir = tempfile::tempdir().unwrap();
            // (its caches, and any crash report, in the temporary folder too)
            let prefs = json!({"cache_directory": dir.path().join("cache"), "welcome": false, "autosave_on": false});
            std::fs::write(dir.path().join("prefs.json"), prefs.to_string()).unwrap();
            let status = std::process::Command::new(exe)
                .args(["--exact", "plugin_ui::tests::plugins_are_found_checked_allowed_run_and_applied", "--nocapture"])
                .env("ATLAS_PLUGIN_CHILD", "1")
                .env("ATLAS_PREFS", dir.path().join("prefs.json"))
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = App::new(&cc, None, None);
        app.doc = map_core::sample::demo_world();
        let city = *app.doc.entities.keys().next().unwrap();
        let folder = app.plugin_folder();
        std::fs::create_dir_all(&folder).unwrap();
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples");
        // installed: the physical map (declarative) and a hook on saving that
        // renames a city, and one whose shortcut is the program's own
        let hook = json!({"schema": 2, "id": "test.rename", "name": "改名", "version": "1.0.0", "permissions": ["edit", "hooks"],
            "commands": [{"id": "go", "label": "改名", "shortcut": "Ctrl+S",
                "requests": [{"op": "edit.rename", "args": {"entity": {"$param": "city"}, "name": "钩子城"}}],
                "parameters": {"city": {"type": "string", "label": "城市", "default": city.0.to_string()}}}],
            "hooks": [{"event": "save", "command": "go"}]});
        let f = folder.join("hook.atlas-plugin.json");
        std::fs::write(&f, hook.to_string()).unwrap();
        app.plugin_install(&examples.join("plugins/physical-map/plugin.json"));
        let wait = |app: &mut App| {
            let t0 = std::time::Instant::now();
            while app.plugins.busy() {
                assert!(t0.elapsed().as_secs() < 120);
                app.poll_plugins(&ctx);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        wait(&mut app);
        let ids: Vec<&str> = app.plugins.entries.iter().map(|e| e.plugin.manifest.id.as_str()).collect();
        assert!(ids.contains(&"example.physical-map") && ids.contains(&"test.rename"), "{ids:?}");
        assert!(app.plugins.findings().iter().any(|f| f.kind == "shortcut_builtin" && f.plugin == "test.rename"));
        assert!(app.plugins.findings().iter().any(|f| f.kind == "untrusted" && f.plugin == "test.rename"));
        assert!(app.plugin_commands().iter().all(|c| c.plugin != "test.rename" || c.keys.is_none()), "the program's Ctrl+S stays its own");
        assert!(app.plugin_commands().iter().any(|c| c.command == "make" && c.keys.is_some()));
        // a declarative command: a draft, applied as one step
        let undo = app.history.undo_label().map(|l| l.to_string());
        app.plugin_invoke("example.physical-map", "tints");
        wait(&mut app);
        let (ok, draft, msg) = app.plugins.preview_ok().unwrap();
        assert!(ok && draft, "{msg}");
        let p = app.plugins.preview.take().unwrap();
        app.plugin_apply(p);
        assert_ne!(app.history.undo_label().map(|l| l.to_string()), undo);
        assert!(app.doc.style.relief.on());
        // the hook runs only once allowed, and proposes its change
        app.plugin_event(Event::Save);
        wait(&mut app);
        assert_eq!(app.plugins.proposals(), 0, "not allowed yet");
        app.plugin_trust("test.rename");
        app.plugin_event(Event::Save);
        wait(&mut app);
        assert_eq!(app.plugins.proposals(), 1);
        assert_ne!(app.doc.entities[&city].name, "钩子城", "a proposal, not applied");
        app.plugin_do(Do::ApplyProposal(0));
        assert_eq!(app.doc.entities[&city].name, "钩子城");
        // turned off: neither its hooks nor its commands run
        app.plugin_set_enabled("test.rename", false);
        app.plugin_event(Event::Save);
        wait(&mut app);
        assert_eq!(app.plugins.proposals(), 0);
        assert!(app.prefs.plugins_off.contains(&"test.rename".to_string()));
        // a plug-in's files changed after it was allowed: allowed no more
        app.plugin_set_enabled("test.rename", true);
        std::fs::write(&f, hook.to_string().replace("钩子城", "又一城")).unwrap();
        app.plugins_rescan();
        wait(&mut app);
        assert!(app.plugins.findings().iter().any(|f| f.kind == "changed" && f.plugin == "test.rename"));
        app.plugin_event(Event::Save);
        wait(&mut app);
        assert_eq!(app.plugins.proposals(), 0);
        // a style it offers
        app.plugin_style("夜色", &app.plugins.entry("example.physical-map").unwrap().plugin.manifest.contributes.styles[1].style.clone());
        assert_eq!(app.doc.style.ocean, [18, 26, 40, 255]);
        assert!(app.doc.style.relief.on(), "what the style leaves out is kept");
        // removed: its folder goes; a manifest standing alone, just that file
        let dir = app.plugins.entry("example.physical-map").unwrap().plugin.dir.clone();
        app.plugin_remove("example.physical-map");
        assert!(!dir.exists() && app.plugins.entry("example.physical-map").is_none());
        app.plugin_remove("test.rename");
        assert!(!f.exists() && folder.is_dir(), "{:?}", app.plugins.error);
    }
}
