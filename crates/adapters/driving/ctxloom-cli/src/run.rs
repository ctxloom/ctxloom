//! Parse, dispatch and report.

use std::ffi::OsString;
use std::io::Write;

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Command, FromArgMatches};
use client_args::Flags;
use ctxloom_presentation::{schema, Speaker};
use presentation::{Catalog, Format};
use serde::Serialize;

use crate::commands::{command, Cli, Verb, PROG};
use cli_support::{Exit, Failure};

use crate::error::CliError;
use crate::extension::{Call, Extension};

/// What the command line reads from the process besides its arguments.
#[derive(Clone, Debug)]
pub struct Context {
    pub version: String,
    /// The lock protocol this binary speaks (`version` reports it).
    pub lock_protocol: u32,
    pub stdout_is_terminal: bool,
}

/// What the commands call on the wiring.
pub trait Services {
    /// The commands another crate owns, joined to this command line.
    fn extension(&mut self) -> &mut dyn Extension;
}

/// Run `args` and answer: the process's exit status, the command's
/// [`Exit`] under the line's `--detailed-exitcode` (without it every success
/// is 0).
pub fn run(
    args: impl IntoIterator<Item = OsString>,
    context: &Context,
    catalog: &Catalog,
    services: &mut impl Services,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let args: Vec<OsString> = args.into_iter().collect();
    let nouns = services.extension().nouns();
    let names: Vec<String> = nouns.iter().map(|n| n.get_name().to_string()).collect();
    let command = command(&context.version, nouns);
    let matches = match command.clone().try_get_matches_from(&args) {
        Ok(matches) => matches,
        Err(e) => return refused(e, &command, &args, context, catalog, out, err).code(false),
    };
    let detailed = cli_support::detailed_exitcode(&matches);
    answer(
        &matches, &names, &command, &args, context, catalog, services, out, err,
    )
    .code(detailed)
}

