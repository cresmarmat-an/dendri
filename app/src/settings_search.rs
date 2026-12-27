/*!
    Finding a setting by its words. The index is never written by hand: the
    widgets that draw a page's headings, settings and captions report them here
    while a page is drawn for the index, so a new setting can be found the
    moment it is added to a page.

    Choosing a result opens its page and scrolls to the setting, which glows
    for a moment so the eye finds it.
*/

use dendri_core::i18n::Words;
use egui::{Align, Id, Rect, Ui};

/// How long a setting glows after a search result opened it, in seconds.
const GLOW_SECONDS: f64 = 1.6;

/// One heading or setting a search can find.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Index of the page in the settings navigation.
    pub page: usize,
    pub title: String,
    /// The explanation under the title, when it has one.
    pub detail: String,
    /// The title and explanation as written in English, which finds them in any language.
    pub english: String,
}

/// What is being recorded while a page is drawn for the index.
#[derive(Debug, Clone, Default)]
struct Recording {
    page: Option<usize>,
    found: Vec<Entry>,
}

/// The setting a search result asked to show, and when it was shown.
#[derive(Debug, Clone, Default)]
struct Target {
    title: Option<String>,
    shown: Option<(String, f64)>,
}

/** A look into a folded section for the setting a search result asked for,
without showing or recording anything. */
#[derive(Debug, Clone, Default)]
struct Probe {
    title: Option<String>,
    found: bool,
}

fn probe_id() -> Id {
    Id::unique("dendri-settings-search-probe")
}

/// Whether a page is being drawn for the index now, so folded sections draw their content too.
pub fn recording(ui: &Ui) -> bool {
    ui.data(|data| {
        data.get_temp::<Recording>(recording_id())
            .is_some_and(|recording| recording.page.is_some())
    })
}

/// The setting a search result asked to show, until it has been shown.
pub fn pending_target(ui: &Ui) -> Option<String> {
    ui.data(|data| {
        data.get_temp::<Target>(target_id())
            .and_then(|target| target.title)
    })
}

/** Whether `body` draws the setting a search result is waiting for. It is drawn
where nothing shows and nothing is recorded, so a folded section can open
itself when the setting is inside it. */
pub fn holds_target(ui: &mut Ui, target: &str, body: impl FnOnce(&mut Ui)) -> bool {
    ui.data_mut(|data| {
        *data.get_temp_mut_or_default::<Probe>(probe_id()) = Probe {
            title: Some(target.to_owned()),
            found: false,
        };
    });
    body(&mut hidden_child(ui));
    ui.data_mut(|data| std::mem::take(data.get_temp_mut_or_default::<Probe>(probe_id())))
        .found
}

/// A child of `ui` that draws nothing and takes no room, for content that is folded away.
pub fn hidden_child(ui: &mut Ui) -> Ui {
    ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()).invisible())
}

fn recording_id() -> Id {
    Id::unique("dendri-settings-search-recording")
}

fn target_id() -> Id {
    Id::unique("dendri-settings-search-target")
}

/// Starts recording what the page with index `page` draws.
pub fn start_recording(ui: &Ui, page: usize) {
    ui.data_mut(|data| {
        *data.get_temp_mut_or_default::<Recording>(recording_id()) = Recording {
            page: Some(page),
            found: Vec::new(),
        };
    });
}

/// Stops recording and returns what was found.
pub fn finish_recording(ui: &Ui) -> Vec<Entry> {
    ui.data_mut(|data| std::mem::take(data.get_temp_mut_or_default::<Recording>(recording_id())))
        .found
}

/** Reports a heading or setting drawn at `rect`. Returns how strongly it
should glow, 0 to 1, when a search result just opened it. */
pub fn note(ui: &Ui, title: &Words<'_>, detail: &Words<'_>, rect: Rect) -> f32 {
    let english = format!("{} {}", title.english(), detail.english());
    let (title, detail) = (title.shown(), detail.shown());
    let probing = ui.data_mut(|data| {
        let probe = data.get_temp_mut_or_default::<Probe>(probe_id());
        let Some(wanted) = &probe.title else {
            return false;
        };
        if wanted == title {
            probe.found = true;
        }
        true
    });
    if probing {
        return 0.0;
    }
    ui.data_mut(|data| {
        let recording = data.get_temp_mut_or_default::<Recording>(recording_id());
        if let Some(page) = recording.page {
            recording.found.push(Entry {
                page,
                title: title.to_owned(),
                detail: detail.to_owned(),
                english,
            });
        }
    });
    let now = ui.input(|input| input.time);
    let (arrived, glow) = ui.data_mut(|data| {
        let target = data.get_temp_mut_or_default::<Target>(target_id());
        let arrived = target.title.as_deref() == Some(title);
        if arrived {
            target.title = None;
            target.shown = Some((title.to_owned(), now));
        }
        let glow = match &target.shown {
            Some((shown, at)) if shown == title => {
                (1.0 - (now - at) / GLOW_SECONDS).clamp(0.0, 1.0) as f32
            }
            _ => 0.0,
        };
        (arrived, glow)
    });
    // Outside the memory lock: scrolling takes the context's lock too.
    if arrived {
        ui.scroll_to_rect(rect, Some(Align::Center));
    }
    if glow > 0.0 {
        ui.ctx().request_repaint();
    }
    glow
}

