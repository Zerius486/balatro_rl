//! Standalone, strictly non-cheating Balatro in-round tactical solver.
//!
//! Operates strictly on publicly observable `RunState` information (no peeking at RNG,
//! draw-pile order, face-down hand cards, or face-down `Amber Acorn` Jokers).

pub mod discard;
pub mod joker_order;
pub mod play;
pub mod sandbox;

use balatro_core::content::{BossId, ConsumableKind, Edition, JokerKind, SpectralKind, Sticker};
use balatro_core::run::{Phase, RunAction, RunError, RunState};

use crate::discard::{evaluate_discard_candidates, find_safe_special_discard, should_discard};
use crate::joker_order::suggest_joker_move;
use crate::play::{evaluate_play_subset, generate_legal_play_subsets, select_best_play};
use crate::sandbox::{SandboxTemplate, derive_state_seed};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SolverMode {
    #[default]
    Fast,
    Deep,
}

impl SolverMode {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "fast" => Some(Self::Fast),
            "deep" => Some(Self::Deep),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Deep => "deep",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SolverConfig {
    pub mode: SolverMode,
    pub seed: u64,
    pub allow_joker_reorder: bool,
    pub max_joker_moves: usize,
    pub max_play_candidates: usize,
    pub play_stochastic_samples: usize,
    pub discard_candidates: usize,
    pub discard_rollouts: usize,
    pub discard_play_eval_top_k: usize,
}

impl SolverConfig {
    pub fn from_mode(mode: SolverMode, seed: u64) -> Self {
        match mode {
            SolverMode::Fast => Self {
                mode,
                seed,
                allow_joker_reorder: true,
                max_joker_moves: 2,
                max_play_candidates: 256,
                play_stochastic_samples: 4,
                discard_candidates: 14,
                discard_rollouts: 6,
                discard_play_eval_top_k: 7,
            },
            SolverMode::Deep => Self {
                mode,
                seed,
                allow_joker_reorder: true,
                max_joker_moves: 4,
                max_play_candidates: 256,
                play_stochastic_samples: 8,
                discard_candidates: 20,
                discard_rollouts: 10,
                discard_play_eval_top_k: 8,
            },
        }
    }
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self::from_mode(SolverMode::Fast, 0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecisionReason {
    LethalPlay,
    SafeFarmPlay,
    SafeSpecialDiscard,
    SearchDiscard,
    BestPlay,
    ReorderJokers,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SolverDecision {
    pub action: RunAction,
    pub reason: DecisionReason,
    pub expected_score: f64,
    pub win_prob: f64,
    pub econ_value: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacroHookReason {
    UsableConsumable,
    VerdantLeafSellRequired,
    LuchadorDisableBoss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundSolveStatus {
    WonBlind,
    WonRun,
    GameOver,
    MacroHook(MacroHookReason),
    NotPlaying,
    StepLimitReached,
}

#[derive(Debug, Clone)]
pub struct RoundSolveResult {
    pub status: RoundSolveStatus,
    pub steps_taken: usize,
    pub actions: Vec<SolverDecision>,
}

/// Returns a macro pause reason if human/macro intervention during `Phase::Playing` is available:
/// - Active `Verdant Leaf` boss with a non-Eternal Joker available to sell
/// - Active Boss Blind with a non-debuffed `Luchador` available to sell
/// - Usable consumable currently in the consumable tray (with legal target cards in hand)
pub fn has_macro_hook(run: &RunState) -> Option<MacroHookReason> {
    if run.phase != Phase::Playing {
        return None;
    }

    if run.boss_active()
        && run.boss == BossId::FinalLeaf
        && run
            .jokers
            .iter()
            .any(|j| !j.stickers.contains(&Sticker::Eternal))
    {
        return Some(MacroHookReason::VerdantLeafSellRequired);
    }

    if run.boss_active()
        && run
            .jokers
            .iter()
            .any(|j| !j.debuffed && j.kind == JokerKind::Luchador)
    {
        return Some(MacroHookReason::LuchadorDisableBoss);
    }

    let hand_n = run.hand.len();
    for (i, c) in run.consumables.iter().enumerate() {
        if !run.consumable_can_use_from_tray(i) {
            continue;
        }
        let bounds = RunState::consumable_target_range(c.kind).unwrap_or((0, 0));
        let is_aura = c.kind == ConsumableKind::Spectral(SpectralKind::Aura);
        let targets_ok = bounds.0 == 0
            || (hand_n >= bounds.0
                && (!is_aura || run.hand.iter().any(|card| card.edition == Edition::None)));
        if targets_ok {
            return Some(MacroHookReason::UsableConsumable);
        }
    }

    None
}

/// Computes the next strictly non-cheating tactical `RunAction` for `Phase::Playing`.
pub fn decide_next_action(run: &RunState, config: &SolverConfig) -> Option<SolverDecision> {
    if run.phase != Phase::Playing || run.hand.is_empty() || run.hands_left == 0 {
        return None;
    }

    let solver_seed = derive_state_seed(run, config.seed);
    let template = SandboxTemplate::new(run);
    let base_sandbox = template.instantiate(solver_seed);

    let play_cands = generate_legal_play_subsets(&base_sandbox, config.max_play_candidates);
    if play_cands.is_empty() {
        return None;
    }

    let mut evals = Vec::with_capacity(play_cands.len());
    for cand in &play_cands {
        evals.push(evaluate_play_subset(
            run,
            &template,
            &base_sandbox,
            cand,
            solver_seed,
            config.play_stochastic_samples,
        ));
    }

    // Representative highest-scoring play for Joker ordering evaluation.
    let best_raw_idx = evals
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.mean_score.total_cmp(&b.mean_score))
        .map(|(i, _)| i)?;

    if config.allow_joker_reorder
        && config.max_joker_moves > 0
        && let Some(move_action) =
            suggest_joker_move(run, &base_sandbox, &evals[best_raw_idx].indices)
    {
        return Some(SolverDecision {
            action: move_action,
            reason: DecisionReason::ReorderJokers,
            expected_score: evals[best_raw_idx].mean_score,
            win_prob: evals[best_raw_idx].p_win,
            econ_value: evals[best_raw_idx].econ_value,
        });
    }

    let (best_idx_opt, lethal_opt, is_farm) = select_best_play(run, &evals);
    let best_idx = best_idx_opt?;

    if let Some(lethal_idx) = lethal_opt {
        if let Some(sd) = find_safe_special_discard(run, &template, &evals[lethal_idx], solver_seed)
        {
            let conflicts_with_farm = is_farm
                && sd
                    .indices
                    .iter()
                    .any(|idx| evals[best_idx].indices.contains(idx));
            if !conflicts_with_farm && run.play_indices_valid(&sd.indices) {
                return Some(SolverDecision {
                    action: RunAction::Discard(sd.indices),
                    reason: DecisionReason::SafeSpecialDiscard,
                    expected_score: sd.mean_score,
                    win_prob: sd.p_lethal,
                    econ_value: sd.econ_delta,
                });
            }
        }

        let chosen = &evals[best_idx];
        return Some(SolverDecision {
            action: RunAction::Play(chosen.indices.clone()),
            reason: if is_farm {
                DecisionReason::SafeFarmPlay
            } else {
                DecisionReason::LethalPlay
            },
            expected_score: chosen.mean_score,
            win_prob: chosen.p_win,
            econ_value: chosen.econ_value,
        });
    }

    let best_play = &evals[best_idx];
    if run.discards_left > 0
        && let Some(best_disc) = evaluate_discard_candidates(
            run,
            &template,
            solver_seed,
            config.discard_candidates,
            config.discard_rollouts,
            config.discard_play_eval_top_k,
        )
        && should_discard(run, best_play, &best_disc)
        && run.play_indices_valid(&best_disc.indices)
    {
        return Some(SolverDecision {
            action: RunAction::Discard(best_disc.indices),
            reason: DecisionReason::SearchDiscard,
            expected_score: best_disc.mean_score,
            win_prob: best_disc.p_lethal,
            econ_value: best_disc.econ_delta,
        });
    }

    Some(SolverDecision {
        action: RunAction::Play(best_play.indices.clone()),
        reason: DecisionReason::BestPlay,
        expected_score: best_play.mean_score,
        win_prob: best_play.p_win,
        econ_value: best_play.econ_value,
    })
}

/// Solves a single blind from `Phase::Playing` until the blind finishes, loses, or hits a macro hook.
pub fn solve_round(
    run: &mut RunState,
    config: &SolverConfig,
    respect_macro_hooks: bool,
) -> Result<RoundSolveResult, RunError> {
    if run.phase != Phase::Playing {
        return Ok(RoundSolveResult {
            status: RoundSolveStatus::NotPlaying,
            steps_taken: 0,
            actions: Vec::new(),
        });
    }

    let mut actions = Vec::new();
    let mut joker_moves_left = config.max_joker_moves;
    let max_steps = 64_usize;

    for step in 0..max_steps {
        if run.phase != Phase::Playing {
            break;
        }
        if respect_macro_hooks && let Some(hook) = has_macro_hook(run) {
            return Ok(RoundSolveResult {
                status: RoundSolveStatus::MacroHook(hook),
                steps_taken: actions.len(),
                actions,
            });
        }

        let mut step_cfg = config.clone();
        step_cfg.max_joker_moves = joker_moves_left;
        step_cfg.seed = config.seed ^ (step as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);

        let Some(decision) = decide_next_action(run, &step_cfg) else {
            return Ok(RoundSolveResult {
                status: RoundSolveStatus::NotPlaying,
                steps_taken: actions.len(),
                actions,
            });
        };

        if matches!(decision.action, RunAction::MoveJoker { .. }) {
            joker_moves_left = joker_moves_left.saturating_sub(1);
        }

        run.apply(&decision.action)?;
        actions.push(decision);
    }

    let status = match run.phase {
        Phase::RoundEnd
        | Phase::CashOut
        | Phase::Shop
        | Phase::PackOpen
        | Phase::PackTarget
        | Phase::BlindSelect => RoundSolveStatus::WonBlind,
        Phase::Win => RoundSolveStatus::WonRun,
        Phase::GameOver => RoundSolveStatus::GameOver,
        Phase::Playing => RoundSolveStatus::StepLimitReached,
    };

    Ok(RoundSolveResult {
        status,
        steps_taken: actions.len(),
        actions,
    })
}
