//! Balatro 八种 Stake 难度及其累积规则修正。

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Stake {
    White = 0,
    Red = 1,
    Green = 2,
    Black = 3,
    Blue = 4,
    Purple = 5,
    Orange = 6,
    Gold = 7,
}

impl Stake {
    pub const ALL: [Stake; 8] = [
        Stake::White,
        Stake::Red,
        Stake::Green,
        Stake::Black,
        Stake::Blue,
        Stake::Purple,
        Stake::Orange,
        Stake::Gold,
    ];

    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            Stake::White => "white",
            Stake::Red => "red",
            Stake::Green => "green",
            Stake::Black => "black",
            Stake::Blue => "blue",
            Stake::Purple => "purple",
            Stake::Orange => "orange",
            Stake::Gold => "gold",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|stake| stake.name().eq_ignore_ascii_case(name.trim()))
    }

    pub fn rules(self) -> StakeRules {
        let tier = self.index();
        StakeRules {
            small_blind_reward: tier < Stake::Red.index(),
            score_scaling_tier: match self {
                Stake::White | Stake::Red => 0,
                Stake::Green | Stake::Black | Stake::Blue => 1,
                Stake::Purple | Stake::Orange | Stake::Gold => 2,
            },
            eternal_jokers: tier >= Stake::Black.index(),
            discard_modifier: if tier >= Stake::Blue.index() { -1 } else { 0 },
            perishable_jokers: tier >= Stake::Orange.index(),
            rental_jokers: self == Stake::Gold,
        }
    }
}

impl fmt::Display for Stake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StakeRules {
    pub small_blind_reward: bool,
    pub score_scaling_tier: u8,
    pub eternal_jokers: bool,
    pub discard_modifier: i32,
    pub perishable_jokers: bool,
    pub rental_jokers: bool,
}

impl Default for StakeRules {
    fn default() -> Self {
        Stake::White.rules()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for stake in Stake::ALL {
            assert_eq!(Stake::from_name(stake.name()), Some(stake));
            assert_eq!(Stake::from_index(stake.index()), Some(stake));
        }
        assert_eq!(Stake::from_name(" GOLD "), Some(Stake::Gold));
        assert_eq!(Stake::from_name("yellow"), None);
    }

    #[test]
    fn white_stake_has_no_modifiers() {
        assert_eq!(
            Stake::White.rules(),
            StakeRules {
                small_blind_reward: true,
                score_scaling_tier: 0,
                eternal_jokers: false,
                discard_modifier: 0,
                perishable_jokers: false,
                rental_jokers: false,
            }
        );
    }

    #[test]
    fn higher_stakes_accumulate_modifiers() {
        assert!(!Stake::Red.rules().small_blind_reward);
        assert_eq!(Stake::Green.rules().score_scaling_tier, 1);
        assert!(Stake::Black.rules().eternal_jokers);
        assert_eq!(Stake::Blue.rules().discard_modifier, -1);
        assert_eq!(Stake::Purple.rules().score_scaling_tier, 2);
        assert!(Stake::Orange.rules().perishable_jokers);
        assert!(Stake::Gold.rules().rental_jokers);

        let gold = Stake::Gold.rules();
        assert!(!gold.small_blind_reward);
        assert_eq!(gold.score_scaling_tier, 2);
        assert!(gold.eternal_jokers);
        assert_eq!(gold.discard_modifier, -1);
        assert!(gold.perishable_jokers);
        assert!(gold.rental_jokers);
    }
}
