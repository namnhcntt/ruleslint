use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

use crate::rules::{Diagnostic, LintContext, Severity};

const YARN_BUILTINS: &[&str] = &[
    "add",
    "audit",
    "autoclean",
    "bin",
    "cache",
    "check",
    "config",
    "create",
    "dedupe",
    "dlx",
    "exec",
    "explain",
    "generate-lock-entry",
    "global",
    "help",
    "import",
    "info",
    "init",
    "install",
    "licenses",
    "link",
    "list",
    "login",
    "logout",
    "node",
    "npm",
    "outdated",
    "owner",
    "pack",
    "patch",
    "patch-commit",
    "plugin",
    "policies",
    "publish",
    "rebuild",
    "remove",
    "run",
    "search",
    "set",
    "stage",
    "tag",
    "team",
    "unlink",
    "unplug",
    "up",
    "upgrade",
    "upgrade-interactive",
    "version",
    "versions",
    "why",
    "workspace",
    "workspaces",
];

const COMPOSER_BUILTINS: &[&str] = &[
    "about",
    "archive",
    "audit",
    "browse",
    "bump",
    "check-platform-reqs",
    "clear-cache",
    "clearcache",
    "cc",
    "completion",
    "config",
    "create-project",
    "depends",
    "diagnose",
    "dump-autoload",
    "dumpautoload",
    "du",
    "exec",
    "fund",
    "global",
    "help",
    "init",
    "install",
    "i",
    "licenses",
    "list",
    "outdated",
    "prohibits",
    "reinstall",
    "remove",
    "require",
    "run-script",
    "run",
    "search",
    "self-update",
    "selfupdate",
    "show",
    "status",
    "suggests",
    "test",
    "update",
    "upgrade",
    "u",
    "validate",
    "why",
    "why-not",
];

fn npm_run_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b(?:npm|pnpm|yarn)\s+run\s+([a-zA-Z0-9_:.-]+)").expect("valid npm run regex")
    })
}

fn yarn_direct_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\byarn\s+([a-zA-Z0-9_:.-]+)").expect("valid yarn regex"))
}

fn make_target_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\bmake\s+([a-zA-Z0-9_.-]+)").expect("valid make regex"))
}

