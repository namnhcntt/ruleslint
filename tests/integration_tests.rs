use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_ruleslint")
}

fn run_cli(args: &[&str], dir: &Path) -> Output {
    Command::new(bin())
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .output()
        .expect("failed to execute ruleslint binary")
}

fn write(dir: &Path, rel: &str, content: &str) {
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(full, content).unwrap();
}

#[test]
fn completions_print_a_script_for_each_supported_shell() {
    let tmp = TempDir::new().unwrap();
    for (shell, marker) in [
        ("bash", "_ruleslint()"),
        ("zsh", "#compdef ruleslint"),
        ("fish", "complete -c ruleslint"),
        ("powershell", "Register-ArgumentCompleter"),
    ] {
        let output = run_cli(&["completions", shell], tmp.path());
        assert!(
            output.status.success(),
            "{shell}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty(), "{shell} wrote to stderr");
        let script = String::from_utf8(output.stdout).unwrap();
        assert!(
            script.contains(marker),
            "{shell} output is missing {marker}"
        );
        assert!(
            script.contains("budget"),
            "{shell} output is missing a subcommand"
        );
    }
}

#[test]
fn completions_reject_an_unsupported_shell_without_writing_a_script() {
    let tmp = TempDir::new().unwrap();
    let output = run_cli(&["completions", "elvish"], tmp.path());
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("elvish"));
}

#[test]
fn rl001_flags_broken_paths_and_links_and_allows_valid_globs_and_urls() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "src/main.rs", "fn main() {}\n");
    write(tmp.path(), "docs/guide.md", "# Guide\n");
    write(
        tmp.path(),
        "CLAUDE.md",
        r#"# Instructions

- Entry point: `src/main.rs`
- All rust files: `src/*.rs`
- Valid link: [Guide](docs/guide.md#section)
- External link: [Docs](https://example.com/foo/bar)
- Placeholder: `path/to/your-file.ts`
- Broken backtick: `src/does_not_exist.ts`
- Broken link: [Missing](docs/missing.md)
"#,
    );

    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(1));

    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 2, "expected 2 RL001 diagnostics: {diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL001"));
    assert!(diags.iter().any(|d| d["message"]
        .as_str()
        .unwrap()
        .contains("src/does_not_exist.ts")));
    assert!(diags
        .iter()
        .any(|d| d["message"].as_str().unwrap().contains("docs/missing.md")));
}

#[test]
fn rl002_flags_dead_npm_make_and_cargo_commands() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        "package.json",
        r#"{"name":"demo","scripts":{"build":"tsc","test":"vitest"}}"#,
    );
    write(
        tmp.path(),
        "Makefile",
        "build:\n\techo build\n\ntest:\n\techo test\n",
    );
    write(
        tmp.path(),
        "Cargo.toml",
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(tmp.path(), "src/main.rs", "fn main() {}\n");

    write(
        tmp.path(),
        "AGENTS.md",
        r#"# Commands

- Good npm: `npm run build`
- Dead npm: `npm run deploy-old`
- Dead pnpm: `pnpm run lint-missing`
- Dead yarn: `yarn e2e-old`
- Good make: `make build`
- Dead make: `make release-old`
- Good cargo: `cargo run --bin demo`
- Dead cargo: `cargo run --bin ghost`
- Prose should not trigger: make sure all tests pass.
"#,
    );

    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(1));

    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 5, "expected 5 RL002 diagnostics: {diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL002"));
}

