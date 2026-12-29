# Blood callers by commit

This pass covers all 261 commits after 8702f62ee through 2a39ec9dc.
For a change to a shipped path, the tables give one caller and the function it
reaches in that revision of the tree. Names omit the leading `ftll.`.
The commit identifies the change, even if a later edit moved the call.

I compared the changed function names in the Git patches with the two Mac
development builds at 2a39ec9dc. I followed direct ARM64 calls and tail branches from
the CLI and desktop entry points, excluding scene entry points. I also checked
the registered HTTP handler, AppKit selectors and SQLite progress callback
in source. A direct call shows a route into the function. It cannot establish
that a given branch, setting, timer or error path actually runs. The
[caller audit](BLOOD-CALLER-AUDIT.md) records separate runtime checks.

The scan matched 1,873 distinct names from changed function headers and
patch context to the current source, including a Rust example inside a
string. Of these, 1,843 had paths from program or callback entry points.
I checked the other 30 separately. This scan covers named functions, with
no guarantee of finding every edit inside a layer, closure or generated body.

## What looked disconnected

| Names outside the live paths | What runs instead |
| --- | --- |
| Construct `run_with_pages`, `Listener.listen_pages` | CLI startup uses `run_with_fleet` and `listen_fleet`, which also provide diagnostics and fleet state. |
| `Subjects.publish`, `Subjects.run_job` | The Construct loop calls `schedule_events` and `schedule_jobs`. Event batches advance durable cursors. Jobs use the registered conditions in `cli/subjects.blood` and handlers in `cli/handlers.blood`. Repositories reach `poll_linked` through `repos.serve`. |
| `Export.run`, `vaults.handle`, `mcp.serve` | CLI startup runs the OTLP sender, the loadout service calls `vaults.handle_at` with the configured host, and satellite tool workers call `mcp.connection` on accepted sockets. |
| `Approval.push`, `gh_view` | Publication separates receipt, review and send so the host can recheck ownership. GitHub review uses `repos.pulls` and `worktree.review_source` through the Construct. Rust also reserves the local GitHub adapter for tests. |
| `worktree.monitor`, `Monitor.poll`, `Monitor.close`, `status_worker` | Satellite startup calls `start_git_lane`. Its shared directory watcher sends changes to the scheduler, which queues Git samples for subscribed threads. |
| `Reconnect.run`, `Reconnect.machine`, `satellite.accept_client` | The client has its own reconnect loop. Satellite relay uses `next_delay` and drives the link directly. The shared host calls `legacy_goodbye` from `read_peer`. |
| Desktop profile main, load_sidebar and burst, Autopilot smoke main and refused | Separate measurement and smoke executables. |
| UI area_fixture, area_scene, git_area_scene, hill_message, hill_patch, hill_scene, linked_scene and reference_scene | Snapshot entry points and their data builders. The apparent `ui.push` is Rust sample text in `thread_samples.blood`. |

I also checked message producers. No desktop action sends `PromptJob.Prune`.
The prompt worker prunes at startup. The terminal's send, clipboard, link and
title events come from the terminal library. HTTP framing variants come
from the HTTP library.

## Outside the runtime tables

- Rehearsal, comparison or build tooling (26)  d8eb25e5c, adb9525ad, 41efb84dd, 241b2ff45, 894cda9d7, 0fdab7cc4, 12721647b, ad0ae5ec4, 5d276d831, e43b9f2cb, 520ffe493, 4a5901e67, 94c1f8203, 147f52c8e, 698df3cd7, 2ca8fc8f6, eb369d504, 717d7e69d, 1a4e01ae5, b8bed5270, adb4266cf, 73b9b5a8e, 5da2d3674, c05e391a3, f750fddbb, 849d8d8e9
- Documentation and evidence (18)  ceba6ce24, 3afa875a3, 6dd23c0bd, d9f95f549, 834b67a48, 5eeda5721, d43ed9f90, 8dcdfebf3, d072f63fa, fbe5d574b, 138c54121, 9d65fe282, 043a90272, 185beafb9, f1b0e3b68, b5ac10b9b, 645aa3656, 9ed0cac40
- Desktop snapshot fixtures (4)  3e816a046, be45c21b7, 5a8e43d13, b6cf1330c

## Construct, services and libraries

