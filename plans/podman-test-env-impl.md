# Podman test environment — implementation evidence log

Parent document: `plans/podman-test-env.md`. Base: `main@2134318`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

## Decisions taken

- Plan amendment `d3cb22cb` (2027-01-01): replaced the proposed slot locks and `--cpus` cap with a labelled running-container limit. The default is CPUs minus 1 (3 on this 4-core host), with `--limit` or `ROSX_TEST_CONTAINERS` as overrides; a short shared `flock` protects only the count/check/start sequence. `suite.sh` must detect the wrapper and skip its quiet-host wait itself. M2 now requires three concurrent worktree verifies, a fourth run to wait, and the `xtask/skill-smoke.sh` pin. No slot, `--slots`, or `--cpus` implementation has been added; the scratch M0 runner has none of them.
- Maintainer-approved concurrency revision: M0 containers A and B shared `rosx-m0-cargo-registry` and A failed while both unpacked `libc v0.2.189` (`.cargo-ok`, `File exists`). The wrapper design now gives every container separate run-owned Cargo registry and Git cache volumes and removes them on exit. This prioritizes concurrent suites over a shared writable cache; the scratch M0 runner uses the same per-run cache choice.
- Maintainer-approved PSX clarification: the first scratch PSX run injected `ROSX_QEMU_ACCEL=tcg` and the harness rejected it as a QEMU-only knob. TCG is now specified only for QEMU ports; PSX leaves both QEMU knobs unset. The scratch runner was corrected before the PSX2 retry.
- M0 scratch runs used per-run Podman networks because the default shared bridge delivered multicast frames to both containers; separate bridges isolated the probe. Scratch container runs used explicit `--no-quiet` because automatic wrapper detection and the container limit are M2 work; their timings are concurrency evidence, not solo benchmarks.
- Review answers: (1) the plan and implementation claims are matched to the scratch and production evidence below; the final image includes the `jq` needed by `skill-smoke`; (2) no lower-layer types or Rust dependencies were added, and the wrapper uses only host Podman/Git/shell tools; (3) the wrapper cleanup route removes its own container, two run-owned cache volumes and per-run network, while the admission and image locks are released on every exit; (4) one container plus two cache volumes and one network is O(1) work per run, and admission counting is O(running containers), bounded by the configured limit; (5) no `system` or `protocol/*` change was made; (6) M0/M1 measurements belong to their recorded heads, M2 runs are on the staged M2 tree at base HEAD `9e126471` and are not merge evidence, and V passed on committed code head `dce942cc` before its docs-only evidence commit; (7) there is no x86_32 kernel, instruction or footprint change, and the container gate still builds the x86_32 surfaces.
- M2 invariant: `run.sh` keeps host and container `target/` outputs separate, mounts the worktree at the same absolute path, mounts the shared Git common directory read-only, and gives every run a distinct network and Cargo/Git cache volumes. `suite.sh` skips the quiet-host wait only for the wrapper; host commands retain that check.
- M3 harness rule: `rerun-failed.sh --container` reads the host `target/suite-logs` but uses absolute artifacts under `target-container` and invokes `run.sh`; `by-hand-env.sh` accepts an optional absolute target root for that workflow. The default host path and host rerun behavior are unchanged. The M3 documentation names the host-only serialization rule and the container commands.
- Review round 6586968151: comment 5119711761 is fixed by classifying `cargo xtask verify` arguments, so `verify psx` and `verify all` omit both QEMU knobs; `test` and direct `cargo test` use the effective `ROSX_ARCH`, and `run` uses its explicit port argument. Recognized x86-only `boot-test` and `bench-ab` retain TCG. Unrecognized command forms fail closed and omit QEMU knobs rather than guessing whether they can reach PSX. Comment 5119711763 is fixed by using `podman ps` without `-a` for the startup label query, matching the running-only admission count. Comment 5119711769 is fixed by never passing host `ROSX_PCSX_REDUX`; the image retains `/opt/pcsx-redux`. Comment 5119711773 was answered by the maintainer: only Rust and PCSX-Redux are pinned; the Ubuntu packages and base image tag are not digest/version pinned. Comment 5119711777 is fixed by attributing wrapper detection to `suite.sh` in `SKILLS.md`.
- Review-round invariants and rules: `run.sh` must keep QEMU-only variables out of every PSX-capable invocation, including argument-selected `verify` ports and environment-prefixed commands; the admission lock must not be released until the new container is visible in the same running-only state used for the limit count; the image's pinned PCSX path must not be overridden by a host path. `SKILLS.md` has no architecture map entry and no architecture document applies by path. No kernel, `system`, `protocol/*`, dependency, ABI, wire-format, unsafe-count, or 486-floor change is made. The create/release loop remains O(1) per run plus O(running containers) for admission, bounded by the configured limit. No numbers in the plan or PR description change. The x86_32 cost is zero because this shell-tooling change does not touch the x86_32 kernel, instruction set, or footprint.
- Review round 6587538837: comment 5120197564 is fixed by collecting each host QEMU knob skipped by either PSX-safe or no-KVM filtering and printing one `container wrapper: dropping QEMU knobs: ...` line before starting the container. The unknown-command `--kvm timeout 900 cargo test` smoke case asserts that one line names both `ROSX_QEMU_ACCEL` and `ROSX_QEMU_ICOUNT` while both remain absent from the Podman arguments.