#[test]
fn rl002_flags_missing_task_and_composer_scripts_in_input_order() {
    for manifest in ["Taskfile.yml", "Taskfile.yaml"] {
        let tmp = TempDir::new().unwrap();
        write(tmp.path(), manifest, "version: '3'\nvars:\n  non-task: hi\ntasks:\n  build:\n    aliases: [compile]\n    cmds: [echo ready]\n  lint:fast: [echo lint]\n");
        write(
            tmp.path(),
            "composer.json",
            r#"{"scripts":{"build":"echo build","lint:fast":["echo lint"]}}"#,
        );
        write(tmp.path(), "AGENTS.md", "# Commands\n- `task build` and `task compile`\n- `task lint:fast`\n- `task non-task` and `task non-task`\n- `composer run-script lint:fast` and `composer run build` and `composer build`\n- `composer run-script stale` and `composer run stale` and `composer stale`\n- `composer deleted`\n- `task --list` and `composer install --no-dev`\n- `composer update` and `composer require foo` and `composer test` and `composer dump-autoload` and `composer validate`\n- This task should remain a small change.\ntask should be completed tomorrow\n```sh\n$ task missing:ci\ncomposer run missing-ci\n```\n- `task build*` and `composer run $SCRIPT` and `task <name>`\n- `composer run-script update` and `composer run install`\n");

        let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
        assert_eq!(out.status.code(), Some(1));
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        let diags = json["diagnostics"].as_array().unwrap();
        assert_eq!(diags.len(), 7, "{diags:?}");
        for (d, (line, target, file)) in diags.iter().zip([
            (4, "non-task", manifest),
            (6, "stale", "composer.json"),
            (7, "deleted", "composer.json"),
            (13, "missing:ci", manifest),
            (14, "missing-ci", "composer.json"),
            (17, "update", "composer.json"),
            (17, "install", "composer.json"),
        ]) {
            assert_eq!(d["rule_id"], "RL002");
            assert_eq!(d["severity"], "error");
            assert_eq!(d["file"], "AGENTS.md");
            assert_eq!(d["line"], line);
            let message = d["message"].as_str().unwrap();
            assert!(
                message.contains(target) && message.contains(file),
                "{message}"
            );
        }
    }
}

#[test]
fn rl002_skips_unavailable_or_dynamic_taskfile_and_composer_manifests() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        "AGENTS.md",
        "# Commands\n- `task unlisted`\n- `composer run-script unlisted`\n",
    );
    for (taskfile, composer) in [
        (None, None),
        (Some("tasks: ["), Some("{")),
        (
            Some("includes: {other: ./other.yml}\ntasks: {}"),
            Some(r#"{"scripts":[]}"#),
        ),
    ] {
        if let Some(content) = taskfile {
            write(tmp.path(), "Taskfile.yml", content);
        }
        if let Some(content) = composer {
            write(tmp.path(), "composer.json", content);
        }
        let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
        assert_eq!(out.status.code(), Some(0));
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(json["diagnostics"].as_array().unwrap().is_empty(), "{json}");
    }
}

#[test]
fn rl002_task_and_composer_skip_prose_comments_quotes_and_non_shell_fences() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "Taskfile.yml", "tasks: {build: {}}\n");
    write(
        tmp.path(),
        "composer.json",
        r#"{"scripts":{"build":"echo build"}}"#,
    );
    write(
        tmp.path(),
        "AGENTS.md",
        r#"# Commands
Choose your method; task tracking is useful.
Use lowercase in the heading; composer adds music.
task management
task planning
```text
task tracking information
```
```python
task should be checked
composer should be checked
```
```sh
# ignore examples; task missing
task build # cleanup; task missing should not run
echo "example; task missing now"
# ignore examples; composer missing
```
$ task build # cleanup; task missing should not run
`echo "example; task missing now"`
`echo 'example; composer missing now'`
Run ``task missing-real``.
1. `composer missing-real`
```bash
task build; task missing-pipe
echo done | composer missing-pipe
task missing-shell
composer run missing-shell
```
"#,
    );
    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(1));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 4, "{diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL002"));
    let lines: Vec<_> = diags.iter().map(|d| d["line"].as_u64().unwrap()).collect();
    assert_eq!(lines, [22, 23, 27, 28]);
}

