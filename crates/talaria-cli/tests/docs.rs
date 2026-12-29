//! User documentation checks. Missing pages fail with a named message.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use talaria_tui::keys::{Action, KeyContext, KeyMap, ModelAction};

const GUIDE: &str = "docs/guide.md";
const KEYS: &str = "docs/keybindings.md";
const CONFIG: &str = "docs/configuration.md";
const REMOTE: &str = "docs/remote-gateways.md";
const PRIVACY: &str = "docs/privacy.md";
const SECURITY: &str = "SECURITY.md";
const CONTRIBUTING: &str = "CONTRIBUTING.md";
const MIGRATION: &str = "docs/migrating-from-0.6.5.md";
const PRINT_GUIDE: &str = "docs/print-mode-in-scripts.md";
const COMPARISON: &str = "docs/coming-from-other-agents.md";
const EXTERNAL: &str = "docs/external-agents.md";
const SUMMARY: &str = "docs/SUMMARY.md";
const STATUS_LINE: &str = "docs/formats/status-line.md";
const CONTRACT_ADR: &str = "platform-specs/04-architecture/adrs/0008-protocol-types-are-generated-from-the-hermes-contract.md";
/// The JSON Schema of the 0.6.x theme files. Talaria 1.0 themes are TOML files.
const RETIRED_THEME_SCHEMA: &str = "formats/stored-theme.schema.json";
const INTERNAL: [&str; 7] = [
    "handoff",
    "engineering-journal",
    "analysis",
    "acceptance",
    "explorations",
    "agents",
    "fixtures",
];

const GUIDE_HEADINGS: [&str; 11] = [
    "## What Talaria is",
    "## Install",
    "## Before you start",
    "## Your first session",
    "## Working in a session",
    "## Many sessions at once",
    "## Settings",
    "## Workflows",
    "## Scripts and automation",
    "## When something goes wrong",
    "## Where things live",
];

const MIGRATION_HEADINGS: [&str; 8] = [
    "## Who this is for",
    "## Staying on 0.6.5 for now",
    "## Installing 0.7.0 next to 0.6.5",
    "## Your config file",
    "## Your status-line command",
    "## Your theme",
    "## What no longer exists",
    "## Going back to 0.6.5",
];

#[test]
fn failure_inspection_docs_cover_the_local_slice_and_disabled_recording() {
    for file in [GUIDE, "docs/terminal-ui.md"] {
        let page = read(&root(), file);
        for phrase in ["What happened?", "talaria flight slice", "--no-flight"] {
            assert!(page.contains(phrase), "{file} needs {phrase}");
        }
    }
}

#[test]
fn hyper_is_linked_from_current_guides_and_the_historical_page() {
    for file in ["README.md", GUIDE] {
        assert!(read(&root(), file).contains("workflows/hyper.md"), "{file}");
    }
    assert!(read(&root(), "docs/workflows/hivecode.md").contains("](hyper.md)"));
    let page = read(&root(), "docs/workflows/hyper.md");
    for term in [
        "--hyper",
        "/hyper on",
        "/hyper <prompt>",
        "Mentioning `hyper` in a plain prompt leaves it in chat",
        "/hyper reinstall",
        "/hyper from-plan",
        "Hyper plan",
    ] {
        assert!(page.contains(term), "{term}");
    }
    for file in [
        GUIDE,
        CONFIG,
        KEYS,
        "docs/workflows/builtins.md",
        "docs/workflows/runner.md",
        "docs/workflows/hyper.md",
        "docs/terminal-ui.md",
        "docs/herdr-seat.md",
    ] {
        assert!(
            !read(&root(), file).to_lowercase().contains("hivecode"),
            "{file}"
        );
    }
}

#[test]
fn readme_leads_with_a_preview_and_three_steps_to_start() {
    let readme = read(&root(), "README.md");
    assert!(
        !readme
            .split_whitespace()
            .any(|word| word.trim_matches('`') == "cargo"),
        "move Cargo commands to {CONTRIBUTING}"
    );
    let headings = [
        "## Install",
        "## Why Talaria",
        "## Coming from Claude Code or Codex",
        "## Read next",
    ];
    assert_eq!(heading_sequence(&readme, &headings), headings);
    let (intro, _) = readme.split_once("<!-- hermes-compat:start -->").unwrap();
    assert!(intro.lines().any(|line| {
        line.starts_with("![") && line.ends_with("](docs/images/answer-and-diff.svg)")
    }));
    let install = section_until_next_h2(&readme, "## Install").unwrap();
    for step in ["1. ", "2. ", "3. "] {
        assert!(install.lines().any(|line| line.starts_with(step)), "{step}");
    }
    let links = link_targets_in(&readme);
    for page in [PRINT_GUIDE, CONTRIBUTING] {
        assert!(links.iter().any(|link| link == page), "link to {page}");
    }
}

#[test]
fn why_talaria_links_each_bullet_to_a_user_guide() {
    let root = root();
    let readme = read(&root, "README.md");
    let why = section_until_next_h2(&readme, "## Why Talaria").expect("Why Talaria section");
    let bullets: Vec<_> = why
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ "))
        .collect();
    assert!(!bullets.is_empty(), "Why Talaria needs linked bullets");
    for bullet in bullets {
        assert!(
            link_targets_in(bullet).iter().any(|link| {
                let path = link.split('#').next().unwrap();
                path.starts_with("docs/")
                    && !path.starts_with("docs/handoff/")
                    && path.ends_with(".md")
                    && root.join(path).is_file()
            }),
            "missing user guide link in {bullet}"
        );
    }
}

#[test]
fn contributing_links_the_rules_and_explains_workspace_checks() {
    let guide = read(&root(), CONTRIBUTING);
    let links = link_targets_in(&guide);
    assert!(links.iter().any(|link| link == "AGENTS.md"));
    for term in [
        "cargo build --workspace",
        "cargo nextest run --workspace",
        "cargo test --workspace --doc",
        "cargo llvm-cov nextest --workspace",
        "--fail-under-lines 80",
        "## Workspace",
    ] {
        assert!(guide.contains(term), "{CONTRIBUTING} is missing {term}");
    }
}

#[test]
fn read_next_links_to_remote_gateways() {
    let readme = read(&root(), "README.md");
    let next = section_until_next_h2(&readme, "## Read next").expect("Read next section");
    assert!(next.contains(&format!("[Remote gateways]({REMOTE})")));
    assert!(link_targets_in(&next).iter().any(|link| link == REMOTE));
}

#[test]
fn remote_guide_covers_listeners_and_current_launch_modes() {
    let guide = read(&root(), REMOTE);
    let text = guide.split_whitespace().collect::<Vec<_>>().join(" ");
    for term in [
        "Hermes 1.0",
        "dashboard.public_url",
        "hermes webapp",
        "webapp.enabled",
        "webapp.port",
        "webapp.public_url",
        "hermes serve",
        "dashboard.sessions",
        "relay",
        "browser must be able to reach",
        "native_pkce",
        "session_authority",
        "talaria doctor --remote work",
        "[remotes.work]",
        "talaria --remote work --cwd /srv/project",
        "talaria --remote work -p",
        "talaria --remote work --bg",
        "talaria workflow --local",
    ] {
        assert!(text.contains(term), "{REMOTE} must cover {term}");
    }
    assert!(!text.contains("A standalone dashboard listener cannot serve"));
    assert!(!text.contains("Its port is random at each gateway start"));
    let matrix = section_until_next_h2(&guide, "## What works remotely").expect("remote matrix");
    for term in [
        "File attachments",
        "path only",
        "image.attach_bytes",
        "remote_audio = true",
        "talaria doctor --remote",
        "talaria workflow --remote",
        "--print",
        "--bg",
    ] {
        assert!(matrix.contains(term), "missing remote capability {term}");
    }
    assert!(matrix.lines().filter(|line| line.starts_with('|')).count() >= 22);
}

#[test]
fn remote_release_check_selects_one_live_round_trip_and_checks_folders_separately() {
    let guide = read(&root(), REMOTE);
    let text = guide.split_whitespace().collect::<Vec<_>>().join(" ");
    for term in [
        "TALARIA_LIVE_REMOTE=<name> TALARIA_LIVE_PROFILE=fixture TALARIA_LIVE_REQUIRE=1 cargo test --locked -p hermes-client --test integration -- --ignored --exact live_remote::live_remote_attach_and_round_trip",
        "TALARIA_LIVE_PROFILE=default",
        "sh tools/release/rc.sh run --class operator --only live-remote",
        "1 passed",
        "SKIPPED",
        "omits `cwd`",
        "without `--cwd`",
    ] {
        assert!(text.contains(term), "{REMOTE} must explain {term}");
    }
    assert!(!text.contains("--test live_remote"));
}

#[test]
fn startup_profile_overrides_and_recovery_are_documented() {
    for file in [CONFIG, REMOTE] {
        let doc = read(&root(), file);
        for term in [
            "default_profile",
            "--local",
            "talaria workflow --local",
            "--profile default",
            "/profiles",
            "`D`",
        ] {
            assert!(doc.contains(term), "{file} does not explain {term}");
        }
    }
    assert!(read(&root(), KEYS).contains("`profiles_set_default`"));
}

#[test]
fn interactive_host_management_is_documented() {
    for file in [CONFIG, REMOTE] {
        let doc = read(&root(), file);
        for term in ["`/hosts`", "`/remotes`", "`default_remote`", "`@local`"] {
            assert!(doc.contains(term), "{file} does not explain {term}");
        }
    }
    let keys = read(&root(), KEYS);
    let hosts = section_until_next_h2(&keys, "## Hosts keys").expect("hosts key section");
    for term in ["Ctrl+U", "Tab", "Shift+Tab", "Enter", "Esc"] {
        assert!(hosts.contains(term), "{KEYS} does not explain {term}");
    }
}

#[test]
fn messaging_handoff_and_destination_summary_are_documented() {
    let file = "docs/terminal-ui.md";
    let doc = read(&root(), file);
    let handoff = section_until_next_h2(&doc, "## Hand off a session to messaging")
        .expect("messaging handoff section");
    for term in [
        "`/handoff`",
        "`/handoff <platform>`",
        "one summary turn on the destination platform",
        "uses tokens",
    ] {
        assert!(handoff.contains(term), "{file} does not explain {term}");
    }
}

#[test]
fn required_pages_exist_with_headings() {
    let root = root();
    for (file, why) in [
        (GUIDE, "the three new pages do not exist"),
        (KEYS, "the three new pages do not exist"),
        (MIGRATION, "the three new pages do not exist"),
    ] {
        assert!(root.join(file).is_file(), "{file} does not exist: {why}");
    }
    assert!(root.join(CONFIG).is_file(), "{CONFIG} does not exist");
    let guide = read(&root, GUIDE);
    assert_eq!(
        heading_sequence(&guide, &GUIDE_HEADINGS),
        GUIDE_HEADINGS.to_vec(),
        "{GUIDE}:1: guide headings are missing or out of order"
    );
    let migration = read(&root, MIGRATION);
    assert_eq!(
        heading_sequence(&migration, &MIGRATION_HEADINGS),
        MIGRATION_HEADINGS.to_vec(),
        "{MIGRATION}:1: migration headings are missing or out of order"
    );
    let keys = read(&root, KEYS);
    assert!(
        keys.lines().any(|line| line.trim() == "## Composer keys"),
        "{KEYS}:1: ## Composer keys is missing"
    );
}

