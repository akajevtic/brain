//! A job and how far it got. Everything lives in `runs/<id>/`, so a restart, the window and
//! the phone all see the same thing.
use crate::{clock, git, limits};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

/// Written by the Brain chat, checked by `brainctl job`.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub title: String,
    pub project: PathBuf,
    /// "spec": exactly what the specification says. "free": improve until it is right.
    pub mode: String,
    pub goal: String,
    /// Files that hold the specification or other material for this job.
    #[serde(default)]
    pub files: Vec<PathBuf>,
    pub checklist: Vec<String>,
    /// Share of the 5-hour limit the job should need, in percent.
    pub estimate: u32,
    /// The user agreed to turn a folder without git into a repository.
    #[serde(default)]
    pub init_git: bool,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Plan,
    Work,
    Review,
    /// A second look by someone who has not seen the work before.
    Confirm,
    Done,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub item: String,
    pub ok: bool,
    #[serde(default)]
    pub why: String,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub phase: Phase,
    pub round: u32,
    pub note: String,
    pub order: String,
    pub worker_said: String,
    pub worker: Option<String>,
    pub director: Option<String>,
    /// A call was cut off and its session has to be told to go on.
    pub cut: bool,
    pub checks: Vec<Check>,
    pub decisions: Vec<String>,
    pub ideas: Vec<String>,
    /// Skills the worker used, each once.
    pub skills: Vec<String>,
    pub question: String,
    pub answer: String,
    pub until: Option<u64>,
    pub stopped: bool,
    pub closed: bool,
    pub report: String,
    pub branch: String,
    pub spent_five: f64,
    pub spent_week: f64,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub id: String,
    pub job: Job,
    pub state: State,
}

fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Through a second file, so a crash never leaves half a file behind.
fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let fresh = path.with_extension("new");
    std::fs::write(&fresh, serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(fresh, path)
}

impl Run {
    pub fn dir(&self) -> PathBuf {
        crate::runs().join(&self.id)
    }

    /// The worker's own copy of the project. Outside `home`, or Claude would read Brain's CLAUDE.md there.
    pub fn copy(&self) -> PathBuf {
        self.job.project.parent().unwrap_or(&self.job.project).join(".brain").join(&self.id)
    }

    pub fn load(id: &str) -> Option<Self> {
        let dir = crate::runs().join(id);
        Some(Self { id: id.into(), job: read(&dir.join("job.json"))?, state: read(&dir.join("state.json")).unwrap_or_default() })
    }

    pub fn save(&self) {
        if let Err(e) = write(&self.dir().join("state.json"), &self.state) {
            self.log(&format!("could not save the state: {e}"));
        }
    }

    pub fn log(&self, line: &str) {
        use std::io::Write;
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(self.dir().join("log.md")) {
            let _ = writeln!(file, "[{}] {line}", clock::at(clock::now()));
        }
    }

    /// Orders from the window or the phone: stop, continue, close, answer <text>.
    pub fn command(&self, text: &str) -> std::io::Result<()> {
        std::fs::write(self.dir().join("command"), text)
    }

    pub fn has_command(&self) -> bool {
        self.dir().join("command").exists()
    }

    pub fn take_command(&self) -> Option<String> {
        let path = self.dir().join("command");
        let text = std::fs::read_to_string(&path).ok()?;
        let _ = std::fs::remove_file(path);
        Some(text)
    }

    pub fn merge_command(&self) -> String {
        format!("git -C \"{}\" merge {}", self.job.project.display(), self.state.branch)
    }

    pub fn status(&self) -> String {
        let s = &self.state;
        let doing = if s.closed {
            "closed".into()
        } else if s.phase == Phase::Done {
            "done".into()
        } else if !s.question.is_empty() {
            format!("waits for an answer: {}", s.question)
        } else if s.stopped {
            "stopped".into()
        } else if let Some(until) = s.until {
            format!("waits for the limit until {}", clock::at(until))
        } else {
            format!("working, {:?}, round {}", s.phase, s.round)
        };
        let mut text = format!("{} ({})\n{doing}\n{}\n", self.job.title, self.job.project.display(), s.note);
        for c in &s.checks {
            text += &format!("[{}] {} {}\n", if c.ok { "x" } else { " " }, c.item, c.why);
        }
        if !s.skills.is_empty() {
            text += &format!("Skills used: {}\n", s.skills.join(", "));
        }
        for d in &s.decisions {
            text += &format!("Decided for you: {d}\n");
        }
        for i in &s.ideas {
            text += &format!("Idea: {i}\n");
        }
        if s.phase == Phase::Done {
            text += &format!("{}\nMerge: {}\n", s.report, self.merge_command());
        }
        text
    }
}

/// Newest first.
pub fn all() -> Vec<Run> {
    let mut ids: Vec<String> = std::fs::read_dir(crate::runs())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("job.json").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    ids.sort_by(|a, b| b.cmp(a));
    ids.iter().filter_map(|id| Run::load(id)).collect()
}