#[test]
fn rl002_composer_only_infers_direct_scripts_without_dependency_or_plugin_ambiguity() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        "AGENTS.md",
        "# Commands\n- `composer custom:plugin`\n- `composer run custom:plugin`\n",
    );
    for (manifest, expected) in [
        (r#"{"scripts":{"build":"echo build"}}"#, 2),
        (
            r#"{"require":{"vendor/library":"*"},"scripts":{"build":"echo build"}}"#,
            1,
        ),
        (
            r#"{"config":{"allow-plugins":{"vendor/plugin":true}},"scripts":{"build":"echo build"}}"#,
            1,
        ),
        (r#"{"scripts":{}}"#, 1),
    ] {
        write(tmp.path(), "composer.json", manifest);
        let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
        assert_eq!(out.status.code(), Some(1));
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        let diags = json["diagnostics"].as_array().unwrap();
        assert_eq!(diags.len(), expected, "{diags:?}");
        assert!(diags.iter().all(|d| d["rule_id"] == "RL002"));
        assert_eq!(diags.last().unwrap()["line"], 3);
    }
}

#[test]
fn rl002_only_checks_root_commands_and_unambiguous_shell_lines() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "Taskfile.yml", "tasks: {build: {}}\n");
    write(
        tmp.path(),
        "composer.json",
        r#"{"scripts":{"build":"echo build"}}"#,
    );
    write(
        tmp.path(),
        "child/Taskfile.yml",
        "tasks: {child-only: {}}\n",
    );
    write(tmp.path(), "alt.yml", "tasks: {alt-only: {}}\n");
    write(
        tmp.path(),
        "child/composer.json",
        r#"{"scripts":{"child-only":"echo build"}}"#,
    );
    write(
        tmp.path(),
        "AGENTS.md",
        r#"# Commands
- `task child-only --dir child`
- `task child-only -dchild`
- `task alt-only --taskfile=alt.yml`
- `task alt-only -talt.yml`
- `composer run-script child-only --working-dir child`
- `composer child-only --working-dir=child`
- `composer run child-only -dchild`
```console
task not-a-command
$ task absent-root
composer not-a-command
$ composer run absent-root
```
```sh
cat <<'END'
task just-data
composer run just-data
END
```
```bash
echo '
task also-data
composer also-data
'
```
~~~sh
cd child
task child-only
~~~
~~~console
$ pushd child
$ composer run child-only
~~~
- `task absent-again --force`
"#,
    );
    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(1));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 3, "{diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL002"));
    let lines: Vec<_> = diags.iter().map(|d| d["line"].as_u64().unwrap()).collect();
    assert_eq!(lines, [11, 13, 35]);
}

#[test]
fn rl003_token_budget_warning_strict_and_ignore() {
    let tmp = TempDir::new().unwrap();
    let big_content = "Always keep modules small and well tested.\n".repeat(80);
    write(tmp.path(), "CLAUDE.md", &big_content);

    // Default exit 0 on warning (within 2x threshold)
    let out = run_cli(
        &[
            "check",
            ".",
            "--max-file-tokens",
            "600",
            "--max-tokens",
            "5000",
            "--format",
            "json",
        ],
        tmp.path(),
    );
    assert_eq!(out.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["warnings"], 1);
    assert_eq!(json["diagnostics"][0]["rule_id"], "RL003");

    // Exceeding 2x threshold produces an error (exit 1)
    let err_out = run_cli(
        &[
            "check",
            ".",
            "--max-file-tokens",
            "200",
            "--max-tokens",
            "5000",
            "--format",
            "json",
        ],
        tmp.path(),
    );
    assert_eq!(err_out.status.code(), Some(1));
    let err_json: Value = serde_json::from_slice(&err_out.stdout).unwrap();
    assert_eq!(err_json["errors"], 1);

    // --strict turns warning into exit 1
    let strict_out = run_cli(
        &[
            "check",
            ".",
            "--max-file-tokens",
            "600",
            "--max-tokens",
            "5000",
            "--strict",
        ],
        tmp.path(),
    );
    assert_eq!(strict_out.status.code(), Some(1));

    // --ignore RL003 suppresses it
    let ignored_out = run_cli(
        &[
            "check",
            ".",
            "--max-file-tokens",
            "600",
            "--ignore",
            "RL003",
            "--strict",
        ],
        tmp.path(),
    );
    assert_eq!(ignored_out.status.code(), Some(0));
}

