# Test runtime — implementation evidence log

Parent document: `plans/test-runtime.md`. Base: `main@784b367`. Running log of every milestone gate: what was run, what it printed, what it proved.

Host: Linux x86_64, 4 cores. Toolchain: rustc 1.101.0-nightly (0abfedbc7 2026-10-02).

The plan PR #272 was merged before the work finished. The execution continues on branch `plan-test-runtime-2`.

## Decisions taken

- PR #273 continues on `plan-test-runtime-2`; measurements from the old `28446c78` head are not used as evidence because a measurement is valid only for its commit.
- The psx runs use the existing pinned PCSX-Redux install at `/home/ghisi/tmp/opencode/psx-m0/appimage/squashfs-root` through `ROSX_PCSX_REDUX`; no emulator change is part of this plan. The review-authorized `apps/arp` polling-ready announcement is the sole product-code exception.
- The M0 audit was temporary and uncommitted. It wrote to `/home/ghisi/tmp/opencode/test-runtime-m0-wait.log` and was reverted before the milestone commit.
- Every `tcp_load` test is ignored in the default suite. M1 therefore also ran `the_file_route_is_byte_identical_to_the_host_elf --ignored` explicitly on both x86 ports to exercise the changed `boot_server`; no test's ignore status was changed.
- M2 keeps the public `ConsoleIo::run_command` signature and the existing output/key injector seams. Private `*_with_log` helpers let unit tests use isolated files and suppress expected stderr reports without changing process-global environment state; production wrappers read `ROSX_HARNESS_WAIT_LOG` and retain stderr reporting.
- The boot-media and harness invariants remain unchanged: release kernels still come through absolute `ROSX_KERNEL_ELF`, chain-boot media and console channels are untouched, and `xtask::run_tests` only adds per-port log setup and printing.
- Checklist section 7: M1 and M2 are host-side test tooling with no guest or x86_32 binary footprint. M1 measured the TCP behavior on both x86 ports; M2's old-order proof is x86_64, and the final cross-architecture verification remains V rather than being claimed here. The authorized ARP exception adds one boolean and one first-poll status print in the user-space `arp` app, with no kernel or protocol footprint; it is not a zero-cost app change.
- The ROM invariants remain unchanged: `pack_rom`, `write_disc`, the per-port rosters and `INITRD.BIN` lifecycle are untouched, and no kstats wire or consumer changed. Checklist section 6 is unaffected because the new wait log is a host diagnostic file, not a guest memory tier.
- M3 used temporary, environment-gated timestamps in `ConsoleIo` and `cd_rom_flow`; they were reverted before the fix. The fix changes only the background-pipeline test's wait boundary, not its assertions, guest code or wire contract.
- M4 uses the shell's documented `arp started` announcement and prompt as the initial injector barrier. Review follow-up for `5116876779` adds one `apps/arp` `arp watch polling` line after the first poll and makes the test wait for it; frame count, watch duration and assertion remain unchanged, and this is the explicitly authorized sole `apps/` exception. Intentional network stalls, lease expiry and settling delays remain.

- Network and shell invariants for the ARP follow-up: `ne2kd` remains the Ethernet authority and `ipd` the L3 authority; the diagnostic app only prints `arp watch polling` after its first `nic.poll()` returns, without changing frame routing, the RX subscription or background-job reaping. The test waits for that output, so no new resource, route or wire format is introduced.
- Checklist sections 1, 6 and 7 for the review follow-up: no lower-layer type or dependency is added, no guest memory tier or consumer is changed, and the create/release accounting is unchanged. The ARP exception costs one boolean and one first-poll status print in the user-space app; there is no kernel or protocol footprint and no zero-cost x86_32 claim.
- The ARP pre-commit gate `review-arp-final-precommit` printed `PASS review-arp-final-precommit exit=0 head=83a0459587e2 seconds=41 DIRTY-TREE`; its raw log is `target/suite-logs/review-arp-final-precommit.log`. The focused x86_64 run `review-arp-x86_64` printed `PASS review-arp-x86_64 exit=0 head=83a0459587e2 seconds=15 DIRTY-TREE`; its raw log is `target/suite-logs/review-arp-x86_64.log`. The focused x86_32 run `review-arp-x86_32` printed `PASS review-arp-x86_32 exit=0 head=83a0459587e2 seconds=12 DIRTY-TREE`; its raw log is `target/suite-logs/review-arp-x86_32.log`. Review follow-up for comment `5116876779` uses the maintainer-authorized `apps/arp` exception: the test waits for `arp watch polling` after the first poll before starting the unchanged ten-frame injector. The resulting committed head is `20ceceab`; the final verify is recorded below.

## Milestones

### M0 — pin the behaviour

Head: `209a96bc95b9c579a9328908c615e8a9b0991b50`. No source edit is part of M0; the temporary audit was reverted. The M0 evidence commit is `d4294574c51738d2de4cfc6b0e3445d1d4bd8764`, pushed to `plan-test-runtime-2`.

Commands and verdicts (each through `.claude/skills/xtask-verify/scripts/suite.sh --wait 3600`):

- `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-cabin/target/rosx/release/rosx cargo test --no-fail-fast -p tests-integration -- --test-threads=1 -Zunstable-options --report-time` — `PASS m0-x86_64-209a96b exit=0 head=209a96bc95b9 seconds=533 DIRTY-TREE`. The dirty flag was the temporary audit; the raw log is `target/suite-logs/m0-x86_64-209a96b.log`.
- `ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-cabin/target/rosx-psx/release/psx ROSX_PCSX_REDUX=/home/ghisi/tmp/opencode/psx-m0/appimage/squashfs-root cargo test --no-fail-fast -p tests-integration -- --test-threads=1 -Zunstable-options --report-time` — `PASS m0-psx-209a96b exit=0 head=209a96bc95b9 seconds=902 DIRTY-TREE`. The raw log is `target/suite-logs/m0-psx-209a96b.log`.

