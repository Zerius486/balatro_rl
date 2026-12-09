//! Balatro 1.0.1o 官方挑战定义、限制条件和专用牌组。

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeDefinition {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub rules: ChallengeRules,
    #[serde(default)]
    pub jokers: Vec<ChallengeJoker>,
    #[serde(default, rename = "consumeables")]
    pub consumables: Vec<ChallengeConsumable>,
    #[serde(default)]
    pub vouchers: Vec<ChallengeVoucher>,
    #[serde(default)]
    pub deck: ChallengeDeck,
    #[serde(default)]
    pub restrictions: ChallengeRestrictions,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChallengeRules {
    #[serde(default)]
    pub custom: Vec<ChallengeRule>,
    #[serde(default)]
    pub modifiers: Vec<ChallengeModifier>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeRule {
    pub id: String,
    #[serde(default)]
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeModifier {
    pub id: String,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeJoker {
    pub id: String,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub eternal: bool,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeConsumable {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeVoucher {
    pub id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChallengeDeck {
    #[serde(default)]
    pub cards: Vec<ChallengeCardSpec>,
    #[serde(default)]
    pub enhancement: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub gold_seal: bool,
    #[serde(default)]
    pub yes_ranks: Vec<String>,
    #[serde(default)]
    pub no_ranks: Vec<String>,
    #[serde(default)]
    pub yes_suits: Vec<String>,
    #[serde(default)]
    pub no_suits: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeCardSpec {
    pub s: String,
    pub r: String,
    #[serde(default)]
    pub e: Option<String>,
    #[serde(default)]
    pub d: Option<String>,
    #[serde(default)]
    pub g: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChallengeRestrictions {
    #[serde(default)]
    pub banned_cards: Vec<ChallengeRestriction>,
    #[serde(default)]
    pub banned_tags: Vec<ChallengeRestriction>,
    #[serde(default)]
    pub banned_other: Vec<ChallengeRestriction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChallengeRestriction {
    pub id: String,
    #[serde(default)]
    pub ids: Vec<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
}

impl ChallengeDefinition {
    fn catalog() -> &'static [Self] {
        static CATALOG: OnceLock<Vec<ChallengeDefinition>> = OnceLock::new();
        CATALOG.get_or_init(|| {
            serde_json::from_str(include_str!("../data/challenges.json"))
                .expect("challenge catalog must deserialize")
        })
    }

    pub fn all() -> Vec<Self> {
        Self::catalog().to_vec()
    }

    pub fn find(id: &str) -> Option<Self> {
        Self::catalog()
            .iter()
            .find(|challenge| challenge.id == id)
            .cloned()
    }

    pub fn has_custom(&self, id: &str) -> bool {
        self.rules.custom.iter().any(|rule| rule.id == id)
    }

    pub fn custom_value(&self, id: &str) -> Option<&serde_json::Value> {
        self.rules
            .custom
            .iter()
            .find(|rule| rule.id == id)
            .and_then(|rule| rule.value.as_ref())
    }

    pub fn modifier(&self, id: &str) -> Option<i32> {
        self.rules
            .modifiers
            .iter()
            .find(|modifier| modifier.id == id)
            .map(|modifier| modifier.value)
    }

    fn card_ban_matches(entry: &ChallengeRestriction, id: &str) -> bool {
        let alias = match id {
            "booster_arcana_normal" => Some("p_arcana_normal_1"),
            "booster_arcana_jumbo" => Some("p_arcana_jumbo_1"),
            "booster_arcana_mega" => Some("p_arcana_mega_1"),
            "booster_celestial_normal" => Some("p_celestial_normal_1"),
            "booster_celestial_jumbo" => Some("p_celestial_jumbo_1"),
            "booster_celestial_mega" => Some("p_celestial_mega_1"),
            "booster_spectral_normal" => Some("p_spectral_normal_1"),
            "booster_spectral_jumbo" => Some("p_spectral_jumbo_1"),
            "booster_spectral_mega" => Some("p_spectral_mega_1"),
            "booster_standard_normal" => Some("p_standard_normal_1"),
            "booster_standard_jumbo" => Some("p_standard_jumbo_1"),
            "booster_standard_mega" => Some("p_standard_mega_1"),
            "booster_buffoon_normal" => Some("p_buffoon_normal_1"),
            "booster_buffoon_jumbo" => Some("p_buffoon_jumbo_1"),
            "booster_buffoon_mega" => Some("p_buffoon_mega_1"),
            _ => None,
        };
        entry.id == id
            || entry.ids.iter().any(|candidate| candidate == id)
            || alias.is_some_and(|mapped| {
                entry.id == mapped || entry.ids.iter().any(|candidate| candidate == mapped)
            })
    }

    pub fn bans_card(&self, id: &str) -> bool {
        self.restrictions
            .banned_cards
            .iter()
            .any(|entry| Self::card_ban_matches(entry, id))
    }

    pub fn bans_tag(&self, id: &str) -> bool {
        self.restrictions
            .banned_tags
            .iter()
            .any(|entry| entry.id == id || entry.ids.iter().any(|candidate| candidate == id))
    }

    pub fn bans_blind(&self, id: &str) -> bool {
        self.restrictions.banned_other.iter().any(|entry| {
            entry.kind.as_deref() == Some("blind")
                && (entry.id == id || entry.ids.iter().any(|candidate| candidate == id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_all_official_challenges() {
        let challenges = ChallengeDefinition::all();
        assert_eq!(challenges.len(), 20);
        assert!(challenges.iter().all(|challenge| !challenge.id.is_empty()));
        assert!(ChallengeDefinition::find("c_jokerless_1").is_some());
    }
}
