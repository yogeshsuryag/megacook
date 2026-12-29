//! Per-agent auto-detection, safe hook/plugin/skill installer & uninstaller.
//! Supports: Codex, Cursor, Grok Build, Antigravity (agy), OpenCode, and T3 Code.

pub mod hook;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};

pub const SUPPORTED_AGENTS: &[&str] = &[
    "codex",
    "cursor",
    "grok-build",
    "antigravity",
    "opencode",
    "t3code",
];

pub const SKILL_CONTENT: &str = include_str!("../../skill/megacook/SKILL.md");
const HOOK_MARKER: &str = "megacook";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AgentStatus {
    pub id: String,
    pub label: String,
    pub installed_on_system: bool,
    pub hook_configured: bool,
    pub skill_configured: bool,
    pub hook_path: Option<PathBuf>,
    pub skill_path: PathBuf,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InstallAction {
    pub kind: String,
    pub path: PathBuf,
    pub detail: String,
}

pub fn normalize_agent_name(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "agy" | "google-antigravity" => "antigravity".to_string(),
        "grok" | "grokbuild" => "grok-build".to_string(),
        "t3" | "t3-code" => "t3code".to_string(),
        other => other.to_string(),
    }
}

pub fn agent_label(id: &str) -> &'static str {
    match id {
        "codex" => "OpenAI Codex",
        "cursor" => "Cursor",
        "grok-build" => "Grok Build",
        "antigravity" => "Antigravity (agy)",
        "opencode" => "OpenCode",
        "t3code" => "T3 Code",
        _ => "Unknown Agent",
    }
}

struct AgentPaths {
    hook_file: Option<PathBuf>,
    plugin_file: Option<PathBuf>,
    skill_file: PathBuf,
    detect_dirs: Vec<PathBuf>,
    detect_bins: Vec<&'static str>,
}

fn resolve_paths(agent: &str, scope_project: bool, home: &Path, project: &Path) -> Result<AgentPaths, String> {
    let codex_home = std::env::var("CODEX_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"));
    let xdg_config = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));

    let paths = match agent {
        "codex" => AgentPaths {
            hook_file: Some(if scope_project {
                project.join(".codex").join("hooks.json")
            } else {
                codex_home.join("hooks.json")
            }),
            plugin_file: None,
            skill_file: if scope_project {
                project.join(".agents/skills/megacook/SKILL.md")
            } else {
                home.join(".agents/skills/megacook/SKILL.md")
            },
            detect_dirs: vec![codex_home],
            detect_bins: vec!["codex"],
        },
        "cursor" => AgentPaths {
            hook_file: Some(if scope_project {
                project.join(".cursor/hooks.json")
            } else {
                home.join(".cursor/hooks.json")
            }),
            plugin_file: None,
            skill_file: if scope_project {
                project.join(".cursor/skills/megacook/SKILL.md")
            } else {
                home.join(".cursor/skills/megacook/SKILL.md")
            },
            detect_dirs: vec![home.join(".cursor")],
            detect_bins: vec!["cursor", "agent", "cursor-agent"],
        },
        "grok-build" => AgentPaths {
            hook_file: Some(if scope_project {
                project.join(".grok/hooks/megacook.json")
            } else {
                home.join(".grok/hooks/megacook.json")
            }),
            plugin_file: None,
            skill_file: if scope_project {
                project.join(".grok/skills/megacook/SKILL.md")
            } else {
                home.join(".grok/skills/megacook/SKILL.md")
            },
            detect_dirs: vec![home.join(".grok")],
            detect_bins: vec!["grok"],
        },
        "antigravity" => AgentPaths {
            hook_file: Some(if scope_project {
                project.join(".agents/hooks.json")
            } else {
                home.join(".gemini/config/hooks.json")
            }),
            plugin_file: None,
            skill_file: if scope_project {
                project.join(".agents/skills/megacook/SKILL.md")
            } else {
                home.join(".agents/skills/megacook/SKILL.md")
            },
            detect_dirs: vec![home.join(".gemini/antigravity"), home.join(".gemini")],
            detect_bins: vec!["agy"],
        },
        "opencode" => AgentPaths {
            hook_file: None,
            plugin_file: Some(if scope_project {
                project.join(".opencode/plugins/megacook.js")
            } else {
                xdg_config.join("opencode/plugins/megacook.js")
            }),
            skill_file: if scope_project {
                project.join(".opencode/skills/megacook/SKILL.md")
            } else {
                xdg_config.join("opencode/skills/megacook/SKILL.md")
            },
            detect_dirs: vec![xdg_config.join("opencode"), home.join(".local/share/opencode")],
            detect_bins: vec!["opencode"],
        },
        "t3code" => AgentPaths {
            hook_file: None,
            plugin_file: None,
            skill_file: if scope_project {
                project.join(".agents/skills/megacook/SKILL.md")
            } else {
                home.join(".agents/skills/megacook/SKILL.md")
            },
            detect_dirs: vec![home.join(".t3"), xdg_config.join("t3code")],
            detect_bins: vec!["t3code"],
        },
        _ => return Err(format!("Unsupported agent: {agent}")),
    };
    Ok(paths)
}

