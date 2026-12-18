//! Entity-centric observation encoding and exact action masks for `balatro_env`.

use balatro_core::cards::Suit;
use balatro_core::content::{
    BossId, ConsumableKind, Edition, Enhancement, JokerKind, Seal, SpectralKind, Sticker,
    card_is_face, card_is_suit,
};
use balatro_core::poker::PokerHand;
use balatro_core::run::{PackOption, Phase, RunState, ShopItemKind};
use balatro_solver::play::construct_top_rollout_plays;
use balatro_solver::sandbox::SandboxTemplate;

use crate::schema::{
    CONS_IDS_DIM, CONS_SCALARS_DIM, DECK_SUMMARY_DIM, EDITION_HIDDEN_ID, ENH_HIDDEN_ID,
    EXTRA_GLOBAL_IDS_DIM, EXTRA_GLOBAL_SCALARS_DIM, GLOBAL_IDS_DIM, GLOBAL_SCALARS_DIM,
    HAND_EXTRA_SCALARS_DIM, HAND_IDS_DIM, HAND_SCALARS_DIM, HAND_TYPE_VOCAB, JOKER_HIDDEN_ID,
    JOKER_IDS_DIM, JOKER_SCALARS_DIM, JOKER_TARGET_IDS_DIM, MAX_CONSUMABLES_OBS, MAX_HAND,
    MAX_JOKERS_OBS, MAX_PACK_OPTIONS, MAX_SHOP_ITEMS, NUM_OPS, OP_BUY_AND_USE_SHOP, OP_BUY_SHOP,
    OP_CASH_OUT, OP_CONFIRM_PACK_TARGET, OP_DISCARD, OP_MOVE_JOKER, OP_PICK_PACK, OP_PLAY,
    OP_REROLL_BOSS, OP_REROLL_SHOP, OP_SELECT_BLIND, OP_SELL_CONSUMABLE, OP_SELL_JOKER,
    OP_SKIP_BLIND, OP_SKIP_PACK, OP_USE_CONSUMABLE, PACK_IDS_DIM, PACK_SCALARS_DIM, RANK_HIDDEN_ID,
    SEAL_HIDDEN_ID, SHOP_CAT_CARD, SHOP_CAT_CONSUMABLE, SHOP_CAT_JOKER, SHOP_CAT_PACK,
    SHOP_CAT_VOUCHER, SHOP_IDS_DIM, SHOP_SCALARS_DIM, SUIT_HIDDEN_ID, TAGS_DIM, VOUCHERS_DIM,
    blind_index, booster_id, boss_id, consumable_id, deck_id, edition_id, enhancement_id, joker_id,
    phase_index, rank_id, seal_id, suit_id, tag_id, tag_index, voucher_id, voucher_index,
};

fn card_matches_active_joker_target(
    card: balatro_core::cards::Card,
    run: &RunState,
    smeared: bool,
) -> bool {
    if run.jokers_flipped || card.enhancement == Enhancement::Stone {
        return false;
    }
    let card_rank_id = rank_id(card.rank);
    run.jokers
        .iter()
        .filter(|j| !j.debuffed)
        .any(|j| match j.kind {
            JokerKind::Mail => card_rank_id == (j.state - 1).clamp(1, 13) as i32,
            JokerKind::Ancient => Suit::from_index((j.state - 1).clamp(0, 3) as u8)
                .is_some_and(|s| card_is_suit(card, s, smeared)),
            JokerKind::Castle => Suit::from_index((j.aux_state - 1).clamp(0, 3) as u8)
                .is_some_and(|s| card_is_suit(card, s, smeared)),
            JokerKind::Idol => {
                let encoded = j.state - 1;
                if encoded < 0 {
                    false
                } else {
                    let target_rank = ((encoded / 4) + 1).clamp(1, 13) as i32;
                    let target_suit = Suit::from_index((encoded % 4).clamp(0, 3) as u8);
                    card_rank_id == target_rank
                        && target_suit.is_some_and(|s| card_is_suit(card, s, smeared))
                }
            }
            _ => false,
        })
}