The temporary audit logged the current libtest thread name, command or key, attempt and budget/cap. The unit-test audit entries on both ports were the intentional retries for `a_dropped_keystroke_is_retried_until_the_echo_arrives` and `exhausting_the_attempts_panics_naming_the_character_and_the_count`. The x86_64 integration expired waits were:

| Test | Command | Budget |
|---|---|---:|
| `evhttpd_serves_concurrently_and_expires_a_silent_head` | `/bin/evhttpd 8080 /bin/cat &` | 60 s |
| `httpd_serves_the_root_the_file_and_a_404` | `/bin/httpd 8080 /bin/cat &` | 60 s |
| `tcp_listen_serves_the_forwarded_port_and_frees_it_again` | `tcp listen 8080` | 15 s |
| `tcp_crosses_slirp_to_the_host` | `tcp 10.0.2.2 <host-port> hello-tcpd` | 30 s |

These four cases are already assigned to M1. The psx integration audit had no expired command or acknowledged-key wait. The slow psx cases are assigned to M3; M0 found no additional case for M4. The complete audit files are `/home/ghisi/tmp/opencode/test-runtime-m0-x86_64-209a96b-wait.log` and `/home/ghisi/tmp/opencode/test-runtime-m0-psx-209a96b-wait.log`.

Per-case `report-time` values for the 75 integration cases on each port follow. A `0.000` value is a case that returned without booting on that port. The complete raw logs also contain the crate's unit-test times.

### x86_64 integration cases (75)

| Case | Seconds |
|---|---:|
| `arp_who_has_answers_through_slirp` | 2.795 |
| `arp_watch_decodes_injected_frame` | 16.794 |
| `atad_reports_the_boot_disk_identity_at_boot` | 1.859 |
| `ata_client_reads_the_mbr_through_atad` | 1.745 |
| `ata_write_roundtrips_on_the_scratch_slave` | 2.165 |
| `a_refresh_after_a_vendor_face_table_edit_recurates_the_namespace` | 3.015 |
| `boot_shell_and_exit_status_share_one_session` | 28.180 |
| `the_psx_boot_plan_boots_from_the_cd_rom` | 0.000 |
| `the_psx_disc_files_match_the_host_bytes` | 0.000 |
| `ctrl_c_cases_share_one_session` | 6.619 |
| `a_conf_file_runs_its_steps_and_nests_into_another_conf` | 1.929 |
| `a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues` | 1.818 |
| `a_conf_handoff_ends_init_before_the_plans_own_handoff` | 1.426 |
| `a_disk_without_an_init_cfg_logs_and_still_reaches_the_shell` | 1.453 |
| `a_disk_without_an_initrd_panics_naming_the_missing_rom` | 0.497 |
| `a_mounted_root_without_a_shell_falls_back_to_the_rom_shell` | 0.000 |
| `an_oversized_conf_is_refused_and_the_plan_continues` | 1.495 |
| `boot_disk_mounts_the_root_and_hands_off_the_disk_shell` | 0.000 |
| `the_built_boot_disk_boots_to_the_disk_shell` | 0.000 |
| `launching_a_corrupt_elf_fails_at_the_syscall_with_a_kernel_diagnostic` | 2.349 |
| `launching_a_text_file_reports_a_failed_launch_and_the_system_stays_up` | 2.306 |
| `a_corrupt_partition_table_exposes_the_whole_drive_for_rescue` | 5.582 |
| `fat_partition_mounts_by_autodetection_and_survives_reboot` | 9.990 |
| `an_unanswered_on_link_ping_reports_unreachable_without_other_traffic` | 6.131 |
| `injected_frames_are_answered_by_ipd` | 3.147 |
| `ip_ping_crosses_slirp` | 4.021 |
| `a2_the_payload_outlives_the_read_by_ipd` | 2.633 |
| `a3_five_idle_connections_keep_their_read_replies_freed` | 4.070 |
| `b1_two_writes_keep_the_first_echo_across_the_chunked_write` | 5.039 |
| `b1_write_after_a_timed_out_read_returns` | 4.419 |
| `b1b_close_drains_the_held_data_of_its_cancelled_read` | 8.629 |
| `b1b_unread_data_survives_a_later_write` | 8.466 |
| `b2_bench_completes_a_thousand_nowait_reads` | 2.303 |
| `b2_read_char_from_a_spawned_task_gets_its_key` | 1.956 |
| `b3_a_spawned_task_prints_into_the_pipe` | 2.315 |
| `b3_bench_completes_its_piped_lines` | 2.469 |
| `b4_two_tasks_writing_one_pipe_lose_nothing` | 3.185 |
| `ipcprobe_answers_help` | 2.229 |
| `bulk_data_transfer_echo_and_limits_roundtrip` | 2.112 |
| `ipc_listing_cases_share_one_session` | 5.309 |
| `ipc_tree_shows_ipd_linked_to_ne2kd` | 2.349 |
| `shell_ping_capability_data_roundtrip` | 2.292 |
| `shell_random_capability_ipc_roundtrip` | 3.367 |
| `shell_vfs_filesystem_roundtrip` | 2.889 |
| `parked_services_run_before_the_waking_burst_completes` | 3.261 |
| `the_mastered_iso_mounts_lists_and_reads_through_the_shell` | 5.011 |
| `load_run_kill_cycles_do_not_erode_used_memory` | 4.583 |
| `repeated_mem_runs_report_stable_used_bytes` | 2.479 |
| `an_unheld_pooled_range_acquires_on_x86` | 2.028 |
| `io_acquire_answers_with_the_platforms_true_refusal` | 1.989 |
| `the_pooled_range_held_by_a_driver_answers_busy_on_x86` | 2.020 |
| `the_twin_reports_its_tables_root_and_the_other_ports_skip` | 0.000 |
| `ne2k_cli_drives_the_stack_on_one_guest` | 5.302 |
| `ne2k_watch_receives_pushed_frame` | 2.543 |
| `slices_are_first_class_devices_on_a_partitioned_disk` | 10.587 |
| `pipes_cases_share_one_session` | 21.339 |
| `ps_listing_cases_share_one_session` | 2.932 |
| `the_returned_apps_launch_from_the_disc` | 0.000 |
| `init_mounts_a_ram_volume_and_unpacks_the_rom_recipe_into_it` | 3.034 |
| `rom_is_released_once_after_the_boot_plan` | 2.095 |
| `shell_background_cases_share_one_session` | 6.282 |
| `shell_single_shots_share_one_session` | 4.294 |
| `sync_probe_cases_share_one_session` | 4.238 |
| `evhttpd_serves_concurrently_and_expires_a_silent_head` | 71.047 |
| `httpd_serves_the_root_the_file_and_a_404` | 64.715 |
| `tcp_listen_serves_the_forwarded_port_and_frees_it_again` | 52.664 |
| `tcp_crosses_slirp_to_the_host` | 41.969 |
| `ted_creates_a_new_file_from_a_bare_name` | 2.647 |
| `ted_creates_saves_and_exits_with_clean_buffer` | 2.536 |
| `ted_quit_prompt_answers_no_then_yes` | 2.480 |
| `ted_quit_through_the_save_as_prompt_exits_after_saving` | 2.502 |
| `ted_save_as_names_an_untitled_buffer` | 2.668 |
| `ted_shrink_save_rewrites_the_shorter_file` | 2.659 |
| `register_format_and_carve_directories_on_the_hard_disk_volume` | 13.443 |
| `a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order` | 2.363 |