fn cargo_bin_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\bcargo\s+run\b[^\n`|;&]*--bin(?:=|\s+)([a-zA-Z0-9_-]+)")
            .expect("valid cargo bin regex")
    })
}

fn makefile_target_def_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([a-zA-Z0-9_.-]+)\s*:(?:[^=]|$)").expect("valid makefile regex")
    })
}

fn task_target_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^task\s+(?P<name>[a-zA-Z0-9_:.-]+)").expect("valid task regex"))
}

fn composer_script_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^composer\s+(?:(?P<explicit>run-script|run)\s+)?(?P<name>[a-zA-Z0-9_:.-]+)")
            .expect("valid composer regex")
    })
}

fn composer_explicit_script_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^composer\s+(?P<explicit>run-script|run)\s+(?P<name>[a-zA-Z0-9_:.-]+)")
            .expect("valid explicit composer regex")
    })
}

pub fn check(ctx: &LintContext) -> Vec<Diagnostic> {
    let npm_scripts = parse_package_json_scripts(&ctx.root);
    let make_targets = parse_makefile_targets(&ctx.root);
    let cargo_bins = parse_cargo_bins(&ctx.root);
    let task_targets = parse_taskfile_targets(&ctx.root);
    let composer_scripts = parse_composer_scripts(&ctx.root);

    if npm_scripts.is_none()
        && make_targets.is_none()
        && cargo_bins.is_none()
        && task_targets.is_none()
        && composer_scripts.is_none()
    {
        return Vec::new();
    }

    let mut diagnostics = Vec::new();

    for file in &ctx.files {
        let mut command_fence = None;
        for (idx, line) in file.content.lines().enumerate() {
            let line_no = idx + 1;
            if let Some(scripts) = &npm_scripts {
                let mut checked_on_line = HashSet::new();

                for cap in npm_run_re().captures_iter(line) {
                    let script = &cap[1];
                    if is_placeholder(script) || !checked_on_line.insert(script.to_string()) {
                        continue;
                    }
                    if !scripts.contains(script) {
                        diagnostics.push(Diagnostic {
                            rule_id: "RL002".to_string(),
                            rule_name: "dead-command-reference".to_string(),
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: Some(line_no),
                            message: format!(
                                "Script `{script}` is referenced but not defined in package.json"
                            ),
                            suggestion: Some(format!(
                                "Check `scripts` in package.json or update the command referencing `{script}`."
                            )),
                        });
                    }
                }

                for cap in yarn_direct_re().captures_iter(line) {
                    let script = &cap[1];
                    if script.starts_with('-')
                        || YARN_BUILTINS.contains(&script)
                        || is_placeholder(script)
                        || !checked_on_line.insert(script.to_string())
                    {
                        continue;
                    }
                    // Only flag yarn <script> if it looks like a script invocation (in backticks or shell context)
                    if !scripts.contains(script)
                        && looks_like_command_invocation(line, "yarn", script)
                    {
                        diagnostics.push(Diagnostic {
                            rule_id: "RL002".to_string(),
                            rule_name: "dead-command-reference".to_string(),
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: Some(line_no),
                            message: format!(
                                "Yarn script `{script}` is referenced but not defined in package.json"
                            ),
                            suggestion: Some(format!(
                                "Add `{script}` to package.json scripts or update the instruction."
                            )),
                        });
                    }
                }
            }

            if let Some(targets) = &make_targets {
                let mut checked_targets = HashSet::new();
                for cap in make_target_re().captures_iter(line) {
                    let target = &cap[1];
                    if target.starts_with('-')
                        || is_placeholder(target)
                        || !looks_like_command_invocation(line, "make", target)
                        || !checked_targets.insert(target.to_string())
                    {
                        continue;
                    }
                    if !targets.contains(target) {
                        diagnostics.push(Diagnostic {
                            rule_id: "RL002".to_string(),
                            rule_name: "dead-command-reference".to_string(),
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: Some(line_no),
                            message: format!(
                                "Makefile target `make {target}` does not exist in Makefile"
                            ),
                            suggestion: Some(format!(
                                "Verify target `{target}` in Makefile or update the instruction."
                            )),
                        });
                    }
                }
            }

            if let Some(bins) = &cargo_bins {
                let mut checked_bins = HashSet::new();
                for cap in cargo_bin_re().captures_iter(line) {
                    let bin = &cap[1];
                    if is_placeholder(bin) || !checked_bins.insert(bin.to_string()) {
                        continue;
                    }
                    if !bins.contains(bin) {
                        diagnostics.push(Diagnostic {
                            rule_id: "RL002".to_string(),
                            rule_name: "dead-command-reference".to_string(),
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: Some(line_no),
                            message: format!(
                                "Cargo binary `cargo run --bin {bin}` does not exist in Cargo.toml"
                            ),
                            suggestion: Some(format!(
                                "Check `[[bin]]` or `[package].name` in Cargo.toml for `{bin}`."
                            )),
                        });
                    }
                }
            }

            // Restrict the new checks to plausible command examples rather
            // than changing how the established command rules scan lines.
            let Some(in_fence) = command_line_context(line, &mut command_fence) else {
                continue;
            };

            if let Some((targets, manifest)) = &task_targets {
                for target in static_command_names(line, in_fence, task_target_re(), &[]) {
                    if !targets.contains(target) {
                        diagnostics.push(Diagnostic {
                            rule_id: "RL002".to_string(),
                            rule_name: "dead-command-reference".to_string(),
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: Some(line_no),
                            message: format!("Task `{target}` is referenced but not defined in {manifest}"),
                            suggestion: Some(format!("Check `tasks` in {manifest} or update the reference to `{target}`.")),
                        });
                    }
                }
            }

            if let Some((scripts, direct_ambiguous)) = &composer_scripts {
                let re = if *direct_ambiguous {
                    composer_explicit_script_re()
                } else {
                    composer_script_re()
                };
                for script in static_command_names(line, in_fence, re, COMPOSER_BUILTINS) {
                    if !scripts.contains(script) {
                        diagnostics.push(Diagnostic {
                            rule_id: "RL002".to_string(),
                            rule_name: "dead-command-reference".to_string(),
                            severity: Severity::Error,
                            file: file.rel_path.clone(),
                            line: Some(line_no),
                            message: format!("Composer script `{script}` is referenced but not defined in composer.json"),
                            suggestion: Some(format!("Check `scripts` in composer.json or update the reference to `{script}`.")),
                        });
                    }
                }
            }
        }
    }

    diagnostics
}

#[derive(Clone, Copy)]
enum FenceMode {
    Shell,
    PromptOnly,
    Skip,
}

/// Only shell-labelled code fences establish command context. Console output
/// is not a shell command unless a prompt marks it as one.
fn command_line_context(line: &str, fence: &mut Option<(char, usize, FenceMode)>) -> Option<bool> {
    let trimmed = line.trim_start();
    if let Some(marker) = trimmed.chars().next().filter(|&c| matches!(c, '`' | '~')) {
        let width = trimmed.chars().take_while(|c| *c == marker).count();
        if width >= 3 {
            let rest = trimmed[width..].trim();
            match *fence {
                Some((open, minimum, _))
                    if marker == open && width >= minimum && rest.is_empty() =>
                {
                    *fence = None;
                    return None;
                }
                None => {
                    let mode = match rest.split_whitespace().next() {
                        Some("sh" | "bash" | "zsh" | "fish" | "shell") => FenceMode::Shell,
                        Some("console" | "shell-session") => FenceMode::PromptOnly,
                        _ => FenceMode::Skip,
                    };
                    *fence = Some((marker, width, mode));
                    return None;
                }
                _ => {}
            }
        }
    }
    match fence {
        Some((_, _, FenceMode::Skip)) => None,
        Some((_, _, FenceMode::PromptOnly)) if !trimmed.starts_with("$ ") => None,
        Some((_, _, mode)) => {
            // A here-document, continued line or unclosed quote/group can
            // make subsequent lines data instead of commands. Rather than
            // parse shell syntax, stop checking until this fence closes.
            // A directory change also invalidates the root manifest assumption.
            let first = trimmed
                .strip_prefix("$ ")
                .unwrap_or(trimmed)
                .split_whitespace()
                .next();
            if matches!(first, Some("cd" | "pushd" | "popd"))
                || (!trimmed.starts_with('#') && may_continue_on_next_line(trimmed))
            {
                *mode = FenceMode::Skip;
                None
            } else {
                Some(true)
            }
        }
        None => Some(false),
    }
}

