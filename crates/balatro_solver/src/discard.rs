//! Unbiased Monte-Carlo / Expectimax discard engine and safe special-discard trigger handling.

use balatro_core::cards::{Card, Rank, Suit};
use balatro_core::content::{Edition, Enhancement, JokerKind, Seal, card_is_face};
use balatro_core::run::{Phase, RunState};

use crate::play::{PlayEval, eval_rollout_best_play, saved_hand_cash_value};
use crate::sandbox::{SandboxTemplate, forced_card_slot};

#[derive(Debug, Clone)]
pub struct DiscardEval {
    pub indices: Vec<usize>,
    pub p_lethal: f64,
    pub mean_score: f64,
    pub econ_delta: f64,
    pub is_safe_special: bool,
}

fn joker_active(run: &RunState, kind: JokerKind) -> bool {
    !run.jokers_flipped && run.jokers.iter().any(|j| !j.debuffed && j.kind == kind)
}

fn joker_copies(run: &RunState, kind: JokerKind) -> usize {
    if run.jokers_flipped {
        return 0;
    }
    run.jokers
        .iter()
        .filter(|j| !j.debuffed && j.kind == kind)
        .count()
}

fn card_keep_priority(run: &RunState, card: Card, hidden: bool) -> f64 {
    if hidden {
        return 3.0;
    }
    let mut score = 0.0;
    if card.debuffed {
        score -= 2.0;
    }
    score += match card.enhancement {
        Enhancement::Steel => 8.0,
        Enhancement::Glass => 6.0,
        Enhancement::Gold => 4.5,
        Enhancement::Mult | Enhancement::Bonus | Enhancement::Wild | Enhancement::Stone => 2.5,
        Enhancement::Lucky => 2.5,
        Enhancement::None => 0.0,
    };
    score += match card.edition {
        Edition::Polychrome => 7.0,
        Edition::Holographic => 4.0,
        Edition::Foil => 3.0,
        Edition::Negative | Edition::None => 0.0,
    };
    score += match card.seal {
        Seal::Red => 5.5,
        Seal::Blue => 5.0,
        Seal::Gold => 3.5,
        Seal::Purple => -4.0, // Purple Seal wants to be discarded!
        Seal::None => 0.0,
    };
    if card.enhancement != Enhancement::Stone {
        score += (card.rank.chips() as f64) * 0.12;
        if joker_active(run, JokerKind::Baron) && card.rank == Rank::King {
            score += 6.0;
        }
        if joker_active(run, JokerKind::ShootTheMoon) && card.rank == Rank::Queen {
            score += 4.0;
        }
        if (joker_active(run, JokerKind::Photograph)
            || joker_active(run, JokerKind::Triboulet)
            || joker_active(run, JokerKind::SockAndBuskin))
            && matches!(card.rank, Rank::Jack | Rank::Queen | Rank::King)
        {
            score += 3.5;
        }
        if joker_active(run, JokerKind::Hack)
            && matches!(card.rank, Rank::Two | Rank::Three | Rank::Four | Rank::Five)
        {
            score += 3.0;
        }
        if joker_active(run, JokerKind::Wee) && card.rank == Rank::Two {
            score += 4.5;
        }
    }
    // Slight preference to keep Mail / Castle out of keep? Handled via explicit discard candidates.
    score
}