#[test]
fn product_descriptions_match_the_rust_client() {
    let root = root();
    let claude = read(&root, "CLAUDE.md");
    let agents = read(&root, "AGENTS.md");
    let readme = read(&root, "README.md");
    assert_eq!(
        claude.lines().next(),
        Some("@AGENTS.md"),
        "CLAUDE.md must import AGENTS.md on its first line"
    );
    assert!(
        !agents.contains("placeholder"),
        "AGENTS.md product sentence"
    );
    assert!(
        !readme.contains("being rewritten"),
        "README.md product sentence"
    );
    assert!(
        readme.contains("Talaria is a Rust terminal client for the Hermes agent gateway."),
        "README.md replacement"
    );
    let checks =
        "cargo fmt --check\ncargo clippy --all-targets -- -D warnings\ncargo test --workspace\n";
    assert!(agents.contains(checks), "AGENTS.md Checks");
}

#[test]
fn corrected_records_match_the_code() {
    let root = root();
    let adr = read(
        &root,
        "platform-specs/04-architecture/adrs/0013-optional-layout-uses-a-full-screen-workspace.md",
    );
    let queued = read(&root, "docs/engineering-journal/QUEUED.md");
    let archive = read(&root, "docs/engineering-journal/ARCHIVE.md");
    let terminal = read(&root, "docs/terminal-ui.md");
    let themes = read(&root, "docs/formats/vscode-theme-import.md");
    let remote = read(&root, REMOTE);
    let guide = read(&root, "docs/guide.md");
    let keys = read(&root, "docs/keybindings.md");
    let present = [
        (&adr, "The recovery route for the session is"),
        (&adr, "`talaria --resume <id>`"),
        (&adr, "SessionState::from_snapshot"),
        (&adr, "a process crash can lose it"),
        (&keys, "## Slash command palette\n"),
        (
            &terminal,
            "relative to the session folder at the start of the call",
        ),
        (&terminal, "at most one result fact"),
        (&terminal, "A refusal takes one line"),
        (&terminal, "The pager still shows the full arguments"),
        (&terminal, "the price as input/output per million tokens"),
        (&terminal, "`effort low–high`"),
        (&terminal, "`fast`, `free`, a plan multiplier such as `2×`"),
        (&terminal, "`no plan usage`"),
        (
            &terminal,
            "the extra tags go first, then the effort summary, then the price",
        ),
        (&terminal, "a row keeps only the name and one badge or tag"),
        (&terminal, "A tag is dropped before a name is shortened"),
        (&terminal, "A switch counts once Hermes applies it"),
        (
            &terminal,
            "is applied to the file's latest contents, so two Talaria\nwindows keep each other's",
        ),
        (&terminal, "A `Recent` group leads the All view"),
        (
            &terminal,
            "the last five models you switched to on this profile, newest first",
        ),
        (&terminal, "Loading models from Hermes"),
        (&themes, "This client does not provide"),
        (&themes, "## Input and resolution rules"),
        (
            &remote,
            "Print and background commands never open a browser.",
        ),
        (&remote, "`--print`"),
        (&remote, "`--bg`"),
        (&remote, "`--worktree`"),
        (&remote, "`--name`"),
        (&remote, "exits 2"),
        (
            &guide,
            "This session runs its commands in a container, so Hermes keeps no checkpoints of its files.",
        ),
        (
            &guide,
            "Hermes runs this session in a separate worker and cannot list its processes.",
        ),
        (
            &guide,
            "the session runs in a separate worker that Talaria cannot reach",
        ),
        (&queued, "`idle`, `working`, `blocked`"),
        (
            &archive,
            "~~Bind the completed picker surfaces to the theme catalogue~~",
        ),
        (
            &archive,
            "~~Map active skin tokens into `PagerTheme`, `SideTheme`, and `ChecklistStyle` (`#213` C-6)~~",
        ),
        (&archive, "~~Add the sub-agent monitor~~"),
        (&archive, "~~Attach to a remote (gated) gateway~~"),
        (
            &archive,
            "### I-106. A recording of `session.resume` after a turn that edited a file",
        ),
        (
            &queued,
            "### Add Zellij pane-attention reporting alongside Herdr",
        ),
    ];
    for (text, needle) in present {
        assert!(text.contains(needle), "{needle}");
    }
    let absent = [
        (
            &adr,
            "Nothing that finishes while the workspace is on is lost.",
        ),
        (&terminal, "separate planned work"),
        (&terminal, "A row shows at most one"),
        (&terminal, "carries neither"),
        (&themes, "talaria theme import FILE"),
        (&themes, "talaria theme fetch REF"),
        (&themes, "talaria theme search QUERY"),
        (&themes, "/theme fetch <source>"),
        (&queued, "precedes theme files"),
        (&queued, "retain their built-in light/dark defaults"),
        (&queued, "currently holds only"),
        (&queued, "`working`, `blocked`, `done`, `idle`"),
        (&queued, "### ~~Add Zellij"),
        (&terminal, "A switch counts once Hermes accepts it"),
    ];
    for (text, needle) in absent {
        assert!(!text.contains(needle), "{needle}");
    }
}

