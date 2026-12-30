//! `ruleslint fix`: safe, deterministic auto-fixes for RL005 findings.

use std::fs;

use crate::cli::FixArgs;
use crate::config::Config;
use crate::discovery::{discover_files, InstructionFile, InstructionKind};
use crate::rules::rl005_skill::{is_frontmatter_delimiter, is_suspicious_hidden_char};
use crate::{resolve_root, AppError};

const BOM: char = '\u{FEFF}';
const PLACEHOLDER_DESCRIPTION: &str = "TODO: describe what this skill does and when to use it";

struct Plan {
    content: String,
    /// Diff lines, already safe to print to a terminal.
    diff: Vec<String>,
    hidden_removed: usize,
    scaffolded: bool,
    /// Why missing frontmatter was left for the author to fix.
    skipped: Option<&'static str>,
}

pub fn run_fix(args: FixArgs) -> Result<i32, AppError> {
    let root = resolve_root(&args.path)?;
    let mut cfg = Config::load(&root, args.config.as_deref())?;
    cfg.add_ignored(args.ignore);

    let files = if cfg.is_rule_ignored("RL005") {
        Vec::new()
    } else {
        discover_files(&root, &cfg)?
    };

    let (mut changed, mut hidden, mut scaffolds) = (0, 0, 0);
    for file in files.iter().filter(|f| f.kind == InstructionKind::Skill) {
        let plan = plan_fix(file);
        if let Some(reason) = plan.skipped {
            println!("{}: skipped frontmatter: {reason}", file.rel_path);
        }
        if plan.content == file.content {
            continue;
        }

        if !args.dry_run {
            fs::write(&file.path, &plan.content)?;
        }
        changed += 1;
        hidden += plan.hidden_removed;
        scaffolds += usize::from(plan.scaffolded);

        let mut actions = Vec::new();
        if plan.hidden_removed > 0 {
            actions.push(format!(
                "remove {} hidden character(s)",
                plan.hidden_removed
            ));
        }
        if plan.scaffolded {
            actions.push("add YAML frontmatter".to_string());
        }
        println!("{}: {}", file.rel_path, actions.join(", "));
        if args.dry_run {
            for line in &plan.diff {
                println!("  {line}");
            }
        }
    }

    if changed == 0 {
        println!("No fixable RL005 issues found.");
    } else {
        let (verb, note) = if args.dry_run {
            ("Would fix", " No files were modified.")
        } else {
            ("Fixed", "")
        };
        println!(
            "{verb} {changed} file(s): {hidden} hidden character(s) removed, {scaffolds} frontmatter block(s) added.{note}"
        );
    }
    Ok(0)
}

fn plan_fix(file: &InstructionFile) -> Plan {
    let original = file.content.as_str();
    let stripped: String = original
        .char_indices()
        .filter(|&(offset, ch)| !is_suspicious_hidden_char(ch, offset == 0))
        .map(|(_, ch)| ch)
        .collect();
    let hidden_removed = original.chars().count() - stripped.chars().count();

    // Hidden characters never include line breaks, so lines stay aligned. A final
    // unterminated line can strip to nothing, hence the padding.
    let mut diff = Vec::new();
    let new_lines = stripped.lines().chain(std::iter::repeat(""));
    for (idx, (old, new)) in original.lines().zip(new_lines).enumerate() {
        if old != new {
            diff.push(format!("L{} - {}", idx + 1, printable(old)));
            diff.push(format!("L{} + {}", idx + 1, printable(new)));
        }
    }

    let (bom, body) = match stripped.strip_prefix(BOM) {
        Some(rest) => (&stripped[..BOM.len_utf8()], rest),
        None => ("", stripped.as_str()),
    };

    let mut scaffold = None;
    let mut skipped = None;
    if !body.lines().next().is_some_and(is_frontmatter_delimiter) {
        let first_text = body.lines().find(|line| !line.trim().is_empty());
        if first_text.is_some_and(|line| line.trim_start().starts_with("---")) {
            skipped = Some("a `---` line is present but not as a clean first line; fix manually");
        } else {
            scaffold = Some(frontmatter_lines(&skill_name(file)));
        }
    }

    let scaffolded = scaffold.is_some();
    let content = match scaffold {
        Some(lines) => {
            let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
            diff.extend(lines.iter().map(|line| format!("L1 + {}", printable(line))));
            let mut block = lines.join(eol) + eol;
            if !body.is_empty() && !body.starts_with(['\n', '\r']) {
                block.push_str(eol);
            }
            format!("{bom}{block}{body}")
        }
        None => stripped,
    };

    Plan {
        content,
        diff,
        hidden_removed,
        scaffolded,
        skipped,
    }
}

fn frontmatter_lines(name: &str) -> [String; 4] {
    // Quoted so names such as `123` or `true` stay YAML strings.
    [
        "---".to_string(),
        format!("name: \"{name}\""),
        format!("description: \"{PLACEHOLDER_DESCRIPTION}\""),
        "---".to_string(),
    ]
}

/// Lowercase, hyphen-separated form of the directory containing the skill.
fn skill_name(file: &InstructionFile) -> String {
    let dir = file
        .path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let name = dir
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if name.is_empty() {
        "skill".to_string()
    } else {
        name
    }
}

/// Make hidden and control characters visible instead of sending them to the terminal.
fn printable(line: &str) -> String {
    line.chars()
        .map(|ch| {
            if is_suspicious_hidden_char(ch, false) || (ch.is_control() && ch != '\t') {
                format!("<U+{:04X}>", ch as u32)
            } else {
                ch.to_string()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn skill(path: &str, content: &str) -> InstructionFile {
        InstructionFile {
            path: PathBuf::from(path),
            rel_path: path.to_string(),
            kind: InstructionKind::Skill,
            content: content.to_string(),
            bytes: content.len(),
            tokens: 0,
        }
    }

    #[test]
    fn skill_name_is_slugified_with_fallback() {
        assert_eq!(
            skill_name(&skill("/r/My  Skill_v2/SKILL.md", "")),
            "my-skill-v2"
        );
        assert_eq!(skill_name(&skill("/r/___/SKILL.md", "")), "skill");
    }

    #[test]
    fn printable_escapes_hidden_and_control_characters() {
        assert_eq!(printable("a\u{202E}\u{1b}\tb"), "a<U+202E><U+001B>\tb");
    }

    #[test]
    fn leading_bom_alone_is_not_a_change() {
        let content = "\u{FEFF}---\nname: a\ndescription: b\n---\n";
        let plan = plan_fix(&skill("/r/a/SKILL.md", content));
        assert_eq!(plan.content, content);
        assert_eq!(plan.hidden_removed, 0);
    }

    #[test]
    fn diff_includes_a_final_line_made_only_of_hidden_characters() {
        let content = "---\nname: a\ndescription: b\n---\nBody\n\u{200B}";
        let plan = plan_fix(&skill("/r/a/SKILL.md", content));
        assert!(plan.diff.contains(&"L6 - <U+200B>".to_string()));
    }
}
