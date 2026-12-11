use std::path::Path;

use super::Program;

/// The program is the running executable's directory and file name, which hook callbacks are built from.
#[test]
fn test_the_program_is_the_executables_directory_and_file_name() {
    assert_eq!(
        Program::at(
            Some(Path::new("/home/a/.local/lib/ctxloom-rs/ctxloom-rs")),
            ""
        ),
        Program {
            dir: "/home/a/.local/lib/ctxloom-rs".to_string(),
            name: "ctxloom-rs".to_string(),
        }
    );
}

/// When the executable's path is unknown, the program is the authored name with no directory.
#[test]
fn test_an_unknown_executable_is_the_authored_name_and_no_directory() {
    assert_eq!(
        Program::at(None, ""),
        Program {
            dir: String::new(),
            name: "ctxloom".to_string(),
        }
    );
    assert_eq!(Program::at(Some(Path::new("/")), "").name, "ctxloom");
}

/// The running program is derived from the real current executable.
#[test]
fn test_the_running_program_is_this_test_executable() {
    let exe = std::env::current_exe().unwrap();
    let running = super::running();
    let file = exe.file_name().unwrap().to_string_lossy().into_owned();
    let bare = file
        .strip_suffix(std::env::consts::EXE_SUFFIX)
        .unwrap_or(&file);
    assert_eq!(running.name, bare, "{running:?}");
}

/// The platform's executable suffix is no part of the name, so every callback is `ctxloom hook ...` on every OS; only that suffix at the end is stripped, and a name that is the suffix alone falls back to the authored one.
#[test]
fn test_the_platforms_executable_suffix_is_no_part_of_the_name() {
    let windows = Program::at(Some(Path::new("C:/Users/a/bin/ctxloom.exe")), ".exe");
    assert_eq!(windows.name, "ctxloom");
    assert_eq!(
        Program::at(Some(Path::new("C:/bin/ctxloom.EXE")), ".exe").name,
        "ctxloom"
    );
    // Only the suffix the platform gives, and only at the end.
    assert_eq!(
        Program::at(Some(Path::new("/bin/ctxloom.exe")), "").name,
        "ctxloom.exe"
    );
    assert_eq!(
        Program::at(Some(Path::new("/bin/ctxloom.exe.rs")), ".exe").name,
        "ctxloom.exe.rs"
    );
    // A name that is the suffix alone is no name: the authored one.
    assert_eq!(
        Program::at(Some(Path::new("/bin/.exe")), ".exe").name,
        "ctxloom"
    );
}