fn compute_discard_econ_delta(before: &RunState, after: &RunState, discard_len: usize) -> f64 {
    let mut val = (after.money - before.money) as f64;
    val += (after.consumables.len() as i32 - before.consumables.len() as i32) as f64 * 3.0;

    for &hand in &balatro_core::poker::PokerHand::ALL {
        if hand == balatro_core::poker::PokerHand::RoyalFlush {
            continue;
        }
        val += (after.hand_levels.level(hand) as i32 - before.hand_levels.level(hand) as i32)
            as f64
            * 2.5;
    }

    if !before.jokers_flipped && after.jokers.len() == before.jokers.len() {
        for (jb, ja) in before.jokers.iter().zip(after.jokers.iter()) {
            if jb.kind != ja.kind {
                continue;
            }
            val += (ja.x_mult - jb.x_mult) * 12.0;
            if jb.kind == JokerKind::Castle {
                val += (ja.state - jb.state) as f64 * 0.2;
            }
            if jb.kind == JokerKind::Yorick {
                // Approximate +1 xMult per 23 cards discarded (~0.35 value per card).
                val += 0.35 * discard_len as f64;
            }
            if jb.kind == JokerKind::GreenJoker {
                val += (ja.state - jb.state) as f64 * 1.5;
            }
        }
    }

    // Trading Card permanently removes a weak card from deck (moderate thinning bonus).
    let before_cards = before.deck.cards.len() + before.discard_pile.len() + before.hand.len();
    let after_cards = after.deck.cards.len() + after.discard_pile.len() + after.hand.len();
    if after_cards < before_cards {
        val += 1.2 * (before_cards - after_cards) as f64;
    }

    if before.round_discards_used == 0 {
        let d_grat = joker_copies(before, JokerKind::DelayedGrat);
        if d_grat > 0 {
            val -= 2.0 * f64::from(before.discards_left) * d_grat as f64;
        }
    }
    if before.money_per_discard > 0 {
        val -= f64::from(before.money_per_discard);
    }
    let _ = discard_len;
    val
}

fn finalize_discard_mask(
    run: &RunState,
    mut discard_mask: u32,
    forced: Option<usize>,
    priorities: &[f64],
) -> Option<Vec<usize>> {
    let n = run.hand.len();
    if n == 0 {
        return None;
    }
    if let Some(f) = forced {
        discard_mask |= 1_u32 << f;
    }
    // Restrict to valid hand bits.
    discard_mask &= if n == 32 { u32::MAX } else { (1_u32 << n) - 1 };

    // Must never leave 0 cards when deck is empty (otherwise `RunState::discard` goes GameOver).
    let max_disc = if run.deck.cards.is_empty() {
        n.saturating_sub(1).min(5)
    } else {
        n.min(5)
    };
    if max_disc == 0 {
        return None;
    }

    // If too many selected to discard, retain highest-priority cards first (except forced slot).
    while discard_mask.count_ones() as usize > max_disc {
        let best_keep = (0..n)
            .filter(|&i| (discard_mask & (1_u32 << i)) != 0 && Some(i) != forced)
            .max_by(|&a, &b| priorities[a].total_cmp(&priorities[b]))?;
        discard_mask &= !(1_u32 << best_keep);
    }

    if discard_mask == 0 {
        // Pick weakest single non-forced card.
        let weakest = (0..n).min_by(|&a, &b| priorities[a].total_cmp(&priorities[b]))?;
        discard_mask |= 1_u32 << weakest;
    }

    let indices: Vec<usize> = (0..n)
        .filter(|&i| (discard_mask & (1_u32 << i)) != 0)
        .collect();
    if indices.is_empty() || indices.len() > max_disc {
        None
    } else {
        Some(indices)
    }
}

