//! Owner rulings 110, 111, narrowed by 117 and 123: ctxloom's one built-in
//! bundle holds its operational prompts, compiled in.

use super::*;

// Ruling 117: one bundle, ctxloom's own, and none of ctxloom-default's.
#[test]
fn test_the_one_built_in_bundle_is_ctxloom_s_operational_prompts() {
    assert_eq!(names(), [BUNDLE]);
    assert_eq!(BUNDLE, "ctxloom");
    assert_eq!(ORIGIN, "ctxloom/builtin");
    assert_eq!(SETUP_INTERVIEW_NAME, "setup-interview");
    assert_eq!(DISTILL_NAME, "distill");
    for gone in ["ai-developer", "ai-coding-general", "testing", "git"] {
        assert!(files(gone).is_none(), "{gone} is no longer built in");
    }
    assert_eq!(
        files(BUNDLE).expect("built in").keys().collect::<Vec<_>>(),
        [
            "bundle.yaml",
            "fragments/delegate-to-children.md",
            "prompts/distill.md",
            "prompts/setup-interview.md"
        ]
    );
}

// Ruling 117: it is NOT generally injected. It ships no profile (so nothing
// inherits one of its) and no tag (so no tag selection reaches it); its one
// fragment has no premise, so no premise index offers it. Only the activity
// that names one of its prompts, or a profile that includes the fragment by
// name, gets it.
#[test]
fn test_the_built_in_bundle_offers_itself_to_no_session() {
    let read = entries(&|_| false);
    assert_eq!(read.len(), 1);
    let bundle = &read[0].bundle;
    assert!(bundle.profiles.is_empty());
    assert_eq!(bundle.fragments.keys().collect::<Vec<_>>(), [DELEGATE_NAME]);
    assert!(bundle.fragments[DELEGATE_NAME].body.tags.is_empty());
    assert!(bundle.skills.is_empty());
    assert!(bundle.mcp.is_empty());
    assert!(bundle.hooks.is_empty());
    assert!(bundle.tags.is_empty());
    assert_eq!(
        bundle.commands.keys().collect::<Vec<_>>(),
        ["distill", "setup-interview"]
    );
    for command in bundle.commands.values() {
        assert!(command.body.tags.is_empty());
    }
    assert_eq!(read[0].manifest_path, "<built-in>/ctxloom/bundle.yaml");
}

// The prompts the activities use are the bundle's, as they are read from it.
#[test]
fn test_the_prompts_are_the_bundle_s_items_as_read() {
    let read = entries(&|_| false);
    let commands = &read[0].bundle.commands;
    assert_eq!(commands[SETUP_INTERVIEW_NAME].body.content, SETUP_INTERVIEW);
    assert_eq!(commands[DISTILL_NAME].body.content, DISTILL_PROMPT);
    // The file is Go's, its front matter dropped: it opens with the blank
    // line that followed it.
    assert!(SETUP_INTERVIEW
        .starts_with("\nWelcome to ctxloom! You are running the ctxloom **setup interview**"));
}

// Ruling 123: the distill prompt is the owner's own text (it was
// ctxloom-default's skills/distill.yaml `content`), shipped as ctxloom's:
// no third-party notice beside it.
#[test]
fn test_the_distill_prompt_is_the_owner_s_text() {
    assert!(DISTILL_PROMPT.starts_with(
        "You are a text compression assistant. The user message contains content wrapped in <content_to_compress> tags.\n"
    ));
    assert!(DISTILL_PROMPT.contains(
        "- PRESERVE all mustache template variables exactly as written (e.g., {{variable_name}})"
    ));
    assert!(DISTILL_PROMPT.ends_with(
        "Start directly with the compressed content. First character of output should be from the actual content.\n"
    ));
    assert!(!DISTILL_PROMPT.contains("    "), "its yaml indent is gone");
}

// Ruling 119: the interview no longer says ctxloom-default ships the
// agent-roles fragments, and still offers an equivalent.
#[test]
fn test_the_interview_claims_no_content_that_does_not_ship() {
    let words = SETUP_INTERVIEW
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(!words.contains("ctxloom-default ships"));
    assert!(words.contains(
        "(a remote's, such as `agent-roles#fragments/developer-escalation`, or author an equivalent)"
    ));
    assert!(words.contains(
        "a finder fragment (a remote's, such as `agent-roles#fragments/finder`, or an equivalent)"
    ));
}

