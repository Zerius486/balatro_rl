//! Rayon-parallel vectorized Balatro environment wrapping `balatro_core::RunState`.

use std::collections::HashMap;

use balatro_core::content::{BossId, DeckKind};
use balatro_core::run::{BlindKind, Phase, RunAction, RunState};
use balatro_core::stake::Stake;
use balatro_solver::sandbox::SandboxTemplate;
use rayon::prelude::*;

use crate::heuristic::select_heuristic_action;
use crate::obs::{ObsBatch, SlotObs};
use crate::schema::{
    CARD_STOP, FactoredAction, MAX_HAND, MAX_JOKERS_OBS, OP_BUY_AND_USE_SHOP, OP_BUY_SHOP,
    OP_CASH_OUT, OP_CONFIRM_PACK_TARGET, OP_DISCARD, OP_MOVE_JOKER, OP_PICK_PACK, OP_PLAY,
    OP_REROLL_BOSS, OP_REROLL_SHOP, OP_SELECT_BLIND, OP_SELL_CONSUMABLE, OP_SELL_JOKER,
    OP_SKIP_BLIND, OP_SKIP_PACK, OP_USE_CONSUMABLE,
};

const SEED_MIX: u64 = 0x9E37_79B9_7F4A_7C15;
const MAX_FAILURE_POOL: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RewardMode {
    #[default]
    V1,
    Sts2,
    Sts3,
}

impl RewardMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "v1" => Some(Self::V1),
            "sts2" => Some(Self::Sts2),
            "sts3" => Some(Self::Sts3),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::Sts2 => "sts2",
            Self::Sts3 => "sts3",
        }
    }
}

fn splitmix64_next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(SEED_MIX);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[derive(Debug, Clone)]
pub struct EpSummary {
    pub done: Vec<u8>,
    pub won: Vec<u8>,
    pub ante: Vec<i32>,
    pub blinds_won: Vec<i32>,
    pub ep_return: Vec<f32>,
    pub ep_len: Vec<i32>,
    pub money: Vec<i32>,
    pub is_restarted: Vec<u8>,
}

impl EpSummary {
    pub fn new(num_envs: usize) -> Self {
        Self {
            done: vec![0; num_envs],
            won: vec![0; num_envs],
            ante: vec![0; num_envs],
            blinds_won: vec![0; num_envs],
            ep_return: vec![0.0; num_envs],
            ep_len: vec![0; num_envs],
            money: vec![0; num_envs],
            is_restarted: vec![0; num_envs],
        }
    }

    pub fn clear(&mut self) {
        self.done.fill(0);
        self.won.fill(0);
        self.ante.fill(0);
        self.blinds_won.fill(0);
        self.ep_return.fill(0.0);
        self.ep_len.fill(0);
        self.money.fill(0);
        self.is_restarted.fill(0);
    }
}

#[derive(Debug, Clone)]
pub struct EnvSlot {
    pub run: RunState,
    pub obs_cache: Box<SlotObs>,
    lookahead: bool,
    pub episode_return: f32,
    pub episode_len: u32,
    pub moves_left: u8,
    pub pack_cancels_left: u8,
    pub next_seed: u64,
    pub seed_stride: u64,
    pub is_restarted: bool,
    pub checkpoint_snapshot: Option<RunState>,
}

// decide_next_action mixes this independent salt with the public state hash.
const SOLVER_SEED: u64 = 0x534F_4C56_4552_0001;

impl EnvSlot {
    fn refresh_obs(&mut self) {
        self.obs_cache.write_with_lookahead(
            &self.run,
            self.moves_left,
            self.pack_cancels_left,
            self.lookahead,
        );
    }

    fn new(seed: u64, seed_stride: u64, stake: Stake, deck: DeckKind, lookahead: bool) -> Self {
        let mut run = RunState::new_with_deck(seed, stake, deck);
        advance_deterministic(&mut run);
        let mut slot = Self {
            run,
            obs_cache: Box::new(SlotObs::default()),
            lookahead,
            episode_return: 0.0,
            episode_len: 0,
            moves_left: 2,
            pack_cancels_left: 2,
            next_seed: seed.wrapping_add(seed_stride),
            seed_stride,
            is_restarted: false,
            checkpoint_snapshot: None,
        };
        slot.refresh_obs();
        slot
    }