### psx integration cases (75)

| Case | Seconds |
|---|---:|
| `arp_who_has_answers_through_slirp` | 0.000 |
| `arp_watch_decodes_injected_frame` | 0.000 |
| `atad_reports_the_boot_disk_identity_at_boot` | 0.000 |
| `ata_client_reads_the_mbr_through_atad` | 0.000 |
| `ata_write_roundtrips_on_the_scratch_slave` | 0.000 |
| `a_refresh_after_a_vendor_face_table_edit_recurates_the_namespace` | 0.000 |
| `boot_shell_and_exit_status_share_one_session` | 70.242 |
| `the_psx_boot_plan_boots_from_the_cd_rom` | 8.755 |
| `the_psx_disc_files_match_the_host_bytes` | 98.419 |
| `ctrl_c_cases_share_one_session` | 23.700 |
| `a_conf_file_runs_its_steps_and_nests_into_another_conf` | 0.000 |
| `a_conf_file_with_malformed_lines_logs_each_line_and_the_plan_continues` | 0.000 |
| `a_conf_handoff_ends_init_before_the_plans_own_handoff` | 0.000 |
| `a_disk_without_an_init_cfg_logs_and_still_reaches_the_shell` | 0.000 |
| `a_disk_without_an_initrd_panics_naming_the_missing_rom` | 0.000 |
| `a_mounted_root_without_a_shell_falls_back_to_the_rom_shell` | 0.000 |
| `an_oversized_conf_is_refused_and_the_plan_continues` | 0.000 |
| `boot_disk_mounts_the_root_and_hands_off_the_disk_shell` | 0.000 |
| `the_built_boot_disk_boots_to_the_disk_shell` | 0.000 |
| `launching_a_corrupt_elf_fails_at_the_syscall_with_a_kernel_diagnostic` | 0.000 |
| `launching_a_text_file_reports_a_failed_launch_and_the_system_stays_up` | 0.000 |
| `a_corrupt_partition_table_exposes_the_whole_drive_for_rescue` | 0.000 |
| `fat_partition_mounts_by_autodetection_and_survives_reboot` | 0.000 |
| `an_unanswered_on_link_ping_reports_unreachable_without_other_traffic` | 0.000 |
| `injected_frames_are_answered_by_ipd` | 0.000 |
| `ip_ping_crosses_slirp` | 0.000 |
| `a2_the_payload_outlives_the_read_by_ipd` | 0.000 |
| `a3_five_idle_connections_keep_their_read_replies_freed` | 0.000 |
| `b1_two_writes_keep_the_first_echo_across_the_chunked_write` | 0.000 |
| `b1_write_after_a_timed_out_read_returns` | 0.000 |
| `b1b_close_drains_the_held_data_of_its_cancelled_read` | 0.000 |
| `b1b_unread_data_survives_a_later_write` | 0.000 |
| `b2_bench_completes_a_thousand_nowait_reads` | 0.000 |
| `b2_read_char_from_a_spawned_task_gets_its_key` | 0.000 |
| `b3_a_spawned_task_prints_into_the_pipe` | 0.000 |
| `b3_bench_completes_its_piped_lines` | 0.000 |
| `b4_two_tasks_writing_one_pipe_lose_nothing` | 0.000 |
| `ipcprobe_answers_help` | 0.000 |
| `bulk_data_transfer_echo_and_limits_roundtrip` | 8.698 |
| `ipc_listing_cases_share_one_session` | 21.317 |
| `ipc_tree_shows_ipd_linked_to_ne2kd` | 0.000 |
| `shell_ping_capability_data_roundtrip` | 8.860 |
| `shell_random_capability_ipc_roundtrip` | 8.045 |
| `shell_vfs_filesystem_roundtrip` | 8.229 |
| `parked_services_run_before_the_waking_burst_completes` | 0.000 |
| `the_mastered_iso_mounts_lists_and_reads_through_the_shell` | 0.000 |
| `load_run_kill_cycles_do_not_erode_used_memory` | 21.644 |
| `repeated_mem_runs_report_stable_used_bytes` | 0.000 |
| `an_unheld_pooled_range_acquires_on_x86` | 7.049 |
| `io_acquire_answers_with_the_platforms_true_refusal` | 7.010 |
| `the_pooled_range_held_by_a_driver_answers_busy_on_x86` | 7.045 |
| `the_twin_reports_its_tables_root_and_the_other_ports_skip` | 0.000 |
| `ne2k_cli_drives_the_stack_on_one_guest` | 0.000 |
| `ne2k_watch_receives_pushed_frame` | 0.000 |
| `slices_are_first_class_devices_on_a_partitioned_disk` | 0.000 |
| `pipes_cases_share_one_session` | 304.043 |
| `ps_listing_cases_share_one_session` | 15.641 |
| `the_returned_apps_launch_from_the_disc` | 204.853 |
| `init_mounts_a_ram_volume_and_unpacks_the_rom_recipe_into_it` | 0.000 |
| `rom_is_released_once_after_the_boot_plan` | 8.080 |
| `shell_background_cases_share_one_session` | 21.206 |
| `shell_single_shots_share_one_session` | 23.766 |
| `sync_probe_cases_share_one_session` | 10.674 |
| `evhttpd_serves_concurrently_and_expires_a_silent_head` | 0.000 |
| `httpd_serves_the_root_the_file_and_a_404` | 0.000 |
| `tcp_listen_serves_the_forwarded_port_and_frees_it_again` | 0.000 |
| `tcp_crosses_slirp_to_the_host` | 0.000 |
| `ted_creates_a_new_file_from_a_bare_name` | 0.000 |
| `ted_creates_saves_and_exits_with_clean_buffer` | 0.000 |
| `ted_quit_prompt_answers_no_then_yes` | 0.000 |
| `ted_quit_through_the_save_as_prompt_exits_after_saving` | 0.000 |
| `ted_save_as_names_an_untitled_buffer` | 0.000 |
| `ted_shrink_save_rewrites_the_shorter_file` | 0.000 |
| `register_format_and_carve_directories_on_the_hard_disk_volume` | 0.000 |
| `a_waitset_wakes_on_two_timers_and_an_ipc_future_in_completion_order` | 7.443 |

