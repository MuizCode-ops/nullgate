use crate::data::Candle;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrategyKind {
    Ema,
    Donchian,
    Zscore,
    Rsi,
}

impl StrategyKind {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ema" | "ema_cross" => Ok(Self::Ema),
            "donchian" | "breakout" => Ok(Self::Donchian),
            "zscore" | "mean_reversion" | "mr" => Ok(Self::Zscore),
            "rsi" => Ok(Self::Rsi),
            _ => Err(anyhow!(
                "Unknown strategy '{s}'. Supported: ema, donchian, zscore, rsi"
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ema => "ema",
            Self::Donchian => "donchian",
            Self::Zscore => "zscore",
            Self::Rsi => "rsi",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct StrategyParams {
    pub kind: StrategyKind,
    pub p1: usize,
    pub p2: usize,
}

impl fmt::Display for StrategyParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            StrategyKind::Ema => write!(f, "EMA({}/{})", self.p1, self.p2),
            StrategyKind::Donchian => write!(f, "Donchian({}/{})", self.p1, self.p2),
            StrategyKind::Zscore => {
                write!(f, "ZScore(len={}, z={:.1})", self.p1, self.p2 as f64 / 10.0)
            }
            StrategyKind::Rsi => write!(f, "RSI(len={}, band={})", self.p1, self.p2),
        }
    }
}

pub fn sweep_grid(kind: StrategyKind) -> Vec<StrategyParams> {
    let mut grid = Vec::new();
    match kind {
        StrategyKind::Ema => {
            for &fast in &[8usize, 12, 16, 20, 26, 34] {
                for &slow in &[26usize, 36, 50, 72, 100, 140] {
                    if fast + 6 <= slow {
                        grid.push(StrategyParams {
                            kind,
                            p1: fast,
                            p2: slow,
                        });
                    }
                }
            }
        }
        StrategyKind::Donchian => {
            for &entry in &[12usize, 20, 30, 45, 60, 80] {
                for &exit in &[6usize, 10, 15, 22, 30] {
                    if exit < entry {
                        grid.push(StrategyParams {
                            kind,
                            p1: entry,
                            p2: exit,
                        });
                    }
                }
            }
        }
        StrategyKind::Zscore => {
            for &lookback in &[14usize, 20, 30, 48, 72] {
                for &z_tenths in &[12usize, 16, 20, 24, 28] {
                    grid.push(StrategyParams {
                        kind,
                        p1: lookback,
                        p2: z_tenths,
                    });
                }
            }
        }
        StrategyKind::Rsi => {
            for &period in &[7usize, 10, 14, 21, 28] {
                for &band in &[20usize, 25, 30, 35] {
                    grid.push(StrategyParams {
                        kind,
                        p1: period,
                        p2: band,
                    });
                }
            }
        }
    }
    grid
}

/// Generates per-bar target positions (-1 short, 0 flat, +1 long) strictly without lookahead:
/// `position[t]` depends only on `candles[0..=t]` and earns `ln(close[t+1] / close[t])`.
pub fn generate_positions(candles: &[Candle], params: StrategyParams) -> Vec<i8> {
    let n = candles.len();
    if n < 2 {
        return vec![0; n];
    }

    match params.kind {
        StrategyKind::Ema => ema_positions(candles, params.p1, params.p2),
        StrategyKind::Donchian => donchian_positions(candles, params.p1, params.p2),
        StrategyKind::Zscore => zscore_positions(candles, params.p1, params.p2 as f64 / 10.0),
        StrategyKind::Rsi => rsi_positions(candles, params.p1, params.p2 as f64),
    }
}

fn ema_positions(candles: &[Candle], fast: usize, slow: usize) -> Vec<i8> {
    let n = candles.len();
    let mut pos = vec![0i8; n];
    let fast = fast.max(2);
    let slow = slow.max(fast + 1);

    let alpha_f = 2.0 / (fast as f64 + 1.0);
    let alpha_s = 2.0 / (slow as f64 + 1.0);
    let mut ema_f = candles[0].close;
    let mut ema_s = candles[0].close;

    for t in 1..n {
        let c = candles[t].close;
        ema_f = alpha_f * c + (1.0 - alpha_f) * ema_f;
        ema_s = alpha_s * c + (1.0 - alpha_s) * ema_s;
        if t >= slow {
            pos[t] = if ema_f > ema_s { 1 } else { -1 };
        }
    }
    pos
}

