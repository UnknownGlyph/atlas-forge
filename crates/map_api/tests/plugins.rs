//! Plug-ins of manifest schema 2: the examples shipped, checked together;
//! a declarative command; an external program over the protocol, with its
//! permissions enforced, its time limited, and its draft kept only when it
//! succeeds.

use map_api::plugin::{self, Installed, Level, Risk};
use map_api::Session;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples")
}

fn python() -> bool {
    std::process::Command::new("python").args(["-I", "-c", "pass"]).status().is_ok_and(|s| s.success())
}

/// A plug-in whose one command is a Python program given inline.
fn inline(dir: &Path, code: &str, permissions: Value, timeout: u64) -> Installed {
    let manifest = json!({"schema": 2, "id": "test.inline", "name": "内联", "version": "1.0.0", "permissions": permissions,
        "commands": [{"id": "run", "label": "运行", "program": {"run": ["python", "-I", "-X", "utf8", "-c", code], "timeout_s": timeout}}]});
    let file = dir.join("plugin.json");
    std::fs::write(&file, serde_json::to_vec(&manifest).unwrap()).unwrap();
    Installed::load(&file).unwrap()
}

const HELPERS: &str = r#"
import json, sys
sys.stdin.reconfigure(encoding="utf-8"); sys.stdout.reconfigure(encoding="utf-8", newline="\n")
hello = json.loads(sys.stdin.readline())
def call(op, **args):
    sys.stdout.write(json.dumps({"id": 1, "op": op, "args": args}, ensure_ascii=False) + "\n"); sys.stdout.flush()
    return json.loads(sys.stdin.readline())
def tell(op, **args):
    sys.stdout.write(json.dumps({"op": op, "args": args}, ensure_ascii=False) + "\n"); sys.stdout.flush()
"#;

#[test]
fn the_examples_load_and_get_along() {
    let mut found = Vec::new();
    let (ok, bad) = plugin::scan(&examples().join("plugins"));
    assert!(bad.is_empty(), "{bad:?}");
    found.extend(ok);
    found.push(Installed::load(&examples().join("create-city.atlas-plugin.json")).unwrap());
    let ids: Vec<&str> = found.iter().map(|p| p.manifest.id.as_str()).collect();
    assert_eq!(ids.len(), 4, "{ids:?}");
    let findings = plugin::check(&found, env!("CARGO_PKG_VERSION"), &[]);
    assert!(findings.iter().all(|f| f.level != Level::Error), "{findings:#?}");
    let risk = |id: &str| found.iter().find(|p| p.manifest.id == id).unwrap().manifest.risk().level;
    assert_eq!(risk("example.capitals"), Risk::Critical);
    assert_eq!(risk("example.physical-map"), Risk::High);
    assert_eq!(risk("example.save-check"), Risk::High);
    assert_eq!(risk("atlas.example.city"), Risk::Medium);
    // a fingerprint changes with any file of the plug-in
    let p = found.iter().find(|p| p.manifest.id == "example.capitals").unwrap();
    assert_eq!(p.fingerprint.len(), 64);
    let dir = tempfile::tempdir().unwrap();
    let copy = plugin::install(&p.file, dir.path()).unwrap();
    let a = Installed::load(&copy).unwrap();
    assert_eq!(a.fingerprint, p.fingerprint, "installed as it was");
    std::fs::write(copy.parent().unwrap().join("capitals.py"), "print('changed')").unwrap();
    assert_ne!(Installed::load(&copy).unwrap().fingerprint, p.fingerprint);
    // a manifest alone is installed into a folder of its own
    let alone = plugin::install(&examples().join("create-city.atlas-plugin.json"), dir.path()).unwrap();
    assert!(alone.ends_with("atlas.example.city/plugin.json"));
    assert_eq!(plugin::scan(dir.path()).0.len(), 2);
}

#[test]
fn a_declarative_command_makes_a_physical_map() {
    let p = Installed::load(&examples().join("plugins/physical-map/plugin.json")).unwrap();
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let cancel = AtomicBool::new(false);
    let command = p.manifest.command("make").unwrap().clone();
    let out = plugin::run(&mut s, &p, &command, &Map::from_iter([("rivers".to_string(), json!(2))]), &cancel, &mut |_| {});
    assert!(out.ok, "{out:?}");
    let d = s.draft().unwrap();
    assert!(d.terrain.is_some());
    assert_eq!(d.style.relief.mode, map_core::relief::ReliefMode::Natural);
    assert_eq!(d.style.coast, [70, 90, 110, 255]);
    // a parameter of the wrong type is refused before anything runs
    let bad = plugin::run(&mut s, &p, &command, &Map::from_iter([("rivers".to_string(), json!("many"))]), &cancel, &mut |_| {});
    assert!(!bad.ok && bad.message.contains("类型"));
}

