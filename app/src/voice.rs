/*!
    Push-to-talk for the prompt bar: starts and ends listening sessions and
    turns what was heard into the draft. Each session is numbered, so words
    that arrive late from an earlier session never land in the draft.

    With acting while talking on, the first pause in speech starts the run with
    what was said so far, and every later phrase is handed to that run, so
    Dendri plans and looks while the user is still speaking. Actions wait until
    the user stops (see the executor), so nothing is done on half a sentence.
*/

use std::sync::Arc;

use dendri_desktop::speech::{Heard, HeardSink, Listener};

use crate::events::{Notifier, UiEvent};
use crate::state::{Conversation, VoiceState};

/// How a follow-up reads when the last run ended before it heard everything.
const FOLLOW_UP: &str = "Following up on my last request:";

pub struct Voice {
    notifier: Notifier,
    listener: Option<Listener>,
    session: u64,
    /// What was typed before listening began; speech is added after it.
    typed: String,
    /// Settled words of this session already handed to a run.
    handed: String,
    /// Settled words offered to the app, kept until it says whether it used them.
    offered: Option<String>,
}

/// What the user wants voice to do, from their settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoicePolicy {
    /// Send as soon as listening ends, instead of leaving the words to edit.
    pub sends: bool,
    /// Start working at the first pause and hand later words to the run.
    pub act_while_talking: bool,
}

/// What the app should do after hearing something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AfterHeard {
    Nothing,
    /// The draft holds a request to send now.
    Send,
    /// Words for the run that is already going.
    Add(String),
}

