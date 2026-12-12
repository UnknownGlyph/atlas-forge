//! Plug-ins (manifest schema 2): commands made of requests or run by an
//! external program of any language over a JSON-lines protocol, hooks run
//! when a map is opened or saved, style presets, dependencies and declared
//! conflicts, permissions; the set installed checked for conflicts, and
//! each plug-in's risk assessed. Schema 1 manifests ([`crate::automation`])
//! are read as schema 2.
//!
//! Every command runs on a draft of the map, all or nothing: the host keeps
//! the draft only when the whole command succeeds, and the desktop shows it
//! for the user to apply as one undoable step. Plug-ins never write files
//! through the host (`preview.render` and `draft.save` are refused); an
//! external program can of course do anything its own process may, which
//! is why it needs the `program` permission, a trust confirmation bound to
//! the plug-in's fingerprint, and is rated the highest risk.

use crate::automation::{self, Parameter};
use crate::Session;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

/// The manifest schema written now (1 is still read).
pub const SCHEMA: u32 = 2;
/// The program protocol's version.
pub const PROTOCOL: u32 = 1;
/// A manifest's file name inside a plug-in's folder.
pub const MANIFEST: &str = "plugin.json";

/// What a plug-in may do. Reading the map needs none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Read the map (implied; may be written for clarity).
    Read,
    /// Change the draft: draw, name, colour, set data, style.
    Edit,
    /// Delete entities and features, replace the world or its terrain.
    Delete,
    /// Run an external program.
    Program,
    /// Run commands by themselves when a map is opened or saved.
    Hooks,
}

impl Permission {
    pub fn label(self) -> &'static str {
        match self {
            Permission::Read => "读取地图",
            Permission::Edit => "修改草稿",
            Permission::Delete => "删除或替换",
            Permission::Program => "运行外部程序",
            Permission::Hooks => "自动运行",
        }
    }
}

/// An external program a command runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    /// The program and its arguments; a first item naming a file in the
    /// plug-in's folder runs that file, otherwise it is looked up as a
    /// command (`python`, `node`…).
    pub run: Vec<String>,
    /// Seconds before it is stopped (default 120, at most 3600).
    #[serde(default = "default_timeout")]
    pub timeout_s: u64,
    /// Requests it may make (default 100 000).
    #[serde(default = "default_requests")]
    pub max_requests: usize,
}

fn default_timeout() -> u64 {
    120
}
fn default_requests() -> usize {
    100_000
}

/// A command: requests (with `{"$param": …}` references) or a program.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: BTreeMap<String, Parameter>,
    #[serde(default)]
    pub requests: Vec<Value>,
    #[serde(default)]
    pub program: Option<Program>,
    /// A keyboard shortcut, as `Ctrl+Shift+R`.
    #[serde(default)]
    pub shortcut: Option<String>,
    /// Where it is listed, as `工具/河流` (the plug-in's name when not given).
    #[serde(default)]
    pub menu: Option<String>,
}

/// When a hook runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A map was opened (or a new one begun).
    Open,
    /// The map was saved.
    Save,
}

impl Event {
    pub fn label(self) -> &'static str {
        match self {
            Event::Open => "打开地图时",
            Event::Save => "保存地图后",
        }
    }
}

/// A command run by itself on an event, with its parameters' defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub event: Event,
    pub command: String,
}

/// A map style offered by a plug-in: a partial style (as `edit.set_style`
/// takes it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StylePreset {
    pub id: String,
    pub name: String,
    pub style: Value,
}

/// What a plug-in adds besides commands.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contributions {
    #[serde(default)]
    pub styles: Vec<StylePreset>,
}

/// A plug-in's manifest.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub homepage: String,
    /// The versions of Atlas Forge it works with, as `>=0.3.0, <0.5`.
    #[serde(default)]
    pub atlas: Option<String>,
    /// Plug-ins it needs, with the versions it works with.
    #[serde(default)]
    pub requires: BTreeMap<String, String>,
    /// Plug-ins it cannot be used with.
    #[serde(default)]
    pub conflicts: Vec<String>,
    #[serde(default)]
    pub permissions: BTreeSet<Permission>,
    #[serde(default)]
    pub commands: Vec<Command>,
    #[serde(default)]
    pub hooks: Vec<Hook>,
    #[serde(default)]
    pub contributes: Contributions,
}

/// An identifier: ASCII letters, digits, `.`, `-` and `_`.
pub fn identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

/// How an operation is classed for permissions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpClass {
    /// Reads the map.
    Query,
    /// Changes the draft.
    Edit,
    /// Deletes, or replaces the world or its terrain.
    Delete,
    /// About the draft itself (`draft.changes`, `draft.discard`).
    Draft,
    /// Writes a file (never from a plug-in).
    File,
    /// Not an operation of this version.
    Unknown,
}

/// The class of an operation.
pub fn op_class(op: &str) -> OpClass {
    match op {
        "preview.render" | "draft.save" => OpClass::File,
        "draft.changes" | "draft.discard" => OpClass::Draft,
        "automation.capabilities" => OpClass::Query,
        "edit.delete" | "edit.remove_urban" | "edit.generate_world" | "edit.generate_geography" => OpClass::Delete,
        _ if !crate::mcp::operations().contains(&op) => OpClass::Unknown,
        _ if op.starts_with("edit.") => OpClass::Edit,
        _ => OpClass::Query,
    }
}

/// What part of the map an edit writes (for hooks that may race).
pub fn op_scope(op: &str) -> &'static str {
    match op {
        "edit.transfer" | "edit.draw_land" | "edit.draw_lake" | "edit.partition" | "edit.annex" | "edit.secede" | "edit.campaign" | "edit.sketch" | "edit.fill_area" => "领土",
        "edit.create" | "edit.rename" | "edit.set_color" | "edit.set_lifespan" | "edit.set_parent" | "edit.set_capital" | "edit.auto_colour" | "edit.delete" => "实体",
        "edit.add_river" | "edit.add_route" => "河流与线路",
        "edit.add_symbol" | "edit.add_label" | "edit.add_event" => "标注与事件",
        "edit.add_field" | "edit.set_value" | "edit.import_table" => "数据",
        "edit.set_theme" | "edit.set_style" | "edit.set_relief" | "edit.set_visibility" => "样式",
        "edit.add_street" | "edit.add_building" | "edit.add_plot" | "edit.fill_town" | "edit.remove_urban" => "城市街区",
        "edit.generate_geography" => "地形与气候",
        "edit.generate_world" => "整个世界",
        _ => "其他",
    }
}

