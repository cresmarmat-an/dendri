const PERSONA: &str = include_str!("../../../assets/prompts/persona.md");
const BASE: &str = include_str!("../../../assets/prompts/system.md");
const MEMORY: &str = include_str!("../../../assets/prompts/memory.md");

/**
    Who Dendri is and how it speaks, then how it operates the computer, then
    how to keep notes, then the notes that bear on this request (`memory`,
    empty for none) and the user's own instructions.
*/
pub fn system_prompt(custom_instructions: &str, memory: &str) -> String {
    let mut prompt = format!("{PERSONA}{BASE}\n{MEMORY}");
    let memory = memory.trim();
    if !memory.is_empty() {
        prompt.push_str(
            "\nNotes you kept about the user. They may be out of date; what the user says now wins:\n",
        );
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
    fn notes_and_instructions_are_added_only_when_present() {
        let plain = system_prompt("  ", "");
        assert!(plain.starts_with(PERSONA) && plain.ends_with(MEMORY));
        assert!(plain.contains(BASE));
        let full = system_prompt("Be brief.", "- Name is Sam.");
        assert!(full.contains("- Name is Sam.\n"));
        assert!(full.ends_with("Be brief.\n"));
    }
}