/// Checks if we already have a guaranteed lethal play `P`, whether we can safely spend 1 discard
/// on cards STRICTLY outside `P` for high special value (`Trading`, `PurpleSeal`, `Mail`, `Burnt`,
/// `Faceless`, `HitTheRoad`, `Castle`, `Yorick`) while `P` stays 100% lethal across deck draws.
pub fn find_safe_special_discard(
    run: &RunState,
    template: &SandboxTemplate,
    best_lethal: &PlayEval,
    base_seed: u64,
) -> Option<DiscardEval> {
    if run.discards_left == 0 {
        return None;
    }
    let n = run.hand.len();
    if n == 0 || (run.deck.cards.is_empty() && n <= best_lethal.indices.len()) {
        return None;
    }
    let forced = forced_card_slot(run);
    // If Cerulean Bell forces a card inside P, no legal discard can avoid touching P.
    if let Some(f) = forced
        && best_lethal.indices.contains(&f)
    {
        return None;
    }

    let mut outside_p: Vec<usize> = (0..n)
        .filter(|i| !best_lethal.indices.contains(i) && !run.is_card_hidden(run.hand[*i]))
        .collect();
    if outside_p.is_empty() {
        return None;
    }

    let priorities: Vec<f64> = run
        .hand
        .iter()
        .map(|&c| card_keep_priority(run, c, run.is_card_hidden(c)))
        .collect();

    outside_p.sort_by(|&a, &b| priorities[a].total_cmp(&priorities[b]));

    let mut special_cands: Vec<Vec<usize>> = Vec::new();
    let max_d = if run.deck.cards.is_empty() {
        n.saturating_sub(1).min(5)
    } else {
        5
    };
    if max_d == 0 {
        return None;
    }

    // 1. Trading Card (first discard, single weakest card outside P).
    if !run.jokers_flipped && run.round_discards_used == 0 && joker_active(run, JokerKind::Trading)
    {
        if let Some(f) = forced {
            if !best_lethal.indices.contains(&f) {
                special_cands.push(vec![f]);
            }
        } else if let Some(&weak) = outside_p.first() {
            special_cands.push(vec![weak]);
        }
    }

    // 2. Burnt Joker (first discard: pair/highest hand level among outside_p).
    if !run.jokers_flipped && run.round_discards_used == 0 && joker_active(run, JokerKind::Burnt) {
        // Prefer pair if two matching ranks sit outside P, else single card for High Card level up.
        let mut pushed = false;
        'pair_search: for i in 0..outside_p.len() {
            for j in (i + 1)..outside_p.len() {
                let ca = run.hand[outside_p[i]];
                let cb = run.hand[outside_p[j]];
                if ca.enhancement != Enhancement::Stone
                    && cb.enhancement != Enhancement::Stone
                    && ca.rank == cb.rank
                {
                    let mut c = vec![outside_p[i], outside_p[j]];
                    if let Some(f) = forced
                        && !c.contains(&f)
                    {
                        c.push(f);
                    }
                    c.sort_unstable();
                    if c.len() <= max_d {
                        special_cands.push(c);
                        pushed = true;
                        break 'pair_search;
                    }
                }
            }
        }
        if !pushed && let Some(&weak) = outside_p.first() {
            let mut c = vec![weak];
            if let Some(f) = forced
                && !c.contains(&f)
            {
                c.push(f);
            }
            c.sort_unstable();
            if c.len() <= max_d {
                special_cands.push(c);
            }
        }
    }

    // 3. Purple Seal cards outside P when consumable tray has room.
    if run.consumables.len() < run.consumable_slots {
        let mut purple: Vec<usize> = outside_p
            .iter()
            .copied()
            .filter(|&i| !run.hand[i].debuffed && run.hand[i].seal == Seal::Purple)
            .collect();
        if let Some(f) = forced
            && !purple.is_empty()
            && !purple.contains(&f)
        {
            purple.push(f);
        }
        purple.sort_unstable();
        purple.truncate(max_d);
        if !purple.is_empty() {
            special_cands.push(purple);
        }
    }

    // 4. Mail-In Rebate matching ranks outside P.
    if !run.jokers_flipped {
        let mail_ranks: Vec<i64> = run
            .jokers
            .iter()
            .filter(|j| !j.debuffed && j.kind == JokerKind::Mail && j.state > 0)
            .map(|j| j.state)
            .collect();
        if !mail_ranks.is_empty() {
            let mut mail_idx: Vec<usize> = outside_p
                .iter()
                .copied()
                .filter(|&i| {
                    let c = run.hand[i];
                    !c.debuffed
                        && c.enhancement != Enhancement::Stone
                        && mail_ranks.contains(&i64::from(c.rank.value()))
                })
                .collect();
            if !mail_idx.is_empty() {
                if let Some(f) = forced
                    && !mail_idx.contains(&f)
                {
                    mail_idx.push(f);
                }
                mail_idx.sort_unstable();
                mail_idx.truncate(max_d);
                special_cands.push(mail_idx);
            }
        }
    }

    // 5. Faceless Joker (3+ face cards outside P).
    if !run.jokers_flipped && joker_active(run, JokerKind::Faceless) {
        let pareidolia = run
            .jokers
            .iter()
            .any(|j| !j.debuffed && j.kind == JokerKind::Pareidolia);
        let faces: Vec<usize> = outside_p
            .iter()
            .copied()
            .filter(|&i| !run.hand[i].debuffed && card_is_face(run.hand[i], pareidolia))
            .collect();
        if faces.len() >= 3 {
            let mut chosen: Vec<usize> = faces.into_iter().take(3).collect();
            if let Some(f) = forced
                && !chosen.contains(&f)
                && chosen.len() < max_d
            {
                chosen.push(f);
            }
            chosen.sort_unstable();
            if chosen.len() <= max_d {
                special_cands.push(chosen);
            }
        }
    }

    // 6. Hit the Road Jacks outside P, or Castle suit outside P, or Yorick multi-card dig.
    if !run.jokers_flipped && joker_active(run, JokerKind::HitTheRoad) {
        let mut jacks: Vec<usize> = outside_p
            .iter()
            .copied()
            .filter(|&i| {
                !run.hand[i].debuffed
                    && run.hand[i].enhancement != Enhancement::Stone
                    && run.hand[i].rank == Rank::Jack
            })
            .collect();
        if !jacks.is_empty() {
            if let Some(f) = forced
                && !jacks.contains(&f)
            {
                jacks.push(f);
            }
            jacks.sort_unstable();
            jacks.truncate(max_d);
            special_cands.push(jacks);
        }
    }

    if !run.jokers_flipped {
        let castle_suits: Vec<Suit> = run
            .jokers
            .iter()
            .filter(|j| !j.debuffed && j.kind == JokerKind::Castle && j.aux_state > 0)
            .filter_map(|j| Suit::from_index((j.aux_state.saturating_sub(1)) as u8))
            .collect();
        if !castle_suits.is_empty() {
            let smeared = run
                .jokers
                .iter()
                .any(|j| !j.debuffed && j.kind == JokerKind::Smeared);
            let mut cs: Vec<usize> = outside_p
                .iter()
                .copied()
                .filter(|&i| {
                    let c = run.hand[i];
                    !c.debuffed
                        && c.enhancement != Enhancement::Stone
                        && (c.enhancement == Enhancement::Wild
                            || castle_suits.iter().any(|&s| {
                                c.suit == s
                                    || (smeared
                                        && matches!(
                                            (c.suit, s),
                                            (Suit::Hearts, Suit::Diamonds)
                                                | (Suit::Diamonds, Suit::Hearts)
                                                | (Suit::Spades, Suit::Clubs)
                                                | (Suit::Clubs, Suit::Spades)
                                        ))
                            }))
                })
                .collect();
            if !cs.is_empty() {
                if let Some(f) = forced
                    && !cs.contains(&f)
                {
                    cs.push(f);
                }
                cs.sort_unstable();
                cs.truncate(max_d);
                special_cands.push(cs);
            }
        }
    }

    if !run.jokers_flipped && joker_active(run, JokerKind::Yorick) && outside_p.len() >= 3 {
        let mut junk: Vec<usize> = outside_p
            .iter()
            .copied()
            .filter(|&i| priorities[i] < 3.5)
            .take(max_d)
            .collect();
        if let Some(f) = forced
            && !junk.contains(&f)
            && !junk.is_empty()
        {
            if junk.len() == max_d {
                junk.pop();
            }
            junk.push(f);
        }
        junk.sort_unstable();
        if !junk.is_empty() && junk.len() <= max_d {
            special_cands.push(junk);
        }
    }

    if special_cands.is_empty() {
        return None;
    }
    special_cands.sort();
    special_cands.dedup();

    // Verify each candidate over 4 sanitized rollouts: `P` remapped MUST remain 100% lethal,
    // and net econ_delta must clear a meaningful profit threshold (+1.5).
    let mut best: Option<DiscardEval> = None;
    for (ci, cand) in special_cands.into_iter().enumerate() {
        if cand.iter().any(|idx| best_lethal.indices.contains(idx)) {
            continue;
        }
        if let Some(f) = forced
            && !cand.contains(&f)
        {
            continue;
        }
        // Remap P indices after removing `cand`.
        let remapped_p: Vec<usize> = best_lethal
            .indices
            .iter()
            .map(|&pi| pi - cand.iter().filter(|&&di| di < pi).count())
            .collect();

        let mut safe_all = true;
        let mut sum_econ = 0.0;
        let mut sum_score = 0.0;
        let trials = 4_usize;
        for r in 0..trials {
            let r_seed = base_seed ^ ((ci as u64 + 1) * 0x517C_C1B7 + (r as u64) * 0x9E37_79B9);
            let mut sim = template.instantiate(r_seed);
            if sim.discard(&cand).is_err()
                || sim.phase != Phase::Playing
                || sim.hand.is_empty()
                || !sim.play_indices_valid(&remapped_p)
            {
                safe_all = false;
                break;
            }
            let disc_econ = compute_discard_econ_delta(run, &sim, cand.len());
            let before_play_score = sim.round_score;
            if sim.play(&remapped_p).is_err()
                || !matches!(sim.phase, Phase::RoundEnd | Phase::Win)
                || sim.saved_by_mr_bones
            {
                safe_all = false;
                break;
            }
            sum_score += (sim.round_score - before_play_score).max(0.0);
            sum_econ += disc_econ;
        }

        if safe_all {
            let avg_econ = sum_econ / trials as f64;
            if avg_econ > 1.5 {
                let eval = DiscardEval {
                    indices: cand,
                    p_lethal: 1.0,
                    mean_score: sum_score / trials as f64,
                    econ_delta: avg_econ,
                    is_safe_special: true,
                };
                if best
                    .as_ref()
                    .is_none_or(|cur| eval.econ_delta > cur.econ_delta)
                {
                    best = Some(eval);
                }
            }
        }
    }

    best
}