fn populate_v3_features(slot: &mut SlotObs, run: &RunState, lookahead: bool) {
    let macro_phase = matches!(
        run.phase,
        Phase::BlindSelect | Phase::Shop | Phase::PackOpen | Phase::PackTarget
    );
    slot.extra_global_ids[0] = run.last_tarot_planet.map(consumable_id).unwrap_or(0);
    slot.extra_global_ids[1] = run
        .ox_target_hand
        .map(|h| (h.index() as i32 + 1).clamp(1, (HAND_TYPE_VOCAB as i32) - 1))
        .unwrap_or(0);
    slot.extra_global_ids[2] = (run.stake as i32 + 1).clamp(1, 8);
    slot.extra_global_ids[3] = i32::from(macro_phase);

    let joker_n = run.jokers.len().min(MAX_JOKERS_OBS);
    let pareidolia = !run.jokers_flipped
        && run
            .jokers
            .iter()
            .any(|j| !j.debuffed && j.kind == JokerKind::Pareidolia);
    let smeared = !run.jokers_flipped
        && run
            .jokers
            .iter()
            .any(|j| !j.debuffed && j.kind == JokerKind::Smeared);

    if !run.jokers_flipped {
        for (i, joker) in run.jokers.iter().take(joker_n).enumerate() {
            let base = i * JOKER_TARGET_IDS_DIM;
            match joker.kind {
                JokerKind::Mail => {
                    slot.joker_target_ids[base] = (joker.state - 1).clamp(1, 13) as i32;
                }
                JokerKind::Ancient => {
                    slot.joker_target_ids[base + 1] = joker.state.clamp(1, 4) as i32;
                }
                JokerKind::Castle => {
                    slot.joker_target_ids[base + 1] = joker.aux_state.clamp(1, 4) as i32;
                }
                JokerKind::Idol => {
                    let encoded = joker.state - 1;
                    if encoded >= 0 {
                        slot.joker_target_ids[base] = ((encoded / 4) + 1).clamp(1, 13) as i32;
                        slot.joker_target_ids[base + 1] = ((encoded % 4) + 1).clamp(1, 4) as i32;
                    }
                }
                JokerKind::TodoList => {
                    slot.joker_target_ids[base + 2] =
                        joker.state.clamp(1, (HAND_TYPE_VOCAB as i64) - 1) as i32;
                }
                _ => {}
            }
        }
    }

    let hand_n = run.hand.len().min(MAX_HAND);
    let mut visible_ranks = [0_u8; 16];
    let mut visible_suits = [0_u8; 4];
    for &card in run.hand.iter().take(hand_n) {
        if run.is_card_hidden(card) || card.enhancement == Enhancement::Stone {
            continue;
        }
        let r = rank_id(card.rank).clamp(0, 15) as usize;
        visible_ranks[r] += 1;
        for (si, &suit) in Suit::ALL.iter().enumerate() {
            if card_is_suit(card, suit, smeared) {
                visible_suits[si] += 1;
            }
        }
    }
    for (i, &card) in run.hand.iter().take(hand_n).enumerate() {
        if run.is_card_hidden(card) {
            continue;
        }
        let base = i * HAND_EXTRA_SCALARS_DIM;
        if card.enhancement != Enhancement::Stone {
            let r = rank_id(card.rank).clamp(0, 15) as usize;
            slot.hand_extra_scalars[base] = visible_ranks[r] as f32 / 5.0;
            let suit_cnt = if card.enhancement == Enhancement::Wild && !card.debuffed {
                visible_suits.into_iter().max().unwrap_or(0)
            } else {
                visible_suits[card.suit.index() as usize]
            };
            slot.hand_extra_scalars[base + 1] = suit_cnt as f32 / 5.0;
        }
        slot.hand_extra_scalars[base + 2] = if card_matches_active_joker_target(card, run, smeared)
        {
            1.0
        } else {
            0.0
        };
        slot.hand_extra_scalars[base + 3] = if card_is_face(card, pareidolia) {
            1.0
        } else {
            0.0
        };
    }

    let target = if run.target_score.is_finite() && run.target_score > 0.0 {
        run.target_score
    } else {
        0.0
    };
    let score = if run.round_score.is_finite() && run.round_score > 0.0 {
        run.round_score
    } else {
        0.0
    };
    let remaining = (target - score).max(0.0);

    // Fields 0..26 stay zero after clear() when the policy omits simulated scores.
    if lookahead
        && run.phase == Phase::Playing
        && hand_n > 0
        && run.hands_left > 0
        && !run.jokers_flipped
        && !run.hand.iter().any(|c| run.is_card_hidden(*c))
    {
        let base = SandboxTemplate::new(run).instantiate(0);
        let before_score = if base.round_score.is_finite() {
            base.round_score.max(0.0)
        } else {
            0.0
        };
        let candidates = construct_top_rollout_plays(&base, 8);
        let rem_safe = remaining.max(1.0);
        let mut best_gained = 0.0_f64;
        for (k, subset) in candidates.iter().take(8).enumerate() {
            let mut sim = base.clone();
            if sim.play(subset.as_slice()).is_ok() {
                let gained = if sim.round_score.is_finite() {
                    (sim.round_score - before_score).max(0.0)
                } else {
                    0.0
                };
                best_gained = best_gained.max(gained);
                slot.extra_global_scalars[k * 2] = (gained.ln_1p() as f32) / 20.0;
                slot.extra_global_scalars[k * 2 + 1] = (gained / rem_safe).clamp(0.0, 2.0) as f32;
                slot.extra_global_scalars[16 + k] = if gained >= remaining { 1.0 } else { 0.0 };
            }
        }
        slot.extra_global_scalars[24] = (best_gained.ln_1p() as f32) / 20.0;
        slot.extra_global_scalars[25] = (best_gained / rem_safe).clamp(0.0, 4.0) as f32;
    }

    let cap_eff = run.interest_cap.max(0);
    let max_tier = cap_eff / 5;
    let money_pos = run.money.max(0);
    let cur_tier = (money_pos / 5).min(max_tier);
    let dollars_to_next_tier = if cur_tier < max_tier {
        5 - (money_pos % 5)
    } else {
        0
    };
    let dollars_to_cap = (cap_eff - run.money).max(0);

    slot.extra_global_scalars[26] = dollars_to_next_tier as f32 / 5.0;
    slot.extra_global_scalars[27] = cur_tier as f32 / 10.0;
    slot.extra_global_scalars[28] = dollars_to_cap as f32 / 25.0;
    slot.extra_global_scalars[29] = (remaining.ln_1p() as f32) / 20.0;
    slot.extra_global_scalars[30] =
        ((remaining / f64::from(run.hands_left.max(1))).ln_1p() as f32) / 20.0;

    let full_deck_iter = run
        .deck
        .cards
        .iter()
        .chain(run.hand.iter())
        .chain(run.discard_pile.iter());
    let mut full_len = 0_u32;
    let mut steel = 0_u32;
    let mut glass = 0_u32;
    let mut gold_enh = 0_u32;
    let mut lucky = 0_u32;
    let mut red_seal = 0_u32;
    let mut blue_seal = 0_u32;
    let mut purple_seal = 0_u32;
    let mut poly = 0_u32;
    for &c in full_deck_iter {
        full_len += 1;
        match c.enhancement {
            Enhancement::Steel => steel += 1,
            Enhancement::Glass => glass += 1,
            Enhancement::Gold => gold_enh += 1,
            Enhancement::Lucky => lucky += 1,
            _ => {}
        }
        match c.seal {
            Seal::Red => red_seal += 1,
            Seal::Blue => blue_seal += 1,
            Seal::Purple => purple_seal += 1,
            Seal::Gold | Seal::None => {}
        }
        if c.edition == Edition::Polychrome {
            poly += 1;
        }
    }
    let denom = full_len.max(1) as f32;
    slot.extra_global_scalars[31] = full_len as f32 / 52.0;
    slot.extra_global_scalars[32] = steel as f32 / denom;
    slot.extra_global_scalars[33] = glass as f32 / denom;
    slot.extra_global_scalars[34] = gold_enh as f32 / denom;
    slot.extra_global_scalars[35] = lucky as f32 / denom;
    slot.extra_global_scalars[36] = red_seal as f32 / denom;
    slot.extra_global_scalars[37] = blue_seal as f32 / denom;
    slot.extra_global_scalars[38] = purple_seal as f32 / denom;
    slot.extra_global_scalars[39] = poly as f32 / denom;
}

#[derive(Debug, Clone)]
pub struct SlotObs {
    pub global_scalars: [f32; GLOBAL_SCALARS_DIM],
    pub deck_summary: [f32; DECK_SUMMARY_DIM],
    pub global_ids: [i32; GLOBAL_IDS_DIM],
    pub vouchers_mask: [f32; VOUCHERS_DIM],
    pub tags_count: [f32; TAGS_DIM],

    pub hand_ids: [i32; MAX_HAND * HAND_IDS_DIM],
    pub hand_scalars: [f32; MAX_HAND * HAND_SCALARS_DIM],

    pub joker_ids: [i32; MAX_JOKERS_OBS * JOKER_IDS_DIM],
    pub joker_scalars: [f32; MAX_JOKERS_OBS * JOKER_SCALARS_DIM],

    pub cons_ids: [i32; MAX_CONSUMABLES_OBS * CONS_IDS_DIM],
    pub cons_scalars: [f32; MAX_CONSUMABLES_OBS * CONS_SCALARS_DIM],

    pub shop_ids: [i32; MAX_SHOP_ITEMS * SHOP_IDS_DIM],
    pub shop_scalars: [f32; MAX_SHOP_ITEMS * SHOP_SCALARS_DIM],

    pub pack_ids: [i32; MAX_PACK_OPTIONS * PACK_IDS_DIM],
    pub pack_scalars: [f32; MAX_PACK_OPTIONS * PACK_SCALARS_DIM],

