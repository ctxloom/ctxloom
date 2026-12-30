use std::collections::BTreeMap;

use super::*;

#[derive(Default)]
struct Fake {
    env: BTreeMap<&'static str, &'static str>,
    dotenv: BTreeMap<&'static str, &'static str>,
    files: BTreeMap<&'static str, &'static str>,
}

impl Lookup for Fake {
    fn env(&self, name: &str) -> Option<String> {
        self.env.get(name).map(|v| v.to_string())
    }
    fn dotenv(&self, name: &str) -> Option<String> {
        self.dotenv.get(name).map(|v| v.to_string())
    }
    fn file(&self, path: &str) -> Option<String> {
        self.files.get(path).map(|v| v.to_string())
    }
    fn ctxloom(&self, value: Ctx) -> Option<String> {
        (value == Ctx::UserHome).then(|| "/home/a".to_string())
    }
}

fn resolved(text: &str, world: &Fake) -> Result<String, Unset> {
    Template::parse(text).unwrap().resolve(world)
}

#[test]
fn test_a_literal_resolves_to_itself_and_says_literal() {
    let t = Template::parse("strict").unwrap();
    assert!(t.is_literal());
    assert_eq!(t.from(), "literal");
    assert_eq!(t.literal_text().as_deref(), Some("strict"));
    assert_eq!(t.resolve(&Fake::default()).unwrap(), "strict");
}

#[test]
fn test_two_dollars_are_one_and_a_lone_dollar_is_literal() {
    assert_eq!(resolved("a$$b", &Fake::default()).unwrap(), "a$b");
    assert_eq!(resolved("cost $5", &Fake::default()).unwrap(), "cost $5");
    assert_eq!(resolved("$", &Fake::default()).unwrap(), "$");
}

#[test]
fn test_env_reads_the_real_environment_then_the_dotenv() {
    let mut w = Fake::default();
    w.dotenv.insert("K", "from-file");
    assert_eq!(resolved("${env:K}", &w).unwrap(), "from-file");
    w.env.insert("K", "real");
    assert_eq!(resolved("${env:K}", &w).unwrap(), "real");
    // dotenv reads the file alone, even where the environment sets the name.
    assert_eq!(resolved("${dotenv:K}", &w).unwrap(), "from-file");
}

#[test]
fn test_an_empty_value_is_unset_and_a_default_stands_in() {
    let mut w = Fake::default();
    w.env.insert("K", "");
    assert_eq!(
        resolved("${env:K}", &w),
        Err(Unset {
            namespace: "env",
            name: "K".to_string()
        })
    );
    assert_eq!(resolved("${env:K:-eu}", &w).unwrap(), "eu");
    assert_eq!(resolved("${env:NOPE:-}", &w).unwrap(), "");
}

#[test]
fn test_a_composed_value_names_the_first_reference_unset() {
    let mut w = Fake::default();
    w.env.insert("HOST", "h");
    assert_eq!(
        resolved("http://${env:HOST}:80", &w).unwrap(),
        "http://h:80"
    );
    let unset = resolved("${env:HOST}-${dotenv:GONE}", &w).unwrap_err();
    assert_eq!((unset.namespace, unset.name.as_str()), ("dotenv", "GONE"));
}

#[test]
fn test_a_ctxloom_value_resolves_and_unprovided_is_unset() {
    let w = Fake::default();
    assert_eq!(
        resolved("${ctxloom:user_home}/.x", &w).unwrap(),
        "/home/a/.x"
    );
    let unset = resolved("${ctxloom:project_root}", &w).unwrap_err();
    assert_eq!(unset.namespace, "ctxloom");
}

#[test]
fn test_a_resolved_value_is_never_scanned_again() {
    let mut w = Fake::default();
    w.env.insert("K", "${env:OTHER}");
    w.env.insert("OTHER", "x");
    assert_eq!(resolved("${env:K}", &w).unwrap(), "${env:OTHER}");
}