fn may_continue_on_next_line(line: &str) -> bool {
    line.contains("<<")
        || line.trim_end().ends_with('\\')
        || ['\'', '"', '`']
            .iter()
            .any(|&quote| !line.matches(quote).count().is_multiple_of(2))
        || [('(', ')'), ('{', '}')]
            .iter()
            .any(|&(open, close)| line.matches(open).count() > line.matches(close).count())
}

/// A directory or manifest selector means the root manifest is no longer an
/// adequate source of truth. Skip rather than following another file.
fn changes_manifest(command: &str) -> bool {
    let (long, short) = if command.starts_with("task") {
        (&["--dir", "--taskfile"][..], &['d', 't'][..])
    } else {
        (&["--working-dir"][..], &['d'][..])
    };
    command.split_whitespace().any(|token| {
        let token = token.trim_matches(['\'', '"']);
        long.iter().any(|flag| {
            token == *flag
                || token
                    .strip_prefix(*flag)
                    .is_some_and(|rest| rest.starts_with('='))
        }) || token.strip_prefix('-').is_some_and(|rest| {
            !rest.starts_with('-') && rest.chars().next().is_some_and(|c| short.contains(&c))
        })
    })
}

/// Inspect the leading literal command in each explicitly marked example.
/// Do not interpret shell syntax or search later commands in a chain.
fn static_command_names<'a>(
    line: &'a str,
    in_fence: bool,
    re: &Regex,
    builtins: &[&str],
) -> Vec<&'a str> {
    let line = line.trim_start();
    let examples = if in_fence || line.starts_with("$ ") {
        vec![line]
    } else {
        inline_code_spans(line)
    };
    let mut seen = HashSet::new();
    examples.into_iter().filter_map(|example| {
        let command = example.trim_start();
        let command = command.strip_prefix("$ ").unwrap_or(command).trim_start();
        let cap = re.captures(command)?;
        let arg = cap.name("name")?;
        let name = arg.as_str();
        if name.starts_with('-') || is_placeholder(name) || matches!(name, "task" | "command" | "...")
            || (cap.name("explicit").is_none() && builtins.contains(&name))
            || changes_manifest(command)
            // A template, variable or wildcard may extend a captured prefix.
            || command[arg.end()..].chars().next().is_some_and(|c| !c.is_whitespace() && !matches!(c, ';' | '|' | '&'))
            || !seen.insert(name) {
            return None;
        }
        Some(name)
    }).collect()
}

