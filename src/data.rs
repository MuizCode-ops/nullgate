use anyhow::{anyhow, Context, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Candle {
    pub timestamp_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandleSeries {
    pub symbol: String,
    pub interval: String,
    pub source: String,
    pub candles: Vec<Candle>,
}

pub fn interval_ms(interval: &str) -> Result<i64> {
    match interval {
        "1m" => Ok(60_000),
        "5m" => Ok(5 * 60_000),
        "15m" => Ok(15 * 60_000),
        "1h" => Ok(60 * 60_000),
        "4h" => Ok(4 * 60 * 60_000),
        "1d" => Ok(24 * 60 * 60_000),
        _ => Err(anyhow!(
            "Unsupported interval '{interval}'. Supported: 1m, 5m, 15m, 1h, 4h, 1d"
        )),
    }
}

pub fn bars_per_year(interval: &str) -> f64 {
    let ms = interval_ms(interval).unwrap_or(4 * 3_600_000) as f64;
    (365.25 * 24.0 * 3_600_000.0) / ms
}

pub fn cache_path(cache_dir: &Path, symbol: &str, interval: &str, days: u64) -> PathBuf {
    let clean_sym = symbol.to_uppercase().replace(['/', ':'], "_");
    cache_dir.join(format!("{clean_sym}_{interval}_{days}d.json"))
}

pub async fn fetch_or_load_candles(
    cache_dir: &Path,
    symbol: &str,
    interval: &str,
    days: u64,
    force_refresh: bool,
) -> Result<CandleSeries> {
    let path = cache_path(cache_dir, symbol, interval, days);
    if !force_refresh && path.exists() {
        let raw = fs::read_to_string(&path)
            .with_context(|| format!("Failed to read cache {}", path.display()))?;
        let series: CandleSeries = serde_json::from_str(&raw)?;
        if !series.candles.is_empty() {
            return Ok(series);
        }
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_millis() as i64;
    let start_ms = now_ms - (days as i64) * 24 * 60 * 60 * 1000;

    // Try Binance public futures/spot klines first (deep multi-year history),
    // then fall back to Hyperliquid public candleSnapshot API.
    let (source, candles) = match fetch_binance_klines(&client, symbol, interval, start_ms, now_ms).await {
        Ok(c) if c.len() >= 100 => ("binance-public".to_string(), c),
        _ => {
            let hl = fetch_hyperliquid_candles(&client, symbol, interval, start_ms, now_ms)
                .await
                .context("Both Binance and Hyperliquid public candle fetches failed")?;
            ("hyperliquid-public".to_string(), hl)
        }
    };

    if candles.len() < 50 {
        return Err(anyhow!(
            "Fetched only {} candles for {symbol} ({interval}); need at least 50 bars",
            candles.len()
        ));
    }

    let series = CandleSeries {
        symbol: symbol.to_uppercase(),
        interval: interval.to_string(),
        source,
        candles,
    };

    fs::create_dir_all(cache_dir)?;
    fs::write(&path, serde_json::to_string(&series)?)?;

    Ok(series)
}

async fn fetch_binance_klines(
    client: &Client,
    symbol: &str,
    interval: &str,
    start_ms: i64,
    end_ms: i64,
) -> Result<Vec<Candle>> {
    let pair = if symbol.to_uppercase().ends_with("USDT") {
        symbol.to_uppercase()
    } else {
        format!("{}USDT", symbol.to_uppercase())
    };
    let step_ms = interval_ms(interval)?;
    let mut cursor = start_ms;
    let mut all = Vec::new();

    // Paginate 1000 bars per request (Binance public endpoint, no API key needed)
    for _ in 0..40 {
        if cursor >= end_ms {
            break;
        }
        let url = format!(
            "https://api.binance.com/api/v3/klines?symbol={pair}&interval={interval}&startTime={cursor}&endTime={end_ms}&limit=1000"
        );
        let resp = client.get(&url).send().await?;
        if !resp.status().is_success() {
            return Err(anyhow!("Binance HTTP {}", resp.status()));
        }
        let rows: Vec<Vec<serde_json::Value>> = resp.json().await?;
        if rows.is_empty() {
            break;
        }
        let mut last_ts = cursor;
        for row in &rows {
            if row.len() < 6 {
                continue;
            }
            let ts = row[0].as_i64().unwrap_or(0);
            let open = parse_f64(&row[1]);
            let high = parse_f64(&row[2]);
            let low = parse_f64(&row[3]);
            let close = parse_f64(&row[4]);
            let volume = parse_f64(&row[5]);
            if open > 0.0 && close > 0.0 {
                all.push(Candle {
                    timestamp_ms: ts,
                    open,
                    high,
                    low,
                    close,
                    volume,
                });
                last_ts = ts;
            }
        }
        if rows.len() < 1000 || last_ts <= cursor {
            break;
        }
        cursor = last_ts + step_ms;
    }

    all.sort_by_key(|c| c.timestamp_ms);
    all.dedup_by_key(|c| c.timestamp_ms);
    Ok(all)
}

#[derive(Deserialize)]
struct HlCandle {
    t: i64,
    o: String,
    h: String,
    l: String,
    c: String,
    v: String,
}

async fn fetch_hyperliquid_candles(
    client: &Client,
    symbol: &str,
    interval: &str,
    start_ms: i64,
    end_ms: i64,
) -> Result<Vec<Candle>> {
    let coin = symbol
        .to_uppercase()
        .trim_end_matches("USDT")
        .trim_end_matches("USDC")
        .to_string();

    let body = json!({
        "type": "candleSnapshot",
        "req": {
            "coin": coin,
            "interval": interval,
            "startTime": start_ms,
            "endTime": end_ms
        }
    });

    let resp = client
        .post("https://api.hyperliquid.xyz/info")
        .json(&body)
        .send()
        .await?;
    if !resp.status().is_success() {
        return Err(anyhow!("Hyperliquid HTTP {}", resp.status()));
    }

    let raw: Vec<HlCandle> = resp.json().await?;
    let mut out: Vec<Candle> = raw
        .into_iter()
        .filter_map(|r| {
            let open = r.o.parse::<f64>().ok()?;
            let high = r.h.parse::<f64>().ok()?;
            let low = r.l.parse::<f64>().ok()?;
            let close = r.c.parse::<f64>().ok()?;
            let volume = r.v.parse::<f64>().ok().unwrap_or(0.0);
            if open > 0.0 && close > 0.0 {
                Some(Candle {
                    timestamp_ms: r.t,
                    open,
                    high,
                    low,
                    close,
                    volume,
                })
            } else {
                None
            }
        })
        .collect();

    out.sort_by_key(|c| c.timestamp_ms);
    out.dedup_by_key(|c| c.timestamp_ms);
    Ok(out)
}

fn parse_f64(val: &serde_json::Value) -> f64 {
    val.as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| val.as_f64())
        .unwrap_or(0.0)
}
