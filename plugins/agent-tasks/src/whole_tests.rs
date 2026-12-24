//! Tests of the whole program with a stand-in for Claude's: a script that prints the same
//! kind of lines. What it does depends on the first word of the message.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use plugin_kit::{By, Caller, Kind};
use serde_json::{Value, json};

use crate::{
    files::{Files, tests::files},
    git::tests::{project, run as git},
    office::Office,
    tools::Call,
};

const CLAUDE: &str = r##"#!/bin/bash
here="$(dirname "$0")"
session=none
for a in "$@"; do
  case "$last" in --session-id|--resume) session="$a" ;; esac
  last="$a"
done
prompt="$(cat)"
printf '%s\n' "$*" >>"$here/args"
printf '%s\n' "$prompt" >>"$here/prompts"
env | grep ^ANTHROPIC >"$here/env"
mkdir -p "$HOME/.claude/projects/-x"; touch "$HOME/.claude/projects/-x/$session.jsonl"
count=$(cat "$here/count" 2>/dev/null || echo 0); count=$((count + 1)); echo $count >"$here/count"
text() { echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"'"$1"'"}}}'; }
end() { echo '{"type":"result","subtype":"'"$1"'","is_error":'"$2"',"result":"'"$3"'","total_cost_usd":'"0.$count"',"usage":{"input_tokens":100,"output_tokens":10}}'; exit 0; }
trap 'end error_during_execution true Interrupted' INT
case "$prompt" in
  *wait*) text "Waiting"; while [ ! -e "$here/go" ] && kill -0 $PPID 2>/dev/null; do sleep 0.02; done; rm "$here/go"; text " and done"; end success false ok ;;
  *fail*) end success true "API Error: 401" ;;
  *limit*) end error_max_budget_usd true "" ;;
  *word.txt*) text "$(cat word.txt)"; end success false ok ;;
  *hesitate*)
    trap 'echo stop >>"$here/stops"' INT; text "Waiting"
    while [ ! -e "$here/stops" ] && kill -0 $PPID 2>/dev/null; do sleep 0.02; done
    for _ in {1..125}; do sleep 0.02; done; end error_during_execution true Interrupted ;;
  *stubborn*) trap '' INT; text "Waiting"; while kill -0 $PPID 2>/dev/null; do sleep 0.02; done ;;
  *several*)
    stop='{"type":"stream_event","event":{"type":"content_block_stop"}}'
    use() { echo '{"type":"assistant","parent_tool_use_id":'"$1"',"message":{"content":[{"type":"tool_use","id":"'"$2"'","name":"'"$3"'","input":'"$4"'}]}}'; }
    did() { echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"'"$1"'","is_error":'"$2"',"content":"no such file"}]}}'; }
    text ""; text "One"; echo "$stop"; text "Two"; echo "$stop"
    use null t1 mcp__dashboard__progress '{}'; did t1 false
    use null t2 Read '{"file_path":"/x"}'; use null t3 Bash '{"command":"ls"}'
    did t3 false; did t2 true
    use '"t9"' t4 Grep '{"pattern":"door"}'; did t4 false
    text "Three"; end success false ok ;;
  *vanish*) echo "it broke" >&2; exit 3 ;;
  *write*)
    echo '{"type":"assistant","parent_tool_use_id":null,"message":{"content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"'"$PWD"'/new.txt"}}]}}'
    echo "hello" >new.txt
    echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}'
    text "Written"; end success false ok ;;
  *) text "Hello "; text "there"; end success false ok ;;
esac
"##;

pub struct Place {
    pub office: Arc<Office>,
    pub bin: PathBuf,
    pub project: PathBuf,
}

fn alex() -> Caller {
    Caller::person("alex")
}

fn open(files: &Files, bin: &Path) -> Arc<Office> {
    let path = format!("{}:/usr/bin:/bin", bin.display());
    Office::open(files.clone(), path, "/usr/local/bin/mainlib-agents".into())
}

