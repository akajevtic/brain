//! Brain stands in for its user: it gives a worker Claude the orders, checks the result and
//! sends it back until the result is right.
pub mod clock;
pub mod engine;
pub mod git;
pub mod job;
pub mod limits;
pub mod pilot;
pub mod skills;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `config.json` beside the program: where things are on this PC.
#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The folder with CLAUDE.md, profile.md and `runs`.
    pub home: PathBuf,
    /// Folders that hold projects.
    pub projects: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        let user = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
        let usual = [user.join("Projects"), user.join("source\\repos"), user.join("Documents\\GitHub"), PathBuf::from(r"C:\Projects")];
        let mut projects: Vec<PathBuf> = usual.into_iter().filter(|f| f.is_dir()).collect();
        if projects.is_empty() {
            projects.push(user.join("Projects"));
        }
        Self { home: user.join("Brain-home"), projects }
    }
}

/// A file beside the running program.
fn beside(name: &str) -> PathBuf {
    std::env::current_exe().unwrap_or_default().with_file_name(name)
}

pub fn config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| std::fs::read(beside("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default())
}

/// The first start: writes `config.json` and the files of the home folder. Never changes one that is there.
pub fn prepare() -> Result<(), String> {
    let file = beside("config.json");
    match std::fs::read(&file) {
        // Without this check a small mistake in the file would quietly start a second, empty home.
        Ok(bytes) => drop(serde_json::from_slice::<Config>(&bytes).map_err(|e| format!("{} has a mistake: {e}", file.display()))?),
        Err(_) => {
            let _ = std::fs::write(&file, serde_json::to_vec_pretty(config()).unwrap_or_default());
        }
    }
    furnish(&home(), &config().projects, &beside("brainctl.exe")).map_err(|e| format!("{} could not be set up: {e}", home().display()))
}

fn furnish(home: &Path, projects: &[PathBuf], brainctl: &Path) -> std::io::Result<()> {
    let projects: Vec<String> = projects.iter().map(|p| format!("`{}`", p.display())).collect();
    let rules = include_str!("../home/CLAUDE.md")
        .replace("{HOME}", &home.to_string_lossy())
        .replace("{BRAINCTL}", &brainctl.to_string_lossy())
        .replace("{PROJECTS}", &projects.join(", "));
    std::fs::create_dir_all(home.join("runs"))?;
    for (name, text) in [
        ("CLAUDE.md", rules.as_str()),
        ("profile.md", include_str!("../home/profile.md")),
        ("screen.py", include_str!("../home/screen.py")),
    ] {
        if !home.join(name).exists() {
            std::fs::write(home.join(name), text)?;
        }
    }
    Ok(())
}

/// BRAIN_HOME points tests somewhere else.
pub fn home() -> PathBuf {
    std::env::var_os("BRAIN_HOME").map_or_else(|| config().home.clone(), PathBuf::from)
}

pub fn runs() -> PathBuf {
    home().join("runs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_home_is_complete_and_an_old_one_stays() {
        let home = std::env::temp_dir().join(format!("brain home {}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("profile.md"), "mine").unwrap();
        furnish(&home, &[r"D:\work".into(), r"D:\school".into()], Path::new(r"C:\apps\brainctl.exe")).unwrap();
        let read = |name: &str| std::fs::read_to_string(home.join(name)).unwrap();
        assert_eq!(read("profile.md"), "mine");
        let rules = read("CLAUDE.md");
        assert!(rules.contains(r"Projects are in `D:\work`, `D:\school`.") && rules.contains(r#""C:\apps\brainctl.exe" usage"#));
        assert!(rules.contains(&format!("python \"{}\"", home.join("screen.py").display())));
        assert!(!rules.contains("{HOME}") && !rules.contains("{BRAINCTL}") && !rules.contains("{PROJECTS}"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_config_may_leave_things_out() {
        let config: Config = serde_json::from_str(r#"{"projects": ["D:\\work"]}"#).unwrap();
        assert_eq!(config.projects, [PathBuf::from(r"D:\work")]);
        assert!(config.home.ends_with("Brain-home"));
    }
}
