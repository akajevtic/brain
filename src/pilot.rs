//! The loop: Brain orders, the worker builds, Brain checks, until two reviews in a row find
//! nothing left to fix.
use crate::engine::{self, Ask, End, Said};
use crate::git::{self, git};
use crate::job::{self, Check, Job, Phase, Run};
use crate::{clock, home, limits::Usage, skills};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;
use windows::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};

const DIRECTOR: &str = "opus";
const WORKER: &str = "sonnet";
/// Past this many orders something is wrong with the job itself, so the user has to look.
const ROUNDS: u32 = 12;
const GO_ON: &str = "You were cut off in the middle of this task. Look at what is already done, then finish the same task.";

#[derive(Deserialize)]
struct Verdict {
    verdict: String,
    order: String,
    checks: Vec<Check>,
    decisions: Vec<String>,
    ideas: Vec<String>,
    question: String,
    note: String,
    report: String,
}

pub enum News<'a> {
    /// The state changed.
    Moved(&'a Run),
    /// What the worker or Brain is doing right now.
    Step(&'a Run, String),
    Usage(Usage),
}

/// Runs for the whole life of the app and picks up the unfinished job, if there is one.
pub fn forever(news: &mut dyn FnMut(News)) {
    loop {
        if let Some(mut run) = job::unfinished() {
            drive(&mut run, news);
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Works on one job until it is done or closed.
pub fn drive(run: &mut Run, news: &mut dyn FnMut(News)) {
    let mut fails = 0;
    news(News::Moved(run));
    loop {
        if let Some(text) = run.take_command() {
            obey(run, &text);
            fails = 0;
            run.save();
            news(News::Moved(run));
        }
        if run.state.closed || run.state.phase == Phase::Done {
            return;
        }
        if run.state.until.is_some_and(|t| t <= clock::now()) {
            run.state.until = None;
            news(News::Moved(run));
        }
        if run.state.stopped || !run.state.question.is_empty() || run.state.until.is_some() {
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let result = prepare(run).and_then(|()| step(run, news));
        match result {
            Ok(()) => fails = 0,
            Err(e) => {
                fails += 1;
                run.log(&format!("failed ({fails}): {e}"));
                if fails == 3 {
                    run.state.question = format!("It failed three times in a row: {e}. Should I try again?");
                } else {
                    run.state.until = Some(clock::now() + 30 * fails);
                }
            }
        }
        run.save();
        news(News::Moved(run));
    }
}

fn obey(run: &mut Run, text: &str) {
    run.log(&format!("order from the user: {text}"));
    match text.split_once(' ').unwrap_or((text, "")) {
        ("stop", _) => run.state.stopped = true,
        ("continue", _) => run.state.stopped = false,
        ("answer", answer) => {
            run.state.answer = format!("You asked: {}\nThe user answered: {answer}", run.state.question);
            run.state.question.clear();
            run.state.stopped = false;
        }
        ("close", _) => {
            if let Err(e) = put_away(run) {
                run.log(&e);
            }
            run.state.closed = true;
        }
        _ => {}
    }
}

/// Brain's own copy of the project, so the user's folder stays as it is.
fn prepare(run: &mut Run) -> Result<(), String> {
    let (project, copy) = (run.job.project.clone(), run.copy());
    if copy.join(".git").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&project).map_err(|e| e.to_string())?;
    if !project.join(".git").exists() {
        git(&project, &["init", "-q", "-b", "main"])?;
    }
    if git(&project, &["rev-parse", "HEAD"]).is_err() {
        git(&project, &["add", "-A"])?;
        git(&project, &["commit", "-q", "--allow-empty", "-m", "Start"])?;
    }
    if !git(&project, &["status", "--porcelain"])?.is_empty() {
        run.state.decisions.push("Your uncommitted changes in the project are not part of this work.".into());
    }
    let branch = run.state.branch.clone();
    let exists = |b: &str| git(&project, &["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")]).is_ok();
    git(&project, &["worktree", "prune"])?;
    let copy = copy.to_string_lossy().into_owned();
    if run.state.round > 0 && exists(&branch) {
        git(&project, &["worktree", "add", "-q", &copy, &branch])?;
    } else {
        let free = (1..).map(|n| if n == 1 { branch.clone() } else { format!("{branch}-{n}") }).find(|b| !exists(b));
        run.state.branch = free.expect("endless");
        git(&project, &["worktree", "add", "-q", "-b", &run.state.branch, &copy])?;
    }
    run.save();
    Ok(())
}

/// Keeps the branch, removes the copy.
fn put_away(run: &Run) -> Result<(), String> {
    let copy = run.copy();
    if !copy.join(".git").exists() {
        return Ok(());
    }
    git::save(&copy, "Save unfinished work")?;
    git(&run.job.project, &["worktree", "remove", "--force", &copy.to_string_lossy()]).map(|_| ())
}

fn step(run: &mut Run, news: &mut dyn FnMut(News)) -> Result<(), String> {
    match run.state.phase {
        Phase::Plan => {
            let task = "This is the start. Look at the project as it is now, then give the first order. Report every checklist item as it stands today.";
            review(run, news, task)
        }
        Phase::Work => {
            let prompt = format!("{}\n\nORDER {}\n{}", about(&run.job), run.state.round, run.state.order);
            let Some((text, _)) = call(run, news, true, prompt)? else { return Ok(()) };
            git::save(&run.copy(), "Finish the open changes")?;
            run.log(&format!("worker: {text}"));
            run.state.worker_said = text;
            run.state.phase = Phase::Review;
            Ok(())
        }
        Phase::Review => {
            let task = format!("The worker finished order {}. Its report, to be checked and not believed:\n\n{}", run.state.round, run.state.worker_said);
            review(run, news, &task)
        }
        Phase::Confirm => review(run, news, "The work is said to be finished. You see it for the first time. Check everything yourself and try to find what is still wrong."),
        Phase::Done => Ok(()),
    }
}

fn review(run: &mut Run, news: &mut dyn FnMut(News), task: &str) -> Result<(), String> {
    let mut prompt = format!("{}\n\n{task}", about(&run.job));
    if !run.state.order.is_empty() && run.state.phase == Phase::Review {
        prompt += &format!("\n\nThe order was:\n{}", run.state.order);
    }
    if !run.state.decisions.is_empty() {
        prompt += &format!("\n\nAlready decided for the user:\n- {}", run.state.decisions.join("\n- "));
    }
    if !run.state.answer.is_empty() {
        prompt += &format!("\n\n{}", run.state.answer);
    }
    let Some((_, data)) = call(run, news, false, prompt)? else { return Ok(()) };
    git::undo_review(&run.copy())?;
    let v: Verdict = serde_json::from_value(data).map_err(|e| format!("Brain's verdict was not readable: {e}"))?;
    run.log(&format!("brain: {} | {}\n{}", v.verdict, v.note, v.order));
    judge(run, v)
}

fn judge(run: &mut Run, v: Verdict) -> Result<(), String> {
    let s = &mut run.state;
    let finished = v.verdict == "done" && v.checks.iter().all(|c| c.ok);
    if v.verdict == "stuck" && v.question.trim().is_empty() || !finished && v.verdict != "stuck" && v.order.trim().is_empty() {
        return Err("the verdict had no order and no question".into());
    }
    s.answer.clear();
    s.note = v.note;
    s.checks = v.checks;
    for (list, new) in [(&mut s.decisions, v.decisions), (&mut s.ideas, v.ideas)] {
        for line in new {
            if !list.contains(&line) {
                list.push(line);
            }
        }
    }
    if v.verdict == "stuck" {
        s.question = v.question;
    } else if !finished {
        s.round += 1;
        s.order = v.order;
        s.phase = Phase::Work;
        if s.round > ROUNDS {
            s.question = format!("{ROUNDS} rounds and it is still not right. {} Should I go on?", s.note);
            s.round = 1;
        }
    } else if s.phase == Phase::Confirm {
        s.report = v.report;
        put_away(run)?;
        run.state.phase = Phase::Done;
    } else {
        s.phase = Phase::Confirm;
        s.director = None; // fresh eyes
    }
    Ok(())
}

/// None when the call was cut off by a limit or by the user; the state already says so.
fn call(run: &mut Run, news: &mut dyn FnMut(News), worker: bool, prompt: String) -> Result<Option<(String, Value)>, String> {
    let before = Usage::load();
    if let Some(until) = before.wait_until() {
        run.state.until = Some(until);
        return Ok(None);
    }
    let resume = if worker { run.state.worker.clone() } else { run.state.director.clone() };
    let cut = std::mem::replace(&mut run.state.cut, true) && resume.is_some();
    run.save();
    let ask = Ask {
        cwd: run.copy(),
        prompt: if cut { format!("{GO_ON}\n\n{}", run.state.answer) } else { prompt },
        model: if worker { WORKER } else { DIRECTOR },
        resume,
        args: args(&run.job, worker),
        env: git::no_push(),
        hold: true,
    };
    let watched = run.clone();
    let mut last = before;
    let _awake = Awake::new();
    let end = engine::run(ask, &|| watched.has_command(), &mut |said| match said {
        Said::Session(id) => {
            let session = if worker { &mut run.state.worker } else { &mut run.state.director };
            *session = Some(id);
            run.save();
        }
        Said::Text(text) => news(News::Step(run, text)),
        Said::Step(text) => news(News::Step(run, text)),
        Said::Skill(name) => {
            run.log(&format!("skill: {name}"));
            let name = name.rsplit(':').next().unwrap_or_default().to_string(); // without the plugin's name
            if worker && !run.state.skills.contains(&name) {
                run.state.skills.push(name);
                run.save();
                news(News::Moved(run));
            }
        }
        Said::Usage(now) => {
            run.state.spent_five += (now.five.used - last.five.used).max(0.0);
            run.state.spent_week += (now.week.used - last.week.used).max(0.0);
            last = now;
            news(News::Usage(now));
        }
    });
    match end {
        End::Done { text, data } => {
            run.state.cut = false;
            Ok(Some((text, data)))
        }
        End::Limit(until) => {
            run.state.until = Some(until);
            Ok(None)
        }
        End::Stopped => Ok(None),
        End::Failed(e) => {
            // A session that cannot be continued would fail forever.
            if e.contains("No conversation found") {
                *(if worker { &mut run.state.worker } else { &mut run.state.director }) = None;
            }
            Err(e)
        }
    }
}

/// The PC does not fall asleep in the middle of a call. The screen may still turn off.
struct Awake;

impl Awake {
    fn new() -> Self {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

fn args(job: &Job, worker: bool) -> Vec<String> {
    let profile = std::fs::read_to_string(home().join("profile.md")).unwrap_or_default();
    let mode = if job.mode == "spec" { include_str!("../prompts/spec.md") } else { include_str!("../prompts/free.md") };
    let role = if worker { include_str!("../prompts/worker.md") } else { include_str!("../prompts/director.md") };
    let role = role.replace("{SCREEN}", &home().join("screen.py").to_string_lossy());
    // Only the worker gets skills he installed, and only the chosen ones. No connectors: mail is not for this.
    let (mut settings, deny) = if worker { skills::worker() } else { (json!({}), String::new()) };
    settings["attribution"] = json!({"commit": "", "pr": ""});
    let (settings, deny) = (settings.to_string(), format!("AskUserQuestion,Bash(gh:*),PowerShell(gh:*){deny}"));
    let sources = if worker { "user,project,local" } else { "project,local" };
    let mut args = vec!["--setting-sources", sources, "--strict-mcp-config", "--settings", &settings];
    let system = format!("{role}\n{}\nTHE USER'S PROFILE\n{profile}", if worker && job.mode == "free" { "" } else { mode });
    args.extend(["--append-system-prompt", &system]);
    let schema = schema().to_string();
    if worker {
        args.extend(["--disallowedTools", &deny]);
    } else {
        args.extend(["--disallowedTools", "AskUserQuestion,Edit,Write,NotebookEdit,Bash(gh:*),PowerShell(gh:*)"]);
        args.extend(["--json-schema", &schema]);
    }
    let mut args: Vec<String> = args.into_iter().map(String::from).collect();
    for dir in job.files.iter().filter_map(|f| if f.is_dir() { Some(f.as_path()) } else { f.parent() }).chain([Path::new(&job.project)]) {
        args.extend(["--add-dir".into(), dir.to_string_lossy().into_owned()]);
    }
    args
}

fn about(job: &Job) -> String {
    let mut text = format!(
        "JOB: {}\nOriginal project folder (read only, for files that git does not carry): {}\n\nGOAL\n{}\n\nCHECKLIST\n- {}",
        job.title,
        job.project.display(),
        job.goal,
        job.checklist.join("\n- ")
    );
    if !job.files.is_empty() {
        let files: Vec<_> = job.files.iter().map(|f| f.display().to_string()).collect();
        text += &format!("\n\nREAD THESE FILES FIRST\n- {}", files.join("\n- "));
    }
    text
}

fn schema() -> Value {
    let text = json!({"type": "string"});
    let texts = json!({"type": "array", "items": text});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["verdict", "order", "checks", "decisions", "ideas", "question", "note", "report"],
        "properties": {
            "verdict": {"type": "string", "enum": ["continue", "done", "stuck"]},
            "order": text, "question": text, "note": text, "report": text, "decisions": texts, "ideas": texts,
            "checks": {"type": "array", "items": {
                "type": "object", "additionalProperties": false, "required": ["item", "ok", "why"],
                "properties": {"item": text, "ok": {"type": "boolean"}, "why": text}
            }}
        }
    })
}
