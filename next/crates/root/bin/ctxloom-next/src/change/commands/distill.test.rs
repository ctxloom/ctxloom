//! Distilling again: by hand only, one ask to one model, and written only for the text that the model was shown.

use std::sync::Mutex;

use super::*;
use crate::change::apply::Quiet;
use crate::change::history::NoHistory;
use crate::change::models::Models;
use crate::change::tell::Nobody;
use crate::change::work::tests::{put, read, rig, Rig};

/// A model that answers what the test says, and notes what it was asked; and may change a file while it is asked.
struct Scripted {
    asked: Mutex<Vec<(String, String, String)>>,
    answer: String,
    meanwhile: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Scripted {
    fn answering(answer: &str) -> Scripted {
        Scripted {
            asked: Mutex::new(Vec::new()),
            answer: answer.to_string(),
            meanwhile: None,
        }
    }

    fn asked(&self) -> Vec<(String, String, String)> {
        self.asked.lock().unwrap().clone()
    }
}

impl Models for Scripted {
    fn ask(&self, program: &str, model: &str, request: &str) -> Result<String, String> {
        self.asked.lock().unwrap().push((
            program.to_string(),
            model.to_string(),
            request.to_string(),
        ));
        if let Some(meanwhile) = &self.meanwhile {
            meanwhile();
        }
        Ok(self.answer.clone())
    }
}

const LONG: &str = "Rules of the house, in many words: be plain, be brief, say what failed and what to do next, and never leave a claim without its proof.\n";

/// A project whose role `distiller` names Claude Code and a model, and whose fragment has a long text.
fn with_a_distiller(rig: &Rig) {
    put(
        &rig.app.join("config.yaml"),
        "schema_version: 10\nagents:\n  distiller:\n    engine: claude-code\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n",
    );
    put(&rig.rules(), LONG);
    let fs = file_system::Os::new(os::host(), std::path::Path::new("/")).unwrap();
    let _ = file_system::Fs::remove_file(&fs, &rig.rules().with_file_name("rules.distilled.md"));
}

fn distil(rig: &Rig, models: &dyn Models, force: bool) -> Result<Report, ChangeError> {
    let writing = rig.asking(|t| t.to_string(), (&Quiet, &Nobody, &NoHistory), models);
    run(
        &writing,
        Command::Fragment(FragmentChange::Distill {
            reference: "house#fragments/rules".to_string(),
            force,
            role: "distiller".to_string(),
        }),
        None,
    )
}

fn form(rig: &Rig) -> Option<String> {
    read(&rig.rules().with_file_name("rules.distilled.md"))
}

#[test]
fn test_a_model_is_asked_once_through_the_role_s_program_and_its_answer_is_the_new_form() {
    let rig = rig("change-distill");
    with_a_distiller(&rig);
    let model = Scripted::answering("Be plain; say what failed; prove claims.");

    let said = distil(&rig, &model, false).unwrap();

    let asked = model.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!(
        (asked[0].0.as_str(), asked[0].1.as_str()),
        ("claude-code", "haiku")
    );
    assert!(
        asked[0].2.contains("never leave a claim without its proof"),
        "{}",
        asked[0].2
    );
    assert!(
        form(&rig).unwrap().contains("Be plain; say what failed"),
        "{:?}",
        form(&rig)
    );
    assert_eq!(said.changed.len(), 1);
    assert!(said.changed[0].file.ends_with("rules.distilled.md"));
}

#[test]
fn test_a_form_that_is_fresh_is_not_asked_for_again_unless_it_is_forced() {
    let rig = rig("change-distill-fresh");
    with_a_distiller(&rig);
    let model = Scripted::answering("Be plain; say what failed; prove claims.");
    distil(&rig, &model, false).unwrap();

    let again = distil(&rig, &model, false).unwrap();
    assert!(again.text.contains("no model was asked"), "{}", again.text);
    assert_eq!(model.asked().len(), 1);

    distil(&rig, &model, true).unwrap();
    assert_eq!(model.asked().len(), 2);
}

#[test]
fn test_an_edit_makes_the_form_old_and_distilling_again_makes_a_new_one() {
    let rig = rig("change-distill-again");
    with_a_distiller(&rig);
    let model = Scripted::answering("Be plain; say what failed; prove claims.");
    distil(&rig, &model, false).unwrap();
    put(
        &rig.rules(),
        &format!("{LONG}And one more rule that changes what the short form should say.\n"),
    );

    let model = Scripted::answering("Be plain; prove claims; one more rule.");
    distil(&rig, &model, false).unwrap();

    assert_eq!(
        model.asked().len(),
        1,
        "the form no longer matched the text, so it was asked for again"
    );
    assert!(
        form(&rig).unwrap().contains("one more rule"),
        "{:?}",
        form(&rig)
    );
}

#[test]
fn test_a_text_that_changed_while_the_model_was_asked_is_not_given_a_form_that_was_made_from_the_old(
) {
    let rig = rig("change-distill-moved");
    with_a_distiller(&rig);
    let path = rig.rules();
    let mut model = Scripted::answering("Be plain; say what failed; prove claims.");
    model.meanwhile = Some(Box::new(move || {
        put(
            &path,
            "A text that somebody else wrote meanwhile, in many other words, to be read.\n",
        )
    }));

    let refused = distil(&rig, &model, false).err().unwrap();

    assert!(
        matches!(refused, ChangeError::Refused { .. }),
        "{refused:?}"
    );
    assert_eq!(form(&rig), None);
}

#[test]
fn test_a_model_that_cannot_be_asked_leaves_the_files_as_they_were() {
    let rig = rig("change-distill-no-model");
    with_a_distiller(&rig);

    let refused = distil(&rig, &crate::change::models::Never, false)
        .err()
        .unwrap();

    assert!(
        matches!(&refused, ChangeError::Refused { why } if why.contains("nothing was written")),
        "{refused:?}"
    );
    assert_eq!(form(&rig), None);
}

#[test]
fn test_no_command_but_distill_has_a_model_to_ask() {
    // Every other command of the tests is given the port that refuses: one that asked would have been refused, and its test would fail.
    let rig = rig("change-distill-by-hand");
    with_a_distiller(&rig);
    for command in [
        Command::Fragment(FragmentChange::Create {
            bundle: "house".into(),
            name: Some("tone".into()),
        }),
        Command::Fragment(FragmentChange::Copy {
            from: "house#fragments/rules".into(),
            to: "house#fragments/rules-too".into(),
        }),
        Command::Bundle(BundleChange::Copy {
            from: "house".into(),
            to: Some("home".into()),
        }),
    ] {
        let model = Scripted::answering("x");
        let writing = rig.asking(|t| t.to_string(), (&Quiet, &Nobody, &NoHistory), &model);
        run(&writing, command, None).unwrap();
        assert_eq!(
            model.asked(),
            vec![],
            "a command that is not distill asked a model"
        );
    }
}