    pub extra_global_scalars: [f32; EXTRA_GLOBAL_SCALARS_DIM],
    pub extra_global_ids: [i32; EXTRA_GLOBAL_IDS_DIM],
    pub joker_target_ids: [i32; MAX_JOKERS_OBS * JOKER_TARGET_IDS_DIM],
    pub hand_extra_scalars: [f32; MAX_HAND * HAND_EXTRA_SCALARS_DIM],
    pub pending_target_id: i32,

    pub op_mask: [u8; NUM_OPS],
    pub shop_buy_mask: [u8; MAX_SHOP_ITEMS],
    pub shop_buy_use_mask: [u8; MAX_SHOP_ITEMS],
    pub joker_sell_mask: [u8; MAX_JOKERS_OBS],
    pub joker_move_src_mask: [u8; MAX_JOKERS_OBS],
    pub joker_move_dst_mask: [u8; MAX_JOKERS_OBS],
    pub cons_use_mask: [u8; MAX_CONSUMABLES_OBS],
    pub cons_sell_mask: [u8; MAX_CONSUMABLES_OBS],
    pub cons_target_bounds: [i32; MAX_CONSUMABLES_OBS * 2],
    pub cons_aura_mask: [u8; MAX_CONSUMABLES_OBS],
    pub pack_pick_mask: [u8; MAX_PACK_OPTIONS],
    pub pending_target_bounds: [i32; 2],
    pub pending_is_aura: u8,
    pub hand_present: [u8; MAX_HAND],
    pub hand_aura_ok: [u8; MAX_HAND],
    pub forced_card_slot: i32,
}

impl Default for SlotObs {
    fn default() -> Self {
        Self {
            global_scalars: [0.0; GLOBAL_SCALARS_DIM],
            deck_summary: [0.0; DECK_SUMMARY_DIM],
            global_ids: [0; GLOBAL_IDS_DIM],
            vouchers_mask: [0.0; VOUCHERS_DIM],
            tags_count: [0.0; TAGS_DIM],
            hand_ids: [0; MAX_HAND * HAND_IDS_DIM],
            hand_scalars: [0.0; MAX_HAND * HAND_SCALARS_DIM],
            joker_ids: [0; MAX_JOKERS_OBS * JOKER_IDS_DIM],
            joker_scalars: [0.0; MAX_JOKERS_OBS * JOKER_SCALARS_DIM],
            cons_ids: [0; MAX_CONSUMABLES_OBS * CONS_IDS_DIM],
            cons_scalars: [0.0; MAX_CONSUMABLES_OBS * CONS_SCALARS_DIM],
            shop_ids: [0; MAX_SHOP_ITEMS * SHOP_IDS_DIM],
            shop_scalars: [0.0; MAX_SHOP_ITEMS * SHOP_SCALARS_DIM],
            pack_ids: [0; MAX_PACK_OPTIONS * PACK_IDS_DIM],
            pack_scalars: [0.0; MAX_PACK_OPTIONS * PACK_SCALARS_DIM],
            extra_global_scalars: [0.0; EXTRA_GLOBAL_SCALARS_DIM],
            extra_global_ids: [0; EXTRA_GLOBAL_IDS_DIM],
            joker_target_ids: [0; MAX_JOKERS_OBS * JOKER_TARGET_IDS_DIM],
            hand_extra_scalars: [0.0; MAX_HAND * HAND_EXTRA_SCALARS_DIM],
            pending_target_id: 0,
            op_mask: [0; NUM_OPS],
            shop_buy_mask: [0; MAX_SHOP_ITEMS],
            shop_buy_use_mask: [0; MAX_SHOP_ITEMS],
            joker_sell_mask: [0; MAX_JOKERS_OBS],
            joker_move_src_mask: [0; MAX_JOKERS_OBS],
            joker_move_dst_mask: [0; MAX_JOKERS_OBS],
            cons_use_mask: [0; MAX_CONSUMABLES_OBS],
            cons_sell_mask: [0; MAX_CONSUMABLES_OBS],
            cons_target_bounds: [0; MAX_CONSUMABLES_OBS * 2],
            cons_aura_mask: [0; MAX_CONSUMABLES_OBS],
            pack_pick_mask: [0; MAX_PACK_OPTIONS],
            pending_target_bounds: [0; 2],
            pending_is_aura: 0,
            hand_present: [0; MAX_HAND],
            hand_aura_ok: [0; MAX_HAND],
            forced_card_slot: -1,
        }
    }
}

impl SlotObs {
    pub fn clear(&mut self) {
        self.global_scalars.fill(0.0);
        self.deck_summary.fill(0.0);
        self.global_ids.fill(0);
        self.vouchers_mask.fill(0.0);
        self.tags_count.fill(0.0);
        self.hand_ids.fill(0);
        self.hand_scalars.fill(0.0);
        self.joker_ids.fill(0);
        self.joker_scalars.fill(0.0);
        self.cons_ids.fill(0);
        self.cons_scalars.fill(0.0);
        self.shop_ids.fill(0);
        self.shop_scalars.fill(0.0);
        self.pack_ids.fill(0);
        self.pack_scalars.fill(0.0);
        self.extra_global_scalars.fill(0.0);
        self.extra_global_ids.fill(0);
        self.joker_target_ids.fill(0);
        self.hand_extra_scalars.fill(0.0);
        self.pending_target_id = 0;
        self.op_mask.fill(0);
        self.shop_buy_mask.fill(0);
        self.shop_buy_use_mask.fill(0);
        self.joker_sell_mask.fill(0);
        self.joker_move_src_mask.fill(0);
        self.joker_move_dst_mask.fill(0);
        self.cons_use_mask.fill(0);
        self.cons_sell_mask.fill(0);
        self.cons_target_bounds.fill(0);
        self.cons_aura_mask.fill(0);
        self.pack_pick_mask.fill(0);
        self.pending_target_bounds.fill(0);
        self.pending_is_aura = 0;
        self.hand_present.fill(0);
        self.hand_aura_ok.fill(0);
        self.forced_card_slot = -1;
    }

    pub fn write(&mut self, run: &RunState, moves_left: u8, pack_cancels_left: u8) {
        self.write_with_lookahead(run, moves_left, pack_cancels_left, true);
    }

