//! Small authored edits; shared candidate validation/history own acceptance.
use super::*;
use crate::asset::effects::{EffectOperation, EffectScope, LayerEffect, MAX_EFFECTS};

pub(super) fn apply(
    document: &mut Document,
    method: &str,
    params: &Value,
) -> Result<Value, String> {
    let set = id(params, "texture_set_id")?;
    let layer = id(params, "layer_id")?;
    let scope: EffectScope = parse(params, "scope")?;
    let allocated = if matches!(method, "asset.effect.add" | "asset.effect.duplicate") {
        Some(allocate(document)?)
    } else {
        None
    };
    let effects = scope.get_mut(asset_mut(document)?.layer_mut(set, layer)?);
    if allocated.is_some() && effects.len() >= MAX_EFFECTS {
        return Err("Effect stack supports at most 32 effects".into());
    }
    let selected = if method == "asset.effect.add" {
        let operation: EffectOperation = parse(params, "operation")?;
        let mut effect = LayerEffect::new(allocated.unwrap(), operation);
        update(&mut effect, params)?;
        effect.validate(scope)?;
        let selected = effect.id;
        effects.push(effect);
        selected
    } else {
        let target = id(params, "effect_id")?;
        let index = effects
            .iter()
            .position(|effect| effect.id == target)
            .ok_or("Unknown effect on this layer/scope")?;
        match method {
            "asset.effect.update" => {
                update(&mut effects[index], params)?;
                effects[index].validate(scope)?;
                target
            }
            "asset.effect.remove" => {
                effects.remove(index);
                target
            }
            "asset.effect.move" => {
                let destination: usize = parse(params, "destination")?;
                if destination >= effects.len() {
                    return Err("Effect destination is outside the stack".into());
                }
                let effect = effects.remove(index);
                effects.insert(destination, effect);
                target
            }
            "asset.effect.duplicate" => {
                let mut effect = effects[index].clone();
                effect.id = allocated.unwrap();
                effect.name = effect.name.chars().take(123).collect::<String>() + " copy";
                let selected = effect.id;
                effects.insert(index + 1, effect);
                selected
            }
            _ => return Err("Unknown effect edit".into()),
        }
    };
    Ok(json!({"selected_layer":layer,"effect_id":selected,"scope":scope}))
}
fn update(effect: &mut LayerEffect, params: &Value) -> Result<(), String> {
    update_field(&mut effect.name, params, "name")?;
    update_field(&mut effect.enabled, params, "enabled")?;
    update_field(&mut effect.opacity, params, "opacity")?;
    update_field(&mut effect.channels, params, "channels")?;
    update_field(&mut effect.operation, params, "operation")
}