/// The permission an operation needs (`None`: none, or never allowed).
fn needs(class: OpClass) -> Option<Permission> {
    match class {
        OpClass::Edit => Some(Permission::Edit),
        OpClass::Delete => Some(Permission::Delete),
        _ => None,
    }
}

/// Every operation in a request list (nested batches are not a thing:
/// each item is one request).
fn ops(requests: &[Value]) -> impl Iterator<Item = &str> {
    requests.iter().filter_map(|r| r["op"].as_str())
}

impl Manifest {
    /// Read a manifest of schema 1 or 2 from JSON.
    pub fn from_value(value: Value) -> Result<Self, String> {
        let schema = value["schema"].as_u64().ok_or("清单需要 schema（1 或 2）")?;
        let manifest = match schema {
            1 => {
                let old: automation::Plugin = serde_json::from_value(value).map_err(|e| e.to_string())?;
                old.check()?;
                // what its requests do is what it may do
                let mut permissions = BTreeSet::new();
                for c in &old.commands {
                    for op in ops(&c.requests) {
                        if let Some(p) = needs(op_class(op)) {
                            permissions.insert(p);
                        }
                    }
                }
                Manifest {
                    schema: 1,
                    id: old.id,
                    name: old.name,
                    version: old.version,
                    description: String::new(),
                    author: String::new(),
                    homepage: String::new(),
                    atlas: None,
                    requires: BTreeMap::new(),
                    conflicts: vec![],
                    permissions,
                    commands: old
                        .commands
                        .into_iter()
                        .map(|c| Command { id: c.id, label: c.label, description: c.description, parameters: c.parameters, requests: c.requests, program: None, shortcut: None, menu: None })
                        .collect(),
                    hooks: vec![],
                    contributes: Contributions::default(),
                }
            }
            2 => serde_json::from_value(value).map_err(|e| e.to_string())?,
            n => return Err(format!("不支持的插件清单版本 {n}（本版本读 1 和 2）")),
        };
        manifest.validate()?;
        Ok(manifest)
    }

    /// Read and check a manifest file.
    pub fn load(path: &Path) -> Result<Self, String> {
        let value: Value = automation::read_json(path)?;
        Self::from_value(value).map_err(|e| format!("{}：{e}", path.display()))
    }

    /// The manifest's own rules: identifiers, names, commands with requests
    /// or a program (not both), every operation known and not writing files,
    /// parameters well defined, hooks on commands of the plug-in, the
    /// permissions its requests and hooks need declared.
    pub fn validate(&self) -> Result<(), String> {
        if !identifier(&self.id) || self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err("插件需要有效的 id（字母、数字、点、短横线、下划线）、名称和版本".into());
        }
        parse_version(&self.version).ok_or_else(|| format!("版本号“{}”不是 主.次.修订 的形式", self.version))?;
        if let Some(req) = &self.atlas {
            check_requirement(req)?;
        }
        for (id, req) in &self.requires {
            if !identifier(id) {
                return Err(format!("依赖的插件 id 无效：{id}"));
            }
            check_requirement(req)?;
        }
        if self.commands.is_empty() && self.contributes.styles.is_empty() {
            return Err("插件既没有命令，也没有提供样式".into());
        }
        let mut ids = BTreeSet::new();
        for c in &self.commands {
            if !identifier(&c.id) || c.label.trim().is_empty() || !ids.insert(&c.id) {
                return Err(format!("命令标识无效或重复：{}", c.id));
            }
            match (&c.program, c.requests.is_empty()) {
                (Some(_), false) => return Err(format!("命令 {} 不能同时有 requests 和 program", c.id)),
                (None, true) => return Err(format!("命令 {} 没有 requests，也没有 program", c.id)),
                (Some(p), true) => {
                    if p.run.is_empty() || p.run[0].trim().is_empty() {
                        return Err(format!("命令 {} 的 program.run 为空", c.id));
                    }
                    if !self.permissions.contains(&Permission::Program) {
                        return Err(format!("命令 {} 运行外部程序，清单需要声明权限 program", c.id));
                    }
                    if p.timeout_s == 0 || p.timeout_s > 3600 {
                        return Err(format!("命令 {} 的 timeout_s 须在 1–3600 秒之间", c.id));
                    }
                }
                (None, false) => {}
            }
            for (name, spec) in &c.parameters {
                if !identifier(name) || spec.label.trim().is_empty() || spec.default.as_ref().is_some_and(|v| !spec.kind.valid(v)) {
                    return Err(format!("命令 {} 的参数定义无效：{name}", c.id));
                }
            }
            for req in &c.requests {
                let op = req["op"].as_str().ok_or_else(|| format!("命令 {} 的 op 须为固定字符串", c.id))?;
                match op_class(op) {
                    OpClass::File => return Err(format!("命令 {} 不能使用写文件的操作 {op}：插件只修改草稿", c.id)),
                    OpClass::Unknown => return Err(format!("命令 {} 使用了未知的操作 {op}（拼写？或需要更新的 Atlas Forge）", c.id)),
                    class => {
                        if let Some(p) = needs(class) {
                            if !self.permissions.contains(&p) {
                                return Err(format!("命令 {} 使用 {op}，清单需要声明权限 {}", c.id, serde_json::to_value(p).unwrap_or_default().as_str().unwrap_or_default()));
                            }
                        }
                    }
                }
                automation::visit_params(req, &|name| if c.parameters.contains_key(name) { Ok(Value::Null) } else { Err(format!("命令 {} 引用了未定义的参数 {name}", c.id)) })?;
            }
            if let Some(s) = &c.shortcut {
                shortcut_key(s).ok_or_else(|| format!("命令 {} 的快捷键“{s}”无法识别（形如 Ctrl+Shift+R）", c.id))?;
            }
        }
        for h in &self.hooks {
            let c = self.command(&h.command).map_err(|_| format!("钩子指向不存在的命令 {}", h.command))?;
            if !self.permissions.contains(&Permission::Hooks) {
                return Err("清单有钩子，需要声明权限 hooks".into());
            }
            if c.parameters.values().any(|p| p.default.is_none()) {
                return Err(format!("钩子运行的命令 {} 有参数没有默认值", c.id));
            }
        }
        let mut styles = BTreeSet::new();
        for s in &self.contributes.styles {
            if !identifier(&s.id) || s.name.trim().is_empty() || !styles.insert(&s.id) || !s.style.is_object() {
                return Err(format!("样式标识无效、重复或内容不是对象：{}", s.id));
            }
        }
        Ok(())
    }

    /// The command with this identifier.
    pub fn command(&self, id: &str) -> Result<&Command, String> {
        self.commands.iter().find(|c| c.id == id).ok_or_else(|| format!("插件 {} 没有命令 {id}", self.id))
    }

    /// What parts of the map it may write: by its requests' operations, or
    /// everything when a program decides.
    pub fn writes(&self, command: &Command) -> BTreeSet<&'static str> {
        if command.program.is_some() {
            return if self.permissions.iter().any(|p| matches!(p, Permission::Edit | Permission::Delete)) { BTreeSet::from(["全部（外部程序）"]) } else { BTreeSet::new() };
        }
        ops(&command.requests).filter(|op| matches!(op_class(op), OpClass::Edit | OpClass::Delete)).map(op_scope).collect()
    }

    /// How much could go wrong, and why.
    pub fn risk(&self) -> Assessment {
        let mut level = Risk::Low;
        let mut reasons = Vec::new();
        let mut raise = |r: Risk, why: String| {
            level = level.max(r);
            reasons.push(why);
        };
        if self.commands.iter().any(|c| c.program.is_some()) {
            let runs: BTreeSet<String> = self.commands.iter().filter_map(|c| c.program.as_ref()).map(|p| p.run.join(" ")).collect();
            raise(Risk::Critical, format!("运行外部程序（{}）：它以你的账户权限运行，能读写本机文件、联网，Atlas Forge 无法限制", runs.into_iter().collect::<Vec<_>>().join("；")));
        }
        if !self.hooks.is_empty() {
            let events: BTreeSet<&str> = self.hooks.iter().map(|h| h.event.label()).collect();
            raise(Risk::High, format!("{}自动运行（结果仍需你确认才应用）", events.into_iter().collect::<Vec<_>>().join("、")));
        }
        let deletes: BTreeSet<&str> = self.commands.iter().flat_map(|c| ops(&c.requests)).filter(|op| op_class(op) == OpClass::Delete).collect();
        if !deletes.is_empty() || (self.permissions.contains(&Permission::Delete) && self.commands.iter().any(|c| c.program.is_some())) {
            let what = if deletes.is_empty() { "外部程序可删除或替换".to_string() } else { deletes.into_iter().collect::<Vec<_>>().join("、") };
            raise(Risk::High, format!("可删除要素或替换整个世界、地形（{what}）"));
        }
        if self.permissions.contains(&Permission::Edit) || self.commands.iter().any(|c| ops(&c.requests).any(|op| op_class(op) == OpClass::Edit)) {
            raise(Risk::Medium, "修改地图草稿（先预览，确认后作为一步应用，可撤销）".into());
        }
        if !self.contributes.styles.is_empty() {
            reasons.push(format!("提供 {} 种地图样式", self.contributes.styles.len()));
        }
        if reasons.is_empty() {
            reasons.push("只读取地图".into());
        }
        Assessment { level, reasons }
    }
}

