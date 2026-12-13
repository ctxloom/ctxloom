//! Ported from Go's `internal/core/bundles` tests (`upgrade_test.go`,
//! `strict_test.go`) at 860336c4e: the inline document form. There is no
//! reader of an older shape (hard migrate).

use super::*;
use coded_diagnostic::Diagnostic as _;

presentation::english_for!(&[crate::EN_US.1]);

fn parse(text: &str) -> Bundle {
    parse_document(text).unwrap_or_else(|e| panic!("{}", e.english()))
}

/// A document's `commands` key loads as is.
#[test]
fn test_a_current_commands_key_loads_unchanged() {
    let b = parse("version: \"1.0\"\ncommands:\n  review:\n    content: c\n");
    assert_eq!(b.commands["review"].body.content, "c");
}

/// A skill written with inline `content` instead of a package path is refused, naming
/// `content`.
#[test]
fn test_a_content_shaped_skill_is_refused() {
    let err = parse_document(
        "version: \"1.0\"\nskills:\n  humanize:\n    path: skills/humanize\n  review:\n    content: c\n",
    )
    .expect_err("content under skills:");
    assert!(err.english().contains("content"), "{}", err.english());
}

/// A skill is a package reference with its path and tags; a skill with no path has an
/// empty one.
#[test]
fn test_a_skill_package_reference_parses_and_its_path_defaults_empty() {
    let b = parse(
        "version: \"1.0\"\nskills:\n  humanize:\n    path: skills/humanize\n    tags: [writing]\n",
    );
    assert_eq!(b.skills["humanize"].path, "skills/humanize");
    assert_eq!(b.skills["humanize"].tags, ["writing"]);
    let minimal = parse("version: \"1.0\"\nskills:\n  humanize:\n    notes: a note\n");
    assert_eq!(minimal.skills["humanize"].path, "");
    assert_eq!(minimal.skills["humanize"].notes, "a note");
}

/// A document that is not valid YAML fails as a syntax error, not as a version problem.
#[test]
fn test_a_malformed_document_is_a_parse_failure_not_a_version_fault() {
    let err = parse_document("fragments: [unterminated\n").expect_err("not YAML");
    assert!(
        matches!(err, BundleError::Syntax { .. }),
        "{}",
        err.english()
    );
}

/// An unknown top-level key is refused naming the key, suggesting the near miss, and
/// giving its line.
#[test]
fn test_an_unknown_top_level_key_is_refused_naming_it_with_a_suggestion_and_a_line() {
    let err = parse_document("version: \"1.0.0\"\nhoooks:\n  post_tool:\n    - command: echo hi\n")
        .expect_err("hoooks");
    let said = err.english();
    assert!(
        said.contains("hoooks"),
        "the error must NAME the offending key: {said}"
    );
    assert!(
        said.contains("did you mean `hooks`?"),
        "a near-miss must be suggested: {said}"
    );
    assert!(
        said.contains("line 2"),
        "the error must locate the key: {said}"
    );
}

/// An unknown key inside an item is refused with a suggestion, the item's kind and the
/// list of keys valid there.
#[test]
fn test_an_unknown_key_inside_an_item_says_where_it_would_have_been_legal() {
    let err = parse_document(
        "version: \"1.0.0\"\nmcp:\n  thinking:\n    command: npx\n    note: dropped in silence\n",
    )
    .expect_err("note");
    let said = err.english();
    assert!(said.contains("note"));
    assert!(said.contains("did you mean `notes`?"), "{said}");
    assert!(said.contains("mcp.<name>"), "{said}");
    assert!(
        said.contains("valid keys there: args, command, env, headers, installation, notes, served_by, tags, url"),
        "{said}"
    );
}

/// A blank, comment-only, null or empty-mapping document is not a bundle and is refused
/// as empty.
#[test]
fn test_an_empty_document_is_not_a_bundle() {
    for doc in ["", "   \n", "# just a comment\n", "---\n", "null\n", "{}\n"] {
        let err = parse_document(doc).expect_err(doc);
        assert!(
            err.english().contains("bundle is empty"),
            "{doc:?}: {}",
            err.english()
        );
    }
}