#[test]
fn test_what_does_not_parse_is_refused_by_word() {
    let p = |t: &str| Template::parse(t).unwrap_err();
    assert_eq!(p("${env:K"), TemplateError::Unclosed);
    assert_eq!(p("${K}"), TemplateError::NoNamespace);
    assert_eq!(
        p("${shell:K}"),
        TemplateError::UnknownNamespace("shell".into())
    );
    assert_eq!(
        p("${ctxloom:nope}"),
        TemplateError::UnknownCtxloom("nope".into())
    );
    assert_eq!(p("${env:a b}"), TemplateError::BadName("a b".into()));
    assert_eq!(p("${env:}"), TemplateError::BadName(String::new()));
    assert_eq!(
        p("${ctxloom:user_home:-x}"),
        TemplateError::CtxloomDefault("user_home".into())
    );
    assert!(p("${ctxloom:nope}").to_string().contains("nope"));
}

#[test]
fn test_every_ctxloom_value_parses_by_its_name() {
    for ctx in Ctx::ALL {
        let t = Template::parse(&format!("${{ctxloom:{}}}", ctx.name())).unwrap();
        assert_eq!(t.from(), format!("ctxloom:{}", ctx.name()));
    }
}

#[test]
fn test_from_names_where_a_value_comes_from_never_a_value() {
    assert_eq!(
        Template::parse("${env:MY_KEY}").unwrap().from(),
        "env:MY_KEY"
    );
    assert_eq!(
        Template::parse("${env:A}${env:B}").unwrap().from(),
        "env:A,B"
    );
    assert_eq!(
        Template::parse("${env:A}-${env:A}").unwrap().from(),
        "env:A"
    );
    assert_eq!(Template::parse("${dotenv:K}").unwrap().from(), "dotenv:K");
    assert_eq!(
        Template::parse("${env:A}${dotenv:B}").unwrap().from(),
        "env:A dotenv:B"
    );
}

#[test]
fn test_debug_shows_names_and_withholds_a_literal() {
    let t = Template::parse("fixture-secret-literal${env:K}").unwrap();
    let shown = format!("{t:?}");
    assert!(
        shown.contains("${env:K}") && shown.contains("literal"),
        "{shown}"
    );
    assert!(!shown.contains("sk-secret"), "{shown}");
    let entry = Entry {
        variable: "V".into(),
        template: t,
    };
    assert!(!format!("{entry:?}").contains("sk-secret"));
}

#[test]
fn test_caller_names_and_dotenv_reach() {
    let t = Template::parse("${env:A}${dotenv:B}${env:A}${ctxloom:user_home}").unwrap();
    assert_eq!(t.caller_names(), vec!["A"]);
    // a ctxloom value the user's own variable moves reads that variable
    let moved =
        Template::parse("${ctxloom:taskloom_home}${ctxloom:ctxloom_home}${ctxloom:user_home}")
            .unwrap();
    assert_eq!(
        moved.caller_names(),
        vec!["TASKLOOM_HOME", "CTXLOOM_DATA_DIR"]
    );
    assert!(t.reads_dotenv());
    assert!(!Template::parse("${ctxloom:user_home}")
        .unwrap()
        .reads_dotenv());
    assert!(!Template::parse("x").unwrap().reads_dotenv());
    assert!(Template::parse("${env:A}").unwrap().reads_dotenv());
    assert_eq!(
        Template::pass_through("N"),
        Template::parse("${env:N}").unwrap()
    );
    assert_eq!(Template::parse("${env:A}").unwrap().literal_text(), None);
}

#[test]
fn test_variable_names() {
    assert!(is_variable_name("A_1"));
    assert!(is_variable_name("_x"));
    assert!(!is_variable_name("1A"));
    assert!(!is_variable_name(""));
    assert!(!is_variable_name("A-B"));
}

fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn test_the_world_provides_the_users_places_and_the_data_directories() {
    let caller = map(&[("TASKLOOM_HOME", "/data/tl"), ("CTXLOOM_DATA_DIR", "")]);
    let dotenv = map(&[("K", "file")]);
    let world = World {
        caller: &caller,
        dotenv: Some(&dotenv),
        user_home: Some("/home/a/"),
        project_root: Some("/p"),
        session_home: None,
    };
    let got = |ctx| world.ctxloom(ctx);
    assert_eq!(got(Ctx::UserHome).as_deref(), Some("/home/a/"));
    assert_eq!(got(Ctx::ProjectRoot).as_deref(), Some("/p"));
    assert_eq!(got(Ctx::SessionHome), None, "none under session_home: host");
    // the user's own variable moves a data directory; empty is unset
    assert_eq!(got(Ctx::TaskloomHome).as_deref(), Some("/data/tl"));
    assert_eq!(got(Ctx::CtxloomHome).as_deref(), Some("/home/a/.ctxloom"));
    assert_eq!(world.env("TASKLOOM_HOME").as_deref(), Some("/data/tl"));
    assert_eq!(world.dotenv("K").as_deref(), Some("file"));
    assert_eq!(world.dotenv("NOPE"), None);
    // no file read: dotenv answers nothing
    let none = World {
        dotenv: None,
        ..world
    };
    assert_eq!(none.dotenv("K"), None);
    // no home at all: nothing to default under
    let homeless = World {
        user_home: None,
        caller: &BTreeMap::new(),
        ..world
    };
    assert_eq!(homeless.ctxloom(Ctx::TaskloomHome), None);
}

/// Each data directory answers to its own program's variable and to no
/// other: the retired `CTXLOOM_HOME` moves nothing, `CTXLOOM_DATA_DIR` moves
/// ctxloom's alone, and `TASKLOOM_HOME` moves taskloom's alone.
#[test]
fn test_each_data_directory_is_moved_by_its_own_variable_only() {
    let at = |pairs: &[(&str, &str)]| {
        let caller = map(pairs);
        let world = World {
            caller: &caller,
            dotenv: None,
            user_home: Some("/home/a"),
            project_root: None,
            session_home: None,
        };
        (
            world.ctxloom(Ctx::CtxloomHome),
            world.ctxloom(Ctx::TaskloomHome),
        )
    };
    let by = |a: &str, b: &str| (Some(a.to_string()), Some(b.to_string()));
    assert_eq!(
        at(&[("CTXLOOM_DATA_DIR", "/d/cl")]),
        by("/d/cl", "/home/a/.taskloom")
    );
    assert_eq!(
        at(&[("TASKLOOM_HOME", "/d/tl")]),
        by("/home/a/.ctxloom", "/d/tl")
    );
    assert_eq!(
        at(&[("CTXLOOM_HOME", "/retired")]),
        by("/home/a/.ctxloom", "/home/a/.taskloom"),
        "the retired variable is read by nothing"
    );
}

// ---- ${file:PATH}: the whole file is one secret ----

fn with_file(path: &'static str, text: &'static str) -> Fake {
    Fake {
        files: BTreeMap::from([(path, text)]),
        ..Fake::default()
    }
}

#[test]
fn test_a_file_reference_parses_and_names_its_path_in_from() {
    let t = Template::parse("${file:/run/secrets/tok}").unwrap();
    assert_eq!(t.from(), "file:/run/secrets/tok");
    assert_eq!(t.file_paths(), vec!["/run/secrets/tok"]);
    assert!(!t.reads_dotenv());
    assert!(t.caller_names().is_empty());
}

#[test]
fn test_a_file_reference_resolves_to_the_file_with_one_trailing_newline_trimmed() {
    let w = with_file("/s/t", "tok-123\n");
    assert_eq!(resolved("${file:/s/t}", &w).unwrap(), "tok-123");
    let w = with_file("/s/t", "tok-123\r\n");
    assert_eq!(resolved("${file:/s/t}", &w).unwrap(), "tok-123");
    let w = with_file("/s/t", "tok\n\n");
    assert_eq!(resolved("${file:/s/t}", &w).unwrap(), "tok\n");
    let w = with_file("/s/t", "a b\nc");
    assert_eq!(
        resolved("${file:/s/t}", &w).unwrap(),
        "a b\nc",
        "the whole file is one secret"
    );
}

