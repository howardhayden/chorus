//! Eligibility is checked at selection time. Crossing pulses during the choice
//! can change a seat's load, but cannot retroactively veto an accepted action.

use super::{array, number, text};
use serde_json::{json, Value};

pub(super) fn check(choice: &Value, room: &Value) -> Result<(), String> {
    let availability = &choice["availability"];
    match text(availability, "status")? {
        "locked" => {
            let conditions = array(availability, "requires")?;
            if conditions.is_empty() {
                return Err("Locked choice is missing its conditions".into());
            }
            for condition in conditions {
                let system = text(condition, "system")?;
                let supported = room["support"][system]
                    .as_array()
                    .is_some_and(|ids| !ids.is_empty());
                if condition["currentlyMet"] != true && !supported {
                    return Err("Choice is locked by unmet conditions".into());
                }
            }
        }
        "available" => (),
        _ => return Err("Invalid choice availability".into()),
    }

    let floor = array(choice, "ethicsTags")?
        .iter()
        .any(|tag| tag == "non-amplification-floor");
    let required = choice
        .get("enactmentRequired")
        .map(|_| number(choice, "enactmentRequired"))
        .transpose()?
        .unwrap_or_default();
    let enactment = number(&room["metrics"], "enactment")?;
    if !floor && required > 0.0 && enactment < required {
        return Err("Choice requires more enactment than this seat has".into());
    }

    if let Some(rule) = choice.get("lastResort") {
        let mut total = 0.0;
        let mut peak = 0.0_f64;
        for kind in [
            "attentional",
            "affective",
            "relational",
            "verification",
            "efficacy",
        ] {
            let load = number(&room["fatigue"], kind)?;
            total += load;
            peak = peak.max(load);
        }
        if number(&room["metrics"], "discernment")? < number(rule, "minimumDiscernment")?
            || enactment > number(rule, "maximumEnactment")?
            || total < number(rule, "minimumCompositeFatigue")?
            || peak < number(rule, "minimumDominantFatigue")?
        {
            return Err("Last resort is unavailable at this load".into());
        }
    }
    Ok(())
}

pub(super) fn code_transition(
    scenario: &Value,
    room: &Value,
    choice: &Value,
) -> Result<Option<Value>, String> {
    let Some(action) = choice.get("codeAction") else {
        return Ok(None);
    };
    let profile = &scenario["protagonistModel"]["languageProfile"];
    let repertoire = array(profile, "repertoire")?;
    let from = text(room, "activeCodeId")?;
    let to = text(action, "toCodeId")?;
    for id in [from, to] {
        if !repertoire.iter().any(|entry| entry["codeId"] == id) {
            return Err("Code transition is outside the seat's repertoire".into());
        }
    }
    let mode = text(action, "mode")?;
    let changed = from != to;
    let realized = match (changed, mode) {
        (true, "maintain") => "switch",
        (false, "switch") => "maintain",
        (_, "switch" | "maintain" | "bridge") => mode,
        _ => return Err("Invalid code transition mode".into()),
    };
    let reason = if !changed && mode == "switch" {
        "The active register already matched the represented audience and purpose."
    } else {
        text(action, "switchReason")?
    };
    let load = action["switchLoad"]
        .as_object()
        .ok_or("Missing switch load")?;
    Ok(Some(json!({
        "fromCodeId": from,
        "toCodeId": to,
        "mode": realized,
        "audienceContext": text(action, "audienceContext")?,
        "intendedFunction": text(action, "intendedFunction")?,
        "switchReason": reason,
        "switchLoad": if changed { Value::Object(load.clone()) } else { json!({}) },
    })))
}

const PHASES: [&str; 7] = [
    "calm",
    "trigger",
    "escalation",
    "higher-escalation",
    "crisis",
    "de-escalation",
    "recovery",
];