impl Voice {
    pub fn new(notifier: Notifier) -> Self {
        Self {
            notifier,
            listener: None,
            session: 0,
            typed: String::new(),
            handed: String::new(),
            offered: None,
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
        self.handed.clear();
        self.offered = None;
        self.listener = Some(Listener::start(sink));
        conversation.voice = VoiceState::Listening;
    }

    /// Ends the session; the full text arrives as `Heard::Final`.
    pub fn finish(&mut self) {
        if let Some(listener) = self.listener.take() {
            listener.finish();
        }
    }

    /** Drops the session without sending anything, for when the user stops
    Dendri mid-sentence. Words still on their way are ignored. */
    pub fn cancel(&mut self, conversation: &mut Conversation) {
        if self.listener.take().is_none() {
            return;
        }
        self.session += 1;
        self.offered = None;
        if conversation.voice == VoiceState::Listening {
            conversation.voice = VoiceState::Off;
        }
    }

    /** Says whether the words from the last `Send` or `Add` reached a run. Used
    words are never offered again; unused ones stay in the draft. */
    pub fn handed(&mut self, used: bool) {
        let Some(offered) = self.offered.take() else {
            return;
        };
        if used {
            self.handed = offered;
            self.typed.clear();
        }
    }

    /// Keeps `words` ahead of whatever is said next in this session.
    pub fn keep(&mut self, words: &str) {
        self.typed = append(&self.typed, words);
    }

    /// Applies words from a session to the draft and says what to do with them.
    pub fn hear(
        &mut self,
        session: u64,
        heard: Heard,
        conversation: &mut Conversation,
        policy: VoicePolicy,
    ) -> AfterHeard {
        if session != self.session {
            return AfterHeard::Nothing;
        }
        match heard {
            Heard::Partial(words) => {
                conversation.draft = self.unsent(&words);
                AfterHeard::Nothing
            }
            Heard::Settled(words) => {
                conversation.draft = self.unsent(&words);
                if conversation.draft.is_empty() {
                    return AfterHeard::Nothing;
                }
                if !policy.act_while_talking {
                    AfterHeard::Nothing
                } else if conversation.is_running() {
                    self.offer(words, AfterHeard::Add(conversation.draft.clone()))
                } else if policy.sends {
                    self.offer(words, AfterHeard::Send)
                } else {
                    AfterHeard::Nothing
                }
            }
            Heard::Final(words) => {
                self.listener = None;
                conversation.voice = VoiceState::Off;
                let rest = self.unsent(&words);
                if rest.is_empty() {
                    conversation.draft.clear();
                    return AfterHeard::Nothing;
                }
                if conversation.is_running() {
                    conversation.draft = rest.clone();
                    if !policy.act_while_talking {
                        return AfterHeard::Nothing;
                    }
                    return self.offer(words, AfterHeard::Add(rest));
                }
                conversation.draft = if self.handed.is_empty() {
                    rest
                } else {
                    follow_up(&rest)
                };
                if policy.sends {
                    self.offer(words, AfterHeard::Send)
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

    fn offer(&mut self, settled: String, after: AfterHeard) -> AfterHeard {
        self.offered = Some(settled);
        after
    }

    /// What was typed plus the words of `heard` no run has been given yet.
    fn unsent(&self, heard: &str) -> String {
        append(&self.typed, &not_yet_handed(&self.handed, heard))
    }
}

/// A request that continues one an earlier run already started on.
pub fn follow_up(words: &str) -> String {
    format!("{FOLLOW_UP} {}", words.trim())
}

/** The part of `heard` after the words already handed over. Settled phrases
only grow, so the handed words are normally a prefix; when recognition rewrote
them anyway, everything heard is new. */
fn not_yet_handed(handed: &str, heard: &str) -> String {
    let heard = heard.trim();
    if handed.is_empty() {
        return heard.to_owned();
    }
    heard
        .strip_prefix(handed.trim())
        .map_or_else(|| heard.to_owned(), |rest| rest.trim().to_owned())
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

    const POLICY: VoicePolicy = VoicePolicy {
        sends: true,
        act_while_talking: true,
    };

    fn running() -> Conversation {
        let mut conversation = Conversation::default();
        conversation.begin(tokio_util::sync::CancellationToken::new());
        conversation
    }

    #[test]
    fn the_first_pause_starts_the_run_with_what_was_said() {
        let mut voice = voice();
        let mut conversation = Conversation {
            draft: "please".into(),
            ..Conversation::default()
        };
        voice.start(&mut conversation);
        let session = voice.session;
        let after = voice.hear(
            session,
            Heard::Settled("open notepad".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "please open notepad");
        voice.handed(true);
        conversation.begin(tokio_util::sync::CancellationToken::new());
        conversation.draft.clear();
        voice.hear(
            session,
            Heard::Partial("open notepad and wri".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(
            conversation.draft, "and wri",
            "only words the run lacks show"
        );
        let after = voice.hear(
            session,
            Heard::Settled("open notepad and write hello".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Add("and write hello".into()));
        voice.handed(true);
        let after = voice.hear(
            session,
            Heard::Final("open notepad and write hello".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Nothing, "nothing new to hand over");
        assert!(conversation.draft.is_empty());
    }

    #[test]
    fn words_after_the_run_ended_follow_up_on_it() {
        let mut voice = voice();
        let mut conversation = running();
        voice.start(&mut conversation);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Settled("close the tab".into()),
            &mut conversation,
            POLICY,
        );
        voice.handed(true);
        conversation.finish(Ok("done".into()));
        let after = voice.hear(
            session,
            Heard::Final("close the tab then the window".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, follow_up("then the window"));
    }

    #[test]
    fn without_acting_while_talking_nothing_starts_early() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation);
        let session = voice.session;
        let calm = VoicePolicy {
            act_while_talking: false,
            ..POLICY
        };
        let after = voice.hear(
            session,
            Heard::Settled("open notepad".into()),
            &mut conversation,
            calm,
        );
        assert_eq!(after, AfterHeard::Nothing);
        assert_eq!(conversation.draft, "open notepad");
    }

    #[test]
    fn unused_words_are_offered_again() {
        let mut voice = voice();
        let mut conversation = Conversation::default();
        voice.start(&mut conversation);
        let session = voice.session;
        voice.hear(
            session,
            Heard::Settled("open notepad".into()),
            &mut conversation,
            POLICY,
        );
        voice.handed(false);
        let after = voice.hear(
            session,
            Heard::Final("open notepad now".into()),
            &mut conversation,
            POLICY,
        );
        assert_eq!(after, AfterHeard::Send);
        assert_eq!(conversation.draft, "open notepad now");
    }

    #[test]
    fn rewritten_words_count_as_all_new() {
        assert_eq!(
            not_yet_handed("open note pad", "open notepad"),
            "open notepad"
        );
        assert_eq!(not_yet_handed("", " hi "), "hi");
        assert_eq!(not_yet_handed("a b", "a b c"), "c");
    }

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
        let after = voice.hear(session, heard, &mut conversation, POLICY);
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
        let after = voice.hear(old, Heard::Final("stale".into()), &mut conversation, POLICY);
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
            POLICY,
        );
        assert_eq!(conversation.draft, "typed half");
        let problem = dendri_desktop::speech::VoiceProblem::MicrophoneBlocked;
        voice.hear(
            session,
            Heard::Failed(problem.clone()),
            &mut conversation,
            POLICY,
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
