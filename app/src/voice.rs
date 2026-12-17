/*!
    Push-to-talk for the prompt bar: starts and ends listening sessions and
    turns what was heard into the draft. Each session is numbered, so words
    that arrive late from an earlier session never land in the draft.
*/

use std::sync::Arc;

use dendri_desktop::speech::{Heard, HeardSink, Listener};

use crate::events::{Notifier, UiEvent};
use crate::state::{Conversation, VoiceState};

pub struct Voice {
    notifier: Notifier,
    listener: Option<Listener>,
    session: u64,
    /// What was typed before listening began; speech is added after it.
    typed: String,
}

/// What the app should do after hearing something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterHeard {
    Nothing,
    /// Listening ended with words, and the user wants them sent at once.
    Send,
}

impl Voice {
    pub fn new(notifier: Notifier) -> Self {
        Self {
            notifier,
            listener: None,
            session: 0,
            typed: String::new(),
        }
    }

    pub fn is_listening(&self) -> bool {
        self.listener.is_some()
    }

    /// Starts a session unless one is running. Words go after what is already typed.
    pub fn start(&mut self, conversation: &mut Conversation) {
        if self.listener.is_some() {
            return;
        }
        self.session += 1;
        let session = self.session;
        let notifier = self.notifier.clone();
        let sink: HeardSink =
            Arc::new(move |heard| notifier.send(UiEvent::Heard { session, heard }));
        self.typed = conversation.draft.trim_end().to_owned();
        self.listener = Some(Listener::start(sink));
        conversation.voice = VoiceState::Listening;
    }

    /// Ends the session; the full text arrives as `Heard::Final`.
    pub fn finish(&mut self) {
        if let Some(listener) = self.listener.take() {
            listener.finish();
        }
    }

    /// Applies words from a session to the draft and voice state.
    pub fn hear(
        &mut self,
        session: u64,
        heard: Heard,
        conversation: &mut Conversation,
        sends: bool,
    ) -> AfterHeard {
        if session != self.session {
            return AfterHeard::Nothing;
        }
        match heard {
            Heard::Partial(words) => {
                conversation.draft = append(&self.typed, &words);
                AfterHeard::Nothing
            }
            Heard::Final(words) => {
                self.listener = None;
                conversation.voice = VoiceState::Off;
                conversation.draft = append(&self.typed, &words);
                if sends && !words.trim().is_empty() {
                    AfterHeard::Send
                } else {
                    AfterHeard::Nothing
                }
            }
            Heard::Failed(problem) => {
                self.listener = None;
                conversation.draft.clone_from(&self.typed);
                conversation.voice = VoiceState::Problem(problem);
                AfterHeard::Nothing
            }
        }
    }
}

/// `typed` followed by `words`, with one space between when both have text.
fn append(typed: &str, words: &str) -> String {
    let words = words.trim();
    match (typed.is_empty(), words.is_empty()) {
        (true, _) => words.to_owned(),
        (false, true) => typed.to_owned(),
        (false, false) => format!("{typed} {words}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice() -> Voice {
        let (notifier, _events) = Notifier::new(egui::Context::default());
        Voice::new(notifier)
    }

    #[test]
    fn final_words_join_the_draft_and_ask_to_send() {
        let mut voice = voice();
        let mut conversation = Conversation {
            draft: "please".into(),
            ..Conversation::default()
        };
        voice.start(&mut conversation);
        let session = voice.session;
        let heard = Heard::Final("open notepad".into());
        let after = voice.hear(session, heard, &mut conversation, true);
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "please open notepad");
        assert_eq!(conversation.voice, VoiceState::Off);
        assert!(!voice.is_listening());
    }

    #[test]
    fn words_from_an_old_session_are_ignored() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation);
        let old = voice.session;
        voice.finish();
        voice.start(&mut conversation);
        let after = voice.hear(old, Heard::Final("stale".into()), &mut conversation, true);
        assert_eq!(after, AfterHeard::Nothing);
        assert!(conversation.draft.is_empty());
        assert_eq!(conversation.voice, VoiceState::Listening);
    }

    #[test]
    fn a_failure_restores_the_typed_draft_and_shows_the_problem() {
        let mut voice = voice();
        let mut conversation = Conversation {
            draft: "typed".into(),
            ..Conversation::default()
        };
        voice.start(&mut conversation);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Partial("half".into()),
            &mut conversation,
            true,
        );
        assert_eq!(conversation.draft, "typed half");
        let problem = dendri_desktop::speech::VoiceProblem::MicrophoneBlocked;
        voice.hear(
            session,
            Heard::Failed(problem.clone()),
            &mut conversation,
            true,
        );
        assert_eq!(conversation.draft, "typed");
        assert_eq!(conversation.voice, VoiceState::Problem(problem));
    }

    #[test]
    fn words_follow_what_was_typed() {
        assert_eq!(
            append("open", "the downloads folder"),
            "open the downloads folder"
        );
    }

    #[test]
    fn empty_sides_add_no_space() {
        assert_eq!(append("", " hello "), "hello");
        assert_eq!(append("typed", "  "), "typed");
        assert_eq!(append("", ""), "");
    }
}