| Commit | Caller | Reached function |
| --- | --- | --- |
| 4268b75aa | `construct.read_loop` | `construct.window_search` |
| 6234dc616 | `construct.snapshot` | `construct.commander_copy` |
| c0120f4fe | `repos.serve` | `repos.watched` |
| 93c8ada85 | `visual.worker` | `visual.render_blocking` |
| 8358c76ea | `construct.expire_board` | `construct.board_fire` |
| bf4dfa33c | `construct.queue_request` | `construct.artifact_answer` |
| 4889590d1 | `construct.combined_queue` | `construct.explain` |
| b2ffc6148 | `construct.destination_with_home` | `construct.project_machine` |
| a74390226 | `tools.join_work` | `tools.fleet_command` |
| f91b76558 | `opencode.answer_permission` | `opencode.current_edit` |
| e25cd3880 | `qr.pairing_code` | `qr.fixed_modules` |
| 9cb54f24e | `gateway.accept_loop` | `link.accept` |
| 8a3d5a7e3 | `imports.skill_dir` | `imports.size` |
| 1dd1ff7ba | `repos.serve` | `repos.poll_linked` |
| 784166d39 | `construct.dream_step` | `construct.holder` |
| e6e2c08a4 | `builds.serve_work` | `builds.build_environment` |
| a28b91e04 | `repos.serve` | `repos.poll_linked` |
| 74860f930 | `construct.read_subscription` | `construct.replay` |
| c1204d9e3 | `vaults.previous_host` | `vaults.helper_key` |
| e26d25096 | `tools.save_private` | `tools.pending_secret` |
| 8e844e782 | `imports.agent_path` | `imports.watch` |
| a07c02753 | `construct.drive` | `construct.feed_batch` |
| 49a6517cf | `construct.Listener.listen_fleet` | `construct.drive` |
| 69f490eaf | `construct.handler` | `construct.prepare_placement` |
| bebbcc815 | `construct.Session.step` | `construct.receive_file` |
| 7969603d1 | `setup.handle_at` | `setup.command` |
| 7febbe9b2 | `opencode.normal_client` | `opencode.session_client` |
| 3765f7f79 | `tools.launch` | `tools.started` |
| 156c03f61 | `gateway.submit` | `gateway.submit_message` |
| 96d12138d | `construct.update_command` | `construct.app_bundle` |
| 816b625e8 | `construct.locate_thread` | `construct.open_log` |
| 3780728f9 | `opencode.reconcile_all` | `opencode.missing_steer` |
| 25cb063b4 | `opencode.read_events` | `opencode.reconcile_all` |
| c4b98b46b | `link.read_peer` | `link.legacy_goodbye` |
| 2a39ec9dc | `gateway.bridge_remote` | `gateway.send_events` |

## CLI and startup

| Commit | Caller | Reached function |
| --- | --- | --- |
| 80179036c | `cli.ssh_command` | `cli.add_machine` |
| 0e5bbe130 | `cli.watch_construct` | `cli.run_handover` |
| f801aeb9f | `cli.run_cli` | `construct.Config.from_args` |
| 50e7519e8 | `cli.run_cli` | `cli.trace` |
| c3a93b3ea | `cli.run_cli` | `cli.agent_environment` |
| f1429a061 | `cli.edit_loadout` | `cli.print_config` |
| 59a25afdd | `cli.change_item` | `cli.loadout_item` |
| 3f4b8480a | `cli.construct` | `construct.run_with_fleet` |
| 4e1e6b1a6 | `cli.agent_token` | `link.is_token` |
| b602b9efd | `cli.import_config` | `cli.describe_scan` |
| c3c31caaf | `cli.serve` | `satellite.run_with_home` |
| fcb089ec6 | `cli.main` | `cli.run_cli` |
| a1491bbac | `cli.construct` | `gateway.serve` |

## Satellite