## Milestones

### M0 — pin the behaviour

No production source edit was made for the trial. The throwaway image and runner are under `/home/ghisi/tmp/opencode/podman-test-env-m0/`; the approved plan revisions are separate commits `d3cb22cb`, `12db2137`, `e82af823`, and `86691a1b`.

#### Gate evidence

- Host full x86_64 suite: `bash .claude/skills/xtask-verify/scripts/suite.sh m0-host-x86_64 env ROSX_QEMU_ACCEL=tcg cargo xtask test` — `PASS`, exit 0, head `baea77133995`, 692 seconds. This is the full-suite baseline, not the JSON comparison below.
- Concurrent containers, each with a separate target, network, and Cargo/Git cache volumes:
  `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-container-x86_64-a2 env M0_TARGET=/home/ghisi/tmp/opencode/podman-test-env-m0/target-container-a2 M0_CACHE_ID=a2 M0_NETWORK=rosx-m0-x86_64-a ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg bash /home/ghisi/tmp/opencode/podman-test-env-m0/run.sh cargo xtask test` — `PASS`, exit 0, head `e82af823`, 867 seconds.
  `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-container-x86_64-b2 env M0_TARGET=/home/ghisi/tmp/opencode/podman-test-env-m0/target-container-b2 M0_CACHE_ID=b2 M0_NETWORK=rosx-m0-x86_64-b ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg bash /home/ghisi/tmp/opencode/podman-test-env-m0/run.sh cargo xtask test` — `PASS`, exit 0, head `e82af823`, 871 seconds. A2 ran 18:29:43–18:44:10 and B2 ran 18:29:45–18:44:16, proving overlap. Both logs include passing `arp_watch`, `ne2k_watch`, `ip_inject`, `ip_arp_retry`, and `ipc_listing` cases.