/// `text` with every run of white space as one space, so that a sentence matches however its
/// lines are wrapped.
fn unwrapped(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn retired_stored_theme_schema_is_gone_and_unlinked() {
    let root = root();
    let schema = root.join("docs").join(RETIRED_THEME_SCHEMA);
    assert!(!schema.exists(), "{RETIRED_THEME_SCHEMA} describes 0.6.x");
    for page in [
        "README.md",
        "llms.txt",
        "docs/00-index.md",
        "docs/themes.md",
        "docs/theme-tokens.md",
        MIGRATION,
        SUMMARY,
    ] {
        assert!(!read(&root, page).contains("stored-theme"), "{page}");
    }
}

#[test]
fn status_line_page_names_version_4_as_the_next_bump() {
    let page = read(&root(), STATUS_LINE);
    assert!(
        page.lines().any(|line| line == "Version: 3"),
        "{STATUS_LINE} is at version 3"
    );
    let text = unwrapped(&page);
    for sentence in [
        "do not change without a `version: 4` bump",
        "Accept `version` 2 or higher and ignore fields you do not know",
    ] {
        assert!(text.contains(sentence), "{STATUS_LINE}: {sentence}");
    }
    assert!(
        !text.contains("without a `version: 3` bump"),
        "{STATUS_LINE} is at version 3 already"
    );
}

#[test]
fn contract_decision_keeps_its_history_and_amends_clauses_1_and_4() {
    let adr = read(&root(), CONTRACT_ADR);
    let (decision, amendment) = adr
        .split_once("\n## Amendment, 2026-12-23")
        .unwrap_or_else(|| panic!("{CONTRACT_ADR}: missing amendment"));
    let decision = unwrapped(decision);
    for original in [
        "Accepted: 2026-10-23",
        "1. Talaria pins a Hermes release (the stable channel) and vendors that release's \
         contract file. The pin is v0.22.3 or later:",
        "4. A scheduled CI job regenerates against the newest Hermes stable release and fails on \
         breaking changes; bumping the pin is an ordinary pull request.",
    ] {
        assert!(decision.contains(original), "{CONTRACT_ADR}: {original}");
    }
    let amendment = unwrapped(amendment);
    for statement in [
        "**Clause 1",
        "Talaria does not pin Hermes",
        "The oldest supported release is v0.23.0",
        "**Clause 4",
        "The weekly drift job reports a change and does not fail",
    ] {
        assert!(amendment.contains(statement), "{CONTRACT_ADR}: {statement}");
    }
}

#[test]
fn configuration_guide_counts_the_key_actions_it_lists_and_leaves_out() {
    let root = root();
    let guide = read(&root, CONFIG);
    let keybindings = read(&root, KEYS);
    let blocks: Vec<&str> = guide
        .split("```toml\n")
        .skip(1)
        .map(|rest| rest.split_once("\n```").expect("closed block").0)
        .collect();
    assert_eq!(blocks.len(), 1, "{CONFIG} has one toml block");
    let keys = blocks[0].split_once("[keys]\n").expect("a keys table").1;
    let keys = keys.split("\n[").next().unwrap();
    let names = |lines: &mut dyn Iterator<Item = &str>| -> BTreeSet<String> {
        lines
            .filter_map(|line| line.split_once(" = "))
            .map(|(name, _)| name.trim().to_owned())
            .collect()
    };
    let active = names(&mut keys.lines().filter(|line| !line.starts_with('#')));
    let commented = names(&mut keys.lines().filter_map(|line| line.strip_prefix('#')));
    let inline: BTreeSet<String> = active.union(&commented).cloned().collect();
    let actions: BTreeSet<String> = Action::ALL
        .iter()
        .map(|action| action.config_name().to_owned())
        .collect();
    let model: BTreeSet<String> = ModelAction::ALL
        .iter()
        .map(|action| action.config_name().to_owned())
        .collect();
    let single_screen = inline.difference(&actions).count();
    let elsewhere: Vec<&String> = actions.difference(&inline).collect();
    assert!(inline.is_disjoint(&model), "the model picker names moved");
    for name in &model {
        assert!(guide.contains(&format!("`{name}`")), "{CONFIG}: {name}");
    }
    for name in &actions {
        assert!(keybindings.contains(&format!("`{name}`")), "{KEYS}: {name}");
    }

    let total = actions.len() + model.len() + single_screen;
    let text = unwrapped(&guide);
    for sentence in [
        format!("`[keys]` accepts {total} action names"),
        format!(
            "The default block holds {} of them: {} set to their default keys and {} as a comment",
            inline.len(),
            active.len(),
            commented.len()
        ),
        format!("all {single_screen} names that belong to a single screen"),
        format!("{} model picker names", model.len()),
        format!(
            "{} names that only [keybindings](keybindings.md) lists",
            elsewhere.len()
        ),
        format!(
            "[Keybindings](keybindings.md) lists {} names",
            actions.len()
        ),
    ] {
        assert!(text.contains(&sentence), "{CONFIG}: {sentence}");
    }
    assert_eq!(
        (total, inline.len(), active.len(), commented.len()),
        (409, 374, 373, 1)
    );
    assert_eq!(
        (model.len(), elsewhere.len(), single_screen, actions.len()),
        (9, 26, 147, 253)
    );
}

#[test]
fn privacy_and_security_are_linked_from_entry_points() {
    let root = root();
    for (file, privacy, security) in [
        ("README.md", PRIVACY, SECURITY),
        ("docs/00-index.md", "privacy.md", "../SECURITY.md"),
        (CONFIG, "privacy.md", "../SECURITY.md"),
    ] {
        let links = link_targets_in(&read(&root, file));
        for target in [privacy, security] {
            assert!(
                links.iter().any(|link| link == target),
                "{file} needs a link to {target}"
            );
        }
    }
}

#[test]
fn privacy_explains_network_actions_storage_and_controls() {
    let text = read(&root(), PRIVACY)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for disclosure in [
        "only to the Hermes gateway",
        "no telemetry or analytics",
        "no automatic update checks",
        "no public share links",
        "explicitly run `talaria update`",
        "GitHub Releases",
        "`git`",
        "`gh`",
        "browser",
        "configured helpers",
        "`models_dev_cache.json`",
        "never contacts `models.dev`",
        "`--no-flight`",
        "`[flight] mode = \"off\"`",
        "`mode = \"full\"`",
        "`max_age_days = 14`",
        "`cast = true`",
        "`snapshots = true`",
        "`[history] save = true`",
        "`[history] save = false`",
        "models.json",
        "Hyper",
        "remotes.toml",
        "remote-tokens/",
        "PKCE",
        "0600",
    ] {
        assert!(
            text.contains(disclosure),
            "{PRIVACY} must cover {disclosure}"
        );
    }
}

#[test]
fn relative_links_and_anchors_resolve() {
    let root = root();
    let files = [
        COMPARISON,
        EXTERNAL,
        GUIDE,
        KEYS,
        CONFIG,
        REMOTE,
        MIGRATION,
        PRINT_GUIDE,
        PRIVACY,
        SECURITY,
        "README.md",
        CONTRIBUTING,
        "docs/00-index.md",
        EXIT_CODES,
        "docs/formats/print-result-v1.md",
        "docs/formats/stream-v1.md",
        "llms.txt",
    ];
    for file in files {
        assert!(
            root.join(file).is_file(),
            "{file} does not exist: the pages and new links do not exist"
        );
    }
    for file in files {
        let text = read(&root, file);
        let base = root.join(file).parent().unwrap().to_path_buf();
        let mut fenced = false;
        for (number, line) in text.lines().enumerate() {
            let line_no = number + 1;
            if line.trim_start().starts_with("```") {
                fenced = !fenced;
                continue;
            }
            if fenced {
                continue;
            }
            for target in link_targets(&strip_inline_code(line)) {
                check_link(&root, file, line_no, &base, &target);
            }
        }
    }
}

#[test]
fn pages_and_fixtures_are_public_safe() {
    let root = root();
    for file in [GUIDE, KEYS, CONFIG, MIGRATION] {
        assert!(
            root.join(file).is_file(),
            "{file} does not exist: the scan reports the missing pages"
        );
    }
    let files = [
        COMPARISON,
        EXTERNAL,
        GUIDE,
        KEYS,
        CONFIG,
        REMOTE,
        MIGRATION,
        PRIVACY,
        SECURITY,
        "fixtures/config/config-0.6.5-defaults.toml",
        "fixtures/config/config-0.6.5-custom.toml",
        "llms.txt",
    ];
    for file in files {
        assert!(root.join(file).is_file(), "{file} does not exist");
    }
    let short_flag = help_has_short_profile();
    for file in files {
        let fixture = file.starts_with("fixtures/");
        for (number, line) in read(&root, file).lines().enumerate() {
            scan_line(file, number + 1, line, fixture, short_flag);
        }
    }
}

#[test]
fn commands_in_docs_exist_in_help() {
    let root = root();
    assert!(
        root.join(GUIDE).is_file(),
        "{GUIDE} does not exist: the guide does not exist"
    );
    for file in [KEYS, CONFIG, MIGRATION] {
        assert!(root.join(file).is_file(), "{file} does not exist");
    }
    for file in [GUIDE, KEYS, CONFIG, MIGRATION, COMPARISON, EXTERNAL] {
        check_bash_commands(&root, file);
    }
}

#[test]
fn docs_site_summary_orders_public_tasks() {
    let root = root();
    let summary = read(&root, SUMMARY);
    let tasks = [
        "Install",
        "Connect (local and remote)",
        "Your first session",
        "Coming from Claude Code or Codex",
        "Keys",
        "Sessions",
        "Many sessions and the fleet",
        "Workflows",
        "Troubleshooting",
        "Reference",
    ];
    let mut seen = Vec::new();
    let mut hyper = false;
    let mut comparison = false;
    for (i, line) in summary.lines().enumerate() {
        let line = line.trim();
        let label = match line
            .split_once('[')
            .and_then(|(_, rest)| rest.split_once("]("))
        {
            Some((label, _)) => label,
            None if line.starts_with('#') => line.trim_start_matches('#').trim(),
            None => continue,
        };
        if tasks.contains(&label) {
            seen.push(label);
        }
        for target in link_targets(line) {
            let path = target.split('#').next().unwrap();
            assert!(
                path.ends_with(".md")
                    && Path::new(path).components().all(|part| {
                        matches!(
                            part,
                            std::path::Component::Normal(_) | std::path::Component::CurDir
                        )
                    }),
                "{SUMMARY}: invalid chapter {path}"
            );
            assert!(
                !path.split('/').any(|p| INTERNAL.contains(&p)),
                "{SUMMARY}: internal {path}"
            );
            check_link(&root, SUMMARY, i + 1, &root.join("docs"), &target);
            match path.trim_start_matches("./") {
                "workflows/hyper.md" => {
                    assert_eq!(seen.last(), Some(&"Workflows"));
                    hyper = true;
                }
                "coming-from-other-agents.md" => {
                    assert_eq!(seen.last(), Some(&"Coming from Claude Code or Codex"));
                    comparison = true;
                }
                _ => {}
            }
        }
    }
    assert_eq!(seen, tasks);
    assert!(
        hyper && comparison,
        "{SUMMARY} must include Hyper and the comparison guide"
    );
}

#[test]
fn docs_site_comparison_is_dated_sourced_and_indexed() {
    let root = root();
    let guide = read(&root, COMPARISON);
    assert!(guide.contains("December 2026"), "date the comparisons");
    let links = link_targets_in(&guide);
    for (agent, sources) in [
        (
            "Claude Code",
            &[
                "https://code.claude.com/docs/",
                "https://docs.anthropic.com/en/docs/claude-code/",
            ][..],
        ),
        (
            "Codex",
            &[
                "https://developers.openai.com/codex",
                "https://platform.openai.com/docs/codex",
            ][..],
        ),
    ] {
        assert!(
            guide.contains(agent)
                && links
                    .iter()
                    .any(|link| sources.iter().any(|prefix| link.starts_with(prefix))),
            "{COMPARISON} needs an official {agent} reference"
        );
    }
    for (index, target) in [
        ("docs/00-index.md", file_name(COMPARISON)),
        ("llms.txt", COMPARISON),
    ] {
        assert!(
            link_targets_in(&read(&root, index))
                .iter()
                .any(|link| link == target),
            "{index} must link to {target}"
        );
    }
}

#[test]
fn external_agents_page_is_linked_from_the_guides_and_indexes() {
    let root = root();
    let name = file_name(EXTERNAL);
    for (file, wanted) in [
        (GUIDE, name),
        (CONFIG, name),
        (SUMMARY, name),
        ("docs/00-index.md", name),
        ("llms.txt", EXTERNAL),
    ] {
        assert!(
            link_targets_in(&read(&root, file))
                .iter()
                .any(|link| link.split('#').next() == Some(wanted)),
            "{file} must link to {wanted}"
        );
    }
    let guide = read(&root, GUIDE);
    let fleet = section_until_next_h2(&guide, "## Many sessions at once").unwrap();
    assert!(
        fleet.contains(name),
        "{GUIDE}: say beside the fleet which rows cannot be attached"
    );
}

/// What stands above a recipe that nobody ran, and above one that somebody did.
const UNCHECKED: &str = "From the vendor's documentation; not checked by Talaria.";
const CHECKED: &str = "Checked with `talaria acp agents --probe` on ";

/// Reads the recipes as Talaria reads its settings, and says what is wrong with the first bad one.
/// `AcpConfig::parse` leaves out an entry that it cannot read without a word, so what it returns is
/// counted against the recipes that the page has.
fn check_recipes(page: &str) -> Result<usize, String> {
    let section = section_until_next_h2(page, "## Recipes").ok_or("no section ## Recipes")?;
    let mut recipes = Vec::new();
    for part in section.split("\n### ").skip(1) {
        let (name, body) = part.split_once('\n').unwrap_or((part, ""));
        let (above, rest) = body
            .split_once("```toml\n")
            .ok_or_else(|| format!("{name}: no toml block"))?;
        let (block, _) = rest
            .split_once("\n```")
            .ok_or_else(|| format!("{name}: the toml block has no end"))?;
        let label = above
            .split("\n\n")
            .map(unwrapped)
            .find(|line| line.starts_with(UNCHECKED) || line.starts_with(CHECKED))
            .ok_or_else(|| format!("{name}: does not say whether Talaria checked it"))?;
        if !has_date(&label) {
            return Err(format!("{name}: its label has no date"));
        }
        if label.starts_with(UNCHECKED) && !label.contains("](https://") {
            return Err(format!("{name}: its label does not link the vendor's page"));
        }
        let table: toml::Table =
            toml::from_str(block).map_err(|error| format!("{name}: {error}"))?;
        let agent = table
            .get("acp")
            .and_then(|acp| acp.get("agents"))
            .and_then(toml::Value::as_array)
            .filter(|agents| agents.len() == 1)
            .and_then(|agents| agents[0].as_table())
            .ok_or_else(|| format!("{name}: its block must have one [[acp.agents]] table"))?;
        for power in ["allow_fs", "allow_terminal"] {
            if agent.get(power).and_then(toml::Value::as_bool) != Some(false) {
                return Err(format!("{name}: {power} must be there and false"));
            }
        }
        recipes.push(block);
    }
    let written = page
        .lines()
        .filter(|line| line.trim_start().starts_with("[[acp."))
        .count();
    if written != recipes.len() {
        return Err(format!(
            "{written} agent tables on the page, {} recipes",
            recipes.len()
        ));
    }
    // Somebody may take all of them, so they are also read as one file.
    let all = recipes.join("\n\n");
    let notices = talaria_app::config::parse(&all).notices;
    if !notices.is_empty() {
        return Err(notices.join(" "));
    }
    let read = talaria_app::acp::AcpConfig::parse(&all)?.agents.len();
    if read != recipes.len() {
        return Err(format!("Talaria reads {read} of {} recipes", recipes.len()));
    }
    Ok(read)
}

/// Whether the text has a date such as 2026-12-27.
fn has_date(text: &str) -> bool {
    text.as_bytes().windows(10).any(|part| {
        part.iter().enumerate().all(|(at, byte)| match at {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
    })
}

#[test]
fn external_agent_recipes_parse() {
    match check_recipes(&read(&root(), EXTERNAL)) {
        Ok(count) => assert!(count > 0, "{EXTERNAL} has no recipes"),
        Err(problem) => panic!("{EXTERNAL}: {problem}"),
    }
}

#[test]
fn a_broken_recipe_is_reported_and_not_left_out() {
    let page = "\
# Agents

## Recipes

### One

From the vendor's documentation; not checked by Talaria. Read on 2026-12-27: [One](https://one.example/acp).

```toml
[[acp.agents]]
id = \"one\"
command = \"one\"
args = [\"acp\"]
allow_fs = false
allow_terminal = false
```

### Two

Checked with `talaria acp agents --probe` on 2026-12-27 against 1.2.3.

```toml
[[acp.agents]]
id = \"two\"
command = \"two\"
allow_fs = false
allow_terminal = false
```

## After
";
    assert_eq!(check_recipes(page), Ok(2));
    for (from, to, problem) in [
        ("id = \"two\"", "id = \"one\"", "duplicate"),
        ("id = \"two\"", "id = \"Two\"", "invalid"),
        ("command = \"two\"", "comand = \"two\"", "comand"),
        ("args = [\"acp\"]", "args = \"acp\"", "invalid"),
        ("args = [\"acp\"]", "arg = [\"acp\"]", "acp.agents.arg"),
        ("args = [\"acp\"]", "args = [\"acp\"", "One: "),
        ("[[acp.agents]]", "[[acp.agent]]", "One: its block"),
        ("allow_fs = false", "allow_fs = true", "One: allow_fs"),
        ("allow_fs = false\n", "", "One: allow_fs"),
        ("allow_terminal = false\n", "", "One: allow_terminal"),
        (UNCHECKED, "Works.", "One: does not say"),
        (CHECKED, "Seen on ", "Two: does not say"),
        (
            "Read on 2026-12-27",
            "Read in December",
            "One: its label has no",
        ),
        (
            "[One](https://one.example/acp)",
            "One",
            "One: its label does not",
        ),
        ("```toml", "```text", "One: no toml block"),
        ("## After\n", "## After\n[[acp.agents]]\n", "3 agent tables"),
    ] {
        let broken = page.replacen(from, to, 1);
        assert_ne!(broken, page, "{from}");
        let found = check_recipes(&broken).expect_err(to);
        assert!(found.contains(problem), "{to}: {found}");
    }
}

#[test]
fn docs_site_book_enables_search_pruning_and_repository_links() {
    let root = root();
    let book: toml::Table = toml::from_str(&read(&root, "book.toml")).unwrap();
    assert_eq!(book["book"]["src"].as_str(), Some("docs"));
    let output = &book["output"];
    assert_eq!(output["html"]["search"]["enable"].as_bool(), Some(true));
    let prune = output["prune-internal"]["command"].as_str().unwrap();
    for dir in INTERNAL {
        assert!(prune.contains(dir), "prune-internal must exclude {dir}");
    }
    assert!(
        book["preprocessor"]
            .as_table()
            .unwrap()
            .values()
            .any(|config| {
                config
                    .get("command")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|cmd| {
                        cmd.contains("https://github.com/infiquetra/talaria/blob/main/")
                    })
            }),
        "configure repository link rewriting in book.toml"
    );
}

#[test]
fn docs_site_build_output_is_ignored() {
    assert!(
        read(&root(), ".gitignore")
            .lines()
            .any(|line| matches!(line.trim(), "/book/" | "book/" | "/book")),
        ".gitignore must exclude book/"
    );
}

#[test]
fn docs_site_workflow_checks_pull_requests_and_only_publishes_main() {
    let workflow = read(&root(), ".github/workflows/docs-site.yml");
    let lines: Vec<_> = workflow
        .lines()
        .map(|line| {
            line.split_once(" #")
                .map_or(line, |(code, _)| code)
                .trim_end()
        })
        .filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .collect();
    let jobs = lines
        .iter()
        .position(|line| *line == "jobs:")
        .expect("jobs");
    let header = &lines[..jobs];
    assert!(header.contains(&"  pull_request:"));
    assert!(
        header
            .windows(2)
            .any(|pair| pair == ["permissions:", "  contents: read"])
    );
    assert!(
        !header
            .iter()
            .any(|line| line.contains(": write") || line.contains("write-all"))
    );
    for line in &lines {
        let step = line.trim().trim_start_matches("- ");
        if let Some(action) = step.strip_prefix("uses:") {
            let (_, revision) = action
                .trim()
                .trim_matches(['\'', '"'])
                .rsplit_once('@')
                .unwrap_or_else(|| panic!("unpinned {action}"));
            assert!(
                revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()),
                "pin {action} to a full commit"
            );
        }
    }
    let mut checked = false;
    let mut published = false;
    for job in lines[jobs + 1..].chunk_by(|_, next| next.starts_with("    ")) {
        let body = job.join("\n");
        if body.contains("mdbook build") && !job.iter().any(|line| line.starts_with("    if:")) {
            assert!(
                !job.iter()
                    .any(|line| line.trim_start().starts_with("if:")
                        && line.contains("refs/heads/main")),
                "run documentation checks on pull requests"
            );
            assert!(
                body.contains("mdbook@0.5.4")
                    || body.contains("mdbook --version 0.5.4")
                    || body.contains("mdbook-v0.5.4"),
                "pin mdBook 0.5.4"
            );
            assert!(body.contains("sh tools/release/doc-scan.sh"));
            let (_, after_build) = body.split_once("mdbook build").unwrap();
            let (_, guard) = after_build
                .split_once("find book")
                .expect("inspect rendered output");
            for dir in INTERNAL {
                assert!(guard.contains(dir), "find must check {dir}");
            }
            assert!(
                after_build.contains("test -z") || guard.contains("exit 1"),
                "fail on internal folders"
            );
            assert!(
                after_build
                    .lines()
                    .any(|line| line.contains("docs_site_rendered") && line.contains("ignored")),
                "run the rendered site test after building the book"
            );
            checked = true;
        }
        if body.contains(": write")
            || body.contains("write-all")
            || body.contains("actions/upload-pages-artifact@")
            || body.contains("actions/deploy-pages@")
        {
            assert!(
                !published,
                "confine Pages permissions and upload to one job"
            );
            assert!(
                job.iter().any(|line| line.starts_with("    if:")
                    && line.contains("github.ref == 'refs/heads/main'")
                    && !line.contains("||")),
                "only publish main"
            );
            assert!(!body.contains("write-all"));
            assert!(job.contains(&"      pages: write") && job.contains(&"      id-token: write"));
            assert!(body.contains("actions/deploy-pages@"));
            assert_eq!(body.matches("actions/upload-pages-artifact@").count(), 1);
            let upload = job
                .iter()
                .position(|line| line.contains("actions/upload-pages-artifact@"))
                .expect("upload Pages artifact");
            let paths: Vec<_> = job[upload + 1..]
                .iter()
                .take_while(|line| !line.trim().starts_with("- "))
                .filter_map(|line| line.trim().strip_prefix("path:"))
                .map(|path| path.trim().trim_matches(['\'', '"']))
                .collect();
            assert_eq!(paths, ["book/html"]);
            published = true;
        }
    }
    assert!(checked && published, "require both a build and a Pages job");
}

// mdBook emits quoted attributes. Keep the checks on the rendered destinations,
// since a source link can resolve in the repository and still break on Pages.
fn html_attributes<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let mut values = Vec::new();
    let needle = format!(" {name}=");
    for tag in html
        .split('<')
        .skip(1)
        .filter_map(|s| s.split_once('>').map(|(tag, _)| tag))
    {
        if let Some((_, attr)) = tag.split_once(&needle)
            && let Some(quote @ ('"' | '\'')) = attr.chars().next()
            && let Some((value, _)) = attr[1..].split_once(quote)
        {
            values.push(value);
        }
    }
    values
}