/// Every key the bundle schema models is accepted and read into the right place.
#[test]
fn test_every_key_the_schema_models_is_accepted() {
    let b = parse(
        r#"version: "1.0.0"
tags: [a]
author: someone
description: d
notes: n
installation: i
fragments:
  f:
    content: c
    tags: [t]
    notes: n
    installation: i
    content_hash: h
    distilled: d
    distilled_by: model
    no_distill: true
commands:
  c:
    description: d
    content: body
mcp:
  m:
    command: npx
    args: [-y, thing]
    env: {K: V}
    notes: n
    installation: i
skills:
  s:
    path: skills/s
    tags: [t]
    notes: n
profiles:
  p:
    description: d
    parents: [base]
    bundles: [other]
hooks:
  post_file_edit:
    - command: echo hi
      tool: file_edit
"#,
    );
    assert_eq!(b.fragments.len(), 1);
    assert_eq!(b.commands.len(), 1);
    assert_eq!(b.mcp.len(), 1);
    assert_eq!(b.skills.len(), 1);
    assert_eq!(b.profiles.len(), 1);
    assert_eq!(b.hooks.len(), 1);
    let f = &b.fragments["f"];
    assert_eq!(
        (
            f.body.distilled.as_str(),
            f.body.distilled_by.as_str(),
            f.body.no_distill
        ),
        ("d", "model", true)
    );
    assert_eq!(b.mcp["m"].env["K"], "V");
    assert_eq!(b.mcp["m"].args, ["-y", "thing"]);
    assert_eq!(b.requires_commands, Vec::<String>::new());
}

/// A fragment's `premise` in a document is read as its premise.
#[test]
fn test_a_fragments_premise_in_a_document() {
    let b = parse("version: 1.0.0\nfragments:\n  maybe:\n    premise: \"the agent is about to touch a signed bundle\"\n    content: \"Do not edit a signed bundle in place.\"\n");
    assert_eq!(
        b.fragments["maybe"].premise,
        "the agent is about to touch a signed bundle"
    );
}

/// A schema generation newer than this build knows is refused, while every older
/// generation still reads.
#[test]
fn test_a_newer_generation_is_refused_and_every_older_one_reads() {
    let err =
        parse_document("schema_version: 5\nversion: 1.0.0\nfragments:\n  f:\n    content: c\n")
            .expect_err("newer");
    assert!(
        matches!(
            err,
            BundleError::Newer {
                generation: 5,
                current: 4
            }
        ),
        "{}",
        err.english()
    );
    for generation in 0..=CURRENT {
        let doc = format!(
            "schema_version: {generation}\nversion: 1.0.0\nfragments:\n  f:\n    content: c\n"
        );
        parse_document(&doc).unwrap_or_else(|e| panic!("generation {generation}: {}", e.english()));
    }
}

/// The composite corpus the reference tests are built on parses into its fragments,
/// commands and MCP server.
#[test]
fn test_the_composite_corpus_alpha_parses() {
    let alpha = "version: 1.0.0\ndescription: alpha corpus\nfragments:\n  rules:\n    tags: [house]\n    content: \"Rules for {{project}}.\"\n  style:\n    content: \"Prefer small functions.\"\n  maybe:\n    premise: \"the agent is about to touch a signed bundle\"\n    content: \"Do not edit a signed bundle in place.\"\ncommands:\n  review:\n    description: Review the diff\n    content: \"Review the staged diff.\"\n    exports:\n      claude-code:\n        description: Review (claude)\n        argument_hint: \"[path]\"\n        allowed_tools: [Read]\n        model: sonnet\n  release:\n    description: Cut a release\n    content: \"Prepare the release notes.\"\n    exports:\n      claude-code:\n        enabled: false\nmcp:\n  db:\n    command: mcp-db\n";
    let b = parse(alpha);
    assert_eq!(
        b.fragments.keys().collect::<Vec<_>>(),
        ["maybe", "rules", "style"]
    );
    assert_eq!(b.fragments["rules"].body.tags, ["house"]);
    assert_eq!(b.commands["review"].description, "Review the diff");
    assert_eq!(b.mcp["db"].command, "mcp-db");
}

