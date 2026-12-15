//! Fast, competent rule-based heuristic policy strictly masked by `SlotObs`.

use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::content::{
    BoosterKind, BossId, ConsumableKind, Edition, Enhancement, Joker, JokerKind, Seal,
    SpectralKind, TagKind, TarotKind, VoucherKind, card_is_face,
};
use balatro_core::poker::PokerHand;
use balatro_core::run::{BlindKind, PackOption, Phase, RunState, ShopItemKind};
use balatro_core::scoring::score_hand_with_rules;

use crate::obs::SlotObs;
use crate::schema::{
    CARD_STOP, FactoredAction, MAX_CONSUMABLES_OBS, MAX_HAND, MAX_JOKERS_OBS, MAX_PACK_OPTIONS,
    MAX_SHOP_ITEMS, OP_BUY_AND_USE_SHOP, OP_BUY_SHOP, OP_CASH_OUT, OP_CONFIRM_PACK_TARGET,
    OP_DISCARD, OP_MOVE_JOKER, OP_PICK_PACK, OP_PLAY, OP_REROLL_SHOP, OP_SELECT_BLIND,
    OP_SELL_JOKER, OP_SKIP_BLIND, OP_SKIP_PACK, OP_USE_CONSUMABLE,
};

fn pack_cards(indices: &[usize]) -> [i32; 5] {
    let mut out = [CARD_STOP; 5];
    for (slot, &idx) in indices.iter().take(5).enumerate() {
        out[slot] = idx as i32;
    }
    out
}

fn joker_value_score(kind: JokerKind, edition: Edition) -> i32 {
    let base = match kind {
        // S-tier scaling & copy Jokers
        JokerKind::Blueprint | JokerKind::Brainstorm => 115,
        JokerKind::Cavendish
        | JokerKind::Constellation
        | JokerKind::Hologram
        | JokerKind::Vampire
        | JokerKind::Caino
        | JokerKind::Triboulet
        | JokerKind::Yorick
        | JokerKind::Perkeo
        | JokerKind::Chicot => 100,
        JokerKind::CardSharp
        | JokerKind::DriversLicense
        | JokerKind::HangingChad
        | JokerKind::Photograph
        | JokerKind::Throwback
        | JokerKind::Acrobat
        | JokerKind::Blackboard
        | JokerKind::Duo
        | JokerKind::Trio
        | JokerKind::Family
        | JokerKind::Order
        | JokerKind::Tribe
        | JokerKind::Ramen
        | JokerKind::Baseball => 86,
        // Strong +Mult / Scaling +Mult / Chips
        JokerKind::Abstract
        | JokerKind::GrosMichel
        | JokerKind::Supernova
        | JokerKind::RideTheBus
        | JokerKind::GreenJoker
        | JokerKind::RedCard
        | JokerKind::FortuneTeller
        | JokerKind::Swashbuckler
        | JokerKind::Bootstraps
        | JokerKind::Bull
        | JokerKind::Runner
        | JokerKind::Square
        | JokerKind::Wee
        | JokerKind::Stuntman
        | JokerKind::IceCream
        | JokerKind::Popcorn
        | JokerKind::Flash
        | JokerKind::Trousers
        | JokerKind::Banner
        | JokerKind::BlueJoker
        | JokerKind::Fibonacci
        | JokerKind::EvenSteven
        | JokerKind::OddTodd
        | JokerKind::Scholar
        | JokerKind::WalkieTalkie
        | JokerKind::Smiley
        | JokerKind::ScaryFace
        | JokerKind::RaisedFist
        | JokerKind::ShootTheMoon
        | JokerKind::Half
        | JokerKind::MysticSummit
        | JokerKind::Misprint => 70,
        // Hand-specific mult / chips & synergies
        JokerKind::Jolly
        | JokerKind::Zany
        | JokerKind::Mad
        | JokerKind::Crazy
        | JokerKind::Droll
        | JokerKind::Sly
        | JokerKind::Wily
        | JokerKind::Clever
        | JokerKind::Devious
        | JokerKind::Crafty
        | JokerKind::GreedyJoker
        | JokerKind::LustyJoker
        | JokerKind::WrathfulJoker
        | JokerKind::GluttonousJoker
        | JokerKind::Arrowhead
        | JokerKind::OnyxAgate
        | JokerKind::Bloodstone
        | JokerKind::RoughGem
        | JokerKind::Joker
        | JokerKind::Burglar
        | JokerKind::Mime
        | JokerKind::SockAndBuskin
        | JokerKind::Hack
        | JokerKind::Dusk
        | JokerKind::SteelJoker
        | JokerKind::Glass
        | JokerKind::LuckyCat
        | JokerKind::Baron
        | JokerKind::Ancient
        | JokerKind::Idol
        | JokerKind::Castle
        | JokerKind::Erosion
        | JokerKind::FourFingers
        | JokerKind::Shortcut
        | JokerKind::Smeared
        | JokerKind::Splash => 58,
        // Economy / generation Jokers
        JokerKind::Egg
        | JokerKind::Golden
        | JokerKind::Rocket
        | JokerKind::Cloud9
        | JokerKind::Mail
        | JokerKind::ToTheMoon
        | JokerKind::Chaos
        | JokerKind::DelayedGrat
        | JokerKind::Faceless
        | JokerKind::ReservedParking
        | JokerKind::Trading
        | JokerKind::Satellite
        | JokerKind::Cartomancer
        | JokerKind::Hallucination
        | JokerKind::RiffRaff
        | JokerKind::Certificate
        | JokerKind::Invisible
        | JokerKind::MrBones
        | JokerKind::Drunkard
        | JokerKind::Juggler
        | JokerKind::Troubadour
        | JokerKind::Gift => 52,
        // Niche / sacrificial Jokers
        JokerKind::Luchador
        | JokerKind::DietCola
        | JokerKind::TurtleBean
        | JokerKind::Space
        | JokerKind::Burnt
        | JokerKind::Dna
        | JokerKind::Marble
        | JokerKind::Stone
        | JokerKind::MidasMask
        | JokerKind::Vagabond
        | JokerKind::Ticket
        | JokerKind::Hiker
        | JokerKind::Oops => 44,
        _ => 32,
    };
    let ed_bonus = match edition {
        Edition::Polychrome => 24,
        Edition::Holographic => 16,
        Edition::Foil => 10,
        Edition::Negative => 30,
        Edition::None => 0,
    };
    base + ed_bonus
}

