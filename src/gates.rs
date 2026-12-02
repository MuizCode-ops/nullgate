use crate::data::Candle;
use crate::engine::{
    buy_and_hold_benchmark, evaluate_positions, objective_score, run_backtest, BacktestConfig,
    BacktestMetrics,
};
use crate::strategy::{generate_positions, sweep_grid, StrategyKind, StrategyParams};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::SeedableRng;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gate1Result {
    pub passed: bool,
    pub best_params: StrategyParams,
    pub best_metrics: BacktestMetrics,
    pub grid_size: usize,
    pub plateau_ratio: f64,
    pub reason: String,
    pub sweep: Vec<BacktestMetrics>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gate2Result {
    pub passed: bool,
    pub permutations: usize,
    pub real_sharpe: f64,
    pub beaten_count: usize,
    pub p_value: f64,
    pub permuted_sharpes: Vec<f64>,
    pub elapsed_ms: u128,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gate3Result {
    pub passed: bool,
    pub oos_bars: usize,
    pub folds: usize,
    pub oos_metrics: BacktestMetrics,
    pub oos_equity: Vec<f64>,
    pub oos_buy_hold_return_pct: f64,
    pub oos_buy_hold_equity: Vec<f64>,
    pub oos_timestamps_ms: Vec<i64>,
    pub oos_candles: Vec<Candle>,
    pub oos_positions: Vec<i8>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Gate4Result {
    pub passed: bool,
    pub permutations: usize,
    pub real_wf_sharpe: f64,
    pub beaten_count: usize,
    pub p_value: f64,
    pub threshold_p: f64,
    pub permuted_sharpes: Vec<f64>,
    pub elapsed_ms: u128,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub symbol: String,
    pub interval: String,
    pub strategy: String,
    pub total_bars: usize,
    pub overall_passed: bool,
    pub verdict: String,
    pub gate1: Gate1Result,
    pub gate2: Gate2Result,
    pub gate3: Gate3Result,
    pub gate4: Gate4Result,
    pub total_elapsed_ms: u128,
}

#[derive(Debug, Clone, Copy)]
pub struct ValidationConfig {
    pub backtest: BacktestConfig,
    pub in_sample_perms: usize,
    pub wf_perms: usize,
    pub wf_step_bars: usize,
    pub seed: u64,
}

/// Timothy Masters bar permutation: shuffles inter-bar gaps and intrabar OHLC log-ratios
/// independently from `start_idx..candles.len()`, preserving return distribution & start/end
/// price while destroying all temporal structure.
pub fn permute_candles(candles: &[Candle], start_idx: usize, rng: &mut StdRng) -> Vec<Candle> {
    let n = candles.len();
    if n <= start_idx + 2 {
        return candles.to_vec();
    }

    let mut out = Vec::with_capacity(n);
    out.extend_from_slice(&candles[..start_idx]);

    let count = n - start_idx;
    let mut gaps = Vec::with_capacity(count);
    let mut intrabars = Vec::with_capacity(count);

    for t in start_idx..n {
        let prev_close = candles[t - 1].close.max(1e-12);
        let o = candles[t].open.max(1e-12);
        let h = candles[t].high.max(o);
        let l = candles[t].low.min(o).max(1e-12);
        let c = candles[t].close.max(1e-12);

        gaps.push((o / prev_close).ln());
        intrabars.push(((h / o).ln(), (l / o).ln(), (c / o).ln(), candles[t].volume));
    }

    gaps.shuffle(rng);
    intrabars.shuffle(rng);

    let mut prev_close = candles[start_idx - 1].close;
    for i in 0..count {
        let orig = candles[start_idx + i];
        let open = (prev_close * gaps[i].exp()).max(1e-8);
        let (rh, rl, rc, vol) = intrabars[i];
        let close = (open * rc.exp()).max(1e-8);
        let high = (open * rh.exp()).max(open).max(close);
        let low = (open * rl.exp()).min(open).min(close).max(1e-8);

        out.push(Candle {
            timestamp_ms: orig.timestamp_ms,
            open,
            high,
            low,
            close,
            volume: vol,
        });
        prev_close = close;
    }

    out
}

fn optimize_grid(
    candles: &[Candle],
    grid: &[StrategyParams],
    cfg: BacktestConfig,
) -> (StrategyParams, BacktestMetrics, Vec<BacktestMetrics>) {
    let mut results: Vec<BacktestMetrics> = grid
        .iter()
        .map(|&p| run_backtest(candles, p, cfg, false).0)
        .collect();

    results.sort_by(|a, b| {
        objective_score(b)
            .partial_cmp(&objective_score(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let best = results[0].clone();
    (best.params, best, results)
}

fn best_grid_sharpe(candles: &[Candle], grid: &[StrategyParams], cfg: BacktestConfig) -> f64 {
    grid.iter()
        .map(|&p| objective_score(&run_backtest(candles, p, cfg, false).0))
        .fold(f64::NEG_INFINITY, f64::max)
}

/// Runs rolling walk-forward: trains on trailing `train_bars`, trades next `step_bars` out-of-sample.
fn run_walk_forward(
    candles: &[Candle],
    grid: &[StrategyParams],
    train_bars: usize,
    step_bars: usize,
    cfg: BacktestConfig,
    record_equity: bool,
) -> (BacktestMetrics, Vec<f64>, Vec<i8>, usize) {
    let n = candles.len();
    let step = step_bars.max(10);
    let mut oos_positions = vec![0i8; n];
    let mut folds = 0usize;
    let mut last_params = grid[0];

    let mut fold_start = train_bars;
    while fold_start < n - 1 {
        let train_start = fold_start.saturating_sub(train_bars);
        let train_slice = &candles[train_start..fold_start];
        let (best_params, _, _) = optimize_grid(train_slice, grid, cfg);
        last_params = best_params;

        let fold_end = (fold_start + step).min(n);
        let warmup = 180.min(fold_start);
        let eval_slice = &candles[(fold_start - warmup)..fold_end];
        let slice_pos = generate_positions(eval_slice, best_params);
        for i in fold_start..fold_end {
            oos_positions[i] = slice_pos[i - (fold_start - warmup)];
        }

        folds += 1;
        fold_start = fold_end;
    }

    let oos_pos_slice = oos_positions[train_bars..].to_vec();
    let (metrics, eq) = evaluate_positions(
        &candles[train_bars..],
        &oos_pos_slice,
        last_params,
        cfg,
        record_equity,
    );
    (metrics, eq, oos_pos_slice, folds)
}

pub fn run_four_gates(
    symbol: &str,
    interval: &str,
    kind: StrategyKind,
    candles: &[Candle],
    vcfg: ValidationConfig,
) -> ValidationReport {
    let started = Instant::now();
    let grid = sweep_grid(kind);
    let n = candles.len();
    let train_bars = ((n as f64) * 0.60).round() as usize;
    let train_bars = train_bars.clamp(120, n.saturating_sub(30));
    let in_sample = &candles[..train_bars];

    // --- GATE 1: In-Sample Excellence & Parameter Plateau ---
    let (best_params, best_metrics, sweep) = optimize_grid(in_sample, &grid, vcfg.backtest);
    let real_is_sharpe = objective_score(&best_metrics);
    let plateau_hits = sweep
        .iter()
        .filter(|m| m.sharpe > 0.35 && m.sharpe >= real_is_sharpe * 0.50)
        .count();
    let plateau_ratio = plateau_hits as f64 / grid.len().max(1) as f64;
    let g1_pass = real_is_sharpe >= 0.70 && plateau_ratio >= 0.25 && best_metrics.num_trades >= 10;
    let g1_reason = if g1_pass {
        format!(
            "Strong in-sample plateau: Sharpe {:.2}, {:.0}% of parameter grid profitable",
            best_metrics.sharpe,
            plateau_ratio * 100.0
        )
    } else if real_is_sharpe < 0.70 {
        format!(
            "Weak in-sample Sharpe ({:.2} < 0.70 threshold)",
            best_metrics.sharpe
        )
    } else if plateau_ratio < 0.25 {
        format!(
            "Fragile single-spike optimum (only {:.0}% of grid forms a plateau; need >= 25%)",
            plateau_ratio * 100.0
        )
    } else {
        format!("Too few trades ({} < 10)", best_metrics.num_trades)
    };

    let gate1 = Gate1Result {
        passed: g1_pass,
        best_params,
        best_metrics: best_metrics.clone(),
        grid_size: grid.len(),
        plateau_ratio,
        reason: g1_reason,
        sweep,
    };

    // --- GATE 2: In-Sample Permutation Test (Parallel via Rayon) ---
    let g2_start = Instant::now();
    let permuted_is: Vec<f64> = (0..vcfg.in_sample_perms)
        .into_par_iter()
        .map(|i| {
            let mut rng = StdRng::seed_from_u64(vcfg.seed.wrapping_add(i as u64 * 7919 + 1));
            let perm = permute_candles(in_sample, 1, &mut rng);
            best_grid_sharpe(&perm, &grid, vcfg.backtest)
        })
        .collect();

    let g2_beaten = permuted_is
        .iter()
        .filter(|&&s| s >= real_is_sharpe)
        .count();
    let g2_p = (g2_beaten as f64 + 1.0) / (vcfg.in_sample_perms as f64 + 1.0);
    let g2_pass = g2_p < 0.01;
    let g2_reason = if g2_pass {
        format!(
            "Beat {:.2}% of {} random price paths (p = {:.4} < 0.01)",
            (1.0 - g2_p) * 100.0,
            vcfg.in_sample_perms,
            g2_p
        )
    } else {
        format!(
            "Failed permutation test: {}/{} random paths beat real Sharpe (p = {:.4} >= 0.01)",
            g2_beaten, vcfg.in_sample_perms, g2_p
        )
    };

    let gate2 = Gate2Result {
        passed: g2_pass,
        permutations: vcfg.in_sample_perms,
        real_sharpe: real_is_sharpe,
        beaten_count: g2_beaten,
        p_value: g2_p,
        permuted_sharpes: permuted_is,
        elapsed_ms: g2_start.elapsed().as_millis(),
        reason: g2_reason,
    };

    // --- GATE 3: Rolling Walk-Forward Out-of-Sample ---
    let (wf_metrics, wf_equity, wf_positions, folds) =
        run_walk_forward(candles, &grid, train_bars, vcfg.wf_step_bars, vcfg.backtest, true);
    let real_wf_sharpe = objective_score(&wf_metrics);
    let g3_pass = real_wf_sharpe >= 0.50 && wf_metrics.total_return_pct > 0.0;
    let g3_reason = if g3_pass {
        format!(
            "Out-of-sample walk-forward held up across {} folds: Sharpe {:.2}, Return {:+.1}%",
            folds, wf_metrics.sharpe, wf_metrics.total_return_pct
        )
    } else {
        format!(
            "Out-of-sample walk-forward degraded: Sharpe {:.2}, Return {:+.1}% across {} folds",
            wf_metrics.sharpe, wf_metrics.total_return_pct, folds
        )
    };

    let oos_slice = &candles[train_bars..];
    let (oos_bh_pct, oos_bh_eq) = buy_and_hold_benchmark(oos_slice);
    let oos_timestamps_ms: Vec<i64> = oos_slice.iter().map(|c| c.timestamp_ms).collect();
    let chart_keep = oos_slice.len().min(120);
    let chart_start = oos_slice.len().saturating_sub(chart_keep);
    let gate3 = Gate3Result {
        passed: g3_pass,
        oos_bars: n - train_bars,
        folds,
        oos_metrics: wf_metrics,
        oos_equity: wf_equity,
        oos_buy_hold_return_pct: oos_bh_pct,
        oos_buy_hold_equity: oos_bh_eq,
        oos_timestamps_ms,
        oos_candles: oos_slice[chart_start..].to_vec(),
        oos_positions: wf_positions[chart_start..].to_vec(),
        reason: g3_reason,
    };

    // --- GATE 4: Walk-Forward Permutation Test (Parallel via Rayon) ---
    let g4_start = Instant::now();
    let permuted_wf: Vec<f64> = (0..vcfg.wf_perms)
        .into_par_iter()
        .map(|i| {
            let mut rng = StdRng::seed_from_u64(vcfg.seed.wrapping_add(i as u64 * 104_729 + 99));
            let perm = permute_candles(candles, train_bars, &mut rng);
            let (m, _, _, _) =
                run_walk_forward(&perm, &grid, train_bars, vcfg.wf_step_bars, vcfg.backtest, false);
            objective_score(&m)
        })
        .collect();

    let oos_years = (n - train_bars) as f64 / vcfg.backtest.bars_per_year.max(1.0);
    let threshold_p = if oos_years >= 1.8 { 0.01 } else { 0.05 };
    let g4_beaten = permuted_wf
        .iter()
        .filter(|&&s| s >= real_wf_sharpe)
        .count();
    let g4_p = (g4_beaten as f64 + 1.0) / (vcfg.wf_perms as f64 + 1.0);
    let g4_pass = g4_p < threshold_p;
    let g4_reason = if g4_pass {
        format!(
            "Survived walk-forward permutation: {}/{} beat real OOS Sharpe (p = {:.4} < {:.2})",
            g4_beaten, vcfg.wf_perms, g4_p, threshold_p
        )
    } else {
        format!(
            "Killed by Gate 4: {}/{} random futures beat real OOS Sharpe (p = {:.4} >= {:.2})",
            g4_beaten, vcfg.wf_perms, g4_p, threshold_p
        )
    };

    let gate4 = Gate4Result {
        passed: g4_pass,
        permutations: vcfg.wf_perms,
        real_wf_sharpe,
        beaten_count: g4_beaten,
        p_value: g4_p,
        threshold_p,
        permuted_sharpes: permuted_wf,
        elapsed_ms: g4_start.elapsed().as_millis(),
        reason: g4_reason,
    };

    let overall_passed = gate1.passed && gate2.passed && gate3.passed && gate4.passed;
    let verdict = if overall_passed {
        "SURVIVED ALL 4 GATES — Eligible for 2-week Paper Trading".to_string()
    } else {
        let first_fail = if !gate1.passed {
            "Gate 1 (In-Sample Plateau)"
        } else if !gate2.passed {
            "Gate 2 (In-Sample Permutation)"
        } else if !gate3.passed {
            "Gate 3 (Walk-Forward OOS)"
        } else {
            "Gate 4 (Walk-Forward Permutation)"
        };
        format!("REJECTED at {first_fail} — Do NOT deploy")
    };

    ValidationReport {
        symbol: symbol.to_uppercase(),
        interval: interval.to_string(),
        strategy: kind.name().to_string(),
        total_bars: n,
        overall_passed,
        verdict,
        gate1,
        gate2,
        gate3,
        gate4,
        total_elapsed_ms: started.elapsed().as_millis(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_candles(n: usize) -> Vec<Candle> {
        let mut out = Vec::with_capacity(n);
        let mut price = 100.0_f64;
        for i in 0..n {
            let drift = if (i / 40) % 2 == 0 { 1.003 } else { 0.998 };
            let open = price;
            let close = open * drift;
            let high = open.max(close) * 1.002;
            let low = open.min(close) * 0.998;
            out.push(Candle {
                timestamp_ms: i as i64 * 14_400_000,
                open,
                high,
                low,
                close,
                volume: 1000.0,
            });
            price = close;
        }
        out
    }

    #[test]
    fn permutation_preserves_length_and_prefix() {
        let candles = synthetic_candles(200);
        let mut rng = StdRng::seed_from_u64(42);
        let perm = permute_candles(&candles, 50, &mut rng);
        assert_eq!(perm.len(), candles.len());
        for i in 0..50 {
            assert!((perm[i].close - candles[i].close).abs() < 1e-9);
        }
        // Final close should be very close (within floating-point sum of log returns)
        let orig_end = candles.last().unwrap().close;
        let perm_end = perm.last().unwrap().close;
        assert!((orig_end - perm_end).abs() / orig_end < 1e-6);
    }
}
