use overture_pm::{Flags, Project, Reporter, Settings};
use std::fs;
use std::path::{Path, PathBuf};

struct Quiet;

impl Reporter for Quiet {
    fn step(&self, _: &str, _: &str) {}
    fn note(&self, _: &str) {}
    fn warn(&self, _: &str) {}
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("overture-ws-it-{}-{tag}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn write(p: &Path, text: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn project(root: &Path, member: Option<&str>) -> Project {
    Project { root: root.to_path_buf(), settings: Settings { offline: true, cache_dir: Some(root.join(".cache")), ..Default::default() }, member: member.map(String::from) }
}

#[test]
fn links_workspaces_locks_them_and_prunes_removed_members() {
    let d = scratch("link");
    write(&d.join("package.json"), r#"{"name":"mono","private":true,"workspaces":["packages/*"],"dependencies":{"core":"workspace:*"}}"#);
    write(&d.join("packages/core/package.json"), r#"{"name":"core","version":"1.2.0","bin":{"core-cli":"cli.js"}}"#);
    write(&d.join("packages/core/cli.js"), "console.log('core')");
    write(&d.join("packages/app/package.json"), r#"{"name":"@m/app","version":"0.1.0","dependencies":{"core":"^1.0.0"},"devDependencies":{"@m/util":"workspace:^"}}"#);
    write(&d.join("packages/util/package.json"), r#"{"name":"@m/util","version":"0.0.1"}"#);
    let s = overture_pm::install(&project(&d, None), Flags::default(), &Quiet).unwrap();
    assert_eq!(s.workspaces, 3);
    assert_eq!(s.linked, 3);
    for (link, target) in [("node_modules/core", "packages/core"), ("node_modules/@m/app", "packages/app"), ("node_modules/@m/util", "packages/util")] {
        assert!(overture_pm::workspace::is_link_to(&d.join(link), &d.join(target)), "{link}");
    }
    assert!(d.join("node_modules/core/cli.js").is_file());
    assert!(d.join("node_modules/.bin/core-cli").is_file());
    let lock = fs::read_to_string(d.join("overture.lock")).unwrap();
    assert!(lock.contains("\"link\": true") && lock.contains("\"packages/app\"") && lock.contains("\"workspaces\""));
    let again = overture_pm::install(&project(&d, None), Flags::default(), &Quiet).unwrap();
    assert!(again.is_noop(), "{again:?}");
    let frozen = overture_pm::install(&project(&d, None), Flags { frozen: true, production: false }, &Quiet).unwrap();
    assert!(frozen.is_noop());
    fs::remove_dir_all(d.join("packages/util")).unwrap();
    write(&d.join("packages/app/package.json"), r#"{"name":"@m/app","version":"0.1.0","dependencies":{"core":"^1.0.0"}}"#);
    let after = overture_pm::install(&project(&d, None), Flags::default(), &Quiet).unwrap();
    assert_eq!(after.workspaces, 2);
    assert!(fs::symlink_metadata(d.join("node_modules/@m/util")).is_err());
    assert!(d.join("packages/core/package.json").is_file());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn add_from_a_member_edits_that_manifest_and_links_siblings() {
    let d = scratch("add");
    write(&d.join("package.json"), r#"{"name":"mono","private":true,"workspaces":["libs/*"]}"#);
    write(&d.join("libs/a/package.json"), r#"{"name":"a","version":"1.0.0"}"#);
    write(&d.join("libs/b/package.json"), "{\n  \"name\": \"b\",\n  \"version\": \"1.0.0\"\n}\n");
    let (root, member) = overture_pm::locate(&d.join("libs/b")).unwrap();
    assert_eq!(member.as_deref(), Some("libs/b"));
    let (s, added) = overture_pm::add(&project(&root, member.as_deref()), &["a".to_string()], overture_pm::manifest::DepKind::Prod, Flags::default(), &Quiet).unwrap();
    assert_eq!(added[0].range, "workspace:*");
    assert_eq!(s.linked, 2);
    let b = fs::read_to_string(d.join("libs/b/package.json")).unwrap();
    assert!(b.contains("\"a\": \"workspace:*\""), "{b}");
    assert!(!fs::read_to_string(d.join("package.json")).unwrap().contains("dependencies"));
    let err = overture_pm::add(&project(&root, member.as_deref()), &["missing@workspace:*".to_string()], overture_pm::manifest::DepKind::Prod, Flags::default(), &Quiet).unwrap_err();
    assert!(format!("{err:#}").contains("not a workspace"), "{err:#}");
    let _ = fs::remove_dir_all(&d);
}
