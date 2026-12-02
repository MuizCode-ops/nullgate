# nullgate

[![CI](https://github.com/MuizCode-ops/nullgate/actions/workflows/ci.yml/badge.svg)](https://github.com/MuizCode-ops/nullgate/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)

A parallel **Rust deterministic backtesting**, **4-gate Monte Carlo permutation validation engine**, **multi-coin scanner**, **live paper trader**, and **MCP server** for AI-assisted quantitative strategy research.

![nullgate Quant Lab Dashboard](docs/dashboard.jpg)

> **Why `nullgate`?** Optimization always finds lucky winners on historical data—and LLMs hallucinate when asked to calculate backtests directly. `nullgate` enforces a strict division of labor: AI agents propose hypotheses and review verdicts over MCP, while a deterministic, multi-core Rust engine (`rayon`) executes `O(N)` indicators and kills overfitted strategies using 1,200+ parallel bar-permutation hypothesis tests in seconds (~4.75s for 5,000 bars on GitHub Actions).

---

## Architecture

```mermaid
flowchart LR
    AI["AI Research Agent (Antigravity / Claude)"] <-->|JSON-RPC 2.0 MCP| MCP["nullgate mcp"]
    MCP --> ENGINE["Deterministic Backtester (per-bar log returns + fees/slippage)"]
    FEED["Public Market Feeds (Binance / Hyperliquid — No API Key)"] --> ENGINE
    ENGINE --> GATES["Parallel 4-Gate Validator (Rayon)"]
    GATES --> HTML["Standalone HTML Dashboard (SVG Equity + Histograms)"]
    GATES --> PAPER["Live Paper Trader (Hyperliquid Public Mids + Kill Switch)"]
```

---

## The 4-Gate Validation Framework

Every strategy is evaluated per bar (`r_t = position_t × ln(close_{t+1} / close_t)` minus realistic fee + slippage turnover costs) and must pass all 4 gates in order:

| Gate | Method | Pass Criterion |
|---|---|---|
| **Gate 1 — In-Sample Plateau** | Sweeps parameter grid on training split | Strong Sharpe (`>= 0.70`) across a wide plateau (`>= 25%` of grid), rejecting lone spikes |
| **Gate 2 — In-Sample Permutation** | Shuffles inter-bar gaps & intrabar OHLC log-ratios independently across **1,000** parallel paths and re-optimizes | Monte Carlo `p < 0.01` |
| **Gate 3 — Rolling Walk-Forward** | Trains on trailing window, trades next 30-day fold strictly out-of-sample | Positive return & OOS Sharpe `>= 0.50` |
| **Gate 4 — Walk-Forward Permutation** | Keeps initial training prefix fixed, shuffles post-training future **200+** times, reruns full walk-forward | `p < 0.05` (1y OOS) or `p < 0.01` (2y+ OOS) |

---

## Quick Start

### 1. Run in the Cloud (Zero Local Setup)
Go to the **Actions** tab → **Cloud Strategy Research** → **Run workflow**, choose `symbol`, `interval`, and `strategy`, and download the generated `validation_report.html` artifact.

### 2. Local CLI Usage
```bash
# Single deterministic backtest
cargo run --release -- backtest --symbol BTC --interval 4h --days 730 --strategy ema --p1 20 --p2 50

# Full 4-gate Monte Carlo validation + interactive HTML dashboard (with Buy & Hold alpha)
cargo run --release -- validate --symbol BTC --interval 4h --days 1095 --strategy donchian --report btc_report.html

# Multi-coin parallel scan across 6 markets + multi-coin orbital dashboard
cargo run --release -- scan --symbols BTC,ETH,SOL,BNB,DOGE,ADA --interval 4h --strategy ema --report scan_report.html

# Live paper trading on Hyperliquid public mid prices (with 3% daily loss kill switch)
cargo run --release -- paper --symbol BTC --interval 15m --strategy ema --p1 20 --p2 50 --capital 1000 --max-daily-loss-pct 3.0

# Start JSON-RPC 2.0 stdio MCP server for AI agents
cargo run --release -- mcp
```

---

## Disclaimer
`nullgate` is a quantitative research, statistical validation, and paper-simulation engineering project. Nothing in this repository is financial advice, and no backtest guarantees future trading performance.