// A project bundle of the same name overrides it: the built-in one is not
// read at all.
#[test]
fn test_a_name_the_project_has_leaves_the_built_in_bundle_out() {
    assert!(entries(&|name| name == BUNDLE).is_empty());
    assert_eq!(entries(&|name| name == "other").len(), 1);
}

#[test]
fn test_no_other_name_has_files() {
    assert!(files("project").is_none());
}

// The delegation fragment is `ctxloom#fragments/delegate-to-children`, read
// through the catalog like any bundle's, and the interview attaches it to the
// orchestrator profile it creates.
#[test]
fn test_the_delegation_fragment_is_the_bundle_s_and_the_interview_attaches_it() {
    let read = entries(&|_| false);
    let fragment = &read[0].bundle.fragments[DELEGATE_NAME];
    assert_eq!(fragment.body.content, DELEGATE_FRAGMENT);
    assert!(DELEGATE_FRAGMENT.contains("`child_launch`"));
    assert!(SETUP_INTERVIEW.contains("ctxloom#fragments/delegate-to-children"));
}

// The interview and the fragment name only delegation tools the MCP server
// offers: the retired `agent_run` and `agent_report` are gone.
#[test]
fn test_the_interview_and_fragment_name_no_retired_delegation_tool() {
    for text in [SETUP_INTERVIEW, DELEGATE_FRAGMENT] {
        assert!(!text.contains("agent_run"));
        assert!(!text.contains("agent_report"));
    }
}

// A model that runs `ctxloom init` has no terminal to be asked at, so the
// prompt tells it to ask the person which bundle repositories to add and to
// pass each as --remote; ctxloom-default is already added unless
// --bare says otherwise.
#[test]
fn test_the_interview_tells_the_llm_to_ask_which_repos_to_add_and_pass_them_as_remote() {
    let words = SETUP_INTERVIEW
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(words.contains("ask the user which additional bundle repositories to add"));
    assert!(words.contains("--remote <owner/repo or URL>"));
    assert!(words.contains("--runtime <host|container-rootless|container-rootful>"));
    assert!(words.contains("--bare"));
}

// ctxloom picks no model; the prompt has the LLM research the engine's CURRENT
// models on the live web, never from its training data, suggest a cheap model
// for finder and triage and a strong one for developer and reviewers, and
// apply them only with the user's agreement.
#[test]
fn test_the_interview_has_the_llm_research_current_models_on_the_web_and_suggest_per_agent() {
    let words = SETUP_INTERVIEW
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(words.contains("live web search"));
    assert!(words.contains("Do not answer from your training data"));
    assert!(words.contains("**cheap and fast** for `finder`, `triage` and `distiller`"));
    assert!(words.contains("**strong** for `developer` and the `reviewer-*` agents"));
    assert!(words.contains("Apply only what the user agrees to"));
    assert!(words.contains("ctxloom agent edit <name> --model <model>"));
}

// Init made the agents, so the prompt asks nothing it already knows: the
// runtime is asked only when there are no agents, and written on every one.
#[test]
fn test_the_interview_asks_where_agents_run_only_when_init_made_none() {
    let words = SETUP_INTERVIEW
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(words.contains("**If there are no agents**"));
    assert!(words.contains("If there are agents, do not ask this at all."));
    assert!(words.contains("Pass `--runtime` on every agent"));
}

// The default profile inherits ctxloom-default's general bundles, so the
// prompt says so, and says how to fetch them when the clone failed.
#[test]
fn test_the_interview_says_the_default_profile_includes_the_general_bundles_and_how_to_fetch_them()
{
    let words = SETUP_INTERVIEW
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(words.contains("`ctxloom-default/conduct`"));
    assert!(words.contains("`ctxloom deps pull`"));
}

// The titler's infrastructure map: both functions are offered, not assumed,
// and a function with no key is off.
#[test]
fn test_the_interview_offers_titling_and_distilling_agents_by_name() {
    let words = SETUP_INTERVIEW
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    assert!(words.contains("infrastructure: {titling: <agent>, distilling: <agent>}"));
    assert!(words.contains("infrastructure.distilling: distiller"));
    assert!(words.contains("A function with no key is OFF"));
    assert!(words.contains("`infrastructure-titling-off`"));
    assert!(words.contains("opencode on Ollama"));
}