fn joker_order_tier(joker: &Joker) -> i32 {
    // Lower tier goes left (+Chips -> +Mult/Neutral -> xMult -> Ceremonial far right).
    match joker.kind {
        JokerKind::Ceremonial => 4,
        JokerKind::Cavendish
        | JokerKind::Stencil
        | JokerKind::Blackboard
        | JokerKind::Constellation
        | JokerKind::Hologram
        | JokerKind::Vampire
        | JokerKind::Madness
        | JokerKind::LoyaltyCard
        | JokerKind::CardSharp
        | JokerKind::Baron
        | JokerKind::Obelisk
        | JokerKind::Photograph
        | JokerKind::LuckyCat
        | JokerKind::Baseball
        | JokerKind::Ramen
        | JokerKind::Ancient
        | JokerKind::Campfire
        | JokerKind::Acrobat
        | JokerKind::Throwback
        | JokerKind::Glass
        | JokerKind::FlowerPot
        | JokerKind::SeeingDouble
        | JokerKind::HitTheRoad
        | JokerKind::Duo
        | JokerKind::Trio
        | JokerKind::Family
        | JokerKind::Order
        | JokerKind::Tribe
        | JokerKind::DriversLicense
        | JokerKind::Caino
        | JokerKind::Triboulet
        | JokerKind::Yorick => 3,
        JokerKind::Joker
        | JokerKind::GreedyJoker
        | JokerKind::LustyJoker
        | JokerKind::WrathfulJoker
        | JokerKind::GluttonousJoker
        | JokerKind::Jolly
        | JokerKind::Zany
        | JokerKind::Mad
        | JokerKind::Crazy
        | JokerKind::Droll
        | JokerKind::Half
        | JokerKind::Abstract
        | JokerKind::Misprint
        | JokerKind::GrosMichel
        | JokerKind::EvenSteven
        | JokerKind::OddTodd
        | JokerKind::Scholar
        | JokerKind::Supernova
        | JokerKind::RideTheBus
        | JokerKind::GreenJoker
        | JokerKind::RedCard
        | JokerKind::FortuneTeller
        | JokerKind::Swashbuckler
        | JokerKind::Popcorn
        | JokerKind::Flash
        | JokerKind::Trousers
        | JokerKind::Bootstraps
        | JokerKind::Fibonacci
        | JokerKind::RaisedFist
        | JokerKind::ShootTheMoon
        | JokerKind::Smiley
        | JokerKind::OnyxAgate
        | JokerKind::WalkieTalkie
        | JokerKind::MysticSummit
        | JokerKind::Erosion => 2,
        _ => {
            if joker.edition == Edition::Polychrome || joker.x_mult > 1.05 {
                3
            } else if joker.edition == Edition::Holographic {
                2
            } else {
                1
            }
        }
    }
}

fn find_desired_joker_move(run: &RunState, obs: &SlotObs) -> Option<(usize, usize)> {
    if obs.op_mask[OP_MOVE_JOKER as usize] == 0 || run.jokers_flipped {
        return None;
    }
    let n = run.jokers.len().min(MAX_JOKERS_OBS);
    let pinned_prefix = run.jokers.iter().take(n).take_while(|j| j.pinned).count();
    if n.saturating_sub(pinned_prefix) < 2 {
        return None;
    }

    // If holding Blueprint, place it immediately to the left of the best non-copy Joker.
    if let Some(bp_idx) = (pinned_prefix..n).find(|&i| run.jokers[i].kind == JokerKind::Blueprint) {
        let best_target = (pinned_prefix..n)
            .filter(|&i| {
                !matches!(
                    run.jokers[i].kind,
                    JokerKind::Blueprint | JokerKind::Brainstorm | JokerKind::Ceremonial
                )
            })
            .max_by_key(|&i| {
                (
                    joker_order_tier(&run.jokers[i]),
                    joker_value_score(run.jokers[i].kind, run.jokers[i].edition),
                )
            });
        if let Some(target_idx) = best_target
            && bp_idx + 1 != target_idx
        {
            let dst = if bp_idx < target_idx {
                target_idx - 1
            } else {
                target_idx
            };
            if dst >= pinned_prefix
                && dst != bp_idx
                && obs.joker_move_src_mask[bp_idx] == 1
                && obs.joker_move_dst_mask[dst] == 1
            {
                return Some((bp_idx, dst));
            }
        }
    }

    // Check tier ordering outside Blueprint.
    let movable_indices: Vec<usize> = (pinned_prefix..n)
        .filter(|&i| run.jokers[i].kind != JokerKind::Blueprint)
        .collect();
    for pos in 0..movable_indices.len().saturating_sub(1) {
        let a = movable_indices[pos];
        let b = movable_indices[pos + 1];
        if joker_order_tier(&run.jokers[a]) > joker_order_tier(&run.jokers[b])
            && obs.joker_move_src_mask[a] == 1
            && obs.joker_move_dst_mask[b] == 1
        {
            return Some((a, b));
        }
    }
    None
}