/// Answer the parsed line: how the command ended.
#[allow(clippy::too_many_arguments)]
fn answer(
    matches: &clap::ArgMatches,
    names: &[String],
    command: &Command,
    args: &[OsString],
    context: &Context,
    catalog: &Catalog,
    services: &mut impl Services,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Exit {
    if let Some(noun) = matches
        .subcommand_name()
        .filter(|name| names.iter().any(|n| n == name))
    {
        // A bare group that has no verb to run prints its usage, whatever
        // global flag came with it: clap's own help-when-empty fires only
        // for a line with no argument at all.
        if let Some(usage) = bare_group_usage(command, matches) {
            let _ = write!(out, "{usage}");
            return Exit::OK;
        }
        return extended(noun, matches, args, context, catalog, services, out, err);
    }
    let Ok(cli) = Cli::from_arg_matches(matches) else {
        return Exit::REFUSED;
    };
    let format = match chosen(cli.globals.format.as_deref(), context) {
        Ok(format) => format,
        Err(e) => {
            let speaker = Speaker::new(asked_format(args, context), catalog);
            return report(e, &speaker, out, err);
        }
    };
    let speaker = Speaker::new(format, catalog);
    let answered = match cli.command {
        Some(Verb::Version) => version(context, &speaker, out),
        Some(Verb::Completion(args)) => {
            let mut command = command.clone();
            clap_complete::generate(args.shell, &mut command, PROG, out);
            Ok(())
        }
        None => Ok(()),
    };
    match answered {
        Ok(()) => Exit::OK,
        Err(e) => report(e, &speaker, out, err),
    }
}

/// The usage of the group `matches` names, when it names a group and no verb
/// of it, and the group has no default verb to run (it asks for its help when
/// bare: see [`crate::shaped`]).
fn bare_group_usage(root: &Command, matches: &clap::ArgMatches) -> Option<String> {
    let mut at = root;
    let mut path = Vec::new();
    let mut current = matches;
    while let Some((name, below)) = current.subcommand() {
        at = at.find_subcommand(name)?;
        path.push(name.to_string());
        current = below;
    }
    if !at.is_arg_required_else_help_set() || at.get_subcommands().next().is_none() {
        return None;
    }
    let mut group = at.clone().bin_name(format!("{PROG} {}", path.join(" ")));
    Some(group.render_help().to_string())
}

/// Run a command an extension owns.
#[allow(clippy::too_many_arguments)]
fn extended(
    noun: &str,
    matches: &clap::ArgMatches,
    args: &[OsString],
    context: &Context,
    catalog: &Catalog,
    services: &mut impl Services,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Exit {
    // `loadout --format` names a document format (yaml), or json, the
    // envelope that carries it: the command reads and judges any other value
    // itself, and a loadout that is not asked as json is the bare document.
    let asked = matches.get_one::<String>("format").map(String::as_str);
    let asked = if noun == "loadout" {
        asked.filter(|value| *value == "json")
    } else {
        asked
    };
    let explicit_format = match asked
        .map(|value| {
            value
                .parse::<Format>()
                .map_err(|e| CliError::Format { value: e.value })
        })
        .transpose()
    {
        Ok(format) => format,
        Err(e) => {
            let speaker = Speaker::new(asked_format(args, context), catalog);
            return report(e, &speaker, out, err);
        }
    };
    let call = Call {
        matches,
        explicit_format,
        default_format: Format::choose(false, None, context.stdout_is_terminal),
        stdout_is_terminal: context.stdout_is_terminal,
        globals: Flags {
            degraded: matches.get_flag("degraded"),
            no_companions: matches.get_flag("no_companions"),
            config_set: matches
                .get_many::<String>("config_set")
                .map(|values| values.cloned().collect())
                .unwrap_or_default(),
            trusted: false,
        },
    };
    let how = services.extension().answering(&call);
    let speaker = Speaker::answering(how, call.format(), catalog);
    match services.extension().run(noun, &call, &speaker, out, err) {
        Ok(code) => {
            let _ = speaker.close(out);
            code
        }
        Err(failure) => report(CliError::Extension(failure), &speaker, out, err),
    }
}

/// The format `--format` asks for, else the terminal's.
fn chosen(asked: Option<&str>, context: &Context) -> Result<Format, CliError> {
    let asked = asked
        .map(|value| {
            value
                .parse::<Format>()
                .map_err(|e| CliError::Format { value: e.value })
        })
        .transpose()?;
    Ok(Format::choose(false, asked, context.stdout_is_terminal))
}

/// The format the words ask for, since clap parsed nothing: the last
/// `--format` that is one, else the terminal's.
fn asked_format(args: &[OsString], context: &Context) -> Format {
    Format::sniff(args, "--format", context.stdout_is_terminal)
}

schema!(
    /// `version`'s value.
    VersionDoc = "ctxloom.cli.v1.Version"
);

#[derive(Serialize)]
struct Version<'a> {
    name: &'a str,
    version: &'a str,
    lock_protocol: u32,
}

/// `version`: the json `value` is `{name, version, lock_protocol}`; text the
/// bare version.
fn version(context: &Context, speaker: &Speaker<'_>, out: &mut dyn Write) -> Result<(), CliError> {
    speaker
        .document::<VersionDoc, _>(
            out,
            &Version {
                name: PROG,
                version: &context.version,
                lock_protocol: context.lock_protocol,
            },
            |out| writeln!(out, "{}", context.version),
        )
        .map_err(|e| CliError::Output {
            detail: e.to_string(),
        })
}

schema!(
    /// `--help`'s value under json: the command's shape.
    HelpDoc = "ctxloom.cli.v1.Help"
);

/// What `--help` says of one command, read from the command itself: its
/// path, its about text, its positionals, its flags and its subcommands.
#[derive(Serialize)]
struct Help {
    path: Vec<String>,
    about: String,
    arguments: Vec<HelpArgument>,
    flags: Vec<HelpFlag>,
    subcommands: Vec<HelpSubcommand>,
}

#[derive(Serialize)]
struct HelpArgument {
    name: String,
    help: String,
}

#[derive(Serialize)]
struct HelpFlag {
    long: String,
    short: Option<String>,
    help: String,
}

#[derive(Serialize)]
struct HelpSubcommand {
    name: String,
    about: String,
}

/// The help of the command `args` name under `root`, introspected from clap's
/// built `Command` (so its generated `--help` and propagated globals are
/// there), never maintained by hand.
fn help_of(root: &Command, args: &[OsString]) -> Help {
    let mut root = root.clone();
    root.build();
    let (at, path) = locate(&root, args);
    let text = |styled: Option<&clap::builder::StyledStr>| {
        styled.map(ToString::to_string).unwrap_or_default()
    };
    Help {
        path: path.split(' ').map(str::to_string).collect(),
        about: text(at.get_about()),
        arguments: at
            .get_positionals()
            .filter(|arg| !arg.is_hide_set())
            .map(|arg| HelpArgument {
                name: arg
                    .get_value_names()
                    .and_then(|names| names.first())
                    .map_or_else(|| arg.get_id().to_string(), ToString::to_string),
                help: text(arg.get_help()),
            })
            .collect(),
        flags: at
            .get_arguments()
            .filter(|arg| !arg.is_positional() && !arg.is_hide_set())
            .filter_map(|arg| {
                Some(HelpFlag {
                    long: arg.get_long()?.to_string(),
                    short: arg.get_short().map(String::from),
                    help: text(arg.get_help()),
                })
            })
            .collect(),
        subcommands: at
            .get_subcommands()
            .filter(|sub| !sub.is_hide_set())
            .map(|sub| HelpSubcommand {
                name: sub.get_name().to_string(),
                about: text(sub.get_about()),
            })
            .collect(),
    }
}

/// A parse that did not yield a command: help and the version flag are
/// answers; the rest are usage errors.
fn refused(
    e: clap::Error,
    command: &Command,
    args: &[OsString],
    context: &Context,
    catalog: &Catalog,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Exit {
    match e.kind() {
        // Go's cobra line, which the VS Code extension's probe reads.
        ErrorKind::DisplayVersion => {
            let _ = writeln!(out, "{PROG} version {}", context.version);
            Exit::OK
        }
        ErrorKind::DisplayHelp | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
            // Only an asked-for json is the envelope (a terminal's default
            // is text, so a sniff as if at one is json only when asked).
            if Format::sniff(args, "--format", true) == Format::Json {
                let speaker = Speaker::new(Format::Json, catalog);
                let help = help_of(command, args);
                let written = speaker.document::<HelpDoc, _>(out, &help, |_| Ok(()));
                return match written {
                    Ok(()) => Exit::OK,
                    Err(e) => report(
                        CliError::Output {
                            detail: e.to_string(),
                        },
                        &speaker,
                        out,
                        err,
                    ),
                };
            }
            let _ = write!(out, "{}", e.render());
            Exit::OK
        }
        ErrorKind::InvalidSubcommand => {
            let unknown = unknown_verb(&e, command, args);
            let speaker = Speaker::new(asked_format(args, context), catalog);
            report(unknown, &speaker, out, err)
        }
        _ => {
            // clap's account, without its own `error:` that the line adds.
            let rendered = e.render().to_string();
            let detail = rendered.trim_end();
            let usage = CliError::Usage {
                detail: detail.strip_prefix("error: ").unwrap_or(detail).to_string(),
            };
            let speaker = Speaker::new(asked_format(args, context), catalog);
            report(usage, &speaker, out, err)
        }
    }
}

/// The unknown-verb error: the verb, the command it is not under, and the
/// verbs there are, the closest first.
fn unknown_verb(e: &clap::Error, root: &Command, args: &[OsString]) -> CliError {
    let verb = match e.get(ContextKind::InvalidSubcommand) {
        Some(ContextValue::String(verb)) => verb.clone(),
        _ => String::new(),
    };
    let (parent, path) = locate(root, args);
    let mut choices: Vec<String> = Vec::new();
    if let Some(ContextValue::Strings(suggested)) = e.get(ContextKind::SuggestedSubcommand) {
        choices.extend(suggested.iter().cloned());
    }
    for sub in parent.get_subcommands().filter(|s| !s.is_hide_set()) {
        let name = sub.get_name().to_string();
        if !choices.contains(&name) {
            choices.push(name);
        }
    }
    CliError::UnknownVerb {
        verb,
        command: path,
        choices: choices.join(", "),
    }
}

/// The deepest command `args` name, and its path: the words that are
/// commands, skipping flags and the value of `--format`.
fn locate<'a>(root: &'a Command, args: &[OsString]) -> (&'a Command, String) {
    let mut at = root;
    let mut path = PROG.to_string();
    let mut words = args.iter().skip(1).filter_map(|a| a.to_str());
    while let Some(word) = words.next() {
        if word == "--format" {
            words.next();
        } else if !word.starts_with('-') {
            match at.find_subcommand(word) {
                Some(sub) => {
                    at = sub;
                    path = format!("{path} {word}");
                }
                None => break,
            }
        }
    }
    (at, path)
}

/// Say `error`, and end the command: under text on `err` as words (`ctxloom:
/// <message>` and `  fix: <remedy>`, then the same for each refusal an
/// extension's failure holds); under json as the `error` of the one document
/// on `out`, its fix and refusals its children. The exit is the error's.
pub(crate) fn report(
    error: CliError,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Exit {
    let failure = match error {
        CliError::Extension(failure) => failure,
        other => Failure::of(other),
    };
    speaker.failed(&failure, err);
    let _ = speaker.close(out);
    failure.exit
}
