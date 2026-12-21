use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;

pub(super) const ROOT_HELP: &str = "\
megillah - Offline EPUB reading core and standalone reader

Usage:
  megillah <SUBCOMMAND> [OPTIONS]

Subcommands:
  open             Launch the standalone GUI EPUB reader (requires desktop feature on macOS)
  validate         Validate an EPUB against structural and store rules
  profile          Profile EPUB rendering performance
  profile-library  Profile bookshelf library operations
  export           Render and export an EPUB viewport
  help             Show human-readable or AI-structured help

AI Help:
  megillah help [<SUBCOMMAND>...] --ai    Output machine-readable JSON help for AI agents";

pub(super) const OPEN_HELP: &str = "\
Launch the standalone GUI EPUB reader (requires desktop feature on macOS)

Usage:
  megillah open [EPUB]

Arguments:
  [EPUB]  Optional path to an EPUB file to open directly

Options:
  -h, --help  Print help";

const HELP_SELF_HELP: &str = "\
Show human-readable or AI-structured help for megillah commands

Usage:
  megillah help [<SUBCOMMAND>...] [--human | --ai]

Arguments:
  [SUBCOMMAND]...  Target subcommand path (e.g. `validate` or `export`)

Options:
      --human      Output human-readable help text (default)
      --ai         Output machine-readable JSON for AI agents
  -h, --help       Print help";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HelpOutputMode {
    Human,
    Ai,
}

#[derive(Debug, PartialEq, Eq)]
struct HelpArgs {
    subcommands: Vec<String>,
    mode: HelpOutputMode,
}

enum HelpAction {
    SelfHelp,
    Query(HelpArgs),
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiDocument {
    schema_version: &'static str,
    command: String,
    path: Vec<String>,
    about: Option<String>,
    usage: String,
    args: Vec<HelpAiArg>,
    options: Vec<HelpAiOption>,
    subcommands: Vec<HelpAiSubcommand>,
    examples: Vec<String>,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiArg {
    name: String,
    value_name: Option<String>,
    required: bool,
    multiple: bool,
    help: Option<String>,
    possible_values: Vec<String>,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiOption {
    long: Option<String>,
    short: Option<String>,
    value_name: Option<String>,
    required: bool,
    takes_value: bool,
    help: Option<String>,
    possible_values: Vec<String>,
    env: Option<String>,
}

#[derive(Debug, serde::Serialize, PartialEq, Eq)]
struct HelpAiSubcommand {
    name: String,
    about: Option<String>,
}

struct ArgSpec {
    name: &'static str,
    value_name: Option<&'static str>,
    required: bool,
    multiple: bool,
    help: Option<&'static str>,
    possible_values: &'static [&'static str],
}

struct OptionSpec {
    long: Option<&'static str>,
    short: Option<&'static str>,
    value_name: Option<&'static str>,
    required: bool,
    takes_value: bool,
    help: Option<&'static str>,
    possible_values: &'static [&'static str],
    env: Option<&'static str>,
}

struct CommandSpec {
    name: &'static str,
    about: &'static str,
    usage: &'static str,
    human_help: &'static str,
    args: &'static [ArgSpec],
    options: &'static [OptionSpec],
    subcommands: &'static [&'static CommandSpec],
    examples: &'static [&'static str],
}

const HELP_OPTION: OptionSpec = OptionSpec {
    long: Some("help"),
    short: Some("h"),
    value_name: None,
    required: false,
    takes_value: false,
    help: Some("Print help"),
    possible_values: &[],
    env: None,
};

const OPEN_SPEC: CommandSpec = CommandSpec {
    name: "open",
    about: "Launch the standalone GUI EPUB reader (requires desktop feature on macOS)",
    usage: "megillah open [EPUB]",
    human_help: OPEN_HELP,
    args: &[ArgSpec {
        name: "epub",
        value_name: Some("EPUB"),
        required: false,
        multiple: false,
        help: Some("Optional path to an EPUB file to open directly"),
        possible_values: &[],
    }],
    options: &[HELP_OPTION],
    subcommands: &[],
    examples: &["megillah open", "megillah open book.epub"],
};