fn estimate_play_score(run: &RunState, indices: &[usize]) -> (PokerHand, f64, usize) {
    let cards: Vec<Card> = indices.iter().map(|&i| run.hand[i]).collect();
    let rules = run.poker_rules();
    let base = score_hand_with_rules(&cards, &run.hand_levels, rules);
    let canonical = base.hand.canonical();

    if run.boss_active() {
        match run.boss {
            BossId::Psychic if cards.len() < 5 => {
                return (base.hand, 0.0, base.scoring_indices.len());
            }
            BossId::Eye if run.seen_hands.contains(&canonical) => {
                return (base.hand, 0.0, base.scoring_indices.len());
            }
            BossId::Mouth
                if run
                    .current_hand_type
                    .is_some_and(|only| only.canonical() != canonical) =>
            {
                return (base.hand, 0.0, base.scoring_indices.len());
            }
            _ => {}
        }
    }

    let mut chips = base.base_chips as f64;
    let mut mult = base.base_mult as f64;
    let mut x_mult = 1.0_f64;

    if run.boss_active() && run.boss == BossId::Flint {
        chips = (chips * 0.5).floor();
        mult = (mult * 0.5).floor().max(1.0);
    }

    let pareidolia = run
        .jokers
        .iter()
        .any(|j| j.kind == JokerKind::Pareidolia && !j.debuffed);

    for &idx in &base.scoring_indices {
        let c = cards[idx];
        if c.debuffed {
            continue;
        }
        let reps = if c.seal == Seal::Red { 2.0 } else { 1.0 };
        chips += c.chips() as f64 * reps;
        match c.enhancement {
            Enhancement::Bonus => chips += 30.0 * reps,
            Enhancement::Mult => mult += 4.0 * reps,
            Enhancement::Glass => x_mult *= 2.0_f64.powf(reps),
            Enhancement::Lucky => mult += 4.0 * reps,
            _ => {}
        }
        match c.edition {
            Edition::Foil => chips += 50.0,
            Edition::Holographic => mult += 10.0,
            Edition::Polychrome => x_mult *= 1.5,
            _ => {}
        }
    }

    // Held-in-hand Steel / Baron / Shoot the Moon approximation
    for (hi, &c) in run.hand.iter().enumerate() {
        if indices.contains(&hi) || c.debuffed {
            continue;
        }
        if c.enhancement == Enhancement::Steel {
            x_mult *= 1.5;
        }
    }

    // Coarse Joker contributions for better play/discard decisions
    for j in &run.jokers {
        if j.debuffed {
            continue;
        }
        match j.edition {
            Edition::Foil => chips += 50.0,
            Edition::Holographic => mult += 10.0,
            Edition::Polychrome => x_mult *= 1.5,
            _ => {}
        }
        x_mult *= j.x_mult.max(1.0);
        match j.kind {
            JokerKind::Joker => mult += 4.0,
            JokerKind::Abstract => mult += 3.0 * run.jokers.len() as f64,
            JokerKind::Half if cards.len() <= 3 => mult += 20.0,
            JokerKind::Jolly if canonical >= PokerHand::Pair => mult += 8.0,
            JokerKind::Zany if canonical >= PokerHand::ThreeOfAKind => mult += 12.0,
            JokerKind::Mad
                if canonical == PokerHand::TwoPair || canonical == PokerHand::FullHouse =>
            {
                mult += 10.0
            }
            JokerKind::Crazy
                if canonical == PokerHand::Straight || canonical == PokerHand::StraightFlush =>
            {
                mult += 12.0
            }
            JokerKind::Droll
                if canonical == PokerHand::Flush
                    || canonical == PokerHand::StraightFlush
                    || canonical == PokerHand::FlushHouse
                    || canonical == PokerHand::FlushFive =>
            {
                mult += 10.0
            }
            JokerKind::Sly if canonical >= PokerHand::Pair => chips += 50.0,
            JokerKind::Wily if canonical >= PokerHand::ThreeOfAKind => chips += 100.0,
            JokerKind::Clever
                if canonical == PokerHand::TwoPair || canonical == PokerHand::FullHouse =>
            {
                chips += 80.0
            }
            JokerKind::Devious
                if canonical == PokerHand::Straight || canonical == PokerHand::StraightFlush =>
            {
                chips += 100.0
            }
            JokerKind::Crafty
                if canonical == PokerHand::Flush
                    || canonical == PokerHand::StraightFlush
                    || canonical == PokerHand::FlushHouse
                    || canonical == PokerHand::FlushFive =>
            {
                chips += 80.0
            }
            JokerKind::Duo if canonical >= PokerHand::Pair => x_mult *= 2.0,
            JokerKind::Trio if canonical >= PokerHand::ThreeOfAKind => x_mult *= 3.0,
            JokerKind::Family
                if canonical == PokerHand::FourOfAKind || canonical == PokerHand::FiveOfAKind =>
            {
                x_mult *= 4.0
            }
            JokerKind::Order
                if canonical == PokerHand::Straight || canonical == PokerHand::StraightFlush =>
            {
                x_mult *= 3.0
            }
            JokerKind::Tribe
                if canonical == PokerHand::Flush
                    || canonical == PokerHand::StraightFlush
                    || canonical == PokerHand::FlushHouse
                    || canonical == PokerHand::FlushFive =>
            {
                x_mult *= 2.0
            }
            JokerKind::Banner => chips += 30.0 * run.discards_left as f64,
            JokerKind::MysticSummit if run.discards_left == 0 => mult += 15.0,
            JokerKind::Stuntman => chips += 250.0,
            JokerKind::BlueJoker => chips += 2.0 * run.deck.len() as f64,
            JokerKind::Acrobat if run.hands_left == 1 => x_mult *= 3.0,
            JokerKind::Blackboard => {
                let all_black = run.hand.iter().enumerate().all(|(hi, hc)| {
                    indices.contains(&hi)
                        || matches!(hc.suit, Suit::Spades | Suit::Clubs)
                        || hc.enhancement == Enhancement::Wild
                });
                if all_black {
                    x_mult *= 3.0;
                }
            }
            JokerKind::Swashbuckler => {
                let sell_sum: i32 = run.jokers.iter().map(|jk| jk.sell_value()).sum();
                mult += (sell_sum - j.sell_value()).max(0) as f64;
            }
            JokerKind::Photograph => {
                let has_face = base
                    .scoring_indices
                    .iter()
                    .any(|&si| !cards[si].debuffed && card_is_face(cards[si], pareidolia));
                if has_face {
                    x_mult *= 2.0;
                }
            }
            JokerKind::GrosMichel | JokerKind::Popcorn => mult += j.state.max(0) as f64,
            JokerKind::IceCream | JokerKind::Runner | JokerKind::Square => {
                chips += j.state.max(0) as f64
            }
            JokerKind::GreenJoker
            | JokerKind::RideTheBus
            | JokerKind::RedCard
            | JokerKind::Flash
            | JokerKind::Trousers
            | JokerKind::FortuneTeller
            | JokerKind::Supernova => mult += j.state.max(0) as f64,
            _ => {}
        }
    }

    let raw = chips * mult * x_mult;
    let final_score = if run.deck_kind == balatro_core::content::DeckKind::Plasma {
        let avg = (chips + mult * x_mult) * 0.5;
        avg * avg
    } else {
        raw
    };
    (base.hand, final_score, base.scoring_indices.len())
}

