//! Named states for headless snapshots and tests: `cargo desktop -- --snap out.png --scene NAME`.
//! Each builds its state by folding the same updates a daemon would send.

use ftll_client::{Topic, Update};
pub(crate) use ftll_design::theme::onboarding::EXAMPLE_CONSTRUCT as EXAMPLE_HOST;
use ftll_protocol::{
    ItemStatus, Project, Run, RunStatus, Seq, ShellSnapshot, StreamItem, Thread, ThreadSnapshot,
    ThreadStatus, TurnItem, TurnItemBody,
};

use crate::app::State;

// Sidebar & thread management
pub(crate) mod code;
mod sidebar;
pub(crate) mod states;
#[cfg(test)]
pub(crate) use sidebar::grouped as sidebar_grouped;
pub use sidebar::statuses as sidebar_statuses;
// Design hill-climb: the benchmark scene, judged at `hill::WINDOW`.
pub mod hill;
// Motion (A1): scripted beats, the dream and the batch.
pub mod motion;

/// A scene's name and how it changes the initial state.
pub type Scene = (&'static str, fn(&mut State));

pub const SCENES: &[Scene] = &[
    // Onboarding
    ("ob-launch", crate::onboarding::scenes::launch),
    ("ob-connect-link", crate::onboarding::scenes::connect_link),
    ("ob-connect-busy", crate::onboarding::scenes::connect_busy),
    ("ob-connecting", crate::onboarding::scenes::connecting),
    ("ob-paired", crate::onboarding::scenes::paired),
    ("ob-tour-commander", crate::onboarding::scenes::tour_commander),
    ("ob-tour-setup", crate::onboarding::scenes::tour_setup),
    ("ob-tour-direct", crate::onboarding::scenes::tour_direct),
    ("ob-tour-swarm", crate::onboarding::scenes::tour_swarm),
    ("ob-tour-chief", crate::onboarding::scenes::tour_chief),
    ("ob-tour-routing", crate::onboarding::scenes::tour_routing),
    ("ob-tour-builds", crate::onboarding::scenes::tour_builds),
    ("ob-tour-issues", crate::onboarding::scenes::tour_issues),
    ("ob-tour-devices", crate::onboarding::scenes::tour_devices),
    ("ob-tour-scenes", crate::onboarding::scenes::tour_scenes),
    ("ob-tour-review", crate::onboarding::scenes::tour_review),
    ("ob-tour-autopilot", crate::onboarding::scenes::tour_autopilot),
    ("ob-tour-dreams", crate::onboarding::scenes::tour_dreams),
    ("ob-tour-sharing", crate::onboarding::scenes::tour_sharing),
    ("ob-tour-brief", crate::onboarding::scenes::tour_brief),
    ("ob-accounts-chatgpt", crate::onboarding::scenes::accounts_chatgpt),
    ("ob-accounts-choose", crate::onboarding::scenes::accounts_choose),
    ("ob-accounts-more", crate::onboarding::scenes::accounts_more),
    ("ob-done-free", crate::onboarding::scenes::done_free),
    ("ob-done-one", crate::onboarding::scenes::done_one),
    ("ob-done-both", crate::onboarding::scenes::done_both),
    ("ob-accounts-browser", crate::onboarding::scenes::accounts_browser),
    ("ob-machines-joined", crate::onboarding::scenes::machines_joined),
    ("ob-welcome", crate::onboarding::scenes::welcome),
    // Roles (O2)
    (
        "ob-welcome-commander",
        crate::onboarding::scenes::welcome_commander,
    ),
    ("ob-welcome-starting", crate::onboarding::scenes::welcome_starting),
    ("ob-connect", crate::onboarding::scenes::connect),
    ("ob-connect-asking", crate::onboarding::scenes::connect_asking),
    ("ob-connect-refused", crate::onboarding::scenes::connect_refused),
    ("ob-commander", crate::onboarding::scenes::commander),
    ("ob-commander-join", crate::onboarding::scenes::commander_join),
    ("ob-agent-checking", crate::onboarding::scenes::agent_checking),
    ("ob-agent", crate::onboarding::scenes::agent_ready),
    ("ob-agent-failed", crate::onboarding::scenes::agent_failed),
    ("ob-agent-restart", crate::onboarding::scenes::agent_restart),
    ("ob-agent-missing", crate::onboarding::scenes::agent_missing),
    ("ob-agent-fixing", crate::onboarding::scenes::agent_fixing),
    // BYOK (K1)
    ("ob-accounts", crate::onboarding::scenes::accounts),
    ("ob-accounts-key", crate::onboarding::scenes::accounts_key),
    // Dogfood follow-ups (F3)
    (
        "ob-accounts-first-model",
        crate::onboarding::scenes::accounts_first_model,
    ),
    ("ob-import", crate::onboarding::scenes::import),
    ("ob-import-copying", crate::onboarding::scenes::import_copying),
    ("ob-import-done", crate::onboarding::scenes::import_done),
    ("ob-import-empty", crate::onboarding::scenes::import_empty),
    ("ob-tools", crate::onboarding::scenes::tools),
    ("ob-tools-installing", crate::onboarding::scenes::tools_installing),
    ("ob-project", crate::onboarding::scenes::project),
    ("ob-project-chosen", crate::onboarding::scenes::project_chosen),
    ("ob-machines", crate::onboarding::scenes::machines),
    // Dogfood follow-ups (F3)
    ("ob-machines-lan", crate::onboarding::scenes::machines_lan),
    ("ob-machines-pairing", crate::onboarding::scenes::machines_pairing),
    ("ob-done", crate::onboarding::scenes::done),
    ("ob-done-login", crate::onboarding::scenes::done_login),
    ("ob-done-installing", crate::onboarding::scenes::done_installing),
    // Build hosts and device mirrors (F1)
    ("fleet-machines", crate::fleet::scenes::machines),
    ("fleet-builds", crate::fleet::scenes::builds),
    ("fleet-devices", crate::fleet::scenes::devices),
    ("fleet-devices-preview", crate::fleet::scenes::devices_preview),
    ("fleet-device-focus", crate::fleet::scenes::device_focus),
    (
        "fleet-thread-device-waiting",
        crate::fleet::scenes::thread_device_waiting,
    ),
    (
        "fleet-thread-device-live",
        crate::fleet::scenes::thread_device_live,
    ),
    (
        "fleet-thread-device-interrupted",
        crate::fleet::scenes::thread_device_interrupted,
    ),
    ("fleet-devices-live", crate::fleet::scenes::devices_live),
    ("fleet-simlock-missing", crate::fleet::scenes::simlock_missing),
    ("fleet-simlock-confirm", crate::fleet::scenes::simlock_confirm),
    // Baku (B1)
    ("settings-worker-tools", crate::settings::scenes::worker_tools),
    (
        "motion-worker-tools",
        crate::settings::scenes::worker_tools_motion,
    ),
    ("commander", crate::chief::scenes::today),
    ("commander-catch-up", crate::chief::scenes::catch_up),
    ("commander-morning", crate::chief::scenes::morning),
    ("commander-decision", crate::chief::scenes::decision),
    ("commander-ideas", crate::chief::scenes::ideas),
    ("commander-memory", crate::chief::scenes::memory),
    ("commander-activity", crate::chief::scenes::activity),
    ("commander-pause", crate::chief::scenes::pause),
    // The generative canvas (G1)
    ("canvas", crate::chief::scenes::canvas),
    ("canvas-composed", crate::chief::scenes::canvas_composed),
    ("canvas-moved", crate::chief::scenes::canvas_moved),
    ("canvas-grains", crate::chief::scenes::canvas_grains),
    ("canvas-decision", crate::chief::scenes::canvas_decision),
    ("canvas-compare", crate::chief::scenes::canvas_compare),
    ("canvas-calm", crate::chief::scenes::canvas_calm),
    ("canvas-live", crate::chief::scenes::canvas_live),
    ("canvas-quiet", crate::chief::scenes::canvas_quiet),
    ("canvas-working", crate::chief::scenes::canvas_working),
    ("construct-live", crate::chief::scenes::construct_live),
    ("inbox-live", crate::chief::scenes::inbox_live),
    ("swarms", crate::swarms::scenes::list),
    ("swarms-empty", crate::swarms::scenes::empty),
    ("swarms-no-repo", crate::swarms::scenes::no_repo),
    ("swarms-new", crate::swarms::scenes::new_swarm),
    ("thread-3d", crate::three_d::scenes::built),
    ("thread-3d-empty", crate::three_d::scenes::empty),
    ("thread-3d-building", crate::three_d::scenes::building),
    ("thread-3d-earlier", crate::three_d::scenes::earlier),
    ("fleet-baku-installing", crate::fleet::scenes::baku_installing),
    ("fleet-baku-failed", crate::fleet::scenes::baku_failed),
    ("fleet-thread-device", crate::fleet::scenes::thread_device),
    // Builds (F2)
    ("fleet-thread-builds", crate::fleet::scenes::thread_builds),
    ("empty", empty),
    ("state-connecting", states::connecting),
    ("state-unavailable", states::unavailable),
    ("state-disconnected", states::disconnected),
    ("client-upgrade", crate::app_update::scene),
    ("client-upgrade-join", crate::app_update::scene_join),
    ("client-upgrade-host", crate::app_update::scene_host),
    (
        "client-upgrade-reconnect-host",
        crate::app_update::scene_reconnect_host,
    ),
    ("client-upgrade-staged", crate::app_update::scene_staged),
    ("motion-upgrade", crate::app_update::motion_scene),
    ("client-upgrade-installing", crate::app_update::scene_installing),
    ("client-upgrade-failed", crate::app_update::scene_failed),
    ("client-upgrade-thread", |s| {
        crate::connection::scene_client(s);
        crate::app_update::scene(s);
    }),
    ("state-disconnected-draft", |s| {
        states::disconnected(s);
        s.composer.set_draft("Add a test for a reconnect.");
    }),
    ("state-disconnected-details", |s| {
        states::disconnected(s);
        s.composer.set_draft("Add a test for a reconnect.");
        s.offline.details = true;
    }),
    ("state-inbox-clear", states::inbox_clear),
    ("state-thread-loading", states::thread_loading),
    ("motion-retry-thread", states::retry_thread),
    ("motion-capacity", crate::composer::scenes::capacity),
    ("state-thread-unreachable", states::thread_unreachable),
    ("state-thread-missing", states::thread_missing),
    ("state-accounts-failed", states::accounts_failed),
    ("state-accounts-empty", states::accounts_empty),
    ("state-files-loading", states::files_loading),
    ("state-files-empty", states::files_empty),
    ("state-files-error", states::files_error),
    ("state-files-unavailable", states::files_unavailable),
    ("state-pulls-loading", states::pulls_loading),
    ("state-pulls-empty", states::pulls_empty),
    ("state-issues-empty", states::issues_empty),
    ("state-pulls-filtered", states::pulls_filtered),
    ("state-issues-filtered", states::issues_filtered),
    ("state-model-empty", states::model_empty),
    ("state-model-none", states::model_none),
    ("state-provider-empty", states::provider_empty),
    ("state-searching", states::searching),
    ("state-no-matches", states::no_matches),
    ("state-settings-empty", states::settings_empty),
    ("state-palette-empty", states::palette_empty),
    ("state-no-threads", states::no_threads),
    ("state-fresh", states::fresh),
    ("state-machines-loading", states::machines_loading),
    ("state-no-machines", states::no_machines),
    ("state-commander-only", states::commander_only),
    ("state-stopped", states::stopped),
    ("state-unauthorized", states::unauthorized),
    ("state-limited", states::limited),
    ("state-limited-unknown", states::limited_unknown),
    ("state-resuming", states::resuming),
    ("state-resume-started", states::continuing),
    ("state-sign-in-required", states::signing_in),
    ("state-error-details", states::details),
    // Pull requests (N3)
    ("pulls", crate::pulls::scenes::list),
    ("github-changes", crate::pulls::scenes::github_changes),
    ("github-approved", crate::pulls::scenes::github_approved),
    ("github-stack", crate::pulls::scenes::github_stack),
    ("github-guide", crate::pulls::scenes::github_guide),
    ("github-browser", crate::pulls::scenes::github_browser),
    ("github-files", crate::pulls::scenes::github_files),
    ("github-work", crate::pulls::scenes::github_work),
    ("github-review", crate::pulls::scenes::github_review),
    ("github-tour", crate::pulls::scenes::github_tour),
    ("pulls-approved", crate::pulls::scenes::approved),
    ("pulls-saved", crate::pulls::scenes::saved),
    ("pulls-swarm", crate::pulls::scenes::swarm),
    ("pulls-swarm-menu", crate::pulls::scenes::swarm_menu),
    ("pulls-merge", crate::pulls::scenes::merge),
    ("pulls-checks", crate::pulls::scenes::checks),
    ("pulls-stack", crate::pulls::scenes::stack),
    ("pulls-inline", crate::pulls::scenes::inline),
    ("pulls-guide", crate::pulls::scenes::guide),
    ("pulls-tour", crate::pulls::scenes::tour),
    ("pulls-files", crate::pulls::scenes::files),
    ("pulls-review", crate::pulls::scenes::review_requested),
    ("pulls-no-gh", crate::pulls::scenes::no_gh),
    ("issues", crate::pulls::scenes::issues),
    ("issues-close", crate::pulls::scenes::issues_close),
    // Restyle: Settings' Texture Off, which draws a flat well where the empty state's band was.
    ("empty-texture-off", empty_texture_off),
    ("projects", projects),
    ("code-idle", code::idle),
    ("code-streaming", code::streaming),
    ("code-approval", code::approval),
    ("code-changes", code::changes),
    ("code-pr", code::pull_request),
    ("code-terminal", crate::terminal::scenes::code),
    ("code-narrow", code::narrow),
    ("code-move", crate::machines::transfer::scenes::code),
    ("streaming", streaming),
    ("demo", streaming),
    ("es-demo", |s| {
        streaming(s);
        s.keys.remembered.language = crate::theme::Language::Spanish;
    }),
    ("es-settings", |s| {
        crate::settings::scenes::general(s);
        s.keys.remembered.language = crate::theme::Language::Spanish;
    }),
    ("es-limited", |s| {
        states::limited(s);
        s.keys.remembered.language = crate::theme::Language::Spanish;
    }),
    ("es-approval", |s| {
        crate::approvals::scenes::approval_command(s);
        s.keys.remembered.language = crate::theme::Language::Spanish;
    }),
    ("hill", hill::hill),
    ("home", hill::home),
    ("home-review", hill::home_review),
    ("motion-home", motion::home),
    ("motion-recent", motion::recent),
    ("new-thread", hill::new_thread),
    ("hill-closed", hill::closed),
    ("hill-inbox", hill::inbox),
    ("hill-settings", hill::settings),
    ("hill-l-content", hill::l_content),
    ("hill-l-frost", hill::l_frost),
    ("hill-l-separate", hill::l_separate),
    ("hill-rows-time-left", hill::rows_time_left),
    ("hill-sections-plain", hill::sections_plain),
    ("hill-sections-icon", hill::sections_icon),
    ("hill-sections-chevron", hill::sections_chevron),
    ("hill-sections-rule", hill::sections_rule),
    ("hill-search", hill::search),
    ("hill-by-time", hill::by_time),
    ("hill-backdrop-nebula", hill::nebula),
    ("hill-backdrop-horizon", hill::horizon),
    ("hill-backdrop-streaks", hill::streaks),
    ("hill-backdrop-rise", hill::rise),
    ("hill-frost-grain", hill::frost_grain),
    ("hill-frost-soft", hill::frost_soft),
    ("hill-frost-pixel", hill::frost_pixel),
    ("hill-flush", hill::flush),
    ("hill-tinted", hill::tinted),
    ("hill-float", hill::float),
    ("hill-float-both", hill::float_both),
    ("hill-float-outline", hill::float_outline),
    ("hill-float-both-lift", hill::float_both_lift),
    // Glass, its blur emulated over a wallpaper fixture.
    ("hill-glass-frosted", hill::frosted),
    ("hill-glass-smoked", hill::smoked),
    ("hill-glass-clear", hill::clear),
    ("hill-glass-frosted-dark-wall", hill::frosted_dark_wall),
    ("hill-glass-smoked-dark-wall", hill::smoked_dark_wall),
    ("hill-glass-clear-dark-wall", hill::clear_dark_wall),
    // Sidebar & thread management
    ("sidebar", sidebar::statuses),
    ("sidebar-grouped", sidebar::grouped),
    ("sidebar-filter", sidebar::filtered),
    ("project-details", sidebar::project_details),
    ("project-edit", sidebar::project_edit),
    ("projects-index", |s| sidebar::projects(s, "")),
    ("projects-filter", |s| sidebar::projects(s, "studio")),
    ("repo-menu", sidebar::repo_menu),
    ("sidebar-menu", sidebar::menu),
    ("sidebar-menu-before-forks", sidebar::menu_before_forks),
    ("sidebar-search", sidebar::search),
    ("sidebar-archived", sidebar::archived),
    ("restore-thread", sidebar::restore),
    ("sidebar-toast", sidebar::toast),
    ("sidebar-confirm", sidebar::confirm),
    ("sidebar-rename", sidebar::rename),
    // S3: an open fold of many threads scrolls past six rows.
    ("sidebar-settled", sidebar::settled_open),
    // Files panel
    ("files-tree", crate::files::scenes::tree),
    ("files-code", crate::files::scenes::code),
    ("files-edit", crate::files::scenes::edit),
    ("files-markdown", crate::files::scenes::markdown),
    ("files-image", crate::files::scenes::image),
    ("files-search", crate::files::scenes::search),
    ("files-open-in", crate::files::scenes::open_in),
    ("files-goto", crate::files::scenes::goto),
    // Palette, keys and notifications
    ("palette", crate::palette::scenes::empty),
    ("palette-query", crate::palette::scenes::query),
    ("palette-thread", crate::palette::scenes::thread),
    ("palette-action", crate::palette::scenes::action),
    ("palette-no-command", crate::palette::scenes::no_command),
    ("keybindings", crate::palette::scenes::keybindings),
    (
        "keybindings-conflict",
        crate::palette::scenes::keybindings_conflict,
    ),
    // Transcript
    ("thread-starting", crate::thread::scenes::starting),
    ("thread-sent", crate::thread::scenes::sent),
    ("markdown", crate::thread::scenes::markdown),
    // N2: a Mermaid diagram and math, drawn natively.
    ("diagrams", crate::thread::scenes::diagrams),
    // N2: the Quote toolbar over a selected passage.
    ("quote", crate::thread::scenes::quote),
    ("side-slash", crate::windows::slash_scene),
    ("side-nested", crate::windows::nested_scene),
    ("motion-side", crate::speech::side_playback),
    ("side-chat", crate::windows::side_scene),
    ("thread-window", crate::windows::window_scene),
    ("quote-chip", crate::thread::scenes::quote_chip),
    // N2: a reply read aloud, and Dictate in the composer.
    ("read-aloud", crate::speech::scene_reading),
    // N2: F6 brought the keyboard to the transcript.
    ("focus-transcript", crate::a11y::scene_transcript_focused),
    // S3: a long unbroken line breaks inside its bubble.
    ("long-message", crate::thread::scenes::long_message),
    ("long-line", crate::thread::scenes::long_line),
    ("tools", crate::thread::scenes::tools),
    ("tools-folded", crate::thread::scenes::tools_folded),
    ("diff", crate::thread::scenes::diff),
    ("reasoning", crate::thread::scenes::reasoning),
    ("subagent", crate::thread::scenes::subagent),
    ("subagent-plan", |s| {
        crate::thread::scenes::subagent(s);
        s.git.open = true;
        s.git.tab = crate::git::Tab::Plan;
        s.panel.width = Some(670.);
    }),
    ("dividers", crate::thread::scenes::dividers),
    ("idle-compaction", crate::thread::scenes::idle_compaction),
    ("find", crate::thread::scenes::find),
    ("images", crate::thread::scenes::images),
    // Images in messages (U6)
    ("sent-images", crate::thread::scenes::sent_images),
    ("sent-image-loading", crate::composer::scenes::image_loading),
    ("sent-image-missing", crate::composer::scenes::image_missing),
    // Thread extras (U4)
    ("search-hits", crate::search::scenes::sidebar),
    ("search-pull", crate::search::scenes::pull),
    ("search-message", crate::search::scenes::message),
    ("search-palette", crate::search::scenes::palette),
    ("thread-details", crate::details::scenes::details),
    ("project-setup", crate::details::scenes::setup),
    ("fork-link", crate::details::scenes::fork_link),
    ("image-zoom", crate::details::scenes::image_zoom),
    ("image-pixels", crate::details::scenes::image_pixels),
    ("motion-images", crate::thread::images::inspect),
    ("motion-image-retry", crate::thread::images::recover),
    // Agents' visuals (V1)
    ("visual-totals", crate::visual::scenes::totals),
    ("visual-chart", crate::visual::scenes::chart),
    ("visual-html", crate::visual::scenes::html),
    ("visual-diagram", crate::visual::scenes::diagram),
    ("visual-expanded", crate::visual::scenes::expanded),
    ("visual-failed-source", crate::visual::scenes::failed_source),
    ("visual-failed", crate::visual::scenes::failed),
    ("visual-e2e", crate::visual::scenes::e2e),
    ("stress", crate::thread::scenes::stress),
    ("real-run", crate::thread::scenes::real_run),
    // git
    ("git-repositories", crate::git::scenes::repositories),
    ("git-grouped", crate::git::scenes::grouped),
    ("git-diff-commit", crate::git::scenes::diff_commit),
    ("git-diff-turn", crate::git::scenes::diff_turn),
    ("git-diff-split", crate::git::scenes::diff_split),
    ("git-diff-uncommitted", crate::git::scenes::diff_uncommitted),
    ("git-diff-branch", crate::git::scenes::diff_branch),
    ("git-diff-commits", crate::git::scenes::diff_commits),
    ("git-diff-find", crate::git::scenes::diff_find),
    ("git-diff-empty", crate::git::scenes::diff_empty),
    ("git-diff-large", crate::git::scenes::diff_large),
    ("git-branch-picker", crate::git::scenes::branch_picker),
    ("git-branch-failed", crate::git::scenes::branch_failed),
    ("git-branch-conflict", crate::git::scenes::branch_conflict),
    ("git-branch-create", crate::git::scenes::branch_create),
    ("git-workspace-menu", crate::git::scenes::workspace_menu),
    ("git-worktree-bar", crate::git::scenes::worktree_bar),
    ("git-worktree-question", crate::git::scenes::worktree_question),
    ("git-worktree-dirty", crate::git::scenes::worktree_dirty),
    // Git actions
    ("git-commit-changes", crate::git::actions_scenes::commit_changes),
    ("git-connect-github", crate::git::actions_scenes::connect),
    ("git-review-comments", crate::scripts::scenes::comments),
    ("git-hook-preview", crate::git::actions_scenes::hook_preview),
    ("git-actions-menu", crate::git::actions_scenes::actions_menu),
    ("git-actions-no-gh", crate::git::actions_scenes::no_gh),
    ("git-push-preview", crate::git::actions_scenes::push_preview),
    ("secret-manual", crate::queue::scenes::secret_manual),
    ("secret-request", crate::queue::scenes::secret_request),
    ("secret-reference", crate::queue::scenes::secret_reference),
    ("git-push-inbox", crate::queue::scenes::push_hooks),
    ("git-push-hooks", crate::git::actions_scenes::push_hooks),
    ("git-actions-sheet", crate::git::actions_scenes::sheet),
    ("git-draft-unavailable", crate::git::actions_scenes::unavailable),
    ("title-unavailable", crate::git::actions_scenes::title_unavailable),
    ("draft-text-model", crate::git::actions_scenes::text_model),
    (
        "git-actions-sheet-writing",
        crate::git::actions_scenes::sheet_writing,
    ),
    // Autopilot (AP1)
    ("autopilot-off", crate::git::autopilot::scenes::off),
    ("autopilot-working", crate::git::autopilot::scenes::working),
    ("autopilot-waiting", crate::git::autopilot::scenes::waiting),
    ("autopilot-needs-you", crate::git::autopilot::scenes::needs_you),
    ("autopilot-decision", crate::git::autopilot::scenes::review),
    ("autopilot-paused", crate::git::autopilot::scenes::paused),
    ("autopilot-ready", crate::git::autopilot::scenes::ready),
    ("autopilot-settings", crate::git::autopilot::scenes::options),
    ("git-pr-details", crate::git::actions_scenes::pr_details),
    ("git-pr-create", crate::git::actions_scenes::create_pr),
    ("git-pr-unavailable", crate::git::actions_scenes::pr_unavailable),
    ("git-pr-tab", crate::git::actions_scenes::pr_tab),
    ("git-pr-tab-empty", crate::git::actions_scenes::pr_tab_empty),
    ("git-work-on-pr", crate::git::actions_scenes::work_on_pr),
    // Commander
    ("offline", crate::offline::scene),
    // Fleet UI
    ("machines", crate::machines::scenes::screen),
    // Boat machines (V1)
    ("boat", crate::boat::scenes::screen),
    // The fleet map (V2)
    ("machines-map", crate::fleet::map::scenes::map),
    ("machines-map-four", crate::fleet::map::scenes::four),
    ("machines-list", crate::fleet::map::scenes::list),
    ("machines-map-node", crate::fleet::map::scenes::node),
    ("machines-map-viewer", |s| {
        crate::fleet::map::scenes::four(s);
        s.map_select(Some(crate::fleet::map::Node::You));
    }),
    ("machines-map-link", crate::fleet::map::scenes::link),
    ("machines-map-quiet", crate::fleet::map::scenes::quiet),
    ("machines-map-one", crate::fleet::map::scenes::one),
    ("machines-map-local", crate::fleet::map::scenes::local),
    ("machines-satellite", crate::machines::scenes::satellite),
    ("boat-machines", crate::boat::scenes::machines),
    ("boat-add", crate::boat::scenes::add),
    ("boat-confirm", crate::boat::scenes::confirm),
    ("boat-setting-up", crate::boat::scenes::setting_up),
    ("boat-setup", crate::boat::scenes::setup_sheet),
    ("boat-cancel-setup", crate::boat::scenes::cancel_setup),
    ("boat-settings", crate::boat::scenes::settings),
    ("boat-settings-replace", crate::boat::scenes::settings_replace),
    ("motion-boat-settings", crate::boat::scenes::card_motion),
    (
        "boat-settings-unconnected",
        crate::boat::scenes::settings_unconnected,
    ),
    ("machines-pair-link", crate::machines::scenes::pair_link),
    ("machines-pair", crate::machines::scenes::pair),
    ("machines-approve", crate::machines::scenes::approve),
    // O2: the connection lamp in each state.
    ("conn-connecting", crate::connection::scene_connecting),
    ("conn-relay", crate::connection::scene_relay),
    ("conn-client", crate::connection::scene_client),
    ("conn-relay-card", crate::connection::scene_relay_card),
    ("conn-here-card", crate::connection::scene_here_card),
    ("conn-card", crate::connection::scene_card),
    ("conn-reconnecting", crate::connection::scene_reconnecting),
    ("conn-offline", crate::connection::scene_offline),
    ("conn-back", crate::connection::scene_back),
    ("conn-here", crate::connection::scene_here),
    // O2: a client's Machines.
    ("machines-client", crate::machines::scenes::client),
    ("machines-connect-link", crate::machines::scenes::connect_link),
    ("machines-connect", crate::machines::scenes::connect),
    // Roles (O2)
    ("machines-connect-nearby", crate::machines::scenes::connect_nearby),
    ("machines-connect-asking", crate::machines::scenes::connect_asking),
    ("machines-actions", crate::machines::scenes::actions),
    ("machines-threads", crate::machines::scenes::threads),
    ("machines-rename", crate::machines::scenes::rename),
    ("machines-diverged", crate::machines::scenes::diverged),
    ("machines-remirror", crate::machines::scenes::remirror),
    ("machines-picker", crate::machines::scenes::picker),
    ("repo-folder", crate::scripts::scenes::folder),
    ("repo-preparing", crate::machines::scenes::preparing),
    ("machines-offline-thread", crate::machines::scenes::offline_thread),
    // SSH bootstrap (P2)
    ("machines-ssh", crate::machines::scenes::ssh_form),
    ("machines-ssh-progress", crate::machines::scenes::ssh_progress),
    ("machines-ssh-failed", crate::machines::scenes::ssh_failed),
    ("machines-ssh-joined", crate::machines::scenes::ssh_joined),
    // Thread transfer (H9)
    ("move-dialog", crate::machines::transfer::scenes::dialog),
    ("move-moving", crate::machines::transfer::scenes::moving),
    ("move-moved", crate::machines::transfer::scenes::moved),
    ("move-failed", crate::machines::transfer::scenes::failed),
    // Hub core
    // Motion (A1): each plays a scripted feed after it opens; `motion-` scenes end at rest.
    ("motion-sidebar", motion::sidebar),
    ("motion-frame", motion::frame),
    ("motion-search", motion::search),
    ("motion-inbox", motion::inbox),
    ("motion-thread", motion::thread),
    ("motion-reading", crate::thread::scenes::reading),
    ("motion-details", crate::details::scenes::inspect),
    ("motion-goal", crate::composer::scenes::goal_changes),
    ("motion-pickers", crate::composer::scenes::pickers),
    ("motion-approval", motion::approval),
    (
        "motion-approval-arrive",
        crate::approvals::scenes::approval_arrives,
    ),
    ("motion-onboarding", motion::onboarding),
    ("motion-first-run", crate::onboarding::scenes::first_run),
    ("motion-pairing-retry", crate::onboarding::scenes::pairing_retry),
    ("motion-tour", crate::onboarding::scenes::tour),
    ("motion-accounts", crate::onboarding::scenes::subscriptions),
    ("motion-usage", crate::settings::scenes::limits),
    ("motion-setup-usage", crate::settings::scenes::setup_limits),
    ("motion-local-setup", crate::onboarding::scenes::local_setup),
    ("motion-board", crate::hub::board::scenes::progress),
    ("motion-board-review", crate::hub::board::scenes::review),
    ("motion-studio", crate::hub::artifacts::scenes::studio_motion),
    ("motion-named-swarm", motion::named_swarm),
    ("motion-drive-history", crate::captains::drive::history_scene),
    ("motion-swarm", motion::swarm),
    ("motion-swarms", crate::swarms::scenes::progress),
    ("motion-swarm-filters", crate::swarms::scenes::filters),
    (
        "motion-batch-options",
        crate::captains::swarm::start::options_scene,
    ),
    ("motion-connection", crate::connection::scene_motion),
    // Export, import, backup (P3)
    ("motion-backup", motion::backup),
    ("motion-ssh", motion::ssh),
    ("motion-move", motion::moving),
    ("motion-batch-view", motion::batch_view),
    ("motion-batch-catch-up", crate::captains::swarm::scenes::catch_up),
    ("motion-pulls", motion::pulls),
    ("motion-pulls-guide", crate::pulls::scenes::motion_guide),
    (
        "motion-batch-review",
        crate::captains::swarm::scenes::review_results,
    ),
    ("motion-publish", motion::publish),
    ("motion-composer", crate::composer::scenes::multiline),
    ("motion-suggestion", crate::composer::scenes::suggestion_arrives),
    ("motion-references", crate::composer::scenes::references_arrive),
    ("motion-terminal-tabs", crate::terminal::scenes::tabs),
    ("motion-mentions", crate::composer::scenes::mentions_arrive),
    ("motion-compare", crate::composer::scenes::compare_picks),
    ("motion-working", motion::working),
    ("motion-groups", motion::groups),
    ("motion-builds", motion::builds),
    ("motion-machines", motion::machines::roles),
    ("motion-fleet-map", crate::fleet::map::scenes::motion),
    ("motion-baku", motion::machines::baku),
    ("motion-boat", motion::machines::boat),
    ("motion-3d", crate::three_d::scenes::motion),
    ("motion-diagnostics", motion::diagnostics),
    ("motion-prompt-link", motion::prompt_link),
    ("motion-import", crate::organize::import::pages),
    ("motion-relocate", crate::organize::relocate::motion_scene),
    // Dreaming (H8): real runs through A1's parts.
    ("motion-dream", crate::hub::dreams::scenes::motion),
    ("motion-dream-progress", crate::hub::dreams::scenes::progress),
    ("motion-memory-compare", crate::hub::memory::scenes::compare),
    // Batches (H10): real batches through A1's card.
    ("motion-batch", crate::captains::swarm::scenes::motion),
    ("dream-settled", crate::hub::dreams::scenes::settled),
    ("dreaming", crate::hub::dreams::scenes::dreaming),
    ("dream-partial", crate::hub::dreams::scenes::partial),
    ("dream-reverted", crate::hub::dreams::scenes::reverted),
    ("batch-settled", crate::captains::swarm::scenes::settled),
    ("batch-view", crate::captains::swarm::scenes::view),
    ("batch-view-settled", crate::captains::swarm::scenes::view_settled),
    ("batch-review", crate::captains::swarm::scenes::review),
    ("batch-start", crate::captains::swarm::scenes::start),
    ("batch-repos", crate::captains::swarm::scenes::repositories),
    ("hub", crate::hub::scenes::page),
    ("hub-waiting", crate::hub::scenes::waiting),
    ("hub-empty", crate::hub::scenes::empty),
    // Hub finish (H11)
    ("hub-threads", crate::hub::scenes::threads),
    ("hub-all", crate::hub::scenes::all_activity),
    ("hub-split", crate::hub::scenes::split),
    ("hub-overview", crate::hub::scenes::overview),
    ("motion-workspace", crate::hub::scenes::workspace_motion),
    ("hub-paused", crate::hub::scenes::paused),
    ("hub-decision", crate::hub::scenes::decision),
    ("hub-activity", crate::hub::scenes::activity),
    ("hub-activity-tools", crate::hub::scenes::tools),
    // Memory (H2)
    ("hub-memory", crate::hub::memory::scenes::rules),
    ("hub-memory-history", crate::hub::memory::scenes::history),
    ("hub-memory-habits", crate::hub::memory::scenes::habits),
    ("hub-memory-edit", crate::hub::memory::scenes::edit),
    // Artifacts (H5)
    ("hub-artifacts", crate::hub::artifacts::scenes::markdown),
    ("hub-artifacts-share", crate::hub::artifacts::scenes::share),
    ("hub-artifacts-shared", crate::hub::artifacts::scenes::shared),
    ("hub-artifacts-expanded", crate::hub::artifacts::scenes::expanded),
    ("hub-artifacts-picker", crate::hub::artifacts::scenes::picker),
    ("hub-artifacts-json", crate::hub::artifacts::scenes::json),
    ("hub-artifacts-image", crate::hub::artifacts::scenes::image),
    ("hub-artifacts-html", crate::hub::artifacts::scenes::html),
    // H1: the Artifact Studio
    ("hub-artifacts-studio", crate::hub::artifacts::scenes::studio_live),
    (
        "hub-artifacts-studio-full",
        crate::hub::artifacts::scenes::studio_full,
    ),
    (
        "hub-artifacts-studio-failed",
        crate::hub::artifacts::scenes::studio_failed,
    ),
    ("hub-artifacts-code", crate::hub::artifacts::scenes::code),
    ("hub-artifacts-empty", crate::hub::artifacts::scenes::empty),
    (
        "motion-artifact-comments",
        crate::hub::artifacts::scenes::comments,
    ),
    ("motion-artifacts-retry", crate::hub::artifacts::scenes::retry),
    ("swarms", crate::hub::scenes::sidebar),
    // Named swarms (H7)
    ("named-directory", crate::captains::scenes::directory),
    ("named-create", crate::captains::scenes::named_create),
    ("named-swarms", crate::captains::scenes::sidebar),
    ("named-swarm", crate::captains::scenes::page),
    ("named-swarm-drive", crate::captains::scenes::drive),
    ("named-swarm-create", crate::captains::scenes::create),
    // Automations
    ("automations", crate::hub::automation::scenes::list),
    ("automation-editor", crate::hub::automation::scenes::editor),
    ("automation-paused", crate::hub::automation::scenes::paused),
    // Board
    ("board", crate::hub::board::scenes::board),
    ("board-posts", crate::hub::board::scenes::posts),
    ("board-stale", crate::hub::board::scenes::stale_review),
    ("board-reply", crate::hub::board::scenes::reply),
    ("board-new-task", crate::hub::board::scenes::new_task),
    ("board-new-post", crate::hub::board::scenes::new_post),
    ("board-task", crate::hub::board::scenes::task_detail),
    ("board-empty", crate::hub::board::scenes::empty),
    // Settings and providers
    ("settings-directory", crate::settings::scenes::directory),
    ("settings-general", crate::settings::scenes::general),
    // Hub finish (H11)
    ("settings-swarms", crate::settings::scenes::swarms),
    ("settings-chat", crate::settings::scenes::chat),
    ("settings-threads", crate::settings::scenes::threads),
    ("settings-providers", crate::settings::scenes::providers),
    ("settings-providers-text", crate::settings::scenes::providers_text),
    (
        "settings-providers-custom",
        crate::settings::scenes::providers_custom,
    ),
    ("settings-tools-manage", crate::settings::scenes::tools_manage),
    // BYOK (K1)
    ("settings-accounts", crate::settings::scenes::accounts),
    (
        "settings-account-manager",
        crate::settings::scenes::account_manager,
    ),
    ("settings-subscriptions", crate::settings::scenes::subscriptions),
    ("settings-accounts-empty", crate::settings::scenes::accounts_empty),
    (
        "settings-accounts-failed",
        crate::settings::scenes::accounts_failed,
    ),
    ("settings-account-usage", crate::settings::scenes::account_usage),
    ("ob-account-usage", crate::settings::scenes::onboarding_usage),
    ("settings-accounts-key", crate::settings::scenes::accounts_add_key),
    (
        "settings-accounts-sign-in",
        crate::settings::scenes::accounts_sign_in,
    ),
    (
        "settings-accounts-signing-in",
        crate::settings::scenes::accounts_signing_in,
    ),
    (
        "settings-accounts-endpoint",
        crate::settings::scenes::accounts_endpoint,
    ),
    (
        "settings-accounts-manage",
        crate::settings::scenes::accounts_manage,
    ),
    (
        "settings-accounts-import",
        crate::settings::scenes::accounts_import,
    ),
    (
        "settings-sign-in-starting",
        crate::settings::scenes::sign_in_starting,
    ),
    (
        "settings-accounts-choose",
        crate::settings::scenes::accounts_choose,
    ),
    ("settings-accounts-codex", crate::settings::scenes::accounts_codex),
    (
        "settings-sign-in-expired",
        crate::settings::scenes::sign_in_expired,
    ),
    ("settings-sign-in-code", crate::settings::scenes::sign_in_code),
    ("settings-sign-in-paste", crate::settings::scenes::sign_in_paste),
    ("settings-sign-in-done", crate::settings::scenes::sign_in_done),
    ("settings-sign-in-failed", crate::settings::scenes::sign_in_failed),
    ("settings-tools", crate::settings::scenes::tools),
    ("settings-tools-add", crate::settings::scenes::tools_add),
    ("settings-source-control", crate::settings::scenes::source_control),
    ("settings-diffs", crate::settings::scenes::diffs),
    ("settings-diffs-split", crate::settings::scenes::diffs_split),
    (
        "settings-repositories-limit",
        crate::settings::scenes::repositories_limit,
    ),
    ("settings-worktrees", crate::settings::scenes::worktrees),
    ("settings-repositories", crate::settings::scenes::repositories),
    (
        "settings-repositories-edit",
        crate::settings::scenes::repositories_edit,
    ),
    ("settings-machines", crate::settings::scenes::machines),
    (
        "settings-machines-limits",
        crate::settings::scenes::machine_limits,
    ),
    // Export, import, backup (P3)
    ("settings-backups", crate::settings::scenes::backups),
    (
        "settings-backups-running",
        crate::settings::scenes::backups_running,
    ),
    ("settings-backups-first", crate::settings::scenes::backups_first),
    (
        "settings-backups-exported",
        crate::settings::scenes::backup_exported,
    ),
    // Issues agents file (I1)
    ("fleet-issues", crate::feedback::scenes::issues),
    ("fleet-issues-page", crate::feedback::scenes::issue_page),
    ("fleet-issues-activation", crate::feedback::scenes::activation),
    ("fleet-issues-decision", crate::queue::scenes::cleanup),
    ("fleet-issues-waiting", crate::feedback::scenes::waiting),
    ("fleet-issues-queued", crate::feedback::scenes::queued),
    ("fleet-issues-off", crate::feedback::scenes::off),
    ("fleet-issues-fixing", crate::feedback::scenes::fixing),
    ("fleet-issues-fixed", crate::feedback::scenes::fixed),
    ("fleet-issues-empty", crate::feedback::scenes::issues_empty),
    ("fleet-issues-assigned", crate::feedback::scenes::issue_assigned),
    ("fleet-issues-task", crate::feedback::scenes::issue_task_done),
    ("motion-issues", crate::feedback::scenes::motion),
    // Portable secrets (K2)
    ("settings-secrets", crate::settings::scenes::secrets),
    ("settings-secrets-add", crate::settings::scenes::secrets_add),
    ("settings-secrets-access", crate::settings::scenes::secrets_access),
    (
        "settings-secrets-revoked",
        crate::settings::scenes::secrets_revoked,
    ),
    ("settings-secrets-helper", crate::settings::scenes::secrets_helper),
    ("settings-secrets-locked", crate::settings::scenes::secrets_locked),
    ("settings-secrets-moved", crate::settings::scenes::secrets_moved),
    (
        "settings-secrets-replace",
        crate::settings::scenes::secrets_replace,
    ),
    // Auto-updates (U7)
    ("settings-updates", crate::settings::scenes::updates),
    ("settings-update-app", crate::settings::scenes::updates_app),
    (
        "settings-update-construct",
        crate::settings::scenes::updates_construct,
    ),
    ("settings-update-all", crate::settings::scenes::updates_all),
    ("settings-update-retry", crate::settings::scenes::updates_retry),
    (
        "settings-update-running",
        crate::settings::scenes::updates_running,
    ),
    ("settings-updates-no-clock", |s| {
        crate::settings::scenes::updates(s);
        s.sidebar.clock = None;
    }),
    ("settings-updates-ready", crate::settings::scenes::updates_ready),
    (
        "settings-updates-building",
        crate::settings::scenes::updates_building,
    ),
    ("motion-updates", crate::settings::scenes::updates_motion),
    (
        "settings-updates-following",
        crate::settings::scenes::updates_following,
    ),
    // Diagnostics (N3/S5)
    ("settings-slack", crate::settings::scenes::slack),
    ("settings-slack-picker", crate::settings::scenes::slack_picker),
    ("settings-diagnostics", crate::settings::scenes::diagnostics),
    (
        "settings-diagnostics-report",
        crate::settings::scenes::diagnostics_report,
    ),
    // Roles (O2)
    ("settings-this-mac", crate::settings::scenes::this_mac),
    (
        "settings-this-mac-change",
        crate::settings::scenes::this_mac_change,
    ),
    (
        "settings-this-mac-confirm",
        crate::settings::scenes::this_mac_confirm,
    ),
    ("settings-usage", crate::settings::scenes::usage),
    ("settings-usage-empty", crate::settings::scenes::usage_empty),
    ("settings-prices", crate::settings::scenes::prices),
    // Dogfood follow-ups (F3)
    ("settings-machines-fixed", crate::settings::scenes::machines_fixed),
    ("settings-keybindings", crate::settings::scenes::keybindings),
    (
        "settings-keybindings-empty",
        crate::settings::scenes::keybindings_empty,
    ),
    (
        "settings-keybindings-restore",
        crate::settings::scenes::keybindings_restore,
    ),
    ("settings-appearance", crate::settings::scenes::appearance),
    (
        "settings-appearance-pictures",
        crate::settings::scenes::appearance_pictures,
    ),
    ("settings-search", crate::settings::scenes::search),
    // terminal
    ("terminal-prompt", crate::terminal::scenes::prompt),
    ("terminal-tests", crate::terminal::scenes::tests),
    ("terminal-colours", crate::terminal::scenes::colours),
    ("terminal-split", crate::terminal::scenes::split),
    // Outbox and the decision queue
    ("inbox-queue", crate::queue::scenes::inbox),
    ("inbox-question", crate::queue::scenes::question),
    ("inbox-brief", crate::queue::scenes::catch_up),
    ("inbox-held", crate::queue::scenes::held),
    ("settings-notifications", crate::queue::scenes::settings),
    ("settings-notifications-hours", crate::settings::scenes::hours),
    // Approvals
    ("approval-command", crate::approvals::scenes::approval_command),
    ("approval-offline", crate::approvals::scenes::approval_offline),
    ("approval-edit", crate::approvals::scenes::approval_edit),
    (
        "approval-edit-expanded",
        crate::approvals::scenes::approval_edit_expanded,
    ),
    ("question", crate::approvals::scenes::question),
    ("question-single", crate::approvals::scenes::question_single),
    // Agent questions (U6)
    ("question-files", crate::approvals::scenes::question_files),
    ("requests-resolved", crate::approvals::scenes::resolved),
    ("mode-picker", crate::approvals::scenes::mode_picker),
    ("trust", crate::approvals::scenes::trust),
    // Composer
    ("prompt-link", crate::prompt_links::scene),
    ("prompt-review", crate::prompt_links::review_scene),
    ("composer-suggestion", crate::composer::scenes::suggestion),
    ("composer-goal", crate::composer::scenes::goal),
    ("composer-compare", crate::composer::scenes::compare),
    ("composer-idle", crate::composer::scenes::idle),
    ("composer-pr", crate::composer::scenes::pull_reference),
    ("composer-pr-history", crate::composer::scenes::past_pulls),
    ("composer-mention", crate::composer::scenes::mention),
    ("composer-mentions", crate::composer::scenes::mixed_mentions),
    // `$` skills (U6)
    ("composer-skills", crate::composer::scenes::skills),
    // Context chips (U6)
    ("composer-context", crate::composer::scenes::context),
    // Usage limits (U6)
    ("composer-limits", crate::composer::scenes::limits),
    (
        "composer-limits-resuming",
        crate::composer::scenes::limits_resuming,
    ),
    // Host picker (U6)
    ("host-picker", crate::machines::scenes::host_picker),
    // Self-update (U6)
    ("machines-versions", crate::machines::scenes::versions),
    ("machines-update", crate::machines::scenes::update),
    ("composer-models", crate::composer::scenes::models),
    ("composer-logins", crate::composer::scenes::logins),
    ("composer-logins-reduced", |s| {
        crate::composer::scenes::logins(s);
        s.settings.device.entries.push(ftll_protocol::settings::Entry {
            key: "appearance.motion".into(),
            level: Default::default(),
            value: "reduced".into(),
        });
    }),
    ("composer-login-running", crate::composer::scenes::login_running),
    ("composer-login-missing", crate::composer::scenes::login_missing),
    ("composer-queue", crate::composer::scenes::queue),
    ("motion-queue-changes", crate::composer::scenes::queue_changes),
    ("motion-delivery", crate::composer::scenes::delivery_retry),
    ("motion-retry-limit", crate::composer::scenes::retry_limit),
    ("composer-queue-slot", crate::composer::scenes::queue_slot),
    ("composer-queue-paused", crate::composer::scenes::queue_paused),
    ("composer-queue-returned", crate::composer::scenes::queue_returned),
    ("composer-attachments", crate::composer::scenes::attachments),
    ("composer-undelivered", crate::composer::scenes::undelivered),
    // Projects and scripts
    ("clone-dialog", crate::scripts::scenes::clone_dialog),
    ("clone-github", crate::scripts::scenes::clone_github),
    ("clone-limited", crate::scripts::scenes::clone_limited),
    ("clone-destination", crate::scripts::scenes::clone_destination),
    ("clone-progress", crate::scripts::scenes::clone_progress),
    ("scripts-menu", crate::scripts::scenes::menu),
    ("script-running", crate::scripts::scenes::running),
    ("restore-confirm", crate::scripts::scenes::restore),
    ("review-comments", crate::scripts::scenes::review),
    // Organize (N1)
    ("snooze-custom", crate::organize::scenes::snooze),
    ("snooze-custom-refused", crate::organize::scenes::snooze_refused),
    ("thread-copy-menu", crate::organize::scenes::copy_menu),
    ("rename-thread", crate::organize::scenes::rename),
    ("archive-thread", crate::organize::scenes::archive),
    ("sidebar-working", crate::organize::scenes::working),
    ("sidebar-groups", crate::organize::scenes::groups),
    ("import-conversation", crate::organize::import::scene),
    ("move-project", crate::organize::relocate::scene),
    ("group-dialog", crate::organize::scenes::group_dialog),
    ("project-identity", crate::organize::identity::scene),
    ("project-identity-edit", crate::organize::identity::edit_scene),
    // New and publish (N1)
    ("new-project", crate::create::scenes::new_project),
    ("publish", crate::create::scenes::publish),
    ("publish-owners", crate::create::scenes::publish_owners),
    ("publish-hooks", crate::create::scenes::publish_hooks),
    ("published", crate::create::scenes::published),
];

/// The moment fixture activity is stamped from, in ms.
pub(crate) const SCENE_EPOCH: i64 = 1_765_000_000_000;

pub(crate) fn connected(s: &mut State) {
    s.apply(Update::Connected {
        machine: EXAMPLE_HOST.into(),
        log: "log_demo".into(),
    });
    // Rows say how long ago, so scenes read the time from their own data, not the clock.
    s.sidebar.clock = Some(SCENE_EPOCH + 4 * 3_600_000);
    // A snapshot can't capture the OS's glass: draw a wallpaper behind the window and emulate
    // the blur over it.
    if s.appearance.look.glass != ftll_design::theme::wallpaper::Glass::Solid
        && s.appearance.look.emulate.is_none()
    {
        s.appearance.look.emulate = Some(ftll_design::theme::wallpaper::Wallpaper::Colourful);
    }
}

pub fn empty(s: &mut State) {
    connected(s);
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(0),
            projects: vec![],
            threads: vec![],
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    });
}

