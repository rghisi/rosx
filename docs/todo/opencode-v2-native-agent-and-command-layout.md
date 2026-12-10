---
priority: low
date: 2026-12-09
trigger: OpenCode drops the V1 directories, or a change to any file under `.opencode/agent/` or `.opencode/command/`
---

# Move `.opencode/agent/` and `.opencode/command/` to the V2 layout

OpenCode V2 still reads both V1 directories. The preferred V2 directories are `.opencode/agents/` and `.opencode/commands/`. Moving a file keeps its path-derived ID.

Agent frontmatter uses the V1 `permission:` map. V2 translates it. The V2 form is an ordered `permissions:` list with the actions `shell`, `subagent` and `edit`. Convert the whole frontmatter of a file at once. A file that mixes both forms is read as V2 and its V1 fields are ignored with a warning.

Skills do not need this change. They live in `.claude/skills/`, which V2 and Claude Code both read.

Source: the V2 "Migrate from V1" page, sections "Agent files" and "Command files".