fn find_best_play(run: &RunState, forced_slot: Option<usize>) -> (Vec<usize>, PokerHand, f64) {
    let hand_n = run.hand.len().min(MAX_HAND);
    // If hand_n > 11, restrict candidates cleanly while preserving forced card and strong combinations.
    let candidates: Vec<usize> = if hand_n <= 11 {
        (0..hand_n).collect()
    } else {
        let mut idx_rank: Vec<usize> = (0..hand_n).collect();
        idx_rank.sort_by_key(|&i| {
            let forced_bonus = if forced_slot == Some(i) { 1000 } else { 0 };
            let c = run.hand[i];
            std::cmp::Reverse(
                forced_bonus
                    + c.rank.value() as i32 * 4
                    + if c.enhancement != Enhancement::None {
                        20
                    } else {
                        0
                    },
            )
        });
        idx_rank.truncate(11);
        idx_rank.sort_unstable();
        idx_rank
    };

    let m = candidates.len();
    let has_half = run
        .jokers
        .iter()
        .any(|j| j.kind == JokerKind::Half && !j.debuffed);

    let mut best_indices = vec![forced_slot.unwrap_or(0).min(hand_n.saturating_sub(1))];
    let mut best_hand = PokerHand::HighCard;
    let mut best_score = -1.0_f64;
    let mut best_tiebreak = -1.0_f64;

    // Enumerate all non-empty subsets of size 1..=5 via bitmask over `candidates`
    for mask in 1_u32..(1_u32 << m) {
        let cnt = mask.count_ones();
        if cnt == 0 || cnt > 5 {
            continue;
        }
        let mut subset = Vec::with_capacity(cnt as usize);
        for (bit, &cand) in candidates.iter().enumerate().take(m) {
            if (mask & (1_u32 << bit)) != 0 {
                subset.push(cand);
            }
        }
        if let Some(f) = forced_slot
            && !subset.contains(&f)
        {
            continue;
        }
        let (hand_type, score, scoring_cnt) = estimate_play_score(run, &subset);
        // Subtle tie-breaker: prefer keeping Steel/Gold/BlueSeal cards in hand when not scoring,
        // and slightly prefer shedding weak extra cards on low hands when Half Joker is absent.
        let mut tie = score;
        if !has_half && score > 0.0 && subset.len() > scoring_cnt {
            let mut junk_bonus = 0.0_f64;
            for &idx in &subset {
                let c = run.hand[idx];
                if matches!(c.enhancement, Enhancement::Steel | Enhancement::Gold)
                    || matches!(c.seal, Seal::Blue | Seal::Purple)
                {
                    junk_bonus -= 50.0;
                } else if !run.is_card_hidden(c) && c.rank.value() <= 9 {
                    junk_bonus += 0.5;
                }
            }
            tie += junk_bonus;
        }
        if tie > best_tiebreak || (best_score <= 0.0 && score > 0.0) {
            best_score = score;
            best_tiebreak = tie;
            best_hand = hand_type;
            best_indices = subset;
        }
    }

    // Reorder played cards so strongest scoring face/enhanced card comes first for Hanging Chad / Photograph
    best_indices.sort_by_key(|&idx| {
        let c = run.hand[idx];
        let weight = if c.enhancement == Enhancement::Glass {
            400
        } else if c.edition == Edition::Polychrome {
            300
        } else if c.seal == Seal::Red {
            250
        } else if c.rank.value() >= 11 {
            200 + c.rank.value() as i32
        } else {
            c.rank.value() as i32
        };
        std::cmp::Reverse(weight)
    });

    (best_indices, best_hand, best_score.max(0.0))
}

