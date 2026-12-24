//! Deterministic event reducer for a generator-v15 pack. Authored records stay
//! immutable. The only inputs to a replay are that pack and the ordered actions.

mod access;
mod effects;

use crate::Action;
use effects::{Route, Source};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

fn text<'a>(object: &'a Value, field: &str) -> Result<&'a str, String> {
    object[field]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Invalid text field {field}"))
}

fn number(object: &Value, field: &str) -> Result<f64, String> {
    object[field]
        .as_f64()
        .ok_or_else(|| format!("Invalid numeric field {field}"))
}

fn array<'a>(object: &'a Value, field: &str) -> Result<&'a [Value], String> {
    object[field]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Invalid array field {field}"))
}

fn clock(time: &str) -> Result<u32, String> {
    let (digits, period) = time.split_once(' ').ok_or("Missing AM/PM")?;
    let (hour, minute) = digits.split_once(':').ok_or("Invalid clock time")?;
    let hour = hour.parse::<u32>().map_err(|_| "Invalid hour")?;
    let minute = minute.parse::<u32>().map_err(|_| "Invalid minute")?;
    if !(1..=12).contains(&hour) || minute >= 60 {
        return Err("Time outside clock range".into());
    }
    let half_day = match period {
        "AM" => 0,
        "PM" => 720,
        _ => return Err("Invalid AM/PM".into()),
    };
    Ok(half_day + hour % 12 * 60 + minute)
}

fn offset(start: u32, scene: &Value) -> Result<u32, String> {
    Ok((clock(text(scene, "time")?)? + 1440 - start) % 1440)
}

fn initial_room(scenario: &Value) -> Result<Value, String> {
    let model = &scenario["protagonistModel"];
    let profile = &model["languageProfile"];
    let primary = text(profile, "primaryCodeId")?;
    if !array(profile, "repertoire")?
        .iter()
        .any(|access| access["codeId"] == primary)
    {
        return Err("Initial code is outside the seat's repertoire".into());
    }
    let cycle = &scenario["behaviorCycle"];
    let valid = match cycle["modeled"].as_bool() {
        Some(true) => {
            cycle["initialPhase"].is_string()
                && array(cycle, "possiblePhases")?.contains(&cycle["initialPhase"])
        }
        Some(false) => cycle["initialPhase"].is_null(),
        None => false,
    };
    if !valid {
        return Err("Invalid initial behavior phase".into());
    }
    if !(40.0..=100.0).contains(&number(model, "discernmentBaseline")?)
        || !(0.0..=100.0).contains(&number(model, "enactmentBaseline")?)
    {
        return Err("Seat baselines out of range".into());
    }
    Ok(json!({
        "scenarioId": text(scenario, "id")?,
        "activeCodeId": primary,
        "entered": false, "completed": false, "sceneIndex": 0,
        "metrics": {
            "reach": 31, "heat": 12, "crossover": 2, "belief": 6, "consensus": 9,
            "provenance": 92, "verification": 4, "trust": 52, "coordination": 0,
            "blame": 12, "interpretiveGap": 14, "commonGround": 28, "threadFocus": 76,
            "discernment": model["discernmentBaseline"], "enactment": model["enactmentBaseline"]
        },
        "inboundEventIds": [], "localDecisionIds": [], "support": {},
        "fatigue": {"attentional": 0, "affective": 0, "relational": 0, "verification": 0, "efficacy": 0},
        "platformMinutes": 0, "behaviorPhase": cycle["initialPhase"]
    }))
}

struct Pulse<'a> {
    minute: u32,
    id: String,
    room: &'a str,
    scene: &'a Value,
}

/// The ordered schedule and complete directed graph are indexed once per night.
/// Receipts are always produced in authored room order.
struct Plan<'a> {
    id: &'a str,
    start: u32,
    scenarios: &'a [Value],
    routes: BTreeMap<(&'a str, &'a str), Route<'a>>,
    schedule: Vec<Pulse<'a>>,
}

