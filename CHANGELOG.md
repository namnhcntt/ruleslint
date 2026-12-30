# Changelog

## v0.3.0 - 2026-12-30

### Added
- `ruleslint completions <bash|zsh|fish|powershell>`: prints a shell completion script to stdout (#6 by @Eljees, closes #1).
- `ruleslint fix` and `ruleslint fix --dry-run`: safe, deterministic `RL005` auto-fixes that remove hidden Unicode characters from `SKILL.md` files and scaffold missing frontmatter (#7, closes #3).

## v0.2.0 - 2026-12-23

### Added
- `RL007` `duplicate-rule-monorepo`: flags rules duplicated across instruction files, with the canonical location and estimated token overhead.
- Prebuilt release binaries for Linux (x86_64, arm64), macOS (Intel, Apple Silicon) and Windows (x86_64), with `SHA256SUMS.txt`.

### Changed
- The GitHub Action downloads the checksum-verified prebuilt binary when pinned to a `vX.Y.Z` tag on Linux and macOS, instead of compiling.
- Release binaries are stripped.

## v0.1.0 - 2026-12-21

### Added
- Initial release: `check`, `budget`, `audit` and `init` commands.
- Rules `RL001`–`RL006` with `text`, `json` and SARIF 2.1.0 output.
- Composite GitHub Action and pre-commit hook.