fn choose_discard_indices(run: &RunState, forced_slot: Option<usize>) -> Option<Vec<usize>> {
    let hand_n = run.hand.len().min(MAX_HAND);
    if hand_n == 0 || run.discards_left == 0 {
        return None;
    }

    // Count ranks and suits among visible cards
    let mut rank_counts = [0_usize; 15];
    let mut suit_counts = [0_usize; 4];
    for i in 0..hand_n {
        let c = run.hand[i];
        if run.is_card_hidden(c) {
            continue;
        }
        rank_counts[c.rank.value() as usize] += 1;
        suit_counts[c.suit.index() as usize] += 1;
    }

    let (best_suit, best_suit_cnt) = suit_counts
        .iter()
        .enumerate()
        .max_by_key(|(_, cnt)| **cnt)
        .map(|(s, cnt)| (s, *cnt))
        .unwrap_or((0, 0));
    let flush_chase = best_suit_cnt >= 3;

    // Score each card's "keep priority" (lower = better candidate to discard)
    let mut scored: Vec<(i32, usize)> = (0..hand_n)
        .filter(|&i| forced_slot != Some(i))
        .map(|i| {
            let c = run.hand[i];
            if run.is_card_hidden(c) {
                return (5, i);
            }
            let r = c.rank.value() as usize;
            let s = c.suit.index() as usize;
            let mut keep = r as i32;
            if rank_counts[r] >= 2 {
                keep += 100 * (rank_counts[r] as i32 - 1);
            }
            if flush_chase && s == best_suit {
                keep += 65;
            }
            if matches!(
                c.enhancement,
                Enhancement::Steel | Enhancement::Gold | Enhancement::Glass
            ) {
                keep += 80;
            }
            if c.seal == Seal::Purple {
                keep -= 120; // Actively discard Purple Seal for Tarot!
            } else if matches!(c.seal, Seal::Blue | Seal::Red) {
                keep += 70;
            }
            if c.debuffed {
                keep -= 40;
            }
            (keep, i)
        })
        .collect();

    scored.sort_by_key(|&(keep, idx)| (keep, idx));

    let mut discards: Vec<usize> = scored
        .into_iter()
        .filter(|&(keep, _)| keep < 95)
        .take(if forced_slot.is_some() { 4 } else { 5 })
        .map(|(_, idx)| idx)
        .collect();

    if discards.is_empty() {
        return None;
    }
    if let Some(f) = forced_slot {
        // Only force-discard if forced card isn't part of a pair/ace/high enhancement
        let fc = run.hand[f];
        if rank_counts[fc.rank.value() as usize] >= 2 || fc.rank == Rank::Ace {
            return None;
        }
        discards.insert(0, f);
    }
    discards.truncate(5);
    Some(discards)
}

fn choose_consumable_targets(
    run: &RunState,
    kind: ConsumableKind,
    obs: &SlotObs,
) -> Option<Vec<usize>> {
    let hand_n = run.hand.len().min(MAX_HAND);
    let (min_t, max_t) = RunState::consumable_target_range(kind)?;
    if hand_n < min_t {
        return None;
    }
    let mut ranked: Vec<usize> = (0..hand_n).collect();

    match kind {
        ConsumableKind::Spectral(SpectralKind::Aura) => {
            let slot = (0..hand_n)
                .filter(|&i| obs.hand_aura_ok[i] == 1)
                .max_by_key(|&i| run.hand[i].rank.value())?;
            Some(vec![slot])
        }
        ConsumableKind::Tarot(TarotKind::HangedMan) => {
            ranked.sort_by_key(|&i| {
                let c = run.hand[i];
                let enh_pen = if c.enhancement != Enhancement::None {
                    50
                } else {
                    0
                };
                let seal_pen = if c.seal != Seal::None { 60 } else { 0 };
                c.rank.value() as i32 + enh_pen + seal_pen
            });
            let picks: Vec<usize> = ranked
                .into_iter()
                .filter(|&i| {
                    run.hand[i].rank.value() <= 9 && run.hand[i].enhancement == Enhancement::None
                })
                .take(max_t)
                .collect();
            if picks.len() >= min_t {
                Some(picks)
            } else {
                // In PackTarget we might still want lowest cards
                let mut all_idx: Vec<usize> = (0..hand_n).collect();
                all_idx.sort_by_key(|&i| run.hand[i].rank.value());
                Some(all_idx.into_iter().take(min_t).collect())
            }
        }
        ConsumableKind::Tarot(TarotKind::Death) => {
            if hand_n < 2 {
                return None;
            }
            // Death copies the rightmost selected card onto the leftmost selected card.
            let card_val = |c: Card| -> i32 {
                c.rank.value() as i32 * 4
                    + if c.enhancement != Enhancement::None {
                        30
                    } else {
                        0
                    }
                    + if c.edition != Edition::None { 40 } else { 0 }
                    + if c.seal != Seal::None { 35 } else { 0 }
            };
            let mut best_pair: Option<(i32, usize, usize)> = None;
            for right in 1..hand_n {
                for left in 0..right {
                    let gain = card_val(run.hand[right]) - card_val(run.hand[left]);
                    if best_pair.is_none_or(|(g, _, _)| gain > g) {
                        best_pair = Some((gain, left, right));
                    }
                }
            }
            let (_, left, right) = best_pair?;
            Some(vec![left, right])
        }
        ConsumableKind::Tarot(
            TarotKind::Star | TarotKind::Moon | TarotKind::Sun | TarotKind::World,
        ) => {
            let target_suit = match kind {
                ConsumableKind::Tarot(TarotKind::Star) => Suit::Diamonds,
                ConsumableKind::Tarot(TarotKind::Moon) => Suit::Clubs,
                ConsumableKind::Tarot(TarotKind::Sun) => Suit::Hearts,
                _ => Suit::Spades,
            };
            let mut non_matching: Vec<usize> = (0..hand_n)
                .filter(|&i| run.hand[i].suit != target_suit)
                .collect();
            non_matching.sort_by_key(|&i| std::cmp::Reverse(run.hand[i].rank.value()));
            if non_matching.len() >= min_t {
                Some(non_matching.into_iter().take(max_t).collect())
            } else {
                Some((0..hand_n).take(min_t).collect())
            }
        }
        _ => {
            ranked.sort_by_key(|&i| {
                let c = run.hand[i];
                let unenhanced_bonus = if c.enhancement == Enhancement::None {
                    40
                } else {
                    0
                };
                std::cmp::Reverse(unenhanced_bonus + c.rank.value() as i32)
            });
            Some(ranked.into_iter().take(max_t).collect())
        }
    }
}

