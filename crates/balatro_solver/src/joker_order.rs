//! In-round Joker ordering optimizer (Blueprint/Brainstorm, +Chips/+Mult/xMult, Ceremonial safety).

use balatro_core::content::{Edition, Joker, JokerKind, resolve_copy_target};
use balatro_core::run::{RunAction, RunState};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum JokerTier {
    UtilityOrChips = 0,
    AddMult = 1,
    XMult = 2,
    Ceremonial = 3,
}

fn joker_tier(joker: &Joker) -> JokerTier {
    match joker.kind {
        JokerKind::Ceremonial => JokerTier::Ceremonial,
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
        | JokerKind::Yorick
        | JokerKind::SteelJoker
        | JokerKind::Idol
        | JokerKind::Bloodstone => JokerTier::XMult,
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
        | JokerKind::Erosion => {
            if joker.edition == Edition::Polychrome || joker.x_mult > 1.01 {
                JokerTier::XMult
            } else {
                JokerTier::AddMult
            }
        }
        _ => {
            if joker.edition == Edition::Polychrome || joker.x_mult > 1.01 {
                JokerTier::XMult
            } else if joker.edition == Edition::Holographic {
                JokerTier::AddMult
            } else {
                JokerTier::UtilityOrChips
            }
        }
    }
}

/// Counts strict canonical inversions among movable non-copy Jokers:
/// `+Mult` placed right of `xMult`, or `Ceremonial` placed non-rightmost.
fn canonical_inversion_count(jokers: &[Joker], perm: &[usize], pinned_prefix: usize) -> usize {
    let mut count = 0;
    for a in pinned_prefix..perm.len() {
        let ja = &jokers[perm[a]];
        if ja.pinned || matches!(ja.kind, JokerKind::Blueprint | JokerKind::Brainstorm) {
            continue;
        }
        let ta = joker_tier(ja);
        if ta == JokerTier::Ceremonial && a + 1 < perm.len() {
            // Count non-pinned non-Ceremonial jokers to the right of Ceremonial.
            for &idx_b in &perm[(a + 1)..] {
                let jb = &jokers[idx_b];
                if !jb.pinned && jb.kind != JokerKind::Ceremonial {
                    count += 1;
                }
            }
        }
        for &idx_b in &perm[(a + 1)..] {
            let jb = &jokers[idx_b];
            if jb.pinned || matches!(jb.kind, JokerKind::Blueprint | JokerKind::Brainstorm) {
                continue;
            }
            let tb = joker_tier(jb);
            if ta == JokerTier::XMult && tb == JokerTier::AddMult {
                count += 1;
            }
        }
    }
    count
}

fn build_canonical_perm(jokers: &[Joker], pinned_prefix: usize) -> Vec<usize> {
    let n = jokers.len();
    let movable_slots: Vec<usize> = (pinned_prefix..n).filter(|&i| !jokers[i].pinned).collect();
    let mut sorted_items = movable_slots.clone();
    sorted_items.sort_by_key(|&i| (joker_tier(&jokers[i]), i));

    let mut perm: Vec<usize> = (0..n).collect();
    for (&slot, &item) in movable_slots.iter().zip(sorted_items.iter()) {
        perm[slot] = item;
    }
    perm
}

