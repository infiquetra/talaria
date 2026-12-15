//! Help for every command group, the shell completions and the manual page.
//!
//! All three are built from the command table in `talaria_cli::args`. These tests hold the
//! table to the binary: every group it names runs and answers `--help`, nothing in the tree
//! lacks a description, and the groups that read their command line by hand take the words
//! their help advertises.

use std::path::Path;
use std::process::{Command, Output, Stdio};

use clap::Command as Grammar;
use talaria_cli::args::{COMMAND_GROUPS, command_tree};

/// The command groups, written out so that a change to the table is a change here too.
const GROUPS: [&str; 16] = [
    "acp",
    "attach",
    "capabilities",
    "completions",
    "config",
    "configure",
    "doctor",
    "fleet",
    "flight",
    "herdr",
    "profiles",
    "remote",
    "setup",
    "update",
    "usage",
    "workflow",
];

/// Run the binary with nothing of this machine in its environment but a search path.
fn talaria(home: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
    command
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .current_dir(home)
        .stdin(Stdio::null());
    if let Some(profile) = crate::support::coverage_profile() {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    command.output().expect("talaria runs")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| (*word).to_owned()).collect()
}

/// The whole tree as the completion generators see it: built, so that the help flags and the
/// help subcommands clap adds are in it.
fn built_tree() -> Grammar {
    let mut tree = command_tree();
    tree.build();
    tree
}

/// Every flag, argument and subcommand under `command` that has no description, as the words
/// that reach it.
fn undescribed(command: &Grammar) -> Vec<String> {
    fn walk(command: &Grammar, path: &str, missing: &mut Vec<String>) {
        for argument in command.get_arguments() {
            let described = argument
                .get_help()
                .is_some_and(|help| !help.to_string().trim().is_empty());
            if !described {
                let name = match argument.get_long() {
                    Some(long) => format!("--{long}"),
                    None => format!("<{}>", argument.get_id()),
                };
                missing.push(format!("{path} {name}"));
            }
        }
        for subcommand in command.get_subcommands() {
            let below = format!("{path} {}", subcommand.get_name());
            let described = subcommand
                .get_about()
                .is_some_and(|about| !about.to_string().trim().is_empty());
            if !described {
                missing.push(below.clone());
            }
            walk(subcommand, &below, missing);
        }
    }
    let mut missing = Vec::new();
    walk(command, command.get_name(), &mut missing);
    missing
}

/// The `Commands:` rows of a help text, as name and description.
fn command_rows(help: &str) -> Vec<(String, String)> {
    help.lines()
        .skip_while(|line| line.trim() != "Commands:")
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .map(|line| {
            let line = line.trim();
            let (name, description) = line.split_once(' ').unwrap_or((line, ""));
            (name.to_owned(), description.trim().to_owned())
        })
        .collect()
}

#[test]
fn the_command_table_names_the_sixteen_groups() {
    let names: Vec<&str> = COMMAND_GROUPS.iter().map(|group| group.name).collect();
    assert_eq!(names, GROUPS);
}

#[test]
fn only_a_leading_word_selects_a_group() {
    use talaria_cli::args::command_group;
    assert_eq!(command_group(&[]), None);
    for group in GROUPS {
        assert_eq!(command_group(&words(&[group])), Some(group));
        assert_eq!(command_group(&words(&[group, "--json"])), Some(group));
        // After `--`, and anywhere but first, the word is a prompt.
        assert_eq!(command_group(&words(&["--", group])), None);
        assert_eq!(command_group(&words(&["-p", group])), None);
        assert_eq!(command_group(&words(&[&group.to_uppercase()])), None);
        let sentence = format!("{group} of tokens");
        assert_eq!(command_group(&words(&[&sentence])), None);
    }
    // No word outside the table runs a group, `help` included.
    for word in ["help", "panes", "completion", "man"] {
        assert_eq!(command_group(&words(&[word])), None);
    }
}

