//! `hook <engine> execute <hook-name>` over a fake
//! application.

use std::cell::RefCell;

use hook_relay::HookAnswer;

use super::*;
use crate::{HookError, HookWarning};

const HUD_PAYLOAD: &str =
    r#"{"model":{"display_name":"Opus 5"},"context_window":{"used_percentage":42}}"#;

#[derive(Default)]
struct Service {
    answer: HookAnswer,
    refuse: bool,
    asked: RefCell<Vec<(String, String, String, String)>>,
}

impl HookService for Service {
    fn execute(
        &self,
        engine: &str,
        native: &str,
        payload: &str,
        harp: &str,
    ) -> Result<HookAnswer, Box<dyn Diagnostic>> {
        self.asked
            .borrow_mut()
            .push((engine.into(), native.into(), payload.into(), harp.into()));
        if self.refuse {
            return Err(Box::new(HookError::UnknownEngine {
                engine: engine.into(),
                known: "claude-code".into(),
            }));
        }
        Ok(self.answer.clone())
    }
}

/// The statusline is rendered in the CLI from the engine's payload and the harp, with no service
/// call and no warnings.
#[test]
fn the_statusline_is_rendered_here_and_records_nothing() {
    let out = statusline(HUD_PAYLOAD, "brisk-copper-moth", 0, 0);
    assert!(
        out.stdout.contains("Opus 5") && out.stdout.contains("42%"),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains("brisk-copper-moth"));
    assert!(out.warnings.is_empty());
}

/// A statusline payload that is not JSON prints the bare `ctxloom` sentinel rather than failing, so
/// a broken payload never blanks the line.
#[test]
fn a_statusline_that_does_not_parse_is_the_sentinel_never_an_error() {
    assert_eq!(statusline("not json", "", 0, 0).stdout, "ctxloom");
}

/// Executing a hook name asks the application with the engine, native name, payload and harp as
/// given, and prints the answer it returns.
#[test]
fn a_name_is_the_applications_answer_for_that_engine() {
    let service = Service {
        answer: HookAnswer {
            stdout: "{}\n".into(),
            ..HookAnswer::default()
        },
        ..Service::default()
    };
    let out = execute(
        "claude-code",
        "Stop",
        "{\"x\":1}",
        "brisk-copper-moth",
        &service,
    )
    .unwrap();
    assert_eq!(out.stdout, "{}\n");
    assert_eq!(
        service.asked.borrow().as_slice(),
        [(
            "claude-code".to_string(),
            "Stop".to_string(),
            "{\"x\":1}".to_string(),
            "brisk-copper-moth".to_string()
        )]
    );
}

/// When the application reports no usable harp, nothing goes to stdout and one no-usable-harp
/// warning is returned, so the engine gets no context for a session ctxloom cannot address.
#[test]
fn a_session_with_no_usable_harp_warns_and_emits_nothing() {
    let service = Service {
        answer: HookAnswer {
            stdout: "{\"notice\":1}\n".into(),
            harp_missing: true,
            event: None,
        },
        ..Service::default()
    };
    let out = execute("claude-code", "SessionStart", "{}", "", &service).unwrap();
    assert_eq!(out.stdout, "");
    assert_eq!(
        out.warnings,
        [HookWarning::NoUsableHarp {
            harp: String::new()
        }]
    );
}

/// A refusal from the application (an unknown engine) comes back as the error with its stable code.
#[test]
fn the_applications_refusal_is_returned() {
    let service = Service {
        refuse: true,
        ..Service::default()
    };
    let err = execute("nosuch", "Stop", "{}", "x", &service).unwrap_err();
    assert_eq!(err.code(), "hook-cli-unknown-engine");
}

/// A writer that logs each write and flush into one list.
struct Log(std::rc::Rc<RefCell<Vec<String>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .borrow_mut()
            .push(format!("write {}", String::from_utf8_lossy(bytes).trim()));
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().push("flush".to_string());
        Ok(())
    }
}

/// A hook's answer is written and then flushed, and nothing else is sent for it: there is no
/// acknowledgement after the print, because the daemon recorded what the context carries before it
/// handed it over (rule 6).
#[test]
fn the_answer_is_written_and_flushed_and_nothing_is_acknowledged() {
    let log = std::rc::Rc::new(RefCell::new(Vec::new()));
    let outcome = Outcome {
        stdout: "{\"context\":1}\n".into(),
        ..Outcome::default()
    };
    deliver(&outcome, &mut Log(log.clone())).unwrap();
    assert_eq!(*log.borrow(), ["write {\"context\":1}", "flush"]);
}

/// A write that fails, and a flush that fails, are the print's error, returned to the caller.
#[test]
fn a_failed_write_or_flush_is_the_prints_error() {
    struct Broken;
    impl std::io::Write for Broken {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("closed"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    struct FailsFlush;
    impl std::io::Write for FailsFlush {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("closed"))
        }
    }
    let outcome = Outcome {
        stdout: "x".into(),
        ..Outcome::default()
    };
    assert!(deliver(&outcome, &mut Broken).is_err());
    assert!(deliver(&outcome, &mut FailsFlush).is_err());
}

/// The statusline entry appends the count of waiting asks to the line and records nothing.
#[test]
fn the_statusline_entry_says_the_waiting_asks_and_records_nothing() {
    let out = statusline(HUD_PAYLOAD, "brisk-copper-moth", 2, 0);
    assert!(out.stdout.contains("Opus 5"), "{}", out.stdout);
    assert!(
        out.stdout.contains("2 asks waiting: ctxloom deck"),
        "{}",
        out.stdout
    );
    assert!(out.warnings.is_empty());
}

/// The `asks` entry prints the waiting-ask count alone, one number and a newline, and records nothing, so an engine's own UI can poll it.
#[test]
fn the_asks_entry_prints_the_count_alone() {
    assert_eq!(asks(0).stdout, "0\n");
    assert_eq!(asks(3).stdout, "3\n");
    assert!(asks(3).warnings.is_empty());
}
