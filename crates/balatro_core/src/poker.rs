//! Balatro 牌型识别、规则修正和每局独立的牌型等级。

use crate::cards::{Card, Rank};
use crate::content::Enhancement;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum PokerHand {
    HighCard = 0,
    Pair = 1,
    TwoPair = 2,
    ThreeOfAKind = 3,
    Straight = 4,
    Flush = 5,
    FullHouse = 6,
    FourOfAKind = 7,
    StraightFlush = 8,
    RoyalFlush = 9,
    FiveOfAKind = 10,
    FlushHouse = 11,
    FlushFive = 12,
}

impl PokerHand {
    pub const ALL: [PokerHand; 13] = [
        PokerHand::HighCard,
        PokerHand::Pair,
        PokerHand::TwoPair,
        PokerHand::ThreeOfAKind,
        PokerHand::Straight,
        PokerHand::Flush,
        PokerHand::FullHouse,
        PokerHand::FourOfAKind,
        PokerHand::StraightFlush,
        PokerHand::RoyalFlush,
        PokerHand::FiveOfAKind,
        PokerHand::FlushHouse,
        PokerHand::FlushFive,
    ];

    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    pub fn index(self) -> u8 {
        self as u8
    }

    /// Balatro 1.0.1o 中 Royal Flush 与 Straight Flush 共享牌型等级、打出次数与星球升级。
    pub fn canonical(self) -> Self {
        if self == PokerHand::RoyalFlush {
            PokerHand::StraightFlush
        } else {
            self
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            PokerHand::HighCard => "High Card",
            PokerHand::Pair => "Pair",
            PokerHand::TwoPair => "Two Pair",
            PokerHand::ThreeOfAKind => "Three of a Kind",
            PokerHand::Straight => "Straight",
            PokerHand::Flush => "Flush",
            PokerHand::FullHouse => "Full House",
            PokerHand::FourOfAKind => "Four of a Kind",
            PokerHand::StraightFlush => "Straight Flush",
            PokerHand::RoyalFlush => "Royal Flush",
            PokerHand::FiveOfAKind => "Five of a Kind",
            PokerHand::FlushHouse => "Flush House",
            PokerHand::FlushFive => "Flush Five",
        }
    }

    pub fn base_chips(self) -> i64 {
        match self {
            PokerHand::HighCard => 5,
            PokerHand::Pair => 10,
            PokerHand::TwoPair => 20,
            PokerHand::ThreeOfAKind => 30,
            PokerHand::Straight => 30,
            PokerHand::Flush => 35,
            PokerHand::FullHouse => 40,
            PokerHand::FourOfAKind => 60,
            PokerHand::StraightFlush | PokerHand::RoyalFlush => 100,
            PokerHand::FiveOfAKind => 120,
            PokerHand::FlushHouse => 140,
            PokerHand::FlushFive => 160,
        }
    }

    pub fn base_mult(self) -> i64 {
        match self {
            PokerHand::HighCard => 1,
            PokerHand::Pair | PokerHand::TwoPair => 2,
            PokerHand::ThreeOfAKind => 3,
            PokerHand::Straight | PokerHand::Flush | PokerHand::FullHouse => 4,
            PokerHand::FourOfAKind => 7,
            PokerHand::StraightFlush | PokerHand::RoyalFlush => 8,
            PokerHand::FiveOfAKind => 12,
            PokerHand::FlushHouse => 14,
            PokerHand::FlushFive => 16,
        }
    }

    pub fn chips_per_level(self) -> i64 {
        match self {
            PokerHand::HighCard => 10,
            PokerHand::Pair => 15,
            PokerHand::TwoPair => 20,
            PokerHand::ThreeOfAKind => 20,
            PokerHand::Straight => 30,
            PokerHand::Flush => 15,
            PokerHand::FullHouse => 25,
            PokerHand::FourOfAKind => 30,
            PokerHand::StraightFlush | PokerHand::RoyalFlush => 40,
            PokerHand::FiveOfAKind => 35,
            PokerHand::FlushHouse => 40,
            PokerHand::FlushFive => 50,
        }
    }