fn generate_discard_candidates(run: &RunState, max_candidates: usize) -> Vec<Vec<usize>> {
    let n = run.hand.len();
    if n == 0 || max_candidates == 0 {
        return Vec::new();
    }
    let forced = forced_card_slot(run);
    let smeared = !run.jokers_flipped
        && run
            .jokers
            .iter()
            .any(|j| !j.debuffed && j.kind == JokerKind::Smeared);

    let priorities: Vec<f64> = run
        .hand
        .iter()
        .map(|&c| card_keep_priority(run, c, run.is_card_hidden(c)))
        .collect();

    let full_mask = if n == 32 { u32::MAX } else { (1_u32 << n) - 1 };
    let mut keep_masks: Vec<u32> = Vec::with_capacity(max_candidates * 2);

    // 1. Dig 5 weakest cards (keep top n-5 cards).
    let mut order_by_prio: Vec<usize> = (0..n).collect();
    order_by_prio.sort_by(|&a, &b| priorities[b].total_cmp(&priorities[a]));
    let mut dig5_disc = 0_u32;
    for &i in order_by_prio.iter().rev().take(5) {
        dig5_disc |= 1_u32 << i;
    }
    keep_masks.push(full_mask ^ dig5_disc);

    // Also dig 3 weakest and dig 4 weakest.
    for k in [3_usize, 4] {
        let mut dm = 0_u32;
        for &i in order_by_prio.iter().rev().take(k) {
            dm |= 1_u32 << i;
        }
        keep_masks.push(full_mask ^ dm);
    }

    // 2. Keep Flush draws (per suit).
    for &suit in &Suit::ALL {
        let mut km = 0_u32;
        let mut count = 0_usize;
        for (i, &c) in run.hand.iter().enumerate() {
            if run.is_card_hidden(c) || c.debuffed || c.enhancement == Enhancement::Stone {
                continue;
            }
            let matches_suit = c.enhancement == Enhancement::Wild
                || c.suit == suit
                || (smeared
                    && matches!(
                        (c.suit, suit),
                        (Suit::Hearts, Suit::Diamonds)
                            | (Suit::Diamonds, Suit::Hearts)
                            | (Suit::Spades, Suit::Clubs)
                            | (Suit::Clubs, Suit::Spades)
                    ));
            if matches_suit {
                km |= 1_u32 << i;
                count += 1;
            }
        }
        if count >= 2 {
            // Retain high-utility off-suit cards if too many cards would be discarded.
            keep_masks.push(km);
        }
    }

    // 3. Keep best rank clusters (Pairs / Two Pair / Trips / Quads).
    let mut rank_groups: [Vec<usize>; 15] = std::array::from_fn(|_| Vec::new());
    for (i, &c) in run.hand.iter().enumerate() {
        if !run.is_card_hidden(c) && c.enhancement != Enhancement::Stone {
            rank_groups[c.rank.value() as usize].push(i);
        }
    }
    let mut multi_groups: Vec<(usize, u8, Vec<usize>)> = rank_groups
        .iter()
        .enumerate()
        .filter(|(_, g)| g.len() >= 2)
        .map(|(r, g)| (g.len(), r as u8, g.clone()))
        .collect();
    multi_groups.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));

    let mut all_pairs_km = 0_u32;
    for (_, _, g) in &multi_groups {
        let mut km = 0_u32;
        for &i in g {
            km |= 1_u32 << i;
        }
        all_pairs_km |= km;
        keep_masks.push(km);
    }
    if all_pairs_km != 0 {
        keep_masks.push(all_pairs_km);
    }

    // Keep highest 1 or 2 ranks (e.g. chasing Trips/FourOfAKind/FullHouse).
    let mut top_rank_km = 0_u32;
    for &i in order_by_prio.iter().take(4) {
        top_rank_km |= 1_u32 << i;
    }
    keep_masks.push(top_rank_km);

    // 4. Keep Straight windows (4-card and 3-card spans of ranks 2..=14 or Ace-low).
    let step_span = if !run.jokers_flipped && joker_active(run, JokerKind::Shortcut) {
        8_i32
    } else {
        4_i32
    };
    for low in 2..=10_i32 {
        let mut km = 0_u32;
        let mut distinct_ranks = 0_usize;
        for r in 2..=14_i32 {
            let in_window =
                (r >= low && r <= low + step_span) || (low == 2 && r == 14 && step_span == 4);
            if !in_window {
                continue;
            }
            if let Some(&best_i) = rank_groups[r as usize]
                .iter()
                .max_by(|&&a, &&b| priorities[a].total_cmp(&priorities[b]))
            {
                km |= 1_u32 << best_i;
                distinct_ranks += 1;
            }
        }
        if distinct_ranks >= 3 {
            keep_masks.push(km);
        }
    }

    // 5. Special discard candidates (Purple Seal, Mail, HitTheRoad Jacks, Castle suit, Trading/Burnt single).
    let mut purple_disc = 0_u32;
    for (i, &c) in run.hand.iter().enumerate() {
        if !run.is_card_hidden(c) && !c.debuffed && c.seal == Seal::Purple {
            purple_disc |= 1_u32 << i;
        }
    }
    if purple_disc != 0 {
        keep_masks.push(full_mask ^ purple_disc);
    }
    if !run.jokers_flipped {
        if run.round_discards_used == 0
            && (joker_active(run, JokerKind::Trading) || joker_active(run, JokerKind::Burnt))
            && let Some(&weak) = order_by_prio.last()
        {
            keep_masks.push(full_mask ^ (1_u32 << weak));
        }
        for j in &run.jokers {
            if j.debuffed {
                continue;
            }
            if j.kind == JokerKind::Mail && j.state > 0 {
                let mut dm = 0_u32;
                for (i, &c) in run.hand.iter().enumerate() {
                    if !run.is_card_hidden(c)
                        && !c.debuffed
                        && c.enhancement != Enhancement::Stone
                        && i64::from(c.rank.value()) == j.state
                    {
                        dm |= 1_u32 << i;
                    }
                }
                if dm != 0 {
                    keep_masks.push(full_mask ^ dm);
                }
            }
        }
    }

    let mut result: Vec<Vec<usize>> = Vec::with_capacity(max_candidates);
    for km in keep_masks {
        let disc_mask = full_mask ^ km;
        if let Some(cand) = finalize_discard_mask(run, disc_mask, forced, &priorities)
            && !result.contains(&cand)
        {
            result.push(cand);
            if result.len() >= max_candidates {
                break;
            }
        }
    }

    // Ensure at least one valid discard exists.
    if result.is_empty()
        && let Some(cand) = finalize_discard_mask(run, 0, forced, &priorities)
    {
        result.push(cand);
    }

    result
}