pub fn unfinished() -> Option<Run> {
    all().into_iter().find(|r| !r.state.closed && r.state.phase != Phase::Done)
}

fn slug(title: &str) -> String {
    let words: Vec<String> = title
        .to_lowercase()
        .replace(['č', 'ć'], "c")
        .replace('š', "s")
        .replace('ž', "z")
        .replace('đ', "dj")
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(5)
        .map(String::from)
        .collect();
    if words.is_empty() { "job".into() } else { words.join("-") }
}

/// Everything that must hold before a job starts. The error text is read by the Brain chat.
pub fn check(job: &Job, usage: &limits::Usage) -> Result<(), String> {
    if !["spec", "free"].contains(&job.mode.as_str()) {
        return Err("mode must be \"spec\" or \"free\"".into());
    }
    if job.title.trim().is_empty() || job.goal.trim().is_empty() || job.checklist.is_empty() {
        return Err("title, goal and checklist must not be empty".into());
    }
    if let Some(missing) = job.files.iter().find(|f| !f.exists()) {
        return Err(format!("no such file: {}", missing.display()));
    }
    if !job.project.is_absolute() {
        return Err("project must be a full path".into());
    }
    let same = |a: &Path, b: &Path| a.canonicalize().ok().is_some_and(|a| b.canonicalize().is_ok_and(|b| a == b));
    if same(&job.project, &crate::home()) {
        return Err("Brain does not work on its own home folder".into());
    }
    if let Some(run) = unfinished() {
        return Err(format!("\"{}\" is not finished yet. One job at a time.", run.job.title));
    }
    let empty = std::fs::read_dir(&job.project).map_or(true, |mut d| d.next().is_none());
    if !empty && !job.init_git {
        let top = git::git(&job.project, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
        if !same(Path::new(&top), &job.project) {
            return Err("This folder is not the root of a git repository. Ask the user if Brain may run git init in it, then set \"init_git\": true.".into());
        }
    }
    let (need, room) = (job.estimate as f64, limits::FIVE_MAX * 100.0);
    if job.estimate == 0 || need > room {
        return Err(format!("An estimate of {need}% does not fit in one 5-hour window ({room}% is Brain's share). Offer the user a smaller part."));
    }
    if usage.week.used >= limits::WEEK_MAX {
        return Err(format!("Brain's share of the weekly limit is used up until {}.", clock::at(usage.week.resets)));
    }
    if usage.five.used * 100.0 + need > room {
        return Err(format!(
            "It does not fit now: {:.0}% of the 5-hour limit is used and the job needs about {need}%, Brain stops at {room}%. The limit resets at {}. Tell the user, and offer a smaller part that fits now.",
            usage.five.used * 100.0,
            clock::at(usage.five.resets)
        ));
    }
    Ok(())
}

pub fn create(job: Job) -> Result<Run, String> {
    check(&job, &limits::Usage::load())?;
    let id = format!("{}-{}", clock::now(), slug(&job.title));
    let run = Run { state: State { branch: format!("brain/{}", slug(&job.title)), ..State::default() }, id, job };
    std::fs::create_dir_all(run.dir()).map_err(|e| e.to_string())?;
    run.save();
    write(&run.dir().join("job.json"), &run.job).map_err(|e| e.to_string())?; // last: this file makes the run visible
    Ok(run)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe_for_a_branch() {
        assert_eq!(slug("Sredi početnu stranu: brže & lepše, molim te"), "sredi-pocetnu-stranu-brze-lepse");
        assert_eq!(slug("!!!"), "job");
    }

    #[test]
    fn a_state_from_before_the_skills_still_loads() {
        let mut state: State = serde_json::from_str(r#"{"phase": "Work", "round": 2, "note": "n"}"#).unwrap();
        assert_eq!((state.round, state.skills.len()), (2, 0));
        state.skills = vec!["impeccable".into(), "gsap-core".into()];
        let run = Run { id: "x".into(), job: Job::default(), state };
        assert!(run.status().contains("Skills used: impeccable, gsap-core\n"));
    }

    #[test]
    fn a_job_that_does_not_fit_is_refused() {
        let job = Job {
            title: "a".into(),
            project: std::env::temp_dir().join("brain-no-such-folder"),
            mode: "free".into(),
            goal: "b".into(),
            checklist: vec!["c".into()],
            estimate: 30,
            ..Job::default()
        };
        let usage = |used| limits::Usage { five: limits::Window { used, resets: 1 }, ..Default::default() };
        assert!(check(&job, &usage(0.40)).is_ok());
        assert!(check(&job, &usage(0.41)).unwrap_err().contains("does not fit now"));
        assert!(check(&Job { estimate: 71, ..job.clone() }, &usage(0.0)).unwrap_err().contains("smaller part"));
        assert!(check(&Job { mode: "x".into(), ..job }, &usage(0.0)).is_err());
    }
}
