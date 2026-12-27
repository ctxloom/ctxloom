//! What the agent has of the role's guidance, and what it is to be given again. The program's own prompt, which the agent was launched
//! with, is kept by a clear and by a compaction (Claude Code's own word); what a hook gave into the conversation goes with it.
//! [inferred] This is what Claude Code's adapter says; it stands here until the adapter has a place of its own for it.

#[derive(Debug, Default)]
pub(super) struct Had {
    /// The items of the program's own prompt.
    pub launched: Vec<String>,
    /// The items that a hook gave into the conversation.
    pub hooked: Vec<String>,
}

impl Had {
    pub fn launched_with(items: Vec<String>) -> Had {
        Had {
            launched: items,
            hooked: Vec::new(),
        }
    }

    /// What is to be given now, given the items the library has: those that the agent does not have, once for each change; and when
    /// the conversation was cleared or compacted (`lost`), also those that hooks gave and the conversation lost, if the library still has them.
    pub fn due(&mut self, now: &[String], lost: bool) -> Vec<String> {
        let due: Vec<String> = now
            .iter()
            .filter(|item| {
                let held = self.launched.contains(item) || self.hooked.contains(item);
                !held || (lost && self.hooked.contains(item))
            })
            .cloned()
            .collect();
        if lost {
            self.hooked.clear();
        }
        for item in &due {
            if !self.hooked.contains(item) {
                self.hooked.push(item.clone());
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn nothing_changed_is_nothing_to_give() {
        let mut had = Had::launched_with(items(&["be kind", "write tests"]));
        assert!(had
            .due(&items(&["be kind", "write tests"]), false)
            .is_empty());
    }

    #[test]
    fn a_changed_item_is_given_once_and_the_rest_is_not_repeated() {
        let mut had = Had::launched_with(items(&["be kind", "write tests"]));
        let now = items(&["be brief", "write tests"]);
        assert_eq!(had.due(&now, false), ["be brief"]);
        assert!(had.due(&now, false).is_empty(), "once for the change");
    }

    #[test]
    fn a_clear_takes_what_hooks_gave_and_not_the_programs_own_prompt() {
        let mut had = Had::launched_with(items(&["be kind", "write tests"]));
        let now = items(&["be brief", "write tests"]);
        had.due(&now, false);
        assert_eq!(
            had.due(&now, true),
            ["be brief"],
            "given again, and only that"
        );
        assert!(had.due(&now, false).is_empty());
    }

    #[test]
    fn what_the_library_no_longer_has_is_not_given_again_after_a_clear() {
        let mut had = Had::launched_with(items(&["be kind"]));
        had.due(&items(&["be kind", "be brief"]), false);
        assert!(had.due(&items(&["be kind"]), true).is_empty());
    }
}
