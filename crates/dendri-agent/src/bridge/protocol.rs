use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Contents of `bridge.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BridgeFile {
    pub port: u16,
    pub token: String,
}

/// One line from the bridge to Dendri.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "method", rename_all = "snake_case")]
pub enum Request {
    Hello {
        token: String,
    },
    List {
        id: u64,
    },
    Call {
        id: u64,
        name: String,
        arguments: Value,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolEntry {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

/// One line from Dendri back to the bridge.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Welcome,
    Refused {
        reason: String,
    },
    Tools {
        id: u64,
        tools: Vec<ToolEntry>,
    },
    Result {
        id: u64,
        text: String,
        is_error: bool,
        image: Option<String>,
        mime: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_as_single_lines() {
        let request = Request::Call {
            id: 7,
            name: "click".into(),
            arguments: serde_json::json!({ "x": 1 }),
        };
        let line = serde_json::to_string(&request).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Request>(&line).unwrap(), request);
    }
}