    pub(crate) fn write_with_lookahead(
        &mut self,
        run: &RunState,
        moves_left: u8,
        pack_cancels_left: u8,
        lookahead: bool,
    ) {
        self.clear();

        // 1. Global scalars
        self.global_scalars[phase_index(run.phase)] = 1.0;
        self.global_scalars[9 + blind_index(run.blind)] = 1.0;

        for (i, &hand) in PokerHand::ALL.iter().enumerate() {
            let lvl = run.hand_levels.level(hand).saturating_sub(1) as f32;
            self.global_scalars[12 + i] = lvl.ln_1p();
            let cnt = run.hand_play_counts[hand.index() as usize] as f32;
            self.global_scalars[25 + i] = cnt.ln_1p();
            if run.seen_hands.contains(&hand.canonical()) {
                self.global_scalars[38 + i] = 1.0;
            }
            if run
                .current_hand_type
                .is_some_and(|cur| cur.canonical() == hand.canonical())
            {
                self.global_scalars[51 + i] = 1.0;
            }
        }

        let target = if run.target_score.is_finite() && run.target_score > 0.0 {
            run.target_score
        } else {
            0.0
        };
        let score = if run.round_score.is_finite() && run.round_score > 0.0 {
            run.round_score
        } else {
            0.0
        };
        let (reroll_cost, free_rerolls) = match &run.shop {
            Some(shop) => (
                shop.effective_reroll_cost() as f32,
                shop.free_rerolls as f32,
            ),
            None => (run.base_reroll_cost as f32, 0.0),
        };
        let boss_disabled = run.boss_disabled();

        self.global_scalars[64] = run.ante as f32 / 8.0;
        self.global_scalars[65] = (run.money as f32 / 10.0).asinh();
        self.global_scalars[66] = run.hands_left as f32 / 6.0;
        self.global_scalars[67] = run.discards_left as f32 / 6.0;
        self.global_scalars[68] = if target > 0.0 {
            (score / target).clamp(0.0, 2.0) as f32
        } else {
            0.0
        };
        self.global_scalars[69] = (score.ln_1p() as f32 / 20.0).clamp(0.0, 5.0);
        self.global_scalars[70] = (target.ln_1p() as f32 / 20.0).clamp(0.0, 5.0);
        self.global_scalars[71] = run.deck.len() as f32 / 52.0;
        self.global_scalars[72] = run.discard_pile.len() as f32 / 52.0;
        self.global_scalars[73] = run.round_hand_size as f32 / 12.0;
        self.global_scalars[74] = run.joker_slots as f32 / 8.0;
        self.global_scalars[75] = run.consumable_slots as f32 / 5.0;
        self.global_scalars[76] = reroll_cost / 10.0;
        self.global_scalars[77] = free_rerolls / 3.0;
        self.global_scalars[78] = run.interest_cap as f32 / 50.0;
        self.global_scalars[79] = if boss_disabled { 1.0 } else { 0.0 };

        self.global_scalars[80] = moves_left as f32 / 2.0;
        self.global_scalars[81] = run.shop_discount_bp as f32 / 10000.0;
        self.global_scalars[82] = run.pack.as_ref().map(|p| p.picks_left).unwrap_or(0) as f32 / 2.0;
        self.global_scalars[83] = if run.jokers_flipped { 1.0 } else { 0.0 };
        self.global_scalars[84] = if run.boss_rerolls > 0 { 1.0 } else { 0.0 };
        self.global_scalars[85] = run
            .ox_target_hand
            .map(|h| (h.canonical().index() + 1) as f32 / 13.0)
            .unwrap_or(0.0);
        self.global_scalars[86] = run.round_discards_used as f32 / 5.0;
        self.global_scalars[87] = run.stats.blinds_won as f32 / 24.0;
        self.global_scalars[88] = run.stats.skips as f32 / 10.0;
        self.global_scalars[89] = run.stats.tarots_used as f32 / 20.0;
        self.global_scalars[90] = run.stats.planets_used as f32 / 20.0;
        self.global_scalars[91] = run.stats.spectrals_used as f32 / 10.0;
        self.global_scalars[92] = run.vouchers.len() as f32 / 10.0;
        self.global_scalars[93] = run.hand.len() as f32 / 16.0;
        self.global_scalars[94] = run.jokers.len() as f32 / 8.0;
        self.global_scalars[95] = run.consumables.len() as f32 / 4.0;

        // 2. Deck summary (13 ranks + 4 suits + 8 enhancements remaining in draw pile)
        if !run.deck.cards.is_empty() {
            let denom = run.deck.cards.len() as f32;
            for card in &run.deck.cards {
                let r_idx = (card.rank.value() - 2) as usize;
                self.deck_summary[r_idx] += 1.0;
                self.deck_summary[13 + card.suit.index() as usize] += 1.0;
                let enh_id = enhancement_id(card.enhancement);
                if enh_id > 0 {
                    self.deck_summary[17 + (enh_id as usize - 1)] += 1.0;
                }
            }
            for v in &mut self.deck_summary {
                *v /= denom;
            }
        }

        // 3. Global IDs & set masks
        self.global_ids[0] = deck_id(run.deck_kind);
        self.global_ids[1] = boss_id(run.boss);
        self.global_ids[2] = run.small_tag.map(tag_id).unwrap_or(0);
        self.global_ids[3] = run.big_tag.map(tag_id).unwrap_or(0);

        for &v in &run.vouchers {
            self.vouchers_mask[voucher_index(v)] = 1.0;
        }
        for &t in &run.tags {
            self.tags_count[tag_index(t)] += 1.0;
        }

        // 4. Cerulean Bell forced card
        let forced_idx = if run.boss_active() && run.boss == BossId::FinalBell {
            if let Some(serial) = run.forced_card_serial {
                run.hand.iter().position(|c| c.serial_id == serial)
            } else if let Some(fid) = run.forced_card_id {
                run.hand.iter().position(|c| c.id() == fid)
            } else {
                None
            }
        } else {
            None
        };
        let forced_ok = forced_idx.is_none_or(|idx| idx < MAX_HAND);
        self.forced_card_slot = match forced_idx {
            Some(idx) if idx < MAX_HAND => idx as i32,
            _ => -1,
        };

        // 5. Hand cards
        let hand_n = run.hand.len().min(MAX_HAND);
        for (i, &card) in run.hand.iter().take(hand_n).enumerate() {
            let hidden = run.is_card_hidden(card);
            let id_base = i * HAND_IDS_DIM;
            let sc_base = i * HAND_SCALARS_DIM;
            self.hand_present[i] = 1;
            self.hand_aura_ok[i] = u8::from(card.edition == Edition::None);
            if hidden {
                self.hand_ids[id_base] = RANK_HIDDEN_ID;
                self.hand_ids[id_base + 1] = SUIT_HIDDEN_ID;
                self.hand_ids[id_base + 2] = ENH_HIDDEN_ID;
                self.hand_ids[id_base + 3] = EDITION_HIDDEN_ID;
                self.hand_ids[id_base + 4] = SEAL_HIDDEN_ID;
            } else {
                self.hand_ids[id_base] = rank_id(card.rank);
                self.hand_ids[id_base + 1] = suit_id(card.suit);
                self.hand_ids[id_base + 2] = enhancement_id(card.enhancement);
                self.hand_ids[id_base + 3] = edition_id(card.edition);
                self.hand_ids[id_base + 4] = seal_id(card.seal);
            }
            self.hand_scalars[sc_base] = 1.0;
            self.hand_scalars[sc_base + 1] = if hidden { 1.0 } else { 0.0 };
            self.hand_scalars[sc_base + 2] = if card.debuffed { 1.0 } else { 0.0 };
            self.hand_scalars[sc_base + 3] = if self.forced_card_slot == i as i32 {
                1.0
            } else {
                0.0
            };
            self.hand_scalars[sc_base + 4] = if hidden {
                0.0
            } else {
                card.bonus_chips as f32 / 100.0
            };
            self.hand_scalars[sc_base + 5] = if !hidden && card.played_this_ante {
                1.0
            } else {
                0.0
            };
        }

        // 6. Jokers
        let joker_n = run.jokers.len().min(MAX_JOKERS_OBS);
        for (i, joker) in run.jokers.iter().take(joker_n).enumerate() {
            let id_base = i * JOKER_IDS_DIM;
            let sc_base = i * JOKER_SCALARS_DIM;
            if run.jokers_flipped {
                self.joker_ids[id_base] = JOKER_HIDDEN_ID;
                self.joker_ids[id_base + 1] = EDITION_HIDDEN_ID;
            } else {
                self.joker_ids[id_base] = joker_id(joker.kind);
                self.joker_ids[id_base + 1] = edition_id(joker.edition);
            }
            self.joker_scalars[sc_base] = 1.0;
            self.joker_scalars[sc_base + 1] = if joker.stickers.contains(&Sticker::Eternal) {
                1.0
            } else {
                0.0
            };
            self.joker_scalars[sc_base + 2] = if joker.stickers.contains(&Sticker::Perishable) {
                1.0
            } else {
                0.0
            };
            self.joker_scalars[sc_base + 3] = if joker.stickers.contains(&Sticker::Rental) {
                1.0
            } else {
                0.0
            };
            self.joker_scalars[sc_base + 4] = if joker.debuffed { 1.0 } else { 0.0 };
            self.joker_scalars[sc_base + 5] = if run.jokers_flipped {
                0.0
            } else {
                (joker.state as f32 / 10.0).asinh()
            };
            self.joker_scalars[sc_base + 6] = if run.jokers_flipped {
                0.0
            } else {
                (joker.aux_state as f32 / 10.0).asinh()
            };
            self.joker_scalars[sc_base + 7] = if run.jokers_flipped {
                0.0
            } else {
                (joker.x_mult.max(0.1) as f32).ln()
            };
            self.joker_scalars[sc_base + 8] = joker.sell_value() as f32 / 20.0;
            self.joker_scalars[sc_base + 9] = joker.perishable_left as f32 / 5.0;
        }

        // 7. Consumables & inventory phase masks
        let inventory_phase = matches!(
            run.phase,
            Phase::BlindSelect | Phase::Playing | Phase::RoundEnd | Phase::Shop | Phase::PackOpen
        );
        let cons_n = run.consumables.len().min(MAX_CONSUMABLES_OBS);
        for (i, c) in run.consumables.iter().take(cons_n).enumerate() {
            let id_base = i * CONS_IDS_DIM;
            let sc_base = i * CONS_SCALARS_DIM;
            self.cons_ids[id_base] = consumable_id(c.kind);
            self.cons_ids[id_base + 1] = edition_id(c.edition);

            let bounds = RunState::consumable_target_range(c.kind).unwrap_or((0, 0));
            let is_aura = c.kind == ConsumableKind::Spectral(SpectralKind::Aura);
            let can_use = inventory_phase
                && run.consumable_can_use_from_tray(i)
                && (bounds.0 == 0
                    || (hand_n >= bounds.0
                        && (!is_aura || self.hand_aura_ok[..hand_n].iter().any(|&ok| ok != 0))));

            self.cons_scalars[sc_base] = 1.0;
            self.cons_scalars[sc_base + 1] = if can_use { 1.0 } else { 0.0 };
            self.cons_scalars[sc_base + 2] = c.sell_value() as f32 / 10.0;
            self.cons_scalars[sc_base + 3] = bounds.0 as f32 / 3.0;
            self.cons_scalars[sc_base + 4] = bounds.1 as f32 / 3.0;

            if inventory_phase {
                self.cons_sell_mask[i] = 1;
                self.cons_use_mask[i] = u8::from(can_use);
                self.cons_target_bounds[i * 2] = bounds.0 as i32;
                self.cons_target_bounds[i * 2 + 1] = bounds.1 as i32;
                self.cons_aura_mask[i] = u8::from(is_aura);
            }
        }

        if inventory_phase {
            for (i, joker) in run.jokers.iter().take(joker_n).enumerate() {
                if !joker.stickers.contains(&Sticker::Eternal) {
                    self.joker_sell_mask[i] = 1;
                }
            }
            if self.joker_sell_mask[..joker_n].iter().any(|&v| v != 0) {
                self.op_mask[OP_SELL_JOKER as usize] = 1;
            }
            if self.cons_sell_mask[..cons_n].iter().any(|&v| v != 0) {
                self.op_mask[OP_SELL_CONSUMABLE as usize] = 1;
            }
            if self.cons_use_mask[..cons_n].iter().any(|&v| v != 0) {
                self.op_mask[OP_USE_CONSUMABLE as usize] = 1;
            }
        }

        // MOVE_JOKER
        if moves_left > 0 && matches!(run.phase, Phase::Playing | Phase::Shop) && joker_n >= 2 {
            let pinned_prefix = run
                .jokers
                .iter()
                .take(joker_n)
                .take_while(|j| j.pinned)
                .count();
            let valid_dsts = joker_n.saturating_sub(pinned_prefix);
            let mut any_src = false;
            for i in 0..joker_n {
                if !run.jokers[i].pinned
                    && ((i < pinned_prefix && valid_dsts >= 1)
                        || (i >= pinned_prefix && valid_dsts >= 2))
                {
                    self.joker_move_src_mask[i] = 1;
                    any_src = true;
                }
            }
            if any_src {
                self.joker_move_dst_mask[pinned_prefix..joker_n].fill(1);
                self.op_mask[OP_MOVE_JOKER as usize] = 1;
            }
        }

        // 8. Shop items & shop masks
        if let Some(shop) = &run.shop {
            let shop_n = shop.items.len().min(MAX_SHOP_ITEMS);
            for (i, item) in shop.items.iter().take(shop_n).enumerate() {
                let id_base = i * SHOP_IDS_DIM;
                let sc_base = i * SHOP_SCALARS_DIM;
                let affordable = run.can_afford(item.cost);
                let can_buy;
                let mut can_buy_use = false;

                match &item.kind {
                    ShopItemKind::Joker(joker) => {
                        self.shop_ids[id_base] = SHOP_CAT_JOKER;
                        self.shop_ids[id_base + 1] = joker_id(joker.kind);
                        self.shop_ids[id_base + 2] = edition_id(joker.edition);
                        self.shop_scalars[sc_base + 4] =
                            if joker.stickers.contains(&Sticker::Eternal) {
                                1.0
                            } else {
                                0.0
                            };
                        self.shop_scalars[sc_base + 5] =
                            if joker.stickers.contains(&Sticker::Perishable) {
                                1.0
                            } else {
                                0.0
                            };
                        self.shop_scalars[sc_base + 6] =
                            if joker.stickers.contains(&Sticker::Rental) {
                                1.0
                            } else {
                                0.0
                            };
                        can_buy = affordable && run.can_add_joker(joker);
                    }
                    ShopItemKind::Consumable(c) => {
                        self.shop_ids[id_base] = SHOP_CAT_CONSUMABLE;
                        self.shop_ids[id_base + 1] = consumable_id(c.kind);
                        self.shop_ids[id_base + 2] = edition_id(c.edition);
                        can_buy = affordable
                            && (c.edition == Edition::Negative
                                || run.consumable_slots_used() < run.consumable_slots);
                        can_buy_use = affordable
                            && RunState::consumable_target_range(c.kind).is_none()
                            && run.consumable_targets_valid(c.kind, &[]);
                    }
                    ShopItemKind::Pack(pack) => {
                        self.shop_ids[id_base] = SHOP_CAT_PACK;
                        self.shop_ids[id_base + 1] = booster_id(*pack);
                        can_buy = affordable;
                    }
                    ShopItemKind::Voucher(voucher) => {
                        self.shop_ids[id_base] = SHOP_CAT_VOUCHER;
                        self.shop_ids[id_base + 1] = voucher_id(*voucher);
                        can_buy = affordable;
                    }
                    ShopItemKind::Card(card) => {
                        self.shop_ids[id_base] = SHOP_CAT_CARD;
                        self.shop_ids[id_base + 1] = seal_id(card.seal);
                        self.shop_ids[id_base + 2] = edition_id(card.edition);
                        self.shop_ids[id_base + 3] = rank_id(card.rank);
                        self.shop_ids[id_base + 4] = suit_id(card.suit);
                        self.shop_ids[id_base + 5] = enhancement_id(card.enhancement);
                        can_buy = affordable;
                    }
                }

                self.shop_scalars[sc_base] = 1.0;
                self.shop_scalars[sc_base + 1] = if run.phase == Phase::Shop && can_buy {
                    1.0
                } else {
                    0.0
                };
                self.shop_scalars[sc_base + 2] = if run.phase == Phase::Shop && can_buy_use {
                    1.0
                } else {
                    0.0
                };
                self.shop_scalars[sc_base + 3] = item.cost as f32 / 20.0;

                if run.phase == Phase::Shop {
                    self.shop_buy_mask[i] = u8::from(can_buy);
                    self.shop_buy_use_mask[i] = u8::from(can_buy_use);
                }
            }
        }

        // 9. Pack options
        if let Some(pack) = &run.pack {
            let pack_n = pack.options.len().min(MAX_PACK_OPTIONS);
            for (i, opt) in pack.options.iter().take(pack_n).enumerate() {
                if pack.picked.contains(&i) {
                    continue;
                }
                let id_base = i * PACK_IDS_DIM;
                let sc_base = i * PACK_SCALARS_DIM;
                let can_pick;
                let mut bounds = (0_usize, 0_usize);

                match opt {
                    PackOption::Joker(joker) => {
                        self.pack_ids[id_base] = SHOP_CAT_JOKER;
                        self.pack_ids[id_base + 1] = joker_id(joker.kind);
                        self.pack_ids[id_base + 2] = edition_id(joker.edition);
                        self.pack_scalars[sc_base + 4] =
                            if joker.stickers.contains(&Sticker::Eternal) {
                                1.0
                            } else {
                                0.0
                            };
                        self.pack_scalars[sc_base + 5] =
                            if joker.stickers.contains(&Sticker::Perishable) {
                                1.0
                            } else {
                                0.0
                            };
                        self.pack_scalars[sc_base + 6] =
                            if joker.stickers.contains(&Sticker::Rental) {
                                1.0
                            } else {
                                0.0
                            };
                        can_pick = run.can_add_joker(joker);
                    }
                    PackOption::Consumable(c) => {
                        self.pack_ids[id_base] = SHOP_CAT_CONSUMABLE;
                        self.pack_ids[id_base + 1] = consumable_id(c.kind);
                        self.pack_ids[id_base + 2] = edition_id(c.edition);
                        if let Some((min, max)) = RunState::consumable_target_range(c.kind) {
                            bounds = (min, max);
                            let is_aura = c.kind == ConsumableKind::Spectral(SpectralKind::Aura);
                            can_pick = run.consumable_can_use(c.kind)
                                && hand_n >= min
                                && (!is_aura
                                    || self.hand_aura_ok[..hand_n].iter().any(|&ok| ok != 0));
                        } else {
                            can_pick = run.consumable_can_use(c.kind);
                        }
                    }
                    PackOption::Card(card) => {
                        self.pack_ids[id_base] = SHOP_CAT_CARD;
                        self.pack_ids[id_base + 1] = seal_id(card.seal);
                        self.pack_ids[id_base + 2] = edition_id(card.edition);
                        self.pack_ids[id_base + 3] = rank_id(card.rank);
                        self.pack_ids[id_base + 4] = suit_id(card.suit);
                        self.pack_ids[id_base + 5] = enhancement_id(card.enhancement);
                        can_pick = true;
                    }
                }

                self.pack_scalars[sc_base] = 1.0;
                self.pack_scalars[sc_base + 1] = if run.phase == Phase::PackOpen && can_pick {
                    1.0
                } else {
                    0.0
                };
                self.pack_scalars[sc_base + 2] = bounds.0 as f32 / 3.0;
                self.pack_scalars[sc_base + 3] = bounds.1 as f32 / 3.0;

                if run.phase == Phase::PackOpen {
                    self.pack_pick_mask[i] = u8::from(can_pick);
                }
            }
        }

        // 10. Pending pack consumable target
        if run.phase == Phase::PackTarget
            && let Some((_, c)) = run.pending_pack_consumable
        {
            self.pending_target_id = consumable_id(c.kind);
            let (min, max) = RunState::consumable_target_range(c.kind).unwrap_or((1, 1));
            self.pending_target_bounds = [min as i32, max as i32];
            self.pending_is_aura = u8::from(c.kind == ConsumableKind::Spectral(SpectralKind::Aura));
            let has_valid = hand_n >= min
                && (self.pending_is_aura == 0
                    || self.hand_aura_ok[..hand_n].iter().any(|&ok| ok != 0));
            if has_valid {
                self.op_mask[OP_CONFIRM_PACK_TARGET as usize] = 1;
            }
        }

        // 11. Primary phase operations
        match run.phase {
            Phase::BlindSelect => {
                self.op_mask[OP_SELECT_BLIND as usize] = 1;
                if run.blind != balatro_core::run::BlindKind::Boss {
                    self.op_mask[OP_SKIP_BLIND as usize] = 1;
                }
                if run.boss_rerolls > 0 && run.can_afford(10) {
                    self.op_mask[OP_REROLL_BOSS as usize] = 1;
                }
            }
            Phase::Playing => {
                if run.hands_left > 0 && hand_n > 0 && forced_ok {
                    self.op_mask[OP_PLAY as usize] = 1;
                }
                if run.discards_left > 0 && hand_n > 0 && forced_ok {
                    self.op_mask[OP_DISCARD as usize] = 1;
                }
            }
            Phase::Shop => {
                if self.shop_buy_mask.iter().any(|&v| v != 0) {
                    self.op_mask[OP_BUY_SHOP as usize] = 1;
                }
                if self.shop_buy_use_mask.iter().any(|&v| v != 0) {
                    self.op_mask[OP_BUY_AND_USE_SHOP as usize] = 1;
                }
                if let Some(shop) = &run.shop
                    && run.can_afford(shop.effective_reroll_cost())
                {
                    self.op_mask[OP_REROLL_SHOP as usize] = 1;
                }
                self.op_mask[OP_CASH_OUT as usize] = 1;
            }
            Phase::PackOpen => {
                if self.pack_pick_mask.iter().any(|&v| v != 0) {
                    self.op_mask[OP_PICK_PACK as usize] = 1;
                }
                self.op_mask[OP_SKIP_PACK as usize] = 1;
            }
            Phase::PackTarget => {
                if pack_cancels_left > 0 || self.op_mask[OP_CONFIRM_PACK_TARGET as usize] == 0 {
                    self.op_mask[OP_SKIP_PACK as usize] = 1;
                }
            }
            Phase::CashOut => {
                self.op_mask[OP_CASH_OUT as usize] = 1;
            }
            Phase::RoundEnd | Phase::GameOver | Phase::Win => {}
        }
        populate_v3_features(self, run, lookahead);
    }
}

