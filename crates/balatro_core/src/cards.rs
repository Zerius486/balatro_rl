//! 扑克牌、牌堆、牌面点数与筹码基础值。

use crate::content::{Edition, Enhancement, Seal};
use crate::rng::NativeRng;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Suit {
    Clubs = 0,
    Diamonds = 1,
    Hearts = 2,
    Spades = 3,
}

impl Suit {
    pub const ALL: [Suit; 4] = [Suit::Clubs, Suit::Diamonds, Suit::Hearts, Suit::Spades];

    pub fn from_index(index: u8) -> Option<Self> {
        Self::ALL.get(index as usize).copied()
    }

    pub fn index(self) -> u8 {
        self as u8
    }

    pub fn symbol(self) -> char {
        match self {
            Suit::Clubs => '♣',
            Suit::Diamonds => '♦',
            Suit::Hearts => '♥',
            Suit::Spades => '♠',
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Rank {
    Two = 2,
    Three = 3,
    Four = 4,
    Five = 5,
    Six = 6,
    Seven = 7,
    Eight = 8,
    Nine = 9,
    Ten = 10,
    Jack = 11,
    Queen = 12,
    King = 13,
    Ace = 14,
}

impl Rank {
    pub const ALL: [Rank; 13] = [
        Rank::Two,
        Rank::Three,
        Rank::Four,
        Rank::Five,
        Rank::Six,
        Rank::Seven,
        Rank::Eight,
        Rank::Nine,
        Rank::Ten,
        Rank::Jack,
        Rank::Queen,
        Rank::King,
        Rank::Ace,
    ];

    pub fn from_value(value: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|rank| rank.value() == value)
    }

    pub fn value(self) -> u8 {
        self as u8
    }

    pub fn chips(self) -> i64 {
        match self {
            Rank::Ace => 11,
            Rank::Jack | Rank::Queen | Rank::King => 10,
            _ => i64::from(self.value()),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Rank::Ace => "A",
            Rank::King => "K",
            Rank::Queen => "Q",
            Rank::Jack => "J",
            Rank::Ten => "10",
            _ => match self {
                Rank::Two => "2",
                Rank::Three => "3",
                Rank::Four => "4",
                Rank::Five => "5",
                Rank::Six => "6",
                Rank::Seven => "7",
                Rank::Eight => "8",
                Rank::Nine => "9",
                _ => unreachable!(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    pub rank: Rank,
    pub suit: Suit,
    pub enhancement: Enhancement,
    pub edition: Edition,
    pub seal: Seal,
    pub debuffed: bool,
    pub bonus_chips: i32,
    #[serde(default)]
    pub serial_id: u32,
    #[serde(default)]
    pub played_this_ante: bool,
}

impl Card {
    pub fn new(rank: Rank, suit: Suit) -> Self {
        Self {
            rank,
            suit,
            enhancement: Enhancement::None,
            edition: Edition::None,
            seal: Seal::None,
            debuffed: false,
            bonus_chips: 0,
            serial_id: 0,
            played_this_ante: false,
        }
    }

    pub fn id(self) -> u8 {
        self.suit.index() * 13 + (self.rank.value() - 2)
    }

    pub fn from_id(id: u8) -> Option<Self> {
        if id >= 52 {
            return None;
        }
        Some(Self {
            suit: Suit::from_index(id / 13)?,
            rank: Rank::from_value(id % 13 + 2)?,
            enhancement: Enhancement::None,
            edition: Edition::None,
            seal: Seal::None,
            debuffed: false,
            bonus_chips: 0,
            serial_id: 0,
            played_this_ante: false,
        })
    }

    pub fn chips(self) -> i64 {
        if self.debuffed {
            0
        } else if self.enhancement == Enhancement::Stone {
            i64::from(self.bonus_chips)
        } else {
            self.rank.chips() + i64::from(self.bonus_chips)
        }
    }
}

impl std::fmt::Display for Card {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.rank.label(), self.suit.symbol())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deck {
    pub cards: Vec<Card>,
}

impl Deck {
    pub fn standard() -> Self {
        let mut cards = Vec::with_capacity(52);
        for suit in Suit::ALL {
            for rank in [
                Rank::Two,
                Rank::Three,
                Rank::Four,
                Rank::Five,
                Rank::Six,
                Rank::Seven,
                Rank::Eight,
                Rank::Nine,
                Rank::Ace,
                Rank::Jack,
                Rank::King,
                Rank::Queen,
                Rank::Ten,
            ] {
                cards.push(Card::new(rank, suit));
            }
        }
        Self { cards }
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn shuffle(&mut self, rng: &mut NativeRng) {
        rng.shuffle(&mut self.cards);
    }

    pub fn draw(&mut self) -> Option<Card> {
        self.cards.pop()
    }

    pub fn draw_many(&mut self, count: usize) -> Vec<Card> {
        let count = count.min(self.cards.len());
        self.cards.split_off(self.cards.len() - count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_deck_has_52_unique_cards() {
        let deck = Deck::standard();
        assert_eq!(deck.len(), 52);
        let mut ids: Vec<u8> = deck.cards.iter().map(|card| card.id()).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..52).collect::<Vec<u8>>());
    }

    #[test]
    fn card_ids_round_trip() {
        for id in 0..52 {
            let card = Card::from_id(id).unwrap();
            assert_eq!(card.id(), id);
        }
        assert!(Card::from_id(52).is_none());
    }

    #[test]
    fn card_chip_values_match_balatro() {
        assert_eq!(Card::new(Rank::Ace, Suit::Spades).chips(), 11);
        assert_eq!(Card::new(Rank::King, Suit::Hearts).chips(), 10);
        assert_eq!(Card::new(Rank::Ten, Suit::Clubs).chips(), 10);
        assert_eq!(Card::new(Rank::Two, Suit::Diamonds).chips(), 2);
    }

    #[test]
    fn draw_many_preserves_deck_size() {
        let mut deck = Deck::standard();
        let drawn = deck.draw_many(8);
        assert_eq!(drawn.len(), 8);
        assert_eq!(deck.len(), 44);
    }
}