    fn reset_with_seed(&mut self, seed: u64, stake: Stake, deck: DeckKind) {
        self.run = RunState::new_with_deck(seed, stake, deck);
        advance_deterministic(&mut self.run);
        self.episode_return = 0.0;
        self.episode_len = 0;
        self.moves_left = 2;
        self.pack_cancels_left = 2;
        self.next_seed = seed.wrapping_add(self.seed_stride);
        self.is_restarted = false;
        self.checkpoint_snapshot = None;
        self.refresh_obs();
    }

    fn reset_from_snapshot(&mut self, mut snap: RunState) {
        advance_deterministic(&mut snap);
        self.run = snap;
        self.episode_return = 0.0;
        self.episode_len = 0;
        self.moves_left = 2;
        self.pack_cancels_left = 2;
        self.is_restarted = true;
        self.checkpoint_snapshot = None;
        self.refresh_obs();
    }
}

fn advance_deterministic(run: &mut RunState) {
    loop {
        match run.phase {
            Phase::RoundEnd => {
                if run.continue_run().is_err() {
                    break;
                }
            }
            Phase::CashOut => {
                if run.cash_out().is_err() {
                    break;
                }
            }
            Phase::Playing => {
                if run.hand.is_empty() {
                    run.phase = Phase::GameOver;
                    break;
                }
                if run.boss_active()
                    && run.boss == BossId::FinalBell
                    && let Some(serial) = run.forced_card_serial
                    && let Some(idx) = run.hand.iter().position(|c| c.serial_id == serial)
                    && idx >= MAX_HAND
                {
                    let _ = run.move_hand_card(idx, 0);
                }
                break;
            }
            _ => break,
        }
    }
}

fn extract_card_indices(cards: &[i32; 5]) -> Vec<usize> {
    let mut out = Vec::with_capacity(5);
    for &c in cards {
        if c == CARD_STOP || c < 0 {
            break;
        }
        out.push(c as usize);
    }
    out
}

fn to_run_action(action: &FactoredAction) -> Result<RunAction, String> {
    match action.op_type {
        OP_SELECT_BLIND => Ok(RunAction::SelectBlind),
        OP_SKIP_BLIND => Ok(RunAction::SkipBlind),
        OP_REROLL_BOSS => Ok(RunAction::RerollBoss),
        OP_PLAY => Ok(RunAction::Play(extract_card_indices(&action.cards))),
        OP_DISCARD => Ok(RunAction::Discard(extract_card_indices(&action.cards))),
        OP_BUY_SHOP => Ok(RunAction::Buy(action.slot_primary as usize)),
        OP_BUY_AND_USE_SHOP => Ok(RunAction::BuyAndUse {
            index: action.slot_primary as usize,
            targets: Vec::new(),
        }),
        OP_SELL_JOKER => Ok(RunAction::SellJoker(action.slot_primary as usize)),
        OP_SELL_CONSUMABLE => Ok(RunAction::SellConsumable(action.slot_primary as usize)),
        OP_MOVE_JOKER => Ok(RunAction::MoveJoker {
            from: action.slot_primary as usize,
            to: action.slot_secondary as usize,
        }),
        OP_USE_CONSUMABLE => Ok(RunAction::UseConsumable {
            index: action.slot_primary as usize,
            targets: extract_card_indices(&action.cards),
        }),
        OP_REROLL_SHOP => Ok(RunAction::Reroll),
        OP_CASH_OUT => Ok(RunAction::CashOut),
        OP_PICK_PACK => Ok(RunAction::OpenPack(action.slot_primary as usize)),
        OP_SKIP_PACK => Ok(RunAction::SkipPack),
        OP_CONFIRM_PACK_TARGET => Ok(RunAction::UseConsumable {
            index: 0,
            targets: extract_card_indices(&action.cards),
        }),
        other => Err(format!("unknown op_type {other}")),
    }
}

