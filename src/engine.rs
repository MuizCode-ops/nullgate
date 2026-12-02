use crate::data::Candle;
use crate::strategy::{generate_positions, StrategyParams};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct BacktestConfig {
    /// Exchange fee per side in basis points (e.g., 2.0 bps maker, 5.0 bps taker).
    pub fee_bps: f64,
    /// Estimated slippage per side in basis points.
    pub slippage_bps: f64,
    /// Position leverage multiplier (default 1.0 = unleveraged).
    pub leverage: f64,
    /// Annualization factor (bars per year for the chosen timeframe).
    pub bars_per_year: f64,
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            fee_bps: 4.0,
            slippage_bps: 2.0,
            leverage: 1.0,
            bars_per_year: 365.25 * 6.0, // 4h default
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacktestMetrics {
    pub params: StrategyParams,
    pub bars: usize,
    pub total_log_return: f64,
    pub total_return_pct: f64,
    pub sharpe: f64,
    pub profit_factor: f64,
    pub max_drawdown_pct: f64,
    pub win_rate_pct: f64,
    pub num_trades: usize,
    pub total_cost_pct: f64,
}

/// Evaluates a strategy using per-bar log returns:
/// `r_t = position_t * leverage * ln(close_{t+1} / close_t) - turnover_cost`
pub fn run_backtest(
    candles: &[Candle],
    params: StrategyParams,
    cfg: BacktestConfig,
    record_equity: bool,
) -> (BacktestMetrics, Vec<f64>) {
    let positions = generate_positions(candles, params);
    evaluate_positions(candles, &positions, params, cfg, record_equity)
}

/// Evaluates an arbitrary pre-computed position vector (used both for single runs and stitched walk-forward).
pub fn evaluate_positions(
    candles: &[Candle],
    positions: &[i8],
    params: StrategyParams,
    cfg: BacktestConfig,
    record_equity: bool,
) -> (BacktestMetrics, Vec<f64>) {
    let n = candles.len().min(positions.len());
    if n < 2 {
        return (
            BacktestMetrics {
                params,
                bars: n,
                total_log_return: 0.0,
                total_return_pct: 0.0,
                sharpe: 0.0,
                profit_factor: 0.0,
                max_drawdown_pct: 0.0,
                win_rate_pct: 0.0,
                num_trades: 0,
                total_cost_pct: 0.0,
            },
            Vec::new(),
        );
    }

    let cost_per_unit_turn = ((cfg.fee_bps + cfg.slippage_bps) / 10_000.0) * cfg.leverage;
    let mut equity_curve = if record_equity {
        Vec::with_capacity(n)
    } else {
        Vec::new()
    };

    let mut cum_log = 0.0_f64;
    let mut peak_log = 0.0_f64;
    let mut max_dd_log = 0.0_f64;

    let mut sum_r = 0.0_f64;
    let mut sum_r2 = 0.0_f64;
    let mut gross_profit = 0.0_f64;
    let mut gross_loss = 0.0_f64;
    let mut winning_bars = 0usize;
    let mut active_bars = 0usize;
    let mut num_trades = 0usize;
    let mut total_cost = 0.0_f64;

    let mut prev_pos = 0i8;
    let bar_count = n - 1;

    if record_equity {
        equity_curve.push(1.0);
    }

    for t in 0..bar_count {
        let pos = positions[t];
        let turn = (pos as i32 - prev_pos as i32).abs() as f64;
        if pos != prev_pos && pos != 0 {
            num_trades += 1;
        }
        let bar_cost = turn * cost_per_unit_turn;
        total_cost += bar_cost;

        let log_price_ret = (candles[t + 1].close / candles[t].close).ln();
        let bar_ret = (pos as f64) * cfg.leverage * log_price_ret - bar_cost;

        cum_log += bar_ret;
        if cum_log > peak_log {
            peak_log = cum_log;
        }
        let dd = peak_log - cum_log;
        if dd > max_dd_log {
            max_dd_log = dd;
        }

        sum_r += bar_ret;
        sum_r2 += bar_ret * bar_ret;

        if bar_ret > 0.0 {
            gross_profit += bar_ret;
            winning_bars += 1;
            active_bars += 1;
        } else if bar_ret < 0.0 {
            gross_loss += -bar_ret;
            active_bars += 1;
        }

        if record_equity {
            equity_curve.push(cum_log.exp());
        }
        prev_pos = pos;
    }

    let mean = sum_r / bar_count as f64;
    let variance = ((sum_r2 / bar_count as f64) - mean * mean).max(0.0);
    let std = variance.sqrt();
    let sharpe = if std > 1e-12 {
        (mean / std) * cfg.bars_per_year.sqrt()
    } else {
        0.0
    };

    let profit_factor = if gross_loss > 1e-12 {
        gross_profit / gross_loss
    } else if gross_profit > 0.0 {
        99.0
    } else {
        0.0
    };

    let total_return_pct = (cum_log.exp() - 1.0) * 100.0;
    let max_drawdown_pct = (1.0 - (-max_dd_log).exp()) * 100.0;
    let win_rate_pct = if active_bars > 0 {
        (winning_bars as f64 / active_bars as f64) * 100.0
    } else {
        0.0
    };

    (
        BacktestMetrics {
            params,
            bars: n,
            total_log_return: cum_log,
            total_return_pct,
            sharpe,
            profit_factor,
            max_drawdown_pct,
            win_rate_pct,
            num_trades,
            total_cost_pct: total_cost * 100.0,
        },
        equity_curve,
    )
}

/// Objective score used during in-sample optimization (Sharpe penalized if too few trades).
pub fn objective_score(m: &BacktestMetrics) -> f64 {
    if m.num_trades < 5 {
        return -10.0;
    }
    m.sharpe
}

/// Computes normalized Buy & Hold equity curve (starting at 1.0) and total return %
/// over the exact same candle window for honest benchmark comparison.
pub fn buy_and_hold_benchmark(candles: &[Candle]) -> (f64, Vec<f64>) {
    if candles.len() < 2 || candles[0].close <= 0.0 {
        return (0.0, Vec::new());
    }
    let start = candles[0].close;
    let curve: Vec<f64> = candles.iter().map(|c| c.close / start).collect();
    let total_pct = (curve.last().copied().unwrap_or(1.0) - 1.0) * 100.0;
    (total_pct, curve)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategy::StrategyKind;

    #[test]
    fn fee_and_slippage_deducted_deterministically() {
        let candles: Vec<Candle> = (0..10)
            .map(|i| Candle {
                timestamp_ms: i * 3_600_000,
                open: 100.0,
                high: 100.0,
                low: 100.0,
                close: 100.0,
                volume: 100.0,
            })
            .collect();
        // Flat -> Long (turn=1) -> Short (turn=2) -> Flat (turn=1): total turnover = 4 units
        let positions = vec![0, 1, 1, -1, -1, 0, 0, 0, 0, 0];
        let cfg = BacktestConfig {
            fee_bps: 10.0,
            slippage_bps: 5.0,
            leverage: 1.0,
            bars_per_year: 8760.0,
        };
        let params = StrategyParams {
            kind: StrategyKind::Ema,
            p1: 5,
            p2: 10,
        };
        let (m, _) = evaluate_positions(&candles, &positions, params, cfg, false);
        // 4 units * 15 bps = 60 bps = 0.60% cost on flat price -> total_log_return = -0.006
        assert!((m.total_cost_pct - 0.60).abs() < 1e-6);
        assert!((m.total_log_return + 0.006).abs() < 1e-6);
    }
}