fn should_use_consumable_now(run: &RunState, idx: usize, obs: &SlotObs) -> Option<FactoredAction> {
    if obs.op_mask[OP_USE_CONSUMABLE as usize] == 0 || obs.cons_use_mask[idx] == 0 {
        return None;
    }
    let c = &run.consumables[idx];
    let ok_use = match c.kind {
        ConsumableKind::Planet(_) => true,
        ConsumableKind::Tarot(TarotKind::Hermit) => run.money >= 5,
        ConsumableKind::Tarot(TarotKind::Temperance) => {
            run.jokers.iter().map(|j| j.sell_value()).sum::<i32>() >= 4
        }
        ConsumableKind::Tarot(TarotKind::Judgement)
        | ConsumableKind::Tarot(TarotKind::WheelOfFortune)
        | ConsumableKind::Tarot(TarotKind::HighPriestess)
        | ConsumableKind::Tarot(TarotKind::Emperor)
        | ConsumableKind::Tarot(TarotKind::Fool)
        | ConsumableKind::Spectral(SpectralKind::Soul)
        | ConsumableKind::Spectral(SpectralKind::BlackHole)
        | ConsumableKind::Spectral(SpectralKind::Hex)
        | ConsumableKind::Spectral(SpectralKind::Ankh) => {
            !matches!(c.kind, ConsumableKind::Spectral(SpectralKind::Ankh)) || run.jokers.len() == 1
        }
        ConsumableKind::Tarot(TarotKind::HangedMan) => {
            run.phase == Phase::Playing
                && (0..run.hand.len().min(MAX_HAND)).any(|i| {
                    run.hand[i].rank.value() <= 8 && run.hand[i].enhancement == Enhancement::None
                })
        }
        ConsumableKind::Tarot(TarotKind::Death) => {
            if run.phase != Phase::Playing {
                false
            } else {
                let n = run.hand.len().min(MAX_HAND);
                (1..n).any(|r| {
                    (0..r).any(|l| run.hand[r].rank.value() >= run.hand[l].rank.value() + 4)
                })
            }
        }
        ConsumableKind::Tarot(
            TarotKind::Magician
            | TarotKind::Empress
            | TarotKind::Heirophant
            | TarotKind::Lovers
            | TarotKind::Chariot
            | TarotKind::Justice
            | TarotKind::Strength
            | TarotKind::Devil
            | TarotKind::Star
            | TarotKind::Moon
            | TarotKind::Sun
            | TarotKind::World,
        )
        | ConsumableKind::Spectral(
            SpectralKind::Aura
            | SpectralKind::Talisman
            | SpectralKind::DejaVu
            | SpectralKind::Trance
            | SpectralKind::Medium
            | SpectralKind::Cryptid,
        ) => run.phase == Phase::Playing,
        _ => false,
    };
    if !ok_use {
        return None;
    }

    if RunState::consumable_target_range(c.kind).is_some() {
        let targets = choose_consumable_targets(run, c.kind, obs)?;
        Some(FactoredAction {
            op_type: OP_USE_CONSUMABLE,
            slot_primary: idx as i32,
            slot_secondary: 0,
            cards: pack_cards(&targets),
        })
    } else {
        Some(FactoredAction {
            op_type: OP_USE_CONSUMABLE,
            slot_primary: idx as i32,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        })
    }
}

fn voucher_priority(v: VoucherKind) -> i32 {
    match v {
        VoucherKind::Antimatter
        | VoucherKind::Grabber
        | VoucherKind::NachoTong
        | VoucherKind::PaintBrush
        | VoucherKind::Palette
        | VoucherKind::ClearanceSale
        | VoucherKind::Liquidation => 95,
        VoucherKind::OverstockNorm
        | VoucherKind::OverstockPlus
        | VoucherKind::Wasteful
        | VoucherKind::Recyclomancy
        | VoucherKind::Telescope
        | VoucherKind::CrystalBall => 82,
        VoucherKind::SeedMoney
        | VoucherKind::MoneyTree
        | VoucherKind::RerollSurplus
        | VoucherKind::RerollGlut
        | VoucherKind::Observatory
        | VoucherKind::Hone
        | VoucherKind::GlowUp => 72,
        _ => 30,
    }
}

fn booster_priority(b: BoosterKind, jokers_full: bool) -> i32 {
    match b {
        BoosterKind::BuffoonMega | BoosterKind::BuffoonJumbo | BoosterKind::BuffoonNormal => {
            if jokers_full {
                15
            } else {
                85
            }
        }
        BoosterKind::CelestialMega | BoosterKind::CelestialJumbo | BoosterKind::CelestialNormal => {
            72
        }
        BoosterKind::ArcanaMega | BoosterKind::ArcanaJumbo | BoosterKind::ArcanaNormal => 65,
        BoosterKind::SpectralMega | BoosterKind::SpectralJumbo | BoosterKind::SpectralNormal => 60,
        BoosterKind::StandardMega | BoosterKind::StandardJumbo | BoosterKind::StandardNormal => 30,
    }
}

