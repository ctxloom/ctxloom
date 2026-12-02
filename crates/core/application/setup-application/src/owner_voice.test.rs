use super::*;

// D24: the owner's text, pinned byte for byte. Only an owner ruling changes
// it; a change re-pins the lengths and hashes below.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
fn test_the_isolation_fragment_is_the_owners_text_unedited() {
    assert_eq!(ISOLATION_AXES.len(), 1961);
    assert_eq!(ISOLATION_AXES_DISTILLED.len(), 1764);
    assert_eq!(fnv(ISOLATION_AXES), PINNED_FULL);
    assert_eq!(fnv(ISOLATION_AXES_DISTILLED), PINNED_DISTILLED);
    for text in [ISOLATION_AXES, ISOLATION_AXES_DISTILLED] {
        assert!(text.starts_with("## Isolation: specify both axes\n"));
        assert!(text.ends_with("requested.\n"));
    }
}

// Nothing enforces a container runtime: the launcher starts every runner on
// the host. Both texts say so, as the CLI's container guidance does, and claim
// no refusal, no exit and no `--degraded` behaviour for it.
#[test]
fn test_the_isolation_fragment_says_a_container_agent_runs_on_the_host() {
    for text in [ISOLATION_AXES, ISOLATION_AXES_DISTILLED] {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("Container runtimes are not enforced yet"),
            "{text}"
        );
        assert!(flat.contains("runs on the host, unsandboxed"), "{text}");
        for false_claim in [
            "exit 49",
            "`--degraded` included",
            "never substituted",
            "never the HOST",
            "never to the HOST",
        ] {
            assert!(!flat.contains(false_claim), "{false_claim}: {text}");
        }
    }
}

// An agent name that resolves to no defined agent is refused by the launcher
// (`Launcher::binding`, `AppError::LaunchNoAgent`); only `--degraded` runs
// without one, and only where the undefined name is the default agent.
#[test]
fn test_the_isolation_fragment_says_an_unknown_agent_is_refused() {
    for text in [ISOLATION_AXES, ISOLATION_AXES_DISTILLED] {
        let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("is refused (`library-application-launch-no-agent`)"),
            "{text}"
        );
        assert!(
            flat.contains("Only `--degraded` lets a run whose undefined name is the configured default agent go ahead"),
            "{text}"
        );
        for false_claim in ["silently degrades", "stderr warning"] {
            assert!(!flat.contains(false_claim), "{false_claim}: {text}");
        }
    }
}

#[test]
fn test_the_fragment_follows_the_context_after_a_rule_and_stands_alone_in_an_empty_one() {
    let joined = with_own_fragment("CONTEXT", true);
    assert!(joined.starts_with("CONTEXT\n\n---\n\n## Isolation"));
    assert!(joined.ends_with(ISOLATION_AXES_DISTILLED));
    assert_eq!(with_own_fragment("  \n", false), ISOLATION_AXES);
    assert!(with_own_fragment("c", false).ends_with(ISOLATION_AXES));
}

const PINNED_FULL: u64 = 7873377067169872344;
const PINNED_DISTILLED: u64 = 5688675284392899716;
