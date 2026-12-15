//! Deterministic/Monte-Carlo play subset enumeration and tactical play evaluation.

use balatro_core::cards::{Rank, Suit};
use balatro_core::content::{BossId, Edition, Enhancement, JokerKind, Seal, card_is_face};
use balatro_core::poker::PokerHand;
use balatro_core::run::{Phase, RunState};
use balatro_core::scoring::score_hand_with_rules;

use crate::sandbox::{SandboxTemplate, forced_card_slot, has_stochastic_scoring};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardSubset {
    cards: [usize; 5],
    len: u8,
}

impl CardSubset {
    #[inline]
    pub fn as_slice(&self) -> &[usize] {
        &self.cards[..usize::from(self.len)]
    }

    #[inline]
    pub fn to_vec(&self) -> Vec<usize> {
        self.as_slice().to_vec()
    }
}

#[derive(Debug, Clone)]
pub struct PlayEval {
    pub indices: Vec<usize>,
    pub mean_score: f64,
    pub min_score: f64,
    pub p_win: f64,
    pub p_bones: f64,
    pub econ_value: f64,
    pub glass_played: usize,
    pub hand: PokerHand,
    pub utility: f64,
}

fn joker_active(run: &RunState, kind: JokerKind) -> bool {
    !run.jokers_flipped && run.jokers.iter().any(|j| !j.debuffed && j.kind == kind)
}

fn pareidolia_active(run: &RunState) -> bool {
    run.jokers
        .iter()
        .any(|j| !j.debuffed && j.kind == JokerKind::Pareidolia)
}

fn has_stone_like_utility_card(run: &RunState, idx: usize) -> f64 {
    let Some(&c) = run.hand.get(idx) else {
        return 0.0;
    };
    if run.is_card_hidden(c) || c.debuffed {
        return 0.0;
    }
    let mut bonus = 0.0;
    if c.enhancement == Enhancement::Steel {
        bonus += 2.5;
    }
    if c.enhancement == Enhancement::Gold {
        bonus += 2.0;
    }
    if c.seal == Seal::Blue {
        bonus += 2.0;
    }
    if c.seal == Seal::Red && c.enhancement == Enhancement::Steel {
        bonus += 1.5;
    }
    if joker_active(run, JokerKind::Baron)
        && c.enhancement != Enhancement::Stone
        && c.rank == Rank::King
    {
        bonus += 2.5;
    }
    if joker_active(run, JokerKind::ShootTheMoon)
        && c.enhancement != Enhancement::Stone
        && c.rank == Rank::Queen
    {
        bonus += 1.5;
    }
    bonus
}

fn fast_pre_score_subset(sim: &RunState, indices: &[usize]) -> (PokerHand, f64) {
    let len = indices.len();
    let mut cards_buf = [sim.hand[indices[0]]; 5];
    for (slot, &hi) in indices.iter().enumerate() {
        cards_buf[slot] = sim.hand[hi];
    }
    let cards = &cards_buf[..len];
    let rules = sim.poker_rules();
    let res = score_hand_with_rules(cards, &sim.hand_levels, rules);
    let canon = res.hand.canonical();

    let mut debuffed_hand = false;
    if sim.boss_active() {
        match sim.boss {
            BossId::Psychic if cards.len() < 5 => debuffed_hand = true,
            BossId::Eye if sim.seen_hands.contains(&canon) => debuffed_hand = true,
            BossId::Mouth
                if sim
                    .current_hand_type
                    .is_some_and(|only| only.canonical() != canon) =>
            {
                debuffed_hand = true
            }
            _ => {}
        }
    }
    if debuffed_hand {
        return (canon, -1.0e9);
    }

    let mut chips = res.base_chips as f64;
    let mut mult = res.base_mult as f64;
    for &idx in &res.scoring_indices {
        let c = cards[idx];
        if c.debuffed {
            continue;
        }
        chips += c.chips() as f64;
        match c.enhancement {
            Enhancement::Bonus => chips += 30.0,
            Enhancement::Stone => chips += 50.0,
            Enhancement::Mult => mult += 4.0,
            Enhancement::Glass => mult *= 2.0,
            _ => {}
        }
        match c.edition {
            Edition::Foil => chips += 50.0,
            Edition::Holographic => mult += 10.0,
            Edition::Polychrome => mult *= 1.5,
            _ => {}
        }
    }

    // Account roughly for held Steel / Half / Square / DNA / SixthSense so key candidates survive pruning.
    let mut held_mult = 1.0_f64;
    for (hi, &hc) in sim.hand.iter().enumerate() {
        if indices.contains(&hi) || hc.debuffed {
            continue;
        }
        if hc.enhancement == Enhancement::Steel {
            held_mult *= 1.5;
        }
    }

    let mut score_est = chips * mult * held_mult;
    if !sim.jokers_flipped {
        if len <= 3 && joker_active(sim, JokerKind::Half) {
            score_est *= 1.25;
        }
        if len == 4 && joker_active(sim, JokerKind::Square) {
            score_est += 150.0;
        }
        if sim.seen_hands.is_empty() && len == 1 && joker_active(sim, JokerKind::Dna) {
            score_est += 1.0e5;
        }
        if sim.seen_hands.is_empty()
            && len == 1
            && !cards[0].debuffed
            && cards[0].enhancement != Enhancement::Stone
            && cards[0].rank == Rank::Six
            && joker_active(sim, JokerKind::SixthSense)
        {
            score_est += 1.0e5;
        }
    }

    (canon, score_est)
}

