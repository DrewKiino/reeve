use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use reeve::farm::ingest_transcript;
use serde_json::{json, Value};

const MAIN_SESSION: &str = "11111111-1111-4111-8111-111111111111";
const SQUIRE_AGENT: &str = "22222222-2222-4222-8222-222222222222";
const LONGEST_WAIT: Duration = Duration::from_secs(40);

struct Home {
    folder: PathBuf,
}

impl Home {
    fn new(test_name: &str) -> Home {
        let folder =
            std::env::temp_dir().join(format!("reeve-test-{test_name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(folder.join(".claude/projects/work")).unwrap();
        Home { folder }
    }

    fn transcript(&self, claude_folder: &str, session_id: &str) -> PathBuf {
        let project = self.folder.join(claude_folder).join("projects/work");
        fs::create_dir_all(&project).unwrap();
        project.join(format!("{session_id}.jsonl"))
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_reeve"));
        command
            .env("HOME", &self.folder)
            .env("USERPROFILE", &self.folder)
            .env("LOCALAPPDATA", &self.folder)
            .args(arguments);
        command
    }

    fn reeve(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().unwrap()
    }

    fn reeve_says(&self, arguments: &[&str]) -> String {
        let output = self.reeve(arguments);
        assert!(
            output.status.success(),
            "reeve {arguments:?} failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn ask(&self, question: &str) -> Value {
        serde_json::from_str(&self.reeve_says(&["query", "--json", question])).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct StoppedWhenDropped(Child);

impl Drop for StoppedWhenDropped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn append(path: &Path, lines: &[Value]) {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn typed(id: &str, second: u32, text: &str) -> Value {
    json!({
        "type": "user", "uuid": id, "timestamp": format!("2026-12-28T10:00:{second:02}.000Z"),
        "origin": {"kind": "human"}, "promptSource": "queued", "entrypoint": "cli", "cwd": "/work",
        "message": {"role": "user", "content": text}
    })
}

fn sent_by_a_program(id: &str, second: u32, text: &str) -> Value {
    json!({
        "type": "user", "uuid": id, "timestamp": format!("2026-12-28T10:00:{second:02}.000Z"),
        "promptSource": "sdk", "entrypoint": "claude-vscode", "cwd": "/work",
        "message": {"role": "user", "content": text}
    })
}

fn typed_while_busy(id: &str, second: u32, text: &str) -> Value {
    json!({
        "type": "attachment", "uuid": id, "timestamp": format!("2026-12-28T10:00:{second:02}.500Z"),
        "entrypoint": "cli",
        "attachment": {
            "type": "queued_command", "prompt": text, "origin": {"kind": "human"},
            "timestamp": format!("2026-12-28T10:00:{second:02}.000Z")
        }
    })
}

fn answered(id: &str, second: u32, blocks: Value) -> Value {
    json!({
        "type": "assistant", "uuid": id, "timestamp": format!("2026-12-28T10:00:{second:02}.000Z"), "cwd": "/work",
        "message": {
            "id": format!("msg_{id}"), "model": "claude-opus-5-6", "role": "assistant", "content": blocks,
            "usage": {"input_tokens": 10, "output_tokens": 5}
        }
    })
}

fn tool_returned(id: &str, second: u32, tool_call_id: &str, text: &str, result: Value) -> Value {
    json!({
        "type": "user", "uuid": id, "timestamp": format!("2026-12-28T10:00:{second:02}.000Z"),
        "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_call_id, "content": text}]},
        "toolUseResult": result
    })
}

fn a_session_that_launched_an_agent(home: &Home) {
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[
            typed("u1", 1, "make scrolling run at 120 Hz"),
            json!({"type": "mode", "mode": "normal"}),
            json!({"type": "mode", "mode": "normal"}),
            json!({"type": "a-record-nobody-has-seen", "detail": "x".repeat(900)}),
            answered(
                "a1",
                2,
                json!([
                    {"type": "text", "text": "Starting a builder."},
                    {"type": "tool_use", "id": "launch", "name": "mcp__plugin_squire_agents__launch_writer",
                     "input": {"subagent_type": "builder", "description": "Speed up scrolling", "prompt": "Do it"}}
                ]),
            ),
            tool_returned(
                "r1",
                3,
                "launch",
                &format!("The agent {SQUIRE_AGENT} is at work"),
                json!({}),
            ),
            answered(
                "a2",
                20,
                json!([
                    {"type": "tool_use", "id": "ticket", "name": "Bash",
                     "input": {"command": "R=owner/app; gh issue comment 44 -R $R --body done && git commit -qm x"}}
                ]),
            ),
            tool_returned(
                "r2",
                21,
                "ticket",
                "ok",
                json!({
                    "stdout": "ok",
                    "gitOperation": {"push": {"branch": "faster"}},
                    "bashEditDiff": {"files": [{"filePath": "/work/a.rs", "hunks": [
                        {"oldStart": 1, "oldLines": 1, "newStart": 1, "newLines": 2, "lines": ["-old", "+new", "+newer"]}
                    ]}]}
                }),
            ),
            typed_while_busy("q1", 22, "NO MORE TESTS"),
        ],
    );
    append(
        &home.transcript(".claude", SQUIRE_AGENT),
        &[
            sent_by_a_program("s1", 4, "Do it"),
            answered(
                "b1",
                5,
                json!([{"type": "text", "text": "Scrolling is faster now."}]),
            ),
        ],
    );
}

#[test]
fn every_line_can_be_rebuilt_from_the_database() {
    let home = Home::new("rebuild");
    a_session_that_launched_an_agent(&home);
    let main_transcript = home.transcript(".claude", MAIN_SESSION);
    let mut file = OpenOptions::new()
        .append(true)
        .open(&main_transcript)
        .unwrap();
    writeln!(file, "this line is not JSON {{\"open").unwrap();
    writeln!(file).unwrap();
    writeln!(
        file,
        r#"{{"type":"odd",  "spaced" : 1.50, "text":"{}\"\\ \u00e9"}}"#,
        "é".repeat(300)
    )
    .unwrap();
    write!(file, "{{\"type\":\"half a line").unwrap();
    home.reeve_says(&["parse"]);
    let check = home.reeve_says(&["check"]);
    assert!(check.contains("14 lines are the same"), "{check}");
    assert!(check.contains("0 lines differ"), "{check}");

    fs::write(
        &main_transcript,
        fs::read_to_string(&main_transcript)
            .unwrap()
            .replacen("120 Hz", "999 Hz", 1),
    )
    .unwrap();
    let changed = home.reeve(&["check"]);
    assert!(!changed.status.success());
    assert!(String::from_utf8_lossy(&changed.stdout).contains("1 lines differ"));
}

#[test]
fn secrets_never_reach_the_database() {
    let home = Home::new("secrets");
    let github = format!("ghp_{}", "a1B2".repeat(9));
    let key = format!("sk-ant-{}", "Zz9_".repeat(8));
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[typed(
            "u1",
            1,
            &format!("first\n{github} and DB_PASSWORD=hunter2hunter2 and https://me:pa55word@host/x and {key} but MAX_TOKEN=unlimited and task-{}", "ab12".repeat(3)),
        )],
    );
    home.reeve_says(&["parse"]);
    let text = home.ask("SELECT text FROM message")[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    let line = home.ask("SELECT record_json(record_id) AS line FROM record")[0]["line"]
        .as_str()
        .unwrap()
        .to_owned();
    for stored in [&text, &line] {
        for secret in [github.as_str(), "hunter2hunter2", "pa55word", key.as_str()] {
            assert!(!stored.contains(secret), "{stored}");
        }
        assert!(stored.contains("MAX_TOKEN=unlimited"));
        assert!(stored.contains("task-ab12ab12ab12"));
    }
    assert!(home
        .reeve_says(&["check"])
        .contains("1 of them after a secret was removed"));
}

#[cfg(unix)]
#[test]
fn only_the_owner_can_read_the_database() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::new("private");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    let mode = fs::metadata(home.folder.join(".reeve/reeve.sqlite"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_picture_that_happens_to_spell_a_key_is_kept_whole() {
    let home = Home::new("picture");
    let key = format!("AIza{}", "b7Kq9".repeat(7));
    let access_key = format!("AKIA{}", "Q7ZX".repeat(4));
    let picture = format!("{0}+{key}/{access_key}+{0}", "iVBORw0KGgo".repeat(60));
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[
            json!({"type": "picture", "data": picture}),
            typed("u1", 1, &format!("use {key} and {access_key}")),
        ],
    );
    home.reeve_says(&["parse"]);
    let lines = home.ask("SELECT record_json(record_id) AS line FROM record ORDER BY record_id");
    assert!(lines[0]["line"].as_str().unwrap().contains(&picture));
    let message = lines[1]["line"].as_str().unwrap();
    assert!(!message.contains(&key) && !message.contains(&access_key));
}

#[test]
fn messages_name_who_wrote_them() {
    let home = Home::new("authors");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask("SELECT author, text, was_sent_while_busy AS busy FROM message ORDER BY at_ms"),
        json!([
            {"author": "person", "text": "make scrolling run at 120 Hz", "busy": 0},
            {"author": "session", "text": "Starting a builder.", "busy": 0},
            {"author": "launcher", "text": "Do it", "busy": 0},
            {"author": "agent", "text": "Scrolling is faster now.", "busy": 0},
            {"author": "person", "text": "NO MORE TESTS", "busy": 1}
        ])
    );
    assert_eq!(
        home.ask("SELECT author FROM message_search JOIN message ON message_row_id = message_search.rowid WHERE message_search MATCH 'faster'"),
        json!([{"author": "agent"}])
    );
}

#[test]
fn a_session_and_its_agents_are_found_together() {
    let home = Home::new("agents");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask(&format!("SELECT agent_id, launched_by, kind, title, folders FROM agent_run WHERE main_session = '{MAIN_SESSION}' ORDER BY first_ms")),
        json!([
            {"agent_id": MAIN_SESSION, "launched_by": null, "kind": "session", "title": null, "folders": "claude"},
            {"agent_id": SQUIRE_AGENT, "launched_by": MAIN_SESSION, "kind": "builder", "title": "Speed up scrolling", "folders": "claude"}
        ])
    );
}

#[test]
fn words_typed_into_a_launched_agent_are_the_persons() {
    let home = Home::new("typed-into-agent");
    a_session_that_launched_an_agent(&home);
    append(
        &home.transcript(".claude", SQUIRE_AGENT),
        &[typed("s2", 6, "stop, wrong branch")],
    );
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask(&format!("SELECT author, text, main_session FROM message JOIN agent_run USING (agent_id) WHERE message.agent_id = '{SQUIRE_AGENT}' ORDER BY at_ms")),
        json!([
            {"author": "launcher", "text": "Do it", "main_session": MAIN_SESSION},
            {"author": "agent", "text": "Scrolling is faster now.", "main_session": MAIN_SESSION},
            {"author": "person", "text": "stop, wrong branch", "main_session": MAIN_SESSION}
        ])
    );
}

#[test]
fn edits_git_and_tickets_are_recorded() {
    let home = Home::new("actions");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask("SELECT action, repository, ticket_number FROM ticket_action"),
        json!([{"action": "comment", "repository": "owner/app", "ticket_number": 44}])
    );
    assert_eq!(
        home.ask("SELECT action, branch FROM git_action ORDER BY position"),
        json!([{"action": "push", "branch": "faster"}, {"action": "commit", "branch": null}])
    );
    assert_eq!(
        home.ask("SELECT path, lines_added, lines_removed FROM file_change"),
        json!([{"path": "/work/a.rs", "lines_added": 2, "lines_removed": 1}])
    );
    assert_eq!(
        home.ask("SELECT tool_result('ticket') AS result"),
        json!([{"result": "ok"}])
    );
}

#[test]
fn a_session_copied_to_a_second_folder_is_counted_once() {
    let home = Home::new("folders");
    a_session_that_launched_an_agent(&home);
    let copy = home.transcript(".claude-2", MAIN_SESSION);
    fs::copy(home.transcript(".claude", MAIN_SESSION), &copy).unwrap();
    append(&copy, &[typed("u9", 50, "carry on in the second folder")]);
    let second = home.folder.join(".claude-2");
    home.reeve_says(&["farm", "add", second.to_str().unwrap(), "--name", "second"]);
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask(&format!(
            "SELECT folders, (SELECT COUNT(*) FROM message WHERE author = 'person') AS typed
             FROM agent_run WHERE agent_id = '{MAIN_SESSION}'"
        )),
        json!([{"folders": "claude,second", "typed": 3}])
    );
    assert!(home.reeve_says(&["check"]).contains("0 lines differ"));
    home.reeve_says(&["farm", "remove", "second"]);
    assert!(!home.reeve_says(&["status"]).contains("second:"));
}

#[test]
fn rebuild_works_after_transcripts_are_deleted() {
    let home = Home::new("again");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    let everything = [
        "SELECT author, kind, at_ms, text FROM message ORDER BY at_ms, position",
        "SELECT * FROM agent_run ORDER BY agent_id",
        "SELECT tool_call_id, action FROM git_action ORDER BY position",
        "SELECT tool_name, input, returned_ms FROM tool_call ORDER BY called_ms",
        "SELECT kind, detail, carried_tokens FROM context_piece ORDER BY context_piece_id",
    ];
    let before: Vec<Value> = everything
        .iter()
        .map(|question| home.ask(question))
        .collect();
    fs::remove_file(home.transcript(".claude", MAIN_SESSION)).unwrap();
    fs::remove_file(home.transcript(".claude", SQUIRE_AGENT)).unwrap();
    home.reeve_says(&["parse", "--rebuild"]);
    let after: Vec<Value> = everything
        .iter()
        .map(|question| home.ask(question))
        .collect();
    assert_eq!(before, after);
}

#[test]
fn query_is_read_only() {
    let home = Home::new("reading");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    assert!(!home
        .reeve(&["query", "DELETE FROM message"])
        .status
        .success());
    assert_eq!(
        home.ask("SELECT COUNT(*) AS messages FROM message"),
        json!([{"messages": 5}])
    );
}

#[test]
fn the_farm_reads_lines_as_they_are_written() {
    let home = Home::new("live");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    let farm = StoppedWhenDropped(
        home.command(&["farm", "run"])
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let started = Instant::now();
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[typed("u5", 40, "is it done")],
    );
    let arrived = "SELECT COUNT(*) AS arrived FROM message WHERE text = 'is it done'";
    while home.ask(arrived)[0]["arrived"] != 1 {
        assert!(started.elapsed() < LONGEST_WAIT, "the new line never came");
        thread::sleep(Duration::from_millis(200));
    }
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[json!({"type": "mode", "mode": "last"})],
    );
    let database_path = home.folder.join(".reeve/reeve.sqlite");
    ingest_transcript(&database_path, &home.transcript(".claude", MAIN_SESSION)).unwrap();
    assert_eq!(
        home.ask(
            "SELECT COUNT(*) AS stored FROM record WHERE record_json(record_id) LIKE '%\"last\"%'"
        ),
        json!([{"stored": 1}])
    );
    assert!(home
        .reeve_says(&["parse"])
        .contains("the farm is on and reads new lines by itself"));
    drop(farm);
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[typed("u6", 41, "written while the farm was off")],
    );
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask("SELECT COUNT(*) AS typed FROM message WHERE author = 'person'"),
        json!([{"typed": 4}])
    );
    assert!(home.reeve_says(&["check"]).contains("0 lines differ"));
}

