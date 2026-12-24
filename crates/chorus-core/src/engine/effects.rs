//! One local or cross-room effect. Keep calculation order aligned with the
//! generator v15 reference, including fatigue summation and reach rounding.
use super::{array, number, text};
use serde_json::{json, Value};

#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    Pulse {
        scene: &'a Value,
        minute: u32,
    },
    Choice {
        choice: &'a Value,
        transition: Option<&'a Value>,
    },
}

pub(super) struct Route<'a> {
    link: &'a Value,
    direct: bool,
    strength: f64,
    relevant: &'static [&'static str],
}

impl<'a> Route<'a> {
    pub(super) fn read(link: &'a Value) -> Result<Self, String> {
        let direct = match (
            link["layer"].as_str(),
            link["semantic"].as_str(),
            link["carrier"]["kind"].as_str(),
        ) {
            (Some("ambient"), Some("ambient"), None)
                if link.get("carrier").is_none() && link.get("compatibilityBasis").is_none() =>
            {
                false
            }
            (Some("direct"), Some("content"), Some("shared-channel")) => {
                text(&link["carrier"], "channel")?;
                true
            }
            (Some("direct"), Some("format"), Some("artifact-format")) => {
                text(&link["carrier"], "artifact")?;
                true
            }
            _ => return Err("incompatible link layer, semantic or carrier".into()),
        };
        let strength = number(link, "strength")?;
        if !(0.38..=0.82).contains(&strength) {
            return Err("cross-room strength outside generator bounds".into());
        }
        if direct {
            text(link, "compatibilityBasis")?;
        }
        for key in ["id", "vagueCue", "revealedCue"] {
            text(link, key)?;
        }
        for system in array(link, "repairCapacity")? {
            if !matches!(
                system.as_str(),
                Some(
                    "source"
                        | "evidence"
                        | "relationship"
                        | "institution"
                        | "distribution"
                        | "time"
                )
            ) {
                return Err("invalid repair capacity".into());
            }
        }
        Ok(Self {
            link,
            direct,
            strength,
            relevant: relevant_metrics(&link["mechanism"])?,
        })
    }

    fn ambient_scale(&self) -> f64 {
        self.strength * if self.direct { 0.12 } else { 0.055 }
    }

    fn can_carry(&self, choice: &Value) -> Result<bool, String> {
        let delivery = &choice["delivery"];
        let outward = match delivery["scope"].as_str() {
            Some("shared" | "public") => true,
            Some("private" | "withheld") => false,
            _ => return Err("invalid delivery scope".into()),
        };
        let matches = match delivery["carriage"].as_str() {
            Some("none") => false,
            Some("content-and-format") => true,
            Some(kind @ ("content" | "format")) => self.link["semantic"] == kind,
            _ => return Err("invalid delivery carriage".into()),
        };
        Ok(self.direct && outward && matches)
    }
}

// Partial metric records have already been checked. An absent key is a zero delta.
fn delta(object: &Value, key: &str) -> f64 {
    object[key].as_f64().unwrap_or_default()
}

fn relevant_metrics(mechanism: &Value) -> Result<&'static [&'static str], String> {
    Ok(match mechanism.as_str() {
        Some("shared-audience") => &[
            "consensus",
            "belief",
            "crossover",
            "interpretiveGap",
            "threadFocus",
        ],
        Some("format-imitation") => &[
            "heat",
            "crossover",
            "provenance",
            "interpretiveGap",
            "threadFocus",
        ],
        Some("attention-market") => &[
            "heat",
            "consensus",
            "coordination",
            "enactment",
            "threadFocus",
        ],
        Some("institutional-load") => &["verification", "trust", "provenance", "heat", "enactment"],
        Some("trust-carryover") => &["trust", "crossover", "belief", "consensus", "blame"],
        Some("ambient-ranking") => &[
            "heat",
            "consensus",
            "crossover",
            "commonGround",
            "threadFocus",
        ],
        Some("attribution-carryover") => &["blame", "interpretiveGap", "trust", "consensus"],
        Some("code-collision") => &["interpretiveGap", "commonGround", "heat", "crossover"],
        Some("model-collision") => &["interpretiveGap", "commonGround", "trust", "threadFocus"],
        _ => return Err("invalid link mechanism".into()),
    })
}