fn generate_candidate_perms(run: &RunState, pinned_prefix: usize) -> Vec<Vec<usize>> {
    let n = run.jokers.len();
    let identity: Vec<usize> = (0..n).collect();
    let canonical = build_canonical_perm(&run.jokers, pinned_prefix);

    let mut cands = Vec::with_capacity(16);
    cands.push(identity.clone());
    if canonical != identity {
        cands.push(canonical.clone());
    }

    let movable_non_copy: Vec<usize> = canonical
        .iter()
        .copied()
        .filter(|&idx| {
            let slot_ok = idx >= pinned_prefix && !run.jokers[idx].pinned;
            slot_ok
                && !matches!(
                    run.jokers[idx].kind,
                    JokerKind::Blueprint | JokerKind::Brainstorm | JokerKind::Ceremonial
                )
        })
        .collect();

    let movable_blueprints: Vec<usize> = canonical
        .iter()
        .copied()
        .filter(|&idx| {
            idx >= pinned_prefix
                && !run.jokers[idx].pinned
                && run.jokers[idx].kind == JokerKind::Blueprint
        })
        .collect();

    let movable_brainstorms: Vec<usize> = canonical
        .iter()
        .copied()
        .filter(|&idx| {
            idx >= pinned_prefix
                && !run.jokers[idx].pinned
                && run.jokers[idx].kind == JokerKind::Brainstorm
        })
        .collect();

    let movable_slots: Vec<usize> = (pinned_prefix..n)
        .filter(|&i| !run.jokers[i].pinned)
        .collect();

    // Base sorted order without Blueprint/Brainstorm (keeping Ceremonial far right).
    let base_others: Vec<usize> = canonical
        .iter()
        .copied()
        .filter(|&idx| {
            idx >= pinned_prefix
                && !run.jokers[idx].pinned
                && !matches!(
                    run.jokers[idx].kind,
                    JokerKind::Blueprint | JokerKind::Brainstorm
                )
        })
        .collect();

    let pack_with_movable = |ordered_movable: &[usize]| -> Vec<usize> {
        let mut perm = identity.clone();
        for (&slot, &item) in movable_slots.iter().zip(ordered_movable.iter()) {
            perm[slot] = item;
        }
        perm
    };

    // Place Blueprint(s) directly to the left of each copy-compatible non-copy joker in canonical order.
    if !movable_blueprints.is_empty() {
        for &target in &movable_non_copy {
            // Skip targets that Blueprint cannot copy once positioned adjacent.
            let mut probe = vec![Joker::new(JokerKind::Blueprint), run.jokers[target].clone()];
            probe[1].debuffed = run.jokers[target].debuffed;
            if resolve_copy_target(&probe, 0).is_none() {
                continue;
            }

            let mut seq = Vec::with_capacity(movable_slots.len());
            for &item in &base_others {
                if item == target {
                    seq.extend_from_slice(&movable_blueprints);
                    // Put Brainstorm right after or before target? Put in xMult zone later.
                }
                seq.push(item);
            }
            if !movable_brainstorms.is_empty() {
                // Place Brainstorm left of Ceremonial (or at end of non-Ceremonial items).
                let ins = seq
                    .iter()
                    .position(|&x| run.jokers[x].kind == JokerKind::Ceremonial)
                    .unwrap_or(seq.len());
                for (offset, &bs) in movable_brainstorms.iter().enumerate() {
                    seq.insert(ins + offset, bs);
                }
            }
            let perm = pack_with_movable(&seq);
            if !cands.contains(&perm) {
                cands.push(perm);
            }
        }
    }

    // For Brainstorm when slot 0 is movable: test placing each compatible joker at slot 0.
    if !movable_brainstorms.is_empty() && pinned_prefix == 0 && !run.jokers[0].pinned {
        for &target in &movable_non_copy {
            let mut probe = vec![
                run.jokers[target].clone(),
                Joker::new(JokerKind::Brainstorm),
            ];
            probe[0].debuffed = run.jokers[target].debuffed;
            if resolve_copy_target(&probe, 1).is_none() {
                continue;
            }

            let mut seq = Vec::with_capacity(movable_slots.len());
            seq.push(target);
            if !movable_blueprints.is_empty() {
                // Option A: Blueprint(s) before target at slot 0 -> both Blueprint & Brainstorm copy target.
                let mut seq_a = Vec::with_capacity(movable_slots.len());
                seq_a.extend_from_slice(&movable_blueprints);
                seq_a.push(target);
                for &item in &base_others {
                    if item != target {
                        seq_a.push(item);
                    }
                }
                let ins = seq_a
                    .iter()
                    .position(|&x| run.jokers[x].kind == JokerKind::Ceremonial)
                    .unwrap_or(seq_a.len());
                for (offset, &bs) in movable_brainstorms.iter().enumerate() {
                    seq_a.insert(ins + offset, bs);
                }
                let perm_a = pack_with_movable(&seq_a);
                if !cands.contains(&perm_a) {
                    cands.push(perm_a);
                }

                // Option B: target at slot 0, remaining items, Blueprint(s) & Brainstorm near end.
                let mut seq_b = vec![target];
                for &item in &base_others {
                    if item != target {
                        seq_b.push(item);
                    }
                }
                let ins_b = seq_b
                    .iter()
                    .position(|&x| run.jokers[x].kind == JokerKind::Ceremonial)
                    .unwrap_or(seq_b.len());
                let mut tail_copies = movable_brainstorms.clone();
                tail_copies.extend_from_slice(&movable_blueprints);
                for (offset, &cp) in tail_copies.iter().enumerate() {
                    seq_b.insert(ins_b + offset, cp);
                }
                let perm_b = pack_with_movable(&seq_b);
                if !cands.contains(&perm_b) {
                    cands.push(perm_b);
                }
            } else {
                for &item in &base_others {
                    if item != target {
                        seq.push(item);
                    }
                }
                let ins = seq
                    .iter()
                    .position(|&x| run.jokers[x].kind == JokerKind::Ceremonial)
                    .unwrap_or(seq.len());
                for (offset, &bs) in movable_brainstorms.iter().enumerate() {
                    seq.insert(ins + offset, bs);
                }
                let perm = pack_with_movable(&seq);
                if !cands.contains(&perm) {
                    cands.push(perm);
                }
            }
        }
    }

    cands
}