/// O(N) Donchian channel breakout using monotonic deques for sliding highs & lows.
fn donchian_positions(candles: &[Candle], entry_len: usize, exit_len: usize) -> Vec<i8> {
    let n = candles.len();
    let mut pos = vec![0i8; n];
    let entry_len = entry_len.max(3);
    let exit_len = exit_len.max(2).min(entry_len);
    if n <= entry_len {
        return pos;
    }

    let mut e_hi: VecDeque<usize> = VecDeque::with_capacity(entry_len + 1);
    let mut e_lo: VecDeque<usize> = VecDeque::with_capacity(entry_len + 1);
    let mut x_hi: VecDeque<usize> = VecDeque::with_capacity(exit_len + 1);
    let mut x_lo: VecDeque<usize> = VecDeque::with_capacity(exit_len + 1);

    let push_max = |dq: &mut VecDeque<usize>, idx: usize, val: f64| {
        while let Some(&back) = dq.back() {
            if candles[back].high <= val {
                dq.pop_back();
            } else {
                break;
            }
        }
        dq.push_back(idx);
    };
    let push_min = |dq: &mut VecDeque<usize>, idx: usize, val: f64| {
        while let Some(&back) = dq.back() {
            if candles[back].low >= val {
                dq.pop_back();
            } else {
                break;
            }
        }
        dq.push_back(idx);
    };

    // Seed initial [0..entry_len) window strictly before bar `entry_len`
    for i in 0..entry_len {
        push_max(&mut e_hi, i, candles[i].high);
        push_min(&mut e_lo, i, candles[i].low);
        if i + exit_len >= entry_len {
            push_max(&mut x_hi, i, candles[i].high);
            push_min(&mut x_lo, i, candles[i].low);
        }
    }

    let mut cur = 0i8;
    for t in entry_len..n {
        let e_start = t - entry_len;
        let x_start = t - exit_len;
        while e_hi.front().is_some_and(|&i| i < e_start) {
            e_hi.pop_front();
        }
        while e_lo.front().is_some_and(|&i| i < e_start) {
            e_lo.pop_front();
        }
        while x_hi.front().is_some_and(|&i| i < x_start) {
            x_hi.pop_front();
        }
        while x_lo.front().is_some_and(|&i| i < x_start) {
            x_lo.pop_front();
        }

        let entry_hi = candles[*e_hi.front().unwrap()].high;
        let entry_lo = candles[*e_lo.front().unwrap()].low;
        let exit_hi = candles[*x_hi.front().unwrap()].high;
        let exit_lo = candles[*x_lo.front().unwrap()].low;

        let close = candles[t].close;
        if close > entry_hi {
            cur = 1;
        } else if close < entry_lo {
            cur = -1;
        } else if cur == 1 && close < exit_lo {
            cur = 0;
        } else if cur == -1 && close > exit_hi {
            cur = 0;
        }
        pos[t] = cur;

        // Add bar `t` for subsequent bars (strictly no lookahead)
        push_max(&mut e_hi, t, candles[t].high);
        push_min(&mut e_lo, t, candles[t].low);
        push_max(&mut x_hi, t, candles[t].high);
        push_min(&mut x_lo, t, candles[t].low);
    }

    pos
}