- Quiet-host per-case runs, both on head `86691a1ba79b`: host `bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 m0-host-x86_64-json-time-2 env ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/quick-pixel/target/rosx/release/rosx cargo test -p tests-integration -- -Z unstable-options --report-time --format json --test-threads=1` — `PASS`, 520 seconds; container `bash .claude/skills/xtask-verify/scripts/suite.sh m0-container-x86_64-a2-json-time env M0_TARGET=/home/ghisi/tmp/opencode/podman-test-env-m0/target-container-a2 M0_CACHE_ID=a2 M0_NETWORK=rosx-m0-x86_64-a ROSX_ARCH=x86_64 ROSX_QEMU_ACCEL=tcg bash /home/ghisi/tmp/opencode/podman-test-env-m0/run.sh env ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/quick-pixel/target/rosx/release/rosx cargo test -p tests-integration -- -Z unstable-options --report-time --format json --test-threads=1` — `PASS`, 519 seconds. Overall difference: -0.19%; no threshold warning.
- PSX boot: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-container-psx-boot env M0_TARGET=/home/ghisi/tmp/opencode/podman-test-env-m0/target-container-psx2 M0_CACHE_ID=psx2 M0_NETWORK=rosx-m0-psx ROSX_ARCH=psx bash /home/ghisi/tmp/opencode/podman-test-env-m0/run.sh env ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/quick-pixel/target/rosx-psx/release/psx cargo test -p tests-integration --test cd_rom_flow -- --test-threads=1` — `PASS`, exit 0, head `86691a1b`, 110 seconds. Both `the_psx_boot_plan_boots_from_the_cd_rom` and `the_psx_disc_files_match_the_host_bytes` passed. The full PSX2 suite later failed `load_run_kill_cycles_do_not_erode_used_memory` with the documented 64 KiB transient in `docs/todo/psx-kstats-transient.md`; it is not claimed as a full-PSX pass.
- Rootless smoke: `podman run --rm --userns=keep-id ubuntu:26.04 id` printed `uid=1000(ubuntu) gid=1000(ubuntu) groups=1000(ubuntu)`. The final scratch image's PCSX `ldd` had no missing libraries.
- KVM check: `podman run --rm --userns=keep-id --device /dev/kvm ...` showed `/dev/kvm` as `nobody:nogroup` and failed read/write checks, including the tried group mappings. This host therefore does not establish KVM container support; no KVM success is claimed.
- Multicast probe: `/home/ghisi/tmp/opencode/podman-test-env-m0/mcast_trial.sh` delivered `from-a` to both containers on the default bridge. `/home/ghisi/tmp/opencode/podman-test-env-m0/mcast_trial_isolated.sh` delivered it only to A on separate bridges; B printed `TIMEOUT` and exited 1.

#### Per-case times

Both columns are from the quiet-host JSON runs on `86691a1ba79b`; `n/a` marks cases that do not run on x86_64. Differences are container relative to host.

| Case | Host seconds | Container seconds | Difference |
|---|---:|---:|---:|
| `a2_the_payload_outlives_the_read_by_ipd` | 2.687 | 2.589 | -3.65% |
| `a3_five_idle_connections_keep_their_read_replies_freed` | 2.335 | 2.247 | -3.80% |
| `a_conf_file_runs_its_steps_and_nests_into_another_conf` | 1.741 | 1.656 | -4.88% |
| `a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues` | 1.713 | 1.529 | -10.77% |
| `a_conf_handoff_ends_init_before_the_plans_own_handoff` | 1.497 | 1.419 | -5.23% |
| `a_corrupt_partition_table_exposes_the_whole_drive_for_rescue` | 4.810 | 4.830 | +0.42% |
| `a_disk_without_an_init_cfg_logs_and_still_reaches_the_shell` | 1.442 | 1.240 | -14.00% |
| `a_disk_without_an_initrd_panics_naming_the_missing_rom` | 0.484 | 0.464 | -4.00% |
| `a_mounted_root_without_a_shell_falls_back_to_the_rom_shell` | 0.000 | 0.000 | n/a (not run on x86_64) |
| `a_refresh_after_a_vendor_face_table_edit_recurates_the_namespace` | 3.010 | 3.130 | +3.98% |
| `a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order` | 2.351 | 2.118 | -9.91% |
| `an_oversized_conf_is_refused_and_the_plan_continues` | 1.443 | 1.428 | -1.07% |
| `an_unanswered_on_link_ping_reports_unreachable_without_other_traffic` | 6.114 | 6.138 | +0.40% |
| `an_unheld_pooled_range_acquires_on_x86` | 1.992 | 2.137 | +7.26% |
| `arp_watch_decodes_injected_frame` | 16.819 | 16.762 | -0.34% |
| `arp_who_has_answers_through_slirp` | 2.496 | 2.930 | +17.35% |
| `ata_client_reads_the_mbr_through_atad` | 2.029 | 1.948 | -4.00% |
| `ata_write_roundtrips_on_the_scratch_slave` | 2.112 | 2.080 | -1.48% |
| `atad_reports_the_boot_disk_identity_at_boot` | 1.832 | 1.788 | -2.43% |
| `b1_two_writes_keep_the_first_echo_across_the_chunked_write` | 4.942 | 4.913 | -0.59% |
| `b1_write_after_a_timed_out_read_returns` | 4.404 | 4.350 | -1.23% |
| `b1b_close_drains_the_held_data_of_its_cancelled_read` | 8.639 | 8.577 | -0.72% |
| `b1b_unread_data_survives_a_later_write` | 8.482 | 8.452 | -0.36% |
| `b2_bench_completes_a_thousand_nowait_reads` | 2.306 | 2.111 | -8.42% |
| `b2_read_char_from_a_spawned_task_gets_its_key` | 2.138 | 2.115 | -1.09% |
| `b3_a_spawned_task_prints_into_the_pipe` | 2.352 | 2.259 | -3.94% |
| `b3_bench_completes_its_piped_lines` | 2.505 | 2.431 | -2.95% |
| `b4_two_tasks_writing_one_pipe_lose_nothing` | 3.187 | 3.211 | +0.75% |
| `boot_disk_mounts_the_root_and_hands_off_the_disk_shell` | 0.000 | 0.000 | n/a (not run on x86_64) |
| `boot_shell_and_exit_status_share_one_session` | 27.556 | 27.681 | +0.45% |
| `bulk_data_transfer_echo_and_limits_roundtrip` | 2.348 | 2.243 | -4.44% |
| `ctrl_c_cases_share_one_session` | 6.678 | 6.564 | -1.71% |
| `evhttpd_serves_concurrently_and_expires_a_silent_head` | 71.109 | 71.860 | +1.06% |
| `fat_partition_mounts_by_autodetection_and_survives_reboot` | 9.294 | 8.991 | -3.26% |
| `httpd_serves_the_root_the_file_and_a_404` | 64.706 | 64.756 | +0.08% |
| `init_mounts_a_ram_volume_and_unpacks_the_rom_recipe_into_it` | 2.897 | 2.608 | -9.95% |
| `injected_frames_are_answered_by_ipd` | 3.220 | 3.084 | -4.23% |
| `io_acquire_answers_with_the_platforms_true_refusal` | 1.801 | 1.929 | +7.12% |
| `ip_ping_crosses_slirp` | 4.111 | 4.213 | +2.46% |
| `ipc_listing_cases_share_one_session` | 5.501 | 5.467 | -0.61% |
| `ipc_tree_shows_ipd_linked_to_ne2kd` | 2.353 | 2.324 | -1.25% |
| `ipcprobe_answers_help` | 2.212 | 2.208 | -0.20% |
| `launching_a_corrupt_elf_fails_at_the_syscall_with_a_kernel_diagnostic` | 2.343 | 2.329 | -0.64% |
| `launching_a_text_file_reports_a_failed_launch_and_the_system_stays_up` | 2.110 | 2.301 | +9.08% |
| `load_run_kill_cycles_do_not_erode_used_memory` | 4.547 | 4.413 | -2.95% |
| `ne2k_cli_drives_the_stack_on_one_guest` | 5.322 | 5.268 | -1.00% |
| `ne2k_watch_receives_pushed_frame` | 2.603 | 2.530 | -2.80% |
| `parked_services_run_before_the_waking_burst_completes` | 3.231 | 3.156 | -2.34% |
| `pipes_cases_share_one_session` | 21.498 | 21.351 | -0.68% |
| `ps_listing_cases_share_one_session` | 2.950 | 2.909 | -1.40% |
| `register_format_and_carve_directories_on_the_hard_disk_volume` | 13.585 | 13.023 | -4.14% |
| `repeated_mem_runs_report_stable_used_bytes` | 2.479 | 2.419 | -2.42% |
| `rom_is_released_once_after_the_boot_plan` | 2.086 | 2.070 | -0.74% |
| `shell_background_cases_share_one_session` | 6.165 | 6.123 | -0.68% |
| `shell_ping_capability_data_roundtrip` | 2.332 | 2.241 | -3.91% |
| `shell_random_capability_ipc_roundtrip` | 3.418 | 3.337 | -2.36% |
| `shell_single_shots_share_one_session` | 4.242 | 4.256 | +0.34% |
| `shell_vfs_filesystem_roundtrip` | 2.296 | 2.249 | -2.05% |
| `slices_are_first_class_devices_on_a_partitioned_disk` | 10.426 | 9.789 | -6.12% |
| `sync_probe_cases_share_one_session` | 4.267 | 4.207 | -1.41% |
| `tcp_crosses_slirp_to_the_host` | 41.903 | 41.666 | -0.57% |
| `tcp_listen_serves_the_forwarded_port_and_frees_it_again` | 52.587 | 52.409 | -0.34% |
| `ted_creates_a_new_file_from_a_bare_name` | 2.688 | 2.550 | -5.14% |
| `ted_creates_saves_and_exits_with_clean_buffer` | 2.557 | 2.435 | -4.77% |
| `ted_quit_prompt_answers_no_then_yes` | 2.484 | 2.411 | -2.95% |
| `ted_quit_through_the_save_as_prompt_exits_after_saving` | 2.528 | 2.254 | -10.86% |
| `ted_save_as_names_an_untitled_buffer` | 2.643 | 2.581 | -2.35% |
| `ted_shrink_save_rewrites_the_shorter_file` | 2.605 | 2.318 | -11.01% |
| `the_built_boot_disk_boots_to_the_disk_shell` | 0.000 | 0.000 | n/a (not run on x86_64) |
| `the_mastered_iso_mounts_lists_and_reads_through_the_shell` | 4.858 | 4.769 | -1.83% |
| `the_pooled_range_held_by_a_driver_answers_busy_on_x86` | 2.214 | 2.150 | -2.86% |
| `the_psx_boot_plan_boots_from_the_cd_rom` | 0.000 | 0.000 | n/a (not run on x86_64) |
| `the_psx_disc_files_match_the_host_bytes` | 0.000 | 0.000 | n/a (not run on x86_64) |
| `the_returned_apps_launch_from_the_disc` | 0.000 | 0.000 | n/a (not run on x86_64) |
| `the_twin_reports_its_tables_root_and_the_other_ports_skip` | 0.000 | 0.000 | n/a (not run on x86_64) |

WARNING: threshold exceeded: a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues, x86_64, -10.77% (limit 5%)
WARNING: threshold exceeded: a_conf_handoff_ends_init_before_the_plans_own_handoff, x86_64, -5.23% (limit 5%)
WARNING: threshold exceeded: a_disk_without_an_init_cfg_logs_and_still_reaches_the_shell, x86_64, -14.00% (limit 5%)
WARNING: threshold exceeded: a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order, x86_64, -9.91% (limit 5%)
WARNING: threshold exceeded: an_unheld_pooled_range_acquires_on_x86, x86_64, +7.26% (limit 5%)
WARNING: threshold exceeded: arp_who_has_answers_through_slirp, x86_64, +17.35% (limit 5%)
WARNING: threshold exceeded: b2_bench_completes_a_thousand_nowait_reads, x86_64, -8.42% (limit 5%)
WARNING: threshold exceeded: init_mounts_a_ram_volume_and_unpacks_the_rom_recipe_into_it, x86_64, -9.95% (limit 5%)
WARNING: threshold exceeded: io_acquire_answers_with_the_platforms_true_refusal, x86_64, +7.12% (limit 5%)
WARNING: threshold exceeded: launching_a_text_file_reports_a_failed_launch_and_the_system_stays_up, x86_64, +9.08% (limit 5%)
WARNING: threshold exceeded: slices_are_first_class_devices_on_a_partitioned_disk, x86_64, -6.12% (limit 5%)
WARNING: threshold exceeded: ted_creates_a_new_file_from_a_bare_name, x86_64, -5.14% (limit 5%)
WARNING: threshold exceeded: ted_quit_through_the_save_as_prompt_exits_after_saving, x86_64, -10.86% (limit 5%)
WARNING: threshold exceeded: ted_shrink_save_rewrites_the_shorter_file, x86_64, -11.01% (limit 5%)

The concurrent full-suite comparison used different heads and overlapping load: host `baea77133995` 692 s versus A2 `e82af823` 867 s (+25.29%) and B2 `e82af823` 871 s (+25.87%). WARNING: threshold exceeded: x86_64 full suite A2, x86_64, +25.29% (limit 5%). WARNING: threshold exceeded: x86_64 full suite B2, x86_64, +25.87% (limit 5%). These are concurrency measurements, not clean solo performance claims. Image size was verified in M1 and rechecked after M2's `jq` addition.

### M1 — add the pinned image

M0 commit: `ad8a04db27567efbab7367d3cbc3243763cc40a2`.

Added `xtask/container/Containerfile` and executable `xtask/container/build.sh`. The script reads the Rust channel/components from `rust-toolchain.toml` and the PCSX URL, SHA-256, and AppImage member from `arch/mips/psx-runner/src/lib.rs`; `build.sh --tag` prints the tag without building.

- Tag command: `bash xtask/container/build.sh --tag` — `rosx-test:99251a770369ba73b2a3481a176973c50d0d52ed3268b42748ddf487802cc92e`.
- Empty-store check: `CONTAINERS_STORAGE_CONF=/home/ghisi/tmp/opencode/podman-m1-overlay/storage.conf podman info --format '{{.Store.GraphDriverName}} {{.Store.ImageStore.Number}}'` — `overlay 0` before the build.
- Build command: `CONTAINERS_STORAGE_CONF=/home/ghisi/tmp/opencode/podman-m1-overlay/storage.conf /usr/bin/time -f 'elapsed=%e maxrss=%M' -o /home/ghisi/tmp/opencode/podman-m1-overlay/build.time bash xtask/container/build.sh` — exit 0, `elapsed=430.47`, image `b563f433e6f052427a7758a26df2fdef69238b08df313f85d4f7a19b6b4475f0`, size `3.09 GB` from `podman images` in that store. The earlier 1.5 GB estimate was low by 106.00%; WARNING: threshold exceeded: image size, x86_64, +106.00% (limit 5%).
- Image check: `CONTAINERS_STORAGE_CONF=/home/ghisi/tmp/opencode/podman-m1-overlay/storage.conf podman run --rm --userns=keep-id <tag> cargo --version` — `cargo 1.101.0-nightly (f3865b2a4 2026-09-29)`; `rustc --version` — `rustc 1.101.0-nightly (0abfedbc7 2026-10-02)`. The production PCSX executable and `ldd ... | grep 'not found'` check also passed.
- Changed-pin check: temporarily changing the PCSX SHA-256 changed the tag from `rosx-test:99251a770369ba73b2a3481a176973c50d0d52ed3268b42748ddf487802cc92e` to `rosx-test:acf441a773d830b73626427794b6a52913f9734cbbd2b40fb3194cf9f40e4bcb`; the original file was restored and the original tag confirmed.
- Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check cargo xtask check` — `PASS`, exit 0, head `ad8a04db`, 53 seconds; the dirty-tree note is the staged M1 files.

