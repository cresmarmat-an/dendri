/*!
    Setting up a provider with your own key: the presets that fill in the
    address and API for well-known services, and a test that tries a profile
    before it is saved. Every preset is one entry in `provider_presets.toml`,
    so a new service is a new entry and nothing else.
*/

use serde::Deserialize;

use crate::api::{ApiFormatEntry, Endpoint, Turn};
use crate::provider::ModelInfo;
use crate::settings::ByokProfile;
use crate::AgentError;

/// A well-known service: the API it speaks and where.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ProviderPreset {
    pub id: String,
    pub name: String,
    /// API format id from the `api_formats` catalog.
    pub format: String,
    /// Empty uses the format's default address.
    #[serde(default)]
    pub base_url: String,
    /// The service's own page for making a key, opened by Get a key.
    #[serde(default)]
    pub key_page: String,
}

#[derive(Deserialize)]
struct PresetFile {
    preset: Vec<ProviderPreset>,
}

/// Every preset, in the order the picker shows them.
pub fn presets() -> Vec<ProviderPreset> {
    // The file ships inside Dendri and is checked by a test, so it always parses.
    toml::from_str::<PresetFile>(include_str!("provider_presets.toml"))
        .map(|file| file.preset)
        .unwrap_or_default()
}

pub(crate) fn endpoint_for(
    profile: &ByokProfile,
    format: &ApiFormatEntry,
    key: String,
) -> Endpoint {
    let base = profile.base_url.trim();
    let base_url = if base.is_empty() {
        format.default_base_url.to_owned()
    } else {
        base.to_owned()
    };
    let headers = profile
        .headers
        .iter()
        .filter(|(name, _)| !name.trim().is_empty())
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect();
    Endpoint {
        service: profile.name.clone(),
        base_url,
        key,
        headers,
    }
}

/// The models a profile offers: the names typed in, or the API's own list.
pub(crate) async fn models_for(
    profile: &ByokProfile,
    format: &ApiFormatEntry,
    http: &reqwest::Client,
    endpoint: &Endpoint,
) -> Result<Vec<ModelInfo>, AgentError> {
    let typed: Vec<ModelInfo> = profile
        .models
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .map(|name| ModelInfo {
            id: name.to_owned(),
            label: name.to_owned(),
            description: String::new(),
        })
        .collect();
    if !typed.is_empty() {
        return Ok(typed);
    }
    format.format.models(http, endpoint).await
}

/// What a test of a profile found: its models, and whether a model answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestResult {
    pub models: usize,
    /// The model that answered a one-word question, when the models were typed in.
    pub answered_by: Option<String>,
}

/** Tries a profile with `key` before it is saved: lists its models, and when
they were typed in, which the API cannot confirm, asks the first one a tiny
question. Nothing is stored. */
pub async fn test_profile(
    http: &reqwest::Client,
    formats: &[ApiFormatEntry],
    profile: &ByokProfile,
    key: &str,
) -> Result<TestResult, AgentError> {
    let format = formats
        .iter()
        .find(|entry| entry.id == profile.format)
        .ok_or_else(|| AgentError::Protocol(format!("unknown API format `{}`", profile.format)))?;
    let endpoint = endpoint_for(profile, format, key.trim().to_owned());
    let models = models_for(profile, format, http, &endpoint).await?;
    let Some(first) = models.first() else {
        return Err(AgentError::Protocol("the API listed no models".into()));
    };
    if profile.models.iter().all(|name| name.trim().is_empty()) {
        return Ok(TestResult {
            models: models.len(),
            answered_by: None,
        });
    }
    let question = vec![Turn::User("Reply with the word OK.".to_owned())];
    tokio::time::timeout(
        TEST_TIMEOUT,
        format
            .format
            .complete(http, &endpoint, &first.id, "", &[], &question),
    )
    .await
    .map_err(|_| AgentError::Protocol("the model did not answer in time".to_owned()))??;
    Ok(TestResult {
        models: models.len(),
        answered_by: Some(first.id.clone()),
    })
}

/// How long a test waits for a model's answer.
const TEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_parses_and_names_a_known_format() {
        let formats = crate::api_formats();
        let presets = presets();
        assert!(presets.len() >= 5, "the presets file did not parse");
        for preset in &presets {
            assert!(
                formats.iter().any(|format| format.id == preset.format),
                "{} names an unknown format {}",
                preset.id,
                preset.format
            );
            for address in [&preset.base_url, &preset.key_page] {
                assert!(
                    address.is_empty() || address.starts_with("https://"),
                    "{} has an address that is not https: {address}",
                    preset.id
                );
            }
        }
        let mut ids: Vec<&str> = presets.iter().map(|preset| preset.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), presets.len(), "two presets share an id");
    }

    #[test]
    fn typed_models_and_headers_reach_the_endpoint() {
        let formats = crate::api_formats();
        let format = formats.first().expect("a format");
        let profile = ByokProfile {
            id: "x".into(),
            name: "Gateway".into(),
            format: format.id.to_owned(),
            base_url: " https://gateway.example/v1 ".into(),
            preset: String::new(),
            headers: [
                ("X-Team".to_owned(), " blue ".to_owned()),
                (" ".to_owned(), "dropped".to_owned()),
            ]
            .into_iter()
            .collect(),
            models: vec!["  ".into(), "model-a".into()],
        };
        let endpoint = endpoint_for(&profile, format, "key".into());
        assert_eq!(endpoint.base_url, "https://gateway.example/v1");
        assert_eq!(endpoint.headers, [("X-Team".to_owned(), "blue".to_owned())]);
        let http = reqwest::Client::new();
        let models = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(models_for(&profile, format, &http, &endpoint))
            .unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].id, "model-a");
    }
}