/// O(N) rolling Z-score mean reversion using incremental sum & sum-of-squares.
fn zscore_positions(candles: &[Candle], lookback: usize, entry_z: f64) -> Vec<i8> {
    let n = candles.len();
    let mut pos = vec![0i8; n];
    let lb = lookback.max(5);
    if n <= lb {
        return pos;
    }

    let mut sum = 0.0_f64;
    let mut sum_sq = 0.0_f64;
    for c in candles.iter().take(lb) {
        sum += c.close;
        sum_sq += c.close * c.close;
    }

    let lb_f = lb as f64;
    let mut cur = 0i8;
    for t in lb..n {
        let entering = candles[t].close;
        let leaving = candles[t - lb].close;
        sum += entering - leaving;
        sum_sq += entering * entering - leaving * leaving;

        let mean = sum / lb_f;
        let var = ((sum_sq / lb_f) - mean * mean).max(0.0);
        let std = var.sqrt();
        if std > 1e-12 {
            let z = (entering - mean) / std;
            if z <= -entry_z {
                cur = 1;
            } else if z >= entry_z {
                cur = -1;
            } else if (cur == 1 && z >= 0.0) || (cur == -1 && z <= 0.0) {
                cur = 0;
            }
        }
        pos[t] = cur;
    }
    pos
}

fn rsi_positions(candles: &[Candle], period: usize, band: f64) -> Vec<i8> {
    let n = candles.len();
    let mut pos = vec![0i8; n];
    let p = period.max(3);
    if n <= p {
        return pos;
    }

    let mut avg_gain = 0.0;
    let mut avg_loss = 0.0;
    for t in 1..=p {
        let diff = candles[t].close - candles[t - 1].close;
        if diff >= 0.0 {
            avg_gain += diff;
        } else {
            avg_loss += -diff;
        }
    }
    avg_gain /= p as f64;
    avg_loss /= p as f64;

    let mut cur = 0i8;
    let upper = 100.0 - band;
    for t in (p + 1)..n {
        let diff = candles[t].close - candles[t - 1].close;
        let gain = diff.max(0.0);
        let loss = (-diff).max(0.0);
        avg_gain = (avg_gain * (p as f64 - 1.0) + gain) / p as f64;
        avg_loss = (avg_loss * (p as f64 - 1.0) + loss) / p as f64;

        let rsi = if avg_loss < 1e-12 {
            100.0
        } else {
            100.0 - (100.0 / (1.0 + avg_gain / avg_loss))
        };

        if rsi < band {
            cur = 1;
        } else if rsi > upper {
            cur = -1;
        } else if (cur == 1 && rsi > 50.0) || (cur == -1 && rsi < 50.0) {
            cur = 0;
        }
        pos[t] = cur;
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_candles(n: usize) -> Vec<Candle> {
        let mut out = Vec::with_capacity(n);
        let mut price = 100.0_f64;
        for i in 0..n {
            let wave = ((i as f64) * 0.23).sin() * 2.5 + ((i as f64) * 0.07).cos() * 4.0;
            let open = price;
            let close = (100.0 + wave + (i as f64) * 0.05).max(10.0);
            let high = open.max(close) + 1.2;
            let low = (open.min(close) - 1.2).max(1.0);
            out.push(Candle {
                timestamp_ms: i as i64 * 14_400_000,
                open,
                high,
                low,
                close,
                volume: 500.0 + (i % 10) as f64 * 25.0,
            });
            price = close;
        }
        out
    }

    #[test]
    fn zero_lookahead_bias_all_strategies() {
        let base = sample_candles(220);
        let cutoff = 140;
        let mut mutated = base.clone();
        for c in &mut mutated[(cutoff + 1)..] {
            c.open *= 5.0;
            c.high *= 6.0;
            c.low *= 0.2;
            c.close *= 4.5;
        }

        let cases = [
            StrategyParams { kind: StrategyKind::Ema, p1: 12, p2: 36 },
            StrategyParams { kind: StrategyKind::Donchian, p1: 20, p2: 10 },
            StrategyParams { kind: StrategyKind::Zscore, p1: 20, p2: 16 },
            StrategyParams { kind: StrategyKind::Rsi, p1: 14, p2: 30 },
        ];

        for params in cases {
            let p_base = generate_positions(&base, params);
            let p_mut = generate_positions(&mutated, params);
            assert_eq!(
                p_base[..=cutoff],
                p_mut[..=cutoff],
                "Lookahead detected in {}",
                params
            );
        }
    }
}
