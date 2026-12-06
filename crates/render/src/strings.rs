//! The strings the renderer and the HUD draw, from upstream's translations
//! (`T.*`, [`crate::translations`]) in the current language.

use shapez_sim::Reward;

use crate::translations::t;

/// `enumHubGoalRewards`' value: the key under `storyRewards`.
fn reward_key(reward: Reward) -> &'static str {
    match reward {
        Reward::CutterAndTrash => "reward_cutter_and_trash",
        Reward::Rotator => "reward_rotator",
        Reward::Painter => "reward_painter",
        Reward::Mixer => "reward_mixer",
        Reward::Stacker => "reward_stacker",
        Reward::Balancer => "reward_balancer",
        Reward::Tunnel => "reward_tunnel",
        Reward::RotatorCcw => "reward_rotator_ccw",
        Reward::Rotator180 => "reward_rotator_180",
        Reward::MinerChainable => "reward_miner_chainable",
        Reward::UndergroundBeltTier2 => "reward_underground_belt_tier_2",
        Reward::BeltReader => "reward_belt_reader",
        Reward::Splitter => "reward_splitter",
        Reward::CutterQuad => "reward_cutter_quad",
        Reward::PainterDouble => "reward_painter_double",
        Reward::Storage => "reward_storage",
        Reward::Merger => "reward_merger",
        Reward::WiresPainterAndLevers => "reward_wires_painter_and_levers",
        Reward::Display => "reward_display",
        Reward::ConstantSignal => "reward_constant_signal",
        Reward::LogicGates => "reward_logic_gates",
        Reward::VirtualProcessing => "reward_virtual_processing",
        Reward::Filter => "reward_filter",
        Reward::DemoEnd => "reward_demo_end",
        Reward::Blueprints => "reward_blueprints",
        Reward::Freeplay => "reward_freeplay",
        Reward::NoReward => "no_reward",
        Reward::NoRewardFreeplay => "no_reward_freeplay",
    }
}

/// `T.storyRewards[reward].title`.
pub fn reward_title(reward: Reward) -> String {
    t(&format!("storyRewards.{}.title", reward_key(reward)))
}

/// `T.storyRewards[reward].desc` as plain text: markup dropped, each
/// `<br>` a line break.
pub fn reward_description(reward: Reward) -> String {
    plain_text(&reward_description_html(reward))
}

/// `T.storyRewards[reward].desc` as written (`<strong>`, `<br>`).
pub fn reward_description_html(reward: Reward) -> String {
    t(&format!("storyRewards.{}.desc", reward_key(reward)))
}

/// Rich text as plain text: `<br>` (any spelling) breaks the line, other
/// tags are dropped, the spaces around a break with it.
pub fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let tag = rest[start + 1..start + end]
            .trim()
            .trim_end_matches('/')
            .trim()
            .to_ascii_lowercase();
        if tag == "br" {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push('\n');
            rest = rest[start + end + 1..].trim_start_matches(' ');
        } else {
            rest = &rest[start + end + 1..];
        }
    }
    out.push_str(rest);
    out
}

/// `T.buildings.hub.*`.
pub fn hub_deliver() -> String {
    t("buildings.hub.deliver")
}
pub fn hub_to_unlock() -> String {
    t("buildings.hub.toUnlock")
}
pub fn hub_level_shortcut() -> String {
    t("buildings.hub.levelShortcut")
}
pub fn hub_end_of_demo() -> String {
    t("buildings.hub.endOfDemo")
}

/// `T.ingame.statistics.shapesDisplayUnits.second`.
pub fn shapes_per_second() -> String {
    t("ingame.statistics.shapesDisplayUnits.second")
}

/// `UpgradeId`'s key under `shopUpgrades`.
fn upgrade_key(id: shapez_sim::levels::UpgradeId) -> &'static str {
    use shapez_sim::levels::UpgradeId;
    match id {
        UpgradeId::Belt => "belt",
        UpgradeId::Miner => "miner",
        UpgradeId::Processors => "processors",
        UpgradeId::Painting => "painting",
    }
}

/// `T.shopUpgrades[id].name`.
pub fn upgrade_name(id: shapez_sim::levels::UpgradeId) -> String {
    t(&format!("shopUpgrades.{}.name", upgrade_key(id)))
}

/// `T.shopUpgrades[id].description`.
pub fn upgrade_description(id: shapez_sim::levels::UpgradeId) -> String {
    t(&format!("shopUpgrades.{}.description", upgrade_key(id)))
}

/// `T.ingame.shop.*`.
pub fn shop_title() -> String {
    t("ingame.shop.title")
}
pub fn shop_button_unlock() -> String {
    t("ingame.shop.buttonUnlock")
}
pub fn shop_tier() -> String {
    t("ingame.shop.tier")
}
pub fn shop_maximum_level() -> String {
    t("ingame.shop.maximumLevel")
}

/// `T.ingame.levelCompleteNotification.*`.
pub fn level_title() -> String {
    t("ingame.levelCompleteNotification.levelTitle")
}
pub fn level_completed() -> String {
    t("ingame.levelCompleteNotification.completed")
}
pub fn level_unlock_text() -> String {
    t("ingame.levelCompleteNotification.unlockText")
}
pub fn level_button_next() -> String {
    t("ingame.levelCompleteNotification.buttonNextLevel")
}

/// `T.ingame.notifications.*`.
pub fn notification_new_upgrade() -> String {
    t("ingame.notifications.newUpgrade")
}
pub fn notification_game_saved() -> String {
    t("ingame.notifications.gameSaved")
}
pub fn notification_freeplay_level_complete() -> String {
    t("ingame.notifications.freeplayLevelComplete")
}

