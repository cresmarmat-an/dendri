const BASE: &str = include_str!("../../../assets/prompts/system.md");

/// Dendri's system prompt with the user's own instructions appended.
pub fn system_prompt(custom_instructions: &str) -> String {
    let extra = custom_instructions.trim();
    if extra.is_empty() {
        BASE.to_owned()
    } else {
        format!("{BASE}\nThe user's own instructions:\n{extra}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_instructions_are_appended_only_when_present() {
        assert_eq!(system_prompt("  "), BASE);
        assert!(system_prompt("Be brief.").ends_with("Be brief.\n"));
    }
}
