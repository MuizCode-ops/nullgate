use crate::data::{bars_per_year, fetch_or_load_candles};
use crate::engine::{run_backtest, BacktestConfig};
use crate::gates::{run_four_gates, ValidationConfig};
use crate::strategy::{StrategyKind, StrategyParams};
use anyhow::Result;
use serde_json::{json, Value};
use std::path::PathBuf;
use tokio::io::{self, AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Lightweight JSON-RPC 2.0 stdio MCP server exposing deterministic backtest
/// and 4-gate permutation validation tools to AI agents (Antigravity, Claude, etc.).
pub async fn run_mcp_server(cache_dir: PathBuf) -> Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let id = req.get("id").cloned();
        let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");

        // Notifications have no id and expect no response
        if id.is_none() {
            continue;
        }

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "nullgate",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": [
                        {
                            "name": "run_backtest",
                            "description": "Run a deterministic single-strategy backtest with realistic fees and slippage on real public OHLCV candles.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "symbol": { "type": "string", "description": "Asset ticker, e.g. BTC, ETH, SOL" },
                                    "interval": { "type": "string", "description": "Candle interval: 15m, 1h, 4h, 1d" },
                                    "days": { "type": "integer", "description": "Lookback days (default 730)" },
                                    "strategy": { "type": "string", "description": "ema, donchian, zscore, or rsi" },
                                    "p1": { "type": "integer", "description": "Primary strategy parameter" },
                                    "p2": { "type": "integer", "description": "Secondary strategy parameter" },
                                    "fee_bps": { "type": "number", "description": "Per-side fee in bps (default 4.0)" },
                                    "slippage_bps": { "type": "number", "description": "Per-side slippage in bps (default 2.0)" }
                                },
                                "required": ["symbol", "interval", "strategy", "p1", "p2"]
                            }
                        },
                        {
                            "name": "validate_four_gates",
                            "description": "Run the full 4-gate validation pipeline (in-sample plateau, 1000-path bar permutation test, rolling walk-forward, and walk-forward permutation test).",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "symbol": { "type": "string", "description": "Asset ticker, e.g. BTC, ETH, SOL" },
                                    "interval": { "type": "string", "description": "Candle interval: 1h, 4h, 1d" },
                                    "days": { "type": "integer", "description": "Lookback days (default 1095)" },
                                    "strategy": { "type": "string", "description": "ema, donchian, zscore, or rsi" },
                                    "in_sample_perms": { "type": "integer", "description": "Gate 2 permutations (default 500)" },
                                    "wf_perms": { "type": "integer", "description": "Gate 4 permutations (default 200)" }
                                },
                                "required": ["symbol", "interval", "strategy"]
                            }
                        }
                    ]
                }
            }),
            "tools/call" => {
                let params = req.get("params").cloned().unwrap_or(Value::Null);
                let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                let result = handle_tool_call(&cache_dir, tool_name, &args).await;
                match result {
                    Ok(payload) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&payload)? }]
                        }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "isError": true,
                            "content": [{ "type": "text", "text": format!("Error: {e}") }]
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        let mut out = serde_json::to_string(&response)?;
        out.push('\n');
        stdout.write_all(out.as_bytes()).await?;
        stdout.flush().await?;
    }

    Ok(())
}

async fn handle_tool_call(cache_dir: &PathBuf, name: &str, args: &Value) -> Result<Value> {
    let symbol = args
        .get("symbol")
        .and_then(|v| v.as_str())
        .unwrap_or("BTC");
    let interval = args
        .get("interval")
        .and_then(|v| v.as_str())
        .unwrap_or("4h");
    let strategy_str = args
        .get("strategy")
        .and_then(|v| v.as_str())
        .unwrap_or("ema");
    let kind = StrategyKind::parse(strategy_str)?;

    match name {
        "run_backtest" => {
            let days = args.get("days").and_then(|v| v.as_u64()).unwrap_or(730);
            let p1 = args.get("p1").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
            let p2 = args.get("p2").and_then(|v| v.as_u64()).unwrap_or(50) as usize;
            let fee_bps = args.get("fee_bps").and_then(|v| v.as_f64()).unwrap_or(4.0);
            let slippage_bps = args
                .get("slippage_bps")
                .and_then(|v| v.as_f64())
                .unwrap_or(2.0);

            let series = fetch_or_load_candles(cache_dir, symbol, interval, days, false).await?;
            let cfg = BacktestConfig {
                fee_bps,
                slippage_bps,
                leverage: 1.0,
                bars_per_year: bars_per_year(interval),
            };
            let params = StrategyParams { kind, p1, p2 };
            let (metrics, _) = run_backtest(&series.candles, params, cfg, false);
            Ok(serde_json::to_value(metrics)?)
        }
        "validate_four_gates" => {
            let days = args.get("days").and_then(|v| v.as_u64()).unwrap_or(1095);
            let in_sample_perms = args
                .get("in_sample_perms")
                .and_then(|v| v.as_u64())
                .unwrap_or(500) as usize;
            let wf_perms = args
                .get("wf_perms")
                .and_then(|v| v.as_u64())
                .unwrap_or(200) as usize;

            let series = fetch_or_load_candles(cache_dir, symbol, interval, days, false).await?;
            let step_bars = ((30.0 * bars_per_year(interval)) / 365.25).round() as usize;
            let vcfg = ValidationConfig {
                backtest: BacktestConfig {
                    bars_per_year: bars_per_year(interval),
                    ..Default::default()
                },
                in_sample_perms,
                wf_perms,
                wf_step_bars: step_bars.max(15),
                seed: 42,
            };
            let report = run_four_gates(symbol, interval, kind, &series.candles, vcfg);
            Ok(json!({
                "symbol": report.symbol,
                "interval": report.interval,
                "strategy": report.strategy,
                "overall_passed": report.overall_passed,
                "verdict": report.verdict,
                "total_elapsed_ms": report.total_elapsed_ms,
                "gate1": { "passed": report.gate1.passed, "best_params": report.gate1.best_params, "sharpe": report.gate1.best_metrics.sharpe, "plateau_ratio": report.gate1.plateau_ratio, "reason": report.gate1.reason },
                "gate2": { "passed": report.gate2.passed, "p_value": report.gate2.p_value, "beaten": report.gate2.beaten_count, "permutations": report.gate2.permutations, "reason": report.gate2.reason },
                "gate3": { "passed": report.gate3.passed, "oos_sharpe": report.gate3.oos_metrics.sharpe, "oos_return_pct": report.gate3.oos_metrics.total_return_pct, "max_dd_pct": report.gate3.oos_metrics.max_drawdown_pct, "folds": report.gate3.folds, "reason": report.gate3.reason },
                "gate4": { "passed": report.gate4.passed, "p_value": report.gate4.p_value, "threshold_p": report.gate4.threshold_p, "beaten": report.gate4.beaten_count, "permutations": report.gate4.permutations, "reason": report.gate4.reason }
            }))
        }
        _ => anyhow::bail!("Unknown tool: {name}"),
    }
}