impl<'a> Plan<'a> {
    fn new(pack: &'a Value) -> Result<Self, String> {
        let night = &pack["night"];
        let id = text(night, "id")?;
        let start = clock(text(night, "startTime")?)?;
        let scenarios = array(pack, "scenarios")?;
        let mut routes = BTreeMap::new();
        for link in array(night, "links")? {
            let edge = (
                text(link, "sourceScenarioId")?,
                text(link, "targetScenarioId")?,
            );
            routes.insert(edge, Route::read(link)?);
        }
        let mut schedule = Vec::new();
        for scenario in scenarios {
            let room = text(scenario, "id")?;
            for scene in array(scenario, "scenes")? {
                schedule.push(Pulse {
                    minute: offset(start, scene)?,
                    id: format!("pulse-{}", text(scene, "id")?),
                    room,
                    scene,
                });
            }
        }
        // v15 scene IDs are lowercase ASCII slugs. This tie break is independent
        // of the host locale and matches the authored simultaneous arrivals.
        schedule.sort_by(|a, b| a.minute.cmp(&b.minute).then_with(|| a.id.cmp(&b.id)));
        Ok(Self {
            id,
            start,
            scenarios,
            routes,
            schedule,
        })
    }

    fn deliver(
        &self,
        state: &mut State,
        room: &str,
        source: Source<'_>,
        event: &str,
    ) -> Result<Value, String> {
        let mut receipts = Vec::with_capacity(self.scenarios.len());
        for target in self.scenarios {
            let to = text(target, "id")?;
            let route = if to == room {
                None
            } else {
                Some(
                    self.routes
                        .get(&(room, to))
                        .ok_or("Missing cross-room link")?,
                )
            };
            receipts.push(effects::apply(
                state.room_mut(to)?,
                target,
                source,
                route,
                event,
            )?);
        }
        Ok(Value::Array(receipts))
    }

    fn advance(&self, state: &mut State, minute: u32) -> Result<(), String> {
        if minute < state.elapsed {
            return Err("Cannot rewind the shared clock".into());
        }
        // Every delivered pulse consumes exactly one element of this prefix.
        for pulse in self.schedule.iter().skip(state.ambient.len()) {
            if pulse.minute > minute {
                break;
            }
            let scene = pulse.scene;
            let source = Source::Pulse {
                scene,
                minute: pulse.minute,
            };
            let receipts = self.deliver(state, pulse.room, source, &pulse.id)?;
            let act = text(scene, "act")?.to_lowercase();
            let mut event = json!({
                "id": pulse.id, "atMinute": pulse.minute, "sourceScenarioId": pulse.room,
                "sourceSceneId": scene["id"], "sourceSeat": text(scene, "seat")?,
                "label": format!("{act} activity arrived before this seat chose"),
                "signal": text(scene, "interstitial")?
            });
            event["effects"] = receipts;
            state.ambient.push(event);
        }
        state.elapsed = minute;
        Ok(())
    }