/// Adds a caption to the heading recorded just before it, when that heading has none.
pub fn note_caption(ui: &Ui, text: &Words<'_>) {
    ui.data_mut(|data| {
        let recording = data.get_temp_mut_or_default::<Recording>(recording_id());
        if recording.page.is_none() {
            return;
        }
        if let Some(last) = recording.found.last_mut() {
            if last.detail.is_empty() {
                last.detail = text.shown().to_owned();
                last.english.push_str(text.english());
            }
        }
    });
}

/// Asks the page about to be shown to scroll to the setting titled `title`.
pub fn show(ui: &Ui, title: &str) {
    ui.data_mut(|data| {
        data.get_temp_mut_or_default::<Target>(target_id()).title = Some(title.to_owned());
    });
}

/** The entries that hold every word of `query`, ignoring case, best first:
those whose title holds the whole query, then those whose title holds a
word, then the rest, each group in page order. `page_titles` lets the page's
own name count too, so "voice speed" finds Speed on the Voice page. */
pub fn search<'a>(index: &'a [Entry], page_titles: &[&str], query: &str) -> Vec<&'a Entry> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u8, &Entry)> = index
        .iter()
        .filter_map(|entry| {
            let title = entry.title.to_lowercase();
            let page = page_titles.get(entry.page).copied().unwrap_or_default();
            let haystack = format!(
                "{title} {} {} {}",
                entry.detail.to_lowercase(),
                entry.english.to_lowercase(),
                page.to_lowercase()
            );
            if !words.iter().all(|word| haystack.contains(word)) {
                return None;
            }
            let rank = if title.contains(&query) {
                0
            } else if words.iter().any(|word| title.contains(word)) {
                1
            } else {
                2
            };
            Some((rank, entry))
        })
        .collect();
    found.sort_by_key(|(rank, entry)| (*rank, entry.page));
    let mut unique: Vec<&Entry> = Vec::new();
    for (_, entry) in found {
        let repeated = unique
            .iter()
            .any(|kept| kept.page == entry.page && kept.title == entry.title);
        if !repeated {
            unique.push(entry);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(page: usize, title: &str, detail: &str) -> Entry {
        Entry {
            page,
            title: title.into(),
            detail: detail.into(),
            english: format!("{title} {detail}"),
        }
    }

    fn index() -> Vec<Entry> {
        vec![
            entry(0, "Your instructions", "Added to every task."),
            entry(
                0,
                "Send when I stop talking",
                "Off leaves what you said in the box.",
            ),
            entry(1, "Speed", "How fast Dendri talks."),
            entry(1, "Speed", "How fast Dendri talks."),
            entry(2, "Ask before terminal commands", ""),
        ]
    }

    const PAGES: [&str; 3] = ["General", "Voice", "Control"];

    #[test]
    fn every_word_has_to_match_and_case_does_not_matter() {
        let index = index();
        let found = search(&index, &PAGES, "TERMINAL ask");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Ask before terminal commands");
        assert!(search(&index, &PAGES, "terminal speed").is_empty());
        assert!(search(&index, &PAGES, "   ").is_empty());
    }

    #[test]
    fn the_page_name_counts_and_repeats_are_dropped() {
        let index = index();
        let found = search(&index, &PAGES, "voice speed");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].page, 1);
    }

    #[test]
    fn titles_that_match_come_before_details_that_match() {
        let index = vec![
            entry(0, "Startup", "Open when you sign in to Windows."),
            entry(1, "Windows", "Where Dendri's windows sit."),
        ];
        let found = search(&index, &["General", "Appearance"], "windows");
        assert_eq!(found[0].title, "Windows");
        assert_eq!(found[1].title, "Startup");
    }

    #[test]
    fn drawing_a_page_for_the_index_records_its_settings() {
        let ctx = egui::Context::default();
        let mut recorded = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            start_recording(ui, 3);
            note(ui, &"Voice".into(), &"".into(), Rect::NOTHING);
            note_caption(ui, &"How Dendri sounds.".into());
            note(
                ui,
                &"Speed".into(),
                &"How fast it talks.".into(),
                Rect::NOTHING,
            );
            recorded = finish_recording(ui);
            note(ui, &"Not recorded".into(), &"".into(), Rect::NOTHING);
            assert!(finish_recording(ui).is_empty());
        });
        output.textures_delta.clear();
        assert_eq!(
            recorded,
            vec![
                entry(3, "Voice", "How Dendri sounds."),
                entry(3, "Speed", "How fast it talks."),
            ]
        );
    }
}