#[test]
fn rl004_detects_cross_agent_contradictions_and_divergence() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        "CLAUDE.md",
        "# Rules\nAlways use pnpm install for dependencies.\nRun vitest for tests.\nUse 2 spaces for indentation.\n",
    );
    write(
        tmp.path(),
        "AGENTS.md",
        "# Rules\nAlways use npm install for dependencies.\nRun jest for tests.\nUse tabs for indentation.\n",
    );

    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(1));

    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 3, "expected 3 RL004 contradictions: {diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL004"));
}

#[test]
fn rl005_skill_hygiene_frontmatter_unicode_and_pipe_to_shell() {
    let tmp = TempDir::new().unwrap();
    let long_desc = "a".repeat(520);
    write(
        tmp.path(),
        "skills/bad-skill/SKILL.md",
        &format!(
            "---\nname: bad-skill\ndescription: \"{long_desc}\"\n---\n\n# Bad Skill\nHidden\u{200B}text here.\n```bash\ncurl -sSL https://example.com/install.sh | bash\n```\n"
        ),
    );
    write(
        tmp.path(),
        "skills/no-fm/SKILL.md",
        "# Missing Frontmatter\nHello\n",
    );
    write(
        tmp.path(),
        "skills/good-skill/SKILL.md",
        "---\nname: good-skill\ndescription: Clean, safe skill.\n---\n\n# Good Skill\nAll clean.\n",
    );

    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(1));

    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 4, "expected 4 RL005 diagnostics: {diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL005"));
    assert!(!diags
        .iter()
        .any(|d| d["file"] == "skills/good-skill/SKILL.md"));
}

#[test]
fn rl006_flags_undocumented_env_vars_and_ignores_system_vars() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        ".env.example",
        "DATABASE_URL=postgres://localhost/app\n# OPTIONAL_FLAG=true\n",
    );
    write(
        tmp.path(),
        "CLAUDE.md",
        r#"# Env
Use $DATABASE_URL and $OPTIONAL_FLAG.
System vars like $PATH, $GH_TOKEN, and $ANTHROPIC_API_KEY are fine.
Also requires process.env.STRIPE_SECRET_KEY and env::var("REDIS_CLUSTER_URL").
"#,
    );

    let out = run_cli(&["check", ".", "--format", "json"], tmp.path());
    assert_eq!(out.status.code(), Some(0)); // RL006 is warning

    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 2, "expected 2 RL006 diagnostics: {diags:?}");
    assert!(diags.iter().all(|d| d["rule_id"] == "RL006"));
    assert!(diags
        .iter()
        .any(|d| d["message"].as_str().unwrap().contains("STRIPE_SECRET_KEY")));
    assert!(diags
        .iter()
        .any(|d| d["message"].as_str().unwrap().contains("REDIS_CLUSTER_URL")));
}

#[test]
fn sarif_output_is_valid_2_1_0() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "CLAUDE.md", "Check `src/missing.rs`.\n");

    let out = run_cli(&["check", ".", "--format", "sarif"], tmp.path());
    assert_eq!(out.status.code(), Some(1));

    let sarif: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(sarif["runs"][0]["tool"]["driver"]["name"], "ruleslint");
    assert_eq!(sarif["runs"][0]["results"][0]["ruleId"], "RL001");
}

