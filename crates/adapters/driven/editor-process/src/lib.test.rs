//! Go's editor round trip (`editInEditor`, `bundle_items.go`) and the fixture
//! editors of `steps_fixture.go`: `sh -c <script> editor <tmpfile>`, so `$1`
//! is the file.

use file_system::{Perms, Rooted};
use os::Mode;

use super::*;

/// Whether this host runs the tests' fake programs: unix, the one flavor
/// `fixture_program::install_program` does not refuse as `Unsupported`, with
/// the `sh` (and links) they need. Elsewhere the asking test is skipped and
/// says so on stderr, `SKIP <test>: <why>`, never silently; the same test
/// runs unchanged on unix.
pub(crate) fn runs_scripts() -> bool {
    if os::host().flavor() == os::Flavor::Unix {
        return true;
    }
    let test = std::thread::current();
    eprintln!(
        "SKIP {}: its fake programs are sh scripts (unix only)",
        test.name().unwrap_or("a test")
    );
    false
}

fn sh(script: &str, args: &[&str]) -> EditorCommand {
    let mut all = vec!["-c".to_string(), script.to_string()];
    all.extend(args.iter().map(ToString::to_string));
    // "editor" is $0 unless a test names one.
    EditorCommand {
        program: "sh".to_string(),
        args: all,
    }
}

fn editor() -> (Arc<Rooted>, ProcessEditor) {
    let fs = Arc::new(Rooted::temp().expect("a root"));
    fs.create_dir_all(Path::new("/tmp"), Mode::from_bits(0o755))
        .unwrap();
    let editor = ProcessEditor::new(fs.clone(), Path::new("/tmp"));
    (fs, editor)
}

fn leftovers(fs: &Rooted) -> Vec<String> {
    fs.read_dir(Path::new("/tmp"))
        .unwrap()
        .into_iter()
        .map(|e| e.name.to_string_lossy().into_owned())
        .collect()
}

/// The editor is handed a temp file holding the content, what it leaves in the file is
/// returned, and the temp directory is removed afterwards.
#[test]
fn test_the_content_goes_in_the_editor_and_what_it_leaves_comes_back() {
    if !runs_scripts() {
        return;
    }
    let (fs, editor) = editor();
    let marker = sh("printf \"\\nEDITED-BY-TEST\\n\" >> \"$1\"", &["editor"]);
    let out = editor
        .edit(&marker, "testing.md", "FRAGMENT-BODY-testing")
        .unwrap();
    assert_eq!(out, "FRAGMENT-BODY-testing\nEDITED-BY-TEST\n");
    assert_eq!(
        leftovers(&fs),
        Vec::<String>::new(),
        "the temporary directory is removed"
    );
}

/// An editor that empties the file yields an empty string rather than an error; the caller
/// judges whether that is acceptable.
#[test]
fn test_an_editor_that_empties_the_file_returns_nothing() {
    if !runs_scripts() {
        return;
    }
    let (_fs, editor) = editor();
    let empties = sh("printf \"\" > \"$1\"", &["editor"]);
    assert_eq!(editor.edit(&empties, "x.md", "was something").unwrap(), "");
}

