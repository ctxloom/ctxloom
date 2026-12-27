//! What the agent has of the role's guidance, and what it is to be given again. The program's own prompt, which the agent was launched
//! with, is kept by a clear and by a compaction (Claude Code's own word); what a hook gave into the conversation goes with it.
//! [inferred] This is what Claude Code's adapter says; it stands here until the adapter has a place of its own for it.
//!
//! Measured, Claude Code 2.1.358 on Linux, Haiku (claude-haiku-5-5), no tools (`--tools ""`), a file of rules that each have a code word,
//! given as ctxloom gives guidance (`--append-system-prompt-file FILE`); the agent was asked for rules by word, with no tool and no file:
//! - terminal, 15,512 and 49,455 characters: after `/compact` and after `/clear` the agent quoted rules 7, 23 and 58 word for word. The
//!   conversation's file does not hold the system prompt as a message, but as the attachment `prompt_snapshot` (the whole prompt with
//!   the file's text); a compaction writes a new one after its boundary, and its summary held no rule.
//! - pipes, as a child is driven (49,467 characters): `/compact` as a message is taken (`compact_boundary`, trigger `manual`); the
//!   rule was quoted afterwards. An AUTOMATIC compaction (forced with `CLAUDE_CODE_AUTO_COMPACT_WINDOW=30000` and
//!   `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE=10`; trigger `auto`, seven times) left it the same.
//! - `--resume` with the file CHANGED (rule 7's code word): the agent had the OLD text and held no other version; the new word is in no
//!   line of the file, the old one is in the snapshots. A resumed conversation keeps the text it began with.
//!
//! So the file's guidance persists through compaction, clear and resume; what a changed library says reaches a resumed conversation
//! only through a hook, and what is known to be held is what the conversation's own snapshot contains ([`held_in`]).

#[derive(Debug, Default)]
pub(super) struct Had {
    /// The items of the program's own prompt.
    pub launched: Vec<String>,
    /// The items that a hook gave into the conversation.
    pub hooked: Vec<String>,
}

/// The items that the system prompt of a conversation that is resumed holds: Claude Code keeps the text the conversation began with,
/// whatever the file says now (measured, 2.1.358), so what the library changed since is not in it and is due.
pub(super) fn held_in(prompt: &str, items: &[String]) -> Vec<String> {
    items
        .iter()
        .filter(|item| prompt.contains(item.as_str()))
        .cloned()
        .collect()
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
    #[cfg(test)]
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

/// How much one hook may add to the conversation: Claude Code cuts the `additionalContext` of one hook at this many characters.
pub(super) const HOOK_LIMIT: usize = 10_000;

/// The room kept for the lines that say what was cut or what follows.
const NOTE_ROOM: usize = 200;

impl Had {
    /// What one hook gives now: the items that are due, whole, as many as fit within `limit` characters, and a line that says what
    /// follows or what was cut. An item that does not fit is not marked as given: it is due again at the next hook. An item that is
    /// larger than all the room is cut at the room, said so, and counts as given (it can never be given whole).
    pub fn give(&mut self, now: &[String], lost: bool, limit: usize) -> Option<String> {
        let due = self.due_unmarked(now, lost);
        if due.is_empty() {
            return None;
        }
        let room = limit.saturating_sub(NOTE_ROOM);
        let (mut text, mut used, mut given) = (String::new(), 0, 0);
        let mut cut_note = String::new();
        for item in &due {
            let size = item.chars().count() + 2;
            if used + size > room {
                if given == 0 {
                    let kept: String = item.chars().take(room).collect();
                    cut_note = format!(
                        "\n[ctxloom: this guidance item is {} characters long and was cut after {}]",
                        item.chars().count(),
                        room
                    );
                    text.push_str(&kept);
                    self.hooked.push(item.clone());
                    given = 1;
                }
                break;
            }
            if given > 0 {
                text.push_str("\n\n");
            }
            text.push_str(item);
            used += size;
            self.hooked.push(item.clone());
            given += 1;
        }
        let rest = due.len() - given;
        if rest > 0 {
            cut_note.push_str(&format!(
                "\n[ctxloom: {rest} more guidance item(s) did not fit in this message and follow in the next]"
            ));
        }
        text.push_str(&cut_note);
        Some(text)
    }

    /// As [`Had::due`], without marking what is due as given: the caller marks what it gave.
    fn due_unmarked(&mut self, now: &[String], lost: bool) -> Vec<String> {
        if lost {
            self.hooked.clear();
        }
        now.iter()
            .filter(|item| !self.launched.contains(item) && !self.hooked.contains(item))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resumed_conversation_holds_the_text_it_began_with_and_the_changed_item_is_due() {
        let now = items(&["be brief", "write tests"]);
        let held = held_in("You are an agent.\nbe kind\n\nwrite tests", &now);
        assert_eq!(held, ["write tests"]);
        let mut had = Had::launched_with(held);
        assert_eq!(
            had.give(&now, false, HOOK_LIMIT).as_deref(),
            Some("be brief")
        );
    }

    #[test]
    fn guidance_that_does_not_fit_one_hook_goes_in_several_and_says_so() {
        let item = |n: usize| format!("{n}:{}", "w".repeat(3_998));
        let now: Vec<String> = (1..=7).map(item).collect();
        let mut had = Had::launched_with(Vec::new());
        let first = had.give(&now, false, HOOK_LIMIT).expect("something is due");
        assert!(
            first.chars().count() <= HOOK_LIMIT,
            "{}",
            first.chars().count()
        );
        assert!(
            first.contains("more guidance item(s) did not fit"),
            "{first}"
        );
        assert!(first.contains("1:") && first.contains("2:") && !first.contains("\n\n3:"));
        let second = had.give(&now, false, HOOK_LIMIT).expect("the rest is due");
        assert!(second.chars().count() <= HOOK_LIMIT);
        assert!(second.contains("3:") && !second.contains("1:www"));
        let mut texts = vec![first, second];
        while let Some(more) = had.give(&now, false, HOOK_LIMIT) {
            texts.push(more);
        }
        for n in 1..=7 {
            assert_eq!(
                texts
                    .iter()
                    .filter(|t| t.contains(&format!("{n}:www")))
                    .count(),
                1,
                "item {n} is given once"
            );
        }
    }

    #[test]
    fn an_item_larger_than_a_hook_may_carry_is_cut_and_says_what_was_cut() {
        let now = vec!["z".repeat(30_000)];
        let mut had = Had::launched_with(Vec::new());
        let text = had.give(&now, false, HOOK_LIMIT).expect("due");
        assert!(text.chars().count() <= HOOK_LIMIT);
        assert!(
            text.contains("30000 characters long and was cut"),
            "{}",
            &text[text.len() - 120..]
        );
        assert!(
            had.give(&now, false, HOOK_LIMIT).is_none(),
            "it can never be given whole"
        );
    }

    #[test]
    fn after_a_clear_what_hooks_gave_is_given_again_within_the_limit() {
        let now = vec!["a".repeat(6_000), "b".repeat(6_000)];
        let mut had = Had::launched_with(Vec::new());
        assert!(had.give(&now, false, HOOK_LIMIT).is_some());
        assert!(had.give(&now, false, HOOK_LIMIT).is_some());
        assert!(had.give(&now, false, HOOK_LIMIT).is_none());
        let again = had.give(&now, true, HOOK_LIMIT).expect("lost, so due");
        assert!(again.chars().count() <= HOOK_LIMIT);
    }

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