pub fn empty_texture_off(s: &mut State) {
    empty(s);
    s.appearance.texture = crate::theme::Texture::Off;
}

fn project(id: &str, name: &str) -> Project {
    Project {
        id: id.into(),
        name: name.into(),
        path: format!("/Users/you/src/{name}"),
        created_at: 0,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    }
}

// Hub core
pub(crate) fn scene_thread(id: &str, project: &str, title: &str, status: ThreadStatus) -> Thread {
    thread(id, project, title, status)
}

pub(crate) fn thread(id: &str, project: &str, title: &str, status: ThreadStatus) -> Thread {
    Thread {
        group: None,
        id: id.into(),
        project: project.into(),
        title: title.into(),
        backend: "opencode".into(),
        model: Some("opencode/big-pickle".into()),
        variant: None,
        status,
        created_at: 0,
        updated_at: SCENE_EPOCH,
        sidebar: Default::default(),
        workspace: None,
        pr: None,
        issue: None,
        machine: None,
        runtime_mode: Default::default(),
        grants: Vec::new(),
        project_config: true,
        resume_at: None,
        login: Default::default(),
        activity: None,
        forked_from: None,
    }
}

pub fn projects(s: &mut State) {
    projects_with_thread(
        s,
        thread(
            "t-stream",
            "p-ftll",
            "Stream replies into the transcript",
            ThreadStatus::Running,
        ),
    );
}

