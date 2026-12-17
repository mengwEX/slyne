use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Barrier},
    thread,
};
use tempfile::tempdir;
fn cli(path: &Path, cmd: &str, input: Value, want: bool) -> Value {
    let (ok, out) = call(path, cmd, input);
    assert_eq!(ok, want, "{out}");
    out
}
fn call(path: &Path, cmd: &str, input: Value) -> (bool, Value) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_relay-rs"))
        .arg("--config")
        .arg(path)
        .args(["desktop", cmd])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if !input.is_null() {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.to_string().as_bytes())
            .unwrap();
    }
    let r = child.wait_with_output().unwrap();
    assert!(r.stderr.is_empty());
    let raw = String::from_utf8(r.stdout).unwrap();
    assert!(!raw.contains("private-sentinel") && !raw.contains(path.to_str().unwrap()));
    (r.status.success(), serde_json::from_str(&raw).unwrap())
}
fn rule(d: &str, route: &str) -> Value {
    json!({"kind":"suffix","domain":d,"route":route})
}

#[test]
fn saves_only_one_policy_preserving_unrelated_text_and_refuses_stale_changes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("relay.toml");
    let blank = cli(&path, "browser-profiles", Value::Null, true);
    assert_eq!(blank["profiles"], json!([]));
    assert_eq!(blank["scope"], "explicit_browser_profile");
    assert_eq!(blank["applied_live"], false);
    assert!(!path.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    let keep = "# top format and comment\nport = 20018  # keep me\nbootstrap_proxy = 'http://private-sentinel'\n\n[browser_profiles.another]\n# another rule block stays byte-for-byte\nrules = []\n";
    fs::write(&path, keep).unwrap();
    let new = cli(
        &path,
        "browser-profile-save",
        json!({"id":"work","if_revision":null,"rules":[rule("EXAMPLE.test","proxy")]}),
        true,
    );
    assert_eq!(new["applied_live"], false);
    assert_eq!(new["profile"]["rules"][0]["domain"], "example.test");
    let r = &new["profile"]["revision"];
    assert_eq!(r.as_str().unwrap().len(), 64);
    assert!(fs::read_to_string(&path).unwrap().contains(keep));
    let saved = fs::read(&path).unwrap();
    let unchanged = cli(
        &path,
        "browser-profile-save",
        json!({"id":"work","if_revision":r,"rules":[rule("EXAMPLE.test","proxy")]}),
        true,
    );
    assert_eq!(unchanged["changed"], false);
    for input in [
        json!({"id":"work","if_revision":null,"rules":[]}),
        json!({"id":"work","if_revision":"bad","rules":[]}),
    ] {
        assert_eq!(
            cli(&path, "browser-profile-save", input, false)["error"],
            "browser_profile_revision_conflict"
        );
    }
    assert_eq!(
        cli(
            &path,
            "browser-profile-save",
            json!({"id":"work","if_revision":r,"rules":[rule("https://private-sentinel","direct")]}),
            false
        )["error"],
        "invalid_browser_profile_rules"
    );
    assert_eq!(
        cli(
            &path,
            "browser-profile-save",
            json!({"id":"work","if_revision":r,"rules":[rule("one.test","direct"), rule("ONE.test","proxy")]}),
            false
        )["error"],
        "invalid_browser_profile_rules"
    );
    assert_eq!(saved, fs::read(&path).unwrap());
    let trace = cli(
        &path,
        "browser-profile-trace",
        json!({"id":"work","hostname":"child.example.test"}),
        true,
    );
    assert_eq!(trace["revision"], *r);
    assert_eq!(trace["live"], false);
    assert_eq!(trace["exit"], "selected_node");
    assert!(trace["fallback"].is_null());
    let changed = cli(
        &path,
        "browser-profile-save",
        json!({"id":"work","if_revision":r,"rules":[rule("example.test","direct")]}),
        true,
    );
    let revision = &changed["profile"]["revision"];
    assert_ne!(revision, r);
    assert_eq!(
        cli(
            &path,
            "browser-profile-delete",
            json!({"id":"work","if_revision":r}),
            false
        )["error"],
        "browser_profile_revision_conflict"
    );
    let dropped = cli(
        &path,
        "browser-profile-delete",
        json!({"id":"work","if_revision":revision}),
        true,
    );
    assert_eq!(dropped["deleted"], "work");
    assert_eq!(dropped["applied_live"], false);
    let profiles = cli(&path, "browser-profiles", Value::Null, true);
    assert_eq!(profiles["profiles"].as_array().unwrap().len(), 1);
    assert_eq!(profiles["profiles"][0]["id"], "another");
    assert!(fs::read_to_string(path).unwrap().contains(keep));
}

#[test]
fn independent_edits_survive_and_racing_edits_to_same_snapshot_conflict() {
    let dir = tempdir().unwrap();
    let p = dir.path().join("relay.toml");
    fs::write(
        &p,
        "# untouched\nport=21023\nbrowser_profiles = { spare = { rules = [] } } # inline form\n",
    )
    .unwrap();
    let race = |inputs: [Value; 2]| {
        let barrier = Arc::new(Barrier::new(2));
        let jobs: Vec<_> = inputs
            .into_iter()
            .map(|v| {
                let b = barrier.clone();
                let path = p.clone();
                thread::spawn(move || {
                    b.wait();
                    call(&path, "browser-profile-save", v)
                })
            })
            .collect();
        jobs.into_iter()
            .map(|x| x.join().unwrap())
            .collect::<Vec<_>>()
    };
    assert!(
        race([
            json!({"id":"left","rules":[]}),
            json!({"id":"right","rules":[]})
        ])
        .iter()
        .all(|(ok, _)| *ok)
    );
    let listed = cli(&p, "browser-profiles", Value::Null, true);
    assert_eq!(listed["profiles"].as_array().unwrap().len(), 3);
    let rev = &listed["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "left")
        .unwrap()["revision"];
    let pair = race([
        json!({"id":"left","if_revision":rev,"rules":[rule("a.test","proxy")]}),
        json!({"id":"left","if_revision":rev,"rules":[rule("b.test","direct")]}),
    ]);
    assert_eq!(pair.iter().filter(|(ok, _)| *ok).count(), 1);
    assert_eq!(
        pair.iter().find(|(ok, _)| !ok).unwrap().1["error"],
        "browser_profile_revision_conflict"
    );
    let cfg = fs::read_to_string(p).unwrap();
    assert!(cfg.contains("# inline form"));
    assert!(cfg.starts_with("# untouched\nport=21023\n"));
}