#[test]
fn the_farm_finds_a_session_in_a_folder_made_while_it_runs() {
    let home = Home::new("new-folder");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    let farm = StoppedWhenDropped(
        home.command(&["farm", "run"])
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let arrived = |text: &str| {
        let started = Instant::now();
        let question = format!("SELECT COUNT(*) AS arrived FROM message WHERE text = '{text}'");
        while home.ask(&question)[0]["arrived"] != 1 {
            assert!(started.elapsed() < LONGEST_WAIT, "{text} never came");
            thread::sleep(Duration::from_millis(200));
        }
    };
    append(
        &home.transcript(".claude", MAIN_SESSION),
        &[typed("u7", 42, "the farm is looking")],
    );
    arrived("the farm is looking");
    let new_project = home.folder.join(".claude/projects/another");
    fs::create_dir_all(&new_project).unwrap();
    let new_session = "44444444-4444-4444-8444-444444444444";
    append(
        &new_project.join(format!("{new_session}.jsonl")),
        &[
            typed("n1", 43, "a new session"),
            answered("n2", 44, json!([{"type": "text", "text": "Hello."}])),
        ],
    );
    arrived("a new session");
    drop(farm);
    let attribution_count = format!(
        "SELECT COUNT(*) AS attribution_count FROM attribution_check WHERE agent_id = '{new_session}'"
    );
    assert_eq!(
        home.ask(&attribution_count),
        json!([{"attribution_count": 0}])
    );
    home.reeve_says(&["parse"]);
    assert_eq!(
        home.ask(&attribution_count),
        json!([{"attribution_count": 1}])
    );
}

#[test]
fn lines_added_while_the_check_runs_are_not_differences() {
    let home = Home::new("check-while-writing");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    let database = rusqlite::Connection::open(home.folder.join(".reeve/reeve.sqlite")).unwrap();
    let transcripts_with_lines_past_the_length_noted = database
        .execute(
            "UPDATE transcript_file SET bytes_read = (
                 SELECT MAX(byte_offset) FROM transcript_line
                 WHERE transcript_line.transcript_file_id = transcript_file.transcript_file_id)",
            [],
        )
        .unwrap();
    assert_eq!(transcripts_with_lines_past_the_length_noted, 2);
    assert!(home.reeve_says(&["check"]).contains("0 lines differ"));
}

#[test]
fn the_old_store_flag_still_names_the_database() {
    let home = Home::new("old-flag");
    a_session_that_launched_an_agent(&home);
    home.reeve_says(&["parse"]);
    let database_path = home.folder.join(".reeve/reeve.sqlite");
    let count = [
        "query",
        "--json",
        "SELECT COUNT(*) AS messages FROM message",
    ];
    let mut arguments = vec!["--store", database_path.to_str().unwrap()];
    arguments.extend(count);
    assert_eq!(home.reeve_says(&arguments), home.reeve_says(&count));
}
