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
    /// Parts of items that are being given, in the order they go: `(item, the text of the part, whether it is the item's last)`.
    queue: std::collections::VecDeque<(String, String, bool)>,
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

/// The digest of one item, as a run's record keeps it: FNV-1a over its bytes (64 bits, fixed, the same in every version of every
/// program) and its length in characters. [inferred] No cryptographic strength is needed: the record only tells a changed text from the
/// one that was given, and no outside library is added for it.
pub(super) fn digest(item: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in item.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("fnv1a64:{hash:016x}:{}", item.chars().count())
}

impl Had {
    /// What the agent's conversation holds from hooks, as an earlier run of it recorded (`recorded`, by digest): the items of the library
    /// that are among them are not given again, those that changed since are due, once for that change.
    pub fn after_earlier_runs(mut self, now: &[String], recorded: &[String]) -> Had {
        for item in now {
            if !self.launched.contains(item)
                && !self.hooked.contains(item)
                && recorded.contains(&digest(item))
            {
                self.hooked.push(item.clone());
            }
        }
        self
    }

    /// The digests of what hooks gave and the conversation holds: what a run records of it.
    pub fn held_digests(&self) -> Vec<String> {
        self.hooked.iter().map(|item| digest(item)).collect()
    }

    pub fn launched_with(items: Vec<String>) -> Had {
        Had {
            launched: items,
            hooked: Vec::new(),
            queue: std::collections::VecDeque::new(),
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
    /// What one hook gives now, within `limit` characters: items that are due, whole, as many as fit. An item that is larger than the
    /// room of one answer is given in parts that say so ("part 1 of 3"), one or more to a hook, until all of it is given: nothing is cut
    /// away. What does not fit is due at the next hook, and a line says that more follows. An item counts as given when its last part
    /// is.
    pub fn give(&mut self, now: &[String], lost: bool, limit: usize) -> Option<String> {
        if lost {
            self.queue.clear();
        }
        let room = limit.saturating_sub(NOTE_ROOM);
        for item in self.due_unmarked(now, lost) {
            self.queue_up(item, room);
        }
        // What the library no longer has is not given.
        self.queue.retain(|(item, _, _)| now.contains(item));
        let (mut text, mut used, mut first) = (String::new(), 0, true);
        while let Some((item, piece, last)) = self.queue.front() {
            let size = piece.chars().count() + 2;
            if used + size > room && !first {
                break;
            }
            if !first {
                text.push_str("\n\n");
            }
            text.push_str(piece);
            used += size;
            first = false;
            if *last {
                self.hooked.push(item.clone());
            }
            self.queue.pop_front();
        }
        if first {
            return None;
        }
        if !self.queue.is_empty() {
            text.push_str("\n[ctxloom: more guidance follows in the next message]");
        }
        Some(text)
    }

    /// Puts `item` in the queue, whole when it fits one answer, else in marked parts.
    fn queue_up(&mut self, item: String, room: usize) {
        if self.queue.iter().any(|(queued, _, _)| *queued == item) {
            return;
        }
        let chars: Vec<char> = item.chars().collect();
        if chars.len() < room {
            self.queue.push_back((item, chars.iter().collect(), true));
            return;
        }
        // The mark of a part is "[ctxloom: part N of M of a guidance item]\n" (under 50 characters, with the two digits of N and M).
        let per = room.saturating_sub(60).max(1);
        let parts = chars.chunks(per).count();
        for (n, part) in chars.chunks(per).enumerate() {
            let mark = format!("[ctxloom: part {} of {parts} of a guidance item]\n", n + 1);
            let text: String = std::iter::once(mark.as_str())
                .chain(std::iter::once(part.iter().collect::<String>().as_str()))
                .collect();
            self.queue.push_back((item.clone(), text, n + 1 == parts));
        }
    }

    /// As [`Had::due`], without marking what is due as given: the caller marks what it gave.
    fn due_unmarked(&mut self, now: &[String], lost: bool) -> Vec<String> {
        if lost {
            self.hooked.clear();
        }
        now.iter()
            .filter(|item| {
                !self.launched.contains(item)
                    && !self.hooked.contains(item)
                    && !self.queue.iter().any(|(queued, _, _)| queued == *item)
            })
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
            first.contains("more guidance follows in the next message"),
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
    fn an_item_larger_than_a_hook_may_carry_is_given_in_marked_parts_until_all_is_given() {
        let item: String = (0..30_000)
            .map(|i| char::from(b'a' + u8::try_from(i % 26).unwrap()))
            .collect();
        let now = vec![item.clone()];
        let mut had = Had::launched_with(Vec::new());
        let mut texts = Vec::new();
        while let Some(text) = had.give(&now, false, HOOK_LIMIT) {
            assert!(
                text.chars().count() <= HOOK_LIMIT,
                "{}",
                text.chars().count()
            );
            texts.push(text);
            assert!(texts.len() < 10, "it ends");
        }
        assert_eq!(texts.len(), 4, "30,000 characters in parts of under 10,000");
        for (n, text) in texts.iter().enumerate() {
            assert!(
                text.starts_with(&format!(
                    "[ctxloom: part {} of 4 of a guidance item]\n",
                    n + 1
                )),
                "{}",
                &text[..60]
            );
        }
        let body: String = texts
            .iter()
            .map(|t| {
                t.split_once("]\n")
                    .unwrap()
                    .1
                    .split("\n[ctxloom: more")
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(body, item, "nothing is cut away");
    }

    #[test]
    fn what_was_not_given_when_a_run_ends_is_due_again_in_the_next() {
        let item = "q".repeat(25_000);
        let now = vec![item];
        let mut had = Had::launched_with(Vec::new());
        assert!(had.give(&now, false, HOOK_LIMIT).is_some());
        // The run ends between the parts: the next run's state is made anew, and holds nothing of what was given.
        let mut next = Had::launched_with(Vec::new());
        let again = next.give(&now, false, HOOK_LIMIT).expect("due again");
        assert!(
            again.starts_with("[ctxloom: part 1 of 3"),
            "{}",
            &again[..40]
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

#[cfg(test)]
mod digest_tests {
    use super::*;

    fn items(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| (*s).to_owned()).collect()
    }

    /// The digest is a fixed function: a record written by one program is read by another.
    #[test]
    fn a_digest_is_fixed_and_tells_a_changed_text() {
        assert_eq!(digest(""), "fnv1a64:cbf29ce484222325:0");
        assert_eq!(digest("be kind"), digest("be kind"));
        assert_ne!(digest("be kind"), digest("be brief"));
    }

    /// RUN-FEED-011: once for that change, over runs. The guidance a hook gave in a run is not given again in the next run of the same
    /// conversation, and what changed after is.
    #[test]
    fn what_an_earlier_run_gave_is_not_given_again_and_what_changed_since_is() {
        let now = items(&["be brief", "write tests"]);
        let mut first = Had::launched_with(Vec::new());
        assert!(first.give(&now, false, HOOK_LIMIT).is_some());
        let recorded = first.held_digests();
        // The next run of the conversation reads what was recorded.
        let mut next = Had::launched_with(Vec::new()).after_earlier_runs(&now, &recorded);
        assert_eq!(next.give(&now, false, HOOK_LIMIT), None, "given in full");
        // The library changes one item: only that one is due.
        let changed = items(&["be brief", "write more tests"]);
        let mut later = Had::launched_with(Vec::new()).after_earlier_runs(&changed, &recorded);
        let text = later.give(&changed, false, HOOK_LIMIT).expect("due");
        assert!(text.contains("write more tests") && !text.contains("be brief"));
    }

    /// A clear or a compaction forgets what hooks gave: what is held is empty, and the next run gives it all again.
    #[test]
    fn a_clear_forgets_what_hooks_gave() {
        let now = items(&["be brief"]);
        let mut had = Had::launched_with(Vec::new());
        had.give(&now, false, HOOK_LIMIT);
        assert_eq!(had.held_digests().len(), 1);
        // Lost, and the library has nothing: what is held is empty.
        had.give(&[], true, HOOK_LIMIT);
        assert!(had.held_digests().is_empty());
    }
}