#[test]
fn top_level_help_lists_every_group_with_its_description() {
    let home = tempfile::tempdir().expect("home");
    for flag in ["--help", "-h"] {
        let output = talaria(home.path(), &[flag]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stderr(&output), "");
        let rows = command_rows(&stdout(&output));
        let expected: Vec<(String, String)> = COMMAND_GROUPS
            .iter()
            .map(|group| {
                let about = group.command().get_about().map(ToString::to_string);
                (group.name.to_owned(), about.unwrap_or_default())
            })
            .collect();
        assert_eq!(rows, expected, "{flag}");
        for (name, description) in &rows {
            assert!(!description.is_empty(), "{name} has no description");
        }
    }
}

#[test]
fn every_group_answers_help_and_h_with_exit_0() {
    let home = tempfile::tempdir().expect("home");
    for group in GROUPS {
        for flag in ["--help", "-h"] {
            let output = talaria(home.path(), &[group, flag]);
            assert_eq!(
                output.status.code(),
                Some(0),
                "talaria {group} {flag}: {}",
                stderr(&output)
            );
            assert_eq!(stderr(&output), "", "talaria {group} {flag}");
            let help = stdout(&output);
            assert!(
                help.contains("Usage:") && help.contains(group),
                "talaria {group} {flag} printed no usage:\n{help}"
            );
        }
    }
}

/// What clap's own help command takes: `help`, and `help` followed by the words of any command
/// beside it, to any depth. Each prints help itself.
fn help_topics(help: &Grammar, path: &[String], requests: &mut Vec<Vec<String>>) {
    requests.push(path.to_vec());
    for topic in help.get_subcommands() {
        let mut below = path.to_vec();
        below.push(topic.get_name().to_owned());
        help_topics(topic, &below, requests);
    }
}

/// The command lines that ask each command in the tree for its help.
fn help_requests(command: &Grammar, path: &[String], requests: &mut Vec<Vec<String>>) {
    for subcommand in command.get_subcommands() {
        let mut below = path.to_vec();
        below.push(subcommand.get_name().to_owned());
        if subcommand.get_name() == "help" {
            help_topics(subcommand, &below, requests);
            continue;
        }
        for flag in ["--help", "-h"] {
            let mut asked = below.clone();
            asked.push(flag.to_owned());
            requests.push(asked);
        }
        help_requests(subcommand, &below, requests);
    }
}

#[test]
fn every_command_in_the_tree_answers_help_with_exit_0() {
    let home = tempfile::tempdir().expect("home");
    let mut requests = Vec::new();
    help_requests(&built_tree(), &[], &mut requests);
    assert!(
        requests.len() > 2 * GROUPS.len(),
        "the tree has no nested commands: {requests:?}"
    );
    // The scripts offer `help` under a group whose parser takes it, down to the last command.
    for asked in [
        &["remote", "help", "add"][..],
        &["workflow", "help", "skill", "install"],
    ] {
        assert!(
            requests.contains(&words(asked)),
            "talaria {} is not asked for",
            asked.join(" ")
        );
    }
    for request in requests {
        let args: Vec<&str> = request.iter().map(String::as_str).collect();
        let output = talaria(home.path(), &args);
        assert_eq!(
            output.status.code(),
            Some(0),
            "talaria {}: {}",
            request.join(" "),
            stderr(&output)
        );
        assert!(
            stdout(&output).contains("Usage:"),
            "talaria {} printed no usage",
            request.join(" ")
        );
    }
}

#[test]
fn no_empty_help() {
    let missing = undescribed(&built_tree());
    assert!(
        missing.is_empty(),
        "{} without a description:\n{}",
        missing.len(),
        missing.join("\n")
    );
}

#[test]
fn the_help_check_reports_a_bare_flag_argument_and_subcommand_at_any_depth() {
    use clap::Arg;
    let leaf = Grammar::new("leaf")
        .about("A described command")
        .arg(Arg::new("bare-flag").long("bare-flag"))
        .arg(Arg::new("bare-argument"))
        .arg(Arg::new("blank").long("blank").help("  "))
        .arg(Arg::new("described").long("described").help("Described"))
        .subcommand(Grammar::new("bare-command"));
    let tree =
        Grammar::new("tool").subcommand(Grammar::new("group").about("A group").subcommand(leaf));
    assert_eq!(
        undescribed(&tree),
        [
            "tool group leaf --bare-flag",
            "tool group leaf <bare-argument>",
            "tool group leaf --blank",
            "tool group leaf bare-command",
        ]
    );
}

