//! Ported from Go's `internal/adapters/content/tree_test.go`,
//! `hook_order_test.go`, `treewalk_characterization_test.go` and
//! `internal/core/bundles` (`schema_version_test.go`, `profile_refs_step_test.go`,
//! `tree_read.go`'s three refusals) at 860336c4e, on Go's own fixture tree
//! `code-quality` (a copy in `testdata/tree`).

use super::*;
use crate::testdata::{code_quality, files};

presentation::english_for!(&[crate::EN_US.1]);

fn read(files: &Files) -> Bundle {
    read_tree("code-quality", files).unwrap_or_else(|e| panic!("{}", e.english()))
}

/// A tree holds exactly the items its files declare, of every kind, with hooks by name; a
/// sidecar is not an item and a distilled form is not a second one.
#[test]
fn test_a_tree_holds_exactly_the_items_the_fixture_has() {
    let bundle = read(&code_quality());
    assert_eq!(
        bundle.fragments.keys().collect::<Vec<_>>(),
        ["solid", "tricky"]
    );
    assert_eq!(bundle.commands.keys().collect::<Vec<_>>(), ["review"]);
    assert_eq!(bundle.mcp.keys().collect::<Vec<_>>(), ["postgres"]);
    assert_eq!(bundle.skills.keys().collect::<Vec<_>>(), ["code-reviewer"]);
    assert_eq!(bundle.profiles.keys().collect::<Vec<_>>(), ["strict"]);
    let hooks: Vec<String> = bundle
        .hooks
        .iter()
        .map(|h| format!("{}/{}", h.event, h.name))
        .collect();
    assert_eq!(
        hooks,
        ["pre_tool/audit", "pre_tool/guard", "session_start/greet"]
    );
    assert_eq!(bundle.version, "1.0.0");
    assert_eq!(bundle.description, "golden corpus code-quality");
}

/// A fragment reads its tags, body, notes, content hash and distilled form; front matter
/// is not body, and a body holding its own rules is not corrupted.
#[test]
fn test_a_fragment_decodes_its_authored_fields_and_its_distilled_form() {
    let bundle = read(&code_quality());
    let solid = &bundle.fragments["solid"];
    assert_eq!(solid.body.tags, ["go", "design"]);
    assert!(
        solid.body.content.contains("Single responsibility"),
        "{:?}",
        solid.body.content
    );
    assert!(
        !solid.body.content.contains("tags:"),
        "front matter is not body"
    );
    assert_eq!(
        solid.body.distilled.trim(),
        "SOLID: SRP, OCP, LSP, ISP, DIP."
    );
    assert_eq!(solid.body.distilled_by, "test-model-1");
    assert!(
        solid.body.content_hash.starts_with("sha256:"),
        "content_hash is carried verbatim"
    );
    assert_eq!(
        solid.body.notes,
        "Human-facing note, never sent to a model."
    );

    let tricky = &bundle.fragments["tricky"];
    assert!(tricky.body.no_distill, "no_distill is decoded");
    assert!(tricky.body.content.contains("{{ not_a_template }}"));
    assert_eq!(
        tricky.body.content.matches("---").count(),
        2,
        "a body with its own rules is not corrupted: {:?}",
        tricky.body.content
    );
}

/// A fragment file's `description` is its premise; a fragment without one has none.
#[test]
fn test_a_fragments_description_is_its_premise() {
    let tree = files(&[
        ("bundle.yaml", "version: 1.0.0\n"),
        (
            "fragments/golang.md",
            "---\ndescription: when editing Go code\ntags: [go]\n---\nGO-RULES-BODY\n",
        ),
        ("fragments/plain.md", "PLAIN\n"),
    ]);
    let bundle = read_tree("x", &tree).unwrap();
    assert_eq!(bundle.fragments["golang"].premise, "when editing Go code");
    assert_eq!(bundle.fragments["plain"].premise, "");
}

