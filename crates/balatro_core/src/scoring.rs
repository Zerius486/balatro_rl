//! Joker 和消耗品效果生效前的基础计分结果。

use crate::cards::Card;
use crate::poker::{HandLevels, PokerHand, PokerRules, evaluate_with_rules};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreResult {
    pub hand: PokerHand,
    pub level: u32,
    pub base_chips: i64,
    pub base_mult: i64,
    pub card_chips: i64,
    pub total_chips: f64,
    pub total_mult: f64,
    pub score: f64,
    pub scoring_indices: Vec<usize>,
}

impl ScoreResult {
    pub fn recalculate(&mut self) {
        self.score = self.total_chips * self.total_mult;
    }
}

/// 使用默认规则计算基础筹码、倍率和得分。
pub fn score_hand(cards: &[Card], levels: &HandLevels) -> ScoreResult {
    score_hand_with_rules(cards, levels, PokerRules::default())
}

/// 使用指定规则修正计算基础计分，不包含 Joker 效果。
pub fn score_hand_with_rules(
    cards: &[Card],
    levels: &HandLevels,
    rules: PokerRules,
) -> ScoreResult {
    let analysis = evaluate_with_rules(cards, rules);
    let level = levels.level(analysis.hand);
    let base_chips = levels.chips(analysis.hand);
    let base_mult = levels.mult(analysis.hand);
    let card_chips = analysis
        .scoring_indices
        .iter()
        .map(|index| cards[*index].chips())
        .sum();
    let total_chips = (base_chips + card_chips) as f64;
    let total_mult = base_mult as f64;

    ScoreResult {
        hand: analysis.hand,
        level,
        base_chips,
        base_mult,
        card_chips,
        total_chips,
        total_mult,
        score: total_chips * total_mult,
        scoring_indices: analysis.scoring_indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{Deck, Rank, Suit};

    fn card(rank: Rank, suit: Suit) -> Card {
        Card::new(rank, suit)
    }

    #[test]
    fn high_card_only_scores_the_highest_card() {
        let cards = [
            card(Rank::Two, Suit::Clubs),
            card(Rank::Ace, Suit::Spades),
            card(Rank::Seven, Suit::Hearts),
        ];
        let result = score_hand(&cards, &HandLevels::new());
        assert_eq!(result.hand, PokerHand::HighCard);
        assert_eq!(result.scoring_indices, vec![1]);
        assert_eq!(result.total_chips, 16.0);
        assert_eq!(result.score, 16.0);
    }

    #[test]
    fn pair_scores_both_pair_cards() {
        let cards = [
            card(Rank::Ace, Suit::Clubs),
            card(Rank::Ace, Suit::Spades),
            card(Rank::King, Suit::Hearts),
        ];
        let result = score_hand(&cards, &HandLevels::new());
        assert_eq!(result.hand, PokerHand::Pair);
        assert_eq!(result.scoring_indices, vec![0, 1]);
        assert_eq!(result.base_chips, 10);
        assert_eq!(result.card_chips, 22);
        assert_eq!(result.total_chips, 32.0);
        assert_eq!(result.total_mult, 2.0);
        assert_eq!(result.score, 64.0);
    }

    #[test]
    fn hand_levels_apply_chips_and_mult_gains() {
        let mut levels = HandLevels::new();
        levels.level_up(PokerHand::Pair);
        let cards = [
            card(Rank::Nine, Suit::Clubs),
            card(Rank::Nine, Suit::Hearts),
        ];
        let result = score_hand(&cards, &levels);
        assert_eq!(result.level, 2);
        assert_eq!(result.base_chips, 25);
        assert_eq!(result.base_mult, 3);
        assert_eq!(result.total_chips, 43.0);
        assert_eq!(result.score, 129.0);
    }

    #[test]
    fn standard_deck_scores_without_panicking() {
        let deck = Deck::standard();
        for start in 0..48 {
            let result = score_hand(&deck.cards[start..start + 5], &HandLevels::new());
            assert!(result.score > 0.0);
        }
    }
}