#[test]
fn test_a_file_that_was_not_read_or_holds_nothing_is_unset_naming_its_path() {
    let none = Fake::default();
    assert_eq!(
        resolved("${file:/s/t}", &none).unwrap_err(),
        Unset {
            namespace: "file",
            name: "/s/t".to_string()
        }
    );
    let empty = with_file("/s/t", "\n");
    assert!(resolved("${file:/s/t}", &empty).is_err());
}

#[test]
fn test_a_file_path_is_absolute_or_the_users_home_and_never_relative() {
    assert!(Template::parse("${file:~/secrets/tok}").is_ok());
    assert!(Template::parse("${file:~}").is_err());
    for relative in ["tok", "./tok", "../tok", "~other/tok"] {
        assert_eq!(
            Template::parse(&format!("${{file:{relative}}}")).unwrap_err(),
            TemplateError::FileNotAbsolute(relative.to_string()),
            "{relative}"
        );
    }
    assert_eq!(
        Template::parse("${file:}").unwrap_err(),
        TemplateError::FileNotAbsolute(String::new())
    );
}

#[test]
fn test_a_file_reference_takes_no_default() {
    assert_eq!(
        Template::parse("${file:/s/t:-x}").unwrap_err(),
        TemplateError::FileDefault("/s/t".to_string())
    );
}

#[test]
fn test_a_files_key_is_the_path_after_the_file_prefix() {
    assert_eq!(file_key("/s/t"), "file:/s/t");
}

#[test]
fn test_the_worlds_file_is_the_plans_entry_under_the_files_key() {
    let caller = BTreeMap::new();
    let dotenv = BTreeMap::from([(file_key("/s/t"), "secret\n".to_string())]);
    let world = World {
        caller: &caller,
        dotenv: Some(&dotenv),
        user_home: None,
        project_root: None,
        session_home: None,
    };
    assert_eq!(
        Template::parse("${file:/s/t}")
            .unwrap()
            .resolve(&world)
            .unwrap(),
        "secret"
    );
    assert!(
        !is_variable_name(&file_key("/s/t")),
        "a file's key never collides with a variable"
    );
}

#[test]
fn test_a_templates_debug_names_the_file_never_its_contents() {
    let t = Template::parse("${file:/s/t}").unwrap();
    assert_eq!(format!("{t:?}"), "Template([${file:/s/t}])");
}

#[test]
fn test_only_a_template_that_is_one_file_reference_names_a_sole_file() {
    let sole = |text: &str| {
        Template::parse(text)
            .unwrap()
            .sole_file()
            .map(ToString::to_string)
    };
    assert_eq!(sole("${file:/s/t}"), Some("/s/t".to_string()));
    assert_eq!(sole("${file:~/t}"), Some("~/t".to_string()));
    assert_eq!(sole("Bearer ${file:/s/t}"), None);
    assert_eq!(sole("${file:/s/t}${file:/s/u}"), None);
    assert_eq!(sole("${env:T}"), None);
    assert_eq!(sole("literal"), None);
}

// An entry's line, `VARIABLE=<template>`, as a launch records it and a runner
// is told it, reads back as the entry.
#[test]
fn test_an_entrys_line_reads_back_as_the_entry() {
    let entry = Entry {
        variable: "TOKEN".to_string(),
        template: Template::parse("${env:GH_TOKEN}-x").unwrap(),
    };
    assert_eq!(entry.line(), "TOKEN=${env:GH_TOKEN}-x");
    assert_eq!(Entry::of_line(&entry.line()), Some(entry));
}

// A bare name is the pass-through of that name; a template that does not
// parse is no entry.
#[test]
fn test_a_bare_line_passes_its_name_through_and_a_broken_one_is_none() {
    assert_eq!(Entry::of_line("HOME"), Some(Entry::pass_through("HOME")));
    assert_eq!(Entry::of_line("TOKEN=${env:GH_TOKEN"), None);
}