/// A group that reads its command line by hand, and the usage error it answers with.
struct HandParsed {
    group: &'static str,
    usage_error: fn(&[String]) -> Option<String>,
}

fn config_usage_error(args: &[String]) -> Option<String> {
    // `talaria config` is handed the words after its own.
    talaria_cli::config_cmd::usage_error(&args[1..])
}

const HAND_PARSED: [HandParsed; 4] = [
    HandParsed {
        group: "acp",
        usage_error: talaria_cli::acp_cmd::usage_error,
    },
    HandParsed {
        group: "capabilities",
        usage_error: talaria_cli::capabilities_cmd::usage_error,
    },
    HandParsed {
        group: "config",
        usage_error: config_usage_error,
    },
    HandParsed {
        group: "configure",
        usage_error: talaria_cli::configure_cmd::usage_error,
    },
];

/// One value for an argument: the first of its listed values, or a plain word.
fn sample_values(argument: &clap::Arg) -> Vec<String> {
    let listed: Vec<String> = argument
        .get_possible_values()
        .iter()
        .map(|value| value.get_name().to_owned())
        .collect();
    if listed.is_empty() {
        vec!["sample".to_owned()]
    } else {
        listed
    }
}

fn takes_a_value(argument: &clap::Arg) -> bool {
    argument
        .get_num_args()
        .is_some_and(|count| count.takes_values())
}

/// Command lines that use every word `command` advertises: each subcommand, each option on
/// its own with the required ones beside it, and each listed value of each argument.
fn advertised(command: &Grammar, path: &[String], lines: &mut Vec<Vec<String>>) {
    for subcommand in command.get_subcommands() {
        let mut below = path.to_vec();
        below.push(subcommand.get_name().to_owned());
        advertised(subcommand, &below, lines);
    }
    if command.get_subcommands().next().is_some() {
        return;
    }
    let is_help = |argument: &&clap::Arg| argument.get_id() == "help";
    let required: Vec<String> = command
        .get_arguments()
        .filter(|argument| !is_help(argument) && !argument.is_positional())
        .filter(|argument| argument.is_required_set())
        .map(|argument| format!("--{}", argument.get_long().expect("a long name")))
        .collect();
    let positionals: Vec<&clap::Arg> = command.get_positionals().collect();
    let mut base = path.to_vec();
    base.extend(required.iter().cloned());
    // Each listed value of each argument, with the first value of the others.
    let mut with_arguments = Vec::new();
    for (index, argument) in positionals.iter().enumerate() {
        for value in sample_values(argument) {
            let mut line = base.clone();
            for (other, argument) in positionals.iter().enumerate() {
                line.push(if other == index {
                    value.clone()
                } else {
                    sample_values(argument).remove(0)
                });
            }
            with_arguments.push(line);
        }
    }
    if with_arguments.is_empty() {
        with_arguments.push(base);
    }
    for option in command
        .get_arguments()
        .filter(|argument| !is_help(argument) && !argument.is_positional())
        .filter(|argument| !argument.is_required_set())
    {
        let mut line = with_arguments[0].clone();
        line.push(format!("--{}", option.get_long().expect("a long name")));
        if takes_a_value(option) {
            line.push(sample_values(option).remove(0));
        }
        lines.push(line);
    }
    lines.extend(with_arguments);
}

#[test]
fn hand_parsed_groups_take_every_word_their_help_advertises() {
    let tree = built_tree();
    for hand_parsed in &HAND_PARSED {
        let group = tree
            .find_subcommand(hand_parsed.group)
            .expect("the group is in the tree");
        let mut lines = Vec::new();
        advertised(group, &[hand_parsed.group.to_owned()], &mut lines);
        assert!(
            !lines.is_empty(),
            "{} advertises nothing",
            hand_parsed.group
        );
        for line in lines {
            assert_eq!(
                (hand_parsed.usage_error)(&line),
                None,
                "talaria {} is advertised and refused",
                line.join(" ")
            );
            // Help is advertised on every command, and is taken after any of its words.
            for flag in ["--help", "-h"] {
                let mut asked = line.clone();
                asked.push(flag.to_owned());
                assert_eq!(
                    (hand_parsed.usage_error)(&asked),
                    None,
                    "talaria {} is refused",
                    asked.join(" ")
                );
            }
        }
    }
}

