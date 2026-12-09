//! Joker scoring differential vectors generated from Balatro `card.lua`.

use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::content::{Joker, JokerContext, JokerKind, apply_jokers_with_context};
use balatro_core::poker::HandLevels;
use balatro_core::rng::RunRng;
use balatro_core::scoring::score_hand;
use serde::Deserialize;

#[derive(Deserialize)]
struct JokerGolden {
    cases: Vec<JokerCase>,
}

#[derive(Deserialize)]
struct JokerCase {
    joker: String,
    cards: Vec<GoldenCard>,
    chips: i64,
    mult: f64,
    xmult: f64,
    #[allow(dead_code)]
    money: i64,
}

#[derive(Deserialize)]
struct GoldenCard {
    id: u8,
    suit: String,
}

fn suit(value: &str) -> Suit {
    match value {
        "Clubs" => Suit::Clubs,
        "Diamonds" => Suit::Diamonds,
        "Hearts" => Suit::Hearts,
        "Spades" => Suit::Spades,
        _ => panic!("unknown suit {value}"),
    }
}

#[test]
fn joker_scoring_matches_balatro_lua_golden_vectors() {
    let golden: JokerGolden = serde_json::from_str(include_str!("../data/joker_golden.json"))
        .expect("valid Joker golden data");
    for (index, case) in golden.cases.iter().enumerate() {
        let cards: Vec<Card> = case
            .cards
            .iter()
            .map(|card| Card::new(Rank::from_value(card.id).unwrap(), suit(&card.suit)))
            .collect();
        let mut score = score_hand(&cards, &HandLevels::new());
        let base_chips = score.total_chips;
        let base_mult = score.total_mult;
        let scoring_indices = score.scoring_indices.clone();
        let held: Vec<Card> = cards
            .iter()
            .enumerate()
            .filter(|(card_index, _)| !scoring_indices.contains(card_index))
            .map(|(_, card)| *card)
            .collect();
        let mut context = JokerContext {
            money: 10,
            hands_left: 4,
            discards_left: 3,
            deck_len: 47,
            full_deck_len: 52,
            hand_len: cards.len(),
            joker_count: 1,
            joker_slots: 5,
            consumable_slots: 2,
            hands_played: 0,
            discards_used: 0,
            cards_added: 0,
            jokers_sold: 0,
            cards_sold: 0,
            cards_destroyed: 0,
            glass_broken: 0,
            tarots_used: 0,
            planets_used: 0,
            unique_planets_used: 0,
            spectrals_used: 0,
            vouchers_redeemed: 0,
            skips: 0,
            rerolls: 0,
            rounds_played: 0,
            lowest_rank: held
                .iter()
                .map(|card| card.rank)
                .min()
                .map(Rank::value)
                .unwrap_or(0),
            face_cards_in_hand: held
                .iter()
                .filter(|card| matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King))
                .count(),
            kings_in_hand: held.iter().filter(|card| card.rank == Rank::King).count(),
            queens_in_hand: held.iter().filter(|card| card.rank == Rank::Queen).count(),
            steel_cards_in_deck: 0,
            stone_cards_in_deck: 0,
            nine_cards_in_deck: 0,
            enhanced_cards_in_deck: 16,
            first_played_card: None,
            last_hand_type: Some(score.hand),
            hands_played_this_round: 1,
            current_hand_played_this_round: 1,
            current_hand_played_total: 1,
            last_hand_card_count: cards.len(),
            last_hand_had_ace: cards.iter().any(|card| card.rank == Rank::Ace),
            last_hand_had_face: cards
                .iter()
                .any(|card| matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King)),
            discarded_jacks: 0,
            boss_blind: false,
            hand_repeated: false,
            probability_multiplier: 1.0,
            all_cards_black: held
                .iter()
                .all(|card| matches!(card.suit, Suit::Spades | Suit::Clubs)),
            all_cards_hearts: held.iter().all(|card| card.suit == Suit::Hearts),
            pareidolia: false,
            smeared: false,
            starting_deck_size: 52,
            round_discards_used: 0,
            played_is_most_played: false,
            retrigger_counts: [1; 5],
            first_hand: false,
            last_hand: false,
            most_played_hand: balatro_core::poker::PokerHand::Pair,
        };
        let kind = JokerKind::from_id(&case.joker).expect("known Joker");
        let jokers = [Joker::new(kind)];
        let mut rng = RunRng::new_balatro("JOKERORACLE");
        apply_jokers_with_context(&mut score, &cards, &jokers, &context, &mut rng);
        let expected_chips = base_chips + case.chips as f64;
        let expected_mult = (base_mult + case.mult) * case.xmult;
        assert!(
            (score.total_chips - expected_chips).abs() < 1e-9,
            "case {index} {} chips: {} != {expected_chips}",
            case.joker,
            score.total_chips
        );
        assert!(
            (score.total_mult - expected_mult).abs() < 1e-9,
            "case {index} {} mult: {} != {expected_mult}",
            case.joker,
            score.total_mult
        );
        let _ = &mut context;
    }
}