#[derive(Debug, Clone)]
pub struct ObsBatch {
    pub num_envs: usize,
    pub global_scalars: Vec<f32>,
    pub deck_summary: Vec<f32>,
    pub global_ids: Vec<i32>,
    pub vouchers_mask: Vec<f32>,
    pub tags_count: Vec<f32>,
    pub hand_ids: Vec<i32>,
    pub hand_scalars: Vec<f32>,
    pub joker_ids: Vec<i32>,
    pub joker_scalars: Vec<f32>,
    pub cons_ids: Vec<i32>,
    pub cons_scalars: Vec<f32>,
    pub shop_ids: Vec<i32>,
    pub shop_scalars: Vec<f32>,
    pub pack_ids: Vec<i32>,
    pub pack_scalars: Vec<f32>,
    pub extra_global_scalars: Vec<f32>,
    pub extra_global_ids: Vec<i32>,
    pub joker_target_ids: Vec<i32>,
    pub hand_extra_scalars: Vec<f32>,
    pub pending_target_id: Vec<i32>,

    pub op_mask: Vec<u8>,
    pub shop_buy_mask: Vec<u8>,
    pub shop_buy_use_mask: Vec<u8>,
    pub joker_sell_mask: Vec<u8>,
    pub joker_move_src_mask: Vec<u8>,
    pub joker_move_dst_mask: Vec<u8>,
    pub cons_use_mask: Vec<u8>,
    pub cons_sell_mask: Vec<u8>,
    pub cons_target_bounds: Vec<i32>,
    pub cons_aura_mask: Vec<u8>,
    pub pack_pick_mask: Vec<u8>,
    pub pending_target_bounds: Vec<i32>,
    pub pending_is_aura: Vec<u8>,
    pub hand_present: Vec<u8>,
    pub hand_aura_ok: Vec<u8>,
    pub forced_card_slot: Vec<i32>,
}

