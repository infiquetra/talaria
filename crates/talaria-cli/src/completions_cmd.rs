//! Shell completion scripts and the manual page (`talaria completions`).
//!
//! Everything printed here is built from the command table in [`crate::args`]. The command
//! reads no settings file, recording or gateway, so its output depends only on the build.

use std::io::{self, Write};

use clap::{ColorChoice, CommandFactory, Parser, ValueEnum};
use clap_complete::Shell;
use roff::{Roff, bold, roman};

/// The two lines the roff writer puts before each section it writes. They define the
/// apostrophe, and a page needs them once.
const APOSTROPHE: &str = ".ie \\n(.g .ds Aq \\(aq\n.el .ds Aq '\n";

/// What to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Output {
    /// A completion script for bash
    Bash,
    /// A completion script for zsh
    Zsh,
    /// A completion script for fish
    Fish,
    /// The talaria(1) manual page, as roff
    Man,
}

#[derive(Parser)]
#[command(
    name = "talaria completions",
    bin_name = "talaria completions",
    about = "Print a shell completion script or the manual page",
    after_help = "The output goes to standard output and is the same on every run of one build.\nNo settings file, recording or gateway is read. docs/install.md says where each file goes.",
    color = ColorChoice::Never
)]
struct Options {
    /// The shell to print a completion script for, or man for the manual page
    #[arg(value_enum, value_name = "SHELL")]
    output: Output,
}

/// What `talaria completions` takes.
pub fn command() -> clap::Command {
    Options::command()
}

/// A word with its control characters written as escapes. No word this command takes holds
/// one, so a refused word reads the same in the message and cannot move the cursor or start a
/// line of its own.
fn visible(word: &str) -> String {
    word.chars()
        .map(|character| {
            if character.is_control() {
                character.escape_default().to_string()
            } else {
                character.to_string()
            }
        })
        .collect()
}

fn parse(args: &[String]) -> Result<Options, clap::Error> {
    Options::try_parse_from(
        std::iter::once("talaria completions".to_owned())
            .chain(args.iter().skip(1).map(|word| visible(word))),
    )
}

/// Prints the help a command line asks for and returns the exit code. `None` when the line
/// asks for anything else.
pub fn help(args: &[String]) -> Option<std::process::ExitCode> {
    crate::args::is_help(&parse(args)).then(|| run(args).into())
}

/// Run the arguments after the program name, including `completions` itself.
pub fn run(args: &[String]) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(error) => {
            if error.kind() == clap::error::ErrorKind::DisplayHelp {
                print!("{}", error.render());
                return 0;
            }
            eprint!("{}", crate::args::neutralise(&error.render().to_string()));
            return 2;
        }
    };
    let text = match options.output {
        Output::Bash => Ok(script(Shell::Bash)),
        Output::Zsh => Ok(script(Shell::Zsh)),
        Output::Fish => Ok(script(Shell::Fish)),
        Output::Man => manual(),
    };
    let written = text.and_then(|text| {
        let mut out = io::stdout().lock();
        out.write_all(&text)?;
        out.flush()
    });
    match written {
        Ok(()) => 0,
        Err(_) => {
            eprintln!("talaria completions: could not write the output.");
            1
        }
    }
}

/// The tree the completion scripts are generated from: [`crate::args::command_tree`] without
/// the prompt.
///
/// A shell completes options and command words, never a prompt. With the prompt in the tree,
/// the scripts take the word after `talaria` for it and look for the command group one word
/// later, so nothing under a group completes.
pub fn completion_tree() -> clap::Command {
    let mut whole = crate::args::command_tree();
    whole.build();
    clap::Command::new("talaria")
        .version(env!("CARGO_PKG_VERSION"))
        // `talaria help` is a prompt, and the groups already hold their own help commands.
        .disable_help_subcommand(true)
        // The built tree's own `--help` and `--version` are among the options copied below.
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args(
            whole
                .get_arguments()
                .filter(|argument| !argument.is_positional())
                .cloned(),
        )
        .subcommands(whole.get_subcommands().cloned())
}