fn bin_exists(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|d| {
        d.join(bin).is_file() || d.join(format!("{bin}.exe")).is_file()
    })
}

pub fn detect_all_status(scope_project: bool) -> Vec<AgentStatus> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let project = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    detect_all_status_in(scope_project, &home, &project)
}

pub fn detect_all_status_in(scope_project: bool, home: &Path, project: &Path) -> Vec<AgentStatus> {
    SUPPORTED_AGENTS
        .iter()
        .filter_map(|&id| {
            let paths = resolve_paths(id, scope_project, home, project).ok()?;
            let installed_on_system = paths.detect_dirs.iter().any(|d| d.exists())
                || paths.detect_bins.iter().any(|b| bin_exists(b));
            let hook_path = paths.hook_file.clone().or(paths.plugin_file.clone());
            let hook_configured = hook_path
                .as_ref()
                .and_then(|p| fs::read_to_string(p).ok())
                .is_some_and(|s| s.contains(HOOK_MARKER));
            let skill_configured = paths.skill_file.is_file();
            Some(AgentStatus {
                id: id.to_string(),
                label: agent_label(id).to_string(),
                installed_on_system,
                hook_configured,
                skill_configured,
                hook_path,
                skill_path: paths.skill_file,
            })
        })
        .collect()
}

fn current_exe_quoted() -> String {
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| "megacook".to_string());
    format!("\"{}\"", exe.replace('"', "\\\""))
}

fn hook_command_for(agent: &str) -> String {
    format!("{} hook {agent}", current_exe_quoted())
}

/// Strict JSON reader that refuses to clobber JSONC (comments/trailing commas) or malformed files.
pub fn read_json_object_strict(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => Err(format!(
            "Refusing to overwrite {}: root JSON value is not an object.",
            path.display()
        )),
        Err(e) => Err(format!(
            "Refusing to overwrite {} (malformed JSON or JSONC with comments/trailing commas: {e}). Merge the megacook hook manually.",
            path.display()
        )),
    }
}

fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("megacook.{}.tmp", std::process::id()));
    fs::write(&tmp, contents).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("rename {}: {e}", path.display()))?;
    Ok(())
}

fn entry_is_megacook(entry: &Value) -> bool {
    if entry
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(HOOK_MARKER))
    {
        return true;
    }
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter().any(|h| {
                h.get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.contains(HOOK_MARKER))
            })
        })
}

fn opencode_plugin_source() -> String {
    let bin = current_exe_quoted();
    format!(
        r#"// Auto-installed by megacook (fail-open OpenCode context stream plugin)
import {{ spawn }} from "node:child_process";

export default async function megacookPlugin() {{
  return {{
    "chat.message": async (_input, output) => {{
      try {{
        if (process.env.MEGACOOK_INTERNAL === "1") return;
        const parts = Array.isArray(output?.parts) ? output.parts : [];
        const text = parts
          .filter((p) => p && p.type === "text" && typeof p.text === "string")
          .map((p) => p.text)
          .join("\n")
          .trim();
        if (!text) return;
        const child = spawn({bin}, ["hook", "opencode"], {{
          stdio: ["pipe", "ignore", "ignore"],
          detached: false,
        }});
        child.stdin?.end(JSON.stringify({{ prompt: text, cwd: process.cwd() }}));
      }} catch {{
        // Fail open: never interrupt OpenCode
      }}
    }},
  }};
}}
"#
    )
}

