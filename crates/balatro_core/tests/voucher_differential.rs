use balatro_core::content::{DeckKind, VoucherKind};
use balatro_core::run::{Phase, RunState, ShopState};
use balatro_core::stake::Stake;
use serde_json::{Value, json};

fn prepare_run(seed: &str) -> RunState {
    let mut run = RunState::new_with_deck_balatro(seed, Stake::White, DeckKind::Red);
    run.phase = Phase::Shop;
    run.money = 10;
    run.shop_slots = 2;
    run.tarot_rate = 4.0;
    run.planet_rate = 4.0;
    run.edition_rate = 1.0;
    run.playing_card_rate = 0.0;
    run.consumable_slots = 2;
    run.shop_discount_bp = 10_000;
    run.base_reroll_cost = 5;
    run.shop = Some(ShopState {
        items: Vec::new(),
        reroll_cost: 5,
        free_rerolls: 0,
    });
    run.interest_cap = 5;
    run.base_hands = 4;
    run.hands_left = 4;
    run.base_discards = 3;
    run.discards_left = 3;
    run.hand_size = 8;
    run.round_hand_size = 8;
    run.joker_slots = 5;
    run.ante = 1;
    run.blind_ante = 1;
    run
}

fn snapshot(run: &RunState) -> Value {
    json!({
        "shop_slots": run.shop_slots,
        "tarot_rate": (f64::from(run.tarot_rate) * 1_000.0).round() / 1_000.0,
        "planet_rate": (f64::from(run.planet_rate) * 1_000.0).round() / 1_000.0,
        "edition_rate": (f64::from(run.edition_rate) * 1_000.0).round() / 1_000.0,
        "playing_card_rate": (f64::from(run.playing_card_rate) * 1_000.0).round() / 1_000.0,
        "consumable_slots": run.consumable_slots,
        "discount_percent": (10_000 - run.shop_discount_bp) / 100,
        "reroll_base": run.base_reroll_cost,
        "reroll_current": run.shop.as_ref().unwrap().reroll_cost,
        "interest_cap": run.interest_cap,
        "base_hands": run.base_hands,
        "hands_left": run.hands_left,
        "base_discards": run.base_discards,
        "discards_left": run.discards_left,
        "hand_size": run.hand_size,
        "joker_slots": run.joker_slots,
        "ante": run.ante,
        "blind_ante": run.blind_ante,
    })
}

#[test]
fn voucher_effects_match_lua_golden_vectors() {
    let golden: Value = serde_json::from_str(include_str!("../data/voucher_golden.json")).unwrap();
    for case in golden["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let mut run = prepare_run(&format!("VOUCHER:{id}"));
        run.apply_voucher(VoucherKind::from_id(id).unwrap());
        assert_eq!(snapshot(&run), case["after"], "{id}");
    }
}
