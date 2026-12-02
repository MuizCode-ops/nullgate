use crate::data::Candle;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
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
    /// Primary parameter (e.g., fast EMA, Donchian entry lookback, Z-score lookback, RSI period)
    pub p1: usize,
    /// Secondary parameter (e.g., slow EMA, Donchian exit lookback, Z-score threshold * 10, RSI threshold)
    pub p2: usize,
}

impl fmt::Display for StrategyParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            StrategyKind::Ema => write!(f, "EMA({}/{})", self.p1, self.p2),
            StrategyKind::Donchian => write!(f, "Donchian({}/{})", self.p1, self.p2),
            StrategyKind::Zscore => write!(f, "ZScore(len={}, z={:.1})", self.p1, self.p2 as f64 / 10.0),
            StrategyKind::Rsi => write!(f, "RSI(len={}, band={})", self.p1, self.p2),
        }
    }
}

/// Default parameter sweep grid for Gate 1 plateau checks and Gate 2/3/4 re-optimization.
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
/// position[t] is decided using candles[0..=t] and earns the return from close[t] -> close[t+1].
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

fn donchian_positions(candles: &[Candle], entry_len: usize, exit_len: usize) -> Vec<i8> {
    let n = candles.len();
    let mut pos = vec![0i8; n];
    let entry_len = entry_len.max(3);
    let exit_len = exit_len.max(2).min(entry_len);
    let mut cur = 0i8;

    for t in entry_len..n {
        let mut entry_hi = f64::NEG_INFINITY;
        let mut entry_lo = f64::INFINITY;
        for c in &candles[(t - entry_len)..t] {
            if c.high > entry_hi {
                entry_hi = c.high;
            }
            if c.low < entry_lo {
                entry_lo = c.low;
            }
        }

        let mut exit_hi = f64::NEG_INFINITY;
        let mut exit_lo = f64::INFINITY;
        for c in &candles[(t - exit_len)..t] {
            if c.high > exit_hi {
                exit_hi = c.high;
            }
            if c.low < exit_lo {
                exit_lo = c.low;
            }
        }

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
    }
    pos
}

fn zscore_positions(candles: &[Candle], lookback: usize, entry_z: f64) -> Vec<i8> {
    let n = candles.len();
    let mut pos = vec![0i8; n];
    let lb = lookback.max(5);
    let mut cur = 0i8;

    for t in lb..n {
        let slice = &candles[(t - lb + 1)..=t];
        let mean = slice.iter().map(|c| c.close).sum::<f64>() / lb as f64;
        let var = slice
            .iter()
            .map(|c| {
                let d = c.close - mean;
                d * d
            })
            .sum::<f64>()
            / lb as f64;
        let std = var.sqrt();
        if std > 1e-12 {
            let z = (candles[t].close - mean) / std;
            if z <= -entry_z {
                cur = 1; // Oversold -> mean-revert long
            } else if z >= entry_z {
                cur = -1; // Overbought -> mean-revert short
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