    pub fn mult_per_level(self) -> i64 {
        match self {
            PokerHand::HighCard | PokerHand::Pair | PokerHand::TwoPair => 1,
            PokerHand::ThreeOfAKind | PokerHand::Flush | PokerHand::FullHouse => 2,
            PokerHand::Straight
            | PokerHand::FourOfAKind
            | PokerHand::FiveOfAKind
            | PokerHand::FlushFive => 3,
            PokerHand::StraightFlush | PokerHand::RoyalFlush | PokerHand::FlushHouse => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandLevels {
    levels: [u32; 13],
}

impl Default for HandLevels {
    fn default() -> Self {
        Self { levels: [1; 13] }
    }
}

impl HandLevels {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn level(&self, hand: PokerHand) -> u32 {
        self.levels[hand.canonical().index() as usize]
    }

    pub fn set_level(&mut self, hand: PokerHand, level: u32) {
        assert!(level >= 1, "hand level must be at least 1");
        let canonical = hand.canonical();
        self.levels[canonical.index() as usize] = level;
        if canonical == PokerHand::StraightFlush {
            self.levels[PokerHand::RoyalFlush.index() as usize] = level;
        }
    }

    pub fn level_up(&mut self, hand: PokerHand) -> u32 {
        let level = self.level(hand) + 1;
        self.set_level(hand, level);
        level
    }

    pub fn level_down(&mut self, hand: PokerHand) -> u32 {
        let level = self.level(hand).saturating_sub(1).max(1);
        self.set_level(hand, level);
        level
    }

    pub fn chips(&self, hand: PokerHand) -> i64 {
        hand.base_chips() + i64::from(self.level(hand) - 1) * hand.chips_per_level()
    }

    pub fn mult(&self, hand: PokerHand) -> i64 {
        hand.base_mult() + i64::from(self.level(hand) - 1) * hand.mult_per_level()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandAnalysis {
    pub hand: PokerHand,
    pub scoring_indices: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PokerRules {
    pub four_fingers: bool,
    pub shortcut: bool,
    pub smeared: bool,
    pub splash: bool,
    pub pareidolia: bool,
}

pub fn is_face_card(card: Card, rules: PokerRules) -> bool {
    rules.pareidolia
        || (card.enhancement != Enhancement::Stone
            && matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King))
}

fn is_stone(card: Card) -> bool {
    card.enhancement == Enhancement::Stone
}

fn is_wild(card: Card) -> bool {
    card.enhancement == Enhancement::Wild && !card.debuffed
}

fn suits_match(a: crate::cards::Suit, b: crate::cards::Suit, rules: PokerRules) -> bool {
    use crate::cards::Suit;
    if a == b {
        return true;
    }
    rules.smeared
        && matches!(
            (a, b),
            (Suit::Spades, Suit::Clubs)
                | (Suit::Clubs, Suit::Spades)
                | (Suit::Hearts, Suit::Diamonds)
                | (Suit::Diamonds, Suit::Hearts)
        )
}

fn find_flush(cards: &[Card], base_indices: &[usize], rules: PokerRules) -> Vec<usize> {
    let needed = if rules.four_fingers { 4 } else { 5 };
    if base_indices.len() < needed {
        return Vec::new();
    }
    let mut best: Vec<usize> = Vec::new();
    for suit in crate::cards::Suit::ALL {
        let matched: Vec<usize> = base_indices
            .iter()
            .copied()
            .filter(|index| {
                let card = cards[*index];
                is_wild(card) || suits_match(card.suit, suit, rules)
            })
            .collect();
        if matched.len() >= needed && matched.len() > best.len() {
            best = matched;
        }
    }
    best
}

fn find_straight(cards: &[Card], base_indices: &[usize], rules: PokerRules) -> Vec<usize> {
    let needed = if rules.four_fingers { 4 } else { 5 };
    if base_indices.len() < needed {
        return Vec::new();
    }
    let max_gap = if rules.shortcut { 2 } else { 1 };

    let search = |ace_low: bool| -> Option<Vec<u8>> {
        let mut unique: Vec<u8> = base_indices
            .iter()
            .map(|index| {
                let v = cards[*index].rank.value();
                if ace_low && v == 14 { 1 } else { v }
            })
            .collect();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() < needed {
            return None;
        }
        // Sort descending to prefer the highest valid straight run.
        unique.reverse();
        let mut run = vec![unique[0]];
        for &val in &unique[1..] {
            let prev = *run.last().unwrap();
            if prev - val <= max_gap {
                run.push(val);
            } else {
                if run.len() >= needed {
                    return Some(run);
                }
                run.clear();
                run.push(val);
            }
        }
        if run.len() >= needed { Some(run) } else { None }
    };

    let (chosen, ace_low) = if let Some(run) = search(false) {
        (run, false)
    } else if let Some(run) = search(true) {
        (run, true)
    } else {
        return Vec::new();
    };

    base_indices
        .iter()
        .copied()
        .filter(|index| {
            let v = cards[*index].rank.value();
            let mapped = if ace_low && v == 14 { 1 } else { v };
            chosen.contains(&mapped)
        })
        .collect()
}

/// 使用默认 Balatro 规则评估牌型。
pub fn evaluate(cards: &[Card]) -> HandAnalysis {
    evaluate_with_rules(cards, PokerRules::default())
}

/// 使用 Four Fingers、Shortcut、Smeared、Splash、Pareidolia 等修正评估牌型。
pub fn evaluate_with_rules(cards: &[Card], rules: PokerRules) -> HandAnalysis {
    assert!(
        !cards.is_empty() && cards.len() <= 5,
        "Balatro hands contain 1 to 5 cards"
    );

    let stone_indices: Vec<usize> = cards
        .iter()
        .enumerate()
        .filter(|(_, card)| is_stone(**card))
        .map(|(index, _)| index)
        .collect();
    let base_indices: Vec<usize> = cards
        .iter()
        .enumerate()
        .filter(|(_, card)| !is_stone(**card))
        .map(|(index, _)| index)
        .collect();

    if base_indices.is_empty() {
        return HandAnalysis {
            hand: PokerHand::HighCard,
            scoring_indices: (0..cards.len()).collect(),
        };
    }

    let mut counts = [0_u8; 15];
    for &index in &base_indices {
        counts[cards[index].rank.value() as usize] += 1;
    }
    let mut ranks: Vec<Rank> = Rank::ALL
        .into_iter()
        .filter(|rank| counts[rank.value() as usize] > 0)
        .collect();
    ranks.sort_unstable_by(|a, b| {
        counts[b.value() as usize]
            .cmp(&counts[a.value() as usize])
            .then_with(|| b.cmp(a))
    });

    let top_count = counts[ranks[0].value() as usize];
    let second_count = ranks
        .get(1)
        .map(|rank| counts[rank.value() as usize])
        .unwrap_or(0);
    let flush = find_flush(cards, &base_indices, rules);
    let straight = find_straight(cards, &base_indices, rules);

    let has_five = top_count == 5;
    let has_full_house = top_count >= 3 && second_count >= 2;
    let has_four = top_count >= 4;
    let has_three = top_count >= 3;
    let has_two_pair = top_count >= 2 && second_count >= 2;
    let has_pair = top_count >= 2;

    let (hand, mut scoring_indices) = if has_five && !flush.is_empty() {
        (PokerHand::FlushFive, base_indices.clone())
    } else if has_full_house && !flush.is_empty() {
        (PokerHand::FlushHouse, base_indices.clone())
    } else if has_five {
        (PokerHand::FiveOfAKind, base_indices.clone())
    } else if !straight.is_empty() && !flush.is_empty() {
        let mut combined = straight.clone();
        combined.extend(flush.iter().copied());
        combined.sort_unstable();
        combined.dedup();
        let is_royal = straight
            .iter()
            .all(|index| cards[*index].rank.value() >= 10)
            && straight.iter().any(|index| cards[*index].rank == Rank::Ace);
        let hand = if is_royal {
            PokerHand::RoyalFlush
        } else {
            PokerHand::StraightFlush
        };
        (hand, combined)
    } else if has_four {
        let r = ranks[0];
        let scored = base_indices
            .iter()
            .copied()
            .filter(|index| cards[*index].rank == r)
            .collect();
        (PokerHand::FourOfAKind, scored)
    } else if has_full_house {
        (PokerHand::FullHouse, base_indices.clone())
    } else if !flush.is_empty() {
        (PokerHand::Flush, flush)
    } else if !straight.is_empty() {
        (PokerHand::Straight, straight)
    } else if has_three {
        let r = ranks[0];
        let scored = base_indices
            .iter()
            .copied()
            .filter(|index| cards[*index].rank == r)
            .collect();
        (PokerHand::ThreeOfAKind, scored)
    } else if has_two_pair {
        let r0 = ranks[0];
        let r1 = ranks[1];
        let scored = base_indices
            .iter()
            .copied()
            .filter(|index| cards[*index].rank == r0 || cards[*index].rank == r1)
            .collect();
        (PokerHand::TwoPair, scored)
    } else if has_pair {
        let r = ranks[0];
        let scored = base_indices
            .iter()
            .copied()
            .filter(|index| cards[*index].rank == r)
            .collect();
        (PokerHand::Pair, scored)
    } else {
        let highest = base_indices
            .iter()
            .copied()
            .max_by_key(|index| cards[*index].rank)
            .unwrap();
        (PokerHand::HighCard, vec![highest])
    };

    scoring_indices.extend(stone_indices);
    if rules.splash {
        scoring_indices = (0..cards.len()).collect();
    } else {
        scoring_indices.sort_unstable();
        scoring_indices.dedup();
    }

    HandAnalysis {
        hand,
        scoring_indices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::Suit;
    use std::collections::BTreeMap;

    fn c(rank: Rank, suit: Suit) -> Card {
        Card::new(rank, suit)
    }

    #[test]
    fn recognizes_all_thirteen_hands() {
        let cases = [
            (
                PokerHand::HighCard,
                vec![
                    c(Rank::Two, Suit::Clubs),
                    c(Rank::Four, Suit::Diamonds),
                    c(Rank::Seven, Suit::Hearts),
                    c(Rank::Nine, Suit::Spades),
                    c(Rank::King, Suit::Clubs),
                ],
            ),
            (
                PokerHand::Pair,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Hearts),
                    c(Rank::Three, Suit::Diamonds),
                    c(Rank::Seven, Suit::Spades),
                    c(Rank::King, Suit::Clubs),
                ],
            ),
            (
                PokerHand::TwoPair,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Hearts),
                    c(Rank::Seven, Suit::Diamonds),
                    c(Rank::Seven, Suit::Spades),
                    c(Rank::King, Suit::Clubs),
                ],
            ),
            (
                PokerHand::ThreeOfAKind,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Hearts),
                    c(Rank::Nine, Suit::Diamonds),
                    c(Rank::Seven, Suit::Spades),
                    c(Rank::King, Suit::Clubs),
                ],
            ),
            (
                PokerHand::Straight,
                vec![
                    c(Rank::Five, Suit::Clubs),
                    c(Rank::Six, Suit::Diamonds),
                    c(Rank::Seven, Suit::Hearts),
                    c(Rank::Eight, Suit::Spades),
                    c(Rank::Nine, Suit::Clubs),
                ],
            ),
            (
                PokerHand::Flush,
                vec![
                    c(Rank::Two, Suit::Clubs),
                    c(Rank::Six, Suit::Clubs),
                    c(Rank::Eight, Suit::Clubs),
                    c(Rank::Jack, Suit::Clubs),
                    c(Rank::King, Suit::Clubs),
                ],
            ),
            (
                PokerHand::FullHouse,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Hearts),
                    c(Rank::Nine, Suit::Diamonds),
                    c(Rank::Seven, Suit::Spades),
                    c(Rank::Seven, Suit::Clubs),
                ],
            ),
            (
                PokerHand::FourOfAKind,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Hearts),
                    c(Rank::Nine, Suit::Diamonds),
                    c(Rank::Nine, Suit::Spades),
                    c(Rank::King, Suit::Clubs),
                ],
            ),
            (
                PokerHand::StraightFlush,
                vec![
                    c(Rank::Five, Suit::Clubs),
                    c(Rank::Six, Suit::Clubs),
                    c(Rank::Seven, Suit::Clubs),
                    c(Rank::Eight, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                ],
            ),
            (
                PokerHand::RoyalFlush,
                vec![
                    c(Rank::Ten, Suit::Spades),
                    c(Rank::Jack, Suit::Spades),
                    c(Rank::Queen, Suit::Spades),
                    c(Rank::King, Suit::Spades),
                    c(Rank::Ace, Suit::Spades),
                ],
            ),
            (
                PokerHand::FiveOfAKind,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Diamonds),
                    c(Rank::Nine, Suit::Hearts),
                    c(Rank::Nine, Suit::Spades),
                    c(Rank::Nine, Suit::Clubs),
                ],
            ),
            (
                PokerHand::FlushHouse,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Seven, Suit::Clubs),
                    c(Rank::Seven, Suit::Clubs),
                ],
            ),
            (
                PokerHand::FlushFive,
                vec![
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                    c(Rank::Nine, Suit::Clubs),
                ],
            ),
        ];
        for (expected, cards) in cases {
            assert_eq!(evaluate(&cards).hand, expected, "cards: {cards:?}");
        }
    }

    #[test]
    fn ace_can_be_low_but_not_wrap_around() {
        let wheel = vec![
            c(Rank::Ace, Suit::Clubs),
            c(Rank::Two, Suit::Diamonds),
            c(Rank::Three, Suit::Hearts),
            c(Rank::Four, Suit::Spades),
            c(Rank::Five, Suit::Clubs),
        ];
        assert_eq!(evaluate(&wheel).hand, PokerHand::Straight);
        let wrap = vec![
            c(Rank::Queen, Suit::Clubs),
            c(Rank::King, Suit::Diamonds),
            c(Rank::Ace, Suit::Hearts),
            c(Rank::Two, Suit::Spades),
            c(Rank::Three, Suit::Clubs),
        ];
        assert_eq!(evaluate(&wrap).hand, PokerHand::HighCard);
    }

    #[test]
    fn short_hands_are_supported() {
        assert_eq!(
            evaluate(&[c(Rank::Ace, Suit::Clubs)]).hand,
            PokerHand::HighCard
        );
        assert_eq!(
            evaluate(&[c(Rank::Nine, Suit::Clubs), c(Rank::Nine, Suit::Hearts)]).hand,
            PokerHand::Pair
        );
        assert_eq!(
            evaluate(&[
                c(Rank::Nine, Suit::Clubs),
                c(Rank::Nine, Suit::Hearts),
                c(Rank::Seven, Suit::Diamonds),
                c(Rank::Seven, Suit::Spades)
            ])
            .hand,
            PokerHand::TwoPair
        );
        assert_eq!(
            evaluate(&[
                c(Rank::Nine, Suit::Clubs),
                c(Rank::Nine, Suit::Hearts),
                c(Rank::Nine, Suit::Diamonds)
            ])
            .hand,
            PokerHand::ThreeOfAKind
        );
        assert_eq!(
            evaluate(&[
                c(Rank::Nine, Suit::Clubs),
                c(Rank::Nine, Suit::Hearts),
                c(Rank::Nine, Suit::Diamonds),
                c(Rank::Nine, Suit::Spades)
            ])
            .hand,
            PokerHand::FourOfAKind
        );
    }

    #[test]
    fn scoring_indices_only_include_cards_that_score() {
        let pair = evaluate(&[
            c(Rank::Ace, Suit::Clubs),
            c(Rank::King, Suit::Hearts),
            c(Rank::Ace, Suit::Spades),
        ]);
        assert_eq!(pair.scoring_indices, vec![0, 2]);
        let high = evaluate(&[
            c(Rank::Two, Suit::Clubs),
            c(Rank::Ace, Suit::Spades),
            c(Rank::Seven, Suit::Hearts),
        ]);
        assert_eq!(high.scoring_indices, vec![1]);
        let two_pair = evaluate(&[
            c(Rank::Nine, Suit::Clubs),
            c(Rank::Nine, Suit::Hearts),
            c(Rank::Seven, Suit::Diamonds),
            c(Rank::Seven, Suit::Spades),
            c(Rank::King, Suit::Clubs),
        ]);
        assert_eq!(two_pair.scoring_indices, vec![0, 1, 2, 3]);
    }

    #[test]
    fn base_values_match_balatro() {
        let expected = [
            (PokerHand::HighCard, 5, 1, 10, 1),
            (PokerHand::Pair, 10, 2, 15, 1),
            (PokerHand::TwoPair, 20, 2, 20, 1),
            (PokerHand::ThreeOfAKind, 30, 3, 20, 2),
            (PokerHand::Straight, 30, 4, 30, 3),
            (PokerHand::Flush, 35, 4, 15, 2),
            (PokerHand::FullHouse, 40, 4, 25, 2),
            (PokerHand::FourOfAKind, 60, 7, 30, 3),
            (PokerHand::StraightFlush, 100, 8, 40, 4),
            (PokerHand::RoyalFlush, 100, 8, 40, 4),
            (PokerHand::FiveOfAKind, 120, 12, 35, 3),
            (PokerHand::FlushHouse, 140, 14, 40, 4),
            (PokerHand::FlushFive, 160, 16, 50, 3),
        ];
        for (hand, chips, mult, chips_gain, mult_gain) in expected {
            assert_eq!(hand.base_chips(), chips, "{}", hand.name());
            assert_eq!(hand.base_mult(), mult, "{}", hand.name());
            assert_eq!(hand.chips_per_level(), chips_gain, "{}", hand.name());
            assert_eq!(hand.mult_per_level(), mult_gain, "{}", hand.name());
        }
    }

    fn reference_evaluate(cards: &[Card]) -> PokerHand {
        let mut counts = BTreeMap::<u8, usize>::new();
        for card in cards {
            *counts.entry(card.rank.value()).or_default() += 1;
        }
        let mut groups: Vec<(usize, u8)> = counts
            .into_iter()
            .map(|(rank, count)| (count, rank))
            .collect();
        groups.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
        let flush = cards.len() == 5 && cards.iter().all(|card| card.suit == cards[0].suit);
        let five = cards.len() == 5;
        if five && groups[0].0 == 5 {
            return if flush {
                PokerHand::FlushFive
            } else {
                PokerHand::FiveOfAKind
            };
        }
        if five && groups[0].0 == 3 && groups[1].0 == 2 {
            return if flush {
                PokerHand::FlushHouse
            } else {
                PokerHand::FullHouse
            };
        }
        if groups[0].0 == 4 {
            return PokerHand::FourOfAKind;
        }
        if five {
            let mut values: Vec<u8> = groups.iter().map(|(_, rank)| *rank).collect();
            values.sort_unstable();
            let straight = groups.len() == 5
                && (values.windows(2).all(|pair| pair[1] == pair[0] + 1)
                    || values == vec![2, 3, 4, 5, 14]);
            if straight && flush {
                return if values == vec![10, 11, 12, 13, 14] {
                    PokerHand::RoyalFlush
                } else {
                    PokerHand::StraightFlush
                };
            }
            if straight {
                return PokerHand::Straight;
            }
            if flush {
                return PokerHand::Flush;
            }
        }
        match groups[0].0 {
            3 => PokerHand::ThreeOfAKind,
            2 if groups.len() >= 2 && groups[1].0 == 2 => PokerHand::TwoPair,
            2 => PokerHand::Pair,
            _ => PokerHand::HighCard,
        }
    }

    #[test]
    fn exhaustive_five_card_combinations_match_reference() {
        let deck: Vec<Card> = (0..52).map(|id| Card::from_id(id).unwrap()).collect();
        for a in 0..48 {
            for b in (a + 1)..49 {
                for c in (b + 1)..50 {
                    for d in (c + 1)..51 {
                        for e in (d + 1)..52 {
                            let cards = [deck[a], deck[b], deck[c], deck[d], deck[e]];
                            assert_eq!(
                                evaluate(&cards).hand,
                                reference_evaluate(&cards),
                                "cards: {cards:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    fn enhanced(rank: Rank, suit: Suit, enhancement: Enhancement) -> Card {
        let mut card = c(rank, suit);
        card.enhancement = enhancement;
        card
    }

    #[test]
    fn wild_cards_can_complete_a_flush() {
        let cards = [
            c(Rank::Two, Suit::Hearts),
            c(Rank::Five, Suit::Hearts),
            c(Rank::Eight, Suit::Hearts),
            c(Rank::Jack, Suit::Hearts),
            enhanced(Rank::King, Suit::Spades, Enhancement::Wild),
        ];
        assert_eq!(evaluate(&cards).hand, PokerHand::Flush);
    }

    #[test]
    fn stone_cards_do_not_form_hands_but_always_score() {
        let cards = [
            c(Rank::Nine, Suit::Clubs),
            c(Rank::Nine, Suit::Hearts),
            enhanced(Rank::Ace, Suit::Diamonds, Enhancement::Stone),
        ];
        let analysis = evaluate(&cards);
        assert_eq!(analysis.hand, PokerHand::Pair);
        assert_eq!(analysis.scoring_indices, vec![0, 1, 2]);
    }

    #[test]
    fn four_fingers_allows_four_card_flushes_and_straights() {
        let rules = PokerRules {
            four_fingers: true,
            ..PokerRules::default()
        };
        let flush = [
            c(Rank::Two, Suit::Hearts),
            c(Rank::Five, Suit::Hearts),
            c(Rank::Eight, Suit::Hearts),
            c(Rank::Jack, Suit::Hearts),
        ];
        assert_eq!(evaluate(&flush).hand, PokerHand::HighCard);
        assert_eq!(evaluate_with_rules(&flush, rules).hand, PokerHand::Flush);

        let straight = [
            c(Rank::Five, Suit::Clubs),
            c(Rank::Six, Suit::Diamonds),
            c(Rank::Seven, Suit::Hearts),
            c(Rank::Eight, Suit::Spades),
        ];
        assert_eq!(
            evaluate_with_rules(&straight, rules).hand,
            PokerHand::Straight
        );
    }

    #[test]
    fn shortcut_allows_one_rank_gaps() {
        let cards = [
            c(Rank::Two, Suit::Clubs),
            c(Rank::Three, Suit::Diamonds),
            c(Rank::Five, Suit::Hearts),
            c(Rank::Six, Suit::Spades),
            c(Rank::Seven, Suit::Clubs),
        ];
        let rules = PokerRules {
            shortcut: true,
            ..PokerRules::default()
        };
        assert_eq!(evaluate(&cards).hand, PokerHand::HighCard);
        assert_eq!(evaluate_with_rules(&cards, rules).hand, PokerHand::Straight);
    }

    #[test]
    fn smeared_joker_merges_suit_classes() {
        let cards = [
            c(Rank::Two, Suit::Spades),
            c(Rank::Four, Suit::Clubs),
            c(Rank::Six, Suit::Spades),
            c(Rank::Eight, Suit::Clubs),
            c(Rank::Ten, Suit::Spades),
        ];
        let rules = PokerRules {
            smeared: true,
            ..PokerRules::default()
        };
        assert_eq!(evaluate(&cards).hand, PokerHand::HighCard);
        assert_eq!(evaluate_with_rules(&cards, rules).hand, PokerHand::Flush);
    }

    #[test]
    fn splash_and_pareidolia_affect_scoring_and_face_checks() {
        let cards = [
            c(Rank::Nine, Suit::Clubs),
            c(Rank::Nine, Suit::Hearts),
            c(Rank::King, Suit::Diamonds),
        ];
        let rules = PokerRules {
            splash: true,
            pareidolia: true,
            ..PokerRules::default()
        };
        let analysis = evaluate_with_rules(&cards, rules);
        assert_eq!(analysis.scoring_indices, vec![0, 1, 2]);
        assert!(is_face_card(cards[0], rules));
    }
}