#[test]
fn capabilities_help_shows_the_order_its_parser_takes() {
    let home = tempfile::tempdir().expect("home");
    let help = stdout(&talaria(home.path(), &["capabilities", "--help"]));
    assert!(
        help.contains("\nUsage: talaria capabilities <LIST> [--json] [--profile <name>]\n"),
        "{help}"
    );
    let usage_error = talaria_cli::capabilities_cmd::usage_error;
    let shown = words(&["capabilities", "skills", "--json", "--profile", "work"]);
    assert_eq!(usage_error(&shown), None);
    // The list comes first. An option in front of it is read as the list, as it always was.
    let reversed = words(&["capabilities", "--json", "skills"]);
    assert_eq!(
        usage_error(&reversed).as_deref(),
        Some("talaria capabilities: unknown list --json; use skills, toolsets or plugins")
    );
}

#[test]
fn hand_parsed_groups_take_the_launch_options_configure_advertises() {
    // `--profile`, and `--provider` with `--model`, go before the word `configure`.
    for line in [
        &[
            "--profile",
            "work",
            "configure",
            "--dry-run",
            "use",
            "a",
            "larger",
            "model",
        ][..],
        &[
            "--provider",
            "ollama-cloud",
            "--model",
            "minimax-m3.1-flash",
            "configure",
            "--dry-run",
            "--json",
            "request",
        ],
    ] {
        let line = words(line);
        assert_eq!(talaria_cli::args::command_group(&line), Some("configure"));
        assert_eq!(talaria_cli::configure_cmd::usage_error(&line), None);
    }
}

#[test]
fn hand_parsed_groups_keep_their_messages_and_exit_2_for_other_words() {
    let home = tempfile::tempdir().expect("home");
    let acp = "Usage: talaria acp <agents [--probe] | serve [--profile <name> | --remote <name>] [--session <id>]>\n";
    let serve = "Usage: talaria acp serve [--profile <name> | --remote <name>] [--session <id>]\n";
    let capabilities =
        "Usage: talaria capabilities <skills|toolsets|plugins> [--json] [--profile <name>]\n";
    let cases: [(&[&str], String); 14] = [
        (&["acp"], acp.to_owned()),
        (&["acp", "panes"], acp.to_owned()),
        (&["acp", "help"], acp.to_owned()),
        (&["acp", "agents", "--verbose"], acp.to_owned()),
        (
            &["acp", "serve", "--verbose"],
            format!("talaria acp serve: unknown option.\n{serve}"),
        ),
        (
            &["acp", "serve", "--profile", "a", "--remote", "b"],
            format!("talaria acp serve: cannot combine --profile and --remote.\n{serve}"),
        ),
        (&["capabilities"], capabilities.to_owned()),
        (
            &["capabilities", "tools"],
            "talaria capabilities: unknown list tools; use skills, toolsets or plugins\n"
                .to_owned(),
        ),
        (
            &["capabilities", "skills", "--verbose"],
            "talaria capabilities: unexpected argument --verbose\n".to_owned(),
        ),
        (
            &["config"],
            "Usage: talaria config check [--json]\n".to_owned(),
        ),
        (
            &["config", "check", "--verbose"],
            "Usage: talaria config check [--json]\n".to_owned(),
        ),
        (
            &["configure", "--dry-run", "--verbose", "request"],
            "Unknown configure option.\n".to_owned(),
        ),
        (
            &["configure", "request"],
            "Applying needs the terminal UI: run talaria and type /configure.\n".to_owned(),
        ),
        (
            &["herdr"],
            "talaria herdr is retired. Use `hc ls --json` to list Herdr terminals.\n".to_owned(),
        ),
    ];
    for (args, message) in cases {
        let output = talaria(home.path(), args);
        assert_eq!(output.status.code(), Some(2), "talaria {}", args.join(" "));
        assert_eq!(stdout(&output), "", "talaria {}", args.join(" "));
        assert_eq!(stderr(&output), message, "talaria {}", args.join(" "));
    }
    for hand_parsed in &HAND_PARSED {
        let line = words(&[hand_parsed.group, "--no-such-option"]);
        assert!(
            (hand_parsed.usage_error)(&line).is_some(),
            "talaria {} --no-such-option is taken",
            hand_parsed.group
        );
    }
}