/// Evaluates candidate discards via unbiased Monte-Carlo rollouts using shuffled sanitized decks.
pub fn evaluate_discard_candidates(
    run: &RunState,
    template: &SandboxTemplate,
    base_seed: u64,
    max_candidates: usize,
    rollouts: usize,
    play_eval_top_k: usize,
) -> Option<DiscardEval> {
    if run.discards_left == 0 || run.hand.is_empty() {
        return None;
    }
    let cands = generate_discard_candidates(run, max_candidates);
    if cands.is_empty() {
        return None;
    }

    let n_rollouts = rollouts.max(1);
    let remaining = (run.target_score - run.round_score).max(1.0);

    let mut best: Option<DiscardEval> = None;
    let mut best_rank_key = f64::NEG_INFINITY;

    for (ci, cand) in cands.into_iter().enumerate() {
        let mut wins = 0_usize;
        let mut sum_best_score = 0.0_f64;
        let mut sum_econ = 0.0_f64;

        for r in 0..n_rollouts {
            let r_seed = base_seed
                ^ ((ci as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                ^ ((r as u64 + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9));
            let mut sim = template.instantiate(r_seed);

            if sim.discard(&cand).is_err() || sim.phase != Phase::Playing || sim.hand.is_empty() {
                continue;
            }
            let disc_econ = compute_discard_econ_delta(run, &sim, cand.len());
            let (roll_won, best_roll_score, best_roll_econ) =
                eval_rollout_best_play(&sim, play_eval_top_k);

            if roll_won {
                wins += 1;
            }
            sum_best_score += best_roll_score;
            sum_econ += disc_econ + 0.35 * best_roll_econ;
        }

        let nf = n_rollouts as f64;
        let p_lethal = wins as f64 / nf;
        let mean_score = sum_best_score / nf;
        let econ_delta = sum_econ / nf;
        let rank_key = if run.hands_left <= 1 {
            p_lethal * 10_000.0
                + (mean_score / remaining).clamp(0.0, 2.0) * 100.0
                + 10.0 * mean_score.ln_1p()
                + 0.3 * econ_delta
        } else {
            p_lethal * 3_000.0
                + (mean_score / remaining).clamp(0.0, 2.0) * 100.0
                + 10.0 * mean_score.ln_1p()
                + 2.0 * econ_delta
        };

        if rank_key > best_rank_key {
            best_rank_key = rank_key;
            best = Some(DiscardEval {
                indices: cand,
                p_lethal,
                mean_score,
                econ_delta,
                is_safe_special: false,
            });
        }
    }

    best
}

/// Returns true when the current hand or Jokers can generate special value from discarding.
pub fn has_special_discard_opportunity(run: &RunState) -> bool {
    if run.consumables.len() < run.consumable_slots
        && run
            .hand
            .iter()
            .any(|&c| !run.is_card_hidden(c) && !c.debuffed && c.seal == Seal::Purple)
    {
        return true;
    }
    if run.jokers_flipped {
        return false;
    }
    run.jokers.iter().any(|j| {
        if j.debuffed {
            return false;
        }
        match j.kind {
            JokerKind::Trading | JokerKind::Burnt => run.round_discards_used == 0,
            JokerKind::Mail
            | JokerKind::Faceless
            | JokerKind::HitTheRoad
            | JokerKind::Castle
            | JokerKind::Yorick => true,
            _ => false,
        }
    })
}

/// Decides whether `best_disc` outperforms immediate play `best_play`.
pub fn should_discard(run: &RunState, best_play: &PlayEval, best_disc: &DiscardEval) -> bool {
    if run.discards_left == 0 {
        return false;
    }
    if best_play.p_win >= 0.999 && best_play.p_bones < 0.01 {
        return best_disc.is_safe_special;
    }

    // Last hand: discard is pure upside if it increases lethal probability or meaningfully boosts mean score.
    if run.hands_left <= 1 {
        if best_disc.p_lethal > best_play.p_win + 0.02 {
            return true;
        }
        return best_disc.p_lethal + 1e-6 >= best_play.p_win
            && best_disc.mean_score > best_play.mean_score * 1.08;
    }

    let remaining = (run.target_score - run.round_score).max(1.0);
    let pace = remaining / f64::from(run.hands_left);
    let _hand_cash = saved_hand_cash_value(run);

    // 1. Strong shot at finishing in 1 hand (saves a hand = `+$hand_cash`), when current play can't.
    if best_disc.p_lethal >= 0.45 && best_play.p_win < 0.25 && best_disc.econ_delta > -2.5 {
        return true;
    }
    // 2. Currently behind pace needed to clear the blind -> dig for stronger hand.
    if best_play.mean_score < pace * 0.90 && best_disc.mean_score > best_play.mean_score * 1.25 {
        return true;
    }
    // 3. Huge expected score upgrade without harsh discard penalty (e.g. Purple Seal / Green Joker / Delayed Grat guard).
    if best_disc.mean_score > best_play.mean_score * 1.45 && best_disc.econ_delta > -1.5 {
        return true;
    }
    // 4. High special-discard value (Trading/Mail/Burnt/Faceless) without losing score expectation.
    if best_disc.econ_delta >= 2.5 && best_disc.mean_score >= best_play.mean_score * 0.90 {
        return true;
    }

    false
}
