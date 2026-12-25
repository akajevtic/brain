//! One call of the Claude Code engine (`claude -p`).
use crate::limits::Usage;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
};

pub const NO_WINDOW: u32 = 0x0800_0000;
/// No sign of life for this long means the call hangs, for example on a server left in the foreground.
const SILENCE: Duration = Duration::from_secs(20 * 60);

#[derive(Default)]
pub struct Ask {
    pub cwd: PathBuf,
    pub prompt: String,
    pub model: &'static str,
    pub resume: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Stop at Brain's own share of the plan, not only when the plan is empty.
    pub hold: bool,
}

pub enum Said {
    Session(String),
    Text(String),
    Step(String),
    /// This skill was really loaded, not only asked for.
    Skill(String),
    Usage(Usage),
}

#[derive(Debug)]
pub enum End {
    Done { text: String, data: Value },
    /// Out of the plan's limit until this time.
    Limit(u64),
    Stopped,
    Failed(String),
}

/// Everything the call starts dies with it, also servers it left running.
struct Tree(HANDLE);

impl Tree {
    fn around(child: &Child) -> Option<Self> {
        unsafe {
            let tree = Self(CreateJobObjectW(None, None).ok()?);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&info) as u32;
            SetInformationJobObject(tree.0, JobObjectExtendedLimitInformation, &info as *const _ as _, size).ok()?;
            AssignProcessToJobObject(tree.0, HANDLE(child.as_raw_handle())).ok()?;
            Some(tree)
        }
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn run(ask: Ask, stop: &dyn Fn() -> bool, on: &mut dyn FnMut(Said)) -> End {
    let mut command = Command::new(std::env::var_os("BRAIN_ENGINE").unwrap_or_else(|| "claude".into()));
    command.args(["-p", "--output-format", "stream-json", "--verbose", "--permission-mode", "auto"]);
    command.args(["--model", ask.model]);
    if let Some(session) = &ask.resume {
        command.args(["--resume", session]);
    }
    command.args(&ask.args).envs(ask.env).current_dir(&ask.cwd).creation_flags(NO_WINDOW);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => return End::Failed(format!("could not start claude: {e}")),
    };
    let tree = Tree::around(&child);
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(ask.prompt.as_bytes());
    }
    let (send, lines) = channel();
    let out = child.stdout.take().expect("piped");
    std::thread::spawn(move || {
        let mut out = BufReader::new(out);
        let mut line = Vec::new();
        while out.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            if send.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                return;
            }
            line.clear();
        }
    });
    let mut err = child.stderr.take().expect("piped");
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = err.read_to_end(&mut text);
        String::from_utf8_lossy(&text).trim().to_string()
    });

    let mut end = None;
    let mut heard = Instant::now();
    let mut latest = Usage::default();
    while end.is_none() {
        if stop() {
            end = Some(End::Stopped);
            break;
        }
        let line = match lines.recv_timeout(Duration::from_millis(300)) {
            Ok(line) => line,
            Err(RecvTimeoutError::Timeout) if heard.elapsed() < SILENCE => continue,
            Err(RecvTimeoutError::Timeout) => {
                end = Some(End::Failed("no sign of life for 20 minutes".into()));
                break;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        heard = Instant::now();
        let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => {
                if let Some(id) = event["session_id"].as_str() {
                    on(Said::Session(id.into()));
                }
            }
            Some("rate_limit_event") => {
                if let Some(usage) = Usage::from_event(&event) {
                    latest = usage;
                    usage.save();
                    on(Said::Usage(usage));
                    if ask.hold && let Some(until) = usage.wait_until() {
                        end = Some(End::Limit(until));
                    }
                }
            }
            Some("assistant") if event["parent_tool_use_id"].is_null() => said(&event, on),
            Some("user") => {
                if let Some(name) = skill(&event) {
                    on(Said::Skill(name.into()));
                }
            }
            Some("result") => {
                let text = event["result"].as_str().unwrap_or_default().to_string();
                end = Some(if event["is_error"] == true {
                    match latest.wait_until().filter(|_| latest.refused) {
                        Some(until) => End::Limit(until),
                        None if text.is_empty() => End::Failed(event["subtype"].as_str().unwrap_or("error").into()),
                        None => End::Failed(text),
                    }
                } else {
                    End::Done { text, data: event["structured_output"].clone() }
                });
            }
            _ => {}
        }
    }
    drop(tree);
    let _ = child.kill();
    let _ = child.wait();
    end.unwrap_or_else(|| {
        let text = errors.join().unwrap_or_default();
        End::Failed(if text.is_empty() { "claude ended without an answer".into() } else { text })
    })
}

fn said(event: &Value, on: &mut dyn FnMut(Said)) {
    for block in event["message"]["content"].as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") => {
                let text = block["text"].as_str().unwrap_or_default().trim();
                if !text.is_empty() {
                    on(Said::Text(text.into()));
                }
            }
            Some("tool_use") if block["name"] != "StructuredOutput" => on(Said::Step(step(block))),
            _ => {}
        }
    }
}

fn skill(event: &Value) -> Option<&str> {
    let result = &event["tool_use_result"];
    result["commandName"].as_str().filter(|_| result["success"] == true)
}

fn step(block: &Value) -> String {
    let name = block["name"].as_str().unwrap_or("tool");
    let hint = ["description", "file_path", "pattern", "url", "command", "skill"].iter().find_map(|k| block["input"][k].as_str());
    match hint {
        Some(hint) => format!("{name} · {}", hint.chars().take(90).collect::<String>().replace('\n', " ")),
        None => name.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_short() {
        let block = serde_json::json!({"name": "Bash", "input": {"command": "x\n".repeat(200)}});
        assert_eq!(step(&block).chars().count(), "Bash · ".chars().count() + 90);
        assert_eq!(step(&serde_json::json!({"name": "TaskStop", "input": {}})), "TaskStop");
        assert_eq!(step(&serde_json::json!({"name": "Skill", "input": {"skill": "a:b", "args": "x"}})), "Skill · a:b");
    }

    #[test]
    fn a_refused_skill_is_not_a_used_one() {
        assert_eq!(skill(&serde_json::json!({"tool_use_result": {"success": true, "commandName": "a:b"}})), Some("a:b"));
        assert_eq!(skill(&serde_json::json!({"tool_use_result": "Error: Skill grilling is disabled"})), None);
        assert_eq!(skill(&serde_json::json!({"type": "user"})), None);
    }
}