pub(super) fn behavior_transition(
    scenario: &Value,
    room: &Value,
    choice: &Value,
) -> Result<Option<Value>, String> {
    let cycle = &scenario["behaviorCycle"];
    if cycle["modeled"] == false {
        return Ok(None);
    }
    let from = text(room, "behaviorPhase")?;
    let movement = text(choice, "behaviorMove")?;
    let phases = array(cycle, "possiblePhases")?;
    let allowed = |phase: &str| phases.iter().any(|id| id == phase);
    let current = PHASES
        .iter()
        .position(|&p| p == from)
        .ok_or("Invalid behavior phase")?;
    if !allowed(from) {
        return Err("Phase is outside the seat's behavior cycle".into());
    }
    let to = match movement {
        "surge" if allowed("crisis") => "crisis",
        "intensify" if current >= 5 && allowed("trigger") => "trigger",
        "intensify" => PHASES
            .iter()
            .take(5)
            .skip(current + 1)
            .copied()
            .find(|phase| allowed(phase))
            .unwrap_or(from),
        "contain" | "settle" if (2..=4).contains(&current) && allowed("de-escalation") => {
            "de-escalation"
        }
        "contain" | "settle" if from == "de-escalation" && allowed("recovery") => "recovery",
        "settle" if from == "trigger" && allowed("calm") => "calm",
        "settle" if from == "trigger" && allowed("de-escalation") => "de-escalation",
        "hold" | "surge" | "contain" | "settle" => from,
        _ => return Err("Invalid behavior move".into()),
    };
    let reason = match movement {
        "surge" => "Extreme modeled load made an extraordinary, high-cost break from the seat's ordinary boundary available.",
        "intensify" => "The choice narrowed options around threat, status, loyalty, or urgency and increased behavioral pressure.",
        "hold" => "The choice maintained the present level of behavioral pressure without presuming movement.",
        _ if to == "recovery" => "A second stabilizing move after de-escalation began rebuilding ordinary capacity and relationships.",
        _ => "The choice interrupted further escalation; interruption does not imply that recovery is complete.",
    };
    Ok(Some(
        json!({ "from": from, "to": to, "move": movement, "reason": reason }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_room_support_and_enactment_are_independent() {
        let mut choice = json!({
            "availability": {"status": "locked", "requires": [{"system":"source", "currentlyMet":false}]},
            "enactmentRequired": 30, "ethicsTags": []
        });
        let mut room = json!({"support": {}, "metrics":{"enactment":30}});
        assert!(check(&choice, &room).is_err());
        room["support"]["source"] = json!(["event-1"]);
        assert!(check(&choice, &room).is_ok());
        room["metrics"]["enactment"] = json!(5);
        assert!(check(&choice, &room).is_err());
        choice["ethicsTags"] = json!(["non-amplification-floor"]);
        assert!(check(&choice, &room).is_ok());
    }

    #[test]
    fn last_resort_requires_all_four_thresholds() {
        let choice = json!({
            "availability": {"status": "available"}, "ethicsTags": [],
            "lastResort": {"minimumDiscernment": 90, "maximumEnactment": 10,
                           "minimumCompositeFatigue": 160, "minimumDominantFatigue": 80}
        });
        let room = json!({"metrics":{"enactment":10,"discernment":90},
            "fatigue":{"attentional":80,"affective":20,"relational":20,"verification":20,"efficacy":20}});
        assert!(check(&choice, &room).is_ok());
        for (name, value) in [
            ("minimumDiscernment", 91),
            ("maximumEnactment", 9),
            ("minimumCompositeFatigue", 161),
            ("minimumDominantFatigue", 81),
        ] {
            let mut stricter = choice.clone();
            stricter["lastResort"][name] = json!(value);
            assert!(check(&stricter, &room).is_err());
        }
    }

    #[test]
    fn moves_follow_the_modeled_subset() {
        let scenario = json!({"behaviorCycle": {
            "modeled":true, "possiblePhases":["trigger","escalation","de-escalation","recovery"]
        }});
        for (from, movement, to) in [
            ("escalation", "surge", "escalation"),
            ("trigger", "settle", "de-escalation"),
            ("escalation", "contain", "de-escalation"),
            ("de-escalation", "contain", "recovery"),
            ("recovery", "intensify", "trigger"),
        ] {
            let transition = behavior_transition(
                &scenario,
                &json!({"behaviorPhase":from}),
                &json!({"behaviorMove":movement}),
            )
            .unwrap()
            .unwrap();
            assert_eq!(transition["to"], to);
        }
    }
}
