use claude_link::{chat::{self, Line}, desktop};
use serde_json::{Value, json};
use std::fs;

const EXE: &str = r"C:\Program Files\Space Saver\space-saver.exe";

fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).map(String::as_str)
}

#[test]
fn chat_gives_claude_our_tools_and_nothing_else() {
    let args = chat::arguments(EXE, None);
    for flag in ["-p", "--restricted", "--strict-mcp-config", "--disable-slash-commands", "--verbose", "--include-partial-messages"] {
        assert!(args.iter().any(|a| a == flag), "{flag} is missing");
    }
    assert_eq!(after(&args, "--tools"), Some(""), "no built-in tools");
    assert_eq!(after(&args, "--allowedTools"), Some("mcp__space-saver"));
    assert_eq!(after(&args, "--permission-mode"), Some("dontAsk"));
    assert_eq!(after(&args, "--output-format"), Some("stream-json"));
    let config: Value = serde_json::from_str(after(&args, "--mcp-config").unwrap()).unwrap();
    assert_eq!(config, json!({ "mcpServers": { "space-saver": { "command": EXE, "args": ["mcp"] } } }));
    assert!(!args.iter().any(|a| a.contains("dangerously") || a.contains("bypass")));
    let prompt = after(&args, "--system-prompt").unwrap();
    assert!(prompt.contains("propose_cleanup") && prompt.to_lowercase().contains("approve"));
}

#[test]
fn a_conversation_continues_only_with_a_real_session_id() {
    let id = "333b5ad3-1950-42eb-b2f4-9951961f77df";
    assert_eq!(after(&chat::arguments(EXE, Some(id)), "--resume"), Some(id));
    for bad in ["", "--dangerously-skip-permissions", "a b", "333b5ad3"] {
        assert!(!chat::arguments(EXE, Some(bad)).iter().any(|a| a == "--resume" || (a == bad && !bad.is_empty())), "{bad}");
    }
    assert!(!chat::arguments(EXE, None).iter().any(|a| a == "--resume"));
}

#[test]
fn reads_what_claude_code_prints() {
    let text = json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Your C: drive"}}});
    assert_eq!(chat::read_line(&text.to_string()), Line::Text("Your C: drive".into()));
    let tool = json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"mcp__space-saver__find_junk"}}});
    assert_eq!(chat::read_line(&tool.to_string()), Line::Tool("find_junk".into()));
    let done = json!({"type":"result","subtype":"success","is_error":false,"result":"all of it again","session_id":"s1"});
    assert_eq!(chat::read_line(&done.to_string()), Line::Done { session: Some("s1".into()), error: None });
    // The finished message repeats the pieces, so it must not be shown twice.
    let whole = json!({"type":"assistant","message":{"content":[{"type":"text","text":"Your C: drive"}]}});
    for other in [whole.to_string(), json!({"type":"system","subtype":"init"}).to_string(), "".into(), "not json".into(), "[1]".into(), "{\"type\":5}".into()] {
        assert_eq!(chat::read_line(&other), Line::Other, "{other}");
    }
}

#[test]
fn failures_become_words() {
    let failed = json!({"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login","session_id":"s"});
    let Line::Done { error: Some(text), .. } = chat::read_line(&failed.to_string()) else { panic!() };
    assert!(text.contains("Please run /login"));
    let silent = json!({"type":"result","subtype":"error_during_execution","is_error":true});
    let Line::Done { error: Some(text), session: None } = chat::read_line(&silent.to_string()) else { panic!() };
    assert!(!text.is_empty() && !text.contains("error_during_execution"));
}

#[test]
fn finds_both_kinds_of_desktop_install() {
    let t = tempfile::tempdir().unwrap();
    let (roaming, local) = (t.path().join("Roaming"), t.path().join("Local"));
    fs::create_dir_all(&roaming).unwrap();
    fs::create_dir_all(local.join("Packages/Other_123")).unwrap();
    assert!(desktop::config_files(&roaming, &local).is_empty());
    fs::create_dir_all(roaming.join("Claude")).unwrap();
    let classic = roaming.join("Claude").join("claude_desktop_config.json");
    assert_eq!(desktop::config_files(&roaming, &local), std::slice::from_ref(&classic));
    // The Store version keeps a private copy, and reads that one when it exists.
    let private = local.join("Packages").join("Claude_abc").join("LocalCache").join("Roaming").join("Claude");
    fs::create_dir_all(local.join("Packages").join("Claude_abc")).unwrap();
    assert_eq!(desktop::config_files(&roaming, &local), std::slice::from_ref(&classic), "no private copy yet");
    fs::create_dir_all(&private).unwrap();
    assert_eq!(desktop::config_files(&roaming, &local), [classic, private.join("claude_desktop_config.json")]);
}

#[test]
fn adding_keeps_everything_else_and_a_backup() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("claude_desktop_config.json");
    let before = r#"{"zeta":1,"mcpServers":{"other":{"command":"x","env":{"KEY":"secret"}}},"preferences":{"a":[1,2]}}"#;
    fs::write(&file, before).unwrap();
    assert!(!desktop::is_connected(&file, EXE));
    desktop::add_server(&file, EXE).unwrap();
    let now: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(now, json!({"zeta":1,"mcpServers":{"other":{"command":"x","env":{"KEY":"secret"}},"space-saver":{"command":EXE,"args":["mcp"]}},"preferences":{"a":[1,2]}}));
    assert!(desktop::is_connected(&file, EXE) && !desktop::is_connected(&file, r"D:\elsewhere.exe"));
    let backup = t.path().join("claude_desktop_config.before-space-saver.json");
    assert_eq!(fs::read_to_string(&backup).unwrap(), before);
    desktop::add_server(&file, r"D:\new.exe").unwrap();
    assert!(desktop::is_connected(&file, r"D:\new.exe"));
    assert_eq!(fs::read_to_string(&backup).unwrap(), before, "the first backup stays");
    assert_eq!(fs::read_dir(t.path()).unwrap().count(), 2, "no temporary files left");
}

#[test]
fn a_file_we_cannot_understand_is_left_alone() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("claude_desktop_config.json");
    for bad in ["{ not json", "[]", r#"{"mcpServers":[]}"#] {
        fs::write(&file, bad).unwrap();
        assert!(desktop::add_server(&file, EXE).is_err(), "{bad}");
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
    }
    for empty in ["", "  \n", "\u{feff}{}"] {
        fs::write(&file, empty).unwrap();
        desktop::add_server(&file, EXE).unwrap();
        assert!(desktop::is_connected(&file, EXE));
    }
    fs::remove_file(&file).unwrap();
    desktop::add_server(&file, EXE).unwrap();
    assert!(desktop::is_connected(&file, EXE));
}
