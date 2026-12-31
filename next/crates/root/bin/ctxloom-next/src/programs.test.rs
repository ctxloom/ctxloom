use super::*;

use program_ports::FakeProgram;

#[test]
fn test_the_program_that_a_role_names_is_the_one_that_is_chosen() {
    assert_eq!(named("claude-code").unwrap().name(), chosen().name());
}

#[test]
fn test_a_program_this_one_has_no_adapter_for_is_not_chosen() {
    assert!(named("opencode").is_none());
}

#[test]
fn test_the_names_that_can_be_run_are_the_names_of_the_adapters() {
    assert_eq!(runnable_names(), ["claude-code"]);
}

#[test]
fn test_the_programs_of_an_image_are_said_in_the_order_of_the_list_and_the_others_after_it() {
    let names: Vec<_> = images().into_iter().map(|image| image.name).collect();
    assert_eq!(names, ["claude-code", "opencode"]);
}

#[test]
fn test_a_program_by_its_port_is_found_by_the_name_it_says() {
    // What takes a program by its port is tried with a fake, which names no program.
    let list: [&dyn AgentProgram; 1] = [&FakeProgram::named("fake")];
    assert_eq!(
        list.iter()
            .copied()
            .find(|p| p.name() == "fake")
            .map(|p| p.command()),
        Some("fake")
    );
}
