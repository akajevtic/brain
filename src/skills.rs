//! Which of the skills he installed in Claude Code Brain's calls may use.
use serde_json::{Map, Value, json};
use std::path::PathBuf;

/// For the worker. His other plugins and own skills, also ones he adds later, stay off for it: some
/// interview, change how it writes, or start more agents.
const PLUGINS: [&str; 7] = ["frontend-design", "impeccable", "taste-skill", "gsap-skills", "humanizer", "floorplan", "last30days"];
const OWN: [&str; 1] = ["threeui"];

fn claude() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default().join(".claude")
}

/// His plugins as they are set, but only the ones in `keep` may stay on.
pub fn plugins(keep: &[&str]) -> Value {
    let user: Value = std::fs::read(claude().join("settings.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    only(user["enabledPlugins"].as_object().cloned().unwrap_or_default(), keep)
}

fn only(mut plugins: Map<String, Value>, keep: &[&str]) -> Value {
    for (id, on) in &mut plugins {
        if !keep.contains(&id.split('@').next().unwrap_or(id)) {
            *on = false.into();
        }
    }
    plugins.into()
}

/// The skills in his own folder that the worker does not get.
fn unwanted() -> Vec<String> {
    let folders = std::fs::read_dir(claude().join("skills")).into_iter().flatten().flatten();
    let names = folders.filter(|f| f.path().join("SKILL.md").exists()).map(|f| f.file_name().to_string_lossy().into_owned());
    names.filter(|n| !OWN.contains(&n.as_str())).collect()
}

/// For the worker: the settings, and the tools to deny.
pub fn worker() -> (Value, String) {
    rules(plugins(&PLUGINS), &unwanted())
}

fn rules(plugins: Value, unwanted: &[String]) -> (Value, String) {
    let off: Map<String, Value> = unwanted.iter().map(|n| (n.clone(), "off".into())).collect();
    let deny = unwanted.iter().map(|n| format!(",Skill({n})")).collect();
    (json!({"enabledPlugins": plugins, "skillOverrides": off}), deny)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_chosen_skills_stay() {
        let his = json!({"impeccable@impeccable": true, "floorplan@floorplan": false, "caveman@caveman": true, "new-one@somewhere": true});
        let (settings, deny) = rules(only(his.as_object().unwrap().clone(), &PLUGINS), &["grilling".into(), "llm-council".into()]);
        let left = json!({"impeccable@impeccable": true, "floorplan@floorplan": false, "caveman@caveman": false, "new-one@somewhere": false});
        assert_eq!(settings["enabledPlugins"], left, "what he turned off himself stays off");
        assert_eq!(settings["skillOverrides"], json!({"grilling": "off", "llm-council": "off"}));
        assert_eq!(deny, ",Skill(grilling),Skill(llm-council)");
    }
}
