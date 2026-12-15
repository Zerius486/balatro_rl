use std::time::Instant;

use balatro_core::content::DeckKind;
use balatro_core::stake::Stake;
use balatro_env::{FactoredAction, SolverMode, VecEnv};
use rayon::prelude::*;

#[derive(Debug, Clone, Copy)]
struct EpResult {
    won: bool,
    ante: i32,
    blinds_won: i32,
    blinds_attempted: i32,
}

#[derive(Debug, Clone, Copy)]
enum BenchPolicy {
    HeuristicMicro,
    Solver(SolverMode),
}

fn run_single_seed(seed: u64, policy: BenchPolicy) -> EpResult {
    let mut env = VecEnv::new(1, seed, Stake::White, DeckKind::Red, 1024);
    loop {
        let acts: Vec<FactoredAction> = match policy {
            BenchPolicy::HeuristicMicro => env.heuristic_actions(),
            BenchPolicy::Solver(mode) => env.solver_actions(mode),
        };
        env.step_batch(&acts).expect("legal step");
        if env.ep_summary.done[0] != 0 {
            let won = env.ep_summary.won[0] != 0;
            let blinds_won = env.ep_summary.blinds_won[0];
            return EpResult {
                won,
                ante: env.ep_summary.ante[0],
                blinds_won,
                blinds_attempted: blinds_won + i32::from(!won),
            };
        }
    }
}

fn summarize(name: &str, results: &[EpResult], wall_secs: f64) {
    let n = results.len() as f64;
    let wins = results.iter().filter(|r| r.won).count();
    let win_rate = wins as f64 * 100.0 / n;
    let mean_ante = results.iter().map(|r| r.ante as f64).sum::<f64>() / n;
    let mean_blinds = results.iter().map(|r| r.blinds_won as f64).sum::<f64>() / n;
    let total_blinds: i32 = results.iter().map(|r| r.blinds_attempted).sum();

    let mut antes: Vec<i32> = results.iter().map(|r| r.ante).collect();
    antes.sort_unstable();
    let p90_idx = ((results.len() as f64) * 0.9).floor() as usize;
    let p90_ante = antes[p90_idx.min(antes.len() - 1)];

    let wall_ms_per_blind = (wall_secs * 1000.0) / f64::from(total_blinds.max(1));
    println!(
        "{name:<34} seeds={:<3} win={win_rate:6.2}% ({wins:3}/{:<3}) mean_ante={mean_ante:.2} p90_ante={p90_ante} mean_blinds={mean_blinds:.2} wall={wall_secs:6.2}s wall_ms/blind={wall_ms_per_blind:.3}",
        results.len(),
        results.len(),
    );
}

fn bench_parallel(name: &str, num_seeds: u64, policy: BenchPolicy) {
    let t0 = Instant::now();
    let results: Vec<EpResult> = (0..num_seeds)
        .into_par_iter()
        .map(|s| run_single_seed(s, policy))
        .collect();
    let elapsed = t0.elapsed().as_secs_f64();
    summarize(name, &results, elapsed);
}

fn bench_single_thread_latency(name: &str, num_seeds: u64, policy: BenchPolicy) {
    let t0 = Instant::now();
    let results: Vec<EpResult> = (0..num_seeds).map(|s| run_single_seed(s, policy)).collect();
    let elapsed = t0.elapsed().as_secs_f64();
    summarize(name, &results, elapsed);
}

fn main() {
    println!("=== Single-Thread Latency Sample (16 seeds, White Stake Red Deck) ===");
    bench_single_thread_latency("serial heuristic_micro", 16, BenchPolicy::HeuristicMicro);
    bench_single_thread_latency(
        "serial solver_fast",
        16,
        BenchPolicy::Solver(SolverMode::Fast),
    );
    bench_single_thread_latency(
        "serial solver_deep",
        8,
        BenchPolicy::Solver(SolverMode::Deep),
    );

    println!("\n=== Parallel Benchmark (256 fixed seeds, White Stake Red Deck) ===");
    bench_parallel(
        "heuristic_macro + old_micro",
        256,
        BenchPolicy::HeuristicMicro,
    );
    bench_parallel(
        "heuristic_macro + solver_fast",
        256,
        BenchPolicy::Solver(SolverMode::Fast),
    );
    bench_parallel(
        "heuristic_macro + solver_deep",
        64,
        BenchPolicy::Solver(SolverMode::Deep),
    );
}
