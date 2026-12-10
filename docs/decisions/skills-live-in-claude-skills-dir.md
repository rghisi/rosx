---
status: decided
date: 2026-12-09
revisit-when: OpenCode stops discovering `.claude/skills`, or Claude Code is no longer used
---

## Question
Where do the agent skills of this repository live, so that both OpenCode and Claude Code read them?

## Chosen
Skills live in `.claude/skills/<name>/SKILL.md`, with their scripts and references beside the file.

- Claude Code reads `.claude/skills/`.
- OpenCode V2 reads `.claude/skills/` as a project compatibility path. It ranks that path below `.opencode/skills/`. A second copy of a skill under `.opencode/skills/` overrides this one by ID.
- OpenCode V2 takes the skill ID from the directory path. The frontmatter `name` is a display label. The name in each skill equals its directory name.
- `.gitignore` ignores `.claude/*` and tracks only `.claude/skills/`. Other files in `.claude/`, such as local settings, stay ignored.
- Skill text names no harness tool, model or permission key. Scripts use paths relative to the repository root.
- `AGENTS.md` lists each skill with both invocation forms: `/<name>` in Claude Code and `@<name>` in OpenCode. OpenCode custom commands are not used for skills.

## Alternatives
- Keep skills in `.opencode/skills/` and link `.claude/skills` to it. A link breaks on Windows checkouts and in some tools.
- Keep a copy in each directory. The two copies drift, and the OpenCode copy wins in V2.
- Add `.opencode/commands/<name>.md` wrappers. The `@<name>` mention loads a skill in V2 without them, so each wrapper is one more file that can drift.

## Consequences
`retro` moved from `.opencode/skills/retro/` to `.claude/skills/retro/`, and sixteen plan files now name the new path. The Claude Stop hook in `.claude/settings.json` that `AGENTS.md` mentions stays untracked, because `.gitignore` still ignores that file.