The M1 image evidence above is the pre-`jq` image. M2 added `jq` for the containerized `skill-smoke` gate; the final tag, empty-store build, size and pin check are recorded under M2 below.

### M2 — add the wrapper

M1 commit: `9e1264714807f8f824372408b1288c3de9591dd7`.

Added executable `xtask/container/run.sh`, updated `suite.sh` and `xtask/skill-smoke.sh`, and ignored `/target-container`. The image also needs `jq`: `cargo xtask check` runs `skill-smoke`, whose review fixtures use it. The wrapper uses per-run networks and Cargo/Git cache volumes, labelled containers, a shared admission lock, and cleanup of its own container and resources.

- Linked-worktree gate: from `/home/ghisi/tmp/opencode/podman-m2-concurrent.osAsvx/w1`, `bash .claude/skills/xtask-verify/scripts/suite.sh m2-linked-check bash xtask/container/run.sh cargo xtask check` — `PASS`, exit 0, head `9e126471`, 53 seconds. The dirty-tree note is the scratch worktree's applied M2 patch.
- Container gate: from the main worktree, `bash .claude/skills/xtask-verify/scripts/suite.sh m2-container-check-jq bash xtask/container/run.sh cargo xtask check` — `PASS`, exit 0, head `9e126471`, 371 seconds. The first `m2-container-check` failed because the image lacked `jq`; adding that package fixed the cause.
- Concurrent gate: `/home/ghisi/tmp/opencode/podman-test-env-m0/m2-concurrent-retry.sh` ran, in each of `w1`, `w2`, and `w3` under `/home/ghisi/tmp/opencode/podman-m2-concurrent.osAsvx`, `bash .claude/skills/xtask-verify/scripts/suite.sh m2-verify-retry-N bash xtask/container/run.sh cargo xtask verify`. The verdicts were `PASS m2-verify-retry-1 exit=0 head=9e126471 seconds=1167`, `PASS m2-verify-retry-2 exit=0 head=9e126471 seconds=1197`, and `PASS m2-verify-retry-3 exit=0 head=9e126471 seconds=1198`; all three started at `2027-01-01T22:44:02+00:00`, proving overlap. The orchestration recorded `initial_running=3` and `fourth_wait_message=1`.
- Fourth run: in `w4`, `bash .claude/skills/xtask-verify/scripts/suite.sh m2-fourth-retry bash xtask/container/run.sh sh -c 'echo fourth-retry-ran'` — `PASS`, exit 0, 1164 seconds. Its log contains `container limit reached: running=3 limit=3; waiting` followed by `fourth-retry-ran`.
- First concurrent attempt and reruns: the first attempt passed w1 in 1670 seconds but w2 failed `ata_write` after 665 seconds and w3 failed `fat_partition_flow` after 723 seconds. The one allowed targeted reruns passed in 12 and 16 seconds respectively on the same container-built kernels. The full retry above, rather than those targeted passes, is the M2 concurrent result. All M2 verdicts carry `DIRTY-TREE` because the scratch worktrees carry the uncommitted patch; they are milestone evidence, not merge evidence.
- Environment and cleanup checks: a PSX wrapper run printed `accel=unset icount=unset` even with both host knobs set; a non-PSX run without `--kvm` printed `accel=tcg`. After the retries, `podman ps -a --filter label=org.rosx.test=true` and the `rosx-test-*` volume/network listings were empty. `target-container` is ignored.
- Host checks: `bash xtask/skill-smoke.sh` passed. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-host-check-final cargo xtask check` — `PASS`, exit 0, head `9e126471`, 47 seconds. After the plan and evidence edits, the final staged gate `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-final-check cargo xtask check` — `PASS`, exit 0, head `9e126471`, 59 seconds.
- Final image: `bash xtask/container/build.sh --tag` prints `rosx-test:5c29f7c5e36d72b03721c56ff6431844ade68315ba1c7fca850e2742aebd1449`. With `CONTAINERS_STORAGE_CONF=/home/ghisi/tmp/opencode/podman-m2-empty/storage.conf`, `podman info` printed `overlay 0` before `bash xtask/container/build.sh`; the timed build exited 0 in `342.69` seconds and produced image `7dcc50dab3cc1fb8b627c146509010346f693a6804a5954fe2df2db17b915cce`, size `3.09 GB` from `podman images` in that empty store. `cargo --version` printed `cargo 1.101.0-nightly (f3865b2a4 2026-09-29)` and `rustc --version` printed `rustc 1.101.0-nightly (0abfedbc7 2026-10-02)`; the PCSX executable and missing-library check passed. The earlier 1.5 GB estimate was low by 106.00%; WARNING: threshold exceeded: image size, x86_64, +106.00% (limit 5%). A temporary PCSX SHA-256 edit changed the tag to `rosx-test:c4fd37b2e821b13cd6b19f13478f76ae84d428eeed33de838b6fc8d63962979f`; the original file was restored and the original tag confirmed.

### M3 — document and rerun through the wrapper

M2 commit: `4c02c27467f5a25e19659d6e1e1ee3168ca062e9`. After that commit and before M3 edits, `git status --short` was empty and `plan-podman-test-env` was pushed.

Added `rerun-failed.sh --container` and an optional absolute target-root argument to `by-hand-env.sh`. Updated `.claude/skills/xtask-verify/SKILL.md`, `.claude/skills/qemu-integration-debugging/SKILL.md`, `SKILLS.md`, `README.md`, and `AGENTS.md` with container commands, host-only serialization, per-run isolation, and the rerun workflow.

- Real rerun check: a preserved failed `ata_write` log was used as `m3-container-rerun-source`; the container artifacts were built with `bash xtask/container/run.sh cargo xtask build x86_64`. The first rerun attempt failed because that disposable fixture lacked user ELFs, so the artifacts were built and the command was repeated. `bash .claude/skills/xtask-verify/scripts/rerun-failed.sh m3-container-rerun-source --arch x86_64 --container` — `PASS`, exit 0, head `4c02c274`, 6 seconds; the command used `ROSX_KERNEL_ELF=<worktree>/target-container/rosx/release/rosx` through `run.sh`. The same script without `--container` also passed the host `ata_write` target in 4 seconds. The final container log and verdict are preserved under `/home/ghisi/tmp/opencode/podman-test-env-m0/m3-container-rerun.*`; these are tooling checks, not merge evidence.
- Skill smoke: `bash xtask/skill-smoke.sh` passed after the script changes.
- Gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check cargo xtask check` — `PASS`, exit 0, head `4c02c274`, 43 seconds; the dirty-tree note is the staged M3 changes.

