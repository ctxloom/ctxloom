//! The default setup a first init makes: the languages it detects from the
//! project's root files, and the profiles and agents it plans from them.

use super::*;

fn present(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

#[test]
fn test_each_marker_file_names_its_language() {
    for (file, language) in [
        ("Cargo.toml", "rust"),
        ("go.mod", "go"),
        ("package.json", "javascript"),
        ("pyproject.toml", "python"),
        ("requirements.txt", "python"),
        ("pom.xml", "java"),
        ("build.gradle", "java"),
    ] {
        let found = detect(&present(&[file]));
        assert_eq!(
            found.iter().map(Language::id).collect::<Vec<_>>(),
            [language],
            "{file}"
        );
    }
}

#[test]
fn test_no_marker_detects_no_language() {
    assert!(detect(&present(&["README.md", "Makefile"])).is_empty());
}

#[test]
fn test_a_language_with_two_markers_is_detected_once_and_in_table_order() {
    let found = detect(&present(&[
        "requirements.txt",
        "go.mod",
        "pyproject.toml",
        "Cargo.toml",
    ]));
    assert_eq!(
        found.iter().map(Language::id).collect::<Vec<_>>(),
        ["rust", "go", "python"]
    );
}

#[test]
fn test_the_markers_asked_for_are_every_marker_in_the_table() {
    let markers = marker_files();
    for file in [
        "Cargo.toml",
        "go.mod",
        "package.json",
        "pyproject.toml",
        "requirements.txt",
        "pom.xml",
        "build.gradle",
    ] {
        assert!(markers.contains(&file), "{file}");
    }
}

#[test]
fn test_the_plan_without_a_language_has_the_five_role_agents_and_their_profiles() {
    let plan = plan(&[]);
    let profiles: Vec<&str> = plan.profiles.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        profiles,
        ["orchestrator", "working", "reader", "triage", "distiller"]
    );
    let agents: Vec<(&str, &str)> = plan
        .agents
        .iter()
        .map(|a| (a.name.as_str(), a.profile.as_str()))
        .collect();
    assert_eq!(
        agents,
        [
            ("orchestrator", "orchestrator"),
            ("developer", "working"),
            ("finder", "reader"),
            ("triage", "triage"),
            ("distiller", "distiller"),
        ]
    );
    assert_eq!(plan.default_agent, "orchestrator");
}

#[test]
fn test_the_orchestrator_profile_includes_the_delegation_fragment_and_no_other_includes_anything() {
    let plan = plan(&[Language::Rust]);
    for profile in &plan.profiles {
        let expected: &[&str] = if profile.name == "orchestrator" {
            &["ctxloom#fragments/delegate-to-children"]
        } else {
            &[]
        };
        assert_eq!(profile.bundles, expected, "{}", profile.name);
    }
}

#[test]
fn test_each_detected_language_adds_one_reviewer_profile_and_agent() {
    let plan = plan(&[Language::Rust, Language::Go]);
    let profiles: Vec<&str> = plan.profiles.iter().map(|p| p.name.as_str()).collect();
    assert!(profiles.contains(&"reviewer-rust") && profiles.contains(&"reviewer-go"));
    let reviewers: Vec<(&str, &str)> = plan
        .agents
        .iter()
        .filter(|a| a.name.starts_with("reviewer-"))
        .map(|a| (a.name.as_str(), a.profile.as_str()))
        .collect();
    assert_eq!(
        reviewers,
        [
            ("reviewer-rust", "reviewer-rust"),
            ("reviewer-go", "reviewer-go")
        ]
    );
}

#[test]
fn test_every_agent_names_a_profile_the_plan_creates() {
    let plan = plan(&[Language::Python, Language::Java, Language::JavaScript]);
    for agent in &plan.agents {
        assert!(
            plan.profiles.iter().any(|p| p.name == agent.profile),
            "{}",
            agent.name
        );
    }
}

#[test]
fn test_the_runtime_choices_are_the_three_axes_and_host_leads() {
    assert_eq!(
        RUNTIME_CHOICES,
        ["host", "container-rootless", "container-rootful"]
    );
}

#[test]
fn test_the_runtime_question_names_the_three_words() {
    assert_eq!(
        runtime_question(),
        "Run agents on the host or in containers? Answer host, container-rootless or container-rootful."
    );
}

#[test]
fn test_the_no_runtime_notice_names_the_flag_and_the_three_words() {
    assert_eq!(
        no_agents_without_runtime(),
        "No agents were created: no runtime was chosen. Run `ctxloom init --runtime <host|container-rootless|container-rootful>`, or create them with `ctxloom agent create`."
    );
}

#[test]
fn test_the_default_profile_inherits_ctxloom_defaults_general_bundles() {
    assert_eq!(
        default_profile_bundles(),
        [
            "ctxloom-default/conduct",
            "ctxloom-default/code-quality",
            "ctxloom-default/ai-coding-general"
        ]
    );
}

#[test]
fn test_every_inherited_bundle_is_named_under_the_default_remote() {
    for bundle in default_profile_bundles() {
        assert!(
            bundle.starts_with(&format!("{}/", crate::DEFAULT_REMOTE_ID)),
            "{bundle}"
        );
    }
}

// The library refuses a profile with neither a parent nor a bundle
// (`library-application-write-profile-empty`), so each profile the plan
// makes names one: the project's `default` profile, which carries the
// inherited general bundles.
#[test]
fn test_every_planned_profile_names_a_parent_or_a_bundle_and_the_parent_is_default() {
    for profile in plan(&[Language::Rust, Language::Go]).profiles {
        assert!(
            !profile.parents.is_empty() || !profile.bundles.is_empty(),
            "{}",
            profile.name
        );
        assert_eq!(profile.parents, ["default"], "{}", profile.name);
    }
}