fn projected(source: &Value, relevant: &[&str], scale: f64) -> Value {
    let mut effects = json!({});
    for &key in relevant {
        let raw = delta(source, key);
        if raw != 0.0 {
            effects[key] = json!((raw.abs() * scale).max(0.25).copysign(raw));
        }
    }
    if effects.as_object().is_some_and(|map| map.is_empty()) {
        let repair =
            delta(source, "verification") + delta(source, "provenance") + delta(source, "trust")
                - delta(source, "heat").max(0.0)
                - delta(source, "consensus").max(0.0);
        effects["heat"] = json!(if repair >= 2.0 { -0.5 } else { 0.5 });
    }
    effects
}

fn support(choice: &Value, link: &Value) -> Result<Vec<&'static str>, String> {
    let mut emitted = Vec::new();
    if !choice["conversationDiversion"].is_null() {
        return Ok(emitted);
    }
    let effects = &choice["effects"];
    let tags = array(choice, "ethicsTags")?;
    let tagged = |key: &str| tags.iter().any(|tag| tag == key);
    let unlock = tagged("distributed-unlock");
    let provenance = delta(effects, "provenance");
    // Insertion order is observable in the audit trail, including systems
    // contributed only by the final distributed unlock.
    if provenance >= 3.0 {
        emitted.push("source");
    }
    if delta(effects, "verification") >= 5.0 {
        emitted.push("evidence");
    }
    if delta(effects, "trust") >= 2.0 {
        emitted.push("relationship");
    }
    if unlock || tagged("institutional-constraint") || tagged("reachable-repair") {
        emitted.push("institution");
    }
    if unlock || (delta(effects, "crossover") >= 5.0 && provenance > 0.0) {
        emitted.push("distribution");
    }
    if unlock {
        for system in [
            "source",
            "evidence",
            "institution",
            "relationship",
            "distribution",
        ] {
            if !emitted.contains(&system) {
                emitted.push(system);
            }
        }
    }
    let capacity = array(link, "repairCapacity")?;
    emitted.retain(|system| capacity.iter().any(|item| item == *system));
    Ok(emitted)
}

#[derive(Default)]
struct Effect {
    metrics: Value,
    background: f64,
    avoided: f64,
    applied: f64,
    selected: bool,
    systems: Vec<&'static str>,
}

fn calculate(
    current: &Value,
    ceiling: f64,
    source: Source<'_>,
    route: Option<&Route<'_>>,
) -> Result<Effect, String> {
    let input = match source {
        Source::Pulse { scene, .. } => &scene["autonomous"],
        Source::Choice { choice, .. } => &choice["effects"],
    };
    let values = input.as_object().ok_or("missing effect metrics")?;
    for (key, value) in values {
        let bounds = if key == "reach" {
            -500.0..=1000.0
        } else {
            -30.0..=30.0
        };
        if current.get(key).is_none() || !value.as_f64().is_some_and(|n| bounds.contains(&n)) {
            return Err(format!("unknown or out-of-bounds effect {key}"));
        }
    }
    let saturation = (number(current, "reach")? / ceiling.max(1.0)).clamp(0.0, 1.0);
    let marginal = (1.0 - saturation * 0.74).clamp(0.2, 1.0);
    let raw = delta(input, "reach");
    let mut effect = Effect::default();
    match (source, route) {
        (Source::Pulse { .. }, None) => {
            effect.metrics = json!({});
            for key in values.keys() {
                let change = delta(input, key);
                if key != "reach" && change != 0.0 {
                    effect.metrics[key] = json!(change * 0.42);
                }
            }
            effect.applied = (raw * 0.42 * marginal).round().max(0.0);
        }
        (Source::Pulse { .. }, Some(route)) => {
            let scale = route.ambient_scale();
            effect.metrics = projected(input, route.relevant, scale);
            if raw > 0.0 {
                effect.applied = (raw * scale * 0.42 * marginal).round().max(1.0);
            }
        }
        (Source::Choice { choice, .. }, None) => {
            effect.metrics = input.clone();
            effect.applied = (raw.max(0.0) * marginal).round();
            if raw < 0.0 {
                effect.avoided = -raw;
            }
            let rate =
                18.0 + number(current, "heat")? * 0.72 + number(current, "crossover")? * 0.24;
            effect.background =
                ((number(choice, "minutes")? * rate * marginal).round() - effect.avoided).max(0.0);
        }
        (Source::Choice { choice, .. }, Some(route)) => {
            let scale = route.strength * if route.direct { 0.34 } else { 0.16 };
            effect.metrics = projected(input, route.relevant, scale);
            let compatible = route.can_carry(choice)?;
            if raw > 0.0 && (!route.direct || compatible) {
                let weight = if route.direct { 0.09 } else { 0.035 };
                effect.applied = (raw * route.strength * weight * marginal).round().max(1.0);
            } else if raw < 0.0 {
                effect.avoided = (raw.abs() * route.strength * 0.05).round().max(1.0);
            }
            let rate = 3.2 + number(current, "heat")? * 0.08 + number(current, "crossover")? * 0.05;
            effect.background =
                ((number(choice, "minutes")? * rate * marginal).round() - effect.avoided).max(0.0);
            effect.selected =
                compatible && (effect.applied > 0.0 || delta(&effect.metrics, "crossover") > 0.0);
            effect.systems = support(choice, route.link)?;
        }
    }
    effect.metrics["reach"] = json!(effect.applied);
    Ok(effect)
}