## V — merge evidence

PASS verify-container exit=0 head=dce942cc0656 seconds=1366
- Suite `verify-container`, head `dce942cc065607b1165fd910c1e0c0583705a902`, clean tree: `bash .claude/skills/xtask-verify/scripts/suite.sh verify-container bash xtask/container/run.sh cargo xtask verify` — `PASS`, exit 0, 1366 seconds. The verdict and log name the scope `ran gate, x86_64, x86_64-mmu; left to CI: x86_32, riscv64, riscv32, psx, boot-test`.
- This is the merge evidence for the verified code head `dce942cc`. The V commit that records this verdict and marks the plan complete is docs-only; no code changes follow the verified head. M3 commit: `dce942cc065607b1165fd910c1e0c0583705a902`.

### Review round 6586968151

Code commit: `151d6c150c7be8679ee7935c9f04791c21ed1226`.

- Pre-commit gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-fix-precommit-check cargo xtask check` — `PASS review-fix-precommit-check exit=0 head=61ce82d85d4a seconds=51 DIRTY-TREE`. This is the staged review-tree check, not merge evidence.
- Clean-head gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-fix-head-check cargo xtask check` — `PASS review-fix-head-check exit=0 head=151d6c150c7b seconds=54`, clean tree. It includes `check-skills` and the expanded `skill-smoke` wrapper fixture. `bash xtask/skill-smoke.sh` and the scratch stub-Podman harness also passed on the same review tree before the commit.
- Final review-round container verify: `bash .claude/skills/xtask-verify/scripts/suite.sh review-fix-verify-container bash xtask/container/run.sh cargo xtask verify` — `PASS review-fix-verify-container exit=0 head=151d6c150c7b seconds=1127`, clean tree. Scope: `ran gate, x86_64, x86_64-mmu; left to CI: x86_32, riscv64, riscv32, psx, boot-test`.
- This evidence commit is docs-only: it records the verdict and clarifies that the Rust toolchain and PCSX-Redux are pinned, while QEMU, other apt packages and the base image tag are not version- or digest-pinned. The verified code head remains `151d6c15`.
- Design-review answers: the document claims match the reviewed code; no lower-layer types or dependencies were added; `run.sh` remains the owner of container and run-resource cleanup; create/release remains O(1) per run plus O(running containers) for admission, bounded by the configured limit; no `system` or `protocol/*` change was made; benchmark and image-size numbers remain attached to their recorded heads; and the x86_32 cost is zero because this shell-tooling and documentation change touches no x86_32 kernel, instruction or footprint.