Gate: both suites passed on the recorded head, the impl log contains the times and audit list, and reverting the audit left no source change. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m0-check-209a96b cargo xtask check` printed `PASS m0-check-209a96b exit=0 head=209a96bc95b9 seconds=136 DIRTY-TREE`; its raw log ends with `==> check: all stages green` and `exit=0`. The dirty flag is this impl-log edit, not a source change. `new-unsafe.sh --block origin/main` reported `added 0, removed 0`, and `--check` found no unrecorded addition.

### M1 — configure IP before `tcpd` starts

Test head: `9fc1b242e77aa37d7e3c66deda12a543439a907f`, with the M1 edit uncommitted (`DIRTY-TREE`); the M1 code landed later in `68678eb492e4b2828f3940ef38647af29688c2a5`. Moved `start_tcpd` after the successful `ip config` command in both cases of `tests-integration/tests/tcp_http.rs`, and in `tcp_listen.rs`, `tcp_slirp.rs` and `tcp_load.rs`. Updated the `tcp_slirp` sentence in `docs/todo/tcpd-reads-ip-config-only-at-bind-time.md`. No assertion, product code or test ignore status changed. The M1 evidence commit is `68678eb492e4b2828f3940ef38647af29688c2a5`, pushed to `plan-test-runtime-2`.

Each command below ran through `.claude/skills/xtask-verify/scripts/suite.sh --wait 3600` with the recorded `ROSX_ARCH` and absolute `ROSX_KERNEL_ELF`:

- x86_64 active targets: `cargo test --no-fail-fast -p tests-integration --test tcp_http --test tcp_listen --test tcp_slirp --test tcp_load -- --test-threads=1 -Zunstable-options --report-time` — `PASS m1-tcp-x86_64-9fc1b242 exit=0 head=9fc1b242e77a seconds=65 DIRTY-TREE`; raw log `target/suite-logs/m1-tcp-x86_64-9fc1b242.log`.
- x86_64 explicit load case: `cargo test --no-fail-fast -p tests-integration --test tcp_load the_file_route_is_byte_identical_to_the_host_elf -- --test-threads=1 --ignored -Zunstable-options --report-time` — `PASS m1-tcp-load-x86_64-9fc1b242 exit=0 head=9fc1b242e77a seconds=4 DIRTY-TREE`; raw log `target/suite-logs/m1-tcp-load-x86_64-9fc1b242.log`.
- x86_32 active targets: the same active-target command with `ROSX_ARCH=x86_32` and `target/rosx-i486/release/rosx-x86_32` — `PASS m1-tcp-x86_32-9fc1b242 exit=0 head=9fc1b242e77a seconds=63 DIRTY-TREE`; raw log `target/suite-logs/m1-tcp-x86_32-9fc1b242.log`.
- x86_32 explicit load case: the same explicit-load command with `ROSX_ARCH=x86_32` and `target/rosx-i486/release/rosx-x86_32` — `PASS m1-tcp-load-x86_32-9fc1b242 exit=0 head=9fc1b242e77a seconds=5 DIRTY-TREE`; raw log `target/suite-logs/m1-tcp-load-x86_32-9fc1b242.log`.

The default active-target runs reported all seven `tcp_load` tests ignored; the separate explicit runs passed the file-route case and exercised `boot_server`.

| Case | x86_64 seconds | x86_32 seconds |
|---|---:|---:|
| `httpd_serves_the_root_the_file_and_a_404` | 4.010 | 4.330 |
| `evhttpd_serves_concurrently_and_expires_a_silent_head` | 11.172 | 10.509 |
| `tcp_listen_serves_the_forwarded_port_and_frees_it_again` | 37.438 | 37.234 |
| `tcp_crosses_slirp_to_the_host` | 11.315 | 11.089 |
| `the_file_route_is_byte_identical_to_the_host_elf` (`tcp_load`, explicit) | 4.108 | 4.186 |

The 32 s lease wait remains inside the `tcp_listen` time. This is a test-only ordering change: no kernel or app binary changed, so there is no x86_32 footprint or instruction cost; the measured runtime costs are the table above.

Gate: all four TCP files passed on x86_64 and x86_32 with their times recorded. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m1-check-9fc1b242 cargo xtask check` printed `PASS m1-check-9fc1b242 exit=0 head=9fc1b242e77a seconds=41 DIRTY-TREE`; its raw log ends with `==> check: all stages green` and `exit=0`. The dirty flag is the intended M1 edit set on `9fc1b242`, not a clean measurement of `68678eb4`. `new-unsafe.sh --block origin/main` reported `added 0, removed 0`, and `--check` found no unrecorded addition.