/// Match equal-length runs of backticks, including double-backtick spans.
fn inline_code_spans(line: &str) -> Vec<&str> {
    let mut spans = Vec::new();
    let mut cursor = 0;
    let mut opener = None;
    while let Some(offset) = line[cursor..].find('`') {
        let start = cursor + offset;
        let count = line[start..].bytes().take_while(|b| *b == b'`').count();
        cursor = start + count;
        match opener {
            None => opener = Some((cursor, count)),
            Some((content_start, width)) if width == count => {
                spans.push(&line[content_start..start]);
                opener = None;
            }
            _ => {}
        }
    }
    spans
}

fn looks_like_command_invocation(line: &str, tool: &str, arg: &str) -> bool {
    let needle = format!("{tool} {arg}");
    let trimmed = line.trim_start();
    // Avoid matching English prose like "make sure" or "make changes" or "yarn is fast"
    if tool == "make" {
        const ENGLISH_WORDS: &[&str] = &[
            "sure",
            "changes",
            "it",
            "the",
            "a",
            "an",
            "this",
            "that",
            "use",
            "sense",
            "new",
            "all",
            "any",
            "your",
            "our",
            "them",
            "code",
            "files",
            "tests",
            "PRs",
            "commits",
            "requests",
            "calls",
            "decisions",
            "assumptions",
            "edits",
            "updates",
            "progress",
            "clear",
            "explicit",
            "minimal",
            "small",
            "atomic",
            "focused",
        ];
        if ENGLISH_WORDS.contains(&arg) {
            return false;
        }
    }
    trimmed.starts_with(&needle)
        || trimmed.starts_with(&format!("$ {needle}"))
        || line.contains(&format!("`{needle}"))
}

fn is_placeholder(token: &str) -> bool {
    let lower = token.to_ascii_lowercase();
    lower.contains("example")
        || lower == "script"
        || lower == "target"
        || lower == "name"
        || lower == "bin"
        || lower == "foo"
        || lower == "bar"
        || token.starts_with('<')
        || token.starts_with('$')
}

fn parse_package_json_scripts(root: &Path) -> Option<HashSet<String>> {
    let path = root.join("package.json");
    let raw = fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let mut set = HashSet::new();
    if let Some(obj) = val.get("scripts").and_then(|s| s.as_object()) {
        for k in obj.keys() {
            set.insert(k.clone());
        }
    }
    Some(set)
}

fn parse_taskfile_targets(root: &Path) -> Option<(HashSet<String>, &'static str)> {
    let manifest = ["Taskfile.yml", "Taskfile.yaml"]
        .into_iter()
        .find(|name| root.join(name).exists())?;
    let raw = fs::read_to_string(root.join(manifest)).ok()?;
    let val: serde_yaml::Value = serde_yaml::from_str(&raw).ok()?;
    let root = val.as_mapping()?;
    // Includes may supply or override names, and may themselves be dynamic.
    // Do not read those files or assert that an unlisted task is missing.
    if let Some(includes) = root.get("includes") {
        if !includes.is_null() && !includes.as_mapping().is_some_and(|m| m.is_empty()) {
            return None;
        }
    }
    let mut targets = HashSet::new();
    if let Some(tasks) = root.get("tasks") {
        for (name, task) in tasks.as_mapping()? {
            let name = name.as_str()?;
            if !literal_task_name(name) {
                return None;
            }
            targets.insert(name.to_string());
            if let Some(aliases) = task.get("aliases") {
                for alias in aliases.as_sequence()? {
                    let alias = alias.as_str()?;
                    if !literal_task_name(alias) {
                        return None;
                    }
                    targets.insert(alias.to_string());
                }
            }
        }
    }
    Some((targets, manifest))
}

fn literal_task_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '-'))
}