/// Risk levels, least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
    Critical,
}

impl Risk {
    pub fn label(self) -> &'static str {
        match self {
            Risk::Low => "低",
            Risk::Medium => "中",
            Risk::High => "高",
            Risk::Critical => "极高",
        }
    }
}

/// A plug-in's risk and the reasons for it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Assessment {
    pub level: Risk,
    pub reasons: Vec<String>,
}

// ---------------------------------------------------------------- versions

/// `major.minor.patch` (a missing part is 0; a pre-release suffix after
/// `-` or `+` is ignored).
pub fn parse_version(s: &str) -> Option<[u64; 3]> {
    let core = s.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut out = [0u64; 3];
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    for (i, p) in parts.iter().enumerate() {
        out[i] = p.parse().ok()?;
    }
    Some(out)
}

fn check_requirement(req: &str) -> Result<(), String> {
    version_matches(req, "0.0.0").map(|_| ())
}

/// Whether `version` meets `req`: comparators joined by commas (all must
/// hold): `>=1.2`, `>1.2`, `<=1.2`, `<2`, `=1.2.3`, `1.2.3`, `^1.2` (the
/// same major version, or minor when the major is 0), `~1.2` (the same
/// minor version), `*`.
pub fn version_matches(req: &str, version: &str) -> Result<bool, String> {
    let v = parse_version(version).ok_or_else(|| format!("版本号无效：{version}"))?;
    let mut all = true;
    for part in req.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if part == "*" {
            continue;
        }
        let (op, rest) = ["<=", ">=", "<", ">", "=", "^", "~"].iter().find_map(|op| part.strip_prefix(op).map(|r| (*op, r))).unwrap_or(("=", part));
        let r = parse_version(rest).ok_or_else(|| format!("版本要求无法识别：{part}"))?;
        let ok = match op {
            "<=" => v <= r,
            ">=" => v >= r,
            "<" => v < r,
            ">" => v > r,
            "^" if r[0] > 0 => v[0] == r[0] && v >= r,
            "^" => v[0] == 0 && v[1] == r[1] && v >= r,
            "~" => v[0] == r[0] && v[1] == r[1] && v >= r,
            _ => v == r,
        };
        all &= ok;
    }
    Ok(all)
}

// ---------------------------------------------------------------- shortcuts

/// A shortcut in one spelling: `Ctrl+Alt+Shift+KEY` (the key in capitals;
/// `Cmd`, `Command` and `Control` read as Ctrl). `None` when not a shortcut.
pub fn shortcut_key(s: &str) -> Option<String> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key = None;
    for part in s.split('+').map(str::trim) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "cmd" | "command" => ctrl = true,
            "alt" | "option" => alt = true,
            "shift" => shift = true,
            "" => return None,
            k => {
                if key.is_some() {
                    return None;
                }
                key = Some(k.to_ascii_uppercase());
            }
        }
    }
    let key = key?;
    Some(format!("{}{}{}{key}", if ctrl { "Ctrl+" } else { "" }, if alt { "Alt+" } else { "" }, if shift { "Shift+" } else { "" }))
}

// ---------------------------------------------------------------- the set