### M2 — report expired waits

Implemented `[harness] expired <seconds>s: <command or key>` in `tests-integration/src/console/io.rs` for both `run_command` and acknowledged key resend. The reporter writes directly to `std::io::stderr`, flushes it, and appends the same line to `ROSX_HARNESS_WAIT_LOG` when that variable is nonempty. `xtask/src/main.rs` now uses `target/harness-waits-<arch>.log`, empties it before each non-skipped port suite, passes it to Cargo, and prints and flushes its contents after the suite before checking the exit status. The public console API is unchanged and M2 itself changed no guest code; the later review-authorized ARP exception is separate. The M2 evidence commit is `0f033c6bda89d14b3818d5bbf4597561021e8088`, pushed to `plan-test-runtime-2`.

Unit tests added for an expired command budget (one line), a met command condition (no line), and an expired acknowledged key (one line). `cargo test -p tests-integration --lib` passed 128 tests; the passing output included direct `[harness] expired` lines, settling the libtest capture question. `cargo test -p xtask` passed 161 tests.

The required old-order proof used a temporary revert of only `tcp_slirp`'s M1 ordering, then `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-cabin/target/rosx/release/rosx bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 m2-old-order-final-x86_64 cargo xtask test`. It printed `PASS m2-old-order-final-x86_64 exit=0 head=522c93b8f1a1 seconds=432 DIRTY-TREE`; that run used `522c93b8` plus the uncommitted M2 edit set and the temporary `tcp_slirp` revert, while the M2 reporter landed later in `0f033c6b`. The raw log contains `test tcp_crosses_slirp_to_the_host ... [harness] expired 30s: tcp 10.0.2.2 40927 hello-tcpd` and, after `==> harness expired waits for x86_64:`, the same line from `target/harness-waits-x86_64.log`. The temporary `tcp_slirp` edit was reverted and is not part of this change. A deliberate failing suite was not run; the failure path is covered by the explicit print/flush before the status check, not by a claimed failure run.

No x86_32 or psx M2 suite was run. The x86_32 TCP behavior was measured in M1; cross-architecture merge evidence remains V. This host-only change has no x86_32 guest footprint or instruction cost.

Design-review answers: the M2 log matches the implementation and leaves the boot/ROM claims true; the new path types are standard host types, not a lower-layer abstraction; `run_tests` owns create/empty/print while `ConsoleIo` only appends, so no release route changed; each expired wait costs one formatted line and at most one append open/write, with no retained resource; nothing was added to `system` or `protocol/*`; M0/M1 numbers remain baselines rather than being replaced by the old-order proof; and the x86_32 cost is zero guest footprint or instructions, with host-only logging overhead.

