---
status: decided
date: 2027-01-01
revisit-when: CI runs on the test image, or host and container verdicts disagree
---

# The Podman test environment is optional

## Question

Must local test runs use the container, and how are parallel tasks isolated?

## Chosen

Podman, rootless, as an option (`plans/podman-test-env.md`). Host runs keep working.

## Alternatives

- Require the container. Rejected: it adds a host tool to every task, and it is not yet proven.
- Docker. Rejected: it needs a root daemon.
- Network namespaces only. Rejected: they isolate the network but do not pin the tools.

## Consequences

Two environments exist until CI uses the image. A verdict should say which one ran.
