//! Generator-15 concurrent nights. Only the generated pack and ordered player
//! actions cross the host boundary. Derived metrics are never accepted as input.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

mod engine;

pub const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_ACTIONS: usize = 96;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    Enter {
        room: String,
    },
    Advance {
        minute: u32,
    },
    Choose {
        room: String,
        scene: String,
        choice: String,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    pack: Value,
    actions: Vec<Action>,
}

fn parse<T: serde::de::DeserializeOwned>(input: &str) -> Result<T, String> {
    if input.len() > MAX_REQUEST_BYTES {
        return Err("CHORUS request exceeds 2 MiB".into());
    }
    serde_json::from_str(input).map_err(|e| format!("Invalid CHORUS request: {e}"))
}

fn id(record: &Value) -> Result<&str, String> {
    record["id"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .ok_or_else(|| "Expected a bounded identifier".to_owned())
}

fn list(items: &Value, min: usize, max: usize) -> Result<&[Value], String> {
    items
        .as_array()
        .filter(|a| (min..=max).contains(&a.len()))
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Expected {min} to {max} entries"))
}

// The generator owns content coherence. Also check graph cardinality here, so
// a malformed graph cannot silently duplicate an effect or drop a crossing.
fn check_pack(pack: &Value) -> Result<(), String> {
    if pack["generatorVersion"] != 15 || !matches!(pack["seed"].as_u64(), Some(0..=4_294_967_295)) {
        return Err("Expected a CHORUS generator-15 pack with a 32-bit seed".into());
    }
    id(&pack["night"])?;
    let mut rooms = HashSet::new();
    let mut scenes = HashSet::new();
    for room in list(&pack["scenarios"], 6, 6)? {
        if !rooms.insert(id(room)?) {
            return Err("Repeated room".into());
        }
        for scene in list(&room["scenes"], 4, 4)? {
            if !scenes.insert(id(scene)?) {
                return Err("Repeated scene".into());
            }
            let mut choices = HashSet::new();
            for choice in list(&scene["choices"], 1, 32)? {
                if !choices.insert(id(choice)?)
                    || !matches!(choice["minutes"].as_u64(), Some(1..=1440))
                {
                    return Err("Invalid choice identifier or duration".into());
                }
            }
        }
    }
    let mut pairs = HashSet::new();
    let mut links = HashSet::new();
    for link in list(&pack["night"]["links"], 30, 30)? {
        let from = link["sourceScenarioId"].as_str().unwrap_or_default();
        let to = link["targetScenarioId"].as_str().unwrap_or_default();
        if from == to
            || !rooms.contains(from)
            || !rooms.contains(to)
            || !pairs.insert((from, to))
            || !links.insert(id(link)?)
        {
            return Err("Invalid or repeated cross-room route".into());
        }
    }
    Ok(())
}

fn run(pack: &Value, actions: &[Action]) -> Result<Value, String> {
    if actions.len() > MAX_ACTIONS
        || actions
            .iter()
            .any(|a| matches!(a, Action::Advance { minute } if *minute > 1440))
    {
        return Err("Trace exceeds the night bounds".into());
    }
    let state = engine::simulate(pack, actions)?;
    if state["elapsedMinutes"].as_u64().is_none_or(|v| v > 1440) {
        return Err("Invalid night clock".into());
    }
    Ok(state)
}

pub fn run_json(input: &str) -> Result<String, String> {
    let request: Request = parse(input)?;
    check_pack(&request.pack)?;
    let state = run(&request.pack, &request.actions)?;
    serde_json::to_string(&state).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_unbounded_or_unknown_requests() {
        assert!(run_json(&" ".repeat(MAX_REQUEST_BYTES + 1)).is_err());
        assert!(run_json(r#"{"pack":{},"actions":[]}"#).is_err());
        assert!(parse::<Action>(r#"{"type":"advance","minute":-1}"#).is_err());
        assert!(parse::<Action>(r#"{"type":"advance","minute":0,"metrics":{}}"#).is_err());
        assert!(parse::<Action>(r#"{"type":"restore","state":{}}"#).is_err());
    }
}