fn enumerate_k_subsets(
    start: usize,
    k: usize,
    n: usize,
    cur: &mut [usize; 5],
    cur_len: usize,
    out: &mut Vec<CardSubset>,
) {
    if cur_len == k {
        out.push(CardSubset {
            cards: *cur,
            len: k as u8,
        });
        return;
    }
    let need = k - cur_len;
    if start + need > n {
        return;
    }
    for i in start..=(n - need) {
        cur[cur_len] = i;
        enumerate_k_subsets(i + 1, k, n, cur, cur_len + 1, out);
    }
}

fn generate_legal_play_subsets_raw(sanitized: &RunState, max_candidates: usize) -> Vec<CardSubset> {
    let n = sanitized.hand.len();
    if n == 0 || sanitized.hands_left == 0 || max_candidates == 0 {
        return Vec::new();
    }

    let forced = forced_card_slot(sanitized);
    let psychic = sanitized.boss_active() && sanitized.boss == BossId::Psychic && n >= 5;
    let min_k = if psychic { 5 } else { 1 };
    let max_k = n.min(5);

    let mut all = Vec::with_capacity(256);
    let mut cur = [0_usize; 5];
    for k in min_k..=max_k {
        enumerate_k_subsets(0, k, n, &mut cur, 0, &mut all);
    }

    if let Some(f) = forced {
        all.retain(|sub| sub.as_slice().contains(&f));
    }

    if all.is_empty() || all.len() <= max_candidates {
        return all;
    }

    let glass_mask: u32 = sanitized
        .hand
        .iter()
        .enumerate()
        .filter(|&(_, c)| {
            !sanitized.is_card_hidden(*c) && !c.debuffed && c.enhancement == Enhancement::Glass
        })
        .fold(0_u32, |m, (i, _)| m | (1_u32 << i));
    let gold_blue_mask: u32 = sanitized
        .hand
        .iter()
        .enumerate()
        .filter(|&(_, c)| {
            !sanitized.is_card_hidden(*c)
                && !c.debuffed
                && (c.enhancement == Enhancement::Gold || c.seal == Seal::Blue)
        })
        .fold(0_u32, |m, (i, _)| m | (1_u32 << i));

    let mut scored: Vec<(PokerHand, f64, bool, bool, CardSubset)> = all
        .into_iter()
        .map(|sub| {
            let mut sub_mask = 0_u32;
            for &idx in sub.as_slice() {
                sub_mask |= 1_u32 << idx;
            }
            let (hand, est) = fast_pre_score_subset(sanitized, sub.as_slice());
            (
                hand,
                est,
                (sub_mask & glass_mask) != 0,
                (sub_mask & gold_blue_mask) != 0,
                sub,
            )
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.4.len.cmp(&b.4.len)));

    let mut selected: Vec<CardSubset> = Vec::with_capacity(max_candidates);
    let mut hand_counts = [0_u8; 13];
    let mut non_glass_hand = [false; 13];
    let mut non_gold_blue_hand = [false; 13];
    let mut taken = vec![false; scored.len()];

    // Pass 1: keep top 2 subsets per distinct canonical PokerHand present.
    for (idx, (hand, _, _, _, sub)) in scored.iter().enumerate() {
        let h_idx = hand.index() as usize;
        if hand_counts[h_idx] < 2 {
            hand_counts[h_idx] += 1;
            taken[idx] = true;
            selected.push(*sub);
            if selected.len() >= max_candidates {
                return selected;
            }
        }
    }

    // Pass 2: if Glass card in hand, keep top Glass-free subset per PokerHand.
    if glass_mask != 0 {
        for (idx, (hand, _, touches_glass, _, sub)) in scored.iter().enumerate() {
            if taken[idx] || *touches_glass {
                continue;
            }
            let h_idx = hand.index() as usize;
            if !non_glass_hand[h_idx] {
                non_glass_hand[h_idx] = true;
                taken[idx] = true;
                selected.push(*sub);
                if selected.len() >= max_candidates {
                    return selected;
                }
            }
        }
    }

    // Pass 3: if Gold/BlueSeal card in hand, keep top subset holding them untouched per PokerHand.
    if gold_blue_mask != 0 {
        for (idx, (hand, _, _, touches_gb, sub)) in scored.iter().enumerate() {
            if taken[idx] || *touches_gb {
                continue;
            }
            let h_idx = hand.index() as usize;
            if !non_gold_blue_hand[h_idx] {
                non_gold_blue_hand[h_idx] = true;
                taken[idx] = true;
                selected.push(*sub);
                if selected.len() >= max_candidates {
                    return selected;
                }
            }
        }
    }

    // Pass 4: retain all 1-card subsets when DNA or Sixth Sense can fire on first hand.
    if !sanitized.jokers_flipped
        && sanitized.seen_hands.is_empty()
        && (joker_active(sanitized, JokerKind::Dna)
            || joker_active(sanitized, JokerKind::SixthSense))
    {
        for (idx, (_, _, _, _, sub)) in scored.iter().enumerate() {
            if taken[idx] || sub.len != 1 {
                continue;
            }
            taken[idx] = true;
            selected.push(*sub);
            if selected.len() >= max_candidates {
                return selected;
            }
        }
    }

    // Pass 5: guarantee <=3-card (Half) and 4-card (Square) if Jokers active.
    if !sanitized.jokers_flipped
        && joker_active(sanitized, JokerKind::Half)
        && let Some((idx, (_, _, _, _, sub))) = scored
            .iter()
            .enumerate()
            .find(|(idx, (_, _, _, _, sub))| !taken[*idx] && sub.len <= 3)
    {
        taken[idx] = true;
        selected.push(*sub);
        if selected.len() >= max_candidates {
            return selected;
        }
    }
    if !sanitized.jokers_flipped
        && joker_active(sanitized, JokerKind::Square)
        && let Some((idx, (_, _, _, _, sub))) = scored
            .iter()
            .enumerate()
            .find(|(idx, (_, _, _, _, sub))| !taken[*idx] && sub.len == 4)
    {
        taken[idx] = true;
        selected.push(*sub);
        if selected.len() >= max_candidates {
            return selected;
        }
    }

    // Pass 6: fill remaining capacity by pre-score.
    for (idx, (_, _, _, _, sub)) in scored.into_iter().enumerate() {
        if taken[idx] {
            continue;
        }
        selected.push(sub);
        if selected.len() >= max_candidates {
            break;
        }
    }

    selected
}