struct CompletedEpisode {
    won: u8,
    ante: i32,
    blinds_won: i32,
    ep_return: f32,
    ep_len: i32,
    money: i32,
    is_restarted: u8,
}

struct StepOutcome {
    reward: f32,
    terminated: u8,
    truncated: u8,
    needs_reset: bool,
    ep: Option<CompletedEpisode>,
    failed_snapshot: Option<RunState>,
}

#[derive(Debug, Clone)]
pub struct VecEnv {
    pub num_envs: usize,
    pub stake: Stake,
    pub deck: DeckKind,
    pub max_steps: u32,
    pub base_seed: u64,
    pub reward_mode: RewardMode,
    pub shaping_scale: f32,
    pub failure_restart_prob: f32,
    pub envs: Vec<EnvSlot>,
    pub obs: ObsBatch,
    pub rewards: Vec<f32>,
    pub terminated: Vec<u8>,
    pub truncated: Vec<u8>,
    pub ep_summary: EpSummary,
    failure_pool: Vec<RunState>,
    failure_cursor: usize,
    restart_rng: u64,
}

impl VecEnv {
    pub fn new(num_envs: usize, seed: u64, stake: Stake, deck: DeckKind, max_steps: u32) -> Self {
        Self::new_with_config(num_envs, seed, stake, deck, max_steps, RewardMode::V1, 0.0)
    }