#[test]
fn herdr_is_listed_as_retired_and_advertises_nothing_to_run() {
    let tree = built_tree();
    let herdr = tree.find_subcommand("herdr").expect("herdr is in the tree");
    assert_eq!(herdr.get_subcommands().count(), 0);
    let taken: Vec<&str> = herdr
        .get_arguments()
        .map(|argument| argument.get_id().as_str())
        .collect();
    assert_eq!(taken, ["help"]);
    let about = herdr
        .get_about()
        .map(ToString::to_string)
        .unwrap_or_default();
    assert!(about.starts_with("Retired"), "{about}");
    assert!(about.contains("hc ls --json"), "{about}");
}

#[test]
fn the_launch_parser_takes_no_command_groups() {
    use clap::Parser;
    // The tree is for help, completions and the manual page. The launch still reads a group's
    // word as a prompt, so its own usage errors and exit codes are what they were.
    for group in GROUPS {
        let cli = talaria_cli::args::Cli::try_parse_from(["talaria", group])
            .unwrap_or_else(|error| panic!("talaria {group}: {error}"));
        assert_eq!(cli.prompt.as_deref(), Some(group));
    }
    let home = tempfile::tempdir().expect("home");
    let output = talaria(home.path(), &["help"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr(&output).contains("a prompt on the command line only works with -p"),
        "{}",
        stderr(&output)
    );
}

/// A file's worth of standard output from `talaria completions <what>`, exit 0 required.
fn completions(home: &Path, what: &str) -> String {
    let output = talaria(home, &["completions", what]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "completions {what}: {}",
        stderr(&output)
    );
    assert_eq!(stderr(&output), "", "completions {what}");
    stdout(&output)
}

/// Every command in the tree as the words that reach it, without clap's help commands.
fn command_paths(command: &Grammar, path: &[String], paths: &mut Vec<Vec<String>>) {
    for subcommand in command.get_subcommands() {
        if subcommand.get_name() == "help" {
            continue;
        }
        let mut below = path.to_vec();
        below.push(subcommand.get_name().to_owned());
        paths.push(below.clone());
        command_paths(subcommand, &below, paths);
    }
}

#[test]
fn completions_print_a_script_for_bash_zsh_and_fish_and_exit_0() {
    let home = tempfile::tempdir().expect("home");
    let mut paths = Vec::new();
    command_paths(&built_tree(), &[], &mut paths);
    let bash = completions(home.path(), "bash");
    assert!(bash.contains("complete -F _talaria"), "not a bash script");
    for path in &paths {
        // One case arm per command, named by the words that reach it.
        let arm = format!(
            "talaria__subcmd__{})",
            path.join("__subcmd__").replace('-', "__subcmd__")
        );
        assert!(bash.contains(&arm), "bash completes no {}", path.join(" "));
    }
    let zsh = completions(home.path(), "zsh");
    assert!(zsh.starts_with("#compdef talaria\n"), "not a zsh script");
    let fish = completions(home.path(), "fish");
    assert!(fish.contains("complete -c talaria"), "not a fish script");
    for group in COMMAND_GROUPS {
        let about = group.command().get_about().map(ToString::to_string);
        let about = about.unwrap_or_default();
        let name = group.name;
        // Each script holds the description inside single quotes, with the characters its
        // shell reads specially there written so that they are text.
        let mut for_zsh = String::new();
        for character in about.chars() {
            match character {
                '\'' => for_zsh.push_str("'\\''"),
                '\\' | '[' | ']' | ':' | '$' | '`' => {
                    for_zsh.push('\\');
                    for_zsh.push(character);
                }
                _ => for_zsh.push(character),
            }
        }
        let row = format!("'{name}:{for_zsh}' \\");
        assert!(zsh.contains(&row), "zsh does not describe {name}");
        let for_fish = about.replace('\\', "\\\\").replace('\'', "\\'");
        let row = format!("-a \"{name}\" -d '{for_fish}'");
        assert!(fish.contains(&row), "fish does not describe {name}");
    }
}

#[test]
fn completions_and_the_manual_page_are_the_same_on_any_machine() {
    // One run has nothing: no home folder, no search path, a narrow terminal.
    let bare = |what: &str| {
        let scratch = tempfile::tempdir().expect("folder");
        let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
        command
            .args(["completions", what])
            .env_clear()
            .env("COLUMNS", "20")
            .current_dir(scratch.path())
            .stdin(Stdio::null());
        if let Some(profile) = crate::support::coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        let output = command.output().expect("talaria runs");
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stderr(&output), "");
        stdout(&output)
    };
    // The other has settings that any command reading them would report: a settings file
    // that does not parse, and folders for Hermes and for recordings that are plain files.
    let home = tempfile::tempdir().expect("home");
    std::fs::create_dir(home.path().join(".talaria")).expect("settings folder");
    std::fs::write(home.path().join(".talaria/config.toml"), "not [toml").expect("settings");
    std::fs::write(home.path().join("plain-file"), "").expect("file");
    let listing = |folder: &Path| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .expect("listing")
            .map(|entry| {
                entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    };
    let before = (listing(home.path()), listing(&home.path().join(".talaria")));
    let furnished = |what: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
        command
            .args(["completions", what])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home.path())
            .env("HERMES_HOME", home.path().join("plain-file"))
            .env("TALARIA_FLIGHT_DIR", home.path().join("plain-file"))
            .env("TALARIA_CONFIG_DIR", home.path().join("plain-file"))
            .env("COLUMNS", "200")
            .current_dir(home.path())
            .stdin(Stdio::null());
        if let Some(profile) = crate::support::coverage_profile() {
            command.env("LLVM_PROFILE_FILE", profile);
        }
        let output = command.output().expect("talaria runs");
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stderr(&output), "", "the settings were read");
        stdout(&output)
    };
    for what in ["bash", "zsh", "fish", "man"] {
        let first = bare(what);
        assert!(!first.is_empty(), "completions {what} printed nothing");
        assert_eq!(first, bare(what), "completions {what} differs between runs");
        assert_eq!(
            first,
            furnished(what),
            "completions {what} depends on the machine"
        );
    }
    let after = (listing(home.path()), listing(&home.path().join(".talaria")));
    assert_eq!(before, after, "completions wrote into the home folder");
}