### Review round 6587538837

Code commit: `9df4bcc77947edb8fb9484c1c30b46be4ed03b4c`.

- Pre-commit gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-note-precommit-check cargo xtask check` — `PASS review-note-precommit-check exit=0 head=adda0a60b7b5 seconds=53 DIRTY-TREE`; this was the staged tree, not merge evidence.
- Clean-head gate: `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet review-note-head-check cargo xtask check` — `PASS review-note-head-check exit=0 head=9df4bcc77947 seconds=52`, clean tree. It includes the new dropped-knob diagnostic regression case. `bash xtask/skill-smoke.sh` and the scratch stub-Podman harness also passed on the same review tree before the commit.
- Final review-note container verify: `bash .claude/skills/xtask-verify/scripts/suite.sh review-note-verify-container bash xtask/container/run.sh cargo xtask verify` — `PASS review-note-verify-container exit=0 head=9df4bcc77947 seconds=1120`, clean tree. Scope: `ran gate, x86_64, x86_64-mmu; left to CI: x86_32, riscv64, riscv32, psx, boot-test`.
- This evidence commit is docs-only and records the verdict for comment 5120197564. The verified code head remains `9df4bcc7`; no kernel, `system`, `protocol/*`, dependency, ABI, wire-format, unsafe-count, or 486-floor change is made, and the x86_32 cost remains zero.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | Podman was initially absent and passwordless sudo was unavailable | ENV-TRAP | host setup before trials
M0 | first scratch PCSX runtime check failed on root-only permissions and missing libraries | ENV-TRAP | image rebuilds and library fixes
M0 | scratch image apt install used obsolete libharfbuzz0 | ENV-TRAP | package renamed to libharfbuzz0b
M0 | first A/B shared Cargo registry run raced while unpacking libc | PLAN-DEFECT | approved per-run volumes and two full reruns
M0 | default Podman bridge multicast probe reached both containers | PLAN-DEFECT | per-run network redesign and probe
M0 | first PSX run injected ROSX_QEMU_ACCEL=tcg and was rejected | PLAN-DEFECT | approved PSX clarification and retry
M0 | full PSX2 suite hit the documented kstats transient after boot cases passed | TASK | targeted cd_rom_flow rerun; no full-PSX claim
M0 | first JSON timing command omitted --report-time | ENV-TRAP | one host rerun and stopped container attempt
M0 | first --report-time host wait expired while another xtask verify was live | ENV-TRAP | 1800 s wait plus one rerun
M0 | PSX2 launcher reported a pty timeout although the suite started | ENV-TRAP | verdict read from suite files
M0 | /dev/kvm was not readable or writable inside the keep-id container | ENV-TRAP | host-specific limitation recorded; no KVM claim
M0 | initial host baseline was restarted to pin ROSX_QEMU_ACCEL=tcg | ENV-TRAP | 23 s
M1 | first empty-store build exhausted the root filesystem | ENV-TRAP | removed plan-created scratch artifacts and retried
M1 | Rustup rejected space-separated components after one --component | ENV-TRAP | expanded repeated flags and rebuilt
M1 | VFS empty-store build exhausted temporary layer space | ENV-TRAP | switched the empty-store gate to overlay
M1 | initial scratch storage.conf keys were not recognized | ENV-TRAP | corrected [storage] and driver keys
M2 | first wrapper smoke assertion read the verdict output instead of the suite log | ENV-TRAP | corrected the assertion and reran smoke
M2 | scratch storage runroot could not enter the rootless network namespace | ENV-TRAP | used the normal rootless store and rebuilt the image
M2 | container gate found that the image lacked jq | UNGUARDED | added jq, rebuilt, and reran the full container gate
M2 | first three-way verify hit the catalogued contention-sensitive ata and FAT cases | ENV-TRAP | two targeted reruns plus one full concurrent retry
M2 | run.sh was initially committed without its executable mode | UNGUARDED | changed the mode to 100755 and amended before push
M3 | first disposable container rerun lacked user ELFs | ENV-TRAP | built x86_64 artifacts and reran the target