    fn choose(
        &self,
        state: &mut State,
        room_id: &str,
        scene_id: &str,
        choice_id: &str,
    ) -> Result<(), String> {
        let scenario = self
            .scenarios
            .iter()
            .find(|item| item["id"] == room_id)
            .ok_or("Unknown room")?;
        let room = state.room_mut(room_id)?;
        if room["entered"] != true || room["completed"] == true {
            return Err("Choose in an entered, unfinished room".into());
        }
        let scenes = array(scenario, "scenes")?;
        let index = room["sceneIndex"].as_u64().ok_or("Invalid scene index")? as usize;
        let scene = scenes
            .get(index)
            .filter(|s| s["id"] == scene_id)
            .ok_or("Scene does not match the current beat")?;
        let choice = array(scene, "choices")?
            .iter()
            .find(|item| item["id"] == choice_id)
            .ok_or("Unknown choice for this scene")?;
        access::check(choice, room)?;
        if offset(self.start, scene)? > state.elapsed {
            return Err("Scene has not yet arrived".into());
        }

        let duration = choice["minutes"]
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .filter(|&v| v > 0)
            .ok_or("Invalid choice duration")?;
        let minute = state
            .elapsed
            .checked_add(duration)
            .ok_or("Choice exceeds clock range")?;
        let turn = state.decisions.len() + 1;
        let id = format!("{}-turn-{turn}-{choice_id}", self.id);

        // Scheduled activity during the choice arrives before its receipts.
        self.advance(state, minute)?;
        let active = state.room_mut(room_id)?;
        let code = access::code_transition(scenario, active, choice)?;
        let behavior = access::behavior_transition(scenario, active, choice)?;
        let source = Source::Choice {
            choice,
            transition: code.as_ref(),
        };
        let receipts = self.deliver(state, room_id, source, &id)?;

        let active = state.room_mut(room_id)?;
        active["sceneIndex"] = json!(index + 1);
        if index + 1 == scenes.len() {
            active["completed"] = Value::Bool(true);
            // Later pulses can still change the live room metrics.
            active["atCompletion"] = active["metrics"].clone();
        }
        active["localDecisionIds"]
            .as_array_mut()
            .ok_or("Missing local ledger")?
            .push(Value::String(id.clone()));

        let signal = if choice["availability"]["status"] == "locked" {
            "source-linked repair · path assembled across rooms"
        } else {
            text(choice, "signal")?
        };
        let mut decision = json!({
            "id": id, "turn": turn, "atMinute": minute,
            "sourceScenarioId": room_id, "sourceSceneId": scene_id, "sourceSeat": text(scene, "seat")?,
            "choiceId": choice_id, "choiceLabel": text(choice, "label")?,
            "intent": text(choice, "intent")?, "signal": signal,
            "minutes": duration, "relationalMove": choice["relationalMove"]
        });
        if let Some(diversion) = choice.get("conversationDiversion") {
            decision["conversationDiversion"] = diversion.clone();
        }
        if let Some(transition) = code {
            active["activeCodeId"] = transition["toCodeId"].clone();
            decision["codeTransition"] = transition;
        }
        if let Some(rule) = choice.get("lastResort") {
            decision["lastResort"] = rule.clone();
        }
        if let Some(transition) = behavior {
            active["behaviorPhase"] = transition["to"].clone();
            decision["behaviorTransition"] = transition;
        }
        decision["frameworkMoves"] = choice
            .get("frameworkMoves")
            .cloned()
            .unwrap_or_else(|| json!([]));
        decision["effects"] = receipts;
        state.decisions.push(decision);
        Ok(())
    }
}

#[derive(Default)]
struct State {
    elapsed: u32,
    rooms: Map<String, Value>,
    decisions: Vec<Value>,
    ambient: Vec<Value>,
}

impl State {
    fn room_mut(&mut self, id: &str) -> Result<&mut Value, String> {
        self.rooms.get_mut(id).ok_or_else(|| "Unknown room".into())
    }

    fn finish(self, seed: &Value) -> Value {
        let processed = self
            .ambient
            .iter()
            .map(|event| event["id"].clone())
            .collect();
        let mut state = json!({
            "seed": seed, "elapsedMinutes": self.elapsed, "turn": self.decisions.len()
        });
        state["rooms"] = Value::Object(self.rooms);
        state["decisions"] = Value::Array(self.decisions);
        state["ambientEvents"] = Value::Array(self.ambient);
        state["processedPulseIds"] = Value::Array(processed);
        state
    }
}

/// Replay validated pack data from minute zero. Failed actions never publish
/// partial changes or a partially consumed pulse schedule to callers.
pub fn simulate(pack: &Value, actions: &[Action]) -> Result<Value, String> {
    let plan = Plan::new(pack)?;
    let mut state = State::default();
    for scenario in plan.scenarios {
        let id = text(scenario, "id")?;
        state.rooms.insert(id.to_owned(), initial_room(scenario)?);
    }
    plan.advance(&mut state, 0)?;
    for action in actions {
        match action {
            Action::Enter { room } => state.room_mut(room)?["entered"] = Value::Bool(true),
            Action::Advance { minute } => plan.advance(&mut state, *minute)?,
            Action::Choose {
                room,
                scene,
                choice,
            } => plan.choose(&mut state, room, scene, choice)?,
        }
    }
    Ok(state.finish(&pack["seed"]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_clock_rolls_over_without_host_time_zone() {
        assert_eq!(clock("12:00 AM"), Ok(0));
        assert_eq!(clock("12:00 PM"), Ok(720));
        assert_eq!(offset(1437, &json!({"time":"12:06 AM"})), Ok(9));
        assert!(clock("12:60 AM").is_err());
        assert!(clock("13:40 PM").is_err());
    }
}