impl Place {
    pub fn new() -> Self {
        let files = files();
        let bin = files.state.with_file_name("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("claude"), CLAUDE).unwrap();
        fs::set_permissions(bin.join("claude"), fs::Permissions::from_mode(0o755)).unwrap();
        files.set_key("a-key-for-tests").unwrap();
        Self {
            office: open(&files, &bin),
            bin,
            project: project(),
        }
    }

    fn ask(&self, request: Value) -> Value {
        plugin_kit::to_json(self.office.answer_request(&alex(), request))
    }

    fn ok(&self, request: Value) -> Value {
        let answer = self.ask(request.clone());
        assert_eq!(answer["ok"], true, "{request} gave {answer}");
        answer
    }

    fn refused(&self, request: Value) -> String {
        let answer = self.ask(request.clone());
        assert_eq!(answer["ok"], false, "{request} gave {answer}");
        answer["error"].as_str().unwrap().to_string()
    }

    fn start(&self, task: &str, own_copy: bool) -> String {
        let folder = self.project.display().to_string();
        let new = json!({ "do": "start", "text": task, "folder": folder, "own_copy": own_copy });
        self.ok(new)["id"].as_str().unwrap().to_string()
    }

    fn agent(&self, id: &str) -> Value {
        self.ok(json!({ "get": "agent", "id": id }))["agent"].clone()
    }

    /// Waits until the agent looks as wanted.
    fn until(&self, id: &str, what: &str, looks: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let agent = self.agent(id);
            if looks(&agent) {
                return agent;
            }
            assert!(Instant::now() < until, "never {what}: {agent}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn is(&self, id: &str, status: &str) -> Value {
        let wanted = status == "running";
        self.until(id, status, |a| {
            a["status"] == status && self.office.desk(id).unwrap().lock().busy == wanted
        })
    }

    fn works(&self, id: &str) {
        self.until(id, "working", |_| {
            let live = self.ok(json!({ "get": "chat", "id": id }))["live"].clone();
            live["parts"][0]["text"] == "Waiting"
        });
    }

    fn texts(&self, id: &str) -> Vec<String> {
        let chat = self.ok(json!({ "get": "chat", "id": id }));
        let texts = chat["messages"].as_array().unwrap().iter().map(|m| {
            let parts = m["parts"].as_array().unwrap().iter();
            parts
                .map(|p| p["text"].as_str().unwrap())
                .collect::<Vec<_>>()
                .join("|")
        });
        texts.collect()
    }

    pub fn go(&self) {
        fs::write(self.bin.join("go"), "").unwrap();
    }

    pub fn file(&self, name: &str) -> String {
        fs::read_to_string(self.bin.join(name)).unwrap_or_default()
    }

    /// A tool call, as if it came from the run that is going on.
    fn call(&self, id: &str, tool: &str, input: Value) -> Result<String, String> {
        let token = self
            .office
            .desk(id)
            .unwrap()
            .lock()
            .live
            .as_ref()
            .map(|l| l.token.clone());
        let call = Call {
            agent: id.into(),
            token: token.unwrap_or_default(),
            tool: tool.into(),
            input,
        };
        self.office.tool(&call)
    }

    /// Asks for permission on a thread of its own, because that waits.
    fn wish(self: &Arc<Self>, id: &str, tool: &str, input: Value) -> thread::JoinHandle<Value> {
        let (place, id) = (self.clone(), id.to_string());
        let input = json!({ "tool_name": tool, "input": input });
        thread::spawn(move || {
            serde_json::from_str(&place.call(&id, "approve", input).unwrap()).unwrap()
        })
    }
}

#[test]
fn an_agent_answers_and_remembers_what_it_cost() {
    let place = Place::new();
    let id = place.start("Say hello.\nNicely", false);
    let agent = place.is(&id, "done");
    assert_eq!(agent["title"], "Say hello");
    assert_eq!(agent["cost"], 0.1);
    assert_eq!(agent["tokens"], json!({ "input": 100, "output": 10 }));
    assert_eq!(agent["summary"], "Hello there");
    assert_eq!(agent["news"], true);
    assert_eq!(place.texts(&id), ["Say hello.\nNicely", "Hello there"]);

    // The program reports the total of the conversation, 0.2, so this one cost 0.1
    place.ok(json!({ "do": "send", "id": id, "text": "Again", "model": "claude-haiku-5-5", "effort": "low" }));
    let agent = place.until(&id, "done twice", |a| a["tokens"]["input"] == 200);
    assert!(
        (agent["cost"].as_f64().unwrap() - 0.2).abs() < 1e-9,
        "{}",
        agent["cost"]
    );
    let args = place.file("args");
    assert!(args.contains("-p --output-format stream-json --verbose --include-partial-messages"));
    let lines: Vec<_> = args.lines().filter(|l| l.contains("--model")).collect();
    assert!(lines[0].contains("--session-id") && lines[0].contains("--max-budget-usd 5.0000"));
    assert!(lines[1].contains("--resume") && lines[1].contains("--max-budget-usd 4.9000"));
    assert!(lines[1].contains("--model claude-haiku-5-5 --effort low"));
    assert!(place.file("args").contains("apiKeyHelper"));
    assert!(!(place.file("env") + &args).contains("a-key-for-tests"));
    let everything = place.ok(json!({ "get": "everything" })).to_string();
    assert!(
        !everything.contains("a-key-for-tests"),
        "the key must never leave"
    );
}

#[test]
fn messages_wait_their_turn_and_stop_holds_them() {
    let place = Place::new();
    let id = place.start("wait", false);
    place.works(&id);
    for text in ["One", "Two", "Three"] {
        place.ok(json!({ "do": "send", "id": id, "text": text }));
    }
    let queue = place.agent(&id)["queue"].clone();
    assert_eq!(queue.as_array().unwrap().len(), 3);
    place.ok(json!({ "do": "unqueue", "id": id, "item": queue[1]["id"] }));
    place.refused(json!({ "do": "unqueue", "id": id, "item": queue[1]["id"] }));
    place.ok(json!({ "do": "stop", "id": id }));
    let agent = place.is(&id, "paused");
    assert_eq!(agent["queue"].as_array().unwrap().len(), 2);
    assert_eq!(place.texts(&id), ["wait", "Waiting|You stopped it here."]);
    assert!(
        place
            .refused(json!({ "do": "stop", "id": id }))
            .contains("already")
    );

    place.ok(json!({ "do": "continue", "id": id }));
    place.until(&id, "done with the queue", |a| {
        a["status"] == "done" && a["queue"] == json!([])
    });
    assert_eq!(
        place.texts(&id)[2..],
        ["One", "Hello there", "Three", "Hello there"]
    );
    place.ok(json!({ "do": "again", "id": id }));
    place.until(&id, "done again", |_| place.texts(&id).len() == 8);
    assert_eq!(place.texts(&id)[6], "Three");
}

#[test]
fn problems_are_told_and_hold_the_queue() {
    let place = Place::new();
    for (task, words) in [
        ("fail", "API Error: 401"),
        ("limit", "spending limit of $5.00"),
        ("vanish", "it broke"),
    ] {
        let id = place.start(task, false);
        place.is(&id, "failed");
        assert!(
            place.texts(&id)[1].contains(words),
            "{task}: {:?}",
            place.texts(&id)
        );
        // A message from the person starts it again
        place.ok(json!({ "do": "send", "id": id, "text": "Hi" }));
        place.is(&id, "done");
    }
    let id = place.start("wait", false);
    place.works(&id);
    place.ok(json!({ "do": "limits", "id": id, "limit": 0.01 }));
    place.go();
    place.is(&id, "done");
    place.ok(json!({ "do": "send", "id": id, "text": "More" }));
    place.is(&id, "failed");
    assert!(place.texts(&id)[3].contains("limit of $0.01"));
}

#[test]
fn a_question_waits_for_all_its_answers() {
    let place = Arc::new(Place::new());
    let id = place.start("wait", false);
    place.works(&id);
    let input = json!({ "questions": [
        { "question": "Which?", "options": [{ "label": "A" }, { "label": "B" }] },
        { "question": "And?", "options": [] },
    ]});
    let waiting = place.wish(&id, "AskUserQuestion", input);
    let agent = place.until(&id, "asking", |a| a["status"] == "blocked");
    let ask = agent["asks"][0]["id"].clone();
    let answer = |question: usize, text: &str| json!({ "do": "answer", "id": id, "ask": ask, "question": question, "text": text });
    place.refused(answer(0, " "));
    place.refused(answer(5, "x"));
    place.refused(json!({ "do": "allow", "id": id, "ask": ask, "how": "once" }));
    let robot = Caller {
        by: By {
            kind: Kind::Agent,
            name: "x".into(),
        },
        ..alex()
    };
    let refused = place
        .office
        .answer_request(&robot, answer(0, "A"))
        .unwrap_err();
    assert!(refused.error.contains("Only a person"));
    place.ok(answer(0, "B"));
    assert_eq!(place.agent(&id)["status"], "blocked");
    place.ok(answer(1, "Soon"));
    let got = waiting.join().unwrap();
    assert_eq!(got["behavior"], "allow");
    assert_eq!(
        got["updatedInput"]["answers"],
        json!({ "Which?": "B", "And?": "Soon" })
    );
    assert_eq!(place.agent(&id)["status"], "running");
    place.refused(answer(1, "Late"));
    place.go();
    place.is(&id, "done");
}

#[test]
fn a_permission_is_given_once_always_or_not() {
    let place = Arc::new(Place::new());
    let id = place.start("wait", false);
    place.works(&id);
    let input = json!({ "command": "make", "description": "Build it" });
    let decide = |how: &str, text: &str| {
        let waiting = place.wish(&id, "Bash", input.clone());
        let agent = place.until(&id, "asking", |a| a["asks"][0].is_object());
        assert_eq!(agent["asks"][0]["need"]["permission"]["detail"], "make");
        let ask = agent["asks"][0]["id"].clone();
        place.refused(json!({ "do": "allow", "id": id, "ask": ask, "how": "maybe" }));
        place.ok(json!({ "do": "allow", "id": id, "ask": ask, "how": how, "text": text }));
        waiting.join().unwrap()
    };
    let no = decide("no", "Use ninja");
    assert_eq!(
        (no["behavior"].as_str(), no["message"].as_str()),
        (Some("deny"), Some("The person refused this: Use ninja"))
    );
    assert_eq!(decide("once", "")["updatedInput"], input);
    assert_eq!(decide("always", "")["behavior"], "allow");
    // From now on nobody is asked
    assert_eq!(
        place.wish(&id, "Bash", input.clone()).join().unwrap()["behavior"],
        "allow"
    );

    // Stopping while it waits drops the wish
    let waiting = place.wish(&id, "Bash", json!({ "command": "other" }));
    place.until(&id, "asking", |a| a["status"] == "blocked");
    place.ok(json!({ "do": "stop", "id": id }));
    assert_eq!(waiting.join().unwrap()["behavior"], "deny");
    assert_eq!(place.is(&id, "paused")["asks"], json!([]));
    assert!(place.call(&id, "plan", json!({ "steps": ["x"] })).is_err());
}

#[test]
fn an_answer_after_the_run_has_ended_starts_a_new_one() {
    let place = Place::new();
    let id = place.start("Hello", false);
    place.is(&id, "done");
    let desk = place.office.desk(&id).unwrap();
    let ask = |id: &str, tool: &str, input: Value, need| crate::record::Ask {
        id: id.into(),
        t: 1,
        need,
        tool: tool.into(),
        input,
        parked: true,
    };
    let need = crate::record::Need::Permission {
        title: "Build it".into(),
        detail: "make".into(),
        always: String::new(),
    };
    desk.lock()
        .agent
        .asks
        .push(ask("q1", "Bash", json!({ "command": "make" }), need));
    place.ok(json!({ "do": "allow", "id": id, "ask": "q1", "how": "once" }));
    place.is(&id, "done");
    assert!(place.texts(&id)[2].contains("allowed what you asked for"));
    let mut state = desk.lock();
    assert!(state.agent.may("Bash", &json!({ "command": "make" })));
    assert!(!state.agent.may("Bash", &json!({ "command": "make" })));
}

#[test]
fn a_plan_with_a_branch_gets_a_commit_for_each_step_and_is_merged_by_a_person() {
    let place = Place::new();
    let id = place.start("wait, then change it", true);
    place.works(&id);
    let plan = json!({ "title": "Better file", "steps": [
        { "title": "Change a", "goal": "It is better" }, { "title": "Add b" }] });
    assert!(place.call(&id, "plan", plan).unwrap().contains("s2 Add b"));
    let tree = PathBuf::from(place.agent(&id)["branch"]["tree"].as_str().unwrap());
    place
        .call(
            &id,
            "progress",
            json!({ "step": "s1", "about": "I change a", "percent": 40 }),
        )
        .unwrap();
    fs::write(tree.join("src/a.txt"), "one\n2\nthree\n").unwrap();
    let next = place
        .call(&id, "step_done", json!({ "step": "s1", "note": "Changed" }))
        .unwrap();
    assert!(next.contains("s2: Add b"), "{next}");
    assert!(
        place
            .call(&id, "finish", json!({ "summary": "x" }))
            .unwrap_err()
            .contains("s2")
    );
    fs::write(tree.join("b.txt"), "b\n").unwrap();
    place
        .call(&id, "step_done", json!({ "step": "s2", "note": "Added" }))
        .unwrap();
    place
        .call(&id, "finish", json!({ "summary": "Both done" }))
        .unwrap();
    assert!(
        place
            .refused(json!({ "do": "merge", "id": id }))
            .contains("working")
    );

    let agent = place.agent(&id);
    assert_eq!(agent["title"], "Better file");
    assert_eq!(agent["branch"]["name"], "wait-then-change-it");
    assert_eq!(agent["branch"]["commits"], 2);
    assert_eq!(agent["branch"]["files"].as_array().unwrap().len(), 2);
    assert_eq!(
        agent["steps"][0]["files"],
        json!([{ "path": "src/a.txt", "plus": 1, "minus": 1 }])
    );
    assert_eq!(
        agent["steps"][1]["files"],
        json!([{ "path": "b.txt", "plus": 1, "minus": 0 }])
    );
    let diff = |step: Value| {
        let mut request = json!({ "get": "diff", "id": id, "path": "src/a.txt" });
        if step.is_string() {
            request["step"] = step;
        }
        place.ok(request)["diff"].as_str().unwrap().to_string()
    };
    assert!(diff("s1".into()).contains("-two\n+2"));
    assert_eq!(diff("s2".into()), "");
    assert_eq!(
        fs::read_to_string(place.project.join("src/a.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );

    // What the agent leaves outside a step is committed when it is done
    fs::write(tree.join("c.txt"), "c\n").unwrap();
    place.go();
    place.is(&id, "done");
    place.until(&id, "committed", |a| a["branch"]["commits"] == 3);
    assert_eq!(
        place.ok(json!({ "do": "merge", "id": id }))["conflicts"],
        json!([])
    );
    assert!(place.project.join("c.txt").exists() && !tree.exists());
    assert_eq!(
        git(&place.project, &["log", "-1", "--format=%s"]),
        "Merge wait-then-change-it: Better file"
    );
    assert!(
        place
            .refused(json!({ "do": "merge", "id": id }))
            .contains("already")
    );
    assert!(
        diff("s1".into()).contains("+2"),
        "changes can still be read"
    );

    // Another message makes the copy again
    place.ok(json!({ "do": "send", "id": id, "text": "write more" }));
    let agent = place.until(&id, "written", |a| {
        a["branch"]["files"][0]["path"] == "new.txt"
    });
    assert_eq!(agent["branch"]["merged"], Value::Null);
    place.is(&id, "done");
    assert_eq!(place.texts(&id).last().unwrap(), "Wrote new.txt|Written");
    place.ok(json!({ "do": "remove", "id": id, "branch_too": true }));
    assert!(
        place
            .refused(json!({ "get": "agent", "id": id }))
            .contains("no such agent")
    );
    assert_eq!(
        git(&place.project, &["branch", "--format=%(refname:short)"]),
        "main"
    );
}

#[test]
fn only_the_time_it_works_counts_for_the_limit() {
    let place = Arc::new(Place::new());
    let id = place.start("wait", false);
    place.works(&id);
    let waiting = place.wish(&id, "Bash", json!({ "command": "make" }));
    let agent = place.until(&id, "asking", |a| a["status"] == "blocked");
    // One look at the clock is each second
    thread::sleep(Duration::from_millis(1300));
    assert_eq!(place.agent(&id)["worked"], agent["worked"]);
    let ask = agent["asks"][0]["id"].clone();
    place.ok(json!({ "do": "allow", "id": id, "ask": ask, "how": "once" }));
    waiting.join().unwrap();

    place.office.desk(&id).unwrap().lock().agent.minutes = 0;
    let after = place.is(&id, "paused");
    assert!(place.texts(&id)[1].contains("its time limit"));
    let more = after["worked"].as_u64().unwrap() - agent["worked"].as_u64().unwrap();
    assert!(more >= 1000 && more.is_multiple_of(1000), "{more}");
}

#[test]
fn a_program_is_asked_to_stop_only_once() {
    let place = Place::new();
    let id = place.start("hesitate", false);
    place.works(&id);
    place.office.desk(&id).unwrap().lock().agent.minutes = 0;
    assert_eq!(place.is(&id, "paused")["cost"], 0.1);
    assert_eq!(place.file("stops"), "stop\n");
}

#[test]
fn a_program_that_ignores_stop_is_ended() {
    let place = Place::new();
    let id = place.start("stubborn", false);
    place.works(&id);
    place.ok(json!({ "do": "stop", "id": id }));
    let desk = place.office.desk(&id).unwrap();
    let long_ago = Instant::now() - Duration::from_secs(11);
    desk.lock().live.as_mut().unwrap().stopping = Some(long_ago);
    place.is(&id, "paused");
}

#[test]
fn an_answer_shows_its_parts_in_order() {
    let place = Place::new();
    let last = place.office.events.wait(0, Duration::ZERO)[0].seq;
    let id = place.start("several", false);
    let agent = place.is(&id, "done");
    assert_eq!(
        place.texts(&id)[1],
        "One|Two|Read /x, which failed: no such file|Ran ls|Three"
    );
    assert_eq!(agent["summary"], "Three");
    let log: Vec<_> = agent["log"].as_array().unwrap().iter().collect();
    let line = |words: &str| *log.iter().find(|l| l["text"] == words).unwrap();
    assert_eq!(line("Read /x, which failed: no such file")["level"], "warn");
    // What a helper does is in the log, not in the answer
    assert_eq!(line("Searched for door")["level"], "info");

    // The pages get each new piece, and where it belongs
    let events = place.office.events.wait(last, Duration::ZERO);
    let of = |kind: &str| -> Vec<Value> {
        let of = events.iter().filter(|e| e.kind == kind);
        of.map(|e| e.data.clone()).collect()
    };
    let pieces: Vec<_> = of("text")
        .iter()
        .map(|d| (d["at"].as_u64(), d["add"].clone()))
        .collect();
    let piece = |at: u64, add: &str| (Some(at), json!(add));
    assert_eq!(
        pieces,
        [piece(0, "One"), piece(1, "Two"), piece(4, "Three")]
    );
    assert!(!of("live").is_empty());
}

#[test]
fn runs_reach_their_tools_through_a_private_socket() {
    use std::io::{BufRead, BufReader, Write};
    let place = Place::new();
    place.office.answer_tools().unwrap();
    let id = place.start("wait", false);
    place.works(&id);
    let socket = place.office.files.socket();
    let mode = fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let token = place
        .office
        .desk(&id)
        .unwrap()
        .lock()
        .live
        .as_ref()
        .unwrap()
        .token
        .clone();
    let ask = |token: &str| -> Value {
        // Files that an agent writes go through here too, so calls can be large
        let steps = [json!({ "title": "Look", "goal": "x".repeat(100_000) })];
        let call =
            json!({ "agent": id, "token": token, "tool": "plan", "input": { "steps": steps } });
        let mut stream = std::os::unix::net::UnixStream::connect(&socket).unwrap();
        writeln!(stream, "{call}").unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    };
    assert!(ask("another")["Err"].as_str().unwrap().contains("over"));
    assert!(ask(&token)["Ok"].is_string());
    assert_eq!(place.agent(&id)["steps"][0]["title"], "Look");
    place.go();
    place.is(&id, "ready");
}

#[test]
fn unfinished_work_of_a_removed_agent_stays_on_its_branch() {
    let place = Place::new();
    let id = place.start("write", true);
    place.is(&id, "done");
    let branch = place.agent(&id)["branch"].clone();
    place.ok(json!({ "do": "remove", "id": id }));
    assert!(!Path::new(branch["tree"].as_str().unwrap()).exists());
    let file = format!("{}:new.txt", branch["name"].as_str().unwrap());
    assert_eq!(git(&place.project, &["show", &file]), "hello");
}

#[test]
fn past_chats_are_found_read_continued_and_deleted() {
    let place = Place::new();
    let id = place.start("Find it.\nThe door is blue", false);
    place.is(&id, "done");
    let first = place.agent(&id)["chat"].as_str().unwrap().to_string();
    assert!(
        place
            .refused(json!({ "do": "chat-delete", "chat": first }))
            .contains("open")
    );
    place.ok(json!({ "do": "new-chat", "id": id }));
    assert!(place.texts(&id).is_empty());
    assert!(
        place
            .refused(json!({ "do": "new-chat", "id": id }))
            .contains("empty")
    );
    place.ok(json!({ "do": "send", "id": id, "text": "Other" }));
    place.is(&id, "done");
    assert!(
        place.file("args").contains("--resume"),
        "it keeps its memory"
    );

    let find = |words: &str| place.ok(json!({ "get": "chats", "find": words }))["chats"].clone();
    assert_eq!(find("").as_array().unwrap().len(), 2);
    let found = find("DOOR is blue");
    assert_eq!(
        (found[0]["id"].as_str(), found[0]["count"].as_u64()),
        (Some(first.as_str()), Some(2))
    );
    assert_eq!(find("nothing like it"), json!([]));
    let read = place.ok(json!({ "get": "past-chat", "chat": first }));
    assert_eq!(read["messages"][1]["parts"][0]["text"], "Hello there");
    place.refused(json!({ "get": "past-chat", "chat": "../key" }));

    assert_eq!(
        place.ok(json!({ "do": "chat-open", "chat": first }))["id"],
        id.as_str()
    );
    assert_eq!(place.agent(&id)["chat"], first.as_str());
    place.ok(json!({ "do": "remove", "id": id }));
    let new = place.ok(json!({ "do": "chat-open", "chat": first }))["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(new, id);
    assert_eq!(place.texts(&new).len(), 2);
    let agent = place.agent(&new);
    assert_eq!(agent["title"], "Find it");
    assert_eq!(
        (&agent["task"], &agent["status"]),
        (&json!("Find it"), &json!("done"))
    );

    // Without Claude's own copy it starts again, and is told what was said
    let session = place.agent(&new)["session"].as_str().unwrap().to_string();
    fs::remove_file(place.office.files.conversation(&session).unwrap()).unwrap();
    place.ok(json!({ "do": "send", "id": new, "text": "Go on" }));
    place.until(&new, "answered", |_| place.texts(&new).len() == 4);
    assert!(!place.file("prompts").contains("Person: Go on"));
    assert!(
        place
            .file("prompts")
            .contains("Person: Find it.\nThe door is blue\n\nYou: Hello there")
    );
    assert_ne!(place.agent(&new)["session"], session.as_str());
}

#[test]
fn agents_come_back_after_a_restart() {
    let place = Place::new();
    let folder = place.project.display().to_string();
    let id = place.ok(
        json!({ "do": "start", "text": "Hello", "folder": folder, "limit": 2.5, "minutes": 7 }),
    );
    let id = id["id"].as_str().unwrap().to_string();
    place.is(&id, "done");
    let log = place.agent(&id)["log"].clone();
    {
        let desk = place.office.desk(&id).unwrap();
        desk.lock().agent.status = crate::record::Status::Running;
        place.office.changed(&mut desk.lock());
    }
    let again = Place {
        office: open(&place.office.files, &place.bin),
        bin: place.bin.clone(),
        project: place.project.clone(),
    };
    let agent = again.agent(&id);
    assert_eq!(agent["log"], log);
    assert_eq!(
        (&agent["limit"], &agent["minutes"], &agent["task"]),
        (&json!(2.5), &json!(7), &json!("Hello"))
    );
    again.office.revive();
    again.until(&id, "done again", |_| again.texts(&id).len() == 4);
    assert!(again.texts(&id)[2].contains("restarted"));
    assert_eq!(again.is(&id, "done")["title"], "Hello");
}

#[test]
fn a_new_agent_is_checked_first() {
    let place = Place::new();
    let folder = place.project.display().to_string();
    let try_it = |changes: Value| {
        let mut request = json!({ "do": "start", "text": "x", "folder": folder });
        for (key, value) in changes.as_object().unwrap() {
            request[key] = value.clone();
        }
        place.refused(request)
    };
    assert!(try_it(json!({ "text": " " })).contains("what the agent should do"));
    assert!(try_it(json!({ "folder": "app" })).contains("whole path"));
    assert!(try_it(json!({ "folder": "/no/such" })).contains("no such folder"));
    let file = format!("{folder}/src/a.txt");
    assert!(try_it(json!({ "folder": file })).contains("no such folder"));
    assert!(try_it(json!({ "model": "gpt" })).contains("not known"));
    assert!(try_it(json!({ "model": "local:x" })).contains("not in the list"));
    assert!(try_it(json!({ "effort": "huge" })).contains("effort"));
    assert!(try_it(json!({ "limit": 0 })).contains("spending limit"));
    assert!(try_it(json!({ "minutes": 0 })).contains("time limit"));
    let empty = crate::testing::temp_dir().display().to_string();
    assert!(try_it(json!({ "folder": empty, "own_copy": true })).contains("no Git branch"));
    assert!(try_it(json!({ "limit": "much" })).contains("does not fit"));
    place.refused(json!({ "do": "key", "key": "hunter2" }));
    let key = |length: usize| format!("sk-ant-{}", "a".repeat(length - 7));
    place.refused(json!({ "do": "key", "key": key(300) }));
    place.ok(json!({ "do": "key", "key": key(299) }));
    place.ok(json!({ "do": "key", "key": "" }));
    assert!(try_it(json!({})).contains("API key"));
    assert_eq!(
        place.ok(json!({ "get": "everything" }))["agents"],
        json!([])
    );
    for odd in [
        json!({}),
        json!({ "get": "x" }),
        json!({ "do": "x" }),
        json!({ "get": "log", "do": "stop" }),
    ] {
        place.refused(odd);
    }
}

#[test]
fn folders_and_tiles_tell_what_is_there() {
    let place = Place::new();
    let none = place.ok(json!({ "tile": "state", "settings": {} }));
    assert!(none["text"].as_str().unwrap().starts_with("No agents"));
    fs::write(place.project.join("CLAUDE.md"), "Rules").unwrap();
    let folder = place.project.display().to_string();
    let about = |place: &Place| place.ok(json!({ "get": "folder", "folder": folder }));
    assert_eq!(
        (
            about(&place)["branch"].as_str(),
            about(&place)["trusted"].as_bool()
        ),
        (Some("main"), Some(false))
    );
    assert_eq!(about(&place)["rules"].as_array().unwrap().len(), 1);
    place.ok(json!({ "do": "trust", "folder": folder, "on": true }));
    assert_eq!(about(&place)["trusted"], true);
    let offered = place.ok(json!({ "get": "folders", "folder": format!("{folder}/s") }));
    assert_eq!(offered["folders"], json!([format!("{folder}/src")]));
    fs::create_dir(place.project.join(".hidden")).unwrap();
    fs::write(place.project.join("a-file"), "").unwrap();
    let inside = |typed: &str| {
        let typed = format!("{folder}/{typed}");
        place.ok(json!({ "get": "folders", "folder": typed }))["folders"].clone()
    };
    assert_eq!(inside(""), json!([format!("{folder}/src")]));
    assert_eq!(inside(".h"), json!([format!("{folder}/.hidden")]));
    fs::create_dir(place.project.join("docs")).unwrap();
    assert_eq!(inside("s"), json!([format!("{folder}/src")]));

    let id = place.start("wait here", false);
    place.works(&id);
    assert!(
        place
            .file("args")
            .contains("--setting-sources user,project,local")
    );
    place
        .call(&id, "plan", json!({ "steps": ["One", "Two"] }))
        .unwrap();
    place
        .call(&id, "step_done", json!({ "step": "s1", "note": "" }))
        .unwrap();
    let tile = place.ok(json!({ "tile": "task", "settings": { "agent": "WAIT" } }));
    assert_eq!(
        (tile["progress"].as_u64(), tile["open"].as_str()),
        (Some(50), Some(id.as_str()))
    );
    assert_eq!(tile["tasks"][0]["status"], "done");
    let one = |agent: &str| place.ok(json!({ "tile": "task", "settings": { "agent": agent } }));
    assert_eq!(
        (&one("")["open"], &one(&id)["open"]),
        (&json!(id), &json!(id))
    );
    place.ok(json!({ "do": "step-skip", "id": id, "step": "s2", "on": true }));
    let left = one("");
    assert_eq!(left["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(left["progress"], 100);
    place.ok(json!({ "do": "step-skip", "id": id, "step": "s2", "on": false }));
    let all = place.ok(json!({ "tile": "state", "settings": {} }));
    assert_eq!(all["tasks"][0]["status"], "running");
    let other = place.ok(json!({ "tile": "task", "settings": { "agent": "zzz" } }));
    assert!(other["text"].as_str().unwrap().contains("zzz"));
    let state = place.ok(json!({ "command": format!("agent id={id}") }));
    assert_eq!(state["agent"]["title"], "wait here");
    assert!(
        place.ok(json!({ "command": "help" }))["commands"]
            .as_array()
            .unwrap()
            .len()
            > 20
    );
    place.go();
    assert_eq!(place.is(&id, "ready")["status"], "ready");
}

#[test]
fn a_person_changes_an_agent_while_it_works() {
    let place = Place::new();
    let id = place.start("wait", false);
    place.works(&id);
    let act = |what: &str, more: Value| {
        let mut request = json!({ "do": what, "id": id });
        for (key, value) in more.as_object().unwrap() {
            request[key] = value.clone();
        }
        place.ok(request);
        place.agent(&id)
    };
    act("step-add", json!({ "text": "One" }));
    act("step-add", json!({ "text": "Two" }));
    let moved = act("step-move", json!({ "step": "s2", "how": "up" }));
    assert_eq!(
        (&moved["steps"][0]["title"], &moved["steps"][1]["title"]),
        (&json!("Two"), &json!("One"))
    );
    let back = act("step-move", json!({ "step": "s2", "how": "down" }));
    assert_eq!(back["steps"][0]["title"], "One");
    assert_eq!(
        act("title", json!({ "text": "New name" }))["title"],
        "New name"
    );
    assert!(
        place
            .refused(json!({ "do": "title", "id": id, "text": " " }))
            .contains("name")
    );
    let other = act(
        "choose",
        json!({ "model": "claude-haiku-5-5", "effort": "low" }),
    );
    assert_eq!(
        (&other["with"]["model"], &other["with"]["effort"]),
        (&json!("claude-haiku-5-5"), &json!("low"))
    );

    act("send", json!({ "text": "a" }));
    let two = act("send", json!({ "text": "b" }));
    assert_eq!(two["queue"].as_array().unwrap().len(), 2);
    let item = two["queue"][0]["id"].clone();
    assert_eq!(
        act("unqueue", json!({ "item": item }))["queue"][0]["text"],
        "b"
    );
    assert_eq!(act("clear", json!({}))["queue"], json!([]));

    place.go();
    assert_eq!(place.is(&id, "ready")["news"], true);
    assert_eq!(act("seen", json!({}))["news"], false);
    let log = place.ok(json!({ "get": "log", "id": id }))["log"].clone();
    assert!(log.is_array(), "{log}");
    place.refused(json!({ "get": "log", "id": "nobody" }));

    let long = |length| json!({ "do": "send", "id": id, "text": "x".repeat(length) });
    let most = crate::settings::LONGEST_MESSAGE;
    assert!(place.refused(long(most + 1)).contains("too long"));
    place.ok(long(most));
    place.until(&id, "answered", |_| place.texts(&id).len() == 4);
}

#[test]
fn a_local_model_is_tried_before_it_is_in_the_list() {
    let place = Place::new();
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let add = |name: &str, url: &str| json!({ "do": "model-add", "name": name, "via": "Ollama", "url": url, "think": true });
    place.ok(add("qwen3:8b", &url));
    let everything = || place.ok(json!({ "get": "everything" }));
    let until = Instant::now() + Duration::from_secs(20);
    while everything()["tries"] != json!({}) {
        assert!(
            Instant::now() < until,
            "still trying: {}",
            everything()["tries"]
        );
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(everything()["locals"][0]["name"], "qwen3:8b");
    let folder = place.project.display().to_string();
    let with =
        |model: &str| json!({ "do": "start", "text": "Hello", "folder": folder, "model": model });
    let other = place.refused(with("local:another"));
    assert!(other.contains("not in the list"));
    place.ok(with("local:qwen3:8b"));
    assert!(place.refused(add("qwen3:8b", &url)).contains("already"));
    assert!(
        place
            .refused(add("far", "http://8.8.8.8"))
            .contains("own network")
    );
    crate::testing::close(server);
    assert!(place.refused(add("gone", &url)).contains("Nothing answers"));
    place.ok(json!({ "do": "model-remove", "name": "qwen3:8b" }));
    assert_eq!(everything()["locals"], json!([]));
}

#[test]
fn the_page_hears_what_changes() {
    use plugin_kit::Program;
    let place = Place::new();
    let api = crate::api::Api(place.office.clone());
    let heard = || api.events().unwrap().wait(1, Duration::ZERO)[0].seq;
    let before = heard();
    place.ok(json!({ "do": "key", "key": "" }));
    assert!(heard() > before);
}