#[test]
fn completions_refuse_an_unknown_shell_with_exit_2() {
    let home = tempfile::tempdir().expect("home");
    for args in [
        &["completions"][..],
        &["completions", "powershell"],
        &["completions", "BASH"],
        &["completions", "bash", "zsh"],
        &["completions", "--shell", "bash"],
    ] {
        let output = talaria(home.path(), args);
        assert_eq!(output.status.code(), Some(2), "talaria {}", args.join(" "));
        assert_eq!(stdout(&output), "", "talaria {}", args.join(" "));
        assert!(
            stderr(&output).starts_with("error: "),
            "talaria {}: {}",
            args.join(" "),
            stderr(&output)
        );
    }
    let refused = stderr(&talaria(home.path(), &["completions", "powershell"]));
    assert!(
        refused.contains("[possible values: bash, zsh, fish, man]"),
        "{refused}"
    );
    // A refused value cannot move the cursor or start a new line of its own.
    let hostile = talaria(
        home.path(),
        &["completions", "\u{1b}[2J\u{1b}]0;x\u{7}\nrm -rf"],
    );
    assert_eq!(hostile.status.code(), Some(2));
    let refused = stderr(&hostile);
    assert!(
        !refused.contains('\u{1b}') && !refused.contains('\u{7}'),
        "{refused:?}"
    );
    assert!(refused.contains("\\n"), "{refused:?}");
    assert!(!refused.contains("\nrm -rf"), "{refused:?}");
}

#[test]
fn completions_exit_1_when_the_output_cannot_be_written() {
    // A pipe nobody reads from: the first write to it fails.
    let (reader, writer) = std::io::pipe().expect("pipe");
    drop(reader);
    let home = tempfile::tempdir().expect("home");
    let mut command = Command::new(env!("CARGO_BIN_EXE_talaria"));
    command
        .args(["completions", "zsh"])
        .env_clear()
        .env("HOME", home.path())
        .stdin(Stdio::null())
        .stdout(writer)
        .stderr(Stdio::piped());
    if let Some(profile) = crate::support::coverage_profile() {
        command.env("LLVM_PROFILE_FILE", profile);
    }
    let output = command.output().expect("talaria runs");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr(&output),
        "talaria completions: could not write the output.\n"
    );
}

