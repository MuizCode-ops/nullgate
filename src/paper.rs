use crate::data::fetch_or_load_candles;
use crate::strategy::{generate_positions, StrategyParams};
use anyhow::{anyhow, Result};
use chrono::Utc;
use reqwest::Client;
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::time::sleep;

#[derive(Debug, Clone)]
pub struct PaperConfig {
    pub symbol: String,
    pub interval: String,
    pub params: StrategyParams,
    pub initial_capital: f64,
    pub leverage: f64,
    pub fee_bps: f64,
    pub slippage_bps: f64,
    pub max_daily_loss_pct: f64,
    pub poll_secs: u64,
    pub max_ticks: usize,
    pub ledger_path: PathBuf,
    pub cache_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaperTradeEvent {
    pub timestamp_utc: String,
    pub symbol: String,
    pub action: String,
    pub price: f64,
    pub position_after: i8,
    pub fee_usd: f64,
    pub realized_pnl_usd: f64,
    pub equity_usd: f64,
}

#[derive(Debug, Clone)]
pub struct PaperAccount {
    pub cash_equity: f64,
    pub day_start_equity: f64,
    pub position: i8,
    pub entry_price: f64,
    pub notional_usd: f64,
    pub leverage: f64,
    pub fee_bps: f64,
    pub slippage_bps: f64,
    pub max_daily_loss_pct: f64,
    pub halted: bool,
    pub halt_reason: Option<String>,
    pub trades_executed: usize,
}

impl PaperAccount {
    pub fn new(
        initial_capital: f64,
        leverage: f64,
        fee_bps: f64,
        slippage_bps: f64,
        max_daily_loss_pct: f64,
    ) -> Self {
        Self {
            cash_equity: initial_capital,
            day_start_equity: initial_capital,
            position: 0,
            entry_price: 0.0,
            notional_usd: 0.0,
            leverage,
            fee_bps,
            slippage_bps,
            max_daily_loss_pct,
            halted: false,
            halt_reason: None,
            trades_executed: 0,
        }
    }

    pub fn unrealized_pnl(&self, mark_price: f64) -> f64 {
        if self.position == 0 || self.entry_price <= 0.0 {
            return 0.0;
        }
        let price_change = (mark_price - self.entry_price) / self.entry_price;
        (self.position as f64) * self.notional_usd * price_change
    }

    pub fn total_equity(&self, mark_price: f64) -> f64 {
        (self.cash_equity + self.unrealized_pnl(mark_price)).max(0.0)
    }

    pub fn daily_drawdown_pct(&self, mark_price: f64) -> f64 {
        if self.day_start_equity <= 0.0 {
            return 0.0;
        }
        let eq = self.total_equity(mark_price);
        ((self.day_start_equity - eq) / self.day_start_equity * 100.0).max(0.0)
    }

    /// Checks daily loss limit; if breached, flattens open exposure and trips the kill switch.
    pub fn check_kill_switch(
        &mut self,
        symbol: &str,
        mark_price: f64,
    ) -> Option<PaperTradeEvent> {
        if self.halted {
            return None;
        }
        let dd = self.daily_drawdown_pct(mark_price);
        if dd >= self.max_daily_loss_pct {
            let event = self.rebalance(symbol, 0, mark_price, "KILL_SWITCH_FLATTEN");
            self.halted = true;
            self.halt_reason = Some(format!(
                "Daily loss limit breached: -{:.2}% (limit {:.2}%)",
                dd, self.max_daily_loss_pct
            ));
            return event;
        }
        None
    }

    /// Rebalances paper position toward `target_pos` (-1, 0, +1) with realistic fee + slippage.
    pub fn rebalance(
        &mut self,
        symbol: &str,
        target_pos: i8,
        mark_price: f64,
        reason_override: &str,
    ) -> Option<PaperTradeEvent> {
        if self.halted || target_pos == self.position || mark_price <= 0.0 {
            return None;
        }

        let cost_rate = (self.fee_bps + self.slippage_bps) / 10_000.0;
        let mut realized_pnl = 0.0;
        let mut total_fee = 0.0;

        // Close existing position if open
        if self.position != 0 {
            let pnl = self.unrealized_pnl(mark_price);
            let close_fee = self.notional_usd * cost_rate;
            self.cash_equity = (self.cash_equity + pnl - close_fee).max(0.0);
            realized_pnl += pnl;
            total_fee += close_fee;
            self.position = 0;
            self.entry_price = 0.0;
            self.notional_usd = 0.0;
        }

        // Open new position if requested
        if target_pos != 0 && self.cash_equity > 1.0 {
            let notional = self.cash_equity * self.leverage;
            let open_fee = notional * cost_rate;
            self.cash_equity = (self.cash_equity - open_fee).max(0.0);
            total_fee += open_fee;
            self.position = target_pos;
            self.entry_price = mark_price;
            self.notional_usd = notional;
            self.trades_executed += 1;
        }

        let action = if !reason_override.is_empty() {
            reason_override.to_string()
        } else {
            match self.position {
                1 => "ENTER_LONG".to_string(),
                -1 => "ENTER_SHORT".to_string(),
                _ => "FLATTEN".to_string(),
            }
        };

        Some(PaperTradeEvent {
            timestamp_utc: Utc::now().to_rfc3339(),
            symbol: symbol.to_uppercase(),
            action,
            price: mark_price,
            position_after: self.position,
            fee_usd: total_fee,
            realized_pnl_usd: realized_pnl,
            equity_usd: self.total_equity(mark_price),
        })
    }
}

async fn fetch_hyperliquid_mid(client: &Client, symbol: &str) -> Result<f64> {
    let coin = symbol
        .to_uppercase()
        .trim_end_matches("USDT")
        .trim_end_matches("USDC")
        .to_string();

    let resp = client
        .post("https://api.hyperliquid.xyz/info")
        .json(&json!({ "type": "allMids" }))
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Hyperliquid allMids HTTP {}", resp.status()));
    }
    let mids: HashMap<String, String> = resp.json().await?;
    let raw = mids
        .get(&coin)
        .ok_or_else(|| anyhow!("Coin '{coin}' not found in Hyperliquid allMids"))?;
    Ok(raw.parse::<f64>()?)
}