#[test]
fn an_external_program_works_on_the_draft_within_its_permissions() {
    if !python() {
        eprintln!("python not found: the program tests are skipped");
        return;
    }
    let cancel = AtomicBool::new(false);
    // the example: capitals for every country
    let p = Installed::load(&examples().join("plugins/capitals/plugin.json")).unwrap();
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let command = p.manifest.command("fill").unwrap().clone();
    let mut news = 0;
    let out = plugin::run(&mut s, &p, &command, &Map::new(), &cancel, &mut |_| news += 1);
    assert!(out.ok, "{out:?}");
    assert!(out.message.contains("首都") && !out.log.is_empty() && news > 0, "{out:?}");
    let d = s.draft().unwrap();
    assert!(d.countries().iter().all(|c| d.entities[c].capital.is_some()), "every country has a capital");

    let dir = tempfile::tempdir().unwrap();
    // reading and editing with the permission
    let p = inline(dir.path(), &format!("{HELPERS}\nr = call('world.summary')\nassert r['ok']\nr = call('edit.create', kind='city', name='程序城', lon=-80, lat=5)\ntell('plugin.done', message='ok ' + str(r['ok']))"), json!(["program", "edit"]), 30);
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert!(out.ok && out.message == "ok True", "{out:?}");
    assert!(s.draft().unwrap().entities.values().any(|e| e.name == "程序城"));
    // without it, edits are refused (the program sees why) and nothing changes
    let p = inline(dir.path(), &format!("{HELPERS}\nr = call('edit.create', kind='city', name='程序城', lon=-80, lat=5)\ntell('plugin.done', message=r['error']['kind'])"), json!(["program"]), 30);
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert!(out.ok && out.message == "forbidden", "{out:?}");
    assert!(s.draft().is_none() || s.edit_log().is_empty());
    // writing files is refused even with every permission
    let p = inline(dir.path(), &format!("{HELPERS}\nr = call('draft.save', path='x.atlas')\ntell('plugin.done', message=r['error']['kind'])"), json!(["program", "edit", "delete"]), 30);
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert_eq!(out.message, "forbidden");
    // a program that fails after editing: its edits are rolled back
    let p = inline(dir.path(), &format!("{HELPERS}\ncall('edit.create', kind='city', name='半途城', lon=-80, lat=5)\nraise SystemExit(3)"), json!(["program", "edit"]), 30);
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert!(!out.ok && out.message.contains("退出码 3"), "{out:?}");
    assert!(!s.doc().entities.values().any(|e| e.name == "半途城"), "rolled back");
    // one that never finishes is stopped at its time limit
    let p = inline(dir.path(), &format!("{HELPERS}\nimport time\ntime.sleep(30)"), json!(["program"]), 1);
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let t0 = std::time::Instant::now();
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert!(!out.ok && out.message.contains("秒"), "{out:?}");
    assert!(t0.elapsed().as_secs() < 10);
    // and a cancelled one at once
    let stop = AtomicBool::new(true);
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &stop, &mut |_| {});
    assert!(!out.ok && out.message.contains("取消"), "{out:?}");
    // lines that are not JSON get an answer saying so; a program not found is reported
    let p = inline(dir.path(), &format!("{HELPERS}\nsys.stdout.write('hello?\\n'); sys.stdout.flush()\nr = json.loads(sys.stdin.readline())\ntell('plugin.done', message=r['error']['kind'])"), json!(["program"]), 30);
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert_eq!(out.message, "bad_json", "{out:?}");
    let missing = json!({"schema": 2, "id": "t.missing", "name": "缺", "version": "1.0.0", "permissions": ["program"], "commands": [{"id": "x", "label": "x", "program": {"run": ["no-such-program-anywhere"]}}]});
    std::fs::write(dir.path().join("plugin.json"), missing.to_string()).unwrap();
    let p = Installed::load(&dir.path().join("plugin.json")).unwrap();
    let out = plugin::run(&mut s, &p, &p.manifest.commands[0].clone(), &Map::new(), &cancel, &mut |_| {});
    assert!(!out.ok && out.message.contains("无法启动"), "{out:?}");
}

#[test]
fn a_style_is_set_field_by_field() {
    let mut s = Session::new(map_core::sample::demo_world(), "示例");
    let r = s.handle_mut(&json!({"op": "edit.set_style", "args": {"style": {"ocean": [1, 2, 3, 255], "relief": {"opacity": 0.5}}}}));
    assert_eq!(r["ok"], true, "{r}");
    let d = s.draft().unwrap();
    assert_eq!(d.style.ocean, [1, 2, 3, 255]);
    assert_eq!(d.style.relief.opacity, 0.5);
    assert_eq!(d.style.relief.mode, map_core::relief::ReliefMode::None, "the rest kept");
    let r = s.handle_mut(&json!({"op": "edit.set_style", "args": {"style": {"oceann": [1, 2, 3, 255]}}}));
    assert_eq!(r["ok"], false);
    assert!(r["error"]["message"].as_str().unwrap().contains("oceann"));
    let r = s.handle_mut(&json!({"op": "edit.set_style", "args": {"style": {"ocean": "blue"}}}));
    assert_eq!(r["ok"], false, "a wrong type is refused");
}