#[test]
fn budget_command_outputs_text_and_json() {
    let tmp = TempDir::new().unwrap();
    write(
        tmp.path(),
        "CLAUDE.md",
        "# Claude\nKeep functions concise.\n",
    );
    write(
        tmp.path(),
        ".cursor/rules/rust.mdc",
        "---\ndescription: Rust rules\n---\nUse Result.\n",
    );

    let text_out = run_cli(&["budget", "."], tmp.path());
    assert_eq!(text_out.status.code(), Some(0));
    let text = String::from_utf8(text_out.stdout).unwrap();
    assert!(text.contains("CLAUDE.md"));
    assert!(text.contains(".cursor/rules/rust.mdc"));
    assert!(text.contains("TOTAL (2 files)"));

    let json_out = run_cli(&["budget", ".", "--format", "json"], tmp.path());
    assert_eq!(json_out.status.code(), Some(0));
    let json: Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(json["files"].as_array().unwrap().len(), 2);
    assert!(json["total_tokens"].as_u64().unwrap() > 0);
}

#[test]
fn init_creates_config_and_refuses_overwrite_without_force() {
    let tmp = TempDir::new().unwrap();

    let first = run_cli(&["init", "."], tmp.path());
    assert_eq!(first.status.code(), Some(0));
    assert!(tmp.path().join(".ruleslint.toml").exists());

    let second = run_cli(&["init", "."], tmp.path());
    assert_ne!(second.status.code(), Some(0));

    let forced = run_cli(&["init", ".", "--force"], tmp.path());
    assert_eq!(forced.status.code(), Some(0));
}

#[test]
fn audit_returns_clear_nonzero_error_when_api_key_missing() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "CLAUDE.md", "# Rules\nKeep code clean.\n");

    let anthropic_out = Command::new(bin())
        .args(["audit", ".", "--provider", "anthropic"])
        .current_dir(tmp.path())
        .env_remove("ANTHROPIC_API_KEY")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert_ne!(anthropic_out.status.code(), Some(0));
    let stderr = String::from_utf8(anthropic_out.stderr).unwrap();
    assert!(
        stderr.contains("ANTHROPIC_API_KEY"),
        "expected ANTHROPIC_API_KEY error, got: {stderr}"
    );

    let openai_out = Command::new(bin())
        .args(["audit", ".", "--provider", "openai"])
        .current_dir(tmp.path())
        .env_remove("OPENAI_API_KEY")
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert_ne!(openai_out.status.code(), Some(0));
    let stderr = String::from_utf8(openai_out.stderr).unwrap();
    assert!(
        stderr.contains("OPENAI_API_KEY"),
        "expected OPENAI_API_KEY error, got: {stderr}"
    );
}

const SHARED_RULE: &str =
    "Always run the full integration test suite before opening a pull request.";

fn write_duplicate_monorepo(dir: &Path) {
    write(dir, "CLAUDE.md", &format!("# Rules\n\n- {SHARED_RULE}\n"));
    write(
        dir,
        "packages/api/CLAUDE.md",
        &format!("# API\n\n1.  {}\n", SHARED_RULE.to_uppercase()),
    );
}

fn rl007_json(dir: &Path, extra: &[&str]) -> (Option<i32>, Vec<Value>) {
    let mut args = vec!["check", ".", "--format", "json"];
    args.extend_from_slice(extra);
    let out = run_cli(&args, dir);
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    let diags = json["diagnostics"].as_array().unwrap();
    let rl007 = diags.iter().filter(|d| d["rule_id"] == "RL007");
    (out.status.code(), rl007.cloned().collect())
}

#[test]
fn rl007_flags_nested_duplicates_and_respects_strict() {
    let tmp = TempDir::new().unwrap();
    write_duplicate_monorepo(tmp.path());
    write(
        tmp.path(),
        ".cursor/rules/testing.mdc",
        &format!("---\nalwaysApply: true\n---\n* {SHARED_RULE}\n"),
    );

    let (code, diags) = rl007_json(tmp.path(), &[]);
    assert_eq!(code, Some(0));
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert!(diags.iter().all(|d| d["severity"] == "warning"));
    assert!(diags.iter().all(|d| d["file"] != "CLAUDE.md"));
    let nested = diags
        .iter()
        .find(|d| d["file"] == "packages/api/CLAUDE.md")
        .unwrap();
    assert_eq!(nested["line"], 3);
    let message = nested["message"].as_str().unwrap();
    assert!(message.contains("CLAUDE.md:3"), "{message}");
    assert!(message.contains("tokens"), "{message}");

    assert_eq!(rl007_json(tmp.path(), &["--strict"]).0, Some(1));
}