/// Enumerates all legal 1..=5 card play subsets (respecting Cerulean Bell and Psychic)
/// and prunes strategically when total count exceeds `max_candidates`.
pub fn generate_legal_play_subsets(sanitized: &RunState, max_candidates: usize) -> Vec<Vec<usize>> {
    generate_legal_play_subsets_raw(sanitized, max_candidates)
        .into_iter()
        .map(|s| s.to_vec())
        .collect()
}

/// Evaluates long-term value delta (money, consumables, hand levels, Joker scaling, DNA, held cards)
/// between pre-action state and post-`play` state.
pub fn compute_play_econ_value(before: &RunState, after: &RunState, indices: &[usize]) -> f64 {
    let mut val = 0.0_f64;

    // 1. Direct cash gained / lost (Gold seal, Tooth, Ox, Business, ReservedParking, Golden/Cloud9/EndRound Gold).
    val += (after.money - before.money) as f64;

    // 2. Consumables generated (Blue Seal, Vagabond, 8-Ball, Sixth Sense, Superposition).
    let cons_delta = after.consumables.len() as i32 - before.consumables.len() as i32;
    val += cons_delta as f64 * 3.0;

    // 3. Hand levels gained or lost (Space Joker vs The Arm). Skip duplicate RoyalFlush alias.
    let mut lvl_delta = 0_i32;
    for &hand in &PokerHand::ALL {
        if hand == PokerHand::RoyalFlush {
            continue;
        }
        lvl_delta += after.hand_levels.level(hand) as i32 - before.hand_levels.level(hand) as i32;
    }
    val += lvl_delta as f64 * 2.5;

    // 4. Joker permanent scaling changes.
    if !before.jokers_flipped {
        if after.jokers.len() == before.jokers.len() {
            for (jb, ja) in before.jokers.iter().zip(after.jokers.iter()) {
                if jb.kind != ja.kind {
                    continue;
                }
                let dx = ja.x_mult - jb.x_mult;
                if dx.abs() > 1e-6 {
                    // Reward xMult growth; strongly penalize Obelisk / Ramen drops.
                    val += 12.0 * dx;
                }
                let d_state = ja.state - jb.state;
                match jb.kind {
                    JokerKind::GreenJoker => val += d_state as f64 * 1.5,
                    JokerKind::RideTheBus => {
                        if ja.state == 0 && jb.state >= 2 {
                            val -= 8.0;
                        } else {
                            val += d_state as f64 * 1.5;
                        }
                    }
                    JokerKind::Trousers => val += d_state as f64 * 1.2,
                    JokerKind::Square => val += d_state as f64 * 0.4,
                    JokerKind::Runner => val += d_state as f64 * 0.15,
                    JokerKind::Wee => val += d_state as f64 * 0.2,
                    _ => {}
                }
                let d_sell = (ja.sell_bonus - jb.sell_bonus) as f64;
                val += d_sell;
            }
        } else if after.jokers.len() < before.jokers.len() && !after.saved_by_mr_bones {
            // Losing an active joker prematurely (e.g., Gros Michel / Popcorn / Ice Cream) is small cost unless RoundEnd naturally expired food.
            val -= 0.5;
        }

        // Hiker bonus on played cards (+5 chips per scored card per Hiker copy).
        if joker_active(before, JokerKind::Hiker) {
            let scored_count = after
                .played_hands
                .last()
                .map(|ph| {
                    ph.score
                        .scoring_indices
                        .iter()
                        .filter(|&&idx| ph.cards.get(idx).is_some_and(|c| !c.debuffed))
                        .count()
                })
                .unwrap_or(0);
            val += scored_count as f64 * 0.25;
        }

        // DNA first-hand single-card duplication value.
        let before_total_cards =
            before.deck.cards.len() + before.discard_pile.len() + before.hand.len();
        let after_total_cards =
            after.deck.cards.len() + after.discard_pile.len() + after.hand.len();
        if joker_active(before, JokerKind::Dna)
            && before.seen_hands.is_empty()
            && indices.len() == 1
            && after_total_cards > before_total_cards
            && let Some(&c) = before.hand.get(indices[0])
        {
            let mut dna_q = 1.5;
            if matches!(
                c.enhancement,
                Enhancement::Steel | Enhancement::Glass | Enhancement::Gold
            ) {
                dna_q += 2.0;
            }
            if c.edition == Edition::Polychrome
                || matches!(c.seal, Seal::Red | Seal::Blue | Seal::Purple)
            {
                dna_q += 2.0;
            }
            if c.enhancement != Enhancement::Stone && matches!(c.rank, Rank::King | Rank::Ace) {
                dna_q += 1.0;
            }
            val += dna_q;
        }
    }

    // 5. Held-card preservation preference when blind has NOT ended yet (e.g., don't casually throw away Steel/Gold/BlueSeal/Baron Kings).
    if after.phase == Phase::Playing {
        for (i, _) in before.hand.iter().enumerate() {
            if !indices.contains(&i) {
                val += has_stone_like_utility_card(before, i) * 0.08;
            }
        }
    }

    val
}