impl ObsBatch {
    pub fn new(num_envs: usize) -> Self {
        Self {
            num_envs,
            global_scalars: vec![0.0; num_envs * GLOBAL_SCALARS_DIM],
            deck_summary: vec![0.0; num_envs * DECK_SUMMARY_DIM],
            global_ids: vec![0; num_envs * GLOBAL_IDS_DIM],
            vouchers_mask: vec![0.0; num_envs * VOUCHERS_DIM],
            tags_count: vec![0.0; num_envs * TAGS_DIM],
            hand_ids: vec![0; num_envs * MAX_HAND * HAND_IDS_DIM],
            hand_scalars: vec![0.0; num_envs * MAX_HAND * HAND_SCALARS_DIM],
            joker_ids: vec![0; num_envs * MAX_JOKERS_OBS * JOKER_IDS_DIM],
            joker_scalars: vec![0.0; num_envs * MAX_JOKERS_OBS * JOKER_SCALARS_DIM],
            cons_ids: vec![0; num_envs * MAX_CONSUMABLES_OBS * CONS_IDS_DIM],
            cons_scalars: vec![0.0; num_envs * MAX_CONSUMABLES_OBS * CONS_SCALARS_DIM],
            shop_ids: vec![0; num_envs * MAX_SHOP_ITEMS * SHOP_IDS_DIM],
            shop_scalars: vec![0.0; num_envs * MAX_SHOP_ITEMS * SHOP_SCALARS_DIM],
            pack_ids: vec![0; num_envs * MAX_PACK_OPTIONS * PACK_IDS_DIM],
            pack_scalars: vec![0.0; num_envs * MAX_PACK_OPTIONS * PACK_SCALARS_DIM],
            extra_global_scalars: vec![0.0; num_envs * EXTRA_GLOBAL_SCALARS_DIM],
            extra_global_ids: vec![0; num_envs * EXTRA_GLOBAL_IDS_DIM],
            joker_target_ids: vec![0; num_envs * MAX_JOKERS_OBS * JOKER_TARGET_IDS_DIM],
            hand_extra_scalars: vec![0.0; num_envs * MAX_HAND * HAND_EXTRA_SCALARS_DIM],
            pending_target_id: vec![0; num_envs],
            op_mask: vec![0; num_envs * NUM_OPS],
            shop_buy_mask: vec![0; num_envs * MAX_SHOP_ITEMS],
            shop_buy_use_mask: vec![0; num_envs * MAX_SHOP_ITEMS],
            joker_sell_mask: vec![0; num_envs * MAX_JOKERS_OBS],
            joker_move_src_mask: vec![0; num_envs * MAX_JOKERS_OBS],
            joker_move_dst_mask: vec![0; num_envs * MAX_JOKERS_OBS],
            cons_use_mask: vec![0; num_envs * MAX_CONSUMABLES_OBS],
            cons_sell_mask: vec![0; num_envs * MAX_CONSUMABLES_OBS],
            cons_target_bounds: vec![0; num_envs * MAX_CONSUMABLES_OBS * 2],
            cons_aura_mask: vec![0; num_envs * MAX_CONSUMABLES_OBS],
            pack_pick_mask: vec![0; num_envs * MAX_PACK_OPTIONS],
            pending_target_bounds: vec![0; num_envs * 2],
            pending_is_aura: vec![0; num_envs],
            hand_present: vec![0; num_envs * MAX_HAND],
            hand_aura_ok: vec![0; num_envs * MAX_HAND],
            forced_card_slot: vec![-1; num_envs],
        }
    }