| Commit | Caller | Reached function |
| --- | --- | --- |
| dcbc6bb2e | `satellite.drive` | `satellite.local_jobs` |
| 1b92d42df | `satellite.terminal_control` | `terminals.Session.pid` |
| a22b67f88 | `satellite.forward_chat` | `satellite.chat_response` |
| 646746411 | `satellite.forward_chat` | `satellite.chat_response` |
| e50554858 | `satellite.serve_logins` | `satellite.chat_connection` |
| 5fa6c6ea7 | `satellite.prepare_call` | `satellite.prepare_restore` |
| c5a425d40 | `satellite.handle_folder` | `satellite.folder_step` |
| 1a5ce932d | `satellite.work_loop` | `satellite.pilot_worker` |
| 7db4aa6e9 | `satellite.schedule` | `satellite.finish_stops` |
| 4bf91de2e | `satellite.pilot_worker` | `satellite.pilot_turn` |
| dbcc40b14 | `satellite.run_with_home` | `satellite.serve` |
| 0d57f2bcd | `satellite.supervised` | `satellite.serve_tools` |
| 354532e2c | `satellite.prepare_forge` | `satellite.forge_command` |
| 005c2c0d9 | `satellite.prepare_call` | `satellite.create_folder` |
| aac4c3f5c | `satellite.prepare_call` | `satellite.fork_thread` |
| 8aea9130f | `satellite.before_checkout` | `satellite.auto_pull` |
| 2c8ad312f | `satellite.import_tree` | `satellite.move_checkout` |
| c104914c7 | `satellite.reconcile_account` | `satellite.choose_copy` |
| 80d7f7700 | `satellite.restore_stops` | `satellite.expire_interrupted_requests` |
| abc6bcd06 | `satellite.clone_worker` | `satellite.run_clone` |
| 1350fbd2b | `satellite.supervised` | `satellite.serve_logins` |
| 53529857b | `satellite.commit_call` | `satellite.register_project` |
| 99cf86b9c | `satellite.git_draft` | `worktree.pull_prompt` |
| 2cd563a30 | `satellite.work_loop` | `satellite.repair_agent` |
| ac70a547d | `satellite.supervised` | `satellite.serve_logins` |
| 032ba0bdb | `satellite.run_with_home` | `satellite.supervised` |
| 4c90e8297 | `satellite.work_loop` | `satellite.retire_files` |
| b7220a563 | `satellite.work_loop` | `satellite.repair_agent` |
| 7b98e06a7 | `satellite.retire_files` | `satellite.abandon_group` |
| 48e1202c3 | `satellite.commit_call` | `satellite.save_forge` |
| 2e597fc75 | `satellite.project_edit` | `satellite.change_project` |
| 0d660d47c | `satellite.provider_request` | `satellite.bound_attempt` |
| 66b7e3406 | `satellite.cached_index` | `satellite.snapshot_for` |
| d07211069 | `satellite.restore_reply` | `opencode.interrupted_reply` |
| b8fb956db | `satellite.serve` | `satellite.recover_watch` |
| 7a516f1e2 | `satellite.watch_server` | `opencode.watch_client` |
| 071feb69d | `satellite.start_git_lane` | `satellite.listen_git` |
| cfbd99d84 | `satellite.restore_sessions` | `satellite.may_wake` |
| 558b7ca78 | `satellite.finished` | `satellite.schedule_covered` |
| da45a7359 | `satellite.work_loop` | `satellite.park_locked` |
| 29d36310a | `satellite.run_with_home` | `satellite.recover_disabled` |
| 944b805f3 | `satellite.uplink` | `satellite.run_relay` |
| 1d500bf5f | `satellite.serve` | `satellite.resume_rewinds` |
| b4bb04631 | `satellite.prepare_script` | `satellite.script_trust_prompt` |
| 47c891c60 | `satellite.work_loop` | `satellite.park_locked` |

## Desktop and UI