/// A command carries every engine's export block as authored, including a disabled one
/// and one for an engine this build never heard of.
#[test]
fn test_a_command_carries_every_engines_block_as_authored() {
    let bundle = read(&code_quality());
    let review = &bundle.commands["review"];
    assert_eq!(
        review.description,
        "Review a diff against the project's standards"
    );
    assert_eq!(review.body.installation, "Run after staging your changes.");
    assert_eq!(review.body.tags, ["review"]);
    assert_eq!(review.body.content.trim(), "Review the staged diff.");
    let claude = review
        .exports
        .get("claude-code")
        .expect("claude-code exports");
    assert_eq!(claude.get("enabled").and_then(|v| v.as_str()), Some("true"));
    assert_eq!(
        claude.get("description").and_then(|v| v.as_str()),
        Some("Review the staged diff")
    );
    assert_eq!(
        claude.get("argument_hint").and_then(|v| v.as_str()),
        Some("[path]")
    );
    assert_eq!(claude.get("model").and_then(|v| v.as_str()), Some("sonnet"));
    let tools: Vec<&str> = claude
        .get("allowed_tools")
        .and_then(|v| v.as_seq())
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert_eq!(tools, ["Read", "Grep"]);
    let disabled = review
        .exports
        .get("disabled-engine")
        .expect("a disabled block is carried");
    assert_eq!(
        disabled.get("enabled").and_then(|v| v.as_str()),
        Some("false")
    );
    assert!(
        review.exports.contains_key("some-future-engine"),
        "an engine this build never heard of is carried, not dropped"
    );
}

/// An MCP server's notes and installation are read from its one file, beside how it is
/// reached.
#[test]
fn test_an_mcp_server_reads_its_notes_and_installation_from_its_own_file() {
    let bundle = read(&code_quality());
    let postgres = &bundle.mcp["postgres"];
    assert_eq!(postgres.command, "mcp-postgres");
    assert_eq!(postgres.args, ["--readonly"]);
    assert_eq!(postgres.env.len(), 3);
    assert_eq!(postgres.env["PGPORT"], "5432");
    assert_eq!(postgres.notes, "Read-only connection to the app database.");
    assert_eq!(postgres.installation, "brew install mcp-postgres");
}

/// A skill package lists its files, and only those its metadata declares are executable;
/// dropping the declaration drops the mode.
#[test]
fn test_a_skill_package_lists_its_files_and_its_meta_declares_the_executable() {
    let mut tree = code_quality();
    let bundle = read(&tree);
    let skill = &bundle.skills["code-reviewer"];
    let paths: Vec<&str> = skill.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            ".meta.yaml",
            "SKILL.md",
            "references/checklist.md",
            "scripts/run.sh"
        ]
    );
    assert_eq!(skill.notes, "Wraps the house review checklist.");
    assert_eq!(skill.tags, ["review"]);
    assert!(
        skill.exports.contains_key("claude-code") && skill.exports.contains_key("other-engine")
    );
    let executable: Vec<&str> = skill
        .files
        .iter()
        .filter(|f| f.executable)
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(
        executable,
        ["scripts/run.sh"],
        "the declaration is the source of truth"
    );

    // Editing ONLY the metadata, dropping the declaration, drops the mode.
    tree.insert(
        "skills/code-reviewer/.meta.yaml".to_string(),
        b"tags:\n  - review\nnotes: Wraps the house review checklist.\n".to_vec(),
    );
    let bundle = read(&tree);
    assert!(bundle.skills["code-reviewer"]
        .files
        .iter()
        .all(|f| !f.executable));
}

/// Hooks decode their tool, kind, command, timeout and prompt, and two hooks in one event
/// keep their own identity by name.
#[test]
fn test_hooks_decode_their_fields_and_have_name_identity() {
    let bundle = read(&code_quality());
    let by_name = |event: &str, name: &str| {
        bundle
            .hooks
            .iter()
            .find(|h| h.event == event && h.name == name)
            .unwrap_or_else(|| panic!("{event}/{name}"))
    };
    let audit = by_name("pre_tool", "audit");
    assert_eq!(
        (audit.tool.as_str(), audit.kind.as_str()),
        ("file_edit", "command")
    );
    assert_eq!(audit.command, "audit-log record");
    assert!(audit.is_async);
    let guard = by_name("pre_tool", "guard");
    assert_eq!(guard.tool, "shell");
    assert_eq!(guard.timeout, 30);
    let greet = by_name("session_start", "greet");
    assert_eq!(greet.kind, "prompt");
    assert_eq!(greet.prompt, "Load the project context.");
    assert!(greet.pre_tool_fallback);
    assert_eq!(
        bundle.hook_ids(),
        ["pre_tool/0", "pre_tool/1", "session_start/0"]
    );
}

