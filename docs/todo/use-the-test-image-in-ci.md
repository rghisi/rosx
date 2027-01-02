---
priority: normal
date: 2027-01-01
trigger: plans/podman-test-env.md is executed
---

# Use the test image in CI

A first job builds and pushes the image to `ghcr.io` when its tag is absent, and the build and test jobs run through `xtask/container/run.sh`. A PR from a fork cannot push, so it builds the image itself. Key the `target/` cache on the image tag. Move one job at a time.