fn refused(text: &str) -> String {
    parse_document(text).expect_err(text).english()
}

/// An unknown key is refused wherever the schema is closed, and the error names both the
/// key and the place.
#[test]
fn test_an_unknown_key_is_refused_in_every_closed_place() {
    for (text, site) in [
        (
            "fragments:\n  f:\n    content: c\n    bogus: 1\n",
            "fragments.<name>",
        ),
        (
            "commands:\n  c:\n    content: c\n    bogus: 1\n",
            "commands.<name>",
        ),
        (
            "skills:\n  s:\n    path: p\n    bogus: 1\n",
            "skills.<name>",
        ),
        ("requires:\n  commands: [git]\n  bogus: 1\n", "requires"),
        ("hooks:\n  bogus: []\n", "hooks"),
        (
            "hooks:\n  pre_tool:\n    - command: x\n      bogus: 1\n",
            "hooks.pre_tool[]",
        ),
    ] {
        let said = refused(&format!("version: \"1.0.0\"\n{text}"));
        assert!(said.contains("bogus"), "{text:?}: {said}");
        assert!(said.contains(site), "{text:?}: {said}");
    }
}

/// An MCP server needs exactly one of command, url or served_by, with a usable URL scheme
/// and served_by value; none or several are refused with the matching message.
#[test]
fn test_an_mcp_server_has_exactly_one_usable_target() {
    let server = |f: &dyn Fn(&mut McpServer)| {
        let mut s = McpServer::default();
        f(&mut s);
        mcp_target_fault(&s)
    };
    let none = "mcp server: none of command, url or served_by is set";
    assert_eq!(server(&|_| {}).as_deref(), Some(none));
    assert_eq!(server(&|s| s.command = "x".into()), None);
    assert_eq!(
        server(&|s| {
            s.command = "x".into();
            s.args = vec!["a".into()];
        }),
        None
    );
    assert_eq!(
        server(&|s| s.args = vec!["a".into()]).as_deref(),
        Some(none)
    );
    assert_eq!(server(&|s| s.url = "https://h/x".into()), None);
    assert_eq!(server(&|s| s.url = "http://h/x".into()), None);
    assert_eq!(
        server(&|s| s.url = "ftp://h/x".into()).as_deref(),
        Some("mcp server: url scheme must be http or https: \"ftp://h/x\"")
    );
    assert_eq!(server(&|s| s.served_by = "session-endpoint".into()), None);
    assert_eq!(
        server(&|s| s.served_by = "elsewhere".into()).as_deref(),
        Some("mcp server: served_by must be session-endpoint, got \"elsewhere\"")
    );
    for two in [
        |s: &mut McpServer| {
            s.command = "x".into();
            s.url = "https://h".into();
        },
        |s: &mut McpServer| {
            s.command = "x".into();
            s.served_by = "session-endpoint".into();
        },
        |s: &mut McpServer| {
            s.url = "https://h".into();
            s.served_by = "session-endpoint".into();
        },
        |s: &mut McpServer| {
            s.args = vec!["a".into()];
            s.served_by = "session-endpoint".into();
        },
    ] {
        let fault = server(&two).expect("two targets");
        assert!(
            fault.starts_with("mcp server: more than one of command"),
            "{fault}"
        );
    }
}

/// The envelope's own fields (name, version, author, notes, installation, tags) reach the
/// bundle.
#[test]
fn test_the_envelope_fields_reach_the_bundle() {
    let b = parse(
        "name: mine\nversion: \"2.0.0\"\nauthor: me\nnotes: some notes\ninstallation: install it\ndescription: d\ntags: [a, b]\n",
    );
    assert_eq!(
        (
            b.name.as_str(),
            b.author.as_str(),
            b.notes.as_str(),
            b.installation.as_str()
        ),
        ("mine", "me", "some notes", "install it")
    );
    assert_eq!(b.version, "2.0.0");
    assert_eq!(b.tags, ["a", "b"]);
    assert!(b.hooks.is_empty());
}