// Number(value.toFixed(2)) rounds the original binary value. If multiplication
// itself rounded up to a half cent, recover the sign of the discarded fraction.
fn to_hundredths(value: f64) -> f64 {
    let cents = value.abs() * 100.0;
    let rounded = if cents.fract() == 0.5 && value.abs().mul_add(100.0, -cents) < 0.0 {
        cents.floor()
    } else {
        cents.round()
    };
    (rounded / 100.0).copysign(value)
}

fn apply_fatigue(
    fatigue: &mut Value,
    source: Source<'_>,
    route: Option<&Route<'_>>,
) -> Result<f64, String> {
    let (load, switch) = match source {
        Source::Choice { choice, transition } => {
            (&choice["fatigueLoad"], transition.map(|t| &t["switchLoad"]))
        }
        Source::Pulse { scene, .. } => (&scene["platformLoad"], None),
    };
    for record in [Some(load), switch].into_iter().flatten() {
        for (key, raw) in record.as_object().ok_or("invalid fatigue load")? {
            if fatigue.get(key).is_none()
                || !raw.as_f64().is_some_and(|v| (0.0..=100.0).contains(&v))
            {
                return Err(format!("invalid fatigue value {key}"));
            }
        }
    }
    let mut total = 0.0;
    if route.is_none() && matches!(source, Source::Choice { .. }) {
        // Local decisions accumulate the two loads in the room's fixed order.
        for (key, current) in fatigue.as_object_mut().ok_or("invalid fatigue")? {
            let extra = switch.map_or(0.0, |s| delta(s, key));
            let amount = (delta(load, key) + extra).clamp(0.0, 100.0);
            total += amount;
            *current =
                json!((current.as_f64().ok_or("invalid fatigue")? + amount).clamp(0.0, 100.0));
        }
    } else {
        // The other three cases sum the load in its authored insertion order.
        for (key, raw) in load.as_object().ok_or("invalid fatigue load")? {
            let amount = raw.as_f64().ok_or("invalid fatigue")?;
            let amount = route.map_or(amount, |r| to_hundredths(amount * r.ambient_scale()));
            total += amount;
            fatigue[key] = json!((number(fatigue, key)? + amount).clamp(0.0, 100.0));
        }
    }
    Ok(total)
}