    pub fn new_with_config(
        num_envs: usize,
        seed: u64,
        stake: Stake,
        deck: DeckKind,
        max_steps: u32,
        reward_mode: RewardMode,
        failure_restart_prob: f32,
    ) -> Self {
        Self::new_with_lookahead(
            num_envs,
            seed,
            stake,
            deck,
            max_steps,
            reward_mode,
            failure_restart_prob,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_lookahead(
        num_envs: usize,
        seed: u64,
        stake: Stake,
        deck: DeckKind,
        max_steps: u32,
        reward_mode: RewardMode,
        failure_restart_prob: f32,
        lookahead: bool,
    ) -> Self {
        assert!(num_envs > 0, "num_envs must be positive");
        let stride = num_envs as u64;
        let envs: Vec<EnvSlot> = (0..num_envs)
            .into_par_iter()
            .map(|i| {
                let s = seed
                    .wrapping_add((i as u64).wrapping_mul(SEED_MIX))
                    .wrapping_add(i as u64);
                EnvSlot::new(s, stride, stake, deck, lookahead)
            })
            .collect();
        let mut obs = ObsBatch::new(num_envs);
        for (i, slot) in envs.iter().enumerate() {
            obs.write_slot(i, &slot.obs_cache);
        }
        Self {
            num_envs,
            stake,
            deck,
            max_steps,
            base_seed: seed,
            reward_mode,
            shaping_scale: 1.0,
            failure_restart_prob: failure_restart_prob.clamp(0.0, 1.0),
            envs,
            obs,
            rewards: vec![0.0; num_envs],
            terminated: vec![0; num_envs],
            truncated: vec![0; num_envs],
            ep_summary: EpSummary::new(num_envs),
            failure_pool: Vec::with_capacity(MAX_FAILURE_POOL),
            failure_cursor: 0,
            restart_rng: seed ^ 0xA5A5_5A5A_1234_5678,
        }
    }

    pub fn set_shaping_scale(&mut self, scale: f32) {
        self.shaping_scale = scale.max(0.0);
    }

    pub fn failure_pool_len(&self) -> usize {
        self.failure_pool.len()
    }

    /// Clones selected root environments into a strictly non-cheating determinized `VecEnv`
    /// batch for parallel macro `ExIt` search rollouts. The caller controls
    /// search depth separately from the inherited episode time limit.
    pub fn fork_sanitized_batch(
        &self,
        root_env_indices: &[usize],
        world_seeds: &[u64],
    ) -> Result<Self, String> {
        if root_env_indices.is_empty() {
            return Err("root_env_indices must not be empty".to_string());
        }
        if root_env_indices.len() != world_seeds.len() {
            return Err(format!(
                "root_env_indices length {} != world_seeds length {}",
                root_env_indices.len(),
                world_seeds.len()
            ));
        }

        let mut templates: HashMap<usize, SandboxTemplate> = HashMap::new();
        for &idx in root_env_indices {
            if idx >= self.num_envs {
                return Err(format!(
                    "root_env_idx {idx} out of bounds (num_envs={})",
                    self.num_envs
                ));
            }
            templates
                .entry(idx)
                .or_insert_with(|| SandboxTemplate::new_macro(&self.envs[idx].run));
        }

        let n = root_env_indices.len();
        let envs: Vec<EnvSlot> = root_env_indices
            .par_iter()
            .zip(world_seeds.par_iter())
            .map(|(&root_idx, &world_seed)| {
                let parent = &self.envs[root_idx];
                let tmpl = &templates[&root_idx];
                let mut slot = EnvSlot {
                    run: tmpl.instantiate(world_seed),
                    obs_cache: Box::new(SlotObs::default()),
                    lookahead: parent.lookahead,
                    episode_return: parent.episode_return,
                    episode_len: parent.episode_len,
                    moves_left: parent.moves_left,
                    pack_cancels_left: parent.pack_cancels_left,
                    next_seed: world_seed.wrapping_add(SEED_MIX),
                    seed_stride: SEED_MIX,
                    is_restarted: true,
                    checkpoint_snapshot: None,
                };
                slot.refresh_obs();
                slot
            })
            .collect();

        let mut obs = ObsBatch::new(n);
        for (i, slot) in envs.iter().enumerate() {
            obs.write_slot(i, &slot.obs_cache);
        }

        Ok(Self {
            num_envs: n,
            stake: self.stake,
            deck: self.deck,
            max_steps: self.max_steps,
            base_seed: 0,
            reward_mode: self.reward_mode,
            shaping_scale: self.shaping_scale,
            failure_restart_prob: 0.0,
            envs,
            obs,
            rewards: vec![0.0; n],
            terminated: vec![0; n],
            truncated: vec![0; n],
            ep_summary: EpSummary::new(n),
            failure_pool: Vec::new(),
            failure_cursor: 0,
            restart_rng: 0xA5A5_5A5A_1234_5678,
        })
    }

    pub fn reset(&mut self, seeds: Option<&[u64]>) -> Result<(), String> {
        if let Some(s) = seeds
            && s.len() != self.num_envs
        {
            return Err(format!("expected {} seeds, got {}", self.num_envs, s.len()));
        }
        let stake = self.stake;
        let deck = self.deck;
        let base_seed = self.base_seed;
        self.envs.par_iter_mut().enumerate().for_each(|(i, slot)| {
            let s = match seeds {
                Some(arr) => arr[i],
                None => base_seed
                    .wrapping_add((i as u64).wrapping_mul(SEED_MIX))
                    .wrapping_add(i as u64),
            };
            slot.reset_with_seed(s, stake, deck);
        });
        for (i, slot) in self.envs.iter().enumerate() {
            self.obs.write_slot(i, &slot.obs_cache);
        }
        self.rewards.fill(0.0);
        self.terminated.fill(0);
        self.truncated.fill(0);
        self.ep_summary.clear();
        self.failure_pool.clear();
        self.failure_cursor = 0;
        Ok(())
    }

    pub fn step_batch(&mut self, actions: &[FactoredAction]) -> Result<(), String> {
        if actions.len() != self.num_envs {
            return Err(format!(
                "expected {} actions, got {}",
                self.num_envs,
                actions.len()
            ));
        }

        let stake = self.stake;
        let deck = self.deck;
        let max_steps = self.max_steps;
        let reward_mode = self.reward_mode;
        let shaping_scale = self.shaping_scale;

        let step_results: Vec<Result<StepOutcome, String>> = self
            .envs
            .par_iter_mut()
            .zip(actions.par_iter())
            .enumerate()
            .map(|(env_idx, (slot, action))| {
                let prev_phase = slot.run.phase;
                let prev_ante = slot.run.ante;
                let prev_blind = slot.run.blind;
                let prev_score = slot.run.round_score;
                let prev_target = slot.run.target_score;
                let prev_blinds_won = slot.run.stats.blinds_won;
                let prev_skips = slot.run.stats.skips;

                if action.op_type == OP_MOVE_JOKER {
                    if slot.moves_left == 0 {
                        return Err(format!(
                            "env {env_idx} phase {:?}: MOVE_JOKER with moves_left == 0",
                            prev_phase
                        ));
                    }
                    slot.moves_left -= 1;
                }
                if action.op_type == OP_SKIP_PACK && prev_phase == Phase::PackTarget {
                    slot.pack_cancels_left = slot.pack_cancels_left.saturating_sub(1);
                }

                let run_action = to_run_action(action)
                    .map_err(|e| format!("env {env_idx} phase {:?}: {e}", prev_phase))?;
                slot.run.apply(&run_action).map_err(|e| {
                    format!(
                        "env {env_idx} phase {:?} op {:?} failed: {e}",
                        prev_phase, run_action
                    )
                })?;

                advance_deterministic(&mut slot.run);

                if !slot.is_restarted
                    && slot.run.ante >= 2
                    && ((slot.run.phase == Phase::Shop && prev_phase != Phase::Shop)
                        || (slot.run.phase == Phase::BlindSelect
                            && slot.run.blind == BlindKind::Small
                            && slot.checkpoint_snapshot.is_none()))
                {
                    slot.checkpoint_snapshot = Some(slot.run.clone());
                }

                let leaving_pack = !matches!(slot.run.phase, Phase::PackOpen | Phase::PackTarget);
                if leaving_pack {
                    slot.pack_cancels_left = 2;
                }
                let pack_toggle = (prev_phase == Phase::PackOpen
                    && slot.run.phase == Phase::PackTarget)
                    || (prev_phase == Phase::PackTarget && slot.run.phase == Phase::PackOpen);
                if (slot.run.phase != prev_phase && !pack_toggle) || action.op_type == OP_SKIP_BLIND
                {
                    slot.moves_left = 2;
                }

                slot.episode_len += 1;

                let won = slot.run.phase == Phase::Win;
                let lost = slot.run.phase == Phase::GameOver;
                let term = won || lost;
                let trunc = !term && slot.episode_len >= max_steps;

                let mut r = 0.0_f32;
                match reward_mode {
                    RewardMode::V1 => {
                        if action.op_type == OP_MOVE_JOKER {
                            r -= 0.002;
                        }
                        if slot.run.stats.blinds_won > prev_blinds_won {
                            if prev_phase == Phase::Playing && prev_target > 0.0 {
                                let p0 = (prev_score / prev_target).clamp(0.0, 1.0);
                                r += 0.25 * (1.0 - p0) as f32;
                            }
                            r += match prev_blind {
                                BlindKind::Small => 1.0,
                                BlindKind::Big => 1.5,
                                BlindKind::Boss => 2.5,
                            };
                        } else if prev_phase == Phase::Playing
                            && prev_target > 0.0
                            && slot.run.target_score > 0.0
                        {
                            let p0 = (prev_score / prev_target).clamp(0.0, 1.0);
                            let p1 = (slot.run.round_score / slot.run.target_score).clamp(0.0, 1.0);
                            r += 0.25 * (p1 - p0).max(0.0) as f32;
                        }

                        if won {
                            r += 20.0;
                        } else if lost || trunc {
                            r -= 5.0;
                        }
                    }
                    RewardMode::Sts2 => {
                        if action.op_type == OP_MOVE_JOKER {
                            r -= 0.003;
                        }
                        if prev_phase == Phase::Playing && prev_target > 0.0 {
                            let p0 = (prev_score / prev_target).clamp(0.0, 1.0);
                            if slot.run.stats.blinds_won > prev_blinds_won {
                                r += 0.02 * shaping_scale * (1.0 - p0) as f32;
                            } else if slot.run.target_score > 0.0 {
                                let p1 =
                                    (slot.run.round_score / slot.run.target_score).clamp(0.0, 1.0);
                                r += 0.02 * shaping_scale * (p1 - p0).max(0.0) as f32;
                            }
                        }

                        if prev_blind != BlindKind::Boss
                            && (slot.run.stats.blinds_won > prev_blinds_won
                                || slot.run.stats.skips > prev_skips)
                        {
                            r += 0.015 * shaping_scale;
                        }

                        if prev_blind == BlindKind::Boss
                            && slot.run.stats.blinds_won > prev_blinds_won
                            && !won
                        {
                            let ante_bonus = match prev_ante {
                                1 => 0.03,
                                2 => 0.05,
                                3 => 0.08,
                                4 => 0.12,
                                5 => 0.18,
                                6 => 0.26,
                                7 => 0.38,
                                _ => 0.0,
                            };
                            r += shaping_scale * ante_bonus;
                        }

                        if won {
                            r += 3.0;
                        } else if lost {
                            r -= 0.3;
                        } else if trunc {
                            r -= 0.5;
                        }
                    }
                    RewardMode::Sts3 => {
                        if action.op_type == OP_MOVE_JOKER {
                            r -= 0.003;
                        }
                        if prev_phase == Phase::Playing && prev_target > 0.0 {
                            let p0 = (prev_score / prev_target).clamp(0.0, 1.0);
                            if slot.run.stats.blinds_won > prev_blinds_won {
                                r += 0.01 * shaping_scale * (1.0 - p0) as f32;
                            } else if slot.run.target_score > 0.0 {
                                let p1 =
                                    (slot.run.round_score / slot.run.target_score).clamp(0.0, 1.0);
                                r += 0.01 * shaping_scale * (p1 - p0).max(0.0) as f32;
                            }
                        }

                        if prev_blind == BlindKind::Boss
                            && slot.run.stats.blinds_won > prev_blinds_won
                            && !won
                        {
                            let ante_bonus = match prev_ante {
                                1 => 0.02,
                                2 => 0.04,
                                3 => 0.07,
                                4 => 0.11,
                                5 => 0.18,
                                6 => 0.28,
                                7 => 0.42,
                                _ => 0.0,
                            };
                            r += shaping_scale * ante_bonus;
                        }

                        if won {
                            r += 4.0;
                        } else if lost {
                            r -= 0.3;
                        } else if trunc {
                            r -= 0.5;
                        }
                    }
                }

                slot.episode_return += r;

                let mut ep_out = None;
                let mut failed_snapshot = None;
                let needs_reset = term || trunc;
                if needs_reset {
                    let ante_out = if won {
                        slot.run.ante.saturating_sub(1) as i32
                    } else {
                        slot.run.ante as i32
                    };
                    ep_out = Some(CompletedEpisode {
                        won: u8::from(won),
                        ante: ante_out,
                        blinds_won: slot.run.stats.blinds_won as i32,
                        ep_return: slot.episode_return,
                        ep_len: slot.episode_len as i32,
                        money: slot.run.money,
                        is_restarted: u8::from(slot.is_restarted),
                    });
                    if lost && !slot.is_restarted && slot.run.ante >= 3 {
                        failed_snapshot = slot.checkpoint_snapshot.take();
                    }
                } else {
                    slot.refresh_obs();
                }

                Ok(StepOutcome {
                    reward: r,
                    terminated: u8::from(term),
                    truncated: u8::from(trunc),
                    needs_reset,
                    ep: ep_out,
                    failed_snapshot,
                })
            })
            .collect();

        self.ep_summary.clear();
        for (i, res) in step_results.into_iter().enumerate() {
            let out = res?;
            self.rewards[i] = out.reward;
            self.terminated[i] = out.terminated;
            self.truncated[i] = out.truncated;
            if let Some(snap) = out.failed_snapshot {
                if self.failure_pool.len() < MAX_FAILURE_POOL {
                    self.failure_pool.push(snap);
                } else {
                    self.failure_pool[self.failure_cursor] = snap;
                    self.failure_cursor = (self.failure_cursor + 1) % MAX_FAILURE_POOL;
                }
            }
            if let Some(ep) = out.ep {
                self.ep_summary.done[i] = 1;
                self.ep_summary.won[i] = ep.won;
                self.ep_summary.ante[i] = ep.ante;
                self.ep_summary.blinds_won[i] = ep.blinds_won;
                self.ep_summary.ep_return[i] = ep.ep_return;
                self.ep_summary.ep_len[i] = ep.ep_len;
                self.ep_summary.money[i] = ep.money;
                self.ep_summary.is_restarted[i] = ep.is_restarted;
            }
            if out.needs_reset {
                let use_restart = self.failure_restart_prob > 0.0
                    && self.failure_pool.len() >= 32
                    && ((splitmix64_next(&mut self.restart_rng) as f64) / (u64::MAX as f64))
                        < f64::from(self.failure_restart_prob);
                if use_restart {
                    let pool_idx =
                        (splitmix64_next(&mut self.restart_rng) as usize) % self.failure_pool.len();
                    let snap = self.failure_pool[pool_idx].clone();
                    self.envs[i].reset_from_snapshot(snap);
                } else {
                    let seed = self.envs[i].next_seed;
                    self.envs[i].reset_with_seed(seed, stake, deck);
                }
            }
            self.obs.write_slot(i, &self.envs[i].obs_cache);
        }

        Ok(())
    }

    pub fn heuristic_actions(&self) -> Vec<FactoredAction> {
        self.envs
            .par_iter()
            .map(|slot| {
                select_heuristic_action(
                    &slot.run,
                    &slot.obs_cache,
                    slot.moves_left,
                    slot.pack_cancels_left,
                )
            })
            .collect()
    }

    pub fn solver_actions(&self, mode: balatro_solver::SolverMode) -> Vec<FactoredAction> {
        self.envs
            .par_iter()
            .map(|slot| {
                if slot.run.phase == Phase::Playing && slot.run.hand.len() <= MAX_HAND {
                    let mut cfg = balatro_solver::SolverConfig::from_mode(mode, SOLVER_SEED);
                    cfg.max_joker_moves = usize::from(slot.moves_left);
                    if let Some(decision) = balatro_solver::decide_next_action(&slot.run, &cfg) {
                        match &decision.action {
                            RunAction::MoveJoker { from, to }
                                if *from < MAX_JOKERS_OBS
                                    && *to < MAX_JOKERS_OBS
                                    && *from != *to
                                    && slot.obs_cache.op_mask[OP_MOVE_JOKER as usize] != 0
                                    && slot.obs_cache.joker_move_src_mask[*from] != 0
                                    && slot.obs_cache.joker_move_dst_mask[*to] != 0 =>
                            {
                                return FactoredAction {
                                    op_type: OP_MOVE_JOKER,
                                    slot_primary: *from as i32,
                                    slot_secondary: *to as i32,
                                    cards: [CARD_STOP; 5],
                                };
                            }
                            RunAction::Play(idx)
                                if !idx.is_empty()
                                    && idx.len() <= 5
                                    && slot.obs_cache.op_mask[OP_PLAY as usize] != 0 =>
                            {
                                let mut cards = [CARD_STOP; 5];
                                for (s, &c) in idx.iter().enumerate() {
                                    cards[s] = c as i32;
                                }
                                return FactoredAction {
                                    op_type: OP_PLAY,
                                    slot_primary: 0,
                                    slot_secondary: 0,
                                    cards,
                                };
                            }
                            RunAction::Discard(idx)
                                if !idx.is_empty()
                                    && idx.len() <= 5
                                    && slot.obs_cache.op_mask[OP_DISCARD as usize] != 0 =>
                            {
                                let mut cards = [CARD_STOP; 5];
                                for (s, &c) in idx.iter().enumerate() {
                                    cards[s] = c as i32;
                                }
                                return FactoredAction {
                                    op_type: OP_DISCARD,
                                    slot_primary: 0,
                                    slot_secondary: 0,
                                    cards,
                                };
                            }
                            _ => {}
                        }
                    }
                }
                select_heuristic_action(
                    &slot.run,
                    &slot.obs_cache,
                    slot.moves_left,
                    slot.pack_cancels_left,
                )
            })
            .collect()
    }
}
