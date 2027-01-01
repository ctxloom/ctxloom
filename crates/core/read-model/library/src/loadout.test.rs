//! Go's `bundles.ParseLoadout` (`loadout_test.go`): one document, two
//! sections, tolerant of unknown keys at every level and strict of structure.

use super::*;

presentation::english_for!(&[crate::EN_US.1]);

fn parse(text: &str) -> Loadout {
    parse_loadout(text).unwrap_or_else(|e| panic!("{}", e.english()))
}

fn refused(text: &str) -> BundleError {
    parse_loadout(text).expect_err("should be refused")
}

/// A loadout's `run` section is a bundle: its fragments keep their content and premise,
/// and no init section means a zero init.
#[test]
fn a_run_section_is_a_bundle() {
    let lo = parse(
        "run:\n  version: 1.0.0\n  fragments:\n    guide:\n      content: |\n        # Guide\n\n        Line two.\n      premise: you are about to guide\n",
    );
    let guide = &lo.run.fragments["guide"];
    assert_eq!(guide.body.content, "# Guide\n\nLine two.\n");
    assert_eq!(guide.premise, "you are about to guide");
    assert_eq!(lo.run.version, "1.0.0");
    assert!(lo.init.is_zero());
}

/// A loadout with only an `init` section is valid and its run bundle is empty.
#[test]
fn an_init_section_alone_is_a_loadout_with_an_empty_run() {
    let lo = parse("init:\n  tooling: |\n    RUN apk add jq\n");
    assert_eq!(lo.init.tooling, "RUN apk add jq\n");
    assert_eq!(lo.run, Bundle::default());
}

/// Every init field (setup guidance, tooling, legacy context, questions) is read by its
/// name.
#[test]
fn every_init_field_is_read_by_name() {
    let lo = parse(
        "init:\n  setup_guidance: ask first\n  tooling: jq\n  legacy_context:\n    - docs/a.md\n    - docs/b.md\n  questions:\n    - id: q1\n      prompt: Which one?\n",
    );
    assert_eq!(lo.init.setup_guidance, "ask first");
    assert_eq!(lo.init.tooling, "jq");
    assert_eq!(lo.init.legacy_context, ["docs/a.md", "docs/b.md"]);
    assert_eq!(
        lo.init.questions,
        [InitQuestion {
            id: "q1".to_string(),
            prompt: "Which one?".to_string()
        }]
    );
    assert!(!lo.init.is_zero());
}

/// A document may hold both the run and init sections.
#[test]
fn both_sections_are_one_document() {
    let lo = parse("run:\n  version: 1.0.0\ninit:\n  tooling: jq\n");
    assert_eq!(lo.run.version, "1.0.0");
    assert_eq!(lo.init.tooling, "jq");
}

/// A document with neither a `run` nor a non-empty `init` section is refused as an empty
/// loadout, reporting its size.
#[test]
fn a_document_with_neither_section_is_refused() {
    for text in [
        "",
        "# nothing\n",
        "null\n",
        "{}\n",
        "init: {}\n",
        "run:\ninit:\n",
    ] {
        assert!(
            matches!(refused(text), BundleError::LoadoutEmpty { .. }),
            "{text:?}"
        );
    }
    let BundleError::LoadoutEmpty { bytes } = refused("# c\n") else {
        panic!("empty");
    };
    assert_eq!(bytes, 4);
}

/// A bundle written at the top level is all unknown keys, so no section is present and
/// the loadout is refused as empty.
#[test]
fn a_bare_bundle_at_the_top_is_all_unknown_keys_and_no_loadout() {
    // Every key is skipped, so neither section is there: refused as empty.
    assert!(matches!(
        refused("version: 1.0.0\nfragments:\n  a:\n    content: x\n"),
        BundleError::LoadoutEmpty { .. }
    ));
}

/// An unknown top-level key is skipped and said, with its line and a suggestion, while
/// the known section is still read.
#[test]
fn an_unknown_top_key_is_skipped_beside_a_section() {
    let lo = parse("rum:\n  version: 1\nrun:\n  version: 1\n");
    assert_eq!(lo.run.version, "1");
    assert_eq!(
        lo.ignored,
        [IgnoredKey {
            key: "rum".to_string(),
            site: "the top level".to_string(),
            line: 1,
            suggestion: "run".to_string(),
        }]
    );
}