    pub fn write_slot(&mut self, env_idx: usize, s: &SlotObs) {
        let g = env_idx * GLOBAL_SCALARS_DIM;
        self.global_scalars[g..g + GLOBAL_SCALARS_DIM].copy_from_slice(&s.global_scalars);
        let d = env_idx * DECK_SUMMARY_DIM;
        self.deck_summary[d..d + DECK_SUMMARY_DIM].copy_from_slice(&s.deck_summary);
        let gi = env_idx * GLOBAL_IDS_DIM;
        self.global_ids[gi..gi + GLOBAL_IDS_DIM].copy_from_slice(&s.global_ids);
        let v = env_idx * VOUCHERS_DIM;
        self.vouchers_mask[v..v + VOUCHERS_DIM].copy_from_slice(&s.vouchers_mask);
        let t = env_idx * TAGS_DIM;
        self.tags_count[t..t + TAGS_DIM].copy_from_slice(&s.tags_count);

        let hi = env_idx * MAX_HAND * HAND_IDS_DIM;
        self.hand_ids[hi..hi + MAX_HAND * HAND_IDS_DIM].copy_from_slice(&s.hand_ids);
        let hs = env_idx * MAX_HAND * HAND_SCALARS_DIM;
        self.hand_scalars[hs..hs + MAX_HAND * HAND_SCALARS_DIM].copy_from_slice(&s.hand_scalars);

        let ji = env_idx * MAX_JOKERS_OBS * JOKER_IDS_DIM;
        self.joker_ids[ji..ji + MAX_JOKERS_OBS * JOKER_IDS_DIM].copy_from_slice(&s.joker_ids);
        let js = env_idx * MAX_JOKERS_OBS * JOKER_SCALARS_DIM;
        self.joker_scalars[js..js + MAX_JOKERS_OBS * JOKER_SCALARS_DIM]
            .copy_from_slice(&s.joker_scalars);

        let ci = env_idx * MAX_CONSUMABLES_OBS * CONS_IDS_DIM;
        self.cons_ids[ci..ci + MAX_CONSUMABLES_OBS * CONS_IDS_DIM].copy_from_slice(&s.cons_ids);
        let cs = env_idx * MAX_CONSUMABLES_OBS * CONS_SCALARS_DIM;
        self.cons_scalars[cs..cs + MAX_CONSUMABLES_OBS * CONS_SCALARS_DIM]
            .copy_from_slice(&s.cons_scalars);

        let si = env_idx * MAX_SHOP_ITEMS * SHOP_IDS_DIM;
        self.shop_ids[si..si + MAX_SHOP_ITEMS * SHOP_IDS_DIM].copy_from_slice(&s.shop_ids);
        let ss = env_idx * MAX_SHOP_ITEMS * SHOP_SCALARS_DIM;
        self.shop_scalars[ss..ss + MAX_SHOP_ITEMS * SHOP_SCALARS_DIM]
            .copy_from_slice(&s.shop_scalars);

        let pi = env_idx * MAX_PACK_OPTIONS * PACK_IDS_DIM;
        self.pack_ids[pi..pi + MAX_PACK_OPTIONS * PACK_IDS_DIM].copy_from_slice(&s.pack_ids);
        let ps = env_idx * MAX_PACK_OPTIONS * PACK_SCALARS_DIM;
        self.pack_scalars[ps..ps + MAX_PACK_OPTIONS * PACK_SCALARS_DIM]
            .copy_from_slice(&s.pack_scalars);

        let egs = env_idx * EXTRA_GLOBAL_SCALARS_DIM;
        self.extra_global_scalars[egs..egs + EXTRA_GLOBAL_SCALARS_DIM]
            .copy_from_slice(&s.extra_global_scalars);

        let egi = env_idx * EXTRA_GLOBAL_IDS_DIM;
        self.extra_global_ids[egi..egi + EXTRA_GLOBAL_IDS_DIM].copy_from_slice(&s.extra_global_ids);

        let jti = env_idx * MAX_JOKERS_OBS * JOKER_TARGET_IDS_DIM;
        self.joker_target_ids[jti..jti + MAX_JOKERS_OBS * JOKER_TARGET_IDS_DIM]
            .copy_from_slice(&s.joker_target_ids);

        let hes = env_idx * MAX_HAND * HAND_EXTRA_SCALARS_DIM;
        self.hand_extra_scalars[hes..hes + MAX_HAND * HAND_EXTRA_SCALARS_DIM]
            .copy_from_slice(&s.hand_extra_scalars);

        self.pending_target_id[env_idx] = s.pending_target_id;

        let op = env_idx * NUM_OPS;
        self.op_mask[op..op + NUM_OPS].copy_from_slice(&s.op_mask);
        let sh = env_idx * MAX_SHOP_ITEMS;
        self.shop_buy_mask[sh..sh + MAX_SHOP_ITEMS].copy_from_slice(&s.shop_buy_mask);
        self.shop_buy_use_mask[sh..sh + MAX_SHOP_ITEMS].copy_from_slice(&s.shop_buy_use_mask);
        let jk = env_idx * MAX_JOKERS_OBS;
        self.joker_sell_mask[jk..jk + MAX_JOKERS_OBS].copy_from_slice(&s.joker_sell_mask);
        self.joker_move_src_mask[jk..jk + MAX_JOKERS_OBS].copy_from_slice(&s.joker_move_src_mask);
        self.joker_move_dst_mask[jk..jk + MAX_JOKERS_OBS].copy_from_slice(&s.joker_move_dst_mask);
        let co = env_idx * MAX_CONSUMABLES_OBS;
        self.cons_use_mask[co..co + MAX_CONSUMABLES_OBS].copy_from_slice(&s.cons_use_mask);
        self.cons_sell_mask[co..co + MAX_CONSUMABLES_OBS].copy_from_slice(&s.cons_sell_mask);
        self.cons_aura_mask[co..co + MAX_CONSUMABLES_OBS].copy_from_slice(&s.cons_aura_mask);
        let cb = env_idx * MAX_CONSUMABLES_OBS * 2;
        self.cons_target_bounds[cb..cb + MAX_CONSUMABLES_OBS * 2]
            .copy_from_slice(&s.cons_target_bounds);
        let pk = env_idx * MAX_PACK_OPTIONS;
        self.pack_pick_mask[pk..pk + MAX_PACK_OPTIONS].copy_from_slice(&s.pack_pick_mask);
        let pb = env_idx * 2;
        self.pending_target_bounds[pb..pb + 2].copy_from_slice(&s.pending_target_bounds);
        self.pending_is_aura[env_idx] = s.pending_is_aura;
        let hp = env_idx * MAX_HAND;
        self.hand_present[hp..hp + MAX_HAND].copy_from_slice(&s.hand_present);
        self.hand_aura_ok[hp..hp + MAX_HAND].copy_from_slice(&s.hand_aura_ok);
        self.forced_card_slot[env_idx] = s.forced_card_slot;
    }
}