/// The completion script for one shell, for the whole command tree.
fn script(shell: Shell) -> Vec<u8> {
    let mut tree = completion_tree();
    let mut text = Vec::new();
    clap_complete::generate(shell, &mut tree, "talaria", &mut text);
    match shell {
        Shell::Bash => bash_by_the_table(&String::from_utf8_lossy(&text)).into_bytes(),
        _ => text,
    }
}

/// Where the bash script declares the name of the command it has walked to.
const BASH_STATE: &str = "    cmd=\"\"\n";
/// Where the bash script reads one word of the command line and looks for a command in it.
const BASH_WORD: &str = "        case \"${cmd},${i}\" in\n";

/// The bash script, taught which word of a command line runs a command group.
///
/// The generated script takes the first word anywhere on the line that names a group, so it
/// reads an option's value or a prompt word as a command. The binary runs a group only by the
/// rule in the command table, and the lines added here apply that rule: a group's word comes
/// first, or behind the launch options its row lists.
fn bash_by_the_table(script: &str) -> String {
    // The launch options a group's word may follow, and the groups that may follow them. The
    // rule below is exact while every such group takes the same options, as the one does.
    let behind: Vec<&str> = crate::args::COMMAND_GROUPS
        .iter()
        .flat_map(|group| group.behind.iter().copied())
        .fold(Vec::new(), |mut seen, option| {
            if !seen.contains(&option) {
                seen.push(option);
            }
            seen
        });
    let following: Vec<&str> = crate::args::COMMAND_GROUPS
        .iter()
        .filter(|group| !group.behind.is_empty())
        .map(|group| group.name)
        .collect();
    if behind.is_empty()
        || script.matches(BASH_STATE).count() != 1
        || script.matches(BASH_WORD).count() != 1
    {
        return script.to_owned();
    }
    let options = behind.join("|");
    let assigned = behind
        .iter()
        .map(|option| format!("{option}=*"))
        .collect::<Vec<_>>()
        .join("|");
    let following = following.join("|");
    let rule = format!(
        r#"        if [[ "${{cmd}}" == "talaria" ]]; then
            case "${{lead}}" in
                value)
                    lead="options"
                    continue
                    ;;
                prompt)
                    continue
                    ;;
            esac
            case "${{i}}" in
                {options})
                    lead="value"
                    continue
                    ;;
                {assigned})
                    lead="options"
                    continue
                    ;;
                {following})
                    lead="prompt"
                    ;;
                *)
                    if [[ "${{lead}}" != "first" ]]; then
                        lead="prompt"
                        continue
                    fi
                    lead="prompt"
                    ;;
            esac
        fi
"#
    );
    script
        .replace(
            BASH_STATE,
            &format!("{BASH_STATE}    local lead=\"first\"\n"),
        )
        .replace(BASH_WORD, &format!("{rule}{BASH_WORD}"))
}

/// The `talaria(1)` manual page: the launch options, then every command group.
fn manual() -> io::Result<Vec<u8>> {
    let tree = crate::args::command_tree();
    let page = clap_mangen::Man::new(tree.clone());
    let mut sections = Vec::new();
    page.render_name_section(&mut sections)?;
    page.render_synopsis_section(&mut sections)?;
    page.render_description_section(&mut sections)?;
    page.render_options_section(&mut sections)?;
    commands_section(&tree).to_writer(&mut sections)?;
    page.render_extra_section(&mut sections)?;
    page.render_version_section(&mut sections)?;
    let sections = String::from_utf8_lossy(&sections).replace(APOSTROPHE, "");
    // The title line carries no date, so the page is the same whenever it is printed. The
    // version is this build's, which holds no character roff reads specially.
    let version = tree.get_version().unwrap_or_default();
    Ok(format!("{APOSTROPHE}.TH TALARIA 1 \"\" \"talaria {version}\"\n{sections}").into_bytes())
}

/// The command groups by the words that run them. The generator's own section would name a
/// separate page for each group, and only this one page is installed.
fn commands_section(tree: &clap::Command) -> Roff {
    let mut section = Roff::default();
    section.control("SH", ["COMMANDS"]);
    for group in tree.get_subcommands() {
        section.control("TP", []);
        section.text([bold(format!("talaria {}", group.get_name()))]);
        let about = group
            .get_about()
            .map(ToString::to_string)
            .unwrap_or_default();
        section.text([roman(about)]);
    }
    section
}
