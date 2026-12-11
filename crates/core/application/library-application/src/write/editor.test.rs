use ctxloom_ports::{EditorCommand, Source};
use tidemark_files::Loader as _;

use super::*;
use crate::config::Config;

fn config(text: &str) -> Config {
    let tree = tidemark_yaml::Yaml::default()
        .read(&mut text.as_bytes())
        .unwrap()
        .tree()
        .clone();
    let layer = library::config::evaluated::NamedLayer {
        name: "home".to_string(),
        tree,
    };
    Config {
        evaluated: library::config::evaluated::Evaluated::new(
            vec![layer],
            &crate::fakes::declared(),
        )
        .unwrap(),
        raw: library::config::evaluated::Evaluated::new(Vec::new(), &crate::fakes::declared())
            .unwrap(),
        source: Source::Project,
        held_back: Vec::new(),
    }
}

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn command(program: &str, args: &[&str]) -> EditorCommand {
    EditorCommand {
        program: program.to_string(),
        args: args.iter().map(ToString::to_string).collect(),
    }
}

/// config.go GetEditorCommand: config, then VISUAL, EDITOR, then nano
#[test]
fn test_the_configs_editor_comes_first_with_its_args_after_it() {
    let c = config("editor:\n  command: sh\n  args:\n    - -c\n    - 'true'\n    - editor\n");
    assert_eq!(
        editor_command(&c, &env(&[("VISUAL", "vi")])).unwrap(),
        command("sh", &["-c", "true", "editor"])
    );
}

/// An editor command of several words is split into program and arguments, ahead of the configured args.
#[test]
fn test_a_command_of_several_words_is_split_and_its_words_come_before_the_args() {
    let c = config("editor:\n  command: code --wait\n  args:\n    - -n\n");
    assert_eq!(
        editor_command(&c, &[]).unwrap(),
        command("code", &["--wait", "-n"])
    );
}

/// With no editor configured, `VISUAL` wins over `EDITOR`, and a blank `VISUAL` is skipped.
#[test]
fn test_with_no_editor_in_the_config_the_environment_decides() {
    let c = config("schema_version: 9\n");
    assert_eq!(
        editor_command(&c, &env(&[("VISUAL", "vim -u NONE"), ("EDITOR", "ed")])).unwrap(),
        command("vim", &["-u", "NONE"])
    );
    assert_eq!(
        editor_command(&c, &env(&[("EDITOR", "ed")])).unwrap(),
        command("ed", &[])
    );
    assert_eq!(
        editor_command(&c, &env(&[("VISUAL", "  "), ("EDITOR", "ed")])).unwrap(),
        command("ed", &[])
    );
    assert_eq!(editor_command(&c, &[]).unwrap(), command("nano", &[]));
    let blank = config("editor:\n  command: '   '\n");
    assert_eq!(
        editor_command(&blank, &env(&[("EDITOR", "ed")])).unwrap(),
        command("ed", &[])
    );
}

/// The command is a shell word list: quotes group a path with a space in it.
#[test]
fn test_a_quoted_program_path_with_a_space_is_one_word() {
    let c = config("schema_version: 9\n");
    assert_eq!(
        editor_command(&c, &env(&[("EDITOR", "\"/opt/my editor/bin/ed\" -n")])).unwrap(),
        command("/opt/my editor/bin/ed", &["-n"])
    );
    let c = config("editor:\n  command: \"'/opt/my editor/ed' --wait\"\n");
    assert_eq!(
        editor_command(&c, &[]).unwrap(),
        command("/opt/my editor/ed", &["--wait"])
    );
}

/// An unbalanced quote is a refusal that names the command, not a panic and
/// not a half-split program.
#[test]
fn test_an_unbalanced_quote_is_a_coded_error_naming_the_command() {
    let want = WriteError::EditorUnparsable {
        command: "\"/opt/my editor -n".to_string(),
    };
    assert_eq!(
        editor_from_env(&env(&[("EDITOR", "\"/opt/my editor -n")])).unwrap_err(),
        want
    );
    let c = config("editor:\n  command: \"'oops\"\n");
    assert_eq!(
        editor_command(&c, &[]).unwrap_err(),
        WriteError::EditorUnparsable {
            command: "'oops".to_string()
        }
    );
}

/// The environment's editor is `VISUAL`, then `EDITOR`, then the platform default.
#[test]
fn test_the_environments_editor_alone() {
    assert_eq!(
        editor_from_env(&env(&[("VISUAL", "v"), ("EDITOR", "e")])).unwrap(),
        command("v", &[])
    );
    assert_eq!(
        editor_from_env(&env(&[("EDITOR", "e -x")])).unwrap(),
        command("e", &["-x"])
    );
    assert_eq!(editor_from_env(&[]).unwrap(), command("nano", &[]));
    let _ = Value::Null;
}

/// The fallback editor is notepad on Windows and nano everywhere else.
#[test]
fn test_the_platform_default_editor_is_notepad_on_windows_and_nano_elsewhere() {
    assert_eq!(default_program("windows"), "notepad");
    for os in ["linux", "macos", "freebsd"] {
        assert_eq!(default_program(os), "nano", "{os}");
    }
}