/// Hooks sort by declared order, ties by name, with undeclared ones last in name order.
#[test]
fn test_hooks_sort_by_declared_order_then_name_and_undeclared_last() {
    let tree = files(&[
        ("bundle.yaml", "version: 1.0.0\n"),
        ("hooks/pre_tool/a.yaml", "command: a\n"),
        ("hooks/pre_tool/.a.meta.yaml", "order: 300\n"),
        ("hooks/pre_tool/b.yaml", "command: b\n"),
        ("hooks/pre_tool/.b.meta.yaml", "order: 100\n"),
        ("hooks/pre_tool/c.yaml", "command: c\n"),
        ("hooks/pre_tool/d.yaml", "command: d\n"),
        ("hooks/pre_tool/e.yaml", "command: e\n"),
        ("hooks/pre_tool/.e.meta.yaml", "order: 100\n"),
    ]);
    let bundle = read_tree("x", &tree).unwrap();
    let names: Vec<&str> = bundle.hooks.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(
        names,
        ["b", "e", "a", "c", "d"],
        "declared order first (ties by name), undeclared last in name order"
    );
    assert_eq!(bundle.hooks[0].order, Some(100));
    assert_eq!(bundle.hooks[3].order, None);
}

/// A hook narrows by tool class only, so an engine-native matcher is refused, naming it
/// and the allowed classes.
#[test]
fn test_a_hook_with_an_engine_matcher_is_refused() {
    let tree = files(&[
        ("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n"),
        ("hooks/pre_tool/h.yaml", "matcher: Bash\ncommand: x\n"),
    ]);
    let err = read_tree("badhook", &tree).expect_err("matcher");
    let said = err.english();
    assert!(said.contains("pre_tool/h"), "{said}");
    assert!(
        said.contains("matcher \"Bash\" names an engine's own tools"),
        "{said}"
    );
    assert!(
        said.contains("narrow the hook with `tool:` (one of shell, file_edit, skill)"),
        "{said}"
    );
}

/// A profile item decodes its parents, bundles and fragments with their priorities in
/// order.
#[test]
fn test_a_profile_item_decodes_with_its_priorities() {
    let bundle = read(&code_quality());
    let strict = &bundle.profiles["strict"];
    assert_eq!(strict.description, "Strict review profile");
    assert_eq!(strict.parents, ["base"]);
    let got: Vec<(&str, i64)> = strict
        .fragments
        .iter()
        .map(|f| (f.name.as_str(), f.priority))
        .collect();
    assert_eq!(got, [("solid", 0), ("tricky", 10), ("solid", -5)]);
    assert_eq!(strict.bundles, ["code-quality#fragments/solid"]);
}

/// A malformed directory (a skill with no descriptor, one nested too deep, a foreign
/// extension, a deep MCP file) is never misread as an item and never silently dropped;
/// the error names the file.
#[test]
fn test_a_file_no_kind_claims_fails_loud_naming_it() {
    for (what, path, body) in [
        (
            "skill directory with no descriptor",
            "skills/broken/notes.md",
            "no descriptor here\n",
        ),
        (
            "skill nested a level too deep",
            "skills/nested/inner/SKILL.md",
            "---\nname: inner\n---\nbody\n",
        ),
        (
            "foreign extension in a kind dir",
            "fragments/README.txt",
            "not a fragment\n",
        ),
        (
            "mcp server a level too deep",
            "mcp/subdir/thing.yaml",
            "command: x\n",
        ),
    ] {
        let mut tree = code_quality();
        tree.insert(path.to_string(), body.as_bytes().to_vec());
        let err = read_tree("code-quality", &tree).expect_err(what);
        assert!(
            err.english().contains(path),
            "{what}: the error names the file: {}",
            err.english()
        );
    }
}

/// A metadata sidecar beside a fragment or profile, which keep none, is refused with the
/// reason the name is reserved.
#[test]
fn test_a_sidecar_on_a_kind_that_keeps_none_is_refused() {
    for (what, path, body) in [
        (
            "fragment",
            "fragments/.solid.meta.yaml",
            "tags:\n  - smuggled\n",
        ),
        ("profile", "profiles/.strict.meta.yaml", "owner: nobody\n"),
    ] {
        let mut tree = code_quality();
        tree.insert(path.to_string(), body.as_bytes().to_vec());
        let err = read_tree("code-quality", &tree).expect_err(what);
        let said = err.english();
        assert!(said.contains(path), "{what}: names the sidecar: {said}");
        assert!(
            said.contains("the .<name>.meta.yaml name is reserved for ctxloom metadata"),
            "{what}: states why the file is refused: {said}"
        );
        assert!(!said.to_lowercase().contains("signature"), "{what}: {said}");
    }
}

