//! 最小化单局状态，用于基础规则测试和早期无界面接口。

use crate::cards::{Card, Deck};
use crate::poker::HandLevels;
use crate::rng::NativeRng;
use crate::scoring::{ScoreResult, score_hand};
use crate::stake::{Stake, StakeRules};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const STATE_SCHEMA_VERSION: u16 = 2;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GameError {
    #[error("hand size must be between 1 and 52")]
    InvalidHandSize,
    #[error("selection must contain at least one card")]
    EmptySelection,
    #[error("cannot select more than 5 cards")]
    TooManyCards,
    #[error("selection contains a duplicate index")]
    DuplicateIndex,
    #[error("selected index {0} is outside the hand")]
    IndexOutOfRange(usize),
    #[error("invalid saved state: {0}")]
    InvalidSavedState(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayRecord {
    pub cards: Vec<Card>,
    pub score: ScoreResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameState {
    pub schema_version: u16,
    pub seed: u64,
    pub stake: Stake,
    pub hand_size: usize,
    pub rng: NativeRng,
    pub deck: Deck,
    pub hand: Vec<Card>,
    pub hand_levels: HandLevels,
    pub played_hands: Vec<PlayRecord>,
    pub discarded_cards: Vec<Card>,
}

impl GameState {
    pub fn new(seed: u64, hand_size: usize) -> Result<Self, GameError> {
        Self::new_with_stake(seed, hand_size, Stake::White)
    }

    pub fn new_with_stake(seed: u64, hand_size: usize, stake: Stake) -> Result<Self, GameError> {
        if !(1..=52).contains(&hand_size) {
            return Err(GameError::InvalidHandSize);
        }
        let mut rng = NativeRng::new(seed);
        let mut deck = Deck::standard();
        deck.shuffle(&mut rng);
        let hand = deck.draw_many(hand_size);
        Ok(Self {
            schema_version: STATE_SCHEMA_VERSION,
            seed,
            stake,
            hand_size,
            rng,
            deck,
            hand,
            hand_levels: HandLevels::new(),
            played_hands: Vec::new(),
            discarded_cards: Vec::new(),
        })
    }

    pub fn stake_rules(&self) -> StakeRules {
        self.stake.rules()
    }

    pub fn play(&mut self, indices: &[usize]) -> Result<ScoreResult, GameError> {
        let cards = self.validate_selection(indices)?;
        let score = score_hand(&cards, &self.hand_levels);
        self.remove_indices(indices);
        self.refill_hand();
        self.played_hands.push(PlayRecord {
            cards,
            score: score.clone(),
        });
        Ok(score)
    }

    pub fn discard(&mut self, indices: &[usize]) -> Result<(), GameError> {
        let cards = self.validate_selection(indices)?;
        self.remove_indices(indices);
        self.discarded_cards.extend(cards);
        self.refill_hand();
        Ok(())
    }

    pub fn hand_ids(&self) -> Vec<u8> {
        self.hand.iter().map(|card| card.id()).collect()
    }

    pub fn state_hash(&self) -> u64 {
        let bytes = serde_json::to_vec(self).expect("game state must serialize");
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        for byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
        }
        hash
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("game state must serialize")
    }

    pub fn from_json(json: &str) -> Result<Self, GameError> {
        let state: Self = serde_json::from_str(json)
            .map_err(|error| GameError::InvalidSavedState(error.to_string()))?;
        if state.schema_version != STATE_SCHEMA_VERSION {
            return Err(GameError::InvalidSavedState(format!(
                "unsupported schema version {}",
                state.schema_version
            )));
        }
        if state.hand.len() > state.hand_size {
            return Err(GameError::InvalidSavedState(
                "hand exceeds configured hand size".to_string(),
            ));
        }
        Ok(state)
    }

    fn validate_selection(&self, indices: &[usize]) -> Result<Vec<Card>, GameError> {
        if indices.is_empty() {
            return Err(GameError::EmptySelection);
        }
        if indices.len() > 5 {
            return Err(GameError::TooManyCards);
        }
        let mut sorted = indices.to_vec();
        sorted.sort_unstable();
        if sorted.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(GameError::DuplicateIndex);
        }
        for index in indices {
            if *index >= self.hand.len() {
                return Err(GameError::IndexOutOfRange(*index));
            }
        }
        Ok(indices.iter().map(|index| self.hand[*index]).collect())
    }

    fn remove_indices(&mut self, indices: &[usize]) {
        let mut sorted = indices.to_vec();
        sorted.sort_unstable_by_key(|index| std::cmp::Reverse(*index));
        for index in sorted {
            self.hand.remove(index);
        }
    }

    fn refill_hand(&mut self) {
        while self.hand.len() < self.hand_size {
            match self.deck.draw() {
                Some(card) => self.hand.push(card),
                None => break,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_produces_same_initial_state() {
        let a = GameState::new(42, 8).unwrap();
        let b = GameState::new(42, 8).unwrap();
        assert_eq!(a.hand_ids(), b.hand_ids());
        assert_eq!(a.state_hash(), b.state_hash());
    }

    #[test]
    fn invalid_actions_do_not_mutate_state() {
        let mut game = GameState::new(7, 8).unwrap();
        let before = game.state_hash();
        assert_eq!(game.play(&[]), Err(GameError::EmptySelection));
        assert_eq!(game.play(&[0, 0]), Err(GameError::DuplicateIndex));
        assert_eq!(game.play(&[99]), Err(GameError::IndexOutOfRange(99)));
        assert_eq!(game.play(&[0, 1, 2, 3, 4, 5]), Err(GameError::TooManyCards));
        assert_eq!(game.state_hash(), before);
    }

    #[test]
    fn play_scores_and_refills_hand() {
        let mut game = GameState::new(11, 8).unwrap();
        let score = game.play(&[0, 1]).unwrap();
        assert!(score.score > 0.0);
        assert_eq!(game.hand.len(), 8);
        assert_eq!(game.played_hands.len(), 1);
    }

    #[test]
    fn discard_tracks_cards_and_refills_hand() {
        let mut game = GameState::new(12, 8).unwrap();
        game.discard(&[0, 1, 2]).unwrap();
        assert_eq!(game.discarded_cards.len(), 3);
        assert_eq!(game.hand.len(), 8);
    }

    #[test]
    fn stake_is_part_of_game_state() {
        let white = GameState::new(42, 8).unwrap();
        let gold = GameState::new_with_stake(42, 8, Stake::Gold).unwrap();
        assert_eq!(white.stake, Stake::White);
        assert_eq!(gold.stake, Stake::Gold);
        assert_eq!(gold.stake_rules(), Stake::Gold.rules());
        assert_ne!(white.state_hash(), gold.state_hash());
    }

    #[test]
    fn save_load_preserves_stake() {
        let game = GameState::new_with_stake(99, 8, Stake::Blue).unwrap();
        let restored = GameState::from_json(&game.to_json()).unwrap();
        assert_eq!(restored.stake, Stake::Blue);
        assert_eq!(restored.stake_rules(), game.stake_rules());
        assert_eq!(restored.state_hash(), game.state_hash());
    }

    #[test]
    fn save_load_continues_identically() {
        let mut a = GameState::new(99, 8).unwrap();
        a.play(&[0, 1, 2]).unwrap();
        let json = a.to_json();
        let mut b = GameState::from_json(&json).unwrap();
        assert_eq!(a.state_hash(), b.state_hash());
        let score_a = a.play(&[0, 1]).unwrap();
        let score_b = b.play(&[0, 1]).unwrap();
        assert_eq!(score_a, score_b);
        assert_eq!(a.state_hash(), b.state_hash());
    }
}