/// An unknown key in `init` is skipped and said with its line and a suggestion, and the
/// known keys are still read.
#[test]
fn an_unknown_init_key_is_skipped_and_said() {
    let lo = parse("run:\n  version: 1\ninit:\n  toling: jq\n  tooling: jq2\n");
    assert_eq!(lo.init.tooling, "jq2");
    assert_eq!(
        lo.ignored,
        [IgnoredKey {
            key: "toling".to_string(),
            site: "init".to_string(),
            line: 4,
            suggestion: "tooling".to_string(),
        }]
    );
}

/// An unknown key in an init question is skipped and said, and the question's known keys
/// are still read.
#[test]
fn an_unknown_question_key_is_skipped_and_said() {
    let lo = parse("init:\n  questions:\n    - id: a\n      promt: x\n      prompt: y\n");
    assert_eq!(lo.init.questions[0].prompt, "y");
    assert_eq!(lo.ignored.len(), 1);
    assert_eq!(lo.ignored[0].key, "promt");
    assert_eq!(lo.ignored[0].site, "init.questions[]");
    assert_eq!(lo.ignored[0].suggestion, "prompt");
}

/// Unknown keys are skipped and reported, with their site and line, at every level of the
/// run section, while known keys are read as usual.
#[test]
fn unknown_keys_are_skipped_at_every_level_of_the_run_section() {
    let text = "run:
  version: 1.0.0
  frags: {}
  fragments:
    guide:
      content: hi
      wording: x
  commands:
    go:
      content: do
      mood: x
  mcp:
    s:
      command: serve
      port: 1
  skills:
    k:
      path: p
      kind: x
  profiles:
    p:
      description: d
      colour: x
  requires:
    commands: [jq]
    versions: x
  hooks:
    pre_tool:
      - command: guard
        severity: x
    on_fire:
      - command: x
";
    let lo = parse(text);
    // What is known is read as ever.
    assert_eq!(lo.run.fragments["guide"].body.content, "hi");
    assert!(!lo.run.hooks.is_empty());
    let said: Vec<(&str, &str)> = lo
        .ignored
        .iter()
        .map(|i| (i.site.as_str(), i.key.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("run", "frags"),
            ("run.fragments.guide", "wording"),
            ("run.commands.go", "mood"),
            ("run.mcp.s", "port"),
            ("run.skills.k", "kind"),
            ("run.profiles.p", "colour"),
            ("run.requires", "versions"),
            ("run.hooks", "on_fire"),
            ("run.hooks.pre_tool[]", "severity"),
        ]
    );
    let lines: Vec<u64> = lo.ignored.iter().map(|i| i.line).collect();
    assert_eq!(lines, [3, 7, 11, 15, 19, 23, 26, 31, 30]);
}

/// A profile's own `hooks` mapping accepts only its known keys; any other is skipped and
/// said and the rest is read.
#[test]
fn an_unknown_key_in_a_profiles_hooks_mapping_is_skipped_and_said() {
    let text = "run:
  version: 1.0.0
  profiles:
    p:
      description: d
      hooks:
        unified:
          pre_tool:
            - command: guard
        on_fire:
          pre_tool: []
";
    let lo = parse(text);
    let said: Vec<(&str, &str, u64)> = lo
        .ignored
        .iter()
        .map(|i| (i.site.as_str(), i.key.as_str(), i.line))
        .collect();
    assert_eq!(said, [("run.profiles.p.hooks", "on_fire", 10)]);
    assert_eq!(lo.run.profiles["p"].hooks.unified["pre_tool"].len(), 1);
}

/// A loadout with only known keys reports nothing ignored.
#[test]
fn a_loadout_with_nothing_unknown_says_nothing() {
    assert!(parse("run:\n  version: 1\ninit:\n  tooling: jq\n")
        .ignored
        .is_empty());
}