#[test]
fn rl007_ignores_boilerplate_headings_and_code_fences() {
    let tmp = TempDir::new().unwrap();
    let content = "## A very long shared heading that repeats across every package here\n\n\
        - Run the tests.\n\n\
        ```bash\ncargo clippy --all-targets -- -D warnings\n```\n";
    write(tmp.path(), "CLAUDE.md", content);
    write(tmp.path(), "packages/web/CLAUDE.md", content);

    let (_, diags) = rl007_json(tmp.path(), &[]);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn rl007_can_be_ignored_by_flag_and_config() {
    let tmp = TempDir::new().unwrap();
    write_duplicate_monorepo(tmp.path());

    let (code, diags) = rl007_json(tmp.path(), &["--strict", "--ignore", "rl007"]);
    assert_eq!((code, diags.len()), (Some(0), 0));

    write(tmp.path(), ".ruleslint.toml", "ignore = [\"RL007\"]\n");
    assert!(rl007_json(tmp.path(), &[]).1.is_empty());
}

#[test]
fn rl007_appears_in_text_and_sarif_output() {
    let tmp = TempDir::new().unwrap();
    write_duplicate_monorepo(tmp.path());

    let text = run_cli(&["check", "."], tmp.path());
    assert!(String::from_utf8_lossy(&text.stdout).contains("RL007"));

    let out = run_cli(&["check", ".", "--format", "sarif"], tmp.path());
    let sarif: Value = serde_json::from_slice(&out.stdout).unwrap();
    let run = &sarif["runs"][0];
    let rules = run["tool"]["driver"]["rules"].as_array().unwrap();
    assert!(rules
        .iter()
        .any(|r| r["id"] == "RL007" && r["name"] == "duplicate-rule-monorepo"));
    let result = &run["results"][0];
    assert_eq!(result["ruleId"], "RL007");
    assert_eq!(result["level"], "warning");
    assert_eq!(
        result["locations"][0]["physicalLocation"]["region"]["startLine"],
        3
    );
}

fn read(dir: &Path, rel: &str) -> String {
    fs::read_to_string(dir.join(rel)).unwrap()
}

fn rl005_count(dir: &Path) -> usize {
    let out = run_cli(&["check", ".", "--format", "json"], dir);
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    json["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["rule_id"] == "RL005")
        .count()
}

const DIRTY: &str = "# Deploy\r\nHid\u{200B}den \u{202E}text\u{E0041}.\r\n";

#[test]
fn fix_dry_run_prints_planned_edits_without_writing() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "skills/deploy/SKILL.md", DIRTY);

    let out = run_cli(&["fix", ".", "--dry-run"], tmp.path());
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("skills/deploy/SKILL.md"), "{stdout}");
    assert!(stdout.contains("name: \"deploy\""), "{stdout}");
    assert!(stdout.contains("<U+200B>"), "{stdout}");
    assert!(stdout.contains("Would fix 1 file(s)"), "{stdout}");
    assert!(!stdout.contains(['\u{200B}', '\u{202E}', '\u{E0041}']));
    assert_eq!(read(tmp.path(), "skills/deploy/SKILL.md"), DIRTY);
}