fn check_rendered_links(site: &Path, chapter: &Path) -> Result<(), String> {
    let page = site
        .join(chapter)
        .canonicalize()
        .map_err(|e| format!("{}: {e}", chapter.display()))?;
    if !page.starts_with(site) {
        return Err(format!("chapter outside the book: {}", chapter.display()));
    }
    let source = fs::read_to_string(&page).map_err(|e| format!("{}: {e}", page.display()))?;
    let base = url::Url::from_file_path(&page).unwrap();
    let ids = html_attributes(&source, "id");
    for target in ["href", "src"]
        .into_iter()
        .flat_map(|name| html_attributes(&source, name))
    {
        let url = base.join(target).map_err(|e| format!("{target}: {e}"))?;
        if matches!(url.scheme(), "http" | "https" | "mailto" | "data") {
            continue;
        }
        let error = || format!("{}: invalid local link {target}", chapter.display());
        let file = url
            .to_file_path()
            .map_err(|_| error())?
            .canonicalize()
            .map_err(|_| error())?;
        let relative = file.strip_prefix(site).map_err(|_| error())?;
        if !file.is_file()
            || relative
                .iter()
                .any(|part| INTERNAL.iter().any(|dir| part == *dir))
        {
            return Err(error());
        }
        if let Some(anchor) = url.fragment().filter(|a| !a.is_empty()) {
            let found = if file == page {
                ids.contains(&anchor)
            } else {
                html_attributes(&fs::read_to_string(file).map_err(|_| error())?, "id")
                    .contains(&anchor)
            };
            if !found {
                return Err(error());
            }
        }
    }
    Ok(())
}