/// Tolerance is for keys alone: an empty run bundle, or a value of the wrong shape inside
/// it, is still refused.
#[test]
fn a_run_section_is_judged_as_any_bundle_is_for_shape() {
    // Tolerance is for keys alone: a run section that declares nothing is an
    // empty bundle, refused, and a value of the wrong shape is refused.
    assert!(matches!(
        refused("run:\n  description: only\n"),
        BundleError::Empty { .. }
    ));
    assert!(matches!(
        refused("run:\n  version: 1\n  fragments:\n    a:\n      content:\n        - x\n"),
        BundleError::BadValue { .. }
    ));
}

/// Init values of the wrong shape, and a root that is not a mapping, are refused as bad
/// values.
#[test]
fn values_of_the_wrong_shape_are_refused() {
    for text in [
        "init: just text\n",
        "init:\n  legacy_context: a\n",
        "init:\n  questions: nope\n",
        "init:\n  questions:\n    - plain\n",
        "init:\n  tooling:\n    - a\n",
        "- a\n",
    ] {
        assert!(
            matches!(refused(text), BundleError::BadValue { .. }),
            "{text:?}"
        );
    }
}

/// The `container:` section holds the directories a companion needs in a container, each as a path and writable or not (read-only
/// where `writable` is left out), and variables with their values. The paths are kept as written: whether one is absolute is for the
/// start to say.
#[test]
fn a_container_section_holds_directories_and_variables() {
    let lo = parse(
        "run:\n  version: 1.0.0\ncontainer:\n  directories:\n    - path: /finished/path\n      writable: true\n    - path: /other\n    - path: relative/here\n      writable: false\n  variables:\n    NAME: value\n    COUNT: 3\n",
    );
    assert_eq!(
        lo.container.directories,
        [
            ContainerDirectory {
                path: "/finished/path".to_string(),
                writable: true
            },
            ContainerDirectory {
                path: "/other".to_string(),
                writable: false
            },
            ContainerDirectory {
                path: "relative/here".to_string(),
                writable: false
            },
        ]
    );
    assert_eq!(lo.container.variables["NAME"], "value");
    assert_eq!(lo.container.variables["COUNT"], "3");
    assert!(lo.ignored.is_empty());
    // No section: nothing asked for.
    assert!(parse("run:\n  version: 1.0.0\n").container.is_zero());
}

/// A document with a `container:` section alone is a loadout: what it asks for is something.
#[test]
fn a_container_section_alone_is_a_loadout() {
    let lo = parse("container:\n  variables:\n    A: b\n");
    assert_eq!(lo.run, Bundle::default());
    assert_eq!(lo.container.variables["A"], "b");
    assert!(matches!(
        refused("container: {}\n"),
        BundleError::LoadoutEmpty { .. }
    ));
}

/// A key the section does not know is skipped and said, at each level, as everywhere in the document.
#[test]
fn unknown_keys_of_the_container_section_are_skipped_and_said() {
    let lo = parse(
        "container:\n  memory: 1\n  directories:\n    - path: /a\n      owner: me\n  variables:\n    A: b\n",
    );
    let said: Vec<(&str, &str)> = lo
        .ignored
        .iter()
        .map(|k| (k.key.as_str(), k.site.as_str()))
        .collect();
    assert_eq!(
        said,
        [
            ("memory", "container"),
            ("owner", "container.directories[]")
        ]
    );
    assert_eq!(lo.container.directories.len(), 1);
}

/// A value of the wrong shape in the section is refused, with the place where it stands.
#[test]
fn a_container_section_of_the_wrong_shape_is_refused() {
    for text in [
        "container: text\n",
        "container:\n  directories: /a\n",
        "container:\n  directories:\n    - /a\n",
        "container:\n  directories:\n    - writable: true\n",
        "container:\n  directories:\n    - path: \"\"\n",
        "container:\n  directories:\n    - path: [a]\n",
        "container:\n  directories:\n    - path: /a\n      writable: maybe\n",
        "container:\n  variables: [a]\n",
        "container:\n  variables:\n    A: [b]\n",
    ] {
        match refused(&format!("run:\n  version: 1.0.0\n{text}")) {
            BundleError::BadValue { path, .. } => {
                assert!(path.starts_with("container"), "{text:?}: {path}")
            }
            other => panic!("{text:?}: {}", other.english()),
        }
    }
}

