# nullgate

A parallel Rust deterministic backtesting, **4-gate Monte Carlo permutation validation engine**, and **MCP server** for AI-assisted quantitative strategy research.

> **Philosophy:** Optimization always finds lucky winners on historical data. `nullgate` separates AI strategy ideation from deterministic numerical compute and kills overfitted strategies using Timothy Masters–style bar-permutation hypothesis tests before they ever touch paper or live capital.

## Features

- **Zero-API-Key Public Market Data:** Fetches and caches real historical OHLCV candles from Binance / Hyperliquid public endpoints (`BTC`, `ETH`, `SOL`, etc.).
- **Deterministic Per-Bar Backtesting:** Evaluates `r_t = position_t * ln(close_{t+1} / close_t)` with configurable maker/taker fees, slippage, Sharpe ratio, profit factor, max drawdown, and zero lookahead bias.
- **Parallel 4-Gate Statistical Validator (`rayon`):**
  1. **Gate 1 — In-Sample Plateau:** Parameter sweep rejecting fragile single-spike optima.
  2. **Gate 2 — In-Sample Bar Permutation Test:** Re-optimizes across 1,000 shuffled price paths (preserving return distribution & endpoints while destroying temporal patterns); passes only if `p < 1%`.
  3. **Gate 3 — Rolling Walk-Forward:** Trains on a rolling historical window and evaluates strictly out-of-sample on subsequent 30-day folds.
  4. **Gate 4 — Walk-Forward Permutation Test:** Shuffles post-training price history 200+ times and reruns the full rolling walk-forward (`p < 5%` for 1y OOS, `p < 1%` for 2y+ OOS).
- **Standalone HTML Dashboard:** Generates a dark-mode report with inline SVG equity curves and Monte Carlo permutation histograms.
- **JSON-RPC 2.0 MCP Server (`nullgate mcp`):** Plug directly into Antigravity, Claude Desktop, or Claude Code so an AI agent plans sweeps while Rust runs every calculation deterministically.

## Quick Start

```powershell
# 1. Single deterministic backtest
cargo run --release -- backtest --symbol BTC --interval 4h --days 730 --strategy ema --p1 20 --p2 50

# 2. Full 4-gate Monte Carlo validation + HTML dashboard
cargo run --release -- validate --symbol BTC --interval 4h --days 1095 --strategy donchian --report btc_report.html

# 3. Start MCP server over stdio
cargo run --release -- mcp
```