/// A plug-in found on disk.
#[derive(Clone, Debug)]
pub struct Installed {
    pub manifest: Manifest,
    /// Its manifest file.
    pub file: PathBuf,
    /// Its folder (programs run there).
    pub dir: PathBuf,
    /// SHA-256 of its manifest and every file in its folder.
    pub fingerprint: String,
    pub enabled: bool,
}

impl Installed {
    /// Read the plug-in whose manifest this is.
    pub fn load(file: &Path) -> Result<Self, String> {
        let manifest = Manifest::load(file)?;
        let dir = file.parent().unwrap_or(Path::new(".")).to_path_buf();
        let fingerprint = fingerprint(file, &dir, manifest_is_alone(file))?;
        Ok(Self { manifest, file: file.to_path_buf(), dir, fingerprint, enabled: true })
    }
}

/// A manifest not named `plugin.json` stands alone: its folder holds other
/// things, not the plug-in's.
fn manifest_is_alone(file: &Path) -> bool {
    file.file_name().and_then(|n| n.to_str()) != Some(MANIFEST)
}

/// Every plug-in in a folder: each sub-folder with a `plugin.json`, and
/// `*.atlas-plugin.json` files; with the files that could not be read.
pub fn scan(folder: &Path) -> (Vec<Installed>, Vec<(PathBuf, String)>) {
    let mut found = Vec::new();
    let mut failed = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return (found, failed) };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for p in paths {
        let file = if p.is_dir() {
            p.join(MANIFEST)
        } else if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.ends_with(".atlas-plugin.json")) {
            p.clone()
        } else {
            continue;
        };
        if !file.is_file() {
            continue;
        }
        match Installed::load(&file) {
            Ok(i) => found.push(i),
            Err(e) => failed.push((file, e)),
        }
    }
    (found, failed)
}

/// Copy a plug-in into the plug-ins folder: a `plugin.json` with its whole
/// folder, any other manifest file alone (as `<id>/plugin.json`). Returns
/// the installed manifest's path. An installed plug-in of the same id is
/// replaced.
pub fn install(manifest: &Path, folder: &Path) -> Result<PathBuf, String> {
    let m = Manifest::load(manifest)?;
    let target = folder.join(&m.id);
    let alone = manifest_is_alone(manifest);
    let source = manifest.parent().unwrap_or(Path::new(".")).to_path_buf();
    // installing what is already installed there (or a folder into itself)
    // would remove what it copies from
    let canon = |p: &Path| std::fs::canonicalize(p).ok();
    if let (Some(src), Some(dst)) = (canon(&source), canon(&target)) {
        if !alone && (src == dst || dst.starts_with(&src) || src.starts_with(&dst)) {
            return Err(format!("{} 已经安装在插件文件夹中", m.id));
        }
    }
    if let (Some(src), Some(dir)) = (canon(&source), canon(folder)) {
        if !alone && dir.starts_with(&src) {
            return Err("插件文件夹在要安装的文件夹之内：请选择插件自己的文件夹".into());
        }
    }
    if !alone {
        // a plug-in's own folder, not a whole drive or downloads folder
        let (files, bytes) = tree_size(&source, 0)?;
        if files > MAX_FILES || bytes > MAX_BYTES {
            return Err(format!("插件文件夹过大（{files} 个文件，{} MB）：plugin.json 应放在只含插件文件的文件夹中", bytes / 1_000_000));
        }
    }
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| format!("无法替换已安装的 {}：{e}", m.id))?;
    }
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    if alone {
        std::fs::copy(manifest, target.join(MANIFEST)).map_err(|e| e.to_string())?;
    } else {
        copy_tree(&source, &target, 0)?;
    }
    Ok(target.join(MANIFEST))
}

/// At most this many files, and bytes, in a plug-in's folder.
const MAX_FILES: usize = 5_000;
const MAX_BYTES: u64 = 512_000_000;

/// Files and bytes in a folder (links not followed); stops counting once
/// past the limits.
fn tree_size(dir: &Path, depth: usize) -> Result<(usize, u64), String> {
    if depth > 8 {
        return Err("插件文件夹层级过深".into());
    }
    let (mut files, mut bytes) = (0usize, 0u64);
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let kind = e.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            let (f, b) = tree_size(&e.path(), depth + 1)?;
            files += f;
            bytes += b;
        } else if kind.is_file() {
            files += 1;
            bytes += e.metadata().map_or(0, |m| m.len());
        }
        if files > MAX_FILES || bytes > MAX_BYTES {
            break;
        }
    }
    Ok((files, bytes))
}

fn copy_tree(from: &Path, to: &Path, depth: usize) -> Result<(), String> {
    if depth > 8 {
        return Err("插件文件夹层级过深".into());
    }
    for e in std::fs::read_dir(from).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let kind = e.file_type().map_err(|e| e.to_string())?;
        if kind.is_symlink() {
            continue;
        } else if kind.is_dir() {
            std::fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
            copy_tree(&src, &dst, depth + 1)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// SHA-256 over the manifest and, unless it stands alone, every file in
/// its folder (by relative path, in order).
pub fn fingerprint(file: &Path, dir: &Path, alone: bool) -> Result<String, String> {
    let mut files: Vec<PathBuf> = vec![];
    if alone {
        files.push(file.to_path_buf());
    } else {
        collect(dir, &mut files, 0);
        files.sort();
    }
    let mut data = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(dir).unwrap_or(f).to_string_lossy().replace('\\', "/");
        data.extend_from_slice(rel.as_bytes());
        data.push(0);
        let bytes = std::fs::read(f).map_err(|e| format!("无法读取 {}：{e}", f.display()))?;
        data.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        data.extend_from_slice(&bytes);
        if data.len() > 256 << 20 {
            return Err("插件文件合计超过 256 MB".into());
        }
    }
    Ok(sha256::hex(&data))
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_dir() {
            // caches a program writes do not change what it is
            if e.file_name() != "__pycache__" {
                collect(&e.path(), out, depth + 1);
            }
        } else if kind.is_file() {
            out.push(e.path());
        }
    }
}

/// A shortcut or a menu entry the host already uses.
#[derive(Clone, Debug)]
pub struct Reserved {
    pub label: String,
    pub shortcut: Option<String>,
}

/// How serious a finding is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// The plug-in cannot be used as it is (it is not run).
    Error,
    /// It works, but something clashes or may surprise.
    Warning,
    Info,
}