| Commit | Caller | Reached function |
| --- | --- | --- |
| e204bae59 | `desktop.run_window` | `desktop.preferences_turn` |
| b7b6a3b64 | `ui.transcript_view` | `ui.thread_tail` |
| 6cc144a45 | `ui.connection_update` | `ui.onboarding_update` |
| 0ad89fd02 | `ui.review_content` | `ui.guide_view` |
| fc622a476 | `ui.conversation_body` | `ui.checkout_strip` |
| 417164393 | `ui.swarm_workspace` | `ui.swarm_overview` |
| 6876a1058 | `ui.construct_area_window` | `ui.visual_window` |
| 7975e108b | `ui.side_overlay` | `ui.side_menu` |
| 29b270057 | `ui.file_draft_edit` | `ui.draft_apply` |
| bae667715 | `ui.area_window` | `ui.files_area_window` |
| 14756e670 | `ui.settings_page` | `ui.subscriptions_view` |
| de2a45514 | `ui.construct_area_update` | `ui.swarm_update` |
| 8744ccabb | `ui.git_sheet` | `ui.branch_picker` |
| 4bede48d1 | `ui.machine_details` | `ui.machine_config` |
| 0cc8960bc | `client.answer` | `client.offline_send` |
| 6c1c0c0d1 | `ui.hub_overlay` | `ui.memory_conflict` |
| cba251c99 | `ui.parse_rule` | `ui.parse_chord` |
| 5ca555488 | `ui.preference_result` | `ui.finish_offline` |
| 5b1e96fac | `ui.hub_area_draw` | `ui.rules_view` |
| 2f0e445f2 | `ui.hub_area_update` | `ui.reader_action` |
| a60f1eaf3 | `ui.side_overlay` | `ui.side_menu` |
| 743efd2a4 | `ui.git_panel` | `ui.git_changes` |
| 9fbe4c7ee | `client.reconnect` | `client.wait_retry` |
| 6993ee04e | `ui.settings_page` | `ui.project_limits_view` |
| 75892721e | `ui.hub_overlay` | `ui.reader_share` |
| c69092866 | `ui.hub_overlay` | `ui.reader_share` |
| 1fcf13627 | `desktop.run_window` | `desktop.deliver` |
| 055e23e64 | `desktop.run_window` | `desktop.sample_window` |
| 7fe2d6a9e | `ui.drive_document` | `ui.drive_tabs` |
| cf976150b | `ui.machine_review` | `ui.machine_move_menu` |
| 08f2ccd8d | `ui.preferences_update` | `ui.store_action` |
| 3d59873c2 | `desktop.run_window` | `desktop.checkpoint_turn` |
| e0128d8b4 | `ui.conversation_body` | `ui.running_script` |
| 7ad263fd0 | `ui.files_area_draw` | `ui.browser_view` |
| c3e8e1f0a | `ui.browser_view` | `ui.document_view` |
| 2a8f4342d | `ui.hub_area_draw` | `ui.hub_chat_summary` |
| 4b3cb02ac | `ui.upsert` | `ui.call_row` |
| 540824511 | `ui.pr_contents` | `ui.git_editor` |
| 2cddc9b07 | `client.serve` | `client.answer` |
| bd1ffc6a0 | `ui.thread_view` | `ui.machine_thread_strip` |
| c2511ddd2 | `ui.hub_area_draw` | `ui.hub_chat_summary` |
| cd1af1179 | `ui.rules_view` | `ui.rule_filter` |
| e27629c33 | `desktop.window` | `desktop.run_window` |
| 597eea832 | `desktop.window` | `desktop.run_window` |
| dd3d640eb | `desktop.run_window` | `desktop.latency_only` |
| 4de0384bd | `ui.settings_page` | `ui.diagnosis_summary` |
| a8e2e0925 | `desktop.window` | `client.prompt_worker` |
| fb03ae0e8 | `ui.reviews_view` | `ui.review_sidebar` |
| 99c7fdfdd | `desktop.run_window` | `desktop.terminal_turn` |
| 7b36372a8 | `ui.machine_review` | `ui.rental_progress` |
| 0133ef9f5 | `ui.side_area_receive` | `ui.side_keep_workspace` |
| 91f068b57 | `ui.rules_view` | `ui.rule_schedule_view` |
| 33c038712 | `desktop.run_window` | `desktop.update_turn` |
| 480b42b16 | `ui.browser_view` | `ui.document_view` |
| 78b03cd6d | `ui.area_overlay` | `ui.script_menu` |
| 3e72d4ec8 | `ui.git_sheet` | `ui.pr_contents` |
| 3db98dc6f | `ui.machine_review` | `ui.rental_progress` |
| c5615b5b0 | `desktop.deliver` | `desktop.prompt_observe` |
| a600425f2 | `ui.settings_page` | `ui.boat_view` |
| d998b70f9 | `desktop.collect_window` | `ui.take_window` |
| ed816132c | `ui.update` | `ui.side_area_update` |
| 1a663d591 | `ui.side_area_update` | `ui.side_saved_machine` |
| dd1447eeb | `desktop.run_session` | `client.installer` |
| 39692bbd5 | `ui.SideList.record` | `ui.side_change` |
| f520499d5 | `ui.update` | `ui.side_area_update` |
| b1343bb5b | `ui.settings_page` | `ui.providers_view` |
| f3a77b898 | `ui.files_area_receive` | `ui.queue_alerts` |
| 065ba4c69 | `ui.refresh_goal` | `ui.resolve_goal` |
| e1259b414 | `ui.construct_area_draw` | `ui.thread_details` |
| 4263bcaee | `desktop.run_window` | `ui.resume_move_prompt` |
| c04ebcfac | `ui.hub_overview` | `ui.hub_threads` |
| 7321a61c1 | `ui.service_view` | `ui.updates_view` |
| 67d1451f4 | `ui.fleet_view` | `ui.tool_matrix` |
| 82605e3b5 | `ui.patch_reflow` | `ui.patch_annotations` |
| 6398640dd | `client.settle_prompt` | `client.collect_pastes` |
| 409ce2d3b | `ui.attachment_rows` | `ui.attachment_height` |
| 9a2f60120 | `desktop.run_session` | `client.device` |
| 7346fae0e | `ui.decision_describe` | `ui.approval_patch` |
| 7946b159c | `client.Download.install` | `client.install_release` |
| 1934e7c87 | `ui.parse_rule` | `ui.saved_action` |
| 9585a6a07 | `ui.side_swarms` | `ui.side_swarm` |
| deff7d695 | `ui.onboarding_view` | `ui.setup_form_id` |
| 28c267b07 | `ui.files_before_peer_reset` | `ui.cancel_private_sends` |
| 441caa1b7 | `ui.acknowledge` | `ui.local_mentions` |
| 4165939cf | `ui.side_area_update` | `ui.poll_clones` |
| f5a3fa1b2 | `ui.import_rows` | `ui.import_entry` |
| 07ed44349 | `ui.update` | `ui.palette_search` |
| 965269cec | `ui.thread_view` | `ui.hub_chat_tabs` |
| 733c3db48 | `ui.git_sheet` | `ui.review_work` |
| db09de9c0 | `ui.palette_refresh` | `ui.palette_append` |
| 4a2f14d08 | `ui.mention_view` | `ui.command_view` |
| 4d0147b37 | `ui.usage_view` | `ui.usage_chart` |
| 7a7c4f016 | `ui.launch_view` | `ui.launch_fields` |
| 4fe0e4a5c | `ui.area_prepare` | `ui.side_area_prepare` |
| cf5a3e1c4 | `desktop.prompt_turn` | `desktop.prompt_done` |
| 75403e6c0 | `ui.terminal_action` | `ui.add_excerpt` |
| 836e6f7e0 | `ui.git_panel` | `ui.linked_panel` |
| d1f8b94a6 | `ui.upsert` | `ui.call_row` |
| a345a4e56 | `ui.feedback_view` | `ui.issue_view` |
| c1d0fa058 | `ui.begin_references` | `ui.filter_references` |
| 12d019df6 | `ui.artifact_view` | `ui.artifact_markdown` |
| cf241932d | `ui.git_sheet` | `ui.pr_contents` |
| c796087f4 | `ui.apply` | `ui.upsert` |
| c49a03fe4 | `ui.transcript_view` | `ui.block_view` |
| 985fb1869 | `ui.machine_health` | `ui.preparing_checkout` |
| 8ade5d83b | `ui.swarm_overview` | `ui.captain_session` |
| 4ff521d14 | `ui.preferences_body` | `ui.shortcut_view` |
| 0e5bb9a5b | `ui.update` | `ui.workspace_link` |
| 90f988c0b | `ui.files_area_draw` | `ui.message_image` |
| 4f7aacdac | `ui.thread_view` | `ui.conversation_body` |
| 3069bc82f | `client.prompt_worker` | `client.recover_prompt` |
| e3f9a6382 | `ui.files_area_draw` | `ui.message_image` |
| ecbcf6a92 | `ui.area_receive` | `ui.side_area_receive` |
| f21ac108c | `ui.upsert` | `ui.agent_step` |
| 22f73cc56 | `ui.settings_page` | `ui.project_settings` |
| 187ec1eb5 | `ui.git_area_update` | `ui.git_panel_tab` |
| 9948d5ae1 | `ui.acknowledge` | `ui.picker_catalog` |
| 7163fbf32 | `ui.linked_panel` | `ui.pilot_view` |
| 75cc43c8f | `desktop.deliver` | `desktop.thread_event` |
| 5c13662e4 | `desktop.run_window` | `desktop.fleet_changed` |
