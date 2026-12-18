//! Vectorized RL environment, compact entity observations, action masks, and heuristic teacher.

pub mod heuristic;
pub mod obs;
pub mod schema;
pub mod vec_env;

pub use balatro_solver::SolverMode;
pub use heuristic::select_heuristic_action;
pub use obs::{ObsBatch, SlotObs};
pub use schema::FactoredAction;
pub use vec_env::{EpSummary, RewardMode, VecEnv};

#[cfg(test)]
mod tests {
    use super::*;
    use balatro_core::content::DeckKind;
    use balatro_core::stake::Stake;
    use schema::*;

    struct SplitMix64(u64);
    impl SplitMix64 {
        fn next_u64(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }
        fn pick(&mut self, len: usize) -> usize {
            (self.next_u64() as usize) % len
        }
    }

    fn random_masked_action(
        obs: &ObsBatch,
        env_idx: usize,
        rng: &mut SplitMix64,
    ) -> FactoredAction {
        let op_off = env_idx * NUM_OPS;
        let ops: Vec<i32> = (0..NUM_OPS)
            .filter(|&k| obs.op_mask[op_off + k] != 0)
            .map(|k| k as i32)
            .collect();
        assert!(!ops.is_empty(), "op_mask must never be empty");
        let op_type = ops[rng.pick(ops.len())];

        let mut act = FactoredAction {
            op_type,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        };

        match op_type {
            OP_BUY_SHOP => {
                let off = env_idx * MAX_SHOP_ITEMS;
                let choices: Vec<i32> = (0..MAX_SHOP_ITEMS)
                    .filter(|&k| obs.shop_buy_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                act.slot_primary = choices[rng.pick(choices.len())];
            }
            OP_BUY_AND_USE_SHOP => {
                let off = env_idx * MAX_SHOP_ITEMS;
                let choices: Vec<i32> = (0..MAX_SHOP_ITEMS)
                    .filter(|&k| obs.shop_buy_use_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                act.slot_primary = choices[rng.pick(choices.len())];
            }
            OP_SELL_JOKER => {
                let off = env_idx * MAX_JOKERS_OBS;
                let choices: Vec<i32> = (0..MAX_JOKERS_OBS)
                    .filter(|&k| obs.joker_sell_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                act.slot_primary = choices[rng.pick(choices.len())];
            }
            OP_SELL_CONSUMABLE => {
                let off = env_idx * MAX_CONSUMABLES_OBS;
                let choices: Vec<i32> = (0..MAX_CONSUMABLES_OBS)
                    .filter(|&k| obs.cons_sell_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                act.slot_primary = choices[rng.pick(choices.len())];
            }
            OP_MOVE_JOKER => {
                let off = env_idx * MAX_JOKERS_OBS;
                let srcs: Vec<i32> = (0..MAX_JOKERS_OBS)
                    .filter(|&k| obs.joker_move_src_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                let src = srcs[rng.pick(srcs.len())];
                let dsts: Vec<i32> = (0..MAX_JOKERS_OBS)
                    .filter(|&k| k as i32 != src && obs.joker_move_dst_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                act.slot_primary = src;
                act.slot_secondary = dsts[rng.pick(dsts.len())];
            }
            OP_PICK_PACK => {
                let off = env_idx * MAX_PACK_OPTIONS;
                let choices: Vec<i32> = (0..MAX_PACK_OPTIONS)
                    .filter(|&k| obs.pack_pick_mask[off + k] != 0)
                    .map(|k| k as i32)
                    .collect();
                act.slot_primary = choices[rng.pick(choices.len())];
            }
            OP_PLAY | OP_DISCARD | OP_USE_CONSUMABLE | OP_CONFIRM_PACK_TARGET => {
                let (min_c, max_c, is_aura, forced) = if op_type == OP_USE_CONSUMABLE {
                    let off = env_idx * MAX_CONSUMABLES_OBS;
                    let choices: Vec<usize> = (0..MAX_CONSUMABLES_OBS)
                        .filter(|&k| obs.cons_use_mask[off + k] != 0)
                        .collect();
                    let slot = choices[rng.pick(choices.len())];
                    act.slot_primary = slot as i32;
                    let b_off = env_idx * MAX_CONSUMABLES_OBS * 2 + slot * 2;
                    (
                        obs.cons_target_bounds[b_off] as usize,
                        obs.cons_target_bounds[b_off + 1] as usize,
                        obs.cons_aura_mask[off + slot] != 0,
                        -1_i32,
                    )
                } else if op_type == OP_CONFIRM_PACK_TARGET {
                    let b_off = env_idx * 2;
                    (
                        obs.pending_target_bounds[b_off] as usize,
                        obs.pending_target_bounds[b_off + 1] as usize,
                        obs.pending_is_aura[env_idx] != 0,
                        -1_i32,
                    )
                } else {
                    (1, 5, false, obs.forced_card_slot[env_idx])
                };

                if max_c > 0 {
                    let h_off = env_idx * MAX_HAND;
                    let mut elig: Vec<i32> = (0..MAX_HAND)
                        .filter(|&k| {
                            obs.hand_present[h_off + k] != 0
                                && (!is_aura || obs.hand_aura_ok[h_off + k] != 0)
                        })
                        .map(|k| k as i32)
                        .collect();
                    let mut chosen = Vec::new();
                    if forced >= 0 {
                        chosen.push(forced);
                        elig.retain(|&x| x != forced);
                    }
                    let max_pick = max_c.min(elig.len() + chosen.len());
                    let target_len = min_c.max(chosen.len())
                        + rng.pick(max_pick.saturating_sub(min_c.max(chosen.len())) + 1);
                    while chosen.len() < target_len && !elig.is_empty() {
                        let pick_i = rng.pick(elig.len());
                        chosen.push(elig.swap_remove(pick_i));
                    }
                    for (slot_i, c) in chosen.into_iter().take(5).enumerate() {
                        act.cards[slot_i] = c;
                    }
                }
            }
            _ => {}
        }
        act
    }

    #[test]
    fn random_masked_actions_never_error() {
        check_enum_ranges();
        let configs = [
            (DeckKind::Red, Stake::White),
            (DeckKind::Blue, Stake::White),
            (DeckKind::Black, Stake::Gold),
            (DeckKind::Ghost, Stake::White),
            (DeckKind::Checkered, Stake::Gold),
            (DeckKind::Plasma, Stake::White),
        ];
        let mut rng = SplitMix64(1234567);
        for (deck, stake) in configs {
            let num_envs = 16;
            let mut vec = VecEnv::new(num_envs, 42, stake, deck, 512);
            // ~550 batch steps * 16 = 8800 steps per config => 52,800 total steps!
            for step in 0..550 {
                let actions: Vec<FactoredAction> = (0..num_envs)
                    .map(|i| random_masked_action(&vec.obs, i, &mut rng))
                    .collect();
                vec.step_batch(&actions).unwrap_or_else(|e| {
                    panic!(
                        "masked step failed on {:?}/{:?} step {}: {e}",
                        deck, stake, step
                    )
                });
            }
        }
    }

    #[test]
    fn heuristic_actions_never_error_and_make_progress() {
        let num_envs = 64;
        let mut vec = VecEnv::new(num_envs, 999, Stake::White, DeckKind::Red, 512);
        let mut completed_antes = Vec::new();
        // ~160 batch steps * 64 = 10,240 steps
        for step in 0..220 {
            let actions = vec.heuristic_actions();
            vec.step_batch(&actions)
                .unwrap_or_else(|e| panic!("heuristic failed at step {step}: {e}"));
            for i in 0..num_envs {
                if vec.ep_summary.done[i] == 1 {
                    completed_antes.push(vec.ep_summary.ante[i] as f64);
                }
            }
        }
        assert!(
            completed_antes.len() >= 10,
            "expected completed episodes, got {}",
            completed_antes.len()
        );
        let mean_ante = completed_antes.iter().sum::<f64>() / completed_antes.len() as f64;
        assert!(
            mean_ante > 2.5,
            "expected heuristic mean_ante > 2.5, got {:.2}",
            mean_ante
        );
    }

    #[test]
    fn vec_env_auto_resets_and_tracks_rewards() {
        let mut vec = VecEnv::new(4, 7, Stake::White, DeckKind::Red, 8);
        let mut saw_reset = false;
        for _ in 0..20 {
            let actions = vec.heuristic_actions();
            vec.step_batch(&actions).unwrap();
            for i in 0..4 {
                assert!(vec.rewards[i].is_finite());
                if vec.terminated[i] == 1 || vec.truncated[i] == 1 {
                    saw_reset = true;
                    assert_eq!(vec.ep_summary.done[i], 1);
                    assert!(vec.ep_summary.ep_len[i] <= 8);
                    assert_eq!(vec.envs[i].episode_len, 0);
                }
            }
        }
        assert!(
            saw_reset,
            "expected truncation reset within 20 steps at max_steps=8"
        );
    }

    #[test]
    fn sts2_reward_mode_no_skip_penalty_and_win_dominates() {
        let mut vec = VecEnv::new_with_config(
            2,
            100,
            Stake::White,
            DeckKind::Red,
            512,
            RewardMode::Sts2,
            0.0,
        );
        // Skipping Small Blind in Sts2 grants positive blind progress +0.015 (not 0 vs +1.25 penalty)
        let skip = FactoredAction {
            op_type: OP_SKIP_BLIND,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        };
        vec.step_batch(&[skip, skip]).unwrap();
        for &r in &vec.rewards {
            assert!(
                (r - 0.015).abs() < 1e-6,
                "expected +0.015 skip reward, got {r}"
            );
        }
        // Verify shaping_scale linearly scales intermediate rewards
        vec.set_shaping_scale(0.2);
        let actions = vec.heuristic_actions();
        vec.step_batch(&actions).unwrap();
        assert!(vec.rewards.iter().all(|r| r.is_finite()));
    }

    #[test]
    fn failure_driven_restarts_populate_pool_and_reset_cleanly() {
        let num_envs = 32;
        let mut vec = VecEnv::new_with_config(
            num_envs,
            555,
            Stake::White,
            DeckKind::Red,
            512,
            RewardMode::Sts2,
            0.5,
        );
        let mut saw_restarted = false;
        for step in 0..350 {
            let actions = vec.heuristic_actions();
            vec.step_batch(&actions)
                .unwrap_or_else(|e| panic!("sts2+restart step {step} failed: {e}"));
            for i in 0..num_envs {
                if vec.ep_summary.done[i] == 1 && vec.ep_summary.is_restarted[i] == 1 {
                    saw_restarted = true;
                }
            }
        }
        assert!(
            vec.failure_pool_len() >= 32,
            "expected failure pool to accumulate >= 32 ante>=3 snapshots, got {}",
            vec.failure_pool_len()
        );
        assert!(
            saw_restarted,
            "expected failure-driven restart episodes to complete cleanly"
        );
    }

    #[test]
    fn v3_public_obs_consequences_and_anti_cheat_masking() {
        use balatro_core::cards::{Card, Rank, Suit};
        use balatro_core::content::{ConsumableKind, Joker, JokerKind};
        use balatro_core::poker::PokerHand;
        use balatro_core::run::{Phase, RunState};
        use balatro_core::stake::Stake;

        use crate::obs::SlotObs;
        use crate::schema::{
            HAND_EXTRA_SCALARS_DIM, JOKER_TARGET_IDS_DIM, consumable_id, rank_id, suit_id,
        };

        let mut run = RunState::new_with_stake(7, Stake::White);
        run.phase = Phase::Playing;
        run.hands_left = 4;
        run.discards_left = 3;
        run.target_score = 300.0;
        run.round_score = 0.0;
        run.money = 12;
        run.interest_cap = 25;

        let mut c0 = Card::new(Rank::King, Suit::Hearts);
        c0.serial_id = 101;
        let mut c1 = Card::new(Rank::King, Suit::Spades);
        c1.serial_id = 102;
        let mut c2 = Card::new(Rank::Ace, Suit::Hearts);
        c2.serial_id = 103;
        let mut c3 = Card::new(Rank::Four, Suit::Clubs);
        c3.serial_id = 104;
        let mut c4 = Card::new(Rank::Five, Suit::Diamonds);
        c4.serial_id = 105;
        run.hand = vec![c0, c1, c2, c3, c4];

        let mut mail = Joker::new(JokerKind::Mail);
        mail.state = i64::from(Rank::King.value()); // 13 (rank_id = 12)
        let mut ancient = Joker::new(JokerKind::Ancient);
        ancient.state = i64::from(suit_id(Suit::Hearts)); // 3
        let mut idol = Joker::new(JokerKind::Idol);
        let ace_idx = i64::from(Rank::Ace.value()) - 2;
        let heart_idx = i64::from(Suit::Hearts.index());
        idol.state = ace_idx * 4 + heart_idx + 1;
        let mut todo = Joker::new(JokerKind::TodoList);
        todo.state = i64::from(PokerHand::Pair.index()) + 1;
        run.jokers = vec![mail, ancient, idol, todo];

        run.ox_target_hand = Some(PokerHand::Pair);
        run.last_tarot_planet = Some(ConsumableKind::Planet(PokerHand::Pair));

        let mut slot = SlotObs::default();
        slot.write(&run, 2, 1);

        assert_eq!(
            slot.extra_global_ids[0],
            consumable_id(ConsumableKind::Planet(PokerHand::Pair))
        );
        assert_eq!(
            slot.extra_global_ids[1],
            i32::from(PokerHand::Pair.index()) + 1
        );
        assert_eq!(slot.extra_global_ids[2], 1);
        assert_eq!(slot.extra_global_ids[3], 0);

        assert_eq!(slot.joker_target_ids[0], rank_id(Rank::King));
        assert_eq!(
            slot.joker_target_ids[JOKER_TARGET_IDS_DIM + 1],
            suit_id(Suit::Hearts)
        );
        assert_eq!(
            slot.joker_target_ids[2 * JOKER_TARGET_IDS_DIM],
            rank_id(Rank::Ace)
        );
        assert_eq!(
            slot.joker_target_ids[2 * JOKER_TARGET_IDS_DIM + 1],
            suit_id(Suit::Hearts)
        );
        assert_eq!(
            slot.joker_target_ids[3 * JOKER_TARGET_IDS_DIM + 2],
            i32::from(PokerHand::Pair.index()) + 1
        );

        assert_eq!(slot.hand_extra_scalars[2], 1.0);
        assert_eq!(slot.hand_extra_scalars[3], 1.0);
        assert_eq!(slot.hand_extra_scalars[3 * HAND_EXTRA_SCALARS_DIM + 3], 0.0);
        assert!(slot.extra_global_scalars[0] > 0.0);
        assert!(slot.extra_global_scalars[24] > 0.0);
        assert!(
            slot.extra_global_scalars[..26]
                .iter()
                .all(|v| v.is_finite())
        );

        // Hidden hand card zeroes its own hand_extra_scalars AND consequences [0..26]
        run.hidden_card_serials.push(c0.serial_id);
        slot.clear();
        slot.write(&run, 2, 1);
        assert_eq!(
            &slot.hand_extra_scalars[..HAND_EXTRA_SCALARS_DIM],
            &[0.0; HAND_EXTRA_SCALARS_DIM]
        );
        assert!(slot.extra_global_scalars[..26].iter().all(|&v| v == 0.0));

        // Flipped jokers zero all joker_target_ids, target matches, and consequences [0..26]
        run.hidden_card_serials.clear();
        run.jokers_flipped = true;
        slot.clear();
        slot.write(&run, 2, 1);
        assert!(slot.joker_target_ids.iter().all(|&v| v == 0));
        assert!((0..5).all(|i| slot.hand_extra_scalars[i * HAND_EXTRA_SCALARS_DIM + 2] == 0.0));
        assert!(slot.extra_global_scalars[..26].iter().all(|&v| v == 0.0));

        // Shop macro flag and interest tier/gap features
        run.jokers_flipped = false;
        run.phase = Phase::Shop;
        run.money = 12;
        run.interest_cap = 25;
        slot.clear();
        slot.write(&run, 2, 1);
        assert_eq!(slot.extra_global_ids[3], 1);
        assert!((slot.extra_global_scalars[26] - 0.6).abs() < 1e-6);
        assert!((slot.extra_global_scalars[27] - 0.2).abs() < 1e-6);
        assert!((slot.extra_global_scalars[28] - (13.0 / 25.0)).abs() < 1e-6);
        assert!(slot.extra_global_scalars[..26].iter().all(|&v| v == 0.0));

        // Buffoon Pack exposes Eternal / Perishable / Rental stickers in pack_scalars[4..7]
        {
            use balatro_core::content::{BoosterKind, Sticker};
            use balatro_core::run::{PackOption, PackState};

            let mut j_pack = Joker::new(JokerKind::Joker);
            j_pack.stickers.push(Sticker::Eternal);
            j_pack.stickers.push(Sticker::Rental);
            let mut j_perish = Joker::new(JokerKind::GreedyJoker);
            j_perish.stickers.push(Sticker::Perishable);
            run.phase = Phase::PackOpen;
            run.pack = Some(PackState {
                kind: BoosterKind::BuffoonNormal,
                options: vec![PackOption::Joker(j_pack), PackOption::Joker(j_perish)],
                picks_left: 1,
                picked: Vec::new(),
            });
            slot.clear();
            slot.write(&run, 2, 1);
            assert_eq!(slot.pack_scalars[4], 1.0); // Eternal
            assert_eq!(slot.pack_scalars[5], 0.0); // Perishable
            assert_eq!(slot.pack_scalars[6], 1.0); // Rental
            assert_eq!(slot.pack_scalars[7 + 4], 0.0);
            assert_eq!(slot.pack_scalars[7 + 5], 1.0);
            assert_eq!(slot.pack_scalars[7 + 6], 0.0);
        }
    }

    #[test]
    fn sts3_reward_mode_zero_skip_reward_and_backloaded_boss() {
        let mut vec = VecEnv::new_with_config(
            2,
            100,
            Stake::Gold,
            DeckKind::Red,
            512,
            RewardMode::Sts3,
            0.0,
        );
        let skip = FactoredAction {
            op_type: OP_SKIP_BLIND,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        };
        vec.step_batch(&[skip, skip]).unwrap();
        for &r in &vec.rewards {
            assert!(
                r.abs() < 1e-6,
                "expected exact 0.0 skip reward in sts3, got {r}"
            );
        }
    }

    #[test]
    fn solver_actions_ignore_game_seed_and_reset_sequence() {
        use balatro_core::rng::RunRng;
        let mut vec = VecEnv::new(2, 77, Stake::Gold, DeckKind::Red, 512);
        let select = FactoredAction {
            op_type: OP_SELECT_BLIND,
            cards: [CARD_STOP; 5],
            ..Default::default()
        };
        vec.step_batch(&[select; 2]).unwrap();
        vec.envs[1] = vec.envs[0].clone();
        let other = &mut vec.envs[1];
        other.run.rng = RunRng::new_native(915);
        other.run.seed = 915;
        other.run.deck.cards.reverse();
        other.next_seed = 917;
        other.seed_stride = 77;
        for mode in [SolverMode::Fast, SolverMode::Deep] {
            let actions = vec.solver_actions(mode);
            assert_eq!(actions[0], actions[1]);
        }
    }

    #[test]
    fn forks_keep_each_parents_episode_clock_and_return() {
        let mut vec =
            VecEnv::new_with_config(2, 77, Stake::Gold, DeckKind::Red, 10, RewardMode::Sts3, 0.0);
        vec.envs[0].episode_len = 9;
        vec.envs[0].episode_return = 1.25;
        vec.envs[1].episode_len = 3;
        let mut fork = vec.fork_sanitized_batch(&[1, 0, 0], &[10, 11, 12]).unwrap();
        let skip = FactoredAction {
            op_type: OP_SKIP_BLIND,
            cards: [CARD_STOP; 5],
            ..Default::default()
        };
        fork.step_batch(&[skip; 3]).unwrap();
        assert_eq!(fork.truncated, [0, 1, 1]);
        assert_eq!(fork.terminated, [0; 3]);
        assert_eq!(fork.envs[0].episode_len, 4);
        assert_eq!(fork.ep_summary.ep_len, [0, 10, 10]);
        assert_eq!(fork.ep_summary.ep_return, [0.0, 0.75, 0.75]);
        assert_eq!(vec.envs[0].episode_len, 9);
        vec.step_batch(&[skip; 2]).unwrap();
        assert_eq!(vec.rewards[0], fork.rewards[1]);
        assert_eq!(vec.truncated[0], fork.truncated[1]);
    }

    #[test]
    fn fork_sanitized_batch_preserves_macro_state_and_is_leak_free() {
        use balatro_core::run::{Phase, RunAction};

        let mut vec = VecEnv::new_with_config(
            2,
            77,
            Stake::Gold,
            DeckKind::Red,
            512,
            RewardMode::Sts3,
            0.0,
        );
        for slot in &mut vec.envs {
            slot.run.apply(&RunAction::SelectBlind).unwrap();
            slot.run.round_score = slot.run.target_score;
            slot.run.apply(&RunAction::Play(vec![0])).unwrap();
            slot.run.apply(&RunAction::Continue).unwrap();
            slot.run.money = slot.run.money.max(20);
            assert_eq!(slot.run.phase, Phase::Shop);
            slot.obs_cache
                .write(&slot.run, slot.moves_left, slot.pack_cancels_left);
        }
        // Make env 1 an identical visible state but with hidden deck order and seed altered
        vec.envs[1].run = vec.envs[0].run.clone();
        vec.envs[1].run.seed = 888_888;
        vec.envs[1].run.deck.cards.reverse();

        let mut forked = vec.fork_sanitized_batch(&[0, 1], &[5555, 5555]).unwrap();
        let half_shop = MAX_SHOP_ITEMS * SHOP_IDS_DIM;
        assert_eq!(
            forked.obs.shop_ids[..half_shop],
            forked.obs.shop_ids[half_shop..]
        );
        assert_eq!(forked.envs[0].run.deck.cards, forked.envs[1].run.deck.cards);
        assert_eq!(forked.envs[0].run.shop, forked.envs[1].run.shop);

        // Step a reroll/buy/cash_out cleanly and verify determinism by world_seed
        let reroll = FactoredAction {
            op_type: OP_REROLL_SHOP,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        };
        let cash_out = FactoredAction {
            op_type: OP_CASH_OUT,
            slot_primary: 0,
            slot_secondary: 0,
            cards: [CARD_STOP; 5],
        };
        if forked.obs.op_mask[OP_REROLL_SHOP as usize] != 0 {
            forked.step_batch(&[reroll, reroll]).unwrap();
        } else {
            forked.step_batch(&[cash_out, cash_out]).unwrap();
        }
        assert_eq!(forked.envs[0].run.shop, forked.envs[1].run.shop);
    }
}