fn append_ledger(path: &Path, event: &PaperTradeEvent) -> Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{}", serde_json::to_string(event)?)?;
    Ok(())
}

pub async fn run_paper_loop(cfg: PaperConfig) -> Result<()> {
    let client = Client::builder().timeout(Duration::from_secs(15)).build()?;
    let mut account = PaperAccount::new(
        cfg.initial_capital,
        cfg.leverage,
        cfg.fee_bps,
        cfg.slippage_bps,
        cfg.max_daily_loss_pct,
    );

    println!("==============================================================");
    println!(
        "nullgate Live Paper Trader | {} {} | {}",
        cfg.symbol.to_uppercase(),
        cfg.interval,
        cfg.params
    );
    println!(
        "Virtual Capital: ${:.2} | Leverage: {:.1}x | Daily Kill Switch: -{:.1}%",
        cfg.initial_capital, cfg.leverage, cfg.max_daily_loss_pct
    );
    println!("Ledger: {}", cfg.ledger_path.display());
    println!("==============================================================");

    let mut tick = 0usize;
    loop {
        tick += 1;
        let series =
            fetch_or_load_candles(&cfg.cache_dir, &cfg.symbol, &cfg.interval, 30, true).await?;
        let mid_price = match fetch_hyperliquid_mid(&client, &cfg.symbol).await {
            Ok(p) => p,
            Err(_) => series
                .candles
                .last()
                .map(|c| c.close)
                .ok_or_else(|| anyhow!("No candle data available"))?,
        };

        if let Some(kill_evt) = account.check_kill_switch(&cfg.symbol, mid_price) {
            let _ = append_ledger(&cfg.ledger_path, &kill_evt);
            println!(
                "[HALT] {} | Equity: ${:.2}",
                account.halt_reason.as_deref().unwrap_or("Kill switch tripped"),
                kill_evt.equity_usd
            );
            break;
        }

        let positions = generate_positions(&series.candles, cfg.params);
        let target_pos = positions.last().copied().unwrap_or(0);
        if let Some(evt) = account.rebalance(&cfg.symbol, target_pos, mid_price, "") {
            let _ = append_ledger(&cfg.ledger_path, &evt);
            println!(
                "[{}] {} @ {:.4} | Pos: {} | Realized: {:+.2} | Equity: ${:.2}",
                evt.timestamp_utc,
                evt.action,
                evt.price,
                evt.position_after,
                evt.realized_pnl_usd,
                evt.equity_usd
            );
        } else {
            println!(
                "[tick {}] {} mid={:.4} | pos={} | uPnL={:+.2} | equity=${:.2} | dayDD=-{:.2}%",
                tick,
                cfg.symbol.to_uppercase(),
                mid_price,
                account.position,
                account.unrealized_pnl(mid_price),
                account.total_equity(mid_price),
                account.daily_drawdown_pct(mid_price)
            );
        }

        if cfg.max_ticks > 0 && tick >= cfg.max_ticks {
            println!("Completed {} paper ticks. Exiting cleanly.", tick);
            break;
        }

        sleep(Duration::from_secs(cfg.poll_secs.max(5))).await;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paper_kill_switch_flattens_and_halts_on_daily_loss() {
        let mut acct = PaperAccount::new(1000.0, 2.0, 4.0, 2.0, 3.0);
        let entry = acct.rebalance("BTC", 1, 100.0, "").expect("should enter long");
        assert_eq!(entry.position_after, 1);

        // 2% drop at 2x leverage = ~4% equity drop -> breaches 3.0% daily kill switch
        let kill = acct.check_kill_switch("BTC", 98.0);
        assert!(kill.is_some());
        assert!(acct.halted);
        assert_eq!(acct.position, 0);

        // Further orders must be blocked while halted
        assert!(acct.rebalance("BTC", 1, 98.0, "").is_none());
    }
}
