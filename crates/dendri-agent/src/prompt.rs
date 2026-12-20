const PERSONA: &str = include_str!("../../../assets/prompts/persona.md");
const BASE: &str = include_str!("../../../assets/prompts/system.md");
const MEMORY: &str = include_str!("../../../assets/prompts/memory.md");

/**
    Who Dendri is and how it speaks, then how it operates the computer, then
    how to keep notes, then the notes that bear on this request (`memory`,
    empty for none) and the user's own instructions.
*/
/// What introduces the notes Dendri kept about the user.
const NOTES_HEADER: &str =
    "Notes you kept about the user. They may be out of date; what the user says now wins:\n";

/** A request with the notes that bear on it ahead of it, for a model whose
instructions were set before the request was known. No notes leaves the
request as it is. */
pub fn with_notes(memory: &str, request: &str) -> String {
    let memory = memory.trim();
    if memory.is_empty() {
        return request.to_owned();
    }
    format!("{NOTES_HEADER}{memory}\n\nThe request:\n{request}")
}

pub fn system_prompt(custom_instructions: &str, memory: &str) -> String {
    let mut prompt = format!("{PERSONA}{BASE}\n{MEMORY}");
    let memory = memory.trim();
    if !memory.is_empty() {
        prompt.push('\n');
        prompt.push_str(NOTES_HEADER);
        prompt.push_str(memory);
        prompt.push('\n');
    }
    let extra = custom_instructions.trim();
    if !extra.is_empty() {
        prompt.push_str("\nThe user's own instructions:\n");
        prompt.push_str(extra);
        prompt.push('\n');
    }
    prompt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_go_ahead_of_a_request_only_when_there_are_some() {
        assert_eq!(with_notes(" ", "open notepad"), "open notepad");
        let noted = with_notes("- Name is Sam.", "open notepad");
        assert!(noted.starts_with(NOTES_HEADER));
        assert!(noted.contains("- Name is Sam.\n"));
        assert!(noted.ends_with("open notepad"));
    }

    #[test]
    fn notes_and_instructions_are_added_only_when_present() {
        let plain = system_prompt("  ", "");
        assert!(plain.starts_with(PERSONA) && plain.ends_with(MEMORY));
        assert!(plain.contains(BASE));
        let full = system_prompt("Be brief.", "- Name is Sam.");
        assert!(full.contains("- Name is Sam.\n"));
        assert!(full.ends_with("Be brief.\n"));
    }
}
