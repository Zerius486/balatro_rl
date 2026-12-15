use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::content::{
    BossId, Consumable, ConsumableKind, Enhancement, Joker, JokerKind, Seal, Sticker, TarotKind,
};
use balatro_core::poker::PokerHand;
use balatro_core::rng::RunRng;
use balatro_core::run::{BlindKind, RunAction, RunState};
use balatro_solver::{
    DecisionReason, MacroHookReason, RoundSolveStatus, SolverConfig, SolverMode,
    decide_next_action, has_macro_hook, solve_round,
};

fn make_playing_run(seed: u64) -> RunState {
    let mut run = RunState::new(seed);
    run.select_blind().expect("select blind");
    run
}

fn mk_card(rank: Rank, suit: Suit, serial_id: u32) -> Card {
    let mut c = Card::new(rank, suit);
    c.serial_id = serial_id;
    c
}

#[test]
fn anti_cheat_invariance_over_hidden_cards_deck_order_rng_and_flipped_jokers() {
    let cfg = SolverConfig::from_mode(SolverMode::Deep, 777);

    // Scenario A: normal visible jokers, hidden hand cards, remaining deck cards.
    let mut run_a = make_playing_run(101);
    run_a.hands_left = 2;
    run_a.discards_left = 2;
    run_a.target_score = 450.0;
    run_a.hand = vec![
        mk_card(Rank::Ace, Suit::Spades, 1001),
        mk_card(Rank::Ace, Suit::Hearts, 1002),
        mk_card(Rank::Two, Suit::Clubs, 1003),
        mk_card(Rank::Four, Suit::Diamonds, 1004),
        mk_card(Rank::Seven, Suit::Spades, 1005),
        mk_card(Rank::Nine, Suit::Hearts, 1006),
        mk_card(Rank::Ten, Suit::Clubs, 1007),
        mk_card(Rank::Jack, Suit::Diamonds, 1008),
    ];
    run_a.hidden_card_serials = vec![1003, 1005, 1008];
    assert!(run_a.is_card_hidden(run_a.hand[2]));
    run_a.deck.cards = vec![
        mk_card(Rank::King, Suit::Hearts, 1009),
        mk_card(Rank::Queen, Suit::Hearts, 1010),
        mk_card(Rank::Three, Suit::Spades, 1011),
        mk_card(Rank::Five, Suit::Diamonds, 1012),
    ];

    let mut run_b = run_a.clone();
    run_b.seed = 999_999;
    run_b.rng = RunRng::new_native(0xCAFE_BABE_1234_5678);
    run_b.deck.cards.reverse();
    // Swap hidden card identities between slots 2, 4, 7 in `hand` (preserving serial_id!).
    let r2 = run_b.hand[2];
    let r4 = run_b.hand[4];
    run_b.hand[2].rank = r4.rank;
    run_b.hand[2].suit = r4.suit;
    run_b.hand[4].rank = r2.rank;
    run_b.hand[4].suit = r2.suit;

    let dec_a = decide_next_action(&run_a, &cfg).expect("decision A");
    let dec_b = decide_next_action(&run_b, &cfg).expect("decision B");
    assert_eq!(dec_a, dec_b, "solver leaked hidden card/deck/RNG state");

    // Scenario B: Amber Acorn (`jokers_flipped = true`) + hidden hand card.
    run_a.blind = BlindKind::Boss;
    run_a.boss = BossId::FinalAcorn;
    run_a.jokers_flipped = true;
    run_a.jokers = vec![
        Joker::new(JokerKind::Joker),
        Joker::new(JokerKind::Cavendish),
        Joker::new(JokerKind::GreedyJoker),
    ];

    let mut run_c = run_a.clone();
    run_c.seed = 424_242;
    run_c.rng = RunRng::new_native(0x1111_2222_3333_4444);
    run_c.deck.cards.reverse();
    run_c.jokers.reverse();

    let dec_ac_a = decide_next_action(&run_a, &cfg).expect("acorn decision A");
    let dec_ac_c = decide_next_action(&run_c, &cfg).expect("acorn decision C");
    assert_eq!(
        dec_ac_a, dec_ac_c,
        "solver leaked flipped Joker order on Amber Acorn"
    );
    assert!(
        !matches!(dec_ac_a.action, RunAction::MoveJoker { .. }),
        "must not reorder flipped jokers"
    );
}

