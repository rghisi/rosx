---
status: decided
date: 2026-12-20
revisit-when: bindings need to outlive their group, or a binding is owned by more than one group
---

## Question
What does an IPC binding record as its owner, so a dead daemon's name can be released and the list can show a process id?

## Chosen
`owner: Option<GroupId>` on `IpcServerBinding`. `None` marks a kernel-hosted binding such as `KSTATSD`. Unbind runs from `GroupReleaser::release`, when the group's last member dies.

## Alternatives
`TaskHandle`: `remove_task` runs when a task terminates, so `TaskManager::get_group` returns `None` for a binder that exited before its siblings, and the name would stay bound or need a second join. Rejected. No owner: the name of a dead daemon stays bound forever, as today.

## Consequences
The list shows the same pid as `ps`. A thread that exits early does not release the name. The registry scan on group death is O(registry) at IF=0, pinned by a test with 1000 entries.
