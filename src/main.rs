mod data;
mod engine;
mod gates;
mod mcp;
mod paper;
mod report;
mod strategy;

use anyhow::Result;
use clap::{Parser, Subcommand};
use data::{bars_per_year, fetch_or_load_candles};
use engine::{run_backtest, BacktestConfig};
use gates::{run_four_gates, ValidationConfig};
use paper::{run_paper_loop, PaperConfig};
use report::write_html_report;
use std::path::PathBuf;
use strategy::{StrategyKind, StrategyParams};

#[derive(Parser)]
#[command(
    name = "nullgate",
    version,
    about = "Parallel Rust deterministic backtester, 4-gate Monte Carlo permutation validator, and MCP quant lab"
)]
struct Cli {
    /// Directory for cached public OHLCV candles
    #[arg(long, default_value = "data")]
    cache_dir: PathBuf,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Fetch and cache real public OHLCV candles (Binance / Hyperliquid, no API key required)
    Fetch {
        #[arg(long, default_value = "BTC")]
        symbol: String,
        #[arg(long, default_value = "4h")]
        interval: String,
        #[arg(long, default_value_t = 1095)]
        days: u64,
        #[arg(long)]
        refresh: bool,
    },
    /// Run a single deterministic backtest with fees and slippage
    Backtest {
        #[arg(long, default_value = "BTC")]
        symbol: String,
        #[arg(long, default_value = "4h")]
        interval: String,
        #[arg(long, default_value_t = 730)]
        days: u64,
        #[arg(long, default_value = "ema")]
        strategy: String,
        #[arg(long, default_value_t = 20)]
        p1: usize,
        #[arg(long, default_value_t = 50)]
        p2: usize,
        #[arg(long, default_value_t = 4.0)]
        fee_bps: f64,
        #[arg(long, default_value_t = 2.0)]
        slippage_bps: f64,
        #[arg(long, default_value_t = 1.0)]
        leverage: f64,
    },
    /// Run the full parallel 4-gate statistical validation pipeline
    Validate {
        #[arg(long, default_value = "BTC")]
        symbol: String,
        #[arg(long, default_value = "4h")]
        interval: String,
        #[arg(long, default_value_t = 1095)]
        days: u64,
        #[arg(long, default_value = "ema")]
        strategy: String,
        #[arg(long, default_value_t = 1000)]
        in_sample_perms: usize,
        #[arg(long, default_value_t = 200)]
        wf_perms: usize,
        #[arg(long, default_value_t = 4.0)]
        fee_bps: f64,
        #[arg(long, default_value_t = 2.0)]
        slippage_bps: f64,
        #[arg(long)]
        report: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Run live paper trading against Hyperliquid public prices with a daily-loss kill switch
    Paper {
        #[arg(long, default_value = "BTC")]
        symbol: String,
        #[arg(long, default_value = "15m")]
        interval: String,
        #[arg(long, default_value = "ema")]
        strategy: String,
        #[arg(long, default_value_t = 20)]
        p1: usize,
        #[arg(long, default_value_t = 50)]
        p2: usize,
        #[arg(long, default_value_t = 1000.0)]
        capital: f64,
        #[arg(long, default_value_t = 1.0)]
        leverage: f64,
        #[arg(long, default_value_t = 3.0)]
        max_daily_loss_pct: f64,
        #[arg(long, default_value_t = 30)]
        poll_secs: u64,
        /// Stop after N polls (0 = run continuously)
        #[arg(long, default_value_t = 0)]
        max_ticks: usize,
        #[arg(long, default_value = "paper_ledger.jsonl")]
        ledger: PathBuf,
    },
    /// Start the JSON-RPC 2.0 stdio MCP server for AI agents
    Mcp,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Fetch {
            symbol,
            interval,
            days,
            refresh,
        } => {
            let series =
                fetch_or_load_candles(&cli.cache_dir, &symbol, &interval, days, refresh).await?;
            println!(
                "Loaded {} bars for {} ({}) from {}",
                series.candles.len(),
                series.symbol,
                series.interval,
                series.source
            );
        }
        Commands::Backtest {
            symbol,
            interval,
            days,
            strategy,
            p1,
            p2,
            fee_bps,
            slippage_bps,
            leverage,
        } => {
            let kind = StrategyKind::parse(&strategy)?;
            let series =
                fetch_or_load_candles(&cli.cache_dir, &symbol, &interval, days, false).await?;
            let cfg = BacktestConfig {
                fee_bps,
                slippage_bps,
                leverage,
                bars_per_year: bars_per_year(&interval),
            };
            let params = StrategyParams { kind, p1, p2 };
            let (m, _) = run_backtest(&series.candles, params, cfg, false);

            println!("=== nullgate Deterministic Backtest ===");
            println!("Market:        {} ({}, {} bars, source: {})", series.symbol, series.interval, m.bars, series.source);
            println!("Strategy:      {}", m.params);
            println!("Total Return:  {:+.2}%", m.total_return_pct);
            println!("Sharpe Ratio:  {:.2}", m.sharpe);
            println!("Profit Factor: {:.2}", m.profit_factor);
            println!("Max Drawdown:  -{:.2}%", m.max_drawdown_pct);
            println!("Active Win %:  {:.1}%", m.win_rate_pct);
            println!("Trades:        {} (est. fees+slip: {:.2}%)", m.num_trades, m.total_cost_pct);
        }
        Commands::Validate {
            symbol,
            interval,
            days,
            strategy,
            in_sample_perms,
            wf_perms,
            fee_bps,
            slippage_bps,
            report,
            json,
        } => {
            let kind = StrategyKind::parse(&strategy)?;
            let series =
                fetch_or_load_candles(&cli.cache_dir, &symbol, &interval, days, false).await?;
            let step_bars = ((30.0 * bars_per_year(&interval)) / 365.25).round() as usize;
            let vcfg = ValidationConfig {
                backtest: BacktestConfig {
                    fee_bps,
                    slippage_bps,
                    leverage: 1.0,
                    bars_per_year: bars_per_year(&interval),
                },
                in_sample_perms,
                wf_perms,
                wf_step_bars: step_bars.max(15),
                seed: 42,
            };

            let res = run_four_gates(&symbol, &interval, kind, &series.candles, vcfg);

            if let Some(ref html_path) = report {
                write_html_report(&res, html_path)?;
            }

            if json {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                let tag = |ok: bool| if ok { "PASS" } else { "FAIL" };
                println!("==============================================================");
                println!(
                    "nullgate 4-Gate Validation | {} {} | {} ({} bars)",
                    res.symbol, res.interval, res.strategy, res.total_bars
                );
                println!("==============================================================");
                println!(
                    "[{}] Gate 1 (In-Sample Plateau):       best={} | Sharpe {:.2} | {}",
                    tag(res.gate1.passed),
                    res.gate1.best_params,
                    res.gate1.best_metrics.sharpe,
                    res.gate1.reason
                );
                println!(
                    "[{}] Gate 2 (In-Sample Perm x{}):    p={:.4} ({} ms) | {}",
                    tag(res.gate2.passed),
                    res.gate2.permutations,
                    res.gate2.p_value,
                    res.gate2.elapsed_ms,
                    res.gate2.reason
                );
                println!(
                    "[{}] Gate 3 (Walk-Forward OOS):        Sharpe {:.2} | Return {:+.1}% | MaxDD -{:.1}%",
                    tag(res.gate3.passed),
                    res.gate3.oos_metrics.sharpe,
                    res.gate3.oos_metrics.total_return_pct,
                    res.gate3.oos_metrics.max_drawdown_pct
                );
                println!(
                    "[{}] Gate 4 (Walk-Forward Perm x{}): p={:.4} ({} ms) | {}",
                    tag(res.gate4.passed),
                    res.gate4.permutations,
                    res.gate4.p_value,
                    res.gate4.elapsed_ms,
                    res.gate4.reason
                );
                println!("--------------------------------------------------------------");
                println!("VERDICT: {} (total {} ms)", res.verdict, res.total_elapsed_ms);
                if let Some(ref html_path) = report {
                    println!("HTML dashboard written to: {}", html_path.display());
                }
            }
        }
        Commands::Paper {
            symbol,
            interval,
            strategy,
            p1,
            p2,
            capital,
            leverage,
            max_daily_loss_pct,
            poll_secs,
            max_ticks,
            ledger,
        } => {
            let kind = StrategyKind::parse(&strategy)?;
            let pcfg = PaperConfig {
                symbol,
                interval,
                params: StrategyParams { kind, p1, p2 },
                initial_capital: capital,
                leverage,
                fee_bps: 4.0,
                slippage_bps: 2.0,
                max_daily_loss_pct,
                poll_secs,
                max_ticks,
                ledger_path: ledger,
                cache_dir: cli.cache_dir,
            };
            run_paper_loop(pcfg).await?;
        }
        Commands::Mcp => {
            mcp::run_mcp_server(cli.cache_dir).await?;
        }
    }

    Ok(())
}