pub(crate) fn projects_with_thread(s: &mut State, first: Thread) {
    connected(s);
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            seq: Seq(9),
            projects: vec![project("p-ftll", "ftll"), project("p-site", "website")],
            threads: vec![
                first,
                thread("t-sqlite", "p-ftll", "Event log in SQLite", ThreadStatus::Idle),
                thread(
                    "t-proto",
                    "p-ftll",
                    "Split the protocol into modules",
                    ThreadStatus::Idle,
                ),
                thread(
                    "t-copy",
                    "p-site",
                    "Tighten the landing page copy",
                    ThreadStatus::Idle,
                ),
            ],
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
        }),
    });
}

fn item(id: &str, ordinal: u64, status: ItemStatus, body: TurnItemBody) -> TurnItem {
    TurnItem {
        id: id.into(),
        thread: "t-stream".into(),
        run: Some("r1".into()),
        ordinal,
        status,
        body,
        parent: None,
        started_at: None,
        ended_at: None,
    }
}

pub fn streaming(s: &mut State) {
    projects(s);
    s.selected = Some("t-stream".into());
    let items = vec![
        item(
            "i1",
            0,
            ItemStatus::Completed,
            TurnItemBody::UserMessage {
                text: "Where do streamed text deltas get coalesced, and how often do they flush?".into(),
                attachments: Vec::new(),
            },
        ),
        item(
            "i2",
            1,
            ItemStatus::Completed,
            TurnItemBody::Reasoning {
                text: "Looking at the OpenCode backend's event pump.".into(),
                streaming: false,
            },
        ),
        item(
            "i3",
            2,
            ItemStatus::Completed,
            TurnItemBody::CommandExecution {
                command: "rg -n Coalescer crates/".into(),
                output: Some("crates/ftll-opencode/src/coalesce.rs:12".into()),
                exit_code: Some(0),
            },
        ),
        item(
            "i4",
            3,
            ItemStatus::Running,
            TurnItemBody::AssistantMessage {
                text: "Deltas are joined in **`ftll-opencode`** before they reach the daemon:\n\n\
                       1. `Coalescer::push` appends a delta to the one it holds when both are for the same item.\n\
                       2. Anything else releases the held delta first, so order is kept.\n\
                       3. The pump flushes every `33 ms`, about two frames at 60 Hz, so"
                    .into(),
                streaming: true,
            },
        ),
    ];
    s.apply(Update::Stream {
        topic: Topic::Thread("t-stream".into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(9),
            thread: thread(
                "t-stream",
                "p-ftll",
                "Stream replies into the transcript",
                ThreadStatus::Running,
            ),
            runs: vec![Run {
                login: None,
                id: "r1".into(),
                thread: "t-stream".into(),
                status: RunStatus::Running,
                started_at: 0,
                ended_at: None,
            }],
            items,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
}