/// `T.ingame.waypoints.hub`: the hub's row in the waypoint list.
pub fn waypoints_hub() -> String {
    t("ingame.waypoints.hub")
}

/// `T.ingame.keybindingsOverlay[id]`.
pub fn keybindings_overlay(id: &str) -> String {
    t(&format!("ingame.keybindingsOverlay.{id}"))
}

/// `T.ingame.blueprintPlacer.cost`.
pub fn blueprint_cost() -> String {
    t("ingame.blueprintPlacer.cost")
}

/// `T.ingame.interactiveTutorial`: the tutorial panel's title and hints, in
/// upstream's rich text (`<strong>` and `<br>` only).
pub mod interactive_tutorial {
    use crate::translations::{has, t};

    pub fn title() -> String {
        t("ingame.interactiveTutorial.title")
    }
    pub fn hold_and_drag() -> String {
        t("ingame.interactiveTutorial.hints.1_2_hold_and_drag")
    }

    /// The hint text for a hint id (`1_1_extractor`, ...).
    pub fn hint(id: &str) -> Option<String> {
        let path = format!("ingame.interactiveTutorial.hints.{id}");
        has(&path).then(|| t(&path))
    }
}

/// `T.dialogs`.
pub mod dialogs {
    use crate::translations::t;

    pub fn mass_delete_confirm_title() -> String {
        t("dialogs.massDeleteConfirm.title")
    }
    pub fn mass_delete_confirm_desc() -> String {
        t("dialogs.massDeleteConfirm.desc")
    }
    pub fn mass_cut_confirm_title() -> String {
        t("dialogs.massCutConfirm.title")
    }
    pub fn mass_cut_confirm_desc() -> String {
        t("dialogs.massCutConfirm.desc")
    }
    pub fn blueprints_not_unlocked_title() -> String {
        t("dialogs.blueprintsNotUnlocked.title")
    }
    pub fn blueprints_not_unlocked_desc() -> String {
        t("dialogs.blueprintsNotUnlocked.desc")
    }
}

/// `T.ingame.settingsMenu`.
pub mod settings_menu {
    use crate::translations::t;

    pub fn playtime() -> String {
        t("ingame.settingsMenu.playtime")
    }
    pub fn buildings_placed() -> String {
        t("ingame.settingsMenu.buildingsPlaced")
    }
    pub fn belts_placed() -> String {
        t("ingame.settingsMenu.beltsPlaced")
    }
}

/// `T.ingame.statistics`.
pub mod statistics {
    use crate::translations::t;

    pub fn title() -> String {
        t("ingame.statistics.title")
    }
    /// `dataSources[source].title` / `.description` (`stored`, `produced`,
    /// `delivered`).
    pub fn source_title(source: &str) -> String {
        t(&format!("ingame.statistics.dataSources.{source}.title"))
    }
    pub fn source_description(source: &str) -> String {
        t(&format!(
            "ingame.statistics.dataSources.{source}.description"
        ))
    }
    pub fn no_shapes_produced() -> String {
        t("ingame.statistics.noShapesProduced")
    }
    /// `shapesDisplayUnits`: second, minute, hour.
    pub fn display_unit(index: usize) -> String {
        let unit = ["second", "minute", "hour"][index];
        t(&format!("ingame.statistics.shapesDisplayUnits.{unit}"))
    }
}

/// `T.global.time.xMinutes`.
pub fn x_minutes() -> String {
    t("global.time.xMinutes")
}

/// `T.settings` and the screens it links to.
pub mod settings {
    use crate::translations::t;

    pub fn title() -> String {
        t("settings.title")
    }
    pub fn build_date() -> String {
        t("settings.buildDate")
    }
    pub fn tickrate_hz() -> String {
        t("settings.tickrateHz")
    }
    pub fn range_slider_percentage() -> String {
        t("settings.rangeSliderPercentage")
    }
    pub fn version_dev() -> String {
        t("settings.versionBadges.dev")
    }
    pub fn version_prod() -> String {
        t("settings.versionBadges.prod")
    }
    pub fn keybindings() -> String {
        t("keybindings.title")
    }
    pub fn mods() -> String {
        t("mods.title")
    }
    pub fn about() -> String {
        t("about.title")
    }
    /// Upstream's markup has this one in English (`settings.js`).
    pub const PRIVACY: &str = "Privacy Policy";
    pub fn restart_required_title() -> String {
        t("dialogs.restartRequired.title")
    }
    pub fn restart_required_text() -> String {
        t("dialogs.restartRequired.text")
    }

    /// `T.settings.categories[id]`.
    pub fn category(id: &str) -> String {
        t(&format!("settings.categories.{id}"))
    }

    /// `T.settings.labels[id]`: title and description.
    pub fn label(id: &str) -> (String, String) {
        (
            t(&format!("settings.labels.{id}.title")),
            t(&format!("settings.labels.{id}.description")),
        )
    }

    /// An enum setting's option text (`textGetter`), for the settings
    /// whose texts are translated.
    pub fn option(id: &str, value: &str) -> Option<String> {
        let group = match id {
            "uiScale" => "scales",
            "autosaveInterval" => "intervals",
            "scrollWheelSensitivity" => "sensitivity",
            "movementSpeed" => "speeds",
            "theme" => "themes",
            _ => return None,
        };
        Some(t(&format!("settings.labels.{id}.{group}.{value}")))
    }
}