/// The temp file carries the requested name and is private (mode 0600), since edited content
/// may be sensitive.
#[test]
fn test_the_editor_is_given_a_file_with_the_name_asked_for_and_mode_0600() {
    if !runs_scripts() {
        return;
    }
    let (fs, editor) = editor();
    let seen_at = os::fixture("/witness/seen");
    fs.create_dir_all(seen_at.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    let w = fs.real_path(&seen_at).unwrap();
    let w = w.to_str().unwrap();
    let probe = sh(
        // GNU stat says the mode with -c %a, BSD's (macOS) with -f %Lp.
        "{ basename \"$1\"; cat \"$1\"; stat -c %a \"$1\" 2>/dev/null || stat -f %Lp \"$1\"; } > \"$0\"",
        &[w],
    );
    editor.edit(&probe, "review.md", "THE CONTENT").unwrap();
    assert_eq!(
        fs.read_to_string(&seen_at).unwrap(),
        "review.md\nTHE CONTENT600\n"
    );
}

/// The editor command's own arguments precede the file path, which is the last argument.
#[test]
fn test_the_editors_arguments_come_before_the_file() {
    if !runs_scripts() {
        return;
    }
    let (fs, editor) = editor();
    let seen_at = os::fixture("/witness/seen");
    fs.create_dir_all(seen_at.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    let w = fs.real_path(&seen_at).unwrap();
    let w = w.to_str().unwrap();
    let command = EditorCommand {
        program: "sh".to_string(),
        args: vec![
            "-c".to_string(),
            "echo \"$2\" > \"$0\"".to_string(),
            w.to_string(),
            "first".to_string(),
        ],
    };
    // $0 = w, $1 = first, $2 = the file: its last component names the item.
    editor.edit(&command, "item.md", "x").unwrap();
    let seen = fs.read_to_string(&seen_at).unwrap();
    assert!(seen.trim_end().ends_with("/item.md"), "{seen}");
}

/// A non-zero editor exit is an editor-process-failed error naming the program, and no temp
/// files remain.
#[test]
fn test_an_editor_that_fails_is_an_error_and_leaves_nothing_behind() {
    if !runs_scripts() {
        return;
    }
    let (fs, editor) = editor();
    let err = editor
        .edit(&sh("exit 3", &["editor"]), "x.md", "c")
        .unwrap_err();
    assert_eq!(err.code(), "editor-process-failed");
    assert!(err.to_string().contains("editor-process-failed"));
    assert_eq!(err.args()[0].0, "program");
    assert!(leftovers(&fs).is_empty());
}

/// An editor program that cannot be started is a spawn error, and no temp files remain.
#[test]
fn test_an_editor_that_cannot_be_run_is_an_error() {
    let (fs, editor) = editor();
    let command = EditorCommand {
        program: "/no/such/editor".to_string(),
        args: Vec::new(),
    };
    let err = editor.edit(&command, "x.md", "c").unwrap_err();
    assert_eq!(err.code(), "editor-process-spawn");
    assert!(leftovers(&fs).is_empty());
}

/// Non-UTF-8 bytes left by the editor are refused as a read error rather than returned
/// mangled, with no temp files left.
#[test]
fn test_what_is_not_text_is_refused() {
    if !runs_scripts() {
        return;
    }
    let (fs, editor) = editor();
    let bad = sh("printf '\\377\\376' > \"$1\"", &["editor"]);
    let err = editor.edit(&bad, "x.md", "c").unwrap_err();
    assert_eq!(err.code(), "editor-process-read");
    assert!(leftovers(&fs).is_empty());
}

/// The temp file name must be a single plain name; empty, dot, dot-dot and anything with a
/// separator are refused so the file cannot land outside the temp directory.
#[test]
fn test_a_file_name_is_one_name_not_a_path() {
    if !runs_scripts() {
        return;
    }
    let (_fs, editor) = editor();
    let noop = sh("true", &["editor"]);
    for bad in ["", ".", "..", "a/b", "../x", "/abs"] {
        let err = editor.edit(&noop, bad, "c").unwrap_err();
        assert_eq!(err.code(), "editor-process-bad-name", "{bad:?}");
    }
}

/// Opening runs the editor directly on the named file, keeping its edits, and reports editor
/// failure and spawn failure with distinct codes.
#[test]
fn test_open_runs_the_editor_on_the_file_in_place() {
    if !runs_scripts() {
        return;
    }
    let root = Rooted::temp().unwrap();
    let dir = root.root().to_path_buf();
    let fs = Arc::new(file_system::Os::new(os::host(), &dir).expect("the real filesystem"));
    let editor = ProcessEditor::new(fs.clone(), &dir);
    let file = dir.join("config.yaml");
    fs.write_atomic(&file, b"a: 1\n", Perms::Exact(Mode::FILE))
        .unwrap();
    let append = sh("printf '# edited\\n' >> \"$1\"", &["editor"]);
    editor.open(&append, file.to_str().unwrap()).unwrap();
    assert_eq!(fs.read_to_string(&file).unwrap(), "a: 1\n# edited\n");
    let fails = sh("exit 1", &["editor"]);
    assert_eq!(
        editor
            .open(&fails, file.to_str().unwrap())
            .unwrap_err()
            .code(),
        "editor-process-failed"
    );
    let missing = EditorCommand {
        program: "/no/such/editor".to_string(),
        args: Vec::new(),
    };
    assert_eq!(
        editor
            .open(&missing, file.to_str().unwrap())
            .unwrap_err()
            .code(),
        "editor-process-spawn"
    );
}

/// Every editor-process diagnostic carries the crate's code prefix and shows its code, and
/// the sample list covers all five variants.
#[test]
fn test_every_error_is_localized() {
    for sample in diagnostic_samples() {
        assert!(
            sample.code().starts_with("editor-process-"),
            "{}",
            sample.code()
        );
        assert!(sample.to_string().contains(sample.code()));
    }
    assert_eq!(diagnostic_samples().len(), 5);
}