#[test]
fn the_manual_page_is_roff_that_names_every_group() {
    let home = tempfile::tempdir().expect("home");
    let page = completions(home.path(), "man");
    assert!(
        page.contains("\n.TH TALARIA 1 \"\" \"talaria "),
        "no title line:\n{page}"
    );
    for section in ["NAME", "SYNOPSIS", "DESCRIPTION", "OPTIONS", "COMMANDS"] {
        assert!(page.contains(&format!("\n.SH {section}\n")), "no {section}");
    }
    let commands = page
        .split_once("\n.SH COMMANDS\n")
        .and_then(|(_, rest)| rest.split_once("\n.SH "))
        .map(|(commands, _)| commands)
        .expect("a COMMANDS section");
    let rows: Vec<&str> = commands
        .lines()
        .filter(|line| line.starts_with("\\fBtalaria "))
        .collect();
    let expected: Vec<String> = GROUPS
        .iter()
        .map(|group| format!("\\fBtalaria {group}\\fR"))
        .collect();
    assert_eq!(rows, expected);
    // Only this page is installed, so it names no page of its own for a group.
    assert!(!page.contains("(1)"), "the page points at another page");
    // The lines that define the apostrophe come once, before anything else.
    assert_eq!(page.matches(".ds Aq").count(), 2, "{page}");
    assert!(page.starts_with(".ie \\n(.g .ds Aq \\(aq\n.el .ds Aq '\n.TH "));
}

/// A program on this machine, if it has one under one of the usual folders.
fn installed(program: &str) -> Option<std::path::PathBuf> {
    ["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"]
        .iter()
        .map(|folder| Path::new(folder).join(program))
        .find(|path| path.is_file())
}

