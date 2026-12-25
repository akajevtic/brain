//! Calls of the engine in Brain's own folder: the talk with him, and the morning overview.
use brain::engine::{self, Ask, End, Said};
use brain::{git::git, home, job, skills};
use serde_json::json;
use std::path::Path;

/// His connectors (mail) stay, his plugins do not: they bring their own rules and cost tokens.
fn settings() -> String {
    json!({"attribution": {"commit": "", "pr": ""}, "enabledPlugins": skills::plugins(&[])}).to_string()
}

/// Hard rules for every chat in Brain's folder, from the window and from the phone: it cannot edit
/// a project or throw away his changes. Work on a project goes through a job, on a copy. `picked` may lie
/// outside the project folders.
pub fn guard(picked: Option<&Path>) {
    let mut deny = Vec::new();
    for git in ["checkout", "restore", "reset", "clean", "stash", "push"] {
        deny.extend([format!("Bash(git {git}:*)"), format!("PowerShell(git {git}:*)")]);
        deny.extend([format!("Bash(git -C * {git}*)"), format!("PowerShell(git -C * {git}*)")]);
    }
    let home = home().canonicalize().ok();
    let inside = brain::config().projects.iter().flat_map(|root| std::fs::read_dir(root).into_iter().flatten().flatten());
    for folder in inside.map(|f| f.path()).filter(|f| f.is_dir()).chain(picked.map(Path::to_path_buf)) {
        // Never a folder that holds the home: the chat keeps profile.md there.
        let holds_home = folder.canonicalize().is_ok_and(|f| home.as_ref().is_some_and(|h| h.starts_with(f)));
        if !holds_home && folder.to_string_lossy().chars().nth(1) == Some(':') {
            let path = folder.to_string_lossy().replace(':', "").replace('\\', "/");
            deny.push(format!("Edit(//{}{}/**)", path[..1].to_lowercase(), path[1..].trim_end_matches('/')));
        }
    }
    let folder = brain::home().join(".claude");
    let rules = json!({"permissions": {"deny": deny}});
    let _ = std::fs::create_dir_all(&folder);
    let _ = std::fs::write(folder.join("settings.local.json"), serde_json::to_vec_pretty(&rules).unwrap_or_default());
}

pub fn talk(prompt: String, picked: Option<&Path>, resume: Option<String>, stop: &dyn Fn() -> bool, on: &mut dyn FnMut(Said)) -> End {
    let args = ["--settings", &settings(), "--append-system-prompt", include_str!("../prompts/chat.md"), "--disallowedTools", "AskUserQuestion"];
    let args = args.map(String::from).to_vec();
    guard(picked); // again, because a project may be new
    let env = brain::git::no_push();
    engine::run(Ask { cwd: home(), prompt, model: "opus", resume, args, env, ..Ask::default() }, stop, on)
}

pub fn overview() -> Option<String> {
    let mut projects = String::new();
    let folders = brain::config().projects.iter().flat_map(|root| std::fs::read_dir(root).into_iter().flatten().flatten());
    for folder in folders.filter(|f| f.path().join(".git").exists()) {
        let path = folder.path();
        let last = git(&path, &["log", "-1", "--format=%cr: %s"]).unwrap_or_default();
        let open = git(&path, &["status", "--porcelain"]).unwrap_or_default().lines().count();
        let ahead = git(&path, &["rev-list", "--count", "@{u}..HEAD"]).unwrap_or_else(|_| "?".into());
        projects += &format!("- {}: last commit {last}; {open} uncommitted files; {ahead} commits not pushed\n", folder.file_name().to_string_lossy());
    }
    let last = job::all().first().map(|r| r.status()).unwrap_or_default();
    let prompt = format!("{}\nPROJECTS\n{projects}\nLAST BRAIN JOB\n{last}", include_str!("../prompts/overview.md"));
    let tools = "Read,Glob,Grep,ToolSearch,mcp__claude_ai_Gmail__search_threads,mcp__claude_ai_Gmail__get_thread";
    let args = ["--settings", &settings(), "--permission-mode", "dontAsk", "--tools", "Read,Glob,Grep,ToolSearch", "--allowedTools", tools];
    let ask = Ask { cwd: home(), prompt, model: "sonnet", args: args.map(String::from).to_vec(), hold: true, ..Ask::default() };
    match engine::run(ask, &|| false, &mut |_| {}) {
        End::Done { text, .. } if !text.trim().is_empty() => Some(text),
        _ => None,
    }
}
