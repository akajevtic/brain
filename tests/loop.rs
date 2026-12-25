//! Runs a whole job against a pretend engine: this same program, started again with `-p`.
use brain::job::{self, Job, Phase};
use brain::{clock, git::git, pilot};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};

fn main() {
    if std::env::args().any(|a| a == "-p") {
        return engine();
    }
    let root = std::env::temp_dir().join(format!("brain-test-{}", std::process::id()));
    let (home, project) = (root.join("home"), root.join("project"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    // SAFETY: nothing else runs in this program yet.
    unsafe {
        std::env::set_var("BRAIN_HOME", &home);
        std::env::set_var("BRAIN_ENGINE", std::env::current_exe().unwrap());
    }
    std::fs::write(project.join("mine.txt"), "original").unwrap();
    let job = Job {
        title: "Test posao".into(),
        project: project.clone(),
        mode: "spec".into(),
        goal: "goal".into(),
        checklist: vec!["one".into()],
        estimate: 10,
        ..Job::default()
    };
    assert!(job::create(job.clone()).unwrap_err().contains("git init"), "a folder without git needs his yes");
    git(&project, &["init", "-q", "-b", "main"]).unwrap();
    git(&project, &["config", "user.name", "Test"]).unwrap();
    git(&project, &["config", "user.email", "test@example.com"]).unwrap();
    git(&project, &["remote", "add", "origin", "https://example.com/x.git"]).unwrap();

    let mut run = job::create(job.clone()).unwrap();
    assert!(job::create(job).unwrap_err().contains("One job at a time"));
    pilot::drive(&mut run, &mut |_| {});

    let calls: Vec<Value> =
        std::fs::read_to_string(home.join("calls")).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let who: String = calls.iter().map(|c| if c["worker"] == true { 'w' } else { 'b' }).collect();
    //                order, work, review, work (cut off), work again, review, confirm, work, review, confirm
    assert_eq!(who, "bwbwwbbwbb");
    assert_eq!(calls[0]["resume"], false);
    assert_eq!(calls[2]["resume"], true, "Brain remembers its own order");
    assert!(calls[4]["prompt"].as_str().unwrap().starts_with("You were cut off"));
    assert_eq!(calls[6]["resume"], false, "the second look is by fresh eyes");
    assert!(calls.iter().all(|c| c["push"] == false), "a push must fail");

    assert!(calls.iter().all(|c| c["his"] == c["worker"]), "only the worker gets his skills");

    let state = job::Run::load(&run.id).unwrap().state;
    assert_eq!(state.skills, ["taste"], "a skill is listed once, and only what the worker used");
    assert_eq!((state.phase, state.round), (Phase::Done, 3));
    assert_eq!(state.report, "report");
    assert_eq!(state.decisions, ["picked blue"], "the same decision is kept once");
    assert!((state.spent_five - 0.75).abs() < 0.001, "{}", state.spent_five);
    assert!(!run.copy().exists(), "the copy is gone");
    assert!(!project.join("work.txt").exists(), "his folder is untouched");
    assert_eq!(git(&project, &["branch", "--show-current"]).unwrap(), "main");
    let files = git(&project, &["ls-tree", "--name-only", "brain/test-posao"]).unwrap();
    assert_eq!(files, "mine.txt\nwork.txt", "the work is committed, what the review wrote is not");

    std::fs::remove_dir_all(root).unwrap();
    println!("loop: ok");
}

fn engine() {
    let home = PathBuf::from(std::env::var("BRAIN_HOME").unwrap());
    let args: Vec<String> = std::env::args().collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let worker = !has("--json-schema");
    let mut prompt = String::new();
    std::io::stdin().read_to_string(&mut prompt).unwrap();
    let log = home.join("calls");
    let before = std::fs::read_to_string(&log).unwrap_or_default();
    let n = before.lines().count();
    let push = git(Path::new("."), &["push", "origin", "HEAD"]);
    let blocked = push.as_ref().is_err_and(|e| e.contains("brain-does-not-push"));
    let line = json!({"worker": worker, "resume": has("--resume"), "prompt": prompt, "push": !blocked, "his": has("user,project,local")});
    std::fs::write(&log, format!("{before}{line}\n")).unwrap();

    println!("{}", json!({"type": "system", "subtype": "init", "session_id": format!("s{n}")}));
    let skill = if worker { "design:taste" } else { "verify" };
    println!("{}", json!({"type": "user", "tool_use_result": {"success": true, "commandName": skill}}));
    let used = |used: f64, resets: u64| {
        let window = json!({"utilization": used, "resetsAt": resets});
        println!("{}", json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed",
            "unifiedWindows": {"five_hour": window, "seven_day": {"utilization": 0.0, "resetsAt": resets}}}}));
    };
    if n == 3 {
        used(0.75, clock::now() - 58); // over the line, free again in two seconds
        std::thread::sleep(std::time::Duration::from_secs(30)); // must be killed long before this ends
    }
    std::fs::write(if worker { "work.txt" } else { "review.txt" }, n.to_string()).unwrap();
    let verdict = if [5, 8, 9].contains(&n) { "done" } else { "continue" };
    let data = json!({"verdict": verdict, "order": "do it", "question": "", "note": "note", "report": "report",
        "decisions": ["picked blue"], "ideas": [], "checks": [{"item": "one", "ok": verdict == "done", "why": ""}]});
    println!("{}", json!({"type": "result", "is_error": false, "result": "text", "structured_output": data}));
}