/// Text the YAML reader cannot parse is a syntax error.
#[test]
fn text_the_yaml_reader_refuses_is_a_syntax_error() {
    assert!(matches!(refused("run: [\n"), BundleError::Syntax { .. }));
}

/// The spec page of the loadout document, `docs/companion-loadout.md`.
const SPEC: &str = include_str!("../../../../../docs/companion-loadout.md");

/// The keys the spec page lists under `<!-- keys: <table> -->`: the first
/// cell of each row of the table that follows, in backticks.
fn spec_keys(table: &str) -> Vec<String> {
    let marker = format!("<!-- keys: {table} -->");
    let after = SPEC
        .split_once(&marker)
        .unwrap_or_else(|| panic!("the spec has no `{marker}`"))
        .1;
    let mut keys: Vec<String> = after
        .lines()
        .skip(1)
        .take_while(|line| line.starts_with('|'))
        .skip(2)
        .map(|row| {
            let cell = row.split('|').nth(1).expect("a first cell").trim();
            cell.strip_prefix('`')
                .and_then(|c| c.strip_suffix('`'))
                .unwrap_or_else(|| panic!("`{cell}` is not a key in backticks"))
                .to_string()
        })
        .collect();
    keys.sort();
    keys
}

fn sorted(keys: &[&str]) -> Vec<String> {
    let mut keys: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
    keys.sort();
    keys
}

/// The loadout spec page lists exactly the keys the parser accepts in each table, so the
/// docs cannot drift from the parser.
#[test]
fn the_spec_lists_exactly_the_keys_the_parser_accepts() {
    use crate::{document, loadout, profile};
    let held: [(&str, &[&str]); 15] = [
        ("top", &loadout::TOP_KEYS),
        ("container", &loadout::CONTAINER_KEYS),
        ("container-directory", &loadout::DIRECTORY_KEYS),
        ("init", &loadout::INIT_KEYS),
        ("question", &loadout::QUESTION_KEYS),
        ("run", &document::TOP_KEYS),
        ("fragment", &document::FRAGMENT_KEYS),
        ("command", &document::COMMAND_KEYS),
        ("mcp", &document::MCP_KEYS),
        ("skill", &document::SKILL_KEYS),
        ("hooks", &document::HOOKS_KEYS),
        ("hook", &document::HOOK_KEYS),
        ("requires", &document::REQUIRES_KEYS),
        ("profile", &profile::PROFILE_KEYS),
        ("profile-hooks", &profile::HOOKS_CONFIG_KEYS),
    ];
    for (table, parser) in held {
        assert_eq!(
            spec_keys(table),
            sorted(parser),
            "the spec's `{table}` keys and the parser's differ"
        );
    }
}

/// Every key table in the spec page is compared to the parser here, so a newly added
/// table cannot go unchecked.
#[test]
fn every_spec_table_is_held_to_the_parser() {
    let marked = SPEC.matches("<!-- keys: ").count();
    assert_eq!(
        marked, 15,
        "a table was added to the spec and not held here"
    );
}

/// Each init key the spec lists is read without complaint, and a key it does not list is
/// skipped and said.
#[test]
fn a_key_the_spec_lists_is_read_and_one_it_does_not_is_skipped_and_said() {
    for key in spec_keys("init") {
        let text = match key.as_str() {
            "legacy_context" => "init:\n  legacy_context: [a]\n".to_string(),
            "questions" => "init:\n  questions: [{id: a, prompt: b}]\n".to_string(),
            _ => format!("init:\n  {key}: x\n"),
        };
        assert!(parse(&text).ignored.is_empty(), "{key}");
    }
    let lo = parse("init:\n  tooling: x\n  not_in_the_spec: y\n");
    assert_eq!(lo.init.tooling, "x");
    assert_eq!(lo.ignored.len(), 1);
    assert_eq!(lo.ignored[0].key, "not_in_the_spec");
}