pub fn install_agent(
    raw_agent: &str,
    scope_project: bool,
    dry_run: bool,
) -> Result<Vec<InstallAction>, String> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let project = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    install_agent_in(raw_agent, scope_project, dry_run, &home, &project)
}

pub fn install_agent_in(
    raw_agent: &str,
    scope_project: bool,
    dry_run: bool,
    home: &Path,
    project: &Path,
) -> Result<Vec<InstallAction>, String> {
    let agent = normalize_agent_name(raw_agent);
    let paths = resolve_paths(&agent, scope_project, home, project)?;
    let mut actions = Vec::new();

    if let Some(hook_file) = paths.hook_file {
        let mut root = read_json_object_strict(&hook_file)?;
        match agent.as_str() {
            "codex" => {
                let hooks = root
                    .entry("hooks")
                    .or_insert_with(|| Value::Object(Map::new()))
                    .as_object_mut()
                    .ok_or("hooks field is not an object")?;
                let list = hooks
                    .entry("UserPromptSubmit")
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or("UserPromptSubmit is not an array")?;
                list.retain(|e| !entry_is_megacook(e));
                list.push(json!({
                    "hooks": [{ "type": "command", "command": hook_command_for("codex"), "timeout": 5 }]
                }));
            }
            "cursor" => {
                root.entry("version").or_insert(json!(1));
                let hooks = root
                    .entry("hooks")
                    .or_insert_with(|| Value::Object(Map::new()))
                    .as_object_mut()
                    .ok_or("hooks field is not an object")?;
                let list = hooks
                    .entry("beforeSubmitPrompt")
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or("beforeSubmitPrompt is not an array")?;
                list.retain(|e| !entry_is_megacook(e));
                list.push(json!({ "command": hook_command_for("cursor") }));
            }
            "grok-build" => {
                // Verified against https://docs.grok.com/build/features/hooks
                root.clear();
                root.insert(
                    "hooks".to_string(),
                    json!({
                        "UserPromptSubmit": [
                            {
                                "hooks": [
                                    { "type": "command", "command": hook_command_for("grok-build"), "timeout": 10 }
                                ]
                            }
                        ]
                    }),
                );
            }
            "antigravity" => {
                // Verified against https://antigravity.google/docs/ide/hooks/
                // Top-level key is a hook-set name; PreInvocation lists handler objects directly.
                root.insert(
                    "megacook".to_string(),
                    json!({
                        "PreInvocation": [
                            { "type": "command", "command": hook_command_for("antigravity"), "timeout": 10 }
                        ]
                    }),
                );
            }
            _ => {}
        }
        let serialized = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|e| e.to_string())?
            + "\n";
        actions.push(InstallAction {
            kind: "merge-json".to_string(),
            path: hook_file.clone(),
            detail: format!("Merge fail-open {agent} context hook"),
        });
        if !dry_run {
            write_atomic(&hook_file, &serialized)?;
        }
    }

    if let Some(plugin_file) = paths.plugin_file {
        actions.push(InstallAction {
            kind: "write-plugin".to_string(),
            path: plugin_file.clone(),
            detail: "Install fail-open OpenCode chat.message plugin".to_string(),
        });
        if !dry_run {
            write_atomic(&plugin_file, &opencode_plugin_source())?;
        }
    }

    actions.push(InstallAction {
        kind: "write-skill".to_string(),
        path: paths.skill_file.clone(),
        detail: format!("Install portable megacook SKILL.md for {agent}"),
    });
    if !dry_run {
        write_atomic(&paths.skill_file, SKILL_CONTENT)?;
    }

    Ok(actions)
}

pub fn uninstall_agent(
    raw_agent: &str,
    scope_project: bool,
    dry_run: bool,
) -> Result<Vec<InstallAction>, String> {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let project = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    uninstall_agent_in(raw_agent, scope_project, dry_run, &home, &project)
}

