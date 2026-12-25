//! Runs `claude remote-control` while he is away from the PC, so the phone has a "Brain" chat to write to.
use brain::{clock, home};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::System::Console::{AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler};
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_LOCK, WTSActive, WTSFreeMemory, WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::core::PWSTR;

/// After a hard kill the cloud refuses the folder until it has been quiet for a few minutes,
/// and every failed start begins that wait again.
const AGAIN: u64 = 240;
/// This long without mouse or keyboard means he is away.
const IDLE: Duration = Duration::from_secs(3 * 60);
/// He may still be writing from the phone this long after the last message.
const TALKING: Duration = Duration::from_secs(10 * 60);

/// When the phone chat runs.
#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", from = "Value")]
pub enum When {
    Off,
    #[default]
    Away,
    Always,
}

impl From<Value> for When {
    /// It used to be on or off.
    fn from(value: Value) -> Self {
        match value {
            Value::Bool(false) => Self::Off,
            Value::String(s) if s == "off" => Self::Off,
            Value::String(s) if s == "always" => Self::Always,
            _ => Self::Away,
        }
    }
}

impl When {
    /// `quiet`: how long ago the phone chat last had something new. Asked only when it matters.
    fn wants(self, running: bool, locked: bool, idle: Duration, quiet: impl FnOnce() -> Duration) -> bool {
        match self {
            Self::Off => false,
            Self::Always => true,
            Self::Away => locked || idle >= IDLE || running && quiet() < TALKING,
        }
    }
}

pub struct Phone {
    pub when: Mutex<When>,
    pub quit: AtomicBool,
    pub gone: AtomicBool,
}

impl Phone {
    pub const fn new() -> Self {
        Self { when: Mutex::new(When::Off), quit: AtomicBool::new(false), gone: AtomicBool::new(false) }
    }

