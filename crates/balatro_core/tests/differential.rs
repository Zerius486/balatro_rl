//! Differential golden vectors generated from Balatro 1.0.1o Lua and LuaJIT.

use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::poker::{PokerHand, evaluate};
use balatro_core::rng::BalatroCompatRng;
use serde::Deserialize;

#[derive(Deserialize)]
struct RngGolden {
    cases: Vec<RngCase>,
}

#[derive(Deserialize)]
struct RngCase {
    seed: String,
    floats: Vec<String>,
    ints: Vec<i64>,
    shuffle: Vec<usize>,
}

#[derive(Deserialize)]
struct PokerGolden {
    cases: Vec<PokerCase>,
}

#[derive(Deserialize)]
struct PokerCase {
    cards: Vec<GoldenCard>,
    hand: String,
    scoring: Vec<usize>,
}

#[derive(Debug, Deserialize)]
struct GoldenCard {
    id: u8,
    suit: String,
}

fn f64_from_hex(value: &str) -> f64 {
    let bits = u64::from_str_radix(value, 16).expect("valid f64 bits");
    f64::from_bits(bits)
}

fn f64_to_hex(value: f64) -> String {
    format!("{:016x}", value.to_bits())
}

fn suit_from_name(value: &str) -> Suit {
    match value {
        "Clubs" => Suit::Clubs,
        "Diamonds" => Suit::Diamonds,
        "Hearts" => Suit::Hearts,
        "Spades" => Suit::Spades,
        _ => panic!("unknown suit {value}"),
    }
}

fn hand_from_name(value: &str) -> PokerHand {
    match value {
        "High Card" => PokerHand::HighCard,
        "Pair" => PokerHand::Pair,
        "Two Pair" => PokerHand::TwoPair,
        "Three of a Kind" => PokerHand::ThreeOfAKind,
        "Straight" => PokerHand::Straight,
        "Flush" => PokerHand::Flush,
        "Full House" => PokerHand::FullHouse,
        "Four of a Kind" => PokerHand::FourOfAKind,
        "Straight Flush" => PokerHand::StraightFlush,
        "Royal Flush" => PokerHand::RoyalFlush,
        "Five of a Kind" => PokerHand::FiveOfAKind,
        "Flush House" => PokerHand::FlushHouse,
        "Flush Five" => PokerHand::FlushFive,
        _ => panic!("unknown poker hand {value}"),
    }
}

#[test]
fn luajit_rng_matches_golden_vectors() {
    let golden: RngGolden = serde_json::from_str(include_str!("../data/rng_golden.json"))
        .expect("valid RNG golden data");
    for case in golden.cases {
        let seed = f64_from_hex(&case.seed);
        let mut rng = BalatroCompatRng::new(seed);
        for expected in &case.floats {
            assert_eq!(f64_to_hex(rng.random()), *expected, "seed {seed}");
        }
        let mut rng = BalatroCompatRng::new(seed);
        for expected in &case.ints {
            assert_eq!(rng.random_int(0, 1000), *expected, "seed {seed}");
        }
        let mut rng = BalatroCompatRng::new(seed);
        let mut cards: Vec<usize> = (0..52).collect();
        rng.shuffle(&mut cards);
        assert_eq!(cards, case.shuffle, "seed {seed}");
    }
}

#[test]
fn poker_evaluation_matches_balatro_lua_golden_vectors() {
    let golden: PokerGolden = serde_json::from_str(include_str!("../data/poker_golden.json"))
        .expect("valid poker golden data");
    for (case_index, case) in golden.cases.iter().enumerate() {
        let cards: Vec<Card> = case
            .cards
            .iter()
            .map(|card| {
                Card::new(
                    Rank::from_value(card.id).expect("valid rank"),
                    suit_from_name(&card.suit),
                )
            })
            .collect();
        let actual = evaluate(&cards);
        assert_eq!(
            actual.hand,
            hand_from_name(&case.hand),
            "case {case_index}: {:?}",
            case.cards
        );
        let mut actual_scoring = actual.scoring_indices;
        let mut expected_scoring = case.scoring.clone();
        actual_scoring.sort_unstable();
        expected_scoring.sort_unstable();
        assert_eq!(
            actual_scoring, expected_scoring,
            "case {case_index}: {:?}",
            case.cards
        );
    }
}