fn parse_composer_scripts(root: &Path) -> Option<(HashSet<String>, bool)> {
    let raw = fs::read_to_string(root.join("composer.json")).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let root = val.as_object()?;
    let scripts: HashSet<String> = match root.get("scripts") {
        Some(scripts) => scripts.as_object()?.keys().cloned().collect(),
        None => HashSet::new(),
    };
    // External packages and enabled plugins can supply direct Composer
    // commands that are not listed in this manifest. Check explicit script
    // invocations regardless, but only infer direct scripts in simple projects.
    let external_dependencies = ["require", "require-dev"].iter().any(|key| {
        root.get(*key).is_some_and(|v| {
            v.as_object()
                .is_none_or(|m| m.keys().any(|name| name.contains('/')))
        })
    });
    let plugins_enabled = root.get("type").and_then(serde_json::Value::as_str)
        == Some("composer-plugin")
        || root
            .get("config")
            .and_then(|config| config.get("allow-plugins"))
            .is_some_and(|plugins| {
                plugins.as_bool() == Some(true)
                    || plugins
                        .as_object()
                        .is_some_and(|m| m.values().any(|v| v.as_bool() == Some(true)))
            });
    let direct_ambiguous = scripts.is_empty() || external_dependencies || plugins_enabled;
    Some((scripts, direct_ambiguous))
}

fn parse_makefile_targets(root: &Path) -> Option<HashSet<String>> {
    let candidates = ["Makefile", "makefile", "GNUmakefile"];
    let path = candidates
        .iter()
        .map(|c| root.join(c))
        .find(|p| p.exists())?;
    let raw = fs::read_to_string(path).ok()?;
    let mut set = HashSet::new();
    for line in raw.lines() {
        if let Some(cap) = makefile_target_def_re().captures(line) {
            let target = &cap[1];
            if !target.starts_with('.') {
                set.insert(target.to_string());
            }
        }
    }
    Some(set)
}

fn parse_cargo_bins(root: &Path) -> Option<HashSet<String>> {
    let path = root.join("Cargo.toml");
    let raw = fs::read_to_string(&path).ok()?;
    let val: toml::Value = toml::from_str(&raw).ok()?;
    let mut set = HashSet::new();

    collect_cargo_manifest_bins(root, &val, &mut set);

    // Also scan workspace members if present
    if let Some(members) = val
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
    {
        for m in members {
            if let Some(member_str) = m.as_str() {
                let member_dir = root.join(member_str);
                let member_toml = member_dir.join("Cargo.toml");
                if let Ok(m_raw) = fs::read_to_string(&member_toml) {
                    if let Ok(m_val) = toml::from_str::<toml::Value>(&m_raw) {
                        collect_cargo_manifest_bins(&member_dir, &m_val, &mut set);
                    }
                }
            }
        }
    }

    Some(set)
}