/// What bash offers for a command line, completing its last word, and what it wrote to
/// standard error. The shell has no search path, so it can start no program.
fn bash_offers(script: &Path, line: &[&str]) -> (Vec<String>, String) {
    const COMPLETE: &str = r#"source "$1"; shift
COMP_WORDS=("$@"); COMP_CWORD=$(( ${#COMP_WORDS[@]} - 1 ))
_talaria talaria "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}"
printf '%s\n' "${COMPREPLY[@]}""#;
    let output = Command::new("/bin/bash")
        .args(["--noprofile", "--norc", "-c", COMPLETE, "bash"])
        .arg(script)
        .args(line)
        .env_clear()
        .env("PATH", "")
        .stdin(Stdio::null())
        .output()
        .expect("bash runs");
    assert!(output.status.success(), "bash failed: {}", stderr(&output));
    let offered = stdout(&output)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    (offered, stderr(&output))
}

#[test]
fn bash_offers_every_group_and_subcommand_and_runs_nothing() {
    let home = tempfile::tempdir().expect("home");
    let script = home.path().join("talaria.bash");
    std::fs::write(&script, completions(home.path(), "bash")).expect("script");
    let (offered, complaints) = bash_offers(&script, &["talaria", ""]);
    assert_eq!(complaints, "");
    for group in GROUPS {
        assert!(
            offered.iter().any(|word| word == group),
            "no {group}: {offered:?}"
        );
    }
    assert!(
        offered.iter().any(|word| word == "--worktree"),
        "{offered:?}"
    );
    assert!(!offered.iter().any(|word| word == "help"), "{offered:?}");
    let tree = built_tree();
    let mut paths = Vec::new();
    command_paths(&tree, &[], &mut paths);
    for path in paths {
        let command = path
            .iter()
            .try_fold(&tree, |command, word| command.find_subcommand(word))
            .expect("the path is in the tree");
        let mut line = vec!["talaria"];
        line.extend(path.iter().map(String::as_str));
        line.push("");
        let (offered, complaints) = bash_offers(&script, &line);
        // Help text holds backticks, quotes and dollar signs. None of it is run.
        assert_eq!(complaints, "", "talaria {}", path.join(" "));
        for subcommand in command.get_subcommands() {
            let name = subcommand.get_name();
            assert!(
                offered.iter().any(|word| word == name),
                "talaria {} offers no {name}: {offered:?}",
                path.join(" ")
            );
        }
        assert!(
            offered.iter().any(|word| word == "--help"),
            "talaria {} offers no --help: {offered:?}",
            path.join(" ")
        );
    }
    let (offered, _) = bash_offers(&script, &["talaria", "completions", ""]);
    assert_eq!(offered, ["-h", "--help", "bash", "zsh", "fish", "man"]);
}

#[test]
fn the_word_lists_bash_expands_hold_only_plain_words() {
    // bash expands the word list it is given to complete from, so a `$` or a backtick in one
    // would run. The lists hold option names, command names and listed values only.
    let home = tempfile::tempdir().expect("home");
    let bash = completions(home.path(), "bash");
    let lists: Vec<&str> = bash
        .lines()
        .filter_map(|line| line.trim().strip_prefix("opts=\""))
        .collect();
    assert!(
        lists.len() > GROUPS.len(),
        "found {} word lists",
        lists.len()
    );
    for list in lists {
        let list = list.strip_suffix('"').expect("a closed list");
        let plain = list
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || " -_<>[].".contains(character));
        assert!(plain, "{list}");
    }
    assert!(!bash.contains('`'), "a backtick reached the bash script");
}

#[test]
fn the_zsh_script_escapes_what_zsh_would_expand_in_a_description() {
    let home = tempfile::tempdir().expect("home");
    let zsh = completions(home.path(), "zsh");
    // The descriptions do hold backticks, so this is not vacuous.
    assert!(zsh.contains("\\`"), "no description holds a backtick");
    let characters: Vec<char> = zsh.chars().collect();
    for (index, character) in characters.iter().enumerate() {
        if *character == '`' {
            assert_eq!(characters[index - 1], '\\', "a bare backtick at {index}");
        }
    }
    assert!(
        !zsh.contains("$("),
        "a command substitution in the zsh script"
    );
}

#[test]
fn no_argument_description_holds_what_zsh_would_expand() {
    // The zsh script writes an option's or a command's description with its backticks and
    // dollar signs escaped. An argument's description is written as it is, so it holds none.
    fn walk(command: &Grammar, path: &str, found: &mut Vec<String>) {
        for argument in command.get_positionals() {
            let help = argument.get_help().map(ToString::to_string);
            let help = help.unwrap_or_default();
            if help.contains(['`', '$', '\\']) {
                found.push(format!("{path} <{}>: {help}", argument.get_id()));
            }
        }
        for subcommand in command.get_subcommands() {
            walk(
                subcommand,
                &format!("{path} {}", subcommand.get_name()),
                found,
            );
        }
    }
    let mut found = Vec::new();
    walk(&built_tree(), "talaria", &mut found);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_scripts_and_the_page_pass_the_checkers_this_machine_has() {
    let home = tempfile::tempdir().expect("home");
    let checks: [(&str, &str, &[&str]); 4] = [
        ("bash", "bash", &["-n"]),
        ("zsh", "zsh", &["-n"]),
        ("fish", "fish", &["--no-execute"]),
        // A page without a date is a warning to mandoc; anything it cannot read is an error.
        ("man", "mandoc", &["-T", "lint", "-W", "error"]),
    ];
    let mut checked = Vec::new();
    for (what, program, flags) in checks {
        let Some(program) = installed(program) else {
            continue;
        };
        let file = home.path().join(format!("talaria.{what}"));
        std::fs::write(&file, completions(home.path(), what)).expect("file");
        let output = Command::new(&program)
            .args(flags)
            .arg(&file)
            .env_clear()
            .stdin(Stdio::null())
            .output()
            .expect("the checker runs");
        assert!(
            output.status.success(),
            "{} refuses completions {what}:\n{}{}",
            program.display(),
            stdout(&output),
            stderr(&output)
        );
        checked.push(what);
    }
    // bash is on every machine the tests run on.
    assert!(checked.contains(&"bash"), "checked only {checked:?}");
}