pub fn saved_hand_cash_value(run: &RunState) -> f64 {
    if run
        .challenge
        .as_ref()
        .is_some_and(|c| c.has_custom("no_extra_hand_money"))
    {
        return 0.0;
    }
    if run.money_per_hand > 0 {
        f64::from(run.money_per_hand)
    } else {
        1.0
    }
}

pub fn evaluate_play_subset(
    run_obs: &RunState,
    template: &SandboxTemplate,
    base_sandbox: &RunState,
    indices: &[usize],
    solver_seed: u64,
    stochastic_samples: usize,
) -> PlayEval {
    let stochastic = has_stochastic_scoring(run_obs, indices);
    let n_samples = if stochastic {
        stochastic_samples.max(1)
    } else {
        1
    };

    let mut hand = PokerHand::HighCard;

    let glass_played = indices
        .iter()
        .filter(|&&idx| {
            run_obs.hand.get(idx).is_some_and(|c| {
                !run_obs.is_card_hidden(*c) && !c.debuffed && c.enhancement == Enhancement::Glass
            })
        })
        .count();

    let mut sum_score = 0.0_f64;
    let mut min_score = f64::INFINITY;
    let mut wins = 0_usize;
    let mut bones_saves = 0_usize;
    let mut sum_econ = 0.0_f64;

    for sample_idx in 0..n_samples {
        let before_owned;
        let (before_ref, mut sim): (&RunState, RunState) = if sample_idx == 0 {
            (base_sandbox, base_sandbox.clone())
        } else {
            let sample_seed =
                solver_seed.wrapping_add((sample_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            before_owned = template.instantiate(sample_seed);
            let sim_copy = before_owned.clone();
            (&before_owned, sim_copy)
        };
        let before_score = before_ref.round_score;

        match sim.play(indices) {
            Ok(score) => {
                if sample_idx == 0 {
                    hand = score.hand.canonical();
                }
                let gained = (sim.round_score - before_score).max(0.0);
                sum_score += gained;
                min_score = min_score.min(gained);

                let won_blind = sim.phase == Phase::RoundEnd || sim.phase == Phase::Win;
                if won_blind && !sim.saved_by_mr_bones {
                    wins += 1;
                } else if won_blind && sim.saved_by_mr_bones {
                    bones_saves += 1;
                }
                sum_econ += compute_play_econ_value(before_ref, &sim, indices);
            }
            Err(_) => {
                min_score = 0.0;
            }
        }
    }

    if min_score.is_infinite() {
        min_score = 0.0;
    }

    let nf = n_samples as f64;
    let mean_score = sum_score / nf;
    let p_win = wins as f64 / nf;
    let p_bones = bones_saves as f64 / nf;
    let econ_value = sum_econ / nf;

    let remaining = (run_obs.target_score - run_obs.round_score).max(1.0);
    let ratio = (mean_score / remaining).clamp(0.0, 2.0);
    let cycle_bonus = if !run_obs.deck.cards.is_empty() {
        0.05 * indices.len() as f64
    } else {
        0.0
    };
    let utility = if run_obs.hands_left <= 1 {
        p_win * 10_000.0
            + p_bones * 2_000.0
            + ratio * 100.0
            + 10.0 * mean_score.ln_1p()
            + 0.5 * econ_value
            - 0.2 * glass_played as f64
    } else {
        p_win * 10_000.0
            + p_bones * 500.0
            + ratio * 100.0
            + 10.0 * mean_score.ln_1p()
            + 1.5 * econ_value
            - 0.4 * glass_played as f64
            + cycle_bonus
    };

    PlayEval {
        indices: indices.to_vec(),
        mean_score,
        min_score,
        p_win,
        p_bones,
        econ_value,
        glass_played,
        hand,
        utility,
    }
}

#[inline]
fn card_play_priority(card: balatro_core::cards::Card) -> f64 {
    if card.debuffed {
        return -5.0;
    }
    let mut p = if card.enhancement == Enhancement::Stone {
        50.0
    } else {
        card.chips() as f64
    };
    p += match card.enhancement {
        Enhancement::Glass => 40.0,
        Enhancement::Bonus => 30.0,
        Enhancement::Mult => 20.0,
        Enhancement::Lucky => 10.0,
        Enhancement::Steel => -10.0,
        Enhancement::Gold => -5.0,
        Enhancement::Wild | Enhancement::Stone | Enhancement::None => 0.0,
    };
    p += match card.edition {
        Edition::Polychrome => 40.0,
        Edition::Holographic => 30.0,
        Edition::Foil => 25.0,
        Edition::Negative | Edition::None => 0.0,
    };
    p
}

#[inline]
fn sacrifice_priority(card: balatro_core::cards::Card) -> f64 {
    let mut s = if card.debuffed {
        -10.0
    } else {
        card.chips() as f64
    };
    s += match card.enhancement {
        Enhancement::Steel => 100.0,
        Enhancement::Gold => 80.0,
        Enhancement::Glass => 60.0,
        Enhancement::Stone => -5.0,
        _ => 0.0,
    };
    if card.seal == Seal::Blue {
        s += 80.0;
    }
    s
}

fn push_rollout_subset(
    sim: &RunState,
    raw: &[usize],
    forced: Option<usize>,
    psychic: bool,
    out: &mut Vec<CardSubset>,
) {
    let n = sim.hand.len();
    if n == 0 || raw.is_empty() {
        return;
    }
    let mut buf = [0_usize; 5];
    let mut len = 0_usize;
    for &idx in raw {
        if idx < n && !buf[..len].contains(&idx) && len < 5 {
            buf[len] = idx;
            len += 1;
        }
    }
    if let Some(f) = forced
        && f < n
        && !buf[..len].contains(&f)
    {
        if len < 5 {
            buf[len] = f;
            len += 1;
        } else {
            let mut worst_pos = 0_usize;
            let mut worst_score = f64::INFINITY;
            for (pos, &hi) in buf.iter().enumerate() {
                let sc = card_play_priority(sim.hand[hi]);
                if sc < worst_score {
                    worst_score = sc;
                    worst_pos = pos;
                }
            }
            buf[worst_pos] = f;
        }
    }
    if psychic && len < 5 {
        let mut order: Vec<usize> = (0..n).filter(|i| !buf[..len].contains(i)).collect();
        order.sort_by(|&a, &b| {
            sacrifice_priority(sim.hand[a]).total_cmp(&sacrifice_priority(sim.hand[b]))
        });
        for i in order {
            if len >= 5 {
                break;
            }
            buf[len] = i;
            len += 1;
        }
    }
    buf[..len].sort_unstable();
    let sub = CardSubset {
        cards: buf,
        len: len as u8,
    };
    if !out.contains(&sub) {
        out.push(sub);
    }
}

/// Zero-enumeration O(n) constructor of high-potential poker hands inside a rollout hand.
/// Never invokes `evaluate_with_rules` before `sim.play()`.
pub fn construct_top_rollout_plays(sim: &RunState, max_plays: usize) -> Vec<CardSubset> {
    let n = sim.hand.len();
    if n == 0 || sim.hands_left == 0 || max_plays == 0 {
        return Vec::new();
    }

    let forced = forced_card_slot(sim);
    let psychic = sim.boss_active() && sim.boss == BossId::Psychic && n >= 5;
    let rules = sim.poker_rules();

    let mut prios = [0.0_f64; 16];
    let limit = n.min(16);
    for i in 0..limit {
        prios[i] = card_play_priority(sim.hand[i]);
    }

    // Build rank buckets (`2..=14`) for non-Stone cards.
    let mut buckets = [[0_usize; 16]; 15];
    let mut counts = [0_usize; 15];
    let mut stones = [0_usize; 16];
    let mut stone_count = 0_usize;

    for (i, &c) in sim.hand.iter().take(limit).enumerate() {
        if c.enhancement == Enhancement::Stone {
            stones[stone_count] = i;
            stone_count += 1;
        } else {
            let r = c.rank.value() as usize;
            let pos = counts[r];
            buckets[r][pos] = i;
            counts[r] = pos + 1;
        }
    }

    for r in 2..=14 {
        let cnt = counts[r];
        if cnt > 1 {
            buckets[r][..cnt].sort_by(|&a, &b| prios[b].total_cmp(&prios[a]));
        }
    }

    // Collect non-empty rank groups sorted by `(count desc, best_card_prio desc, rank desc)`.
    let mut groups: [(usize, usize); 13] = [(0, 0); 13];
    let mut num_groups = 0_usize;
    for r in (2..=14).rev() {
        if counts[r] > 0 {
            groups[num_groups] = (r, counts[r]);
            num_groups += 1;
        }
    }
    groups[..num_groups].sort_by(|&(ra, ca), &(rb, cb)| {
        cb.cmp(&ca)
            .then_with(|| prios[buckets[rb][0]].total_cmp(&prios[buckets[ra][0]]))
            .then_with(|| rb.cmp(&ra))
    });

    let mut out = Vec::with_capacity(max_plays.max(8));

    // 1. Strongest multi-of-a-kind / Full House / Two Pair candidates.
    if num_groups > 0 {
        let (r0, c0) = groups[0];
        if c0 >= 5 {
            push_rollout_subset(sim, &buckets[r0][..5], forced, psychic, &mut out);
        }
        if c0 >= 4 {
            push_rollout_subset(sim, &buckets[r0][..4], forced, psychic, &mut out);
        }
        if c0 >= 3 && num_groups >= 2 && groups[1].1 >= 2 {
            let r1 = groups[1].0;
            let fh = [
                buckets[r0][0],
                buckets[r0][1],
                buckets[r0][2],
                buckets[r1][0],
                buckets[r1][1],
            ];
            push_rollout_subset(sim, &fh, forced, psychic, &mut out);
        }
    }

    // 2. Best Flush candidate across suits.
    let flush_need = if rules.four_fingers { 4 } else { 5 };
    let mut best_flush: [usize; 5] = [0; 5];
    let mut best_flush_len = 0_usize;
    let mut best_flush_score = f64::NEG_INFINITY;
    for &suit in &Suit::ALL {
        let mut suited = [0_usize; 16];
        let mut s_len = 0_usize;
        for (i, &c) in sim.hand.iter().take(limit).enumerate() {
            if c.enhancement == Enhancement::Stone {
                continue;
            }
            let ok = c.enhancement == Enhancement::Wild
                || c.suit == suit
                || (rules.smeared
                    && matches!(
                        (c.suit, suit),
                        (Suit::Hearts, Suit::Diamonds)
                            | (Suit::Diamonds, Suit::Hearts)
                            | (Suit::Spades, Suit::Clubs)
                            | (Suit::Clubs, Suit::Spades)
                    ));
            if ok {
                suited[s_len] = i;
                s_len += 1;
            }
        }
        if s_len >= flush_need {
            suited[..s_len].sort_by(|&a, &b| prios[b].total_cmp(&prios[a]));
            let take_n = s_len.min(5);
            let sum_p: f64 = suited[..take_n].iter().map(|&i| prios[i]).sum();
            if sum_p > best_flush_score {
                best_flush_score = sum_p;
                best_flush_len = take_n;
                best_flush[..take_n].copy_from_slice(&suited[..take_n]);
            }
        }
    }
    if best_flush_len >= flush_need {
        push_rollout_subset(
            sim,
            &best_flush[..best_flush_len],
            forced,
            psychic,
            &mut out,
        );
    }

    // 3. Best Straight candidate (supports Shortcut 1-rank gaps and Four Fingers 4-card straights).
    let str_need = if rules.four_fingers { 4 } else { 5 };
    let max_step = if rules.shortcut { 2 } else { 1 };
    let seq_order: [usize; 14] = [14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 14];
    for start_pos in 0..=10 {
        let mut cur_r = seq_order[start_pos];
        let mut picked = [0_usize; 5];
        if counts[cur_r] == 0 {
            continue;
        }
        picked[0] = buckets[cur_r][0];
        let mut plen = 1_usize;
        let mut cursor = start_pos + 1;
        while cursor < 14 && plen < 5 {
            let next_r = seq_order[cursor];
            let gap = if cur_r == 2 && next_r == 14 {
                1
            } else {
                cur_r.saturating_sub(next_r)
            };
            if gap >= 1 && gap <= max_step && counts[next_r] > 0 {
                let idx = buckets[next_r][0];
                if !picked[..plen].contains(&idx) {
                    picked[plen] = idx;
                    plen += 1;
                    cur_r = next_r;
                }
            }
            if gap >= max_step {
                break;
            }
            cursor += 1;
        }
        if plen >= str_need {
            push_rollout_subset(sim, &picked[..plen], forced, psychic, &mut out);
            break;
        }
    }

    // 4. Remaining Three of a Kind / Two Pair / Pairs / High Card / Stone-padded.
    if num_groups > 0 {
        let (r0, c0) = groups[0];
        if c0 == 3 {
            push_rollout_subset(sim, &buckets[r0][..3], forced, psychic, &mut out);
        }
        if c0 >= 2 && num_groups >= 2 && groups[1].1 >= 2 {
            let r1 = groups[1].0;
            let tp = [
                buckets[r0][0],
                buckets[r0][1],
                buckets[r1][0],
                buckets[r1][1],
            ];
            push_rollout_subset(sim, &tp, forced, psychic, &mut out);
        }
        if c0 >= 2 {
            push_rollout_subset(sim, &buckets[r0][..2], forced, psychic, &mut out);
        }
        if num_groups >= 2 && groups[1].1 >= 2 {
            let r1 = groups[1].0;
            push_rollout_subset(sim, &buckets[r1][..2], forced, psychic, &mut out);
        }
    }

    // Highest single card by play priority.
    if let Some(best_single) = (0..limit).max_by(|&a, &b| prios[a].total_cmp(&prios[b])) {
        push_rollout_subset(sim, &[best_single], forced, psychic, &mut out);
    }

    // Stone-padded hand if Stone cards are present.
    if stone_count > 0 && num_groups > 0 {
        let (r0, c0) = groups[0];
        let mut padded = [0_usize; 5];
        let mut plen = c0.min(2);
        padded[..plen].copy_from_slice(&buckets[r0][..plen]);
        for &si in stones[..stone_count].iter() {
            if plen >= 5 {
                break;
            }
            padded[plen] = si;
            plen += 1;
        }
        push_rollout_subset(sim, &padded[..plen], forced, psychic, &mut out);
    }

    if out.is_empty() {
        push_rollout_subset(sim, &[forced.unwrap_or(0)], forced, psychic, &mut out);
    }
    out.truncate(max_plays);
    out
}

/// Fast single-clone rollout evaluator used inside Monte-Carlo discard search.
/// Returns `(any_won_cleanly, best_score, econ_at_best_score)`.
pub fn eval_rollout_best_play(post_discard_sim: &RunState, top_k: usize) -> (bool, f64, f64) {
    let cands = construct_top_rollout_plays(post_discard_sim, top_k);
    let mut any_won = false;
    let mut best_score = 0.0_f64;
    let mut best_econ = 0.0_f64;
    let before_score = post_discard_sim.round_score;

    for sub in cands {
        let mut sim = post_discard_sim.clone();
        if sim.play(sub.as_slice()).is_ok() {
            let gained = (sim.round_score - before_score).max(0.0);
            let won_clean =
                (sim.phase == Phase::RoundEnd || sim.phase == Phase::Win) && !sim.saved_by_mr_bones;
            if won_clean {
                any_won = true;
            }
            if gained > best_score {
                best_score = gained;
                best_econ = compute_play_econ_value(post_discard_sim, &sim, sub.as_slice());
            }
        }
    }

    (any_won, best_score, best_econ)
}

/// Evaluates all legal play subsets and selects `(best_action_play, best_guaranteed_lethal_play)`.
///
/// If a guaranteed lethal play `P` exists and `hands_left >= 2`, also checks for a strictly
/// disjoint high-value farming hand `F` (`F ∩ P = ∅`, net value beats lost `$hand_cash`)
/// unless blocked by dangerous Boss rules (`Hook`, `Eye`, `Mouth`, `Needle`).
pub fn select_best_play(
    run: &RunState,
    evals: &[PlayEval],
) -> (Option<usize>, Option<usize>, bool) {
    if evals.is_empty() {
        return (None, None, false);
    }

    // 1. Find best guaranteed lethal play (preferring higher econ_value, preserving Glass).
    let best_lethal = evals
        .iter()
        .enumerate()
        .filter(|(_, e)| e.p_win >= 0.999 && e.p_bones < 0.01)
        .max_by(|(_, a), (_, b)| {
            let sa = a.econ_value - 1.2 * a.glass_played as f64 + 1e-6 * a.mean_score.ln_1p()
                - 1e-4 * a.indices.len() as f64;
            let sb = b.econ_value - 1.2 * b.glass_played as f64 + 1e-6 * b.mean_score.ln_1p()
                - 1e-4 * b.indices.len() as f64;
            sa.total_cmp(&sb)
        })
        .map(|(idx, _)| idx);

    if let Some(lethal_idx) = best_lethal {
        let lethal = &evals[lethal_idx];
        let boss_blocks_farm = run.boss_active()
            && matches!(
                run.boss,
                BossId::Hook | BossId::Eye | BossId::Mouth | BossId::Needle
            );
        // If we play a disjoint card on Cerulean Bell without including the forced card, `generate_legal_play_subsets` already filtered legal plays;
        // wait: after playing F (without forced card? impossible since F must contain forced card, which means F and lethal would share forced card!).
        // And checking `disjoint` automatically skips Cerulean Bell when forced card is shared!
        if run.hands_left >= 2 && !boss_blocks_farm {
            let farm_threshold = saved_hand_cash_value(run) + 1.4 + lethal.econ_value.max(0.0);
            let best_farm = evals
                .iter()
                .enumerate()
                .filter(|&(idx, e)| {
                    if idx == lethal_idx || e.p_win > 0.0 {
                        return false;
                    }
                    let disjoint = !e.indices.iter().any(|c| lethal.indices.contains(c));
                    disjoint && e.econ_value >= farm_threshold
                })
                .max_by(|(_, a), (_, b)| {
                    let va = a.econ_value - 1.2 * a.glass_played as f64;
                    let vb = b.econ_value - 1.2 * b.glass_played as f64;
                    va.total_cmp(&vb)
                })
                .map(|(idx, _)| idx);

            if let Some(farm_idx) = best_farm {
                return (Some(farm_idx), Some(lethal_idx), true);
            }
        }
        return (Some(lethal_idx), Some(lethal_idx), false);
    }

    // 2. No guaranteed lethal play: maximize win prob / Bones save / progress utility.
    let best_non_lethal = evals
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.utility.total_cmp(&b.utility))
        .map(|(idx, _)| idx);

    (best_non_lethal, None, false)
}

pub fn count_face_cards(run: &RunState, indices: &[usize]) -> usize {
    let pareidolia = pareidolia_active(run);
    indices
        .iter()
        .filter(|&&i| {
            run.hand.get(i).is_some_and(|c| {
                !run.is_card_hidden(*c) && !c.debuffed && card_is_face(*c, pareidolia)
            })
        })
        .count()
}
