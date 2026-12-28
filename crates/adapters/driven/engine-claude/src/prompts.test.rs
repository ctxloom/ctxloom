//! Whether a role's own permission settings leave claude's prompts off.

use crate::prompts_off;

/// The settings are the permissions document itself, which the launch writes as the `permissions` of claude's settings file: the
/// mode is its `defaultMode`. Only the modes that ask nothing are "off"; every other mode, none at all and settings that do not
/// read, are on.
#[test]
fn the_modes_that_ask_nothing_leave_the_prompts_off() {
    let mode = |mode: &str| format!(r#"{{"defaultMode":"{mode}"}}"#);
    for off in ["bypassPermissions", "auto"] {
        assert!(prompts_off(Some(&mode(off))), "{off}");
    }
    for other in ["default", "manual", "acceptEdits", "plan", "dontAsk"] {
        assert!(!prompts_off(Some(&mode(other))), "{other}");
    }
    assert!(!prompts_off(None));
    assert!(!prompts_off(Some("{}")));
    assert!(!prompts_off(Some(r#"{"allow":["Bash"]}"#)));
    assert!(!prompts_off(Some("{\"defaultMode\":")));
}

/// A `permissions` inside the document is a key of claude's own that has no effect there: it is no mode, and the role file
/// that holds it is refused by the role's reader, which names the right shape.
#[test]
fn a_mode_inside_a_permissions_key_is_no_mode() {
    assert!(!prompts_off(Some(
        r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#
    )));
}
