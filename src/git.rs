use crate::engine::NO_WINDOW;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").arg("-C").arg(dir).args(args).creation_flags(NO_WINDOW).output();
    let out = out.map_err(|e| format!("could not start git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Makes every push fail, whatever command it is hidden in. Pushing is the user's step.
pub fn no_push() -> Vec<(String, String)> {
    let blocked = ["https://", "http://", "ssh://", "git@"];
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), blocked.len().to_string())];
    for (n, start) in blocked.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{n}"), "url.brain-does-not-push://.pushInsteadOf".into()));
        env.push((format!("GIT_CONFIG_VALUE_{n}"), start.to_string()));
    }
    env
}

/// Commits whatever the worker left uncommitted.
pub fn save(dir: &Path, message: &str) -> Result<(), String> {
    git(dir, &["add", "-A"])?;
    if !git(dir, &["status", "--porcelain"])?.is_empty() {
        git(dir, &["commit", "-q", "-m", message])?;
    }
    Ok(())
}

/// Throws away what a review touched. Only ever called on Brain's own copy, right after `save`.
pub fn undo_review(copy: &Path) -> Result<(), String> {
    git(copy, &["reset", "-q", "--hard"])?;
    git(copy, &["clean", "-fdq"]).map(|_| ())
}