#[test]
fn docs_site_rejects_excluded_destinations_even_when_copied() {
    let temp = tempfile::tempdir().unwrap();
    let site = temp.path().canonicalize().unwrap();
    let chapter = Path::new("index.html");
    fs::create_dir(site.join("analysis")).unwrap();
    for path in ["guide.html", "analysis/guide.html"] {
        fs::write(site.join(path), r#"<h1 id="start">Start</h1>"#).unwrap();
    }
    for (target, valid) in [
        ("guide.html#start", true),
        ("guide.html#missing", false),
        ("absent.html", false),
        ("analysis/guide.html#start", false),
    ] {
        fs::write(
            site.join(chapter),
            format!(r#"<a href="{target}">Guide</a>"#),
        )
        .unwrap();
        let result = check_rendered_links(&site, chapter);
        assert_eq!(result.is_ok(), valid, "{target}: {result:?}");
    }
}

#[test]
#[ignore = "run after mdbook build in the documentation workflow"]
fn docs_site_rendered_pages_resolve() {
    let root = root();
    let summary = read(&root, SUMMARY);
    let site = root
        .join("book/html")
        .canonicalize()
        .expect("build book/html first");
    check_rendered_links(&site, Path::new("index.html")).unwrap();
    for chapter in link_targets_in(&summary) {
        let path = Path::new(chapter.split('#').next().unwrap()).with_extension("html");
        check_rendered_links(&site, &path).unwrap();
    }
    for dir in INTERNAL {
        assert!(!site.join(dir).exists(), "copied internal directory {dir}");
    }
    for prefix in ["searchindex", "searcher"] {
        assert!(
            fs::read_dir(&site).unwrap().flatten().any(|entry| {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                name.starts_with(prefix) && name.ends_with(".js") && entry.path().is_file()
            }),
            "missing {prefix} script"
        );
    }
    let images: Vec<_> = fs::read_dir(root.join("docs/images"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(images.len() >= 7);
    for image in images {
        assert!(
            site.join("images").join(&image).is_file(),
            "missing {image:?}"
        );
    }
    assert!(
        !site.join(RETIRED_THEME_SCHEMA).exists(),
        "the site still publishes {RETIRED_THEME_SCHEMA}"
    );
    for (page, target) in [
        (
            "remote-gateways.html",
            "docs/explorations/remote-gateway-hermes-1-0.md",
        ),
        (
            "remote-gateways.html",
            "docs/explorations/remote-gateway-hermes-1-0.md#what-works-remotely",
        ),
        ("configuration.html", "SECURITY.md"),
        (
            "configuration.html",
            "docs/engineering-journal/DECISIONS.md#voice-architecture-workstation-devices-and-hermes-speech-services",
        ),
    ] {
        let url = format!("https://github.com/infiquetra/talaria/blob/main/{target}");
        assert!(
            html_attributes(&read(&site, page), "href").contains(&url.as_str()),
            "{page} must link to {url}"
        );
    }
}

#[test]
fn session_health_explains_the_startup_report_and_its_shortcut() {
    let doc = read(&root(), "docs/terminal-ui.md");
    for term in [
        "At session start",
        "F4",
        "startup issues",
        "/mcp",
        "environment variable names",
    ] {
        assert!(doc.contains(term), "missing {term}");
    }
    assert!(read(&root(), KEYS).contains("`session_health`"));
}

#[test]
fn keybinding_tables_equal_default_key_map() {
    let root = root();
    assert!(
        root.join(KEYS).is_file(),
        "{KEYS} does not exist: the tables do not exist"
    );
    let text = read(&root, KEYS);
    let groups = action_groups();
    let defaults = KeyMap::defaults();
    let mut expected_headings = BTreeSet::new();
    for (context, actions) in &groups {
        let heading = context_heading(*context);
        expected_headings.insert(heading.clone());
        let table = table_after_heading(&text, &heading).unwrap_or_else(|| {
            panic!("{KEYS}:1: missing table under {heading}: the tables do not exist")
        });
        let mut seen = BTreeSet::new();
        for row in table {
            let config = row.config.trim_matches('`').trim();
            if config == "fixed" {
                continue;
            }
            let action = actions
                .iter()
                .copied()
                .find(|action| action.config_name() == config)
                .unwrap_or_else(|| {
                    panic!(
                        "{KEYS}:{}: config name {config} is not an action of {heading}",
                        row.line
                    )
                });
            assert!(
                seen.insert(config.to_string()),
                "{KEYS}:{}: config name {config} is repeated",
                row.line
            );
            let got = chord_cell(&row.default_keys);
            let want: BTreeSet<String> = defaults
                .chords(action)
                .iter()
                .map(|chord| chord.label().to_lowercase())
                .collect();
            assert_eq!(
                got, want,
                "{KEYS}:{}: default keys for {config} do not match the key map",
                row.line
            );
            assert_eq!(
                row.what,
                action.description(),
                "{KEYS}:{}: what {config} does is not the description the key sheet shows",
                row.line
            );
            let lower = row.default_keys.to_lowercase();
            for banned in ["f1", "f2", "ctrl+b", "ctrl+s"] {
                if banned == "f2" && config == "providers_details" {
                    continue;
                }
                if banned == "ctrl+s"
                    && matches!(config, "commit_submit" | "providers_save" | "mcp_save")
                {
                    continue;
                }
                assert!(
                    !split_chords(&lower).iter().any(|chord| chord == banned),
                    "{KEYS}:{}: default keys hold {banned}",
                    row.line
                );
            }
        }
        let want_names: BTreeSet<String> = actions
            .iter()
            .map(|action| action.config_name().to_string())
            .collect();
        assert_eq!(
            seen, want_names,
            "{KEYS}:1: config names under {heading} do not match the actions"
        );
    }
    for (number, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("## ") && trimmed.ends_with(" keys") {
            assert!(
                expected_headings.contains(trimmed),
                "{KEYS}:{}: unexpected key heading {trimmed}",
                number + 1
            );
        }
    }
}

/// The key sheet lists the contexts and their rows in the order of the keybindings page, so a
/// person who knows one finds their way in the other.
#[test]
fn key_sheet_sections_follow_the_keybinding_tables() {
    use talaria_tui::key_sheet::{CONTEXT_ORDER, KeySheet, SheetFocus, context_title};

    let root = root();
    let text = read(&root, KEYS);
    let sheet = KeySheet::new(
        &KeyMap::defaults(),
        SheetFocus::composer(),
        &talaria_core::commands::LocalCommandTable::builtin(),
    );
    let documented: Vec<KeyContext> = {
        let mut found: Vec<(usize, KeyContext)> = CONTEXT_ORDER
            .into_iter()
            .filter_map(|context| {
                let heading = context_heading(context);
                text.lines()
                    .position(|line| line.trim() == heading)
                    .map(|line| (line, context))
            })
            .collect();
        found.sort_by_key(|(line, _)| *line);
        found.into_iter().map(|(_, context)| context).collect()
    };
    assert_eq!(
        documented,
        CONTEXT_ORDER[..documented.len()],
        "{KEYS}:1: the key sheet's order starts with the tables of this page, in page order"
    );
    for context in &documented {
        let heading = context_heading(*context);
        let table = table_after_heading(&text, &heading).expect("checked above");
        let page: Vec<String> = table
            .iter()
            .map(|row| row.config.clone())
            .filter(|config| config != "fixed")
            .collect();
        let section = sheet
            .sections()
            .iter()
            .find(|section| section.title == context_title(*context))
            .unwrap_or_else(|| panic!("the key sheet has no section for {heading}"));
        let listed: Vec<String> = section
            .rows
            .iter()
            .map(|row| row.config_name.clone())
            .filter(|name| page.contains(name))
            .collect();
        assert_eq!(
            page, listed,
            "{KEYS}:1: rows under {heading} are not in the key sheet's order"
        );
    }
    // The page names the remaining screens in one sentence, in the sheet's order.
    let screens = text
        .lines()
        .skip_while(|line| line.trim() != "## Per-screen bindings")
        .skip(1)
        .take_while(|line| !line.trim().starts_with("## "))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut from = 0;
    for context in &CONTEXT_ORDER[documented.len()..] {
        let name = context_title(*context).to_lowercase();
        let at = screens[from..].find(&name).unwrap_or_else(|| {
            panic!("{KEYS}:1: Per-screen bindings does not name {name} in the key sheet's order")
        });
        from += at + name.len();
    }
}

#[test]
fn migration_table_has_a_row_for_every_old_setting() {
    let root = root();
    assert!(
        root.join(MIGRATION).is_file(),
        "{MIGRATION} does not exist: the page does not exist"
    );
    let universe = fixture_settings(&root);
    let rows = migration_rows(&read(&root, MIGRATION));
    let mut covered = BTreeMap::<String, String>::new();
    for row in &rows {
        let paths = expand_setting(&row.setting, &universe);
        assert!(
            !paths.is_empty(),
            "{MIGRATION}:{}: {} matches no fixture setting",
            row.line,
            row.setting
        );
        for path in paths {
            assert!(
                covered.insert(path.clone(), row.outcome.clone()).is_none(),
                "{MIGRATION}:{}: {path} is listed twice",
                row.line
            );
        }
    }
    assert_eq!(
        covered.keys().cloned().collect::<BTreeSet<_>>(),
        universe.keys().cloned().collect::<BTreeSet<_>>(),
        "{MIGRATION}:1: the table does not list each old setting once"
    );
}

#[test]
fn migration_table_outcomes_match_the_code() {
    let root = root();
    assert!(
        root.join(MIGRATION).is_file(),
        "{MIGRATION} does not exist: the table does not exist"
    );
    let universe = fixture_settings(&root);
    let rows = migration_rows(&read(&root, MIGRATION));
    let dir = std::env::temp_dir().join(format!("migration-outcomes-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for row in &rows {
        for path in expand_setting(&row.setting, &universe) {
            let value = &universe[&path];
            match row.outcome.as_str() {
                "kept" => {
                    let notices = pipeline_for(&dir, &path, value);
                    assert!(
                        notices.is_empty(),
                        "{MIGRATION}:{}: {path} produced notices: {notices:?}",
                        row.line
                    );
                }
                "kept with a warning" => {
                    assert!(
                        path.starts_with("keys."),
                        "{MIGRATION}:{}: a warning row is outside keys",
                        row.line
                    );
                    let name = path.rsplit('.').next().unwrap();
                    let action = Action::from_config_name(name).unwrap_or_else(|| {
                        panic!("{MIGRATION}:{}: {name} is not an action", row.line)
                    });
                    let notices = pipeline_for(&dir, &path, value);
                    let hits: Vec<_> = notices
                        .iter()
                        .filter(|notice| notice.contains(name))
                        .cloned()
                        .collect();
                    assert_eq!(
                        hits.len(),
                        1,
                        "{MIGRATION}:{}: {path} notices: {notices:?}",
                        row.line
                    );
                    let (_loaded_notices, labels) = chords_for(&dir, &path, value, action);
                    let want = value_chords(value);
                    assert_eq!(
                        labels, want,
                        "{MIGRATION}:{}: chords for {path} did not take effect",
                        row.line
                    );
                }
                "moved" => {
                    assert_ne!(
                        row.new_path, "-",
                        "{MIGRATION}:{}: moved row has no new path",
                        row.line
                    );
                    let old = pipeline_for(&dir, &path, value);
                    let segment = path.rsplit('.').next().unwrap();
                    assert_eq!(
                        old.len(),
                        1,
                        "{MIGRATION}:{}: old path notices: {old:?}",
                        row.line
                    );
                    assert!(
                        old[0].contains(segment),
                        "{MIGRATION}:{}: old notice does not name {segment}: {old:?}",
                        row.line
                    );
                    let new = pipeline_for(&dir, &row.new_path, value);
                    assert!(
                        new.is_empty(),
                        "{MIGRATION}:{}: new path notices: {new:?}",
                        row.line
                    );
                }
                "notice" => {
                    let notices = pipeline_for(&dir, &path, value);
                    assert_eq!(
                        notices.len(),
                        1,
                        "{MIGRATION}:{}: {path} notices: {notices:?}",
                        row.line
                    );
                    let first = path.split('.').next().unwrap();
                    let last = path.rsplit('.').next().unwrap();
                    assert!(
                        notices[0].contains(first) || notices[0].contains(last),
                        "{MIGRATION}:{}: notice does not name {path}: {}",
                        row.line,
                        notices[0]
                    );
                }
                other => panic!("{MIGRATION}:{}: unknown outcome {other}", row.line),
            }
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn migration_notices_block_is_what_a_reader_sees() {
    let root = root();
    assert!(
        root.join(MIGRATION).is_file(),
        "{MIGRATION} does not exist: the block does not exist"
    );
    let text = read(&root, MIGRATION);
    let block = text_block_after_table(&text)
        .unwrap_or_else(|| panic!("{MIGRATION}:1: the block does not exist"));
    let seen = pipeline_file(&root.join("fixtures/config/config-0.6.5-custom.toml"));
    assert_eq!(
        block,
        seen,
        "{MIGRATION}:1: notice block differs from the pipeline\nreal list:\n{}",
        seen.join("\n")
    );
}

#[test]
fn migration_default_notice_count_matches_the_page() {
    let root = root();
    assert!(
        root.join(MIGRATION).is_file(),
        "{MIGRATION} does not exist: the sentence does not exist"
    );
    let text = read(&root, MIGRATION);
    let mut found = Vec::new();
    for (number, line) in text.lines().enumerate() {
        if let Some(count) = notice_count_sentence(line.trim()) {
            found.push((number + 1, count));
        }
    }
    assert_eq!(found.len(), 1, "{MIGRATION}:1: the sentence does not exist");
    let seen = pipeline_file(&root.join("fixtures/config/config-0.6.5-defaults.toml"));
    assert_eq!(
        found[0].1,
        seen.len(),
        "{MIGRATION}:{}: sentence says {} but the pipeline produced {}\n{}",
        found[0].0,
        found[0].1,
        seen.len(),
        seen.join("\n")
    );
}

#[test]
fn required_statements_are_present() {
    let root = root();
    for file in [
        GUIDE,
        KEYS,
        MIGRATION,
        "README.md",
        "docs/00-index.md",
        "llms.txt",
    ] {
        assert!(
            root.join(file).is_file(),
            "{file} does not exist: the pages do not exist"
        );
    }
    let guide = read(&root, GUIDE);
    let do_not: Vec<_> = guide
        .lines()
        .filter(|line| {
            line.starts_with("Do not")
                && line.contains("crates.io")
                && line.contains("npm")
                && line.contains("Python Package Index")
        })
        .collect();
    assert_eq!(
        do_not.len(),
        1,
        "{GUIDE}:1: the install warning line is missing"
    );
    let keys = read(&root, KEYS);
    let section = section_until_next_h2(&keys, "## Keys that do not reach Talaria");
    assert!(
        section.is_some(),
        "{KEYS}:1: ## Keys that do not reach Talaria is missing"
    );
    let section = section.unwrap();
    for word in [
        "F1",
        "F2",
        "Ctrl+B",
        "Ctrl+S",
        "Shift+Enter",
        "Alt+Enter",
        "Ctrl+J",
    ] {
        assert!(
            section.contains(word),
            "{KEYS}:1: key section is missing {word}"
        );
    }
    for file in ["README.md", "docs/00-index.md", "llms.txt"] {
        let text = read(&root, file);
        for page in [
            "guide.md",
            "keybindings.md",
            "configuration.md",
            "migrating-from-0.6.5.md",
        ] {
            assert!(
                link_targets_in(&text).iter().any(|target| target
                    .split(['#', '?'])
                    .next()
                    .unwrap()
                    .ends_with(page)),
                "{file}:1: missing a link to {page}"
            );
        }
    }
    // Talaria answers a bare `/help` itself, so both pages say how to reach Hermes's list.
    for file in [GUIDE, "docs/terminal-ui.md"] {
        assert!(
            read(&root, file).contains("`/help hermes`"),
            "{file}:1: `/help hermes`, the way to Hermes's own command list, is missing"
        );
    }
    let migration = read(&root, MIGRATION);
    let status =
        section_until_next_h2(&migration, "## Your status-line command").unwrap_or_default();
    for phrase in [
        "git show v0.6.5:docs/examples/status_bar_starter.py",
        "TALARIA_STATUS_INTERVAL_SECONDS",
        "formats/status-line.md",
        "receives a version 3 JSON document",
        "2 second",
    ] {
        assert!(
            status.contains(phrase),
            "{MIGRATION}:1: status section is missing {phrase}"
        );
    }
    assert!(
        migration.lines().any(|line| line.contains("approval")
            && (line.contains("reported") || line.contains("observed"))),
        "{MIGRATION}:1: the approval statement is missing"
    );
    for file in [GUIDE, KEYS, CONFIG, MIGRATION] {
        if !root.join(file).is_file() {
            continue;
        }
        for (number, line) in read(&root, file).lines().enumerate() {
            if line.contains("PYTHONDONTWRITEBYTECODE") {
                assert!(
                    line.contains("not measured"),
                    "{file}:{}: bytecode claim is bare",
                    number + 1
                );
            }
        }
    }
    let theme = section_until_next_h2(&migration, "## Your theme").unwrap_or_default();
    assert!(
        theme.contains("display.skin"),
        "{MIGRATION}:1: theme section is missing display.skin"
    );
}

fn files_under(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            files.extend(files_under(&path, extension));
        } else if path.extension().is_some_and(|ext| ext == extension) {
            files.push(path);
        }
    }
    files
}

fn format_ids(source: &str) -> BTreeSet<&str> {
    source
        .match_indices("\"talaria")
        .filter_map(|(start, _)| {
            let (id, _) = source[start + 1..].split_once('"')?;
            let (name, version) = id
                .strip_prefix("talaria")?
                .strip_prefix(['.', '-'])?
                .rsplit_once(['.', '-'])?;
            let digits = version.strip_prefix('v')?;
            (!name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b))
                && !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit()))
            .then_some(id)
        })
        .collect()
}

fn check_format_page(id: &str, pages: &BTreeMap<PathBuf, String>) -> Result<(), String> {
    let matches: Vec<_> = pages
        .iter()
        .filter_map(|(path, text)| {
            text.split(|c: char| !c.is_ascii_alphanumeric() && !"_.-".contains(c))
                .any(|word| word.trim_end_matches('.') == id)
                .then_some(path)
        })
        .collect();
    if matches.len() != 1 {
        return Err(format!(
            "{id} needs exactly one format page, found {matches:?}"
        ));
    }
    Ok(())
}

#[test]
fn every_format_identifier_has_one_page() {
    let root = root();
    let pages = files_under(&root.join("docs/formats"), "md")
        .into_iter()
        .map(|path| (path.clone(), fs::read_to_string(path).unwrap()))
        .collect();
    let mut ids = BTreeSet::new();
    for name in ["talaria-cli", "talaria-app", "talaria-core"] {
        for path in files_under(&root.join("crates").join(name).join("src"), "rs") {
            let source = fs::read_to_string(path).unwrap();
            ids.extend(format_ids(&source).into_iter().map(str::to_owned));
        }
    }
    for id in [
        "talaria.bg.v1",
        "talaria.fleet.v1",
        "talaria-doctor-v1",
        "talaria.config_check.v1",
        "talaria.update.v1",
        "talaria.flight-report.v1",
        "talaria.profiles.v1",
        "talaria.capabilities.v1",
        "talaria.configure-plan.v1",
        "talaria.usage.v1",
    ] {
        assert!(ids.contains(id), "missing published identifier {id}");
    }
    for id in ids {
        check_format_page(&id, &pages).unwrap();
    }
}

#[test]
fn format_scanner_accepts_dots_hyphens_and_underscores() {
    let source = r#""talaria.bg.v1" "talaria-doctor-v1" "talaria.config_check.v1"
        "talaria.flight-report.v1" "talaria.nested.name2.v13"
        "talaria.bad.v" "talaria.Bad.v1" "talaria..v1" talaria.unquoted.v1"#;
    assert_eq!(
        format_ids(source),
        BTreeSet::from([
            "talaria.bg.v1",
            "talaria-doctor-v1",
            "talaria.config_check.v1",
            "talaria.flight-report.v1",
            "talaria.nested.name2.v13"
        ])
    );
}

#[test]
fn missing_format_page_names_the_identifier() {
    let pages = BTreeMap::from([("other.md".into(), "talaria.bg.v10".into())]);
    let error = check_format_page("talaria.bg.v1", &pages).unwrap_err();
    assert!(error.contains("talaria.bg.v1"));
}

#[test]
fn duplicate_format_pages_fail_even_with_unrelated_names() {
    let mut pages = BTreeMap::from([("first.md".into(), "talaria.bg.v1 talaria.bg.v1".into())]);
    check_format_page("talaria.bg.v1", &pages).unwrap();
    pages.insert("second.md".into(), "talaria.bg.v1".into());
    assert!(check_format_page("talaria.bg.v1", &pages).is_err());
}

#[test]
fn workflow_list_stays_an_array_and_doctor_keeps_its_identifier() {
    use talaria_core::doctor::{Pin, Report, render_json};
    let home = tempfile::tempdir().unwrap();
    let list = |dir: &str| {
        Command::new(env!("CARGO_BIN_EXE_talaria"))
            .args([
                "--no-flight",
                "workflow",
                "list",
                "--json",
                "--runs-dir",
                dir,
            ])
            .env_clear()
            .env("HOME", home.path())
            .current_dir(home.path())
            .output()
            .unwrap()
    };
    let empty = list("runs");
    assert_eq!(empty.status.code(), Some(0));
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&empty.stdout).unwrap(),
        serde_json::json!([])
    );
    fs::write(home.path().join("file"), "").unwrap();
    assert_eq!(list("file").status.code(), Some(1));
    assert_eq!(list("").status.code(), Some(2));
    let report = Report {
        profile: "fixture".into(),
        checks: vec![],
    };
    let pin = Pin {
        tag: "fixture".into(),
        commit: "fixture".into(),
    };
    let json = render_json(&report, None, &pin, "fixture");
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["format"], "talaria-doctor-v1");
    assert!(read(&root(), "docs/formats/workflow-list-v1.md").contains("version 2"));
}