Gate: both unit-test commands and the old-order suite passed, and the temporary revert is absent. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m2-check-522c93b8 cargo xtask check` printed `PASS m2-check-522c93b8 exit=0 head=522c93b8f1a1 seconds=51 DIRTY-TREE`; its raw log ends with `==> check: all stages green` and `exit=0`. The `522c93b8` gate was likewise a dirty-tree run with the uncommitted M2 edit set, not a clean measurement of `0f033c6b`. `new-unsafe.sh --block origin/main` reported `added 0, removed 0`, and `--check` found no unrecorded addition.

Review follow-up for comments `5116876762` and `5116876775`: the retry unit tests now call `send_key_acked_with_log` with `None` and `write_stderr = false`; the three new reporting tests use their temporary logs with stderr suppressed, while production wrappers pass `true` and preserve both output routes. `ROSX_HARNESS_WAIT_LOG=/home/ghisi/tmp/opencode/pr273-review-waits.log cargo test -p tests-integration --lib -- --test-threads=1 --nocapture` passed 128 tests, left the real wait log absent, and printed no `[harness] expired` line. `docs/architecture/boot-media-and-harness.md` now names the variable, the per-port `target/harness-waits-<arch>.log` file and the `[harness] expired` report. The pre-commit gate `review-m2-isolation` printed `PASS review-m2-isolation exit=0 head=5b3e80eb9e7d seconds=115 DIRTY-TREE`; its raw log is `target/suite-logs/review-m2-isolation.log`.

Review follow-up for comments `5116876768` and `5116876771`: the M1 and M2 entries now identify their dirty-tree runs and the later commits that contain the code under test; the M3 entry states the actual 300 s old worst case and 120 s new deadline. The historical runs remain measurements of the named commit plus uncommitted step edits, not clean-commit evidence; the clean committed-head measurements remain M3 `848020cc`, M4 `3b58a2df` and V `dd94117f`.

### M3 — measure and fix the slow psx tests

Test head: `27a37403afe9`. The first focused run, `m3-baseline-focused-27a37403`, failed in `cd_rom_flow` because the preceding `cargo xtask check` had replaced the host release ELFs with unstripped copies while `disc.iso` still carried stripped copies. This is the existing `docs/todo/psx-gate-rebuild-unstrips-release-elfs.md` trap, not a product regression. After `cargo xtask build psx`, the instrumented focused run `m3-step-audit-27a37403` passed with exit 0 in 617 s. Its raw log is `target/suite-logs/m3-step-audit-27a37403.log`; the temporary timestamps were then reverted.

The audit used `ROSX_SHARED_TIMING=1 ROSX_STEP_TIMING=1` and the same three test targets with `--test-threads=1 --nocapture -Zunstable-options --report-time`. It measured line input (including acknowledged echoes), key writes and acknowledgments separately, output waits, generic waits, and explicit host metadata/reads. “Guest-side wait/work” below is the output-wait remainder; it includes emulated execution and emulated CD I/O. PCSX accesses the ISO through `io_uring`, so the syscall traces did not provide per-read ISO timestamps. No guest or product timing claim is made from the incomplete traces. Explicit host reads are reported separately.

| Test / step | M0 seconds | Audit seconds | Input / key delivery | Output wait / guest-side wait | Host reads |
|---|---:|---:|---:|---:|---:|
| `pipes_cases_share_one_session` | 304.043 | 304.351 | 7.995 s line input; 0.024 s key writes; 7.806 s key acknowledgments | 224.075 s output waits; 71.499 s generic waits | none in the test body |
| `the_returned_apps_launch_from_the_disc` | 204.853 | 203.763 | 1.354 s line input; 0.000 s unacked lines | 201.856 s output waits | none in the test body |
| `the_psx_boot_plan_boots_from_the_cd_rom` | 8.755 | 9.247 | 0.262 s line input | 8.214 s output waits | 0.008 s metadata |
| `the_psx_disc_files_match_the_host_bytes` | 98.419 | 99.398 | 5.417 s line input across three batches | 93.360 s output waits | 0.030 s across 38 host ELF reads |

The three checksum batches took 37.636 s, 29.399 s and 21.132 s of output wait. In `psx_returned_apps`, `stress align` alone took 174.008 s of output wait; `bench yield` took 9.661 s and `fsbench` took 7.676 s. The alignment scenario intentionally performs 2,000 allocation and payload-verification operations, so this is guest work rather than an idle harness wait and the test remains unchanged. The repeated pipelines and checksum batches likewise remain intact.

The clear test/harness cause is in `a_background_pipeline_reports_finished_once`: the first `sleep` was followed by a 60.000 s wait for `cat | wc finished`, then a second `sleep` and a 1.014 s successful wait. The shell reaps background jobs only while processing another command, so the first wait cannot observe an announcement that has not yet been reaped. The first revision waited for the prompt after each of five `sleep` commands, but `m3-after-focused-1ac0de2f` failed because five 1 s sleeps did not give the background pipeline enough time to finish. The corrected revision uses a 120 s deadline, waits for the prompt after each `sleep`, and checks the accumulated output for the announcement. It preserves the exactly-one-announcement assertion, but the old five-turn loop allowed up to five times 60 s (300 s), whereas the corrected revision has a 120 s overall deadline; every wait is observable at a prompt boundary. The preliminary targeted run `m3-pipes-deadline-precommit-1ac0de2f` passed with exit 0 in 250 s on the dirty revision; its background body was 10.730 s, down from 66.059 s in the audit. The full after-fix suite measurement is recorded below.

Design-review answers: the test-only edit leaves the pipe wire contract, boot media, ROM rosters and all assertions unchanged; no lower-layer type or release route was added; the create/release loop has no new resource; nothing was added to `system` or `protocol/*`; M0 and the audit remain separate baselines rather than being replaced by the after measurement; and the x86_32 guest footprint and instruction cost are zero because only a PSX integration test changed. The host-side cost of the new wait is one output wait and one content scan per `sleep`, bounded by the 120 s deadline and the existing 60 s per-command budget.

After-fix full integration ran on committed head `848020ccee1474c758ef43d192ec59fd5a005151` with `ROSX_ARCH=psx ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-cabin/target/rosx-psx/release/psx ROSX_PCSX_REDUX=/home/ghisi/tmp/opencode/psx-m0/appimage/squashfs-root ROSX_SHARED_TIMING=1 bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 m3-full-after-848020cc cargo test --no-fail-fast -p tests-integration -- --test-threads=1 -Zunstable-options --report-time`. It printed `PASS m3-full-after-848020cc exit=0 head=848020ccee14 seconds=836`; the raw log is `target/suite-logs/m3-full-after-848020cc.log`.

| Test / suite | M0 seconds at `209a96bc` | After seconds at `848020cc` | Difference |
|---|---:|---:|---:|
| `pipes_cases_share_one_session` | 304.043 | 237.779 | -21.794% |
| `the_returned_apps_launch_from_the_disc` | 204.853 | 200.322 | -2.212% |
| `the_psx_disc_files_match_the_host_bytes` | 98.419 | 98.751 | +0.337% |
| `the_psx_boot_plan_boots_from_the_cd_rom` | 8.755 | 8.778 | +0.263% |
| Full PSX integration suite | 902 | 836 | -7.317% |

WARNING: threshold exceeded: `pipes_cases_share_one_session`, psx, -21.794% (limit 5%).
WARNING: threshold exceeded: full PSX integration suite, psx, -7.317% (limit 5%).

The full PSX integration gate passed on the committed head. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m3-check-final-848020cc cargo xtask check` printed `PASS m3-check-final-848020cc exit=0 head=848020ccee14 seconds=42`; its raw log ends with `==> check: all stages green` and `exit=0`. The evidence-only rerun `m3-check-evidence-848020cc` also printed `PASS m3-check-evidence-848020cc exit=0 head=848020ccee14 seconds=43`. The earlier pre-commit gate passed, and no `unsafe` lines were added or removed.

### M4 — remove the remaining blind waits

Committed test head: `3b58a2df44faa15b84eb65ca35a35f2ebe47d682`. The only code change is `tests-integration/tests/arp_watch.rs`: launch `arp watch 8 &`, wait for the shell's `arp started` announcement and the prompt, and only then start the host injector. The injector still sends the same ten frames at one-second intervals, the watch still runs for eight seconds, and the original frame assertion and transcript check remain. The five-second blind initial delay and its 500 ms polling loop are gone. No product, ABI, wire, assertion or test-ignore change was made.

The M0 x86_64 case time was 16.794 s at `209a96bc95b9c579a9328908c615e8a9b0991b50`. The final committed-head runs used the same targeted command with `ROSX_ARCH=x86_64 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-cabin/target/rosx/release/rosx` and suite names `m4-final-arp-x86_64-1` through `-3`; all printed `PASS ... exit=0 head=3b58a2df44fa`. Their case times and differences from M0 are:

| Run | Seconds | Difference from M0 |
|---|---:|---:|
| `m4-final-arp-x86_64-1` | 12.182 | -27.462% |
| `m4-final-arp-x86_64-2` | 12.118 | -27.843% |
| `m4-final-arp-x86_64-3` | 12.139 | -27.718% |
| Mean | 12.146 | -27.675% |

WARNING: threshold exceeded: `arp_watch_decodes_injected_frame` mean, x86_64, -27.675% (limit 5%).

The same three-run gate on x86_32 used `ROSX_ARCH=x86_32 ROSX_KERNEL_ELF=/home/ghisi/.local/share/opencode/worktree/854b47/stellar-cabin/target/rosx-i486/release/rosx-x86_32` and suite names `m4-final-arp-x86_32-1` through `-3`; all printed `PASS ... exit=0 head=3b58a2df44fa`. The case times were 12.174 s, 12.160 s and 12.009 s. There is no per-case x86_32 arp_watch baseline in M0, so no percentage improvement is claimed for that port. The x86_64-mmu repetition gate was not run separately; it remains covered by V rather than being claimed here.

The other fixed delays were reviewed and intentionally retained: the 32 s TCP lease is the behavior under test and is out of scope; the TCP hold-open and stall intervals exercise connection behavior; the early-server delay exercises a delayed reply; the conditional kstats delay is a settling path rather than a fixed startup wait; and the network retry backoffs are host retry policy. M0 found no additional expired command/key waits beyond the four TCP cases already fixed in M1, and M3's full PSX suite passed.

Design-review answers for the original M4: the shell invariant that background jobs are reaped at prompt boundaries is preserved; the original test waited for the documented `arp started` output rather than adding a product message; no lower-layer type, resource route, `system` or `protocol/*` item was added; the create/release loop has no new resource; M0 and the final measurements remain separate; and M4 itself had zero x86_32 guest footprint because only a host integration test changed. The later maintainer-authorized ARP app exception is accounted separately in the review follow-up. The original host cost was one background launch, one prompt wait and one completion wait instead of the former blind delay and polling loop.

Gate: all three final runs passed on each of x86_64 and x86_32 at the recorded head. `bash .claude/skills/xtask-verify/scripts/suite.sh --no-quiet m4-check-final-3b58a2df cargo xtask check` printed `PASS m4-check-final-3b58a2df exit=0 head=3b58a2df44fa seconds=40`; its raw log ends with `==> check: all stages green` and `exit=0`. The evidence-only rerun `m4-check-evidence-3b58a2df` also printed `PASS m4-check-evidence-3b58a2df exit=0 head=3b58a2df44fa seconds=40`. The pre-commit gate and the commit hook also passed, and `new-unsafe.sh` reported zero added or removed unsafe lines.

### M4 review follow-up — clean repetitions after the ARP app change

Comment `5118669036`: at clean head `deb7c46755d5cb28fbd2dd8338f1baaecfc41af7`, three sequential targeted runs on each x86 port all printed `PASS ... exit=0 head=deb7c46755d5` with no `DIRTY-TREE` flag. The per-case `report-time` values and suite elapsed times are:

| Port | Run | Suite verdict | Case seconds |
|---|---|---|---:|
| x86_64 | 1 | `review-m4-clean-x86_64-1`: PASS, 12 s | 12.306 |
| x86_64 | 2 | `review-m4-clean-x86_64-2`: PASS, 13 s | 12.145 |
| x86_64 | 3 | `review-m4-clean-x86_64-3`: PASS, 12 s | 12.249 |
| x86_32 | 1 | `review-m4-clean-x86_32-1`: PASS, 13 s | 12.337 |
| x86_32 | 2 | `review-m4-clean-x86_32-2`: PASS, 12 s | 12.165 |
| x86_32 | 3 | `review-m4-clean-x86_32-3`: PASS, 13 s | 12.208 |

The x86_64 mean is 12.233 s, -27.157% from the M0 16.794 s baseline. The x86_32 mean is 12.237 s; M0 has no per-case x86_32 ARP-watch baseline, so no percentage improvement is claimed for that port.

WARNING: threshold exceeded: `arp_watch_decodes_injected_frame` mean, x86_64, -27.157% (limit 5%).

The earlier `3b58a2df` table and its -27.675% result are historical measurements before the `20ceceab` app/test change, not the final repetitions for this change.

## V — merge evidence

PASS final-verify-20ceceab-final exit=0 head=20ceceabe229 seconds=2135

`bash .claude/skills/xtask-verify/scripts/suite.sh --wait 3600 final-verify-20ceceab-final cargo xtask verify` on clean head `20ceceabe22922834bc5d21dbcff6828e4692724` printed `PASS final-verify-20ceceab-final exit=0 head=20ceceabe229 seconds=2135`. The raw log is `target/suite-logs/final-verify-20ceceab-final.log`; it covers the gate, build and integration on every registered architecture and the boot-test, and ends with `==> verify: gate, build, integration on every arch, and boot-test all green` and `exit=0`. This is the current merge verdict for the review head, including the authorized ARP app change.

The earlier attempts are retained: `final-verify-20ceceab` was `NEVER-RAN` (exit 4, no start, a live QEMU process); `final-verify-20ceceab-retry` failed in `ted_edit` with exit 101 in 525 s, and its targeted rerun also failed with exit 101 in 99 s. The controlled `review-ted-quiet` run then passed all six `ted_edit` tests on `20ceceab` in 16 s. `final-verify-20ceceab-quiet` later failed in `ipc_bugs` on `riscv32` with exit 101 in 1399 s; `review-ipc-riscv32-quiet` passed all 12 tests on `20ceceab` in 6 s. Those targeted passes do not replace the full verify; the final pass above is the merge evidence.

Section-aware timing from the final log: summing the 57 x86_64 integration targets' `finished in` values gives 344.70 s (the other sums are x86_64-mmu 349.49 s, x86_32 346.06 s, riscv64 35.96 s, riscv32 36.75 s and psx 855.48 s). Thus the plan's x86_64 under-300-s target was **not met**. The M0/final per-file comparison leaves no additional expired command/key wait to fix; the remaining time is boot and guest work, intentional network delays and repeated workloads. No test was removed, skipped or loosened to force the target.

The earlier `final-verify-dd94117f` pass at `dd94117f` (2268 s, x86_64 sum 344.83 s) remains historical evidence for the pre-review head; it does not cover the ARP exception.

## Review follow-up — integration flake sightings

Comment `5118669039`: the earlier host-load correlation is not a proven cause; the cause of these intermittent failures is not known. The failed cases and output tails are now recorded in `docs/todo/ted-edit-keystroke-ack-flake.md` and `docs/todo/riscv-input-stall-flake.md`. CI run `53188785114` at `deb7c467` originally failed job `164709063153` (`Integration Tests (riscv32)`) in `ipcprobe_answers_help`; the original log showed a 15 s timeout at mark `3643` with tail `ipc`. The authorized job rerun `164743845056` passed, and the run finished with conclusion `success`. The local `review-ted-quiet` and `review-ipc-riscv32-quiet` passes remain targeted evidence, not proof of a cause or a substitute for the final full verify. The push-triggered CI run `53207012104` at `1fd27928` also finished with conclusion `success`, including RISC-V job `164766938607`; the final documentation-only evidence commit follows that run.

## Review-question answers for the follow-up

1. The reporter, harness, ARP and evidence claims were checked against the edited code; the historical dirty-tree qualifications and the 300 s to 120 s deadline correction are explicit.
2. No lower-layer type or dependency was added; the ARP change uses the existing `Ne2k::poll` and `println!` paths.
3. No create/release route changed, and no new owned resource was introduced; the watch retains its existing poll loop and tally.
4. The create-one/release-one accounting is unchanged; the ARP exception costs one boolean and one first-poll status print per watch invocation.
5. Nothing was added to `system` or `protocol/*`, and no maintainer approval for such a change was needed or sought.
6. The M1/M2 historical measurements are qualified as dirty-tree runs; the current V verdict is `final-verify-20ceceab-final` on clean head `20ceceab`, with the earlier failed attempts and targeted quiet-host reruns retained above.
7. The x86_32 cost is the user-space `arp` app's boolean and first-poll status output, with no kernel or protocol footprint and no zero-cost claim; the 486 ISA gate passed on the edited tree.

## Friction log

Format and cause classes: `.claude/skills/retro/references/friction-log.md`. One line per event: `<step> | <event> | <CAUSE-CLASS> | <cost>`.
M0 | the first m0-x86_64 wrapper could not write its output file because the root filesystem was full; no suite verdict was produced | ENV-TRAP | one abandoned run and one rerun
M0 | other sessions kept the host busy and the baseline waited for a quiet-host window | ENV-TRAP | one queued run before the passing baseline
M0 | PR #272 was merged before completion and the in-flight psx audit was stopped for the requested move to PR #273 | TASK | branch switch, artifact rebuild and a fresh M0 run
M1 | the x86_32 by-hand environment check found missing boot32 stage artifacts before the TCP runs | ENV-TRAP | one cargo xtask build x86_32
M1 | the tcp_load target had only ignored tests, so the plan's four-file gate needed two explicit file-route runs | PLAN-DEFECT | two extra targeted runs, one per x86 port
M2 | the first old-order proof preceded an explicit stdout-flush fix for redirected failing-suite output, so the proof was repeated on the final code | UNGUARDED | one additional 432 s suite run
M3 | the first focused suite hit the documented build-check-suite unstripped-ELF trap in cd_rom_flow | ENV-TRAP | one PSX rebuild and a repeated instrumented suite
M3 | the first PSX rebuild could not write output because the root filesystem was full | ENV-TRAP | cleared the harness output file and reran the build successfully
M3 | syscall tracing did not expose PCSX ISO reads because the emulator uses io_uring | UNGUARDED | three diagnostic traces; no per-read disc claim retained
M3 | the first prompt-only revision used five one-second sleeps and failed because the background pipeline needed about sixty seconds | UNGUARDED | one failed 555 s focused run and a corrected deadline loop
Review | other worktrees' QEMU activity coincided with a never-run verify and two full-verify failures; the cause is not established, and quiet targeted reruns passed before the final full verify | ENV-TRAP | four full-verify attempts (one never ran) and three targeted reruns
