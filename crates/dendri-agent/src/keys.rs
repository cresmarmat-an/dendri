use crate::AgentError;

/// Credential-store service name for every saved key.
const SERVICE: &str = "Dendri";

fn entry(profile_id: &str) -> Result<keyring::Entry, AgentError> {
    keyring::Entry::new(SERVICE, &format!("byok:{profile_id}"))
        .map_err(|error| AgentError::Keyring(error.to_string()))
}

/// Saves or replaces the API key for a profile in the system credential store.
pub fn save(profile_id: &str, key: &str) -> Result<(), AgentError> {
    entry(profile_id)?
        .set_password(key.trim())
        .map_err(|error| AgentError::Keyring(error.to_string()))
}

/// The saved key, or `None` when there is none.
pub fn load(profile_id: &str) -> Result<Option<String>, AgentError> {
    match entry(profile_id)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(AgentError::Keyring(error.to_string())),
    }
}

pub fn delete(profile_id: &str) -> Result<(), AgentError> {
    match entry(profile_id)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(AgentError::Keyring(error.to_string())),
    }
}