pub fn select_heuristic_action(
    run: &RunState,
    obs: &SlotObs,
    _moves_left: u8,
    _pack_cancels_left: u8,
) -> FactoredAction {
    match run.phase {
        Phase::BlindSelect => {
            // Optionally skip Ante 1 Small Blind for Investment / Negative / Rare tags
            if run.ante == 1
                && run.blind == BlindKind::Small
                && obs.op_mask[OP_SKIP_BLIND as usize] == 1
                && matches!(
                    run.small_tag,
                    Some(
                        TagKind::Investment
                            | TagKind::Rare
                            | TagKind::Negative
                            | TagKind::Polychrome
                    )
                )
            {
                return FactoredAction {
                    op_type: OP_SKIP_BLIND,
                    slot_primary: 0,
                    slot_secondary: 0,
                    cards: [CARD_STOP; 5],
                };
            }
            FactoredAction {
                op_type: OP_SELECT_BLIND,
                slot_primary: 0,
                slot_secondary: 0,
                cards: [CARD_STOP; 5],
            }
        }
        Phase::Playing => {
            // 1. Order Jokers if clearly misordered
            if let Some((src, dst)) = find_desired_joker_move(run, obs) {
                return FactoredAction {
                    op_type: OP_MOVE_JOKER,
                    slot_primary: src as i32,
                    slot_secondary: dst as i32,
                    cards: [CARD_STOP; 5],
                };
            }
            // 2. Use beneficial consumables in tray
            for i in 0..run.consumables.len().min(MAX_CONSUMABLES_OBS) {
                if let Some(act) = should_use_consumable_now(run, i, obs) {
                    return act;
                }
            }

            let forced_slot = if obs.forced_card_slot >= 0 {
                Some(obs.forced_card_slot as usize)
            } else {
                None
            };

            let (best_play, best_hand, best_score) = find_best_play(run, forced_slot);
            let remaining = (run.target_score - run.round_score).max(0.0);
            let per_hand = remaining / (run.hands_left.max(1) as f64);

            let should_play = obs.op_mask[OP_DISCARD as usize] == 0
                || run.hands_left <= 1
                || best_score >= remaining
                || best_hand >= PokerHand::Flush
                || (best_hand >= PokerHand::TwoPair && best_score >= per_hand * 0.75)
                || best_score >= per_hand * 1.1;

            if !should_play
                && obs.op_mask[OP_DISCARD as usize] == 1
                && let Some(discard_indices) = choose_discard_indices(run, forced_slot)
            {
                return FactoredAction {
                    op_type: OP_DISCARD,
                    slot_primary: 0,
                    slot_secondary: 0,
                    cards: pack_cards(&discard_indices),
                };
            }

            FactoredAction {
                op_type: OP_PLAY,
                slot_primary: 0,
                slot_secondary: 0,
                cards: pack_cards(&best_play),
            }
        }
        Phase::Shop => {
            // 1. Reorder jokers (also moves Ceremonial right)
            if let Some((src, dst)) = find_desired_joker_move(run, obs) {
                return FactoredAction {
                    op_type: OP_MOVE_JOKER,
                    slot_primary: src as i32,
                    slot_secondary: dst as i32,
                    cards: [CARD_STOP; 5],
                };
            }
            // 2. Use held Planet / Hermit / Temperance / Judgement
            for i in 0..run.consumables.len().min(MAX_CONSUMABLES_OBS) {
                if let Some(act) = should_use_consumable_now(run, i, obs) {
                    return act;
                }
            }

            let shop = match &run.shop {
                Some(s) => s,
                None => {
                    return FactoredAction {
                        op_type: OP_CASH_OUT,
                        slot_primary: 0,
                        slot_secondary: 0,
                        cards: [CARD_STOP; 5],
                    };
                }
            };

            let jokers_full = run.jokers.len() >= run.joker_slots;

            // 3. Evaluate best Joker to buy (or upgrade weak non-Eternal Joker when full)
            let mut best_joker_buy: Option<(i32, usize)> = None;
            for (i, item) in shop.items.iter().take(MAX_SHOP_ITEMS).enumerate() {
                if let ShopItemKind::Joker(jk) = &item.kind {
                    let score = joker_value_score(jk.kind, jk.edition);
                    let interest_floor = if run.ante >= 2 && run.jokers.len() >= 2 && score < 85 {
                        10
                    } else {
                        0
                    };
                    if obs.shop_buy_mask[i] == 1
                        && run.money - item.cost >= interest_floor
                        && best_joker_buy.is_none_or(|(bs, _)| score > bs)
                    {
                        best_joker_buy = Some((score, i));
                    }
                }
            }
            if let Some((score, idx)) = best_joker_buy
                && (score >= 42 || run.jokers.len() < 2)
            {
                return FactoredAction {
                    op_type: OP_BUY_SHOP,
                    slot_primary: idx as i32,
                    slot_secondary: 0,
                    cards: [CARD_STOP; 5],
                };
            }

            // If joker slots full, consider selling weakest non-eternal Joker if an A/S-tier shop Joker is affordable
            if jokers_full
                && let Some((weak_idx, weak_score)) = run
                    .jokers
                    .iter()
                    .take(MAX_JOKERS_OBS)
                    .enumerate()
                    .filter(|(i, _)| obs.joker_sell_mask[*i] == 1)
                    .map(|(i, j)| (i, joker_value_score(j.kind, j.edition)))
                    .min_by_key(|&(_, s)| s)
            {
                let strong_shop =
                    shop.items
                        .iter()
                        .take(MAX_SHOP_ITEMS)
                        .any(|item| match &item.kind {
                            ShopItemKind::Joker(jk) => {
                                let new_s = joker_value_score(jk.kind, jk.edition);
                                new_s >= weak_score + 20
                                    && run.money + run.jokers[weak_idx].sell_value() >= item.cost
                            }
                            _ => false,
                        });
                if strong_shop && obs.op_mask[OP_SELL_JOKER as usize] == 1 {
                    return FactoredAction {
                        op_type: OP_SELL_JOKER,
                        slot_primary: weak_idx as i32,
                        slot_secondary: 0,
                        cards: [CARD_STOP; 5],
                    };
                }
            }

            // 4. Buy and use Planets / Hermit / Temperance
            for (i, item) in shop.items.iter().take(MAX_SHOP_ITEMS).enumerate() {
                if obs.shop_buy_use_mask[i] == 1
                    && let ShopItemKind::Consumable(c) = &item.kind
                {
                    let worth = match c.kind {
                        ConsumableKind::Planet(hand) => {
                            let played = run.hand_play_counts[hand.index() as usize];
                            played > 0
                                || matches!(
                                    hand,
                                    PokerHand::Pair
                                        | PokerHand::TwoPair
                                        | PokerHand::Flush
                                        | PokerHand::Straight
                                        | PokerHand::FullHouse
                                )
                        }
                        ConsumableKind::Tarot(TarotKind::Hermit) => run.money >= item.cost + 4,
                        ConsumableKind::Tarot(TarotKind::Temperance) => {
                            run.jokers.iter().map(|j| j.sell_value()).sum::<i32>() >= item.cost + 3
                        }
                        ConsumableKind::Tarot(TarotKind::WheelOfFortune) => run.money >= 15,
                        _ => false,
                    };
                    if worth {
                        return FactoredAction {
                            op_type: OP_BUY_AND_USE_SHOP,
                            slot_primary: i as i32,
                            slot_secondary: 0,
                            cards: [CARD_STOP; 5],
                        };
                    }
                }
            }

            // 5. Buy high-priority Voucher
            for (i, item) in shop.items.iter().take(MAX_SHOP_ITEMS).enumerate() {
                if obs.shop_buy_mask[i] == 1
                    && let ShopItemKind::Voucher(v) = &item.kind
                    && voucher_priority(*v) >= 70
                    && (run.money - item.cost >= 10 || run.jokers.len() >= 2)
                {
                    return FactoredAction {
                        op_type: OP_BUY_SHOP,
                        slot_primary: i as i32,
                        slot_secondary: 0,
                        cards: [CARD_STOP; 5],
                    };
                }
            }

            // 6. Buy useful Booster Pack
            let mut best_pack: Option<(i32, usize)> = None;
            for (i, item) in shop.items.iter().take(MAX_SHOP_ITEMS).enumerate() {
                if obs.shop_buy_mask[i] == 1
                    && let ShopItemKind::Pack(pk) = &item.kind
                {
                    let prio = booster_priority(*pk, jokers_full);
                    let buffer = if matches!(
                        pk,
                        BoosterKind::BuffoonNormal
                            | BoosterKind::BuffoonJumbo
                            | BoosterKind::BuffoonMega
                    ) && !jokers_full
                    {
                        0
                    } else if run.ante >= 2 {
                        6
                    } else {
                        2
                    };
                    if prio >= 58
                        && run.money - item.cost >= buffer
                        && best_pack.is_none_or(|(bp, _)| prio > bp)
                    {
                        best_pack = Some((prio, i));
                    }
                }
            }
            if let Some((_, idx)) = best_pack {
                return FactoredAction {
                    op_type: OP_BUY_SHOP,
                    slot_primary: idx as i32,
                    slot_secondary: 0,
                    cards: [CARD_STOP; 5],
                };
            }

            // 7. Reroll if free or rich with open joker slots
            if obs.op_mask[OP_REROLL_SHOP as usize] == 1
                && (shop.free_rerolls > 0
                    || (run.money >= shop.effective_reroll_cost() + 26 && !jokers_full))
            {
                return FactoredAction {
                    op_type: OP_REROLL_SHOP,
                    slot_primary: 0,
                    slot_secondary: 0,
                    cards: [CARD_STOP; 5],
                };
            }

            FactoredAction {
                op_type: OP_CASH_OUT,
                slot_primary: 0,
                slot_secondary: 0,
                cards: [CARD_STOP; 5],
            }
        }
        Phase::PackOpen => {
            if let Some(pack) = &run.pack {
                let mut best: Option<(i32, usize)> = None;
                for (i, opt) in pack.options.iter().take(MAX_PACK_OPTIONS).enumerate() {
                    if obs.pack_pick_mask[i] == 0 {
                        continue;
                    }
                    let prio = match opt {
                        PackOption::Joker(jk) => 200 + joker_value_score(jk.kind, jk.edition),
                        PackOption::Consumable(c) => match c.kind {
                            ConsumableKind::Planet(hand) => {
                                let cnt = run.hand_play_counts[hand.index() as usize] as i32;
                                120 + cnt * 10
                                    + match hand {
                                        PokerHand::Pair | PokerHand::TwoPair | PokerHand::Flush => {
                                            15
                                        }
                                        _ => 5,
                                    }
                            }
                            ConsumableKind::Spectral(SpectralKind::Soul) => 300,
                            ConsumableKind::Spectral(
                                SpectralKind::Immolate
                                | SpectralKind::Talisman
                                | SpectralKind::DejaVu
                                | SpectralKind::Trance
                                | SpectralKind::Aura,
                            ) => 150,
                            ConsumableKind::Tarot(
                                TarotKind::Hermit | TarotKind::Temperance | TarotKind::Judgement,
                            ) => 160,
                            ConsumableKind::Tarot(
                                TarotKind::Justice
                                | TarotKind::Chariot
                                | TarotKind::Empress
                                | TarotKind::Heirophant
                                | TarotKind::Magician
                                | TarotKind::HangedMan
                                | TarotKind::Death,
                            ) => 140,
                            _ => 80,
                        },
                        PackOption::Card(card) => {
                            50 + card.rank.value() as i32
                                + if card.enhancement != Enhancement::None {
                                    25
                                } else {
                                    0
                                }
                                + if card.edition != Edition::None { 30 } else { 0 }
                                + if card.seal != Seal::None { 30 } else { 0 }
                        }
                    };
                    if best.is_none_or(|(bp, _)| prio > bp) {
                        best = Some((prio, i));
                    }
                }
                if let Some((_, idx)) = best {
                    return FactoredAction {
                        op_type: OP_PICK_PACK,
                        slot_primary: idx as i32,
                        slot_secondary: 0,
                        cards: [CARD_STOP; 5],
                    };
                }
            }
            FactoredAction {
                op_type: OP_SKIP_PACK,
                slot_primary: 0,
                slot_secondary: 0,
                cards: [CARD_STOP; 5],
            }
        }
        Phase::PackTarget => {
            if obs.op_mask[OP_CONFIRM_PACK_TARGET as usize] == 1
                && let Some((_, c)) = run.pending_pack_consumable
                && let Some(targets) = choose_consumable_targets(run, c.kind, obs)
            {
                return FactoredAction {
                    op_type: OP_CONFIRM_PACK_TARGET,
                    slot_primary: 0,
                    slot_secondary: 0,
                    cards: pack_cards(&targets),
                };
            }
            FactoredAction {
                op_type: OP_SKIP_PACK,
                slot_primary: 0,
                slot_secondary: 0,
                cards: [CARD_STOP; 5],
            }
        }
        Phase::CashOut => FactoredAction {
            op_type: OP_CASH_OUT,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        },
        Phase::RoundEnd | Phase::GameOver | Phase::Win => FactoredAction {
            op_type: OP_CASH_OUT,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        },
    }
}