fn collect_cargo_manifest_bins(dir: &Path, val: &toml::Value, out: &mut HashSet<String>) {
    if let Some(name) = val
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(|n| n.as_str())
    {
        if dir.join("src/main.rs").exists() || val.get("bin").is_none() {
            out.insert(name.to_string());
        }
    }

    if let Some(bins) = val.get("bin").and_then(|b| b.as_array()) {
        for bin in bins {
            if let Some(name) = bin.get("name").and_then(|n| n.as_str()) {
                out.insert(name.to_string());
            }
        }
    }

    // Auto-discovered src/bin/*.rs
    let bin_dir = dir.join("src/bin");
    if let Ok(entries) = fs::read_dir(bin_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    out.insert(stem.to_string());
                }
            } else if p.is_dir() && p.join("main.rs").exists() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    out.insert(name.to_string());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn taskfile_reads_only_top_level_tasks_and_literal_aliases() {
        for manifest in ["Taskfile.yml", "Taskfile.yaml"] {
            let dir = tempdir().unwrap();
            fs::write(
                dir.path().join(manifest),
                "version: '3'\nvars:\n  NOT_A_TASK: hi\ntasks:\n  build:\n    aliases: [compile]\n    cmds: [echo ready]\n  lint:fast: [echo lint]\n",
            )
            .unwrap();
            let (targets, filename) = parse_taskfile_targets(dir.path()).unwrap();
            assert_eq!(filename, manifest);
            assert_eq!(
                targets,
                HashSet::from(["build".into(), "compile".into(), "lint:fast".into()])
            );
        }
    }

    #[test]
    fn unknown_task_names_are_not_assumed_missing_with_includes_or_dynamic_names() {
        let dir = tempdir().unwrap();
        assert!(parse_taskfile_targets(dir.path()).is_none());
        let path = dir.path().join("Taskfile.yml");
        for contents in [
            "tasks: [",       // malformed
            "tasks: [build]", // not a mapping
            "includes: {other: ./other.yml}\ntasks: {build: {}}",
            "tasks: {'build-*': {}}",
            "tasks: {build: {aliases: ['{{.NAME}}']}}",
        ] {
            fs::write(&path, contents).unwrap();
            assert!(parse_taskfile_targets(dir.path()).is_none(), "{contents}");
        }
        fs::write(&path, "version: '3'\ntasks: {}\n").unwrap();
        assert!(parse_taskfile_targets(dir.path()).unwrap().0.is_empty());
    }

    #[test]
    fn composer_reads_only_script_keys() {
        let dir = tempdir().unwrap();
        assert!(parse_composer_scripts(dir.path()).is_none());
        let path = dir.path().join("composer.json");
        fs::write(&path, r#"{"scripts":{"lint:fast":"echo lint","build":["echo build"]},"extra":{"other":"ignored"}}"#).unwrap();
        assert_eq!(
            parse_composer_scripts(dir.path()).unwrap(),
            (HashSet::from(["lint:fast".into(), "build".into()]), false)
        );
        fs::write(&path, "{}").unwrap();
        assert!(parse_composer_scripts(dir.path()).unwrap().0.is_empty());
        fs::write(
            &path,
            r#"{"require":{"vendor/library":"*"},"scripts":{"build":"echo build"}}"#,
        )
        .unwrap();
        assert!(parse_composer_scripts(dir.path()).unwrap().1);
        fs::write(
            &path,
            r#"{"require":{"php":">=8.0","ext-json":"*"},"scripts":{"build":"echo build"}}"#,
        )
        .unwrap();
        assert!(!parse_composer_scripts(dir.path()).unwrap().1);
        fs::write(
            &path,
            r#"{"require-dev":{"vendor/tool":"*"},"scripts":{"build":"echo build"}}"#,
        )
        .unwrap();
        assert!(parse_composer_scripts(dir.path()).unwrap().1);
        fs::write(
            &path,
            r#"{"config":{"allow-plugins":{"vendor/plugin":true}},"scripts":{"build":"echo build"}}"#,
        )
        .unwrap();
        assert!(parse_composer_scripts(dir.path()).unwrap().1);
        for contents in ["{", "[]", r#"{"scripts":[]}"#] {
            fs::write(&path, contents).unwrap();
            assert!(parse_composer_scripts(dir.path()).is_none());
        }
    }

    #[test]
    fn task_and_composer_references_require_literal_command_context() {
        for (line, in_fence, expected) in [
            (
                "- Run `task lint:fast` and `task lint:fast`.",
                false,
                vec!["lint:fast"],
            ),
            ("task build", false, vec![]),
            ("$ task build extra", false, vec!["build"]),
            ("task build && task deploy", true, vec!["build"]),
            ("task should be completed tomorrow", false, vec![]),
            ("Finish the task before lunch.", false, vec![]),
            ("`task --list` `task <name>` `task task`", false, vec![]),
            (
                "`task build${SUFFIX}` `task build*` `task {{.NAME}}`",
                false,
                vec![],
            ),
            ("`echo task missing`", false, vec![]),
            (
                "Choose your method; task tracking is useful.",
                false,
                vec![],
            ),
            ("task management", false, vec![]),
            ("task planning", false, vec![]),
            ("Run ``task missing``.", false, vec!["missing"]),
            ("1. task missing", false, vec![]),
            ("# ignore examples; task missing", true, vec![]),
            (
                "$ task build # cleanup; task missing should not run",
                false,
                vec!["build"],
            ),
            ("`echo \"example; task missing now\"`", false, vec![]),
            ("`echo 'example | task missing now'`", false, vec![]),
            ("`echo $(example; task missing now)`", false, vec![]),
            ("`echo escaped\\; task missing`", false, vec![]),
            ("`echo done | task missing`", false, vec![]),
            (
                "`task build; task missing # task ignored`",
                false,
                vec!["build"],
            ),
        ] {
            assert_eq!(
                static_command_names(line, in_fence, task_target_re(), &[]),
                expected,
                "{line}"
            );
        }
        assert_eq!(
            static_command_names(
                "`composer run-script lint:fast` and `composer run lint:fast` and `composer build`",
                false,
                composer_script_re(),
                COMPOSER_BUILTINS
            ),
            vec!["lint:fast", "build"]
        );
        assert_eq!(
            static_command_names(
                "`composer update` and `composer run-script update` and `composer run install`",
                false,
                composer_script_re(),
                COMPOSER_BUILTINS
            ),
            vec!["update", "install"]
        );
        for line in [
            "`composer install --no-dev`",
            "`composer update`",
            "`composer test`",
            "`composer require foo`",
            "`composer dump-autoload`",
            "`composer validate`",
            "`composer run-script --list`",
            "`composer run ${SCRIPT}`",
            "`composer run-script build*`",
            "The composer creates music.",
            "Use lowercase in the heading; composer adds music.",
            "`echo \"example; composer missing now\"`",
        ] {
            assert!(
                static_command_names(line, false, composer_script_re(), COMPOSER_BUILTINS)
                    .is_empty(),
                "{line}"
            );
        }
        assert_eq!(
            static_command_names(
                "$ composer build # cleanup; composer missing",
                false,
                composer_script_re(),
                COMPOSER_BUILTINS
            ),
            vec!["build"]
        );
    }

    #[test]
    fn only_shell_fences_supply_command_context() {
        let mut fence = None;
        for (line, expected) in [
            ("```python", None),
            ("task should be checked", None),
            ("```", None),
            ("~~~text", None),
            ("composer makes music", None),
            ("~~~", None),
            ("```sh", None),
            ("task absent extra", Some(true)),
            ("```", None),
            ("Normal prose", Some(false)),
            ("````text", None),
            ("```", None),
            ("task should be checked", None),
            ("````", None),
            ("```", None),
            ("task absent", None),
            ("```", None),
            ("```console", None),
            ("task output", None),
            ("$ task actual-command", Some(true)),
            ("```", None),
            ("```shell-session", None),
            ("composer output", None),
            ("$ composer run actual-command", Some(true)),
            ("```", None),
        ] {
            assert_eq!(command_line_context(line, &mut fence), expected, "{line}");
        }
    }

    #[test]
    fn alternative_manifest_flags_are_not_checked_against_root() {
        for flag in [
            "--dir child",
            "--dir=child",
            "-d child",
            "-dchild",
            "-d=child",
            "--taskfile alt.yml",
            "--taskfile=alt.yml",
            "-t alt.yml",
            "-talt.yml",
            "-t=alt.yml",
        ] {
            let command = format!("`task absent {flag}`");
            assert!(
                static_command_names(&command, false, task_target_re(), &[]).is_empty(),
                "{command}"
            );
        }
        for flag in [
            "--working-dir child",
            "--working-dir=child",
            "-d child",
            "-dchild",
            "-d=child",
        ] {
            for form in [
                "composer absent",
                "composer run absent",
                "composer run-script absent",
            ] {
                let command = format!("`{form} {flag}`");
                assert!(
                    static_command_names(&command, false, composer_script_re(), COMPOSER_BUILTINS)
                        .is_empty(),
                    "{command}"
                );
            }
        }
        assert_eq!(
            static_command_names("`task absent --force`", false, task_target_re(), &[]),
            vec!["absent"]
        );
        assert_eq!(
            static_command_names(
                "`composer run absent --no-interaction`",
                false,
                composer_script_re(),
                COMPOSER_BUILTINS
            ),
            vec!["absent"]
        );
    }

    #[test]
    fn multiline_shell_examples_are_not_interpreted_after_an_ambiguous_line() {
        for opening in ["cat <<'EOF'", "echo '", "echo \"", "echo $(", "echo \\"] {
            let mut fence = None;
            assert_eq!(command_line_context("```sh", &mut fence), None);
            assert_eq!(command_line_context("task before", &mut fence), Some(true));
            assert_eq!(command_line_context(opening, &mut fence), None, "{opening}");
            assert_eq!(
                command_line_context("task text-not-command", &mut fence),
                None
            );
            assert_eq!(
                command_line_context("composer run text-not-command", &mut fence),
                None
            );
            assert_eq!(command_line_context("EOF", &mut fence), None);
            assert_eq!(command_line_context("```", &mut fence), None);
            assert_eq!(command_line_context("```bash", &mut fence), None);
            assert_eq!(command_line_context("task after", &mut fence), Some(true));
        }
    }
}