fn eval_perm_score(
    base_sandbox: &RunState,
    orig_jokers: &[Joker],
    perm: &[usize],
    play_indices: &[usize],
) -> f64 {
    if play_indices.is_empty() || !base_sandbox.play_indices_valid(play_indices) {
        return 0.0;
    }
    let mut sim = base_sandbox.clone();
    sim.jokers = perm.iter().map(|&idx| orig_jokers[idx].clone()).collect();
    // Neutralize Hook random hand-discard variance when comparing pure Joker permutations.
    if sim.boss_active() && sim.boss == balatro_core::content::BossId::Hook {
        sim.boss_disabled_by_joker = true;
    }
    sim.play(play_indices).map(|res| res.score).unwrap_or(0.0)
}

fn lcs_len(a: &[usize], b: &[usize]) -> usize {
    let n = a.len();
    let m = b.len();
    let mut dp = vec![vec![0_usize; m + 1]; n + 1];
    for i in 0..n {
        for j in 0..m {
            dp[i + 1][j + 1] = if a[i] == b[j] {
                dp[i][j] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }
    dp[n][m]
}

/// Evaluates Joker ordering candidates and emits one monotonic `MoveJoker { from, to }` step
/// if reordering strictly improves score or fixes a canonical `+Mult` / `Ceremonial` inversion.
pub fn suggest_joker_move(
    run: &RunState,
    base_sandbox: &RunState,
    best_play_indices: &[usize],
) -> Option<RunAction> {
    if run.jokers_flipped || run.jokers.len() < 2 {
        return None;
    }
    let n = run.jokers.len();
    let pinned_prefix = run.jokers.iter().take_while(|j| j.pinned).count();
    let movable_count = (pinned_prefix..n)
        .filter(|&i| !run.jokers[i].pinned)
        .count();
    if movable_count < 2 {
        return None;
    }

    let cands = generate_candidate_perms(run, pinned_prefix);
    if cands.len() <= 1 {
        return None;
    }

    let orig_jokers = &run.jokers;
    let cur_perm = &cands[0];
    let cur_score = eval_perm_score(base_sandbox, orig_jokers, cur_perm, best_play_indices);
    let cur_inv = canonical_inversion_count(orig_jokers, cur_perm, pinned_prefix);

    let mut best_idx = 0_usize;
    let mut best_score = cur_score;
    let mut best_inv = cur_inv;
    let mut best_lcs = n;

    for (idx, perm) in cands.iter().enumerate().skip(1) {
        let sc = eval_perm_score(base_sandbox, orig_jokers, perm, best_play_indices);
        let inv = canonical_inversion_count(orig_jokers, perm, pinned_prefix);
        let lcs = lcs_len(cur_perm, perm);

        let strictly_higher = sc > best_score * 1.005 + 1.0;
        let tied_with_best = (sc - best_score).abs() <= best_score.max(1.0) * 1e-3 + 0.5;
        let better_tie = tied_with_best
            && (inv < best_inv
                || (inv == best_inv && idx > 0 && best_idx == 0 && inv < cur_inv)
                || (inv == best_inv && lcs > best_lcs && best_idx != 0));

        if strictly_higher || better_tie {
            best_idx = idx;
            best_score = sc;
            best_inv = inv;
            best_lcs = lcs;
        }
    }

    if best_idx == 0 {
        return None;
    }

    let target_perm = &cands[best_idx];
    let meaningful_gain = best_score > cur_score * 1.005 + 1.0;
    let same_score_canonical_fix =
        (best_score - cur_score).abs() <= cur_score.max(1.0) * 1e-3 + 0.5 && best_inv < cur_inv;
    if !meaningful_gain && !same_score_canonical_fix {
        return None;
    }

    // Choose a single valid insertion move that strictly increases LCS with `target_perm`,
    // maximizing immediate 1-step play score so partial progress stays high even with 1 move left.
    let cur_lcs = lcs_len(cur_perm, target_perm);
    let mut chosen_move: Option<(usize, usize)> = None;
    let mut chosen_score = f64::NEG_INFINITY;
    let mut chosen_inv = usize::MAX;
    let mut chosen_pos_key = usize::MAX;

    for from in pinned_prefix..n {
        if orig_jokers[from].pinned {
            continue;
        }
        for to in pinned_prefix..n {
            if from == to {
                continue;
            }
            let mut next_perm = cur_perm.clone();
            let item = next_perm.remove(from);
            next_perm.insert(to, item);
            if next_perm
                .iter()
                .enumerate()
                .any(|(slot, &orig_idx)| orig_jokers[orig_idx].pinned && slot != orig_idx)
            {
                continue;
            }
            if lcs_len(&next_perm, target_perm) <= cur_lcs {
                continue;
            }
            let step_score =
                eval_perm_score(base_sandbox, orig_jokers, &next_perm, best_play_indices);
            let step_inv = canonical_inversion_count(orig_jokers, &next_perm, pinned_prefix);

            let better = step_score > chosen_score * 1.001 + 0.5
                || ((step_score - chosen_score).abs() <= chosen_score.max(1.0) * 1e-3 + 0.5
                    && (step_inv < chosen_inv || (step_inv == chosen_inv && to < chosen_pos_key)));
            if better {
                chosen_score = step_score;
                chosen_inv = step_inv;
                chosen_pos_key = to;
                chosen_move = Some((from, to));
            }
        }
    }

    if let Some((from, to)) = chosen_move {
        return Some(RunAction::MoveJoker { from, to });
    }

    // Fallback monotonic left-to-right insertion step toward `target_perm`.
    for (target_pos, &want_orig) in target_perm.iter().enumerate().skip(pinned_prefix) {
        if cur_perm[target_pos] != want_orig {
            let from = cur_perm.iter().position(|&x| x == want_orig)?;
            if !orig_jokers[cur_perm[from]].pinned && from != target_pos {
                return Some(RunAction::MoveJoker {
                    from,
                    to: target_pos,
                });
            }
        }
    }

    None
}