/// One thing the check found.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Finding {
    pub level: Level,
    /// A short key: `duplicate_id`, `declared_conflict`, `missing_dependency`,
    /// `dependency_version`, `atlas_version`, `shortcut_builtin`,
    /// `shortcut_clash`, `menu_clash`, `style_clash`, `hook_overlap`,
    /// `untrusted`, `changed`, `disabled_dependency`.
    pub kind: &'static str,
    pub plugin: String,
    /// The other plug-in, when two clash.
    pub other: Option<String>,
    pub text: String,
}

/// Checks the plug-ins installed (the enabled ones against each other and
/// the host): duplicates, declared conflicts, dependencies and versions,
/// shortcuts taken by the host or another plug-in, menu entries and style
/// names given twice, hooks on one event writing the same part of the map
/// (the order they run in then decides the result).
pub fn check(plugins: &[Installed], atlas_version: &str, reserved: &[Reserved]) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |level, kind, plugin: &str, other: Option<&str>, text: String| out.push(Finding { level, kind, plugin: plugin.into(), other: other.map(Into::into), text });
    let on: Vec<&Installed> = plugins.iter().filter(|p| p.enabled).collect();
    let by_id: HashMap<&str, Vec<&Installed>> = plugins.iter().fold(HashMap::new(), |mut m, p| {
        m.entry(p.manifest.id.as_str()).or_default().push(p);
        m
    });
    let mut ids: Vec<&&str> = by_id.keys().collect();
    ids.sort();
    for id in ids {
        let copies = &by_id[*id];
        if copies.len() > 1 {
            let files: Vec<String> = copies.iter().map(|p| format!("{}（{}）", p.file.display(), p.manifest.version)).collect();
            add(Level::Error, "duplicate_id", id, None, format!("同一 id 装了 {} 份：{}；只保留一份", copies.len(), files.join("、")));
        }
    }
    for p in &on {
        let m = &p.manifest;
        if let Some(req) = &m.atlas {
            if !version_matches(req, atlas_version).unwrap_or(false) {
                add(Level::Error, "atlas_version", &m.id, None, format!("需要 Atlas Forge {req}，当前为 {atlas_version}"));
            }
        }
        for (dep, req) in &m.requires {
            match by_id.get(dep.as_str()).and_then(|v| v.first()) {
                None => add(Level::Error, "missing_dependency", &m.id, Some(dep), format!("需要插件 {dep}（{req}），没有安装")),
                Some(d) if !version_matches(req, &d.manifest.version).unwrap_or(false) => {
                    add(Level::Error, "dependency_version", &m.id, Some(dep), format!("需要 {dep} {req}，安装的是 {}", d.manifest.version))
                }
                Some(d) if !d.enabled => add(Level::Warning, "disabled_dependency", &m.id, Some(dep), format!("依赖的 {dep} 已停用")),
                _ => {}
            }
        }
        for other in &m.conflicts {
            if on.iter().any(|q| q.manifest.id == *other) {
                add(Level::Error, "declared_conflict", &m.id, Some(other), format!("声明与 {other} 冲突，二者同时启用"));
            }
        }
    }
    // shortcuts, menu entries, styles, hooks
    let mut keys: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut entries: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut styles: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut hooks: BTreeMap<Event, Vec<(String, BTreeSet<&'static str>)>> = BTreeMap::new();
    let builtin: HashMap<String, &str> = reserved.iter().filter_map(|r| r.shortcut.as_deref().and_then(shortcut_key).map(|k| (k, r.label.as_str()))).collect();
    for p in &on {
        let m = &p.manifest;
        for c in &m.commands {
            if let Some(k) = c.shortcut.as_deref().and_then(shortcut_key) {
                if let Some(label) = builtin.get(&k) {
                    add(Level::Warning, "shortcut_builtin", &m.id, None, format!("命令「{}」的快捷键 {k} 已用于「{label}」：内置命令优先，这个快捷键不生效", c.label));
                }
                keys.entry(k).or_default().push((m.id.clone(), c.label.clone()));
            }
            let place = format!("{}/{}", c.menu.as_deref().unwrap_or(&m.name), c.label);
            entries.entry(place).or_default().push(m.id.clone());
        }
        for s in &m.contributes.styles {
            styles.entry(s.name.clone()).or_default().push(m.id.clone());
        }
        for h in &m.hooks {
            if let Ok(c) = m.command(&h.command) {
                let writes = m.writes(c);
                if !writes.is_empty() {
                    hooks.entry(h.event).or_default().push((m.id.clone(), writes));
                }
            }
        }
    }
    for (k, users) in &keys {
        let plugins: BTreeSet<&str> = users.iter().map(|u| u.0.as_str()).collect();
        if users.len() > 1 {
            let who: Vec<String> = users.iter().map(|(id, label)| format!("{id}「{label}」")).collect();
            let (first, rest) = (users[0].0.as_str(), plugins.iter().find(|p| **p != users[0].0).copied());
            add(Level::Warning, "shortcut_clash", first, rest, format!("快捷键 {k} 被 {} 同时使用：都不生效，请在其中一个清单里改掉", who.join("、")));
        }
    }
    for (place, users) in &entries {
        if users.len() > 1 {
            add(Level::Warning, "menu_clash", &users[0], users.get(1).map(String::as_str), format!("菜单项「{place}」重复（{}）", users.join("、")));
        }
    }
    for (name, users) in &styles {
        if users.len() > 1 {
            add(Level::Warning, "style_clash", &users[0], users.get(1).map(String::as_str), format!("样式名「{name}」重复（{}）", users.join("、")));
        }
    }
    for (event, list) in &hooks {
        for (i, (a, wa)) in list.iter().enumerate() {
            for (b, wb) in &list[i + 1..] {
                let shared: Vec<&str> = wa.iter().filter(|w| wb.contains(*w) || w.starts_with("全部") || wb.iter().any(|x| x.starts_with("全部"))).copied().collect();
                if !shared.is_empty() && a != b {
                    add(Level::Warning, "hook_overlap", a, Some(b), format!("{}，{a} 与 {b} 都会修改{}：各自生成草稿、分别确认，后应用的一个基于已改变的地图需要重新生成", event.label(), shared.join("、")));
                }
            }
        }
    }
    out.sort_by(|a, b| (a.level, &a.plugin, a.kind).cmp(&(b.level, &b.plugin, b.kind)));
    out
}

// ---------------------------------------------------------------- running