#[test]
fn reorders_blueprint_plus_mult_x_mult_and_ceremonial_without_oscillation() {
    let mut run = make_playing_run(11);
    run.target_score = 300.0;
    run.jokers = vec![
        Joker::new(JokerKind::Ceremonial), // state=0
        Joker::new(JokerKind::Cavendish),  // x3
        Joker::new(JokerKind::Blueprint),
        Joker::new(JokerKind::Joker), // +4 Mult
    ];
    run.hand = vec![
        mk_card(Rank::Ace, Suit::Spades, 2001),
        mk_card(Rank::Ace, Suit::Hearts, 2002),
        mk_card(Rank::King, Suit::Clubs, 2003),
        mk_card(Rank::Queen, Suit::Diamonds, 2004),
        mk_card(Rank::Four, Suit::Spades, 2005),
    ];

    let before_best_play = {
        let mut s = run.clone();
        s.play(&[0, 1]).unwrap().score
    };

    let cfg = SolverConfig {
        max_joker_moves: 4,
        ..SolverConfig::from_mode(SolverMode::Fast, 123)
    };
    let mut moves = 0_usize;
    while let Some(dec) = decide_next_action(&run, &cfg) {
        if dec.reason != DecisionReason::ReorderJokers {
            break;
        }
        run.apply(&dec.action).expect("legal joker move");
        moves += 1;
        assert!(moves <= 4, "joker reordering oscillated");
    }

    assert!(moves >= 1, "expected solver to reorder jokers");
    // Blueprint should sit directly left of Cavendish, Joker left of Cavendish, Ceremonial far right.
    let kinds: Vec<JokerKind> = run.jokers.iter().map(|j| j.kind).collect();
    assert_eq!(kinds.last().copied(), Some(JokerKind::Ceremonial));
    let bp_pos = kinds
        .iter()
        .position(|&k| k == JokerKind::Blueprint)
        .unwrap();
    let cav_pos = kinds
        .iter()
        .position(|&k| k == JokerKind::Cavendish)
        .unwrap();
    let j_pos = kinds.iter().position(|&k| k == JokerKind::Joker).unwrap();
    assert_eq!(bp_pos + 1, cav_pos, "Blueprint must copy Cavendish");
    assert!(
        j_pos < cav_pos,
        "+Mult Joker must be left of xMult Cavendish"
    );

    let after_best_play = {
        let mut s = run.clone();
        s.play(&[0, 1]).unwrap().score
    };
    assert!(
        after_best_play > before_best_play * 1.5,
        "reordering must substantially increase score ({before_best_play} -> {after_best_play})"
    );
}

#[test]
fn lethal_play_preserves_gold_card_and_blue_seal_in_hand() {
    let mut run = make_playing_run(22);
    run.target_score = 40.0; // Pair of 9s scores (10 + 18) * 2 = 56 >= 40
    run.hands_left = 1;
    run.discards_left = 0;
    run.consumable_slots = 2;

    let mut gold_nine = mk_card(Rank::Nine, Suit::Hearts, 3001);
    gold_nine.enhancement = Enhancement::Gold;
    let mut blue_nine = mk_card(Rank::Nine, Suit::Clubs, 3002);
    blue_nine.seal = Seal::Blue;

    run.hand = vec![
        mk_card(Rank::Ace, Suit::Spades, 3003),
        mk_card(Rank::Ace, Suit::Diamonds, 3004),
        gold_nine,
        blue_nine,
        mk_card(Rank::Three, Suit::Spades, 3005),
    ];

    let dec = decide_next_action(&run, &SolverConfig::default()).expect("decision");
    assert_eq!(dec.reason, DecisionReason::LethalPlay);
    assert_eq!(dec.action, RunAction::Play(vec![0, 1]));
}

#[test]
fn lethal_play_preserves_glass_card_when_non_glass_wins() {
    let mut run = make_playing_run(33);
    run.target_score = 40.0;
    run.hands_left = 1;
    run.discards_left = 0;

    let mut glass_ace = mk_card(Rank::Ace, Suit::Spades, 4001);
    glass_ace.enhancement = Enhancement::Glass;

    run.hand = vec![
        glass_ace,
        mk_card(Rank::Ace, Suit::Hearts, 4002),
        mk_card(Rank::King, Suit::Clubs, 4003),
        mk_card(Rank::King, Suit::Diamonds, 4004),
        mk_card(Rank::Two, Suit::Spades, 4005),
    ];

    let dec = decide_next_action(&run, &SolverConfig::default()).expect("decision");
    assert_eq!(dec.reason, DecisionReason::LethalPlay);
    assert_eq!(dec.action, RunAction::Play(vec![2, 3]));
}

