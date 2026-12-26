---
status: decided
date: 2026-12-23
revisit-when: the pinned build stops downloading, or a feature or fix from a newer build is needed
---

# PCSX-Redux is downloaded by the runner, pinned by URL and SHA-256

## Question

How do developers and CI get the emulator the `psx` port needs?

## Chosen

`psx-runner` downloads the official Linux x86_64 build, checks its SHA-256 and caches it under `target/tools/`, locally and in CI. `ROSX_PCSX_REDUX` points at another install. The maintainer approved this dependency on 2026-12-23.

## Alternatives

- A copy as a release asset of this repository: stable, but redistribution of GPL-2.0 software with its duties.
- Build from source: many submodules and a long build.

## Consequences

The build comes from a rolling development channel; if it is removed, the download fails until the pin moves.
