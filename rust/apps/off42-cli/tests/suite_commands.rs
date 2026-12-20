use std::process::Command;

#[test]
fn suite_commands_round_trip_local_files_and_links() {
    let temp = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let result = Command::new(env!("CARGO_BIN_EXE_off42"))
            .current_dir(temp.path())
            .args(args)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    run(&[
        "eml",
        "compose",
        "test.eml",
        "--from",
        "a@example.org",
        "--to",
        "b@example.org",
        "--subject",
        "Привет",
        "--body",
        "mail body",
    ]);
    assert!(run(&["eml", "read", "test.eml"]).contains("Привет"));
    assert!(run(&["eml", "search", ".", "mail body"]).contains("test.eml"));
    let url = run(&["com", "link", "team-sync", "--audio"]);
    assert_eq!(run(&["com", "parse", url.trim()]).trim(), "team-sync");
    run(&[
        "cal",
        "new",
        "meeting.ics",
        "--title",
        "Review",
        "--start",
        "2026-12-20T10:00",
        "--end",
        "2026-12-20T10:30",
        "--call-url",
        url.trim(),
    ]);
    run(&[
        "cal",
        "add",
        "meeting.ics",
        "both.ics",
        "--title",
        "Lunch",
        "--start",
        "2026-12-20T12:00",
        "--end",
        "2026-12-20T13:00",
    ]);
    let events: serde_json::Value =
        serde_json::from_str(&run(&["cal", "list", "both.ics", "--json"])).unwrap();
    assert_eq!(events[0]["callUrl"], url.trim());
    assert_eq!(events[1]["title"], "Lunch");
    run(&[
        "not", "new", "team.md", "--title", "Plans", "--tags", "team",
    ]);
    let index: serde_json::Value =
        serde_json::from_str(&run(&["not", "index", ".", "--json"])).unwrap();
    assert_eq!(index["notes"][0]["id"], "team");
    assert_eq!(index["notes"][0]["tags"][0], "team");
}