/// How a command run went.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Outcome {
    pub ok: bool,
    /// The program's closing message (`plugin.done`), or the error.
    pub message: String,
    /// Lines it logged (`plugin.log`).
    pub log: Vec<String>,
    /// Requests answered.
    pub requests: usize,
    /// The answers of a request list, or the last few of a program.
    pub results: Vec<Value>,
    /// One-based number of the request that failed.
    pub failed_at: Option<usize>,
    /// The end of what the program wrote to its error stream.
    pub stderr: String,
    pub ms: f64,
}

/// News from a program while it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub message: String,
    /// 0–1, when it says.
    pub fraction: Option<f64>,
}

/// Runs a command on the session's draft, all or nothing: its requests as
/// a batch, or its program over the protocol (see the plug-in manual).
/// `cancel` stops a program; `progress` hears its news.
pub fn run(session: &mut Session, plugin: &Installed, command: &Command, params: &Map<String, Value>, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let t0 = Instant::now();
    let mut outcome = match &command.program {
        None => match automation_expand(command, params) {
            Ok(requests) => {
                let report = automation::run_batch(session, &requests);
                Outcome {
                    ok: report.ok,
                    message: if report.ok { String::new() } else { report.results.last().and_then(|r| r["error"]["message"].as_str()).unwrap_or("失败").to_string() },
                    requests: report.results.len(),
                    results: report.results,
                    failed_at: report.failed_at,
                    ..Default::default()
                }
            }
            Err(e) => Outcome { message: e, ..Default::default() },
        },
        Some(program) => {
            let original = (session.draft.clone(), session.log.clone());
            let out = run_program(session, plugin, command, program, params, cancel, progress);
            if !out.ok {
                (session.draft, session.log) = original;
            }
            out
        }
    };
    outcome.ms = t0.elapsed().as_secs_f64() * 1e3;
    outcome
}

/// A request list's parameters filled in.
fn automation_expand(command: &Command, params: &Map<String, Value>) -> Result<Vec<Value>, String> {
    if let Some(name) = params.keys().find(|k| !command.parameters.contains_key(*k)) {
        return Err(format!("未知插件参数 {name}"));
    }
    let mut values = BTreeMap::new();
    for (name, p) in &command.parameters {
        let v = params.get(name).or(p.default.as_ref()).ok_or_else(|| format!("缺少插件参数 {name}"))?;
        if !p.kind.valid(v) {
            return Err(format!("插件参数 {name} 的类型不符"));
        }
        values.insert(name.as_str(), v.clone());
    }
    command.requests.iter().map(|r| automation::visit_params(r, &|n| values.get(n).cloned().ok_or_else(|| format!("未定义的插件参数 {n}")))).collect()
}

/// The values of a command's parameters: those given, the defaults for the rest.
pub fn parameters(command: &Command, given: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    for (name, p) in &command.parameters {
        let v = given.get(name).or(p.default.as_ref()).ok_or_else(|| format!("缺少插件参数 {name}"))?;
        if !p.kind.valid(v) {
            return Err(format!("插件参数 {name} 的类型不符"));
        }
        out.insert(name.clone(), v.clone());
    }
    if let Some(name) = given.keys().find(|k| !command.parameters.contains_key(*k)) {
        return Err(format!("未知插件参数 {name}"));
    }
    Ok(out)
}

const LINE_MAX: usize = 64 << 20;

fn run_program(session: &mut Session, plugin: &Installed, command: &Command, program: &Program, params: &Map<String, Value>, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let mut out = Outcome::default();
    let params = match parameters(command, params) {
        Ok(p) => p,
        Err(e) => {
            out.message = e;
            return out;
        }
    };
    let first = &program.run[0];
    let local = plugin.dir.join(first);
    let exe: PathBuf = if !Path::new(first).is_absolute() && local.is_file() { local } else { PathBuf::from(first) };
    let mut child = match std::process::Command::new(&exe)
        .args(&program.run[1..])
        .current_dir(&plugin.dir)
        .env("ATLAS_PLUGIN_ID", &plugin.manifest.id)
        .env("ATLAS_PLUGIN_DIR", &plugin.dir)
        .env("ATLAS_VERSION", env!("CARGO_PKG_VERSION"))
        .env("ATLAS_PROTOCOL", PROTOCOL.to_string())
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            out.message = format!("无法启动 {}：{e}", exe.display());
            return out;
        }
    };
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        out.message = "无法连接程序的输入输出".into();
        return out;
    };
    // what it writes, line by line, on its own thread
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    std::thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        loop {
            let mut line = Vec::new();
            match r.by_ref().take(LINE_MAX as u64 + 1).read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) if line.len() > LINE_MAX => {
                    let _ = tx.send(Err("程序输出的一行超过 64 MB".into()));
                    break;
                }
                Ok(_) => {
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    if !text.is_empty() && tx.send(Ok(text)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e.to_string()));
                    break;
                }
            }
        }
    });
    let errors = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let sink = errors.clone();
    std::thread::spawn(move || {
        let mut r = BufReader::new(stderr);
        let mut buf = [0u8; 4096];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut e = sink.lock().unwrap_or_else(|p| p.into_inner());
            e.extend_from_slice(&buf[..n]);
            let len = e.len();
            if len > 64 << 10 {
                e.drain(..len - (64 << 10));
            }
        }
    });
    let hello = json!({
        "protocol": PROTOCOL, "atlas": env!("CARGO_PKG_VERSION"), "plugin": plugin.manifest.id, "command": command.id,
        "params": params, "permissions": plugin.manifest.permissions, "world": session.doc().meta.name,
    });
    let send = |stdin: &mut std::process::ChildStdin, v: &Value| -> Result<(), String> {
        let mut line = serde_json::to_vec(v).map_err(|e| e.to_string())?;
        line.push(b'\n');
        stdin.write_all(&line).and_then(|_| stdin.flush()).map_err(|e| format!("程序已不再读取：{e}"))
    };
    let deadline = Instant::now() + Duration::from_secs(program.timeout_s.clamp(1, 3600));
    let mut result: Result<String, String> = send(&mut stdin, &hello).map(|_| String::new());
    let mut finished = false;
    while result.is_ok() && !finished {
        if cancel.load(Ordering::Relaxed) {
            result = Err("已取消".into());
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            result = Err(format!("超过 {} 秒仍未完成，已停止", program.timeout_s));
            break;
        }
        let line = match rx.recv_timeout((deadline - now).min(Duration::from_millis(100))) {
            Ok(Ok(line)) => line,
            Ok(Err(e)) => {
                result = Err(e);
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            // its output closed: it ended without saying done
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = send(&mut stdin, &automation::invalid_json(&e.to_string()));
                continue;
            }
        };
        let op = req["op"].as_str().unwrap_or("");
        match op {
            "plugin.done" => {
                result = Ok(req["args"]["message"].as_str().unwrap_or("").to_string());
                if req["args"]["ok"] == false {
                    result = Err(req["args"]["message"].as_str().unwrap_or("程序报告失败").to_string());
                }
                finished = true;
            }
            "plugin.log" => {
                if out.log.len() < 2000 {
                    out.log.push(req["args"]["message"].as_str().map_or_else(|| req["args"].to_string(), str::to_string));
                }
            }
            "plugin.progress" => progress(Progress { message: req["args"]["message"].as_str().unwrap_or("").to_string(), fraction: req["args"]["fraction"].as_f64().map(|f| f.clamp(0.0, 1.0)) }),
            _ => {
                out.requests += 1;
                if out.requests > program.max_requests {
                    result = Err(format!("请求超过上限 {}", program.max_requests));
                    break;
                }
                let class = op_class(op);
                let refused = match class {
                    OpClass::File => Some("插件不能写文件：结果由宿主在用户确认后应用".to_string()),
                    OpClass::Unknown => None,
                    c => needs(c).filter(|p| !plugin.manifest.permissions.contains(p)).map(|p| format!("插件没有声明权限 {}", serde_json::to_value(p).unwrap_or_default().as_str().unwrap_or_default())),
                };
                let reply = match refused {
                    Some(why) => json!({"id": req["id"], "ok": false, "version": session.version(), "error": {"kind": "forbidden", "message": why}}),
                    None => automation::request(session, &req),
                };
                if out.results.len() >= 20 {
                    out.results.remove(0);
                }
                out.results.push(reply.clone());
                if let Err(e) = send(&mut stdin, &reply) {
                    result = Err(e);
                }
            }
        }
    }
    drop(stdin);
    // a moment to end by itself, then stopped
    let stop = Instant::now() + Duration::from_millis(if result.is_ok() { 3000 } else { 200 });
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if Instant::now() < stop => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    std::thread::sleep(Duration::from_millis(30));
    out.stderr = String::from_utf8_lossy(&errors.lock().unwrap_or_else(|p| p.into_inner())).trim().to_string();
    match (result, finished, status) {
        (Ok(message), true, _) => {
            out.ok = true;
            out.message = message;
        }
        (Ok(_), false, Some(s)) if s.success() => {
            out.ok = true;
            out.message = "程序已结束".into();
        }
        (Ok(_), false, s) => {
            let tail: String = out.stderr.chars().rev().take(600).collect::<Vec<_>>().into_iter().rev().collect();
            out.message = format!("程序没有完成就退出了（{}）{}", s.and_then(|s| s.code()).map_or("被终止".to_string(), |c| format!("退出码 {c}")), if tail.is_empty() { String::new() } else { format!("：{tail}") });
        }
        (Err(e), _, _) => out.message = e,
    }
    out
}