    pub fn keep(&self) {
        let mut server: Option<Child> = None;
        let mut next = 0; // no start before this time
        loop {
            if self.quit.load(Ordering::Relaxed) {
                server.as_mut().map(stop);
                self.gone.store(true, Ordering::Relaxed);
                return;
            }
            server = server.and_then(|mut s| s.try_wait().is_ok_and(|end| end.is_none()).then_some(s));
            let when = *self.when.lock().unwrap();
            if !when.wants(server.is_some(), locked(), idle(), quiet) {
                // One that does not stop is asked again in the next round.
                if server.as_mut().is_some_and(stop) {
                    server = None;
                    next = 0;
                }
            } else if clock::now() >= next {
                if server.is_none() {
                    if served_elsewhere() {
                        next = clock::now() + 10;
                    } else {
                        server = start();
                        next = clock::now() + AGAIN;
                    }
                } else if chat_ended(&std::fs::read_to_string(home().join("phone.log")).unwrap_or_default())
                    && server.as_mut().is_some_and(stop)
                {
                    // The chat was closed or archived. The server would take the same dead chat again.
                    let _ = std::fs::remove_file(chats().join(POINTER));
                    server = None;
                    next = 0;
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
}

/// The screen is locked, or somebody else is signed in on it.
fn locked() -> bool {
    let (mut data, mut size) = (PWSTR::null(), 0);
    unsafe {
        if WTSQuerySessionInformationW(None, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut data, &mut size).is_err() {
            return false;
        }
        let info = (*(data.0 as *const WTSINFOEXW)).Data.WTSInfoExLevel1;
        WTSFreeMemory(data.0 as _);
        info.SessionFlags as u32 == WTS_SESSIONSTATE_LOCK || info.SessionState != WTSActive
    }
}

/// How long nobody touched the mouse or the keyboard.
fn idle() -> Duration {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        if !GetLastInputInfo(&mut last).as_bool() {
            return Duration::ZERO;
        }
        Duration::from_millis(GetTickCount().wrapping_sub(last.dwTime) as u64)
    }
}

/// Where Claude Code keeps the chats of Brain's folder.
fn chats() -> PathBuf {
    let folder: String = home().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".claude/projects").join(folder)
}

/// Names the chat that the next server continues.
const POINTER: &str = "bridge-pointer.json";

/// How long ago the phone chat last had something new, or a long time when that was not in the last minutes.
fn quiet() -> Duration {
    let folders = std::fs::read_dir(chats()).into_iter().flatten().flatten();
    let files = folders.filter_map(|f| std::fs::read_dir(f.path().join("remote-control")).ok()).flatten().flatten();
    let fresh = files.filter(|f| f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().unwrap_or_default() < TALKING));
    let last = fresh.filter_map(|f| last_word(&std::fs::read_to_string(f.path()).ok()?)).max();
    last.map_or(Duration::MAX, |t| Duration::from_secs(clock::now().saturating_sub(t)))
}

/// When the newest line of a chat was written. Every start of the server writes the file again, so its own
/// time says nothing.
fn last_word(chat: &str) -> Option<u64> {
    chat.lines().rev().find_map(|line| clock::from_utc(serde_json::from_str::<Value>(line).ok()?["timestamp"].as_str()?))
}

/// Every chat that connected has also completed.
fn chat_ended(log: &str) -> bool {
    let count = |word: &str| log.matches(word).count();
    count("Session completed") > 0 && count("Session completed") >= count("] Connected")
}

fn start() -> Option<Child> {
    let log = std::fs::File::create(home().join("phone.log")).ok()?;
    // Claude Code begins a new chat when this file is older than four hours. He may be at the PC longer than that.
    let _ = std::fs::File::options().write(true).open(chats().join(POINTER)).and_then(|f| f.set_modified(SystemTime::now()));
    // A program started from one that ignores Ctrl+C ignores it too, and then it could not be stopped.
    unsafe {
        let _ = SetConsoleCtrlHandler(None, false);
    }
    Command::new("claude")
        .args(["remote-control", "--name", "Brain", "--permission-mode", "auto"])
        .current_dir(home())
        .stdin(Stdio::null())
        .stderr(log.try_clone().ok()?)
        .stdout(log)
        .creation_flags(brain::engine::NO_WINDOW)
        .spawn()
        .ok()
}

/// The old Brain, or a terminal, may still serve the phone. Two servers block each other.
fn served_elsewhere() -> bool {
    let ask = "@(Get-CimInstance Win32_Process -Filter \"Name='claude.exe'\" | Where-Object CommandLine -match 'remote-control --name Brain').Count";
    let out = Command::new("powershell").args(["-NoProfile", "-Command", ask]).creation_flags(brain::engine::NO_WINDOW).output();
    out.map_or(true, |o| String::from_utf8_lossy(&o.stdout).trim() != "0")
}

/// Ctrl+C, so the server signs off in the cloud and the next start works at once. Never a hard kill:
/// false means that it still runs.
fn stop(child: &mut Child) -> bool {
    let ended = |child: &mut Child| child.try_wait().is_ok_and(|end| end.is_some());
    unsafe {
        let _ = FreeConsole();
        if AttachConsole(child.id()).is_ok() {
            let _ = SetConsoleCtrlHandler(None, true); // or the Ctrl+C would end Brain too
            let _ = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0);
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(10) && !ended(child) {
                std::thread::sleep(Duration::from_millis(100));
            }
            let _ = FreeConsole();
            let _ = SetConsoleCtrlHandler(None, false);
        }
    }
    ended(child)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);
    const LONG: fn() -> Duration = || Duration::MAX;

    #[test]
    fn it_runs_only_while_he_is_away() {
        let away = |running, locked, idle| When::Away.wants(running, locked, idle, LONG);
        assert!(!away(false, false, Duration::ZERO), "he is at the PC");
        assert!(!away(false, false, IDLE - Duration::from_secs(1)));
        assert!(away(false, false, IDLE), "three minutes without mouse and keyboard");
        assert!(away(false, true, Duration::ZERO), "locked, at once");
        assert!(!away(true, false, Duration::ZERO), "he is back");
    }

    #[test]
    fn it_does_not_stop_in_the_middle_of_a_talk() {
        let back = |running, quiet| When::Away.wants(running, false, Duration::ZERO, || quiet);
        assert!(back(true, 9 * MINUTE));
        assert!(!back(true, TALKING));
        assert!(!back(false, MINUTE), "an old talk does not start it");
    }

    #[test]
    fn off_and_always_do_not_look() {
        assert!(!When::Off.wants(true, true, 60 * MINUTE, || Duration::ZERO));
        assert!(When::Always.wants(false, false, Duration::ZERO, LONG));
    }

    #[test]
    fn the_old_switch_still_loads() {
        let read = |text: &str| serde_json::from_str::<When>(text).unwrap();
        assert_eq!((read("false"), read("true")), (When::Off, When::Away));
        for when in [When::Off, When::Away, When::Always] {
            assert_eq!(read(&serde_json::to_string(&when).unwrap()), when);
        }
    }

    #[test]
    fn the_last_message_is_found() {
        let chat = r#"{"type":"user","timestamp":"2026-12-25T11:00:00.100Z"}
{"type":"assistant","timestamp":"2026-12-25T12:00:00.757Z"}
{"type":"data-flow-records"}
{"half a li"#;
        assert_eq!(last_word(chat), Some(1_798_200_000));
        assert_eq!(last_word(""), None, "nobody has written yet");
    }

    /// Connects twice to the cloud, so it needs a home for tests:
    /// `BRAIN_HOME=<folder> cargo test -- --ignored --nocapture the_same_chat_continues`
    #[test]
    #[ignore]
    fn the_same_chat_continues() {
        assert!(std::env::var_os("BRAIN_HOME").is_some(), "not in his own home");
        println!("locked: {}, idle: {:?}, quiet: {:?}", locked(), idle(), quiet());
        let phone: &'static Phone = Box::leak(Box::new(Phone::new()));
        let log = || std::fs::read_to_string(home().join("phone.log")).unwrap_or_default();
        let chat = |log: &str| log.split("session_").nth(1).map(|s| s.chars().take_while(|c| c.is_alphanumeric()).collect::<String>());
        let wait = |what: &str, done: &dyn Fn() -> bool| {
            let since = Instant::now();
            while !done() {
                assert!(since.elapsed() < Duration::from_secs(30), "{what}: {}", log());
                std::thread::sleep(Duration::from_millis(50));
            }
            println!("{what}: {:.1} s", since.elapsed().as_secs_f32());
        };
        std::thread::spawn(|| phone.keep());
        let mut seen = Vec::new();
        for _ in 0..2 {
            wait("free", &|| std::fs::remove_file(home().join("phone.log")).is_ok() || log().is_empty());
            // As after a long day at the PC.
            let old = SystemTime::now() - Duration::from_secs(9 * 3600);
            let _ = std::fs::File::options().write(true).open(chats().join(POINTER)).and_then(|f| f.set_modified(old));
            *phone.when.lock().unwrap() = When::Always;
            wait("ready", &|| log().contains("] Connected"));
            seen.push(chat(&log()));
            std::thread::sleep(Duration::from_secs(2));
            *phone.when.lock().unwrap() = When::Off;
            wait("stopped", &|| log().contains("Environment preserved"));
        }
        phone.quit.store(true, Ordering::Relaxed);
        wait("gone", &|| phone.gone.load(Ordering::Relaxed));
        println!("{seen:?}");
        assert!(seen[0].is_some() && seen[0] == seen[1], "the second start continues the first chat");
    }

    #[test]
    fn a_dead_chat_is_noticed() {
        let on = "[t] Serving x\n[t] Connected · https://a\n";
        assert!(!chat_ended(on));
        assert!(!chat_ended(&format!("{on}[t] Session disconnected · a\n")));
        let ended = format!("{on}[t] Session completed (1h) a\n[t] Ready\n");
        assert!(chat_ended(&ended));
        assert!(!chat_ended(&format!("{ended}[t] Connected · https://b\n")));
    }
}
