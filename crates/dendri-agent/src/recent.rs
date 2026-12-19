/*!
    The last few exchanges of the current conversation, so a follow-up such as
    "now close it" or "send that to Maya" reaches the model with what "it" and
    "that" are. Every provider is called fresh for each request, so this is what
    makes talking back and forth work.

    Only recent turns count: after a quiet spell the conversation starts over,
    so an old task never colours a new one. Nothing here is written to disk;
    lasting facts go through `memory` instead.
*/

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Longest part of one request or reply carried into the next request, in characters.
const TURN_CHARS: usize = 700;

/// One request and what Dendri said back.
#[derive(Debug, Clone)]
struct Turn {
    asked: String,
    replied: String,
    at: Instant,
}

/// Recent turns of one conversation, oldest first.
#[derive(Debug, Clone, Default)]
pub struct RecentTurns {
    turns: VecDeque<Turn>,
}

impl RecentTurns {
    /// Keeps a finished exchange; only the newest `keep` are held.
    pub fn remember(&mut self, asked: &str, replied: &str, keep: usize, now: Instant) {
        let asked = asked.trim();
        if asked.is_empty() || keep == 0 {
            return;
        }
        self.turns.push_back(Turn {
            asked: shorten(asked),
            replied: shorten(replied.trim()),
            at: now,
        });
        while self.turns.len() > keep {
            self.turns.pop_front();
        }
    }

    /// Starts a new conversation.
    pub fn forget(&mut self) {
        self.turns.clear();
    }

    /** `prompt` with the conversation so far in front of it. Turns older than
    `fresh_for` since the last one are dropped first, and a prompt with no
    recent turns goes out unchanged. */
    pub fn with_context(&mut self, prompt: &str, fresh_for: Duration, now: Instant) -> String {
        let stale = self
            .turns
            .back()
            .is_some_and(|last| now.saturating_duration_since(last.at) > fresh_for);
        if stale {
            self.forget();
        }
        if self.turns.is_empty() {
            return prompt.to_owned();
        }
        let mut text = String::from(
            "Earlier in this conversation (for context; act only on the new request):\n",
        );
        for turn in &self.turns {
            text.push_str("User: ");
            text.push_str(&turn.asked);
            text.push('\n');
            if !turn.replied.is_empty() {
                text.push_str("You: ");
                text.push_str(&turn.replied);
                text.push('\n');
            }
        }
        text.push_str("\nNew request:\n");
        text.push_str(prompt);
        text
    }

    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }
}

/// Keeps the first `TURN_CHARS` characters, ending with an ellipsis when cut.
fn shorten(text: &str) -> String {
    let mut chars = text.chars();
    let kept: String = chars.by_ref().take(TURN_CHARS).collect();
    if chars.next().is_some() {
        format!("{}...", kept.trim_end())
    } else {
        kept
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRESH: Duration = Duration::from_secs(600);

    #[test]
    fn a_first_request_goes_out_unchanged() {
        let mut recent = RecentTurns::default();
        assert_eq!(
            recent.with_context("Open Notepad", FRESH, Instant::now()),
            "Open Notepad"
        );
    }

    #[test]
    fn a_follow_up_carries_the_earlier_turns_in_order() {
        let start = Instant::now();
        let mut recent = RecentTurns::default();
        recent.remember("Open Notepad", "Notepad is open.", 4, start);
        recent.remember("Type hello", "Typed it.", 4, start);
        let prompt = recent.with_context("Now save it", FRESH, start);
        let first = prompt.find("User: Open Notepad").unwrap();
        let second = prompt.find("User: Type hello").unwrap();
        assert!(first < second);
        assert!(prompt.contains("You: Notepad is open.\n"));
        assert!(prompt.ends_with("New request:\nNow save it"));
    }

    #[test]
    fn only_the_newest_turns_are_kept() {
        let now = Instant::now();
        let mut recent = RecentTurns::default();
        for index in 0..5 {
            recent.remember(&format!("ask {index}"), "ok", 2, now);
        }
        let prompt = recent.with_context("next", FRESH, now);
        assert!(!prompt.contains("ask 2"));
        assert!(prompt.contains("ask 3") && prompt.contains("ask 4"));
        recent.remember("ignored", "ok", 0, now);
        recent.remember("   ", "ok", 2, now);
        assert!(!recent.with_context("next", FRESH, now).contains("ignored"));
    }

    #[test]
    fn a_quiet_spell_starts_a_new_conversation() {
        let start = Instant::now();
        let mut recent = RecentTurns::default();
        recent.remember("Open Notepad", "Done.", 4, start);
        let later = start + FRESH + Duration::from_secs(1);
        assert_eq!(recent.with_context("Hi", FRESH, later), "Hi");
        assert!(recent.is_empty());
    }

    #[test]
    fn long_turns_are_shortened() {
        let long = "word ".repeat(400);
        let short = shorten(&long);
        assert!(short.ends_with("..."));
        assert!(short.chars().count() <= TURN_CHARS + 3);
        assert_eq!(shorten("brief"), "brief");
    }
}