// ---------------------------------------------------------------- SHA-256

mod sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    /// The digest of `data`, in lower-case hexadecimal.
    pub fn hex(data: &[u8]) -> String {
        let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
        let mut msg = data.to_vec();
        let bits = (data.len() as u64).wrapping_mul(8);
        msg.push(0x80);
        while msg.len() % 64 != 56 {
            msg.push(0);
        }
        msg.extend_from_slice(&bits.to_be_bytes());
        for block in msg.as_chunks::<64>().0 {
            let mut w = [0u32; 64];
            for (i, c) in block.as_chunks::<4>().0.iter().enumerate() {
                w[i] = u32::from_be_bytes(*c);
            }
            for i in 16..64 {
                let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
                let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
                w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
            }
            let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
            for i in 0..64 {
                let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
                let ch = (e & f) ^ (!e & g);
                let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
                let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
                let maj = (a & b) ^ (a & c) ^ (b & c);
                let t2 = s0.wrapping_add(maj);
                hh = g;
                g = f;
                f = e;
                e = d.wrapping_add(t1);
                d = c;
                c = b;
                b = a;
                a = t1.wrapping_add(t2);
            }
            for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
                *x = x.wrapping_add(y);
            }
        }
        h.iter().map(|x| format!("{x:08x}")).collect()
    }

    #[cfg(test)]
    #[test]
    fn known_digests() {
        assert_eq!(hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&[b'a'; 1000]).len(), 64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(v: Value) -> Result<Manifest, String> {
        Manifest::from_value(v)
    }

    fn installed(v: Value) -> Installed {
        let m = manifest(v).unwrap();
        Installed { file: PathBuf::from(format!("{}.atlas-plugin.json", m.id)), dir: PathBuf::from("."), fingerprint: String::new(), enabled: true, manifest: m }
    }

    #[test]
    fn versions_and_requirements() {
        assert_eq!(parse_version("0.3.0-alpha"), Some([0, 3, 0]));
        assert_eq!(parse_version("1.2"), Some([1, 2, 0]));
        assert!(parse_version("x.1").is_none());
        assert!(version_matches(">=0.3, <0.5", "0.3.0-alpha").unwrap());
        assert!(!version_matches(">=0.3, <0.5", "0.5.1").unwrap());
        assert!(version_matches("^1.2", "1.9.0").unwrap() && !version_matches("^1.2", "2.0.0").unwrap());
        assert!(version_matches("^0.3", "0.3.4").unwrap() && !version_matches("^0.3", "0.4.0").unwrap());
        assert!(version_matches("~1.2", "1.2.9").unwrap() && !version_matches("~1.2", "1.3.0").unwrap());
        assert!(version_matches("*", "9.9.9").unwrap() && version_matches("1.0.0", "1.0").unwrap());
        assert!(version_matches(">=abc", "1.0.0").is_err());
        assert_eq!(shortcut_key("shift+ctrl+r").as_deref(), Some("Ctrl+Shift+R"));
        assert_eq!(shortcut_key("Cmd+K").as_deref(), Some("Ctrl+K"));
        assert!(shortcut_key("Ctrl+").is_none() && shortcut_key("A+B").is_none());
    }

    #[test]
    fn manifests_say_what_they_do_and_are_checked() {
        // schema 1 reads as 2, its permissions from its requests
        let old = manifest(json!({"schema": 1, "id": "old", "name": "旧", "version": "1.0.0", "commands": [{"id": "c", "label": "城", "requests": [{"op": "edit.create", "args": {"kind": "city", "name": "甲"}}]}]})).unwrap();
        assert!(old.permissions.contains(&Permission::Edit));
        assert_eq!(old.risk().level, Risk::Medium);
        // undeclared permissions, unknown operations, files, both kinds of command
        let base = |cmd: Value, perms: Value| json!({"schema": 2, "id": "p", "name": "P", "version": "1.0.0", "permissions": perms, "commands": [cmd]});
        let edit = json!({"id": "c", "label": "改", "requests": [{"op": "edit.rename", "args": {}}]});
        assert!(manifest(base(edit.clone(), json!([]))).unwrap_err().contains("edit"));
        assert!(manifest(base(edit, json!(["edit"]))).is_ok());
        assert!(manifest(base(json!({"id": "c", "label": "x", "requests": [{"op": "edit.renmae"}]}), json!(["edit"]))).unwrap_err().contains("未知的操作"));
        assert!(manifest(base(json!({"id": "c", "label": "x", "requests": [{"op": "draft.save"}]}), json!([]))).unwrap_err().contains("写文件"));
        assert!(manifest(base(json!({"id": "c", "label": "x", "requests": [{"op": "edit.delete"}]}), json!(["edit"]))).unwrap_err().contains("delete"));
        assert!(manifest(base(json!({"id": "c", "label": "x", "program": {"run": ["python", "x.py"]}}), json!([]))).unwrap_err().contains("program"));
        assert!(manifest(base(json!({"id": "c", "label": "x", "program": {"run": ["x"]}, "requests": [{"op": "world.summary"}]}), json!(["program"]))).is_err());
        assert!(manifest(base(json!({"id": "c", "label": "x", "requests": [{"op": "world.summary"}], "shortcut": "Ctrl+"}), json!([]))).is_err());
        // a read-only plug-in is low risk; a program the highest, with the reason
        let read = manifest(base(json!({"id": "c", "label": "看", "requests": [{"op": "world.summary"}]}), json!([]))).unwrap();
        assert_eq!(read.risk().level, Risk::Low);
        let prog = manifest(base(json!({"id": "c", "label": "跑", "program": {"run": ["python", "-I", "x.py"]}}), json!(["program", "edit"]))).unwrap();
        let r = prog.risk();
        assert_eq!(r.level, Risk::Critical);
        assert!(r.reasons[0].contains("python -I x.py"));
        // hooks need the permission and commands without required parameters
        let hooked = json!({"schema": 2, "id": "h", "name": "H", "version": "1.0.0", "permissions": ["hooks"], "commands": [{"id": "c", "label": "查", "requests": [{"op": "checks.run"}]}], "hooks": [{"event": "save", "command": "c"}]});
        assert_eq!(manifest(hooked.clone()).unwrap().risk().level, Risk::High);
        let mut nohook = hooked.clone();
        nohook["permissions"] = json!([]);
        assert!(manifest(nohook).is_err());
        let mut wrong = hooked;
        wrong["hooks"][0]["command"] = json!("nope");
        assert!(manifest(wrong).is_err());
        assert!(manifest(json!({"schema": 3, "id": "x", "name": "x", "version": "1"})).is_err());
    }

    #[test]
    fn the_set_is_checked_for_conflicts() {
        let cmd = |label: &str, shortcut: &str, op: &str| json!({"id": label, "label": label, "shortcut": shortcut, "requests": [{"op": op}]});
        let a = installed(json!({"schema": 2, "id": "a", "name": "A", "version": "1.0.0", "permissions": ["edit", "hooks"], "conflicts": ["b"],
            "commands": [cmd("rivers", "Ctrl+Shift+R", "edit.add_river"), cmd("undo", "Ctrl+Z", "world.summary")], "hooks": [{"event": "open", "command": "rivers"}],
            "contributes": {"styles": [{"id": "s", "name": "古旧", "style": {"tone_mix": 0.4}}]}}));
        let b = installed(json!({"schema": 2, "id": "b", "name": "A", "version": "2.0.0", "permissions": ["edit", "hooks"], "requires": {"c": ">=1.0"}, "atlas": ">=9.0",
            "commands": [cmd("rivers", "shift+ctrl+r", "edit.add_route")], "hooks": [{"event": "open", "command": "rivers"}],
            "contributes": {"styles": [{"id": "t", "name": "古旧", "style": {}}]}}));
        let mut a2 = a.clone();
        a2.manifest.version = "1.1.0".into();
        let reserved = [Reserved { label: "撤销".into(), shortcut: Some("Ctrl+Z".into()) }];
        let found = check(&[a.clone(), b.clone(), a2], "0.3.0-alpha", &reserved);
        let kinds: BTreeSet<&str> = found.iter().map(|f| f.kind).collect();
        for k in ["duplicate_id", "declared_conflict", "missing_dependency", "atlas_version", "shortcut_builtin", "shortcut_clash", "menu_clash", "style_clash", "hook_overlap"] {
            assert!(kinds.contains(k), "{k} not found in {found:#?}");
        }
        assert_eq!(found[0].level, Level::Error, "errors first");
        // disabled: out of the way
        let mut off = b;
        off.enabled = false;
        let found = check(&[a, off], "0.3.0-alpha", &reserved);
        assert!(found.iter().all(|f| !matches!(f.kind, "declared_conflict" | "hook_overlap" | "shortcut_clash")), "{found:#?}");
    }

    #[test]
    fn a_request_list_runs_all_or_nothing() {
        let p = installed(json!({"schema": 2, "id": "a", "name": "A", "version": "1.0.0", "permissions": ["edit"],
            "commands": [{"id": "c", "label": "城", "parameters": {"name": {"label": "名称", "type": "string", "default": "甲城"}},
                "requests": [{"op": "edit.create", "args": {"kind": "city", "name": {"$param": "name"}, "lon": 10, "lat": 10}}, {"op": "edit.rename", "args": {"entity": "没有这个", "name": "x"}}]}]}));
        let mut s = Session::new(map_core::sample::demo_world(), "示例");
        let cancel = AtomicBool::new(false);
        let out = run(&mut s, &p, &p.manifest.commands[0], &Map::new(), &cancel, &mut |_| {});
        assert!(!out.ok && out.failed_at == Some(2), "{out:?}");
        assert!(s.draft().is_none() || s.edit_log().is_empty(), "rolled back");
    }
}