#[test]
fn safe_disjoint_farming_triggers_dna_first_when_lethal_remains_in_hand() {
    let mut run = make_playing_run(44);
    run.target_score = 100.0;
    run.hands_left = 3;
    run.discards_left = 0;
    run.jokers = vec![Joker::new(JokerKind::Dna)];

    let mut steel_red_king = mk_card(Rank::King, Suit::Hearts, 5001);
    steel_red_king.enhancement = Enhancement::Steel;
    steel_red_king.seal = Seal::Red;

    run.hand = vec![
        steel_red_king,
        mk_card(Rank::Ace, Suit::Spades, 5002),
        mk_card(Rank::Ace, Suit::Clubs, 5003),
        mk_card(Rank::Two, Suit::Diamonds, 5004),
        mk_card(Rank::Four, Suit::Clubs, 5005),
    ];

    let dec = decide_next_action(&run, &SolverConfig::default()).expect("decision");
    assert_eq!(dec.reason, DecisionReason::SafeFarmPlay, "dec={dec:?}");
    assert_eq!(dec.action, RunAction::Play(vec![0]), "dec={dec:?}");
}

#[test]
fn last_hand_discard_rescues_impossible_target_into_flush() {
    let mut run = make_playing_run(55);
    run.hands_left = 1;
    run.discards_left = 1;
    run.target_score = 260.0; // Unbeatable with High Card / Pair of 2s, Flush (35+~42)*4 = ~308 wins!
    run.hand = vec![
        mk_card(Rank::Ace, Suit::Hearts, 6001),
        mk_card(Rank::King, Suit::Hearts, 6002),
        mk_card(Rank::Queen, Suit::Hearts, 6003),
        mk_card(Rank::Ten, Suit::Hearts, 6004),
        mk_card(Rank::Two, Suit::Clubs, 6005),
        mk_card(Rank::Three, Suit::Spades, 6006),
        mk_card(Rank::Four, Suit::Diamonds, 6007),
        mk_card(Rank::Five, Suit::Clubs, 6008),
    ];
    // Deck has ~57% Hearts (8 Hearts, 6 low off-suit) so keeping all 4 Hearts maximizes Flush draw odds.
    let deck_cards = [
        (Rank::Two, Suit::Hearts),
        (Rank::Three, Suit::Hearts),
        (Rank::Four, Suit::Hearts),
        (Rank::Five, Suit::Hearts),
        (Rank::Six, Suit::Hearts),
        (Rank::Seven, Suit::Hearts),
        (Rank::Eight, Suit::Hearts),
        (Rank::Eight, Suit::Hearts),
        (Rank::Two, Suit::Spades),
        (Rank::Three, Suit::Spades),
        (Rank::Four, Suit::Clubs),
        (Rank::Five, Suit::Clubs),
        (Rank::Two, Suit::Diamonds),
        (Rank::Three, Suit::Diamonds),
    ];
    run.deck.cards = deck_cards
        .into_iter()
        .enumerate()
        .map(|(i, (r, s))| mk_card(r, s, 6100 + i as u32))
        .collect();

    let cfg = SolverConfig::from_mode(SolverMode::Deep, 55);
    let dec = decide_next_action(&run, &cfg).expect("decision");
    assert_eq!(dec.reason, DecisionReason::SearchDiscard);
    let RunAction::Discard(disc) = dec.action else {
        panic!("expected discard rescue action, got {:?}", dec.action);
    };
    assert!(
        disc.iter().all(|&idx| idx >= 4),
        "must keep all 4 Hearts, got disc={disc:?}"
    );
    assert!(
        disc.len() >= 3,
        "must discard multiple non-Hearts to draw Flush"
    );
}