/// Required commands must be valid command names, and hooks decode in event order, then
/// in listed order within an event.
#[test]
fn test_required_commands_are_command_names_and_hooks_decode_in_event_order() {
    let b = parse("version: \"1.0.0\"\nrequires:\n  commands: [git, ripgrep-2.x, a_b+c]\n");
    assert_eq!(b.requires_commands, ["git", "ripgrep-2.x", "a_b+c"]);
    let said = refused("version: \"1.0.0\"\nrequires:\n  commands: [git, a/b]\n");
    assert!(said.contains("a/b"), "{said}");
    for good in ["a", "A0", "a.b_c+d-e"] {
        assert!(is_command_name(good), "{good}");
    }
    for bad in ["", ".a", "-a", "a b", "a/b", "\u{e9}"] {
        assert!(!is_command_name(bad), "{bad:?}");
    }
    let b = parse(
        "version: \"1.0.0\"\nhooks:\n  post_tool:\n    - command: second\n  pre_tool:\n    - command: first\n    - command: next\n",
    );
    let order: Vec<String> = b
        .hooks
        .iter()
        .map(|h| format!("{}/{}", h.event, h.name))
        .collect();
    assert_eq!(order, ["pre_tool/0", "pre_tool/1", "post_tool/0"]);
}

/// The shapes an older ctxloom wrote (`prompts`, `llm`) have no reader and are refused as
/// unknown keys, so a bundle in the old shape is edited by hand.
#[test]
fn test_the_older_bundle_shapes_are_refused_as_unknown_keys() {
    let said = refused("version: \"1.0\"\nprompts:\n  review:\n    content: c\n");
    assert!(said.contains("prompts"), "{said}");
    let said = refused(
        "version: \"1.0\"\ncommands:\n  review:\n    content: c\n    llm:\n      claude-code:\n        enabled: false\n",
    );
    assert!(said.contains("llm"), "{said}");
    let said = refused("version: \"1.0\"\nskills:\n  r:\n    path: skills/r\n    llm:\n      claude-code:\n        enabled: false\n");
    assert!(said.contains("llm"), "{said}");
}

/// `exports` is read on skills as well as on commands.
#[test]
fn test_exports_are_read_on_skills() {
    let b = parse(
        "version: \"1.0.0\"\nskills:\n  reviewer:\n    path: skills/reviewer\n    exports:\n      claude-code:\n        enabled: false\n",
    );
    assert!(b.skills["reviewer"].exports.contains_key("claude-code"));
}

/// A `${secret:..}` reference is for an env variable or a header: in `args` or `url` the value
/// would ride the launch in the clear, so the server is refused, with the remedy.
#[test]
fn test_a_secret_reference_in_args_or_url_is_refused_with_its_remedy() {
    for (text, field) in [
        (
            "mcp:\n  m:\n    url: https://h/x?key=${secret:url}\n",
            "url",
        ),
        (
            "mcp:\n  m:\n    command: x\n    args: [--token, \"${secret:args.0}\"]\n",
            "args",
        ),
    ] {
        let error = parse_document(&format!("version: \"1.0.0\"\n{text}")).expect_err(text);
        assert_eq!(
            error.code(),
            "library-bundle-secret-outside-env-headers",
            "{text}"
        );
        let args = error.args();
        assert!(
            args.iter()
                .any(|(k, v)| *k == "field" && format!("{v:?}").contains(field)),
            "names the field {field}: {args:?}"
        );
        assert!(error.english().contains("env"), "{}", error.english());
    }
    let allowed = "mcp:\n  m:\n    command: x\n    env:\n      T: ${secret:env.T}\n    headers:\n      A: ${secret:headers.A}\n";
    assert!(parse_document(&format!("version: \"1.0.0\"\n{allowed}")).is_ok());
}
