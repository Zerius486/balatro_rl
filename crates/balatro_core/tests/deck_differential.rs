use balatro_core::cards::Suit;
use balatro_core::content::DeckKind;
use balatro_core::run::RunState;
use balatro_core::stake::Stake;
use serde_json::{Value, json};

fn snapshot(run: &RunState) -> Value {
    let mut suit_counts = json!({"Spades": 0, "Hearts": 0, "Clubs": 0, "Diamonds": 0});
    for card in run
        .deck
        .cards
        .iter()
        .chain(run.hand.iter())
        .chain(run.discard_pile.iter())
    {
        let key = match card.suit {
            Suit::Spades => "Spades",
            Suit::Hearts => "Hearts",
            Suit::Clubs => "Clubs",
            Suit::Diamonds => "Diamonds",
        };
        suit_counts[key] = json!(suit_counts[key].as_u64().unwrap() + 1);
    }
    let mut vouchers = run
        .vouchers
        .iter()
        .map(|voucher| voucher.id().to_string())
        .collect::<Vec<_>>();
    vouchers.sort();
    json!({
        "hands": run.base_hands,
        "discards": run.base_discards,
        "dollars": run.money,
        "reroll_cost": run.base_reroll_cost,
        "joker_slots": run.joker_slots,
        "hand_size": run.hand_size,
        "consumable_slots": run.consumable_slots,
        "ante_scaling": f64::from(run.ante_scaling_bp) / 10_000.0,
        "no_faces": run.no_face_cards,
        "erratic": run.deck_kind == DeckKind::Erratic,
        "no_interest": run.no_interest,
        "money_per_hand": run.money_per_hand,
        "money_per_discard": run.money_per_discard,
        "spectral_rate": run.spectral_rate,
        "starting_voucher_count": run.vouchers.len(),
        "used_vouchers": vouchers,
        "consumables": run.consumables.iter().map(|item| item.kind.id()).collect::<Vec<_>>(),
        "suit_counts": suit_counts,
    })
}

#[test]
fn deck_initialization_matches_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/deck_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let run = RunState::new_with_deck_balatro(
            &format!("DECK:{id}"),
            Stake::White,
            DeckKind::from_id(id).unwrap(),
        );
        assert_eq!(snapshot(&run), case["after"], "{id}");
    }
}