const VALIDATE_SPEC: CommandSpec = CommandSpec {
    name: "validate",
    about: "Validate an EPUB against structural and store rules",
    usage: "megillah validate <EPUB> [OPTIONS]",
    human_help: super::validate::HELP,
    args: &[ArgSpec {
        name: "epub",
        value_name: Some("EPUB"),
        required: true,
        multiple: false,
        help: Some("Path to the EPUB file"),
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: Some("format"),
            short: None,
            value_name: Some("human|text|json"),
            required: false,
            takes_value: true,
            help: Some("Report format [default: human]"),
            possible_values: &["human", "text", "json"],
            env: None,
        },
        OptionSpec {
            long: Some("fail-on-warnings"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: Some("Fail on EPUBCheck warnings [default]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("store"),
            short: None,
            value_name: Some("STORE"),
            required: false,
            takes_value: true,
            help: Some("Check kindle, apple-books, kobo, or google-play-books. Repeatable."),
            possible_values: &["kindle", "apple-books", "kobo", "google-play-books"],
            env: None,
        },
        OptionSpec {
            long: Some("epubcheck"),
            short: None,
            value_name: Some("PATH"),
            required: false,
            takes_value: true,
            help: Some("Path to the EPUBCheck executable [default: epubcheck]"),
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &[
        "megillah validate book.epub --format json",
        "megillah validate book.epub --store kindle --store apple-books",
    ],
};

const PROFILE_SPEC: CommandSpec = CommandSpec {
    name: "profile",
    about: "Profile EPUB rendering performance",
    usage: "megillah profile <EPUB> [OPTIONS]",
    human_help: super::profile::HELP,
    args: &[ArgSpec {
        name: "epub",
        value_name: Some("EPUB"),
        required: true,
        multiple: false,
        help: Some("Path to the EPUB file"),
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: Some("spine"),
            short: None,
            value_name: Some("INDEX"),
            required: false,
            takes_value: true,
            help: Some("Zero-based spine index [default: 0]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("runs"),
            short: None,
            value_name: Some("COUNT"),
            required: false,
            takes_value: true,
            help: Some("Number of measured runs [default: 1, range: 1-100]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("format"),
            short: None,
            value_name: Some("human|json"),
            required: false,
            takes_value: true,
            help: Some("Report format [default: human]"),
            possible_values: &["human", "json"],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &["megillah profile book.epub --spine 0 --runs 5 --format json"],
};

const PROFILE_LIBRARY_SPEC: CommandSpec = CommandSpec {
    name: "profile-library",
    about: "Profile bookshelf library operations",
    usage: "megillah profile-library <EPUB> [OPTIONS]",
    human_help: super::profile::LIBRARY_HELP,
    args: &[ArgSpec {
        name: "epub",
        value_name: Some("EPUB"),
        required: true,
        multiple: false,
        help: Some("Path to the EPUB file"),
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: Some("runs"),
            short: None,
            value_name: Some("COUNT"),
            required: false,
            takes_value: true,
            help: Some("Number of measured runs [default: 1, range: 1-100]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("format"),
            short: None,
            value_name: Some("human|json"),
            required: false,
            takes_value: true,
            help: Some("Report format [default: human]"),
            possible_values: &["human", "json"],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &["megillah profile-library book.epub --runs 31 --format json"],
};

const EXPORT_SPEC: CommandSpec = CommandSpec {
    name: "export",
    about: "Render and export an EPUB viewport",
    usage: "megillah export <EPUB> --format <png|json|cbor> --output <FILE|->",
    human_help: super::export::HELP,
    args: &[ArgSpec {
        name: "epub",
        value_name: Some("EPUB"),
        required: true,
        multiple: false,
        help: Some("Path to the EPUB file"),
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: Some("format"),
            short: None,
            value_name: Some("png|json|cbor"),
            required: true,
            takes_value: true,
            help: Some("Output format"),
            possible_values: &["png", "json", "cbor"],
            env: None,
        },
        OptionSpec {
            long: Some("output"),
            short: None,
            value_name: Some("FILE|-"),
            required: true,
            takes_value: true,
            help: Some("Output file path or - for stdout"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("spine"),
            short: None,
            value_name: Some("INDEX"),
            required: false,
            takes_value: true,
            help: Some("Zero-based spine index [default: 0]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("anchor"),
            short: None,
            value_name: Some("ID"),
            required: false,
            takes_value: true,
            help: Some("Start near an element in the selected chapter"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("width"),
            short: None,
            value_name: Some("PX"),
            required: false,
            takes_value: true,
            help: Some("Viewport width in CSS pixels [default: 1200]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("height"),
            short: None,
            value_name: Some("PX"),
            required: false,
            takes_value: true,
            help: Some("Viewport height in CSS pixels [default: 900]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("scale"),
            short: None,
            value_name: Some("1|2"),
            required: false,
            takes_value: true,
            help: Some("Output pixels per CSS pixel [default: 1]"),
            possible_values: &["1", "2"],
            env: None,
        },
        OptionSpec {
            long: Some("font-size"),
            short: None,
            value_name: Some("PX"),
            required: false,
            takes_value: true,
            help: Some("Text size in CSS pixels [default: 18, range: 10-48]"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("writing-mode"),
            short: None,
            value_name: Some("horizontal|vertical"),
            required: false,
            takes_value: true,
            help: Some("Reading direction [default: horizontal]"),
            possible_values: &["horizontal", "vertical"],
            env: None,
        },
        OptionSpec {
            long: Some("stream"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: Some("Write a CBOR Sequence [requires --format cbor]"),
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &[
        "megillah export book.epub --format png --output page.png",
        "megillah export book.epub --format json --spine 2 --anchor note --output chapter.json",
    ],
};

const HELP_SPEC: CommandSpec = CommandSpec {
    name: "help",
    about: "Show human-readable or AI-structured help",
    usage: "megillah help [<SUBCOMMAND>...] [--human | --ai]",
    human_help: HELP_SELF_HELP,
    args: &[ArgSpec {
        name: "subcommand",
        value_name: Some("SUBCOMMAND"),
        required: false,
        multiple: true,
        help: Some("Target subcommand path (e.g. `validate` or `export`)"),
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: Some("human"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: Some("Output human-readable help text (default)"),
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("ai"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: Some("Output machine-readable JSON for AI agents"),
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &[
        "megillah help",
        "megillah help --ai",
        "megillah help validate --ai",
    ],
};

const ROOT_SPEC: CommandSpec = CommandSpec {
    name: "megillah",
    about: "Offline EPUB reading core and standalone reader",
    usage: "megillah <SUBCOMMAND> [OPTIONS]",
    human_help: ROOT_HELP,
    args: &[],
    options: &[HELP_OPTION],
    subcommands: &[
        &OPEN_SPEC,
        &VALIDATE_SPEC,
        &PROFILE_SPEC,
        &PROFILE_LIBRARY_SPEC,
        &EXPORT_SPEC,
        &HELP_SPEC,
    ],
    examples: &[
        "megillah help",
        "megillah help --ai",
        "megillah open",
        "megillah validate book.epub",
    ],
};

fn parse(args: impl Iterator<Item = OsString>) -> Result<HelpAction, String> {
    let mut subcommands = Vec::new();
    let mut seen_human = false;
    let mut seen_ai = false;
    let mut positional_only = false;

    for arg in args {
        let s = arg
            .to_str()
            .ok_or_else(|| "help arguments must be valid UTF-8".to_owned())?;

        if !positional_only && s == "--" {
            positional_only = true;
            continue;
        }
        if !positional_only && (s == "-h" || s == "--help") {
            return Ok(HelpAction::SelfHelp);
        }
        if !positional_only && s == "--human" {
            seen_human = true;
            continue;
        }
        if !positional_only && s == "--ai" {
            seen_ai = true;
            continue;
        }
        if !positional_only && s.starts_with('-') {
            return Err(format!("unknown option `{s}` for `megillah help`"));
        }
        subcommands.push(s.to_owned());
    }

    if seen_human && seen_ai {
        return Err("`--human` and `--ai` cannot be used together".to_owned());
    }

    let mode = if seen_ai {
        HelpOutputMode::Ai
    } else {
        HelpOutputMode::Human
    };

    Ok(HelpAction::Query(HelpArgs { subcommands, mode }))
}

fn resolve_command<'a>(subcommands: &[String]) -> Result<(&'a CommandSpec, Vec<String>), String> {
    let mut current = &ROOT_SPEC;
    let mut path = vec![ROOT_SPEC.name.to_owned()];

    for name in subcommands {
        let Some(next) = current
            .subcommands
            .iter()
            .copied()
            .find(|spec| spec.name == name)
        else {
            return Err(format!(
                "unknown subcommand `{name}` in `{}`",
                path.join(" ")
            ));
        };
        path.push(next.name.to_owned());
        current = next;
    }

    Ok((current, path))
}

fn to_ai_document(spec: &CommandSpec, path: Vec<String>) -> HelpAiDocument {
    HelpAiDocument {
        schema_version: "1",
        command: spec.name.to_owned(),
        path,
        about: Some(spec.about.to_owned()),
        usage: spec.usage.to_owned(),
        args: spec
            .args
            .iter()
            .map(|arg| HelpAiArg {
                name: arg.name.to_owned(),
                value_name: arg.value_name.map(str::to_owned),
                required: arg.required,
                multiple: arg.multiple,
                help: arg.help.map(str::to_owned),
                possible_values: arg
                    .possible_values
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
            })
            .collect(),
        options: spec
            .options
            .iter()
            .map(|opt| HelpAiOption {
                long: opt.long.map(str::to_owned),
                short: opt.short.map(str::to_owned),
                value_name: opt.value_name.map(str::to_owned),
                required: opt.required,
                takes_value: opt.takes_value,
                help: opt.help.map(str::to_owned),
                possible_values: opt
                    .possible_values
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
                env: opt.env.map(str::to_owned),
            })
            .collect(),
        subcommands: spec
            .subcommands
            .iter()
            .map(|sub| HelpAiSubcommand {
                name: sub.name.to_owned(),
                about: Some(sub.about.to_owned()),
            })
            .collect(),
        examples: spec.examples.iter().map(|s| (*s).to_owned()).collect(),
    }
}

pub(super) fn print_root_human() -> ExitCode {
    let mut stdout = io::stdout().lock();
    if writeln!(stdout, "{ROOT_HELP}").is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    let action = match parse(args) {
        Ok(action) => action,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    match action {
        HelpAction::SelfHelp => {
            if writeln!(io::stdout().lock(), "{HELP_SELF_HELP}").is_err() {
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        HelpAction::Query(HelpArgs { subcommands, mode }) => {
            let (spec, path) = match resolve_command(&subcommands) {
                Ok(resolved) => resolved,
                Err(message) => {
                    eprintln!("error: {message}");
                    return ExitCode::FAILURE;
                }
            };

            match mode {
                HelpOutputMode::Human => {
                    if writeln!(io::stdout().lock(), "{}", spec.human_help).is_err() {
                        return ExitCode::FAILURE;
                    }
                    ExitCode::SUCCESS
                }
                HelpOutputMode::Ai => {
                    let doc = to_ai_document(spec, path);
                    let mut stdout = io::stdout().lock();
                    if serde_json::to_writer_pretty(&mut stdout, &doc).is_err()
                        || writeln!(stdout).is_err()
                    {
                        return ExitCode::FAILURE;
                    }
                    ExitCode::SUCCESS
                }
            }
        }
    }
}