const EXIT_CODES: &str = "docs/formats/exit-codes.md";

#[test]
fn print_mode_in_scripts_is_indexed_and_covers_the_automation_contract() {
    let root = root();
    let index = read(&root, "docs/00-index.md");
    assert!(
        link_targets_in(&index)
            .iter()
            .any(|target| target == "print-mode-in-scripts.md"),
        "docs/00-index.md must link to print-mode-in-scripts.md"
    );

    let guide = read(&root, PRINT_GUIDE);
    for term in [
        "`--budget-tokens",
        "`< /dev/null`",
        "`--timeout",
        "`--json-schema",
        "`--remote",
        "`budget_exhausted`",
        "`not_started`",
        "`spent_tokens`",
        "formats/exit-codes.md",
        "formats/print-result-v1.md",
        "formats/stream-v1.md",
    ] {
        assert!(guide.contains(term), "print mode guide is missing {term}");
    }
}

#[test]
fn token_budget_exit_code_is_documented_for_print_and_stream() {
    let table = read(&root(), EXIT_CODES);
    for command in ["print", "stream"] {
        assert!(
            table
                .lines()
                .filter(|line| line.starts_with('|'))
                .map(split_row)
                .any(|cells| cells.starts_with(&[command.to_owned(), "5".to_owned()])),
            "{EXIT_CODES} must document exit code 5 for {command}"
        );
    }
}

// Check the named test, not the whole source file. Exit expectations can be
// assert_eq! arguments, values passed to a helper, or entries in a case table.
fn exit_test_body<'a>(source: &'a str, name: &str) -> Option<&'a str> {
    let (before, after) = source.split_once(&format!("fn {name}("))?;
    let attribute = before
        .trim_end()
        .trim_end_matches("async")
        .trim_end()
        .lines()
        .last()?
        .trim();
    if attribute != "#[test]" && !attribute.starts_with("#[tokio::test") {
        return None;
    }
    let indent = before.rsplit('\n').next()?.trim_end_matches("async ");
    let (_, body) = after.split_once('{')?;
    body.split_once(&format!("\n{indent}}}"))
        .map(|(body, _)| body)
}

fn contains_code(body: &str, code: &str) -> bool {
    body.lines().any(|line| {
        let line = line.split("//").next().unwrap_or_default();
        line.split('"').step_by(2).any(|part| {
            part.split(|c: char| c.is_ascii_whitespace() || ",(){};".contains(c))
                .any(|token| token == code)
        })
    })
}

fn check_exit_table(
    page: &str,
    required: &BTreeSet<String>,
    source: impl Fn(&str) -> String,
) -> Result<(), String> {
    let mut lines = page.lines().filter(|line| line.starts_with('|'));
    if lines.next().map(split_row).unwrap_or_default() != ["Command", "Code", "Meaning", "Source"] {
        return Err("expected Command, Code, Meaning and Source columns".into());
    }
    lines.next(); // Markdown header separator.
    let mut commands = BTreeSet::new();
    let mut rows = BTreeSet::new();
    for line in lines {
        let cells = split_row(line);
        let [command, code, meaning, link] = cells.as_slice() else {
            return Err(format!("expected four columns in {line}"));
        };
        if command.is_empty() || code.parse::<u8>().is_err() || meaning.is_empty() {
            return Err(format!("invalid exit row {line}"));
        }
        if !rows.insert((command.clone(), code.clone())) {
            return Err(format!("duplicate exit code {code} for {command}"));
        }
        commands.insert(command.clone());
        let (name, path) = link
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once("](../../"))
            .ok_or_else(|| format!("expected a link to a test in {line}"))?;
        let file = source(path);
        let test = exit_test_body(&file, name)
            .ok_or_else(|| format!("{command}: missing test {name} in {path}"))?;
        if !contains_code(test, code) {
            return Err(format!(
                "{command}: {name} does not contain exit code {code}"
            ));
        }
    }
    for name in required {
        if !commands.contains(name) {
            return Err(format!("missing exit row for {name}"));
        }
    }
    Ok(())
}

#[test]
fn exit_table_covers_commands_and_cites_tests_with_matching_codes() {
    let mut required = subcommands(&help(&[]));
    assert!(!required.is_empty(), "no commands found in long help");
    // A group whose rows name its subcommands has no row under its own name.
    for (group, row) in [
        ("config", "config check"),
        ("configure", "configure --dry-run"),
        ("fleet", "fleet list"),
        ("workflow", "workflow run"),
    ] {
        if required.remove(group) {
            required.insert(row.into());
        }
    }
    // Some commands are dispatched before the main argument parser runs.
    required.extend(
        [
            "flight report",
            "update --check",
            "doctor",
            "profiles",
            "capabilities",
            "usage",
            "configure --dry-run",
            "fleet list",
            "attach",
            "acp",
            "remote",
            "herdr",
            "workflow list",
            "workflow run",
            "workflow roster",
            "interactive",
            "print",
            "stream",
            "background",
        ]
        .map(str::to_owned),
    );
    let root = root();
    check_exit_table(&read(&root, EXIT_CODES), &required, |path| {
        read(&root, path)
    })
    .unwrap();
}