#[test]
fn respects_boss_constraints_psychic_eye_mouth_cerulean_bell_and_hook() {
    // 1. The Psychic: must play 5 cards when hand.len() >= 5.
    let mut psychic = make_playing_run(61);
    psychic.blind = BlindKind::Boss;
    psychic.boss = BossId::Psychic;
    let dec = decide_next_action(&psychic, &SolverConfig::default()).expect("psychic");
    if let RunAction::Play(idx) = &dec.action {
        assert_eq!(idx.len(), 5, "Psychic requires 5 played cards");
    }

    // 2. The Eye: never plays an already-seen hand type when another option exists.
    let mut eye = make_playing_run(62);
    eye.blind = BlindKind::Boss;
    eye.boss = BossId::Eye;
    eye.hands_left = 1;
    eye.discards_left = 0;
    eye.target_score = 40.0;
    eye.seen_hands = vec![PokerHand::Pair];
    eye.hand = vec![
        mk_card(Rank::Ace, Suit::Spades, 7001),
        mk_card(Rank::Ace, Suit::Hearts, 7002),
        mk_card(Rank::King, Suit::Hearts, 7003),
        mk_card(Rank::Ten, Suit::Hearts, 7004),
        mk_card(Rank::Nine, Suit::Hearts, 7005),
        mk_card(Rank::Seven, Suit::Hearts, 7006),
        mk_card(Rank::Four, Suit::Hearts, 7007),
    ];
    let dec = decide_next_action(&eye, &SolverConfig::default()).expect("eye");
    let RunAction::Play(idx) = dec.action else {
        panic!("expected play on The Eye");
    };
    assert!(idx.len() == 5, "must play Flush instead of seen Pair");

    // 3. The Mouth: plays only the locked hand type.
    let mut mouth = eye.clone();
    mouth.boss = BossId::Mouth;
    mouth.seen_hands.clear();
    mouth.current_hand_type = Some(PokerHand::Pair);
    let dec = decide_next_action(&mouth, &SolverConfig::default()).expect("mouth");
    assert_eq!(dec.action, RunAction::Play(vec![0, 1]));

    // 4. Cerulean Bell: chosen play or discard strictly includes forced card.
    let mut bell = make_playing_run(64);
    bell.blind = BlindKind::Boss;
    bell.boss = BossId::FinalBell;
    bell.forced_card_serial = Some(bell.hand[3].serial_id);
    let dec = decide_next_action(&bell, &SolverConfig::default()).expect("bell");
    assert!(bell.play_indices_valid(match &dec.action {
        RunAction::Play(i) | RunAction::Discard(i) => i,
        _ => panic!("expected play or discard on Cerulean Bell"),
    }));

    // 5. The Hook: valid legal action without panic.
    let mut hook = make_playing_run(65);
    hook.blind = BlindKind::Boss;
    hook.boss = BossId::Hook;
    let dec = decide_next_action(&hook, &SolverConfig::default()).expect("hook");
    assert!(hook.apply(&dec.action).is_ok());
}

#[test]
fn detects_macro_hooks_for_consumables_verdant_leaf_and_luchador() {
    let mut run = make_playing_run(77);
    assert_eq!(has_macro_hook(&run), None);

    // Tray Tarot usable.
    run.consumables
        .push(Consumable::new(ConsumableKind::Tarot(TarotKind::Empress)));
    assert_eq!(
        has_macro_hook(&run),
        Some(MacroHookReason::UsableConsumable)
    );
    run.consumables.clear();

    // Active Verdant Leaf with non-Eternal joker.
    run.blind = BlindKind::Boss;
    run.boss = BossId::FinalLeaf;
    run.jokers.push(Joker::new(JokerKind::Joker));
    assert_eq!(
        has_macro_hook(&run),
        Some(MacroHookReason::VerdantLeafSellRequired)
    );
    run.jokers[0].stickers.push(Sticker::Eternal);
    assert_eq!(has_macro_hook(&run), None);

    // Active Boss with Luchador.
    run.jokers.clear();
    run.boss = BossId::Psychic;
    run.jokers.push(Joker::new(JokerKind::Luchador));
    assert_eq!(
        has_macro_hook(&run),
        Some(MacroHookReason::LuchadorDisableBoss)
    );
}

#[test]
fn solve_round_completes_ante1_small_blind_cleanly() {
    let mut run = make_playing_run(88);
    let cfg = SolverConfig::from_mode(SolverMode::Fast, 88);
    let res = solve_round(&mut run, &cfg, false).expect("solve round");
    assert_eq!(res.status, RoundSolveStatus::WonBlind);
    assert!(res.steps_taken >= 1);
    assert!(run.stats.blinds_won >= 1);
}