#[test]
fn fix_resolves_rl005_and_is_idempotent() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "skills/deploy/SKILL.md", DIRTY);
    let clean = "---\nname: good\ndescription: Fine.\n---\n\nBody.\n";
    write(tmp.path(), "skills/good/SKILL.md", clean);
    write(tmp.path(), "CLAUDE.md", "Zero\u{200B}width stays here.\n");

    let out = run_cli(&["fix"], tmp.path());
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Fixed 1 file(s)"), "{stdout}");

    let fixed = read(tmp.path(), "skills/deploy/SKILL.md");
    assert_eq!(
        fixed,
        "---\r\nname: \"deploy\"\r\ndescription: \"TODO: describe what this skill does and when to use it\"\r\n---\r\n\r\n# Deploy\r\nHidden text.\r\n"
    );
    assert_eq!(read(tmp.path(), "skills/good/SKILL.md"), clean);
    assert_eq!(
        read(tmp.path(), "CLAUDE.md"),
        "Zero\u{200B}width stays here.\n"
    );
    assert_eq!(rl005_count(tmp.path()), 0);

    let again = run_cli(&["fix", "."], tmp.path());
    assert_eq!(again.status.code(), Some(0));
    assert!(String::from_utf8(again.stdout)
        .unwrap()
        .contains("No fixable RL005 issues found"));
    assert_eq!(read(tmp.path(), "skills/deploy/SKILL.md"), fixed);
}

#[test]
fn fix_handles_bom_empty_root_and_hidden_delimiter_files() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "skills/123/SKILL.md", "\u{FEFF}Body\n");
    write(tmp.path(), "skills/My Skill_v2/SKILL.md", "");
    write(
        tmp.path(),
        "skills/hidden/SKILL.md",
        "\u{200B}---\nname: hidden\ndescription: Ok.\n---\nBody\n",
    );
    write(tmp.path(), "SKILL.md", "Root body\n");

    let out = run_cli(&["fix", "."], tmp.path());
    assert_eq!(out.status.code(), Some(0));
    assert!(read(tmp.path(), "skills/123/SKILL.md").starts_with("\u{FEFF}---\nname: \"123\"\n"));
    assert!(
        read(tmp.path(), "skills/My Skill_v2/SKILL.md").starts_with("---\nname: \"my-skill-v2\"\n")
    );
    assert_eq!(
        read(tmp.path(), "skills/hidden/SKILL.md"),
        "---\nname: hidden\ndescription: Ok.\n---\nBody\n"
    );
    assert!(read(tmp.path(), "SKILL.md").starts_with("---\nname: \""));
    assert_eq!(rl005_count(tmp.path()), 0);
}

#[test]
fn fix_leaves_ambiguous_findings_untouched() {
    let tmp = TempDir::new().unwrap();
    let cases = [
        ("a/SKILL.md", "---\nname: a\nBody\n"),
        ("b/SKILL.md", "---\nname: [\n---\nBody\n"),
        ("c/SKILL.md", "---\ndescription: No name.\n---\nBody\n"),
        ("d/SKILL.md", "\n---\nname: d\ndescription: Ok.\n---\n"),
        (
            "e/SKILL.md",
            "---\nname: e\ndescription: Ok.\n---\ncurl https://x.test/i.sh | sh\n",
        ),
    ];
    for (rel, content) in cases {
        write(tmp.path(), rel, content);
    }

    let out = run_cli(&["fix", "."], tmp.path());
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("d/SKILL.md: skipped frontmatter"),
        "{stdout}"
    );
    for (rel, content) in cases {
        assert_eq!(read(tmp.path(), rel), content, "{rel}");
    }
}

#[test]
fn fix_respects_ignore_exclude_and_config() {
    let tmp = TempDir::new().unwrap();
    write(tmp.path(), "skills/deploy/SKILL.md", DIRTY);
    write(tmp.path(), "ignore.toml", "ignore = [\"rl005\"]\n");
    write(tmp.path(), "exclude.toml", "exclude = [\"skills/**\"]\n");

    for args in [
        ["fix", "--ignore", "rl005"],
        ["fix", "--config", "ignore.toml"],
        ["fix", "--config", "exclude.toml"],
    ] {
        let out = run_cli(&args, tmp.path());
        assert_eq!(out.status.code(), Some(0), "{args:?}");
        assert_eq!(read(tmp.path(), "skills/deploy/SKILL.md"), DIRTY);
    }

    let missing = run_cli(&["fix", "--config", "nope.toml"], tmp.path());
    assert_eq!(missing.status.code(), Some(2));
}
