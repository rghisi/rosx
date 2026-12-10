---
priority: normal
date: 2026-12-09
trigger: the next change to `.opencode/opencode.json` or a run of the orchestrator workflow under OpenCode V2
---

# `.opencode/opencode.json` sets `subagent_depth` at the top level

OpenCode V2 ignores a top-level `subagent_depth` and logs a warning. It reads `experimental.subagent_depth`. Under V2 the depth limit of the orchestrator workflow is therefore not applied.

Add `experimental.subagent_depth` next to the old key. Check that V1 ignores the new key without error before you remove the old one.

The same file holds two V1 keys that V2 still translates, so they need no change now: `compaction.preserve_recent_tokens` (V2: `compaction.keep.tokens`) and `default_agent`.

Source: the V2 "Migrate from V1" page, section "Accepted but unsupported fields".
