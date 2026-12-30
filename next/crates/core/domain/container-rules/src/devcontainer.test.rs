//! ISO-IMAGE-001: a dev container brings its tools and nothing else.

use super::*;

fn dockerfile(file: &str, context: &str) -> Base {
    Base::Dockerfile {
        file: file.into(),
        context: context.into(),
        target: None,
        args: Vec::new(),
    }
}

#[test]
fn a_dockerfile_beside_the_file_is_taken_with_its_folder_as_the_context() {
    let read = read(
        r#"{"build": {"dockerfile": "Dockerfile"}}"#,
        ".devcontainer",
    )
    .unwrap();
    assert_eq!(
        read.base,
        dockerfile(".devcontainer/Dockerfile", ".devcontainer")
    );
    assert_eq!(read.left_out, vec![]);
}

#[test]
fn the_old_spelling_of_the_dockerfile_and_a_context_above_it_are_taken() {
    let read = read(
        r#"{"dockerFile": "Dockerfile", "context": ".."}"#,
        ".devcontainer",
    )
    .unwrap();
    assert_eq!(read.base, dockerfile(".devcontainer/Dockerfile", "."));
}

#[test]
fn the_name_of_an_image_is_taken() {
    let read = read(r#"{"image": "mcr.example/acme/dev:3"}"#, ".devcontainer").unwrap();
    assert_eq!(read.base, Base::Image("mcr.example/acme/dev:3".into()));
}

#[test]
fn a_file_with_comments_and_trailing_commas_is_read() {
    let text = "{\n // the tools\n \"image\": \"a/b:1\", /* x */\n \"mounts\": [\"a\",],\n}\n";
    assert_eq!(read(text, "").unwrap().base, Base::Image("a/b:1".into()));
}

#[test]
fn a_slash_inside_a_string_is_not_a_comment() {
    let text = r#"{"image": "https://x.example/a//b"}"#;
    assert_eq!(
        read(text, "").unwrap().base,
        Base::Image("https://x.example/a//b".into())
    );
}

#[test]
fn what_asks_for_more_than_content_is_left_out_and_said() {
    let text = r#"{
        "build": {"dockerfile": "Dockerfile", "options": ["--network=host"]},
        "mounts": ["source=/home,target=/h,type=bind", "source=/etc,target=/e,type=bind"],
        "privileged": true,
        "capAdd": ["SYS_ADMIN"],
        "runArgs": ["--device=/dev/kvm"],
        "postCreateCommand": "make setup",
        "postStartCommand": "echo",
        "features": {"ghcr.io/x/y:1": {}}
    }"#;
    let said: Vec<String> = read(text, ".devcontainer")
        .unwrap()
        .left_out
        .iter()
        .map(LeftOut::said)
        .collect();
    assert_eq!(
        said,
        vec![
            "2 mounts",
            "\"privileged\"",
            "capAdd (1)",
            "runArgs (1)",
            "features",
            "postCreateCommand",
            "postStartCommand",
            "build.options"
        ]
    );
}

#[test]
fn things_that_are_off_or_empty_ask_for_nothing() {
    let text = r#"{"image": "a:1", "privileged": false, "mounts": [], "capAdd": []}"#;
    assert_eq!(read(text, "").unwrap().left_out, vec![]);
}

#[test]
fn build_arguments_that_name_the_machine_are_not_given() {
    let text = r#"{"build": {"dockerfile": "D", "args": {"A": "1", "HOME": "${localEnv:HOME}"}}}"#;
    let read = read(text, "").unwrap();
    assert_eq!(
        read.base,
        Base::Dockerfile {
            file: "D".into(),
            context: ".".into(),
            target: None,
            args: vec![("A".into(), "1".into())],
        }
    );
    assert_eq!(
        read.left_out.iter().map(LeftOut::said).collect::<Vec<_>>(),
        ["build.args (1)"]
    );
}

#[test]
fn a_dev_container_of_services_is_refused_naming_them() {
    let text = r#"{"dockerComposeFile": ["docker-compose.yml"], "service": "app", "runServices": ["app", "db"]}"#;
    let refused = read(text, ".devcontainer").unwrap_err();
    assert_eq!(
        refused,
        RulesError::DevcontainerServices {
            found: "dockerComposeFile: docker-compose.yml; service: app; runServices: app, db"
                .into()
        }
    );
}

#[test]
fn a_dev_container_with_neither_dockerfile_nor_image_is_refused_naming_its_keys() {
    let refused = read(r#"{"features": {"a": {}}, "name": "x"}"#, "").unwrap_err();
    assert_eq!(
        refused,
        RulesError::DevcontainerNoImage {
            found: "features, name".into()
        }
    );
}

#[test]
fn a_dockerfile_or_context_that_leaves_the_project_is_refused() {
    for text in [
        r#"{"build": {"dockerfile": "../../etc/Dockerfile"}}"#,
        r#"{"build": {"dockerfile": "/etc/Dockerfile"}}"#,
        r#"{"build": {"dockerfile": "D", "context": "../../.."}}"#,
    ] {
        assert!(
            matches!(
                read(text, ".devcontainer"),
                Err(RulesError::DevcontainerOutside { .. })
            ),
            "{text}"
        );
    }
}

#[test]
fn text_that_is_no_dev_container_is_unreadable() {
    for text in ["", "[1]", "{"] {
        assert!(
            matches!(
                read(text, ""),
                Err(RulesError::DevcontainerUnreadable { .. })
            ),
            "{text}"
        );
    }
}