pub(super) fn apply(
    room: &mut Value,
    scenario: &Value,
    source: Source<'_>,
    route: Option<&Route<'_>>,
    event_id: &str,
) -> Result<Value, String> {
    let link = route.map(|route| route.link);
    let effect = calculate(
        &room["metrics"],
        number(scenario, "audienceCeiling")?,
        source,
        route,
    )?;
    let multiplier = match scenario["protagonistModel"]["prosocialOrientation"].as_str() {
        Some("strong") => 0.11,
        Some("mixed") => 0.075,
        Some("instrumental") => 0.025,
        _ => return Err("invalid prosocial orientation".into()),
    };
    let total = apply_fatigue(&mut room["fatigue"], source, route)?;
    for (key, current) in room["metrics"].as_object_mut().ok_or("invalid metrics")? {
        let old = current.as_f64().ok_or("invalid metric")?;
        let next = old + delta(&effect.metrics, key);
        *current = json!(match key.as_str() {
            "reach" => (next + effect.background).max(0.0),
            "belief" => next.clamp(4.0, 100.0),
            "discernment" => old.max(next.clamp(40.0, 100.0)),
            "enactment" => (next.clamp(0.0, 100.0) - total * multiplier).clamp(0.0, 100.0),
            _ => next.clamp(0.0, 100.0),
        });
    }
    let mut receipt = json!({
        "targetScenarioId": scenario["id"],
        "scope": if link.is_some() { "cross-room" } else { "local" },
    });
    if let Some(link) = link {
        receipt["linkId"] = link["id"].clone();
        for key in ["layer", "semantic", "mechanism"] {
            receipt[key] = link[key].clone();
        }
        room["inboundEventIds"]
            .as_array_mut()
            .ok_or("invalid inbound log")?
            .push(json!(event_id));
        for &system in &effect.systems {
            let support = room["support"].as_object_mut().ok_or("invalid support")?;
            support
                .entry(system)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .ok_or("invalid support log")?
                .push(json!(event_id));
        }
    } else {
        let minutes = match source {
            Source::Pulse { minute, .. } => (f64::from(minute) / 12.0).round().max(2.0),
            Source::Choice { choice, .. } => number(choice, "minutes")?,
        };
        room["platformMinutes"] = json!(number(room, "platformMinutes")? + minutes);
    }
    receipt["metrics"] = effect.metrics;
    receipt["backgroundReach"] = json!(effect.background);
    receipt["avoidedReach"] = json!(effect.avoided);
    receipt["appliedReach"] = json!(effect.applied);
    receipt["selectedCarriage"] = json!(effect.selected);
    receipt["selectedCarriageReach"] = json!(if effect.selected { effect.applied } else { 0.0 });
    receipt["supportAdded"] = json!(effect.systems);
    if let Some(link) = link {
        for key in ["vagueCue", "revealedCue"] {
            receipt[key] = link[key].clone();
        }
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hundredths_follow_javascript_even_near_half_cents() {
        assert_eq!(to_hundredths(0.125), 0.13);
        assert_eq!(to_hundredths(0.145), 0.14);
        assert_eq!(to_hundredths(2.675), 2.67);
        assert_eq!(to_hundredths(0.155), 0.15);
    }

    #[test]
    fn repair_support_respects_order_capacity_and_diversions() {
        let mut choice = json!({"ethicsTags":["distributed-unlock"], "effects":{"trust":3}});
        let link = json!({"repairCapacity":["distribution", "institution", "relationship"]});
        assert_eq!(
            support(&choice, &link).unwrap(),
            ["relationship", "institution", "distribution"]
        );
        choice["conversationDiversion"] = json!({});
        assert!(support(&choice, &link).unwrap().is_empty());
    }

    #[test]
    fn private_or_incompatible_paths_have_only_background_reach() {
        let mut link = json!({
            "id":"link", "strength":0.5, "layer":"direct", "semantic":"content",
            "carrier":{"kind":"shared-channel", "channel":"group"},
            "compatibilityBasis":"same group", "mechanism":"shared-audience",
            "repairCapacity":[], "vagueCue":"A", "revealedCue":"B"
        });
        let route = Route::read(&link).unwrap();
        let current = json!({"reach":31, "heat":12, "crossover":2});
        for (scope, carriage, selected) in [
            ("private", "content", false),
            ("public", "format", false),
            ("withheld", "content-and-format", false),
            ("shared", "content", true),
        ] {
            let choice = json!({"delivery":{"scope":scope, "carriage":carriage},
                "effects":{"reach":120}, "minutes":4, "ethicsTags":[]});
            let source = Source::Choice {
                choice: &choice,
                transition: None,
            };
            let effect = calculate(&current, 5000.0, source, Some(&route)).unwrap();
            assert_eq!(effect.selected, selected);
            assert_eq!(effect.applied > 0.0, selected);
            assert!(effect.background > 0.0);
        }
        link["semantic"] = json!("format");
        assert!(Route::read(&link).is_err());
    }
}