fn check_example_table(row: &str) -> Result<(), String> {
    let table = format!("| Command | Code | Meaning | Source |\n| --- | --- | --- | --- |\n{row}");
    let source = r#"
#[test]
fn interrupted() {
    assert_eq!(status.code(), Some(130));
}
#[test]
fn usage() {
    assert_eq!(status.code(), Some(2));
}
"#;
    check_exit_table(&table, &BTreeSet::from(["update".into()]), |_| {
        source.into()
    })
}

#[test]
fn removing_a_command_row_fails() {
    check_example_table("| update | 2 | Invalid flags | [usage](../../test.rs) |").unwrap();
    assert!(check_example_table("").unwrap_err().contains("update"));
}

#[test]
fn missing_exit_test_fails() {
    let row = "| update | 2 | Invalid flags | [absent](../../test.rs) |";
    assert!(check_example_table(row).unwrap_err().contains("absent"));
}

#[test]
fn mismatched_exit_code_fails() {
    for code in [2, 13] {
        let row = format!("| update | {code} | Interrupted | [interrupted](../../test.rs) |");
        assert!(
            check_example_table(&row)
                .unwrap_err()
                .contains("interrupted")
        );
    }
}

#[test]
fn offline_setup_and_flight_exit_codes() {
    let home = tempfile::tempdir().unwrap();
    let status = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_talaria"))
            .args(args)
            .env_clear()
            .env("HOME", home.path())
            .env("HERMES_HOME", home.path())
            .env("PATH", home.path())
            .current_dir(home.path())
            .output()
            .unwrap()
            .status
            .code()
    };
    assert_eq!(status(&["setup", "--check"]), Some(1));
    assert_eq!(status(&["setup"]), Some(2));
    assert_eq!(status(&["update", "--check", "--bad-flag"]), Some(2));
    assert_eq!(status(&["flight", "ls"]), Some(0));
    assert_eq!(status(&["flight", "summary", "--last"]), Some(1));
}

#[test]
fn print_and_stream_stop_codes() {
    use talaria_app::headless::{
        output::{StopPoint, judge},
        run::StopCause,
    };
    let stopped = |cause| judge(Some((cause, StopPoint::BeforeSubmit)), None, None, None).1;
    assert_eq!(
        judge(
            Some((StopCause::BudgetExhausted, StopPoint::AfterStart)),
            None,
            None,
            None,
        )
        .1,
        5
    );
    assert_eq!(stopped(StopCause::Timeout), 124);
    assert_eq!(stopped(StopCause::Signal(1)), 129);
    assert_eq!(stopped(StopCause::Signal(2)), 130);
    assert_eq!(stopped(StopCause::Signal(15)), 143);
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn read(root: &Path, file: &str) -> String {
    fs::read_to_string(root.join(file)).unwrap_or_else(|error| panic!("{file}:1: {error}"))
}

fn heading_sequence(text: &str, wanted: &[&str]) -> Vec<String> {
    let wanted: BTreeSet<&str> = wanted.iter().copied().collect();
    text.lines()
        .map(str::trim)
        .filter(|line| wanted.contains(line))
        .map(str::to_string)
        .collect()
}

fn strip_inline_code(line: &str) -> String {
    let mut out = String::new();
    let mut code = false;
    for ch in line.chars() {
        if ch == '`' {
            code = !code;
            continue;
        }
        if !code {
            out.push(ch);
        }
    }
    out
}

fn link_targets(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut targets = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '['
            || (chars[index] == '!' && index + 1 < chars.len() && chars[index + 1] == '[')
        {
            if chars[index] == '!' {
                index += 1;
            }
            if let Some(end) = find_link(&chars, index) {
                targets.push(chars[end.0..end.1].iter().collect());
                index = end.1 + 1;
                continue;
            }
        }
        index += 1;
    }
    targets
}

fn find_link(chars: &[char], open: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut index = open;
    while index < chars.len() {
        match chars[index] {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
        index += 1;
    }
    if index >= chars.len() || chars.get(index + 1) != Some(&'(') {
        return None;
    }
    let start = index + 2;
    let mut end = start;
    while end < chars.len() && chars[end] != ')' && chars[end] != ' ' {
        end += 1;
    }
    if end == start {
        return None;
    }
    Some((start, end))
}

fn link_targets_in(text: &str) -> Vec<String> {
    let mut fenced = false;
    let mut all = Vec::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            all.extend(link_targets(&strip_inline_code(line)));
        }
    }
    all
}

fn check_link(_root: &Path, file: &str, line: usize, base: &Path, target: &str) {
    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("mailto:")
    {
        return;
    }
    assert!(
        !target.starts_with('/'),
        "{file}:{line}: link target starts at the filesystem root"
    );
    if let Some(slash) = target.find('/') {
        assert!(
            !target[..slash].contains(':'),
            "{file}:{line}: link target uses another scheme"
        );
    } else {
        assert!(
            !target.contains(':'),
            "{file}:{line}: link target uses another scheme"
        );
    }
    let (path, anchor) = target.split_once('#').unwrap_or((target, ""));
    let path = path.split('?').next().unwrap_or(path);
    if path.is_empty() {
        let text = fs::read_to_string(base.join(file_name(file))).unwrap_or_default();
        assert!(
            heading_slugs(&text).contains(anchor),
            "{file}:{line}: missing anchor {anchor}"
        );
        return;
    }
    let full = base.join(path);
    assert!(
        full.exists(),
        "{file}:{line}: link target {path} does not exist"
    );
    if anchor.is_empty() {
        return;
    }
    assert!(
        path.ends_with(".md"),
        "{file}:{line}: anchor is on a file that is not markdown"
    );
    let text = fs::read_to_string(&full).unwrap_or_default();
    assert!(
        heading_slugs(&text).contains(anchor),
        "{file}:{line}: missing anchor {anchor} in {path}"
    );
}

fn file_name(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file)
}

fn heading_slugs(text: &str) -> BTreeSet<String> {
    let mut slugs = BTreeSet::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced || !line.starts_with('#') {
            continue;
        }
        let Some(text) = line.trim_start_matches('#').strip_prefix(' ') else {
            continue;
        };
        let slug = slug(text);
        let n = counts.entry(slug.clone()).or_insert(0);
        let unique = if *n == 0 { slug } else { format!("{slug}-{n}") };
        *n += 1;
        slugs.insert(unique);
    }
    slugs
}

fn slug(text: &str) -> String {
    let mut plain = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '`' {
            index += 1;
            while index < chars.len() && chars[index] != '`' {
                plain.push(chars[index]);
                index += 1;
            }
            index += 1;
            continue;
        }
        if chars[index] == '['
            && let Some((label, next)) = link_label(&chars, index)
        {
            plain.push_str(&label);
            index = next;
            continue;
        }
        plain.push(chars[index]);
        index += 1;
    }
    let mut out = String::new();
    for ch in plain.trim().chars() {
        let lower = if ch.is_ascii_uppercase() {
            ch.to_ascii_lowercase()
        } else {
            ch
        };
        if lower.is_alphanumeric() || lower == ' ' || lower == '-' || lower == '_' {
            if lower == ' ' {
                out.push('-');
            } else {
                out.push(lower);
            }
        }
    }
    out
}

fn link_label(chars: &[char], open: usize) -> Option<(String, usize)> {
    let mut index = open + 1;
    let mut label = String::new();
    while index < chars.len() && chars[index] != ']' {
        label.push(chars[index]);
        index += 1;
    }
    if chars.get(index + 1) != Some(&'(') {
        return None;
    }
    index += 2;
    while index < chars.len() && chars[index] != ')' {
        index += 1;
    }
    Some((label, index + 1))
}

fn scan_line(file: &str, line: usize, text: &str, fixture: bool, short_flag: bool) {
    for prefix in [
        format!("/{}", "Users"),
        format!("/{}", "home"),
        format!("/{}", "private"),
        format!("/{}", "tmp"),
        format!("/{}/{}", "var", "folders"),
    ] {
        assert!(!text.contains(&prefix), "{file}:{line}: local path prefix");
    }
    let authored = format!("{}{}", "Co-authored-b", "y");
    let generated = format!("{}{}", "Generated ", "with");
    assert!(!text.contains(&authored), "{file}:{line}: attribution line");
    assert!(
        !text.contains(&generated),
        "{file}:{line}: attribution line"
    );
    let flag = format!("{}{}", "un", "attended");
    let collapsed: String = text
        .chars()
        .filter(|ch| *ch != ' ' && *ch != '\t')
        .collect();
    for form in [
        format!("{flag}:true"),
        format!("\"{flag}\":true"),
        format!("{flag}=true"),
    ] {
        assert!(!collapsed.contains(&form), "{file}:{line}: flag set true");
    }
    assert!(!has_email(text), "{file}:{line}: email address");
    for name in profile_names(text, short_flag) {
        assert!(
            name == "default" || name == "fixture" || name == "<name>",
            "{file}:{line}: profile name {name}"
        );
    }
    let delete_command = text
        .split(|ch: char| ch.is_whitespace() || matches!(ch, '`' | ';' | '&' | '|'))
        .any(|word| word == "rm");
    if delete_command && text.contains(".talaria") {
        panic!("{file}:{line}: advice to delete the configuration directory");
    }
    if fixture {
        assert!(!text.contains("://"), "{file}:{line}: address in a fixture");
    }
    if !text.contains("Do not") && install_then_name(text) {
        panic!("{file}:{line}: registry install of the command");
    }
}

fn has_email(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'@' {
            let mut left = index;
            while left > 0 && is_email_local(bytes[left - 1]) {
                left -= 1;
            }
            if left < index {
                let mut right = index + 1;
                let mut dots = 0;
                let mut label = 0;
                let mut tld = 0;
                while right < bytes.len() && (is_email_domain(bytes[right]) || bytes[right] == b'.')
                {
                    if bytes[right] == b'.' {
                        if label == 0 {
                            break;
                        }
                        dots += 1;
                        tld = 0;
                        label = 0;
                    } else if bytes[right].is_ascii_alphabetic() && dots > 0 {
                        tld += 1;
                        label += 1;
                    } else {
                        label += 1;
                        tld = 0;
                    }
                    right += 1;
                }
                if dots > 0 && tld >= 2 {
                    return true;
                }
            }
        }
        index += 1;
    }
    false
}

fn is_email_local(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-'
}

fn profile_names(text: &str, short_flag: bool) -> Vec<String> {
    let mut names = Vec::new();
    let words: Vec<&str> = text.split_whitespace().collect();
    for (index, word) in words.iter().enumerate() {
        let flag = *word == "--profile" || (short_flag && *word == "-P");
        if flag && let Some(next) = words.get(index + 1) {
            names.push(
                (*next)
                    .trim_matches(|ch| ch == '"' || ch == '\'' || ch == ',')
                    .to_string(),
            );
        }
        if *word == "profile"
            && words.get(index + 1) == Some(&"named")
            && let Some(next) = words.get(index + 2)
        {
            names.push(
                (*next)
                    .trim_matches(|ch| matches!(ch, '"' | '\'' | ',' | '.'))
                    .to_string(),
            );
        }
    }
    names
}

fn install_then_name(text: &str) -> bool {
    for phrase in [
        "npm install",
        "cargo install",
        "pip install",
        "uv tool install",
    ] {
        if let Some(at) = text.find(phrase) {
            let after = &text[at + phrase.len()..];
            if after.contains("git+") {
                continue;
            }
            for word in after.split_whitespace() {
                let bare = word.trim_matches(|ch| matches!(ch, '`' | '"' | '\'' | ',' | '.'));
                if bare.starts_with("talaria@") {
                    return false;
                }
                if bare == "talaria" {
                    return true;
                }
            }
        }
    }
    false
}

