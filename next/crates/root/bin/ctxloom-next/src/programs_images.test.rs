//! The images that the programs are laid in.

use crate::programs::image_programs;

#[test]
fn claude_code_and_opencode_each_have_a_layer_that_is_laid_on_a_base_and_a_version_to_try() {
    let programs = image_programs();
    let names: Vec<&str> = programs.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["claude-code", "opencode"]);
    for program in &programs {
        assert!(program.layer.contains("ARG BASE_IMAGE"), "{}", program.name);
        assert!(
            program.layer.contains("FROM ${BASE_IMAGE}"),
            "{}",
            program.name
        );
        let command = if program.name == "opencode" {
            "opencode"
        } else {
            "claude"
        };
        assert_eq!(
            program.version_command,
            [command, "--version"],
            "{}",
            program.name
        );
    }
}

#[test]
fn what_is_fetched_is_checked_by_its_checksum_before_it_is_made_executable() {
    for program in image_programs() {
        let sum = program
            .layer
            .find("sha256sum -c")
            .expect("a checksum is checked");
        let run = program
            .layer
            .find("chmod")
            .or_else(|| program.layer.find("tar "))
            .expect("it is unpacked or made executable");
        assert!(sum < run, "{}: checked before it is used", program.name);
    }
}

#[test]
fn the_base_is_a_base_that_is_pinned_by_its_digest() {
    let base = crate::container::own_base();
    let from = base
        .lines()
        .find(|l| l.starts_with("FROM "))
        .expect("a base");
    assert!(from.contains("@sha256:"), "{from}");
}