/// A tree with no envelope has nothing to supply a version and is refused, and one that
/// also declares items inline gives two answers for one item and is refused; an envelope
/// alone is a bundle.
#[test]
fn test_a_tree_without_an_envelope_or_with_inline_items_is_refused() {
    let no_envelope = files(&[("fragments/f.md", "ITEM\n")]);
    let err = read_tree("demo", &no_envelope).expect_err("no envelope");
    assert!(err.english().contains("demo"), "{}", err.english());
    assert!(err.english().contains("bundle.yaml"), "{}", err.english());

    let inline = files(&[
        (
            "bundle.yaml",
            "schema_version: 4\nversion: 1.0.0\nfragments:\n  x:\n    content: INLINE\n",
        ),
        ("fragments/f.md", "ITEM\n"),
    ]);
    let err = read_tree("inline", &inline).expect_err("two answers");
    let said = err.english();
    assert!(said.contains("still declares fragments inline"), "{said}");
    assert!(said.contains("half-migrated"), "{said}");

    let only_envelope = files(&[("bundle.yaml", "schema_version: 4\nversion: 1.0.0\n")]);
    let bundle = read_tree("noitems", &only_envelope).expect("an envelope alone is a bundle");
    assert!(bundle.fragments.is_empty() && bundle.profiles.is_empty());
}

/// A tree reads to the same model whichever envelope generation, 0 to 4, stamps it.
#[test]
fn test_a_tree_reads_the_same_at_every_envelope_generation() {
    let mut models = Vec::new();
    for generation in 0..=4 {
        let envelope = if generation == 0 {
            "version: 1.0.0\ndescription: d\n".to_string()
        } else {
            format!("schema_version: {generation}\nversion: 1.0.0\ndescription: d\n")
        };
        let tree = files(&[
            ("bundle.yaml", &envelope),
            ("fragments/f.md", "---\ntags: [t]\n---\nBODY\n"),
            ("prompts/p.md", "---\ndescription: pd\n---\nPROMPT\n"),
            ("mcp/m.yaml", "command: server\n"),
        ]);
        models.push(
            read_tree("g", &tree)
                .unwrap_or_else(|e| panic!("generation {generation}: {}", e.english())),
        );
    }
    for model in &models[1..] {
        assert_eq!(model, &models[0]);
    }
    assert_eq!(models[0].fragments["f"].body.content.trim(), "BODY");
}

/// An envelope that is newer than this build, has a non-integer stamp, an unknown key, is
/// empty or is not YAML is refused with its own message.
#[test]
fn test_a_malformed_envelope_is_refused_by_name() {
    let tree = |envelope: &str| files(&[("bundle.yaml", envelope), ("fragments/f.md", "ITEM\n")]);
    let said = |envelope: &str| {
        read_tree("b", &tree(envelope))
            .expect_err(envelope)
            .english()
    };

    let newer = said("schema_version: 5\nversion: 1.0.0\n");
    assert!(newer.contains("schema_version 5"), "{newer}");
    assert!(
        newer.contains("written by a newer format than this binary reads"),
        "{newer}"
    );
    assert!(newer.contains("this binary reads up to 4"), "{newer}");

    let not_int = said("schema_version: abc\nversion: 1.0.0\n");
    assert!(
        not_int.contains("format version cannot be read: schema_version is not an integer"),
        "{not_int}"
    );

    let unknown = said("schema_version: 4\nversion: 1.0.0\nbogus: 1\n");
    assert!(
        unknown.contains("unknown key `bogus` on line 3"),
        "{unknown}"
    );
    assert!(
        unknown.contains("(at the top level of the bundle)"),
        "{unknown}"
    );
    assert!(
        unknown.contains("valid keys there: author, commands, description, fragments, hooks"),
        "{unknown}"
    );

    let empty = said("");
    assert!(empty.contains("bundle is empty"), "{empty}");
    assert!(
        empty.contains("0 bytes parsed to a document declaring no version and no items"),
        "{empty}"
    );

    let not_yaml = said("::bad [\n");
    assert!(not_yaml.contains("invalid bundle YAML"), "{not_yaml}");
}