fn help_has_short_profile() -> bool {
    help(&[]).contains("-P")
}

fn help(args: &[&str]) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
    command.args(args).arg("--help").current_dir(root());
    let output = command.output().expect("help");
    assert!(output.status.success(), "help exited {}", output.status);
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn check_bash_commands(root: &Path, file: &str) {
    let text = read(root, file);
    let mut fenced = false;
    let mut bash = false;
    for (number, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if fenced {
                fenced = false;
                bash = false;
            } else {
                fenced = true;
                bash = trimmed == "```bash";
            }
            continue;
        }
        if !bash {
            continue;
        }
        let mut words = trimmed.split_whitespace();
        if words.next() != Some("talaria") {
            continue;
        }
        let mut path: Vec<String> = Vec::new();
        let rest: Vec<&str> = words.collect();
        let mut cursor = help(&path.iter().map(String::as_str).collect::<Vec<_>>());
        for word in &rest {
            if word.starts_with('-') {
                break;
            }
            if subcommands(&cursor).contains(*word) {
                path.push((*word).to_string());
                cursor = help(&path.iter().map(String::as_str).collect::<Vec<_>>());
            } else {
                break;
            }
        }
        let final_help = help(&path.iter().map(String::as_str).collect::<Vec<_>>());
        for word in &rest {
            if let Some(flag) = word.strip_prefix("--") {
                let flag = flag.split('=').next().unwrap();
                if flag.is_empty() {
                    continue;
                }
                let needle = format!("--{flag}");
                assert!(
                    final_help.contains(&needle),
                    "{file}:{}: {needle} is not in help for talaria {}",
                    number + 1,
                    path.join(" ")
                );
            }
        }
    }
}

fn subcommands(help_text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut inside = false;
    for line in help_text.lines() {
        if !inside {
            if line.trim() == "Commands:" {
                inside = true;
            }
            continue;
        }
        if line.trim().is_empty() || (!line.starts_with(' ') && line.contains(':')) {
            break;
        }
        if let Some(name) = line.split_whitespace().next()
            && name.chars().all(|ch| ch.is_ascii_lowercase() || ch == '-')
        {
            names.insert(name.to_string());
        }
    }
    names
}

fn action_groups() -> Vec<(KeyContext, Vec<Action>)> {
    let mut groups: Vec<(KeyContext, Vec<Action>)> = Vec::new();
    for action in Action::ALL {
        let context = action.context();
        if let Some((_, list)) = groups.iter_mut().find(|(found, _)| *found == context) {
            list.push(action);
        } else {
            groups.push((context, vec![action]));
        }
    }
    groups
}

fn context_heading(context: KeyContext) -> String {
    let debug = format!("{context:?}");
    let mut words = Vec::new();
    let mut current = String::new();
    for ch in debug.chars() {
        if ch.is_uppercase() && !current.is_empty() {
            words.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        words.push(current);
    }
    let mut titled = Vec::new();
    for (index, word) in words.iter().enumerate() {
        if index == 0 {
            let mut chars = word.chars();
            let first = chars.next().unwrap().to_uppercase().to_string();
            titled.push(format!("{first}{}", chars.as_str().to_lowercase()));
        } else {
            titled.push(word.to_lowercase());
        }
    }
    format!("## {} keys", titled.join(" "))
}

struct KeyRow {
    line: usize,
    default_keys: String,
    /// The "What it does" cell, without the backticks Markdown wraps code in.
    what: String,
    config: String,
}

fn table_after_heading(text: &str, heading: &str) -> Option<Vec<KeyRow>> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|line| line.trim() == heading)?;
    let mut index = start + 1;
    while index < lines.len() && !lines[index].trim().starts_with('|') {
        if lines[index].trim().starts_with("## ") {
            return None;
        }
        index += 1;
    }
    if index >= lines.len() {
        return None;
    }
    let mut rows = Vec::new();
    while index < lines.len() && lines[index].trim().starts_with('|') {
        let cells = split_row(lines[index]);
        if cells.len() >= 4 && !cells[0].contains("---") && cells[0] != "Action" {
            rows.push(KeyRow {
                line: index + 1,
                default_keys: cells[1].clone(),
                what: cells[2].replace('`', ""),
                config: cells[3].clone(),
            });
        }
        index += 1;
    }
    Some(rows)
}

fn split_row(line: &str) -> Vec<String> {
    let mut cells: Vec<String> = line
        .trim()
        .trim_matches('|')
        .split('|')
        .map(|cell| cell.trim().trim_matches('`').trim().to_string())
        .collect();
    if cells.first().is_some_and(String::is_empty) {
        cells.remove(0);
    }
    if cells.last().is_some_and(String::is_empty) {
        cells.pop();
    }
    cells
}

fn chord_cell(cell: &str) -> BTreeSet<String> {
    split_chords(&cell.to_lowercase()).into_iter().collect()
}

fn split_chords(cell: &str) -> Vec<String> {
    if cell.trim() == "none" {
        return Vec::new();
    }
    cell.split(',')
        .map(|part| part.trim().to_string())
        .filter(|part| !part.is_empty() && part != "none")
        .collect()
}

struct SettingRow {
    line: usize,
    setting: String,
    outcome: String,
    new_path: String,
}

fn migration_rows(text: &str) -> Vec<SettingRow> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim() == "## Your config file")
        .unwrap_or_else(|| panic!("{MIGRATION}:1: the table does not exist"));
    let mut index = start + 1;
    while index < lines.len() && !lines[index].trim().starts_with('|') {
        index += 1;
    }
    assert!(
        index < lines.len(),
        "{MIGRATION}:1: the table does not exist"
    );
    let header = split_row(lines[index]);
    assert_eq!(
        header,
        vec!["0.6.5 setting", "Outcome", "0.7.0 setting", "What to do"],
        "{MIGRATION}:{}: table columns differ",
        index + 1
    );
    index += 1;
    let mut rows = Vec::new();
    while index < lines.len() && lines[index].trim().starts_with('|') {
        let cells = split_row(lines[index]);
        if cells.len() >= 4 && !cells[0].contains('-') {
            let outcome = cells[1].clone();
            assert!(
                matches!(
                    outcome.as_str(),
                    "kept" | "kept with a warning" | "moved" | "notice"
                ),
                "{MIGRATION}:{}: outcome {outcome} is not one of the four",
                index + 1
            );
            rows.push(SettingRow {
                line: index + 1,
                setting: cells[0].clone(),
                outcome,
                new_path: cells[2].clone(),
            });
        }
        index += 1;
    }
    rows
}

fn fixture_settings(root: &Path) -> BTreeMap<String, toml::Value> {
    let mut all = BTreeMap::new();
    for file in [
        "fixtures/config/config-0.6.5-defaults.toml",
        "fixtures/config/config-0.6.5-custom.toml",
    ] {
        let text = read(root, file);
        let table: toml::Table =
            toml::from_str(&text).unwrap_or_else(|error| panic!("{file}:1: {error}"));
        let mut found = Vec::new();
        collect_settings(&table, "", &mut found);
        for (path, value) in found {
            all.entry(path).or_insert(value);
        }
    }
    all
}

fn collect_settings(table: &toml::Table, prefix: &str, out: &mut Vec<(String, toml::Value)>) {
    if table.is_empty() && !prefix.is_empty() {
        out.push((prefix.to_string(), toml::Value::Table(table.clone())));
        return;
    }
    for (key, value) in table {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        match value {
            toml::Value::Table(child) if child.is_empty() => {
                out.push((path, value.clone()));
            }
            toml::Value::Table(child) => collect_settings(child, &path, out),
            other => out.push((path, other.clone())),
        }
    }
}

fn expand_setting(pattern: &str, universe: &BTreeMap<String, toml::Value>) -> Vec<String> {
    if let Some(table) = pattern.strip_suffix(".*") {
        universe
            .keys()
            .filter(|path| path.as_str() == table || path.starts_with(&format!("{table}.")))
            .cloned()
            .collect()
    } else if universe.contains_key(pattern) {
        vec![pattern.to_string()]
    } else {
        Vec::new()
    }
}

fn insert_path(root: &mut toml::Table, path: &str, value: toml::Value) {
    let mut parts: Vec<&str> = path.split('.').collect();
    let last = parts.pop().expect("path");
    let mut cursor = root;
    for part in parts {
        let entry = cursor
            .entry(part)
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        cursor = entry.as_table_mut().expect("table");
    }
    cursor.insert(last.to_string(), value);
}

fn one_setting_text(path: &str, value: &toml::Value) -> String {
    let mut table = toml::Table::new();
    insert_path(&mut table, path, value.clone());
    toml::to_string(&toml::Value::Table(table)).expect("setting")
}

fn pipeline_file(path: &Path) -> Vec<String> {
    let loaded = talaria_app::config::load_file(path);
    let (_map, key_notices) = KeyMap::from_entries(&loaded.config.keys);
    loaded.notices.into_iter().chain(key_notices).collect()
}

fn pipeline_for(dir: &Path, path: &str, value: &toml::Value) -> Vec<String> {
    let file = dir.join(path.replace('.', "-") + ".toml");
    fs::write(&file, one_setting_text(path, value)).expect("write setting");
    pipeline_file(&file)
}

fn chords_for(
    dir: &Path,
    path: &str,
    value: &toml::Value,
    action: Action,
) -> (Vec<String>, BTreeSet<String>) {
    let file = dir.join(format!("chords-{}.toml", path.replace('.', "-")));
    fs::write(&file, one_setting_text(path, value)).expect("write setting");
    let loaded = talaria_app::config::load_file(&file);
    let (map, notices) = KeyMap::from_entries(&loaded.config.keys);
    let labels = map
        .chords(action)
        .iter()
        .map(|chord| chord.label().to_lowercase())
        .collect();
    (notices, labels)
}

fn value_chords(value: &toml::Value) -> BTreeSet<String> {
    match value {
        toml::Value::String(text) => chord_cell(text),
        toml::Value::Array(items) => items
            .iter()
            .filter_map(toml::Value::as_str)
            .flat_map(chord_cell)
            .collect(),
        _ => BTreeSet::new(),
    }
}

fn text_block_after_table(text: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.trim() == "## Your config file")?;
    let mut index = start + 1;
    while index < lines.len() && !lines[index].trim().starts_with('|') {
        index += 1;
    }
    while index < lines.len() && lines[index].trim().starts_with('|') {
        index += 1;
    }
    while index < lines.len() && lines[index].trim() != "```text" {
        if lines[index].trim().starts_with("## ") {
            return None;
        }
        index += 1;
    }
    if index >= lines.len() {
        return None;
    }
    index += 1;
    let mut block = Vec::new();
    while index < lines.len() && lines[index].trim() != "```" {
        block.push(lines[index].to_string());
        index += 1;
    }
    Some(block)
}

fn notice_count_sentence(line: &str) -> Option<usize> {
    let prefix = "A file holding every 0.6.5 default shows ";
    let suffix = " notices.";
    let number = line.strip_prefix(prefix)?.strip_suffix(suffix)?;
    if number.is_empty() || !number.chars().all(|ch| ch.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

fn section_until_next_h2(text: &str, heading: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().position(|line| line.trim() == heading)?;
    let mut body = Vec::new();
    for line in lines.iter().skip(start + 1) {
        if line.starts_with("## ") {
            break;
        }
        body.push(*line);
    }
    Some(body.join("\n"))
}
