//! `player` inventory and permission/potion placeholders.

use crate::{ItemSnapshot, PapiConfig, PlayerSnapshot};

pub(crate) fn resolve_inventory(
    player: &PlayerSnapshot,
    key: &str,
    config: &PapiConfig,
) -> Option<String> {
    match key {
        "item_in_hand" => Some(item_field(player.item_in_hand.as_ref(), |item| {
            item.material.clone()
        })),
        "item_in_hand_name" => Some(item_field(player.item_in_hand.as_ref(), |item| {
            display_name(item)
        })),
        "item_in_hand_data" => Some(item_field(player.item_in_hand.as_ref(), |item| {
            item.custom_model_data.to_string()
        })),
        "item_in_hand_durability" => Some(item_field(player.item_in_hand.as_ref(), |item| {
            item.durability.to_string()
        })),
        "item_in_offhand" => Some(item_field(player.item_in_offhand.as_ref(), |item| {
            item.material.clone()
        })),
        "item_in_offhand_name" => Some(item_field(player.item_in_offhand.as_ref(), |item| {
            display_name(item)
        })),
        "item_in_offhand_data" => Some(item_field(player.item_in_offhand.as_ref(), |item| {
            item.custom_model_data.to_string()
        })),
        "item_in_offhand_durability" => Some(item_field(player.item_in_offhand.as_ref(), |item| {
            item.durability.to_string()
        })),
        "empty_slots" => Some(player.empty_slots.to_string()),
        "has_empty_slot" => Some(config.boolean(player.empty_slots > 0)),
        _ => armor(player, key).or_else(|| enchant(player, key)),
    }
}

fn item_field(item: Option<&ItemSnapshot>, field: impl Fn(&ItemSnapshot) -> String) -> String {
    item.map(field).unwrap_or_else(|| "AIR".to_string())
}

fn display_name(item: &ItemSnapshot) -> String {
    if item.display_name.is_empty() {
        item.material.clone()
    } else {
        item.display_name.clone()
    }
}

fn armor(player: &PlayerSnapshot, key: &str) -> Option<String> {
    let rest = key.strip_prefix("armor_")?;
    let (slot, field) = rest.rsplit_once('_')?;
    let index = match slot {
        "helmet" => 0,
        "chestplate" => 1,
        "leggings" => 2,
        "boots" => 3,
        _ => return None,
    };
    let item = player.armor[index].as_ref();

    match field {
        "name" => Some(item_field(item, display_name)),
        "data" => Some(item_field(item, |item| item.custom_model_data.to_string())),
        "durability" => Some(item_field(item, |item| item.durability.to_string())),
        _ => None,
    }
}

fn enchant(player: &PlayerSnapshot, key: &str) -> Option<String> {
    let rest = key.strip_prefix("item_in_hand_level_")?;
    Some(enchant_level(player.item_in_hand.as_ref(), rest))
}

fn enchant_level(item: Option<&ItemSnapshot>, name: &str) -> String {
    let Some(item) = item else {
        return "0".to_string();
    };

    item.enchantments
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, level)| level.to_string())
        .unwrap_or_else(|| "0".to_string())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn item(material: &str, durability: i16) -> ItemSnapshot {
        ItemSnapshot {
            material: material.to_string(),
            display_name: String::new(),
            amount: 1,
            durability,
            max_durability: 100,
            custom_model_data: 7,
            enchantments: BTreeMap::from([("sharpness".to_string(), 5)]),
        }
    }

    fn player() -> PlayerSnapshot {
        PlayerSnapshot {
            item_in_hand: Some(item("minecraft:diamond_sword", 10)),
            item_in_offhand: None,
            armor: [Some(item("minecraft:diamond_helmet", 20)), None, None, None],
            empty_slots: 3,
            ..PlayerSnapshot::default()
        }
    }

    #[test]
    fn player_hand_empty() {
        let config = PapiConfig::default();
        let mut player = player();
        player.item_in_hand = None;
        assert_eq!(
            resolve_inventory(&player, "item_in_hand", &config),
            Some("AIR".into())
        );
        assert_eq!(
            resolve_inventory(&player, "item_in_hand_durability", &config),
            Some("AIR".into())
        );
    }

    #[test]
    fn player_armor_durability() {
        let config = PapiConfig::default();
        assert_eq!(
            resolve_inventory(&player(), "armor_helmet_name", &config),
            Some("minecraft:diamond_helmet".into())
        );
        assert_eq!(
            resolve_inventory(&player(), "armor_helmet_durability", &config),
            Some("20".into())
        );
        assert_eq!(
            resolve_inventory(&player(), "armor_boots_durability", &config),
            Some("AIR".into())
        );
    }

    #[test]
    fn player_enchant_level() {
        let config = PapiConfig::default();
        assert_eq!(
            resolve_inventory(&player(), "item_in_hand_level_sharpness", &config),
            Some("5".into())
        );
        assert_eq!(
            resolve_inventory(&player(), "item_in_hand_level_smite", &config),
            Some("0".into())
        );
    }
}