/// A dump prints the envelope first, then every file in path order.
#[test]
fn test_dump_prints_the_envelope_then_every_file_by_path() {
    let tree = files(&[
        ("bundle.yaml", "version: 1.0.0\n"),
        ("fragments/b.md", "B"),
        ("fragments/a.md", "A\n"),
    ]);
    assert_eq!(
        dump(&tree),
        "==> bundle.yaml <==\nversion: 1.0.0\n\n==> fragments/a.md <==\nA\n\n==> fragments/b.md <==\nB\n"
    );
}

fn unclaimed_path(extra: &str) -> String {
    let mut tree = code_quality();
    tree.insert(extra.to_string(), b"x".to_vec());
    match read_tree("code-quality", &tree) {
        Err(BundleError::Unclaimed { path, .. }) => path,
        other => panic!(
            "{extra}: expected an unclaimed file, got {:?}",
            other.map(|_| ())
        ),
    }
}

/// A file no kind claims is refused by its path whatever its shape: nameless or hidden
/// items, packages with no name or file, and nameless hooks.
#[test]
fn test_a_file_no_kind_claims_is_refused_by_its_path() {
    for extra in [
        "fragments/.md",
        "fragments/.hidden.md",
        "skills/.hidden/SKILL.md",
        "skills//x",
        "skills/pkg/",
        "hooks/pre_tool/.yaml",
        "hooks/pre_tool/.hidden.yaml",
    ] {
        assert_eq!(unclaimed_path(extra), extra, "{extra}");
    }
}

/// A blank skill metadata file reads as the empty document: no tags and no executables.
#[test]
fn test_a_blank_skill_meta_is_the_empty_document() {
    let mut tree = code_quality();
    tree.insert(
        "skills/code-reviewer/.meta.yaml".to_string(),
        b" \n\t\n".to_vec(),
    );
    let bundle = read(&tree);
    let skill = &bundle.skills["code-reviewer"];
    assert!(skill.tags.is_empty() && skill.files.iter().all(|f| !f.executable));
}

/// The old metadata layout, a sidecar beside a skill or MCP item, is refused like any
/// unexplained file and never read or moved.
#[test]
fn test_a_sidecar_beside_an_item_refuses_the_bundle_as_any_unexplained_file() {
    let mut tree = code_quality();
    tree.insert(
        "skills/.code-reviewer.meta.yaml".to_string(),
        b"notes: beside the item\n".to_vec(),
    );
    let refused = read_tree("code-quality", &tree).unwrap_err();
    assert_eq!(
        refused,
        BundleError::Unclaimed {
            bundle: "code-quality".to_string(),
            path: "skills/.code-reviewer.meta.yaml".to_string(),
        }
    );
    let mut tree = code_quality();
    tree.insert(
        "mcp/.postgres.meta.yaml".to_string(),
        b"notes: beside the item\n".to_vec(),
    );
    let refused = read_tree("code-quality", &tree).unwrap_err();
    assert_eq!(
        refused,
        BundleError::UnexplainedMeta {
            kind: "mcp".to_string(),
            item: "postgres".to_string(),
            path: "mcp/.postgres.meta.yaml".to_string(),
        }
    );
}

/// A tree item carries the digest of its source and the digest its distilled form
/// records, from which it is judged fresh, stale or none.
#[test]
fn test_a_tree_item_carries_its_source_s_digest_and_the_one_its_distilled_form_records() {
    let raw = "---\ntags: [a]\n---\nlong form\n";
    let bundle = read(&files(&[
        ("bundle.yaml", "version: 1.0.0\n"),
        ("fragments/kept.md", raw),
        (
            "fragments/kept.distilled.md",
            &crate::distill::distilled_file("abc123", "short"),
        ),
        ("prompts/go.md", "a command\n"),
    ]));
    let kept = &bundle.fragments["kept"].body;
    assert_eq!(kept.source_digest, crate::sha256::hex(raw.as_bytes()));
    assert_eq!(kept.distilled_digest, "abc123");
    assert_eq!(kept.distilled.trim(), "short");
    assert_eq!(
        kept.distilled_state(),
        crate::distill::DistilledState::Stale
    );
    let go = &bundle.commands["go"].body;
    assert_eq!(go.source_digest, crate::sha256::hex(b"a command\n"));
    assert_eq!(go.distilled_digest, "");
    assert_eq!(go.distilled_state(), crate::distill::DistilledState::None);
}
