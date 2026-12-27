//! Whether a role's own permission settings leave claude's prompts off.

use crate::prompts_off;

/// Only the mode that asks nothing is "off"; every other mode, none at all and settings that do not read, is on.
#[test]
fn only_the_bypass_mode_leaves_the_prompts_off() {
    let mode = |mode: &str| format!(r#"{{"permissions":{{"defaultMode":"{mode}"}}}}"#);
    assert!(prompts_off(Some(&mode("bypassPermissions"))));
    for other in ["default", "acceptEdits", "plan", "dontAsk", "auto"] {
        assert!(!prompts_off(Some(&mode(other))), "{other}");
    }
    assert!(!prompts_off(None));
    assert!(!prompts_off(Some("{}")));
    assert!(!prompts_off(Some(r#"{"permissions":{"allow":["Bash"]}}"#)));
    assert!(!prompts_off(Some("{\"permissions\":")));
}