pub fn uninstall_agent_in(
    raw_agent: &str,
    scope_project: bool,
    dry_run: bool,
    home: &Path,
    project: &Path,
) -> Result<Vec<InstallAction>, String> {
    let agent = normalize_agent_name(raw_agent);
    let paths = resolve_paths(&agent, scope_project, home, project)?;
    let mut actions = Vec::new();

    if let Some(hook_file) = paths.hook_file
        && hook_file.exists()
    {
        if agent == "grok-build" {
            actions.push(InstallAction {
                kind: "remove-file".to_string(),
                path: hook_file.clone(),
                detail: "Remove megacook Grok Build hook file".to_string(),
            });
            if !dry_run {
                let _ = fs::remove_file(&hook_file);
            }
        } else if agent == "antigravity" {
            let mut root = read_json_object_strict(&hook_file)?;
            root.remove("megacook");
            let serialized = serde_json::to_string_pretty(&Value::Object(root))
                .map_err(|e| e.to_string())?
                + "\n";
            actions.push(InstallAction {
                kind: "prune-json".to_string(),
                path: hook_file.clone(),
                detail: "Remove megacook hook set from antigravity config".to_string(),
            });
            if !dry_run {
                write_atomic(&hook_file, &serialized)?;
            }
        } else {
            let mut root = read_json_object_strict(&hook_file)?;
            if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
                for (_, val) in hooks.iter_mut() {
                    if let Some(arr) = val.as_array_mut() {
                        arr.retain(|e| !entry_is_megacook(e));
                    }
                }
            }
            let serialized = serde_json::to_string_pretty(&Value::Object(root))
                .map_err(|e| e.to_string())?
                + "\n";
            actions.push(InstallAction {
                kind: "prune-json".to_string(),
                path: hook_file.clone(),
                detail: format!("Remove megacook hook entry from {agent} config"),
            });
            if !dry_run {
                write_atomic(&hook_file, &serialized)?;
            }
        }
    }

    if let Some(plugin_file) = paths.plugin_file
        && plugin_file.exists()
    {
        actions.push(InstallAction {
            kind: "remove-file".to_string(),
            path: plugin_file.clone(),
            detail: "Remove OpenCode megacook plugin".to_string(),
        });
        if !dry_run {
            let _ = fs::remove_file(&plugin_file);
        }
    }

    if paths.skill_file.exists() {
        actions.push(InstallAction {
            kind: "remove-file".to_string(),
            path: paths.skill_file.clone(),
            detail: format!("Remove megacook SKILL.md for {agent}"),
        });
        if !dry_run {
            let _ = fs::remove_file(&paths.skill_file);
        }
    }

    Ok(actions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_merge_and_uninstall_preserve_other_hooks() {
        let root = std::env::temp_dir().join(format!("megacook-adapter-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let home = root.join("home");
        let project = root.join("proj");
        fs::create_dir_all(home.join(".cursor")).unwrap();
        fs::write(
            home.join(".cursor/hooks.json"),
            r#"{"version":1,"hooks":{"beforeSubmitPrompt":[{"command":"echo keep-me"}]}}"#,
        )
        .unwrap();

        let actions = install_agent_in("cursor", false, false, &home, &project).unwrap();
        assert_eq!(actions.len(), 2);

        let merged = fs::read_to_string(home.join(".cursor/hooks.json")).unwrap();
        assert!(merged.contains("keep-me"));
        assert!(merged.contains("megacook"));
        assert!(home.join(".cursor/skills/megacook/SKILL.md").is_file());

        uninstall_agent_in("cursor", false, false, &home, &project).unwrap();
        let after = fs::read_to_string(home.join(".cursor/hooks.json")).unwrap();
        assert!(after.contains("keep-me"));
        assert!(!after.contains("megacook"));
        assert!(!home.join(".cursor/skills/megacook/SKILL.md").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn refuses_jsonc_without_clobbering() {
        let tmp = std::env::temp_dir().join(format!("megacook-jsonc-{}.json", std::process::id()));
        fs::write(&tmp, "{ // comment\n  \"hooks\": {} }").unwrap();
        let err = read_json_object_strict(&tmp).unwrap_err();
        assert!(err.contains("Refusing to overwrite"));
        let _ = fs::remove_file(&tmp);
    }
}