// ---- taskloom's directory is its own, never ctxloom's ----

#[test]
fn test_taskloom_home_defaults_to_its_own_directory_under_the_users_home() {
    let got = taskloom_home(None, None, Some("/home/a/"));
    assert_eq!(got.path.as_deref(), Some("/home/a/.taskloom"));
    assert_eq!(got.ignored, None);
    assert_eq!(taskloom_home(None, None, None).path, None);
    assert_eq!(
        taskloom_home(Some(""), None, None).path,
        None,
        "empty is unset"
    );
}

#[test]
fn test_taskloom_home_follows_its_own_variable() {
    let got = taskloom_home(Some("/d/tl"), None, Some("/home/a"));
    assert_eq!(got.path.as_deref(), Some("/d/tl"));
    assert_eq!(got.ignored, None);
}

/// Every session of the old ctxloom has `TASKLOOM_HOME=~/.ctxloom`, and a
/// daemon may have been started in one: the value that names ctxloom's own
/// directory counts as not set, and is said.
#[test]
fn test_a_taskloom_home_that_names_ctxlooms_own_directory_counts_as_not_set() {
    let by_default = taskloom_home(Some("/home/a/.ctxloom"), None, Some("/home/a"));
    assert_eq!(by_default.path.as_deref(), Some("/home/a/.taskloom"));
    assert_eq!(by_default.ignored.as_deref(), Some("/home/a/.ctxloom"));
    let trailing = taskloom_home(Some("/home/a/.ctxloom/"), None, Some("/home/a"));
    assert_eq!(trailing.path.as_deref(), Some("/home/a/.taskloom"));
    let moved = taskloom_home(Some("/d/cl"), Some("/d/cl"), Some("/home/a"));
    assert_eq!(moved.path.as_deref(), Some("/home/a/.taskloom"));
    assert_eq!(moved.ignored.as_deref(), Some("/d/cl"));
    let other = taskloom_home(Some("/home/a/.ctxloom"), Some("/d/cl"), Some("/home/a"));
    assert_eq!(
        other.path.as_deref(),
        Some("/home/a/.ctxloom"),
        "ctxloom's own directory is /d/cl here, so this one is taskloom's choice"
    );
    assert_eq!(other.ignored, None);
}

#[test]
fn test_the_world_gives_taskloom_the_new_place_when_the_caller_holds_the_old_one() {
    let caller = map(&[("TASKLOOM_HOME", "/home/a/.ctxloom")]);
    let world = World {
        caller: &caller,
        dotenv: None,
        user_home: Some("/home/a"),
        project_root: None,
        session_home: None,
    };
    assert_eq!(
        world.ctxloom(Ctx::TaskloomHome).as_deref(),
        Some("/home/a/.taskloom")
    );
    assert_eq!(
        world.ctxloom(Ctx::CtxloomHome).as_deref(),
        Some("/home/a/.ctxloom")
    );
}

#[test]
fn test_the_world_names_the_taskloom_home_it_set_aside_and_a_template_that_reads_it() {
    let caller = map(&[("TASKLOOM_HOME", "/home/a/.ctxloom")]);
    let world = World {
        caller: &caller,
        dotenv: None,
        user_home: Some("/home/a"),
        project_root: None,
        session_home: None,
    };
    assert_eq!(
        world.set_aside_data_dir(),
        Some(("TASKLOOM_HOME", "/home/a/.ctxloom".to_string()))
    );
    let mine = map(&[("TASKLOOM_HOME", "/d/tl")]);
    let hers = World {
        caller: &mine,
        ..world
    };
    assert_eq!(hers.set_aside_data_dir(), None);
    assert!(Template::parse("${ctxloom:taskloom_home}")
        .unwrap()
        .reads_data_dir());
    assert!(!Template::parse("${env:TASKLOOM_HOME}")
        .unwrap()
        .reads_data_dir());
}
