use crate::data::Candle;
use crate::gates::ValidationReport;
use anyhow::Result;
use chrono::DateTime;
use serde_json::json;
use std::fs;
use std::path::Path;

const DESK_CSS: &str = include_str!("assets/desk.css");
const DESK_JS: &str = include_str!("assets/desk.js");

fn fmt_date_short(ts_ms: i64) -> String {
    DateTime::from_timestamp_millis(ts_ms)
        .map(|dt| dt.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| "N/A".to_string())
}

fn fmt_datetime(ts_ms: i64) -> String {
    DateTime::from_timestamp_millis(ts_ms)
        .map(|dt| dt.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "N/A".to_string())
}

pub fn write_html_report(report: &ValidationReport, path: &Path) -> Result<()> {
    let verdict_tag = if report.overall_passed {
        "SURVIVED ALL 4 GATES"
    } else {
        "REJECTED: DO NOT DEPLOY"
    };
    let verdict_cls = if report.overall_passed { "pass" } else { "fail" };

    let gates_passed = [
        report.gate1.passed,
        report.gate2.passed,
        report.gate3.passed,
        report.gate4.passed,
    ]
    .iter()
    .filter(|&&p| p)
    .count();
    let pass_bar_pct = (gates_passed as f64 / 4.0) * 100.0;
    let alpha_pct = report.gate3.oos_metrics.total_return_pct - report.gate3.oos_buy_hold_return_pct;

    let candle_svg = build_candlestick_svg(&report.gate3.oos_candles, &report.gate3.oos_positions);
    let eq_svg = build_equity_svg(
        &report.gate3.oos_equity,
        &report.gate3.oos_buy_hold_equity,
        &report.gate3.oos_timestamps_ms,
    );
    let g2_hist = build_histogram_svg(&report.gate2.permuted_sharpes, report.gate2.real_sharpe);
    let g4_hist = build_histogram_svg(&report.gate4.permuted_sharpes, report.gate4.real_wf_sharpe);

    let sweep_vals: Vec<f64> = report.gate1.sweep.iter().map(|m| m.sharpe).collect();
    let spark_g1 = build_sparkline_svg(&sweep_vals, report.gate1.passed);
    let spark_g2 = build_sparkline_svg(
        &report.gate2.permuted_sharpes[..report.gate2.permuted_sharpes.len().min(64)],
        report.gate2.passed,
    );
    let spark_g3 = build_sparkline_svg(&report.gate3.oos_equity, report.gate3.passed);
    let spark_g4 = build_sparkline_svg(
        &report.gate4.permuted_sharpes[..report.gate4.permuted_sharpes.len().min(64)],
        report.gate4.passed,
    );

    let mut right_rows = String::new();
    for (idx, m) in report.gate1.sweep.iter().take(5).enumerate() {
        let ret_cls = if m.total_return_pct >= 0.0 { "pass" } else { "fail" };
        let rank_cls = if idx == 0 { "teal" } else { "muted-pill" };
        right_rows.push_str(&format!(
            "<div class='cand-row'>\
               <div class='cand-top'>\
                 <span class='mono cand-name'>{params}</span>\
                 <span class='pill {rank_cls}'>#{rank}</span>\
               </div>\
               <div class='cand-mid'>\
                 <span class='mono {ret_cls}' style='font-size:15px;font-weight:700;'>{ret:+.2}%</span>\
                 <span class='mono' style='font-size:11px;color:var(--muted);'>S {sharpe:.2}</span>\
               </div>\
               <div class='cand-sub mono'>PF {pf:.2} · DD -{dd:.1}% · {trades} trades</div>\
             </div>\n",
            params = m.params,
            rank = idx + 1,
            ret = m.total_return_pct,
            sharpe = m.sharpe,
            pf = m.profit_factor,
            dd = m.max_drawdown_pct,
            trades = m.num_trades,
        ));
    }

    let mut sweep_rows = String::new();
    for m in report.gate1.sweep.iter().take(15) {
        let ret_cls = if m.total_return_pct >= 0.0 { "pass" } else { "fail" };
        sweep_rows.push_str(&format!(
            "<tr data-ret='{:.6}' data-sharpe='{:.6}' data-pf='{:.6}' data-dd='{:.6}' data-trades='{}'>\
               <td class='mono'>{params}</td>\
               <td class='mono num {ret_cls}'>{ret:+.2}%</td>\
               <td class='mono num'>{sharpe:.2}</td>\
               <td class='mono num'>{pf:.2}</td>\
               <td class='mono num fail'>-{dd:.1}%</td>\
               <td class='mono num'>{trades}</td>\
             </tr>\n",
            m.total_return_pct,
            m.sharpe,
            m.profit_factor,
            m.max_drawdown_pct,
            m.num_trades,
            params = m.params,
            ret = m.total_return_pct,
            sharpe = m.sharpe,
            pf = m.profit_factor,
            dd = m.max_drawdown_pct,
            trades = m.num_trades,
        ));
    }

    let decision_log = build_decision_log(report);

    let ring_sample: Vec<f64> = report
        .gate2
        .permuted_sharpes
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .take(360)
        .collect();
    let candle_js: Vec<serde_json::Value> = report
        .gate3
        .oos_candles
        .iter()
        .map(|c| {
            json!({
                "dt": fmt_datetime(c.timestamp_ms),
                "o": c.open,
                "h": c.high,
                "l": c.low,
                "c": c.close
            })
        })
        .collect();
    let eq_dates: Vec<String> = report
        .gate3
        .oos_timestamps_ms
        .iter()
        .map(|&ts| fmt_date_short(ts))
        .collect();

    let payload = json!({
        "candles": candle_js,
        "positions": report.gate3.oos_positions,
        "equity": report.gate3.oos_equity,
        "buyHold": report.gate3.oos_buy_hold_equity,
        "eqDates": eq_dates,
        "ringPerms": ring_sample,
        "realSharpe": report.gate1.best_metrics.sharpe,
        "overallPassed": report.overall_passed,
        "coreTitle": format!("{} · NG", report.symbol),
        "coreSub": if report.overall_passed { "EDGE VERIFIED" } else { "NOISE KILLED" },
        "coreMeta": format!("p={:.4}", report.gate2.p_value),
        "orbitNodes": [
            { "label": "G1", "ok": report.gate1.passed },
            { "label": "G2", "ok": report.gate2.passed },
            { "label": "G3", "ok": report.gate3.passed },
            { "label": "G4", "ok": report.gate4.passed }
        ]
    });

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<link rel="preconnect" href="https://fonts.googleapis.com" />
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin />
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500;600&family=Instrument+Sans:wght@400;500;600;700&display=swap" />
<title>NULLGATE // {symbol} {interval} {strategy}</title>
<style>{css}</style>
</head>
<body>
<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark mono" aria-hidden="true">NG</div>
      <div>
        <h1><span class="teal">nullgate</span> Quant Lab</h1>
        <div class="brand-sub">4-Gate Monte Carlo Permutation Validator · <span class="mono">{symbol} {interval}</span> · {strategy}</div>
      </div>
    </div>
    <div class="top-stats">
      <div><span class="ts-lbl">Gate 2 p-value</span><span class="ts-val mono {g2_cls}">{g2_p:.4}</span></div>
      <div><span class="ts-lbl">OOS Sharpe</span><span class="ts-val mono {g3_cls}">{g3_sharpe:.2}</span></div>
      <div><span class="ts-lbl">Alpha vs B&amp;H</span><span class="ts-val mono {alpha_cls}">{alpha_pct:+.1}%</span></div>
      <div><span class="ts-lbl">Runtime</span><span class="ts-val mono teal">{elapsed} ms</span></div>
    </div>
  </header>

  <div class="ribbon mono" role="status">
    <span class="pill {verdict_cls}">{verdict_tag}</span>
    <span>BEST: {g1_best} ({g1_ret:+.1}%)</span>
    <span>|</span>
    <span>PLATEAU: {g1_plat:.0}% OF {g1_grid}</span>
    <span>|</span>
    <span>OOS BUY &amp; HOLD: {g3_bh:+.1}%</span>
  </div>

  <section class="kpi-row" aria-label="Primary metrics">
    <div class="kpi-cell">
      <div class="kicker mono"><span>OUT-OF-SAMPLE WALK-FORWARD RETURN</span><span>{g3_bars} UNSEEN BARS</span></div>
      <div class="hero-num mono {g3_ret_cls}">{g3_ret:+.2}%</div>
      <div class="meta-line mono">
        <span>Buy &amp; Hold: <strong class="gold">{g3_bh:+.2}%</strong></span>
        <span>Alpha: <strong class="{alpha_cls}">{alpha_pct:+.2}%</strong></span>
        <span>Max DD: <strong class="fail">-{g3_dd:.1}%</strong></span>
      </div>
    </div>
    <div class="kpi-cell">
      <div class="kicker mono"><span>4-GATE SURVIVAL RATIO</span><span>SEQUENTIAL STATISTICAL FILTER</span></div>
      <div class="split-nums mono">
        <div><span class="split-big pass">{gates_passed}</span> <span style="font-size:11px;color:var(--muted)">PASSED</span></div>
        <div><span class="split-big fail">{gates_failed}</span> <span style="font-size:11px;color:var(--muted)">FAILED</span></div>
      </div>
      <div class="ratio-track" aria-hidden="true"><div class="ratio-fill" style="width:{pass_bar_pct:.1}%"></div></div>
      <div class="meta-line mono">
        <span>Gate 2: {g2_beat}/{g2_n} noise beat real</span>
        <span>Gate 4: {g4_beat}/{g4_n} noise beat OOS</span>
      </div>
    </div>
  </section>

  <section class="stage-wrap" aria-label="3D orbital permutation field">
    <div class="kicker mono" style="margin-bottom:4px;">
      <span>ORBITAL PERMUTATION FIELD · {g2_n} IN-SAMPLE · {g4_n} WALK-FORWARD</span>
      <span class="{verdict_cls}">{verdict_tag}</span>
    </div>
    <div class="stage">
      <div class="spark-col">
        <div class="spark-row">
          <div class="spark-head mono"><span>01 PLATEAU</span><span class="{g1_cls}">S {g1_sharpe:.2}</span></div>
          {spark_g1}
        </div>
        <div class="spark-row">
          <div class="spark-head mono"><span>02 PERM x{g2_n}</span><span class="{g2_cls}">p={g2_p:.4}</span></div>
          {spark_g2}
        </div>
        <div class="spark-row">
          <div class="spark-head mono"><span>03 WALK-FWD</span><span class="{g3_cls}">{g3_ret:+.1}%</span></div>
          {spark_g3}
        </div>
        <div class="spark-row">
          <div class="spark-head mono"><span>04 WF PERM</span><span class="{g4_cls}">p={g4_p:.4}</span></div>
          {spark_g4}
        </div>
      </div>

      <div class="ring-stage">
        <canvas id="ringCanvas" role="img" aria-label="3D volumetric Monte Carlo permutation torus"></canvas>
        <div class="ring-controls">
          <button type="button" class="ctrl-btn mono" id="toggleRingBtn">Pause Orbit</button>
          <span class="mono" style="font-size:10.5px;color:var(--muted);">Emerald fibers = beat random · Rose = beaten by noise</span>
        </div>
      </div>

      <div class="cand-col">
        <div class="kicker mono" style="margin-bottom:2px;"><span>TOP TESTED SETTINGS</span></div>
        {right_rows}
      </div>
    </div>
  </section>

  <section class="bottom-row" aria-label="Decision log and interactive charts">
    <div class="bottom-cell">
      <div class="kicker mono"><span>DECISION LOG · NULLGATE</span><span>DETERMINISTIC AUDIT</span></div>
      <ul class="log-list mono">{decision_log}</ul>
    </div>

    <div class="bottom-cell">
      <div class="tab-bar" role="tablist" aria-label="Analysis views">
        <button type="button" class="tab-btn" role="tab" aria-selected="true" data-tab="pane-chart">Chart</button>
        <button type="button" class="tab-btn" role="tab" aria-selected="false" data-tab="pane-eq">Equity</button>
        <button type="button" class="tab-btn" role="tab" aria-selected="false" data-tab="pane-perm">Permutations</button>
        <button type="button" class="tab-btn" role="tab" aria-selected="false" data-tab="pane-sweep">Sweep</button>
      </div>

      <div id="pane-chart" class="tab-pane active" role="tabpanel">
        <div class="readout mono" id="candleReadout">Hover any candle to inspect OHLC price and walk-forward position (L = long, S = short).</div>
        {candle_svg}
      </div>

      <div id="pane-eq" class="tab-pane" role="tabpanel">
        <div class="readout mono" id="eqReadout">Hover equity curve to compare Strategy vs Buy &amp; Hold (dashed gold line).</div>
        {eq_svg}
      </div>

      <div id="pane-perm" class="tab-pane" role="tabpanel">
        <div class="readout mono">Gold line = real strategy Sharpe. Further right past the slate noise bars means stronger edge.</div>
        <div class="hist-pair">
          <div>
            <div class="readout mono gold">Gate 2 ({g2_n} shuffles) · p = {g2_p:.4}</div>
            {g2_hist}
          </div>
          <div>
            <div class="readout mono gold">Gate 4 ({g4_n} WF shuffles) · p = {g4_p:.4}</div>
            {g4_hist}
          </div>
        </div>
      </div>

      <div id="pane-sweep" class="tab-pane" role="tabpanel">
        <div class="readout mono">Click any column header to sort tested parameter settings.</div>
        <div class="table-scroll">
          <table class="sortable">
            <thead>
              <tr>
                <th>Params</th>
                <th class="num"><button type="button" class="sort-btn" data-key="ret">Return</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="sharpe">Sharpe</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="pf">PF</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="dd">MaxDD</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="trades">Trades</button></th>
              </tr>
            </thead>
            <tbody>{sweep_rows}</tbody>
          </table>
        </div>
      </div>
    </div>
  </section>

  <footer class="mono">
    <span>NULLGATE · Deterministic Parallel Rust (Rayon) Validation Engine</span>
    <span>Research &amp; simulation only, not financial advice</span>
  </footer>
</div>

<script>window.NULLGATE_DATA = {payload};</script>
<script>{js}</script>
</body>
</html>"#,
        css = DESK_CSS,
        js = DESK_JS,
        payload = payload,
        symbol = report.symbol,
        interval = report.interval,
        strategy = report.strategy,
        elapsed = report.total_elapsed_ms,
        verdict_tag = verdict_tag,
        verdict_cls = verdict_cls,
        g1_cls = if report.gate1.passed { "pass" } else { "fail" },
        g2_cls = if report.gate2.passed { "pass" } else { "fail" },
        g3_cls = if report.gate3.passed { "pass" } else { "fail" },
        g4_cls = if report.gate4.passed { "pass" } else { "fail" },
        g3_ret_cls = if report.gate3.oos_metrics.total_return_pct >= 0.0 { "pass" } else { "fail" },
        alpha_cls = if alpha_pct >= 0.0 { "pass" } else { "fail" },
        alpha_pct = alpha_pct,
        g1_best = report.gate1.best_params,
        g1_ret = report.gate1.best_metrics.total_return_pct,
        g1_sharpe = report.gate1.best_metrics.sharpe,
        g1_plat = report.gate1.plateau_ratio * 100.0,
        g1_grid = report.gate1.grid_size,
        g2_p = report.gate2.p_value,
        g2_beat = report.gate2.beaten_count,
        g2_n = report.gate2.permutations,
        g3_sharpe = report.gate3.oos_metrics.sharpe,
        g3_ret = report.gate3.oos_metrics.total_return_pct,
        g3_bh = report.gate3.oos_buy_hold_return_pct,
        g3_dd = report.gate3.oos_metrics.max_drawdown_pct,
        g3_bars = report.gate3.oos_bars,
        g4_p = report.gate4.p_value,
        g4_beat = report.gate4.beaten_count,
        g4_n = report.gate4.permutations,
        gates_passed = gates_passed,
        gates_failed = 4 - gates_passed,
        pass_bar_pct = pass_bar_pct,
        spark_g1 = spark_g1,
        spark_g2 = spark_g2,
        spark_g3 = spark_g3,
        spark_g4 = spark_g4,
        right_rows = right_rows,
        decision_log = decision_log,
        candle_svg = candle_svg,
        eq_svg = eq_svg,
        g2_hist = g2_hist,
        g4_hist = g4_hist,
        sweep_rows = sweep_rows,
    );

    fs::write(path, html)?;
    Ok(())
}

/// Generates a Multi-Coin Parallel Scan Desk report where every scanned coin orbits
/// the central 3D torus and is ranked side-by-side with Buy & Hold alpha.
pub fn write_multi_coin_report(reports: &[ValidationReport], path: &Path) -> Result<()> {
    if reports.is_empty() {
        return Ok(());
    }
    let survivors = reports.iter().filter(|r| r.overall_passed).count();
    let total_ms: u128 = reports.iter().map(|r| r.total_elapsed_ms).sum();
    let avg_oos: f64 = reports
        .iter()
        .map(|r| r.gate3.oos_metrics.total_return_pct)
        .sum::<f64>()
        / reports.len() as f64;
    let best = &reports[0];

    let max_abs_ret = reports
        .iter()
        .map(|r| r.gate3.oos_metrics.total_return_pct.abs())
        .fold(10.0_f64, f64::max);

    let mut coin_rows = String::new();
    let mut right_cards = String::new();
    let mut log_items = String::new();

    for (idx, r) in reports.iter().enumerate() {
        let gp = [r.gate1.passed, r.gate2.passed, r.gate3.passed, r.gate4.passed]
            .iter()
            .filter(|&&p| p)
            .count();
        let ret = r.gate3.oos_metrics.total_return_pct;
        let bh = r.gate3.oos_buy_hold_return_pct;
        let alpha = ret - bh;
        let ret_cls = if ret >= 0.0 { "pass" } else { "fail" };
        let alpha_cls = if alpha >= 0.0 { "pass" } else { "fail" };
        let badge_cls = if r.overall_passed { "pass" } else { "fail" };
        let badge_txt = if r.overall_passed { "PASS" } else { "FAIL" };
        let bar_w = ((ret.abs() / max_abs_ret) * 100.0).clamp(4.0, 100.0);
        let bar_col = if ret >= 0.0 { "#34d399" } else { "#fb7185" };

        coin_rows.push_str(&format!(
            "<tr data-ret='{ret:.6}' data-sharpe='{sh:.6}' data-bh='{bh:.6}' data-alpha='{alpha:.6}' data-p2='{p2:.6}'>\
               <td class='mono'><strong>{sym}</strong></td>\
               <td><span class='pill {badge_cls}'>{badge_txt} ({gp}/4)</span></td>\
               <td class='mono num {ret_cls}'>{ret:+.1}%<span class='coin-bar-track'><span class='coin-bar-fill' style='width:{bar_w:.0}%;background:{bar_col}'></span></span></td>\
               <td class='mono num gold'>{bh:+.1}%</td>\
               <td class='mono num {alpha_cls}'>{alpha:+.1}%</td>\
               <td class='mono num'>{sh:.2}</td>\
               <td class='mono num'>{p2:.4}</td>\
             </tr>\n",
            sym = r.symbol,
            sh = r.gate3.oos_metrics.sharpe,
            p2 = r.gate2.p_value,
        ));

        if idx < 5 {
            right_cards.push_str(&format!(
                "<div class='cand-row'>\
                   <div class='cand-top'>\
                     <span class='mono cand-name'>{sym} ({best_p})</span>\
                     <span class='pill {badge_cls}'>{gp}/4</span>\
                   </div>\
                   <div class='cand-mid'>\
                     <span class='mono {ret_cls}' style='font-size:15px;font-weight:700;'>{ret:+.1}% OOS</span>\
                     <span class='mono' style='font-size:11px;color:var(--muted);'>p={p2:.3}</span>\
                   </div>\
                   <div class='cand-sub mono'>B&amp;H {bh:+.1}% · Alpha {alpha:+.1}% · DD -{dd:.1}%</div>\
                 </div>\n",
                sym = r.symbol,
                best_p = r.gate1.best_params,
                p2 = r.gate2.p_value,
                dd = r.gate3.oos_metrics.max_drawdown_pct,
            ));
        }

        log_items.push_str(&format!(
            "<li class='log-line'>\
               <span class='pill {badge_cls}'>{sym}</span>\
               <span>{verdict}</span>\
               <span class='{ret_cls}'>{ret:+.1}%</span>\
             </li>\n",
            sym = r.symbol,
            verdict = r.verdict,
        ));
    }

    let orbit_nodes: Vec<serde_json::Value> = reports
        .iter()
        .map(|r| json!({ "label": r.symbol, "ok": r.overall_passed }))
        .collect();
    let ring_sample: Vec<f64> = best
        .gate2
        .permuted_sharpes
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .take(360)
        .collect();

    let payload = json!({
        "ringPerms": ring_sample,
        "realSharpe": best.gate1.best_metrics.sharpe,
        "overallPassed": survivors > 0,
        "coreTitle": format!("{} COINS", reports.len()),
        "coreSub": format!("{survivors} SURVIVED"),
        "coreMeta": format!("{}ms", total_ms),
        "orbitNodes": orbit_nodes,
        "equity": best.gate3.oos_equity,
        "buyHold": best.gate3.oos_buy_hold_equity,
        "eqDates": best.gate3.oos_timestamps_ms.iter().map(|&ts| fmt_date_short(ts)).collect::<Vec<_>>()
    });

    let eq_svg = build_equity_svg(
        &best.gate3.oos_equity,
        &best.gate3.oos_buy_hold_equity,
        &best.gate3.oos_timestamps_ms,
    );
    let spark_row_html: String = reports
        .iter()
        .take(4)
        .map(|r| {
            let cls = if r.gate3.oos_metrics.total_return_pct >= 0.0 {
                "pass"
            } else {
                "fail"
            };
            format!(
                "<div class='spark-row'>\
                   <div class='spark-head mono'><span>{}</span><span class='{cls}'>{ret:+.1}%</span></div>\
                   {}\
                 </div>",
                r.symbol,
                build_sparkline_svg(&r.gate3.oos_equity, r.overall_passed),
                ret = r.gate3.oos_metrics.total_return_pct
            )
        })
        .collect();

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<link rel="preconnect" href="https://fonts.googleapis.com" />
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin />
<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500;600&family=Instrument+Sans:wght@400;500;600;700&display=swap" />
<title>NULLGATE // MULTI-COIN SCANNER ({strategy} {interval})</title>
<style>{css}</style>
</head>
<body>
<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark mono" aria-hidden="true">NG</div>
      <div>
        <h1><span class="teal">nullgate</span> Multi-Coin Scanner</h1>
        <div class="brand-sub">{n_coins} markets · <span class="mono">{interval}</span> · {strategy} · Parallel 4-gate validation</div>
      </div>
    </div>
    <div class="top-stats">
      <div><span class="ts-lbl">Survivors</span><span class="ts-val mono {surv_cls}">{survivors}/{n_coins}</span></div>
      <div><span class="ts-lbl">Avg OOS Return</span><span class="ts-val mono {avg_cls}">{avg_oos:+.1}%</span></div>
      <div><span class="ts-lbl">Top Asset</span><span class="ts-val mono teal">{top_sym}</span></div>
      <div><span class="ts-lbl">Total Time</span><span class="ts-val mono teal">{total_ms} ms</span></div>
    </div>
  </header>

  <section class="stage-wrap" aria-label="Multi-coin orbital field">
    <div class="kicker mono" style="margin-bottom:4px;">
      <span>MULTI-ASSET ORBITAL FIELD · ALL {n_coins} MARKETS</span>
      <span class="teal">{strategy} · {interval}</span>
    </div>
    <div class="stage">
      <div class="spark-col">{spark_row_html}</div>
      <div class="ring-stage">
        <canvas id="ringCanvas" role="img" aria-label="Multi-coin 3D orbital permutation field"></canvas>
        <div class="ring-controls">
          <button type="button" class="ctrl-btn mono" id="toggleRingBtn">Pause Orbit</button>
          <span class="mono" style="font-size:10.5px;color:var(--muted);">Orbiting nodes = scanned markets (green = passed all 4 gates)</span>
        </div>
      </div>
      <div class="cand-col">
        <div class="kicker mono" style="margin-bottom:2px;"><span>RANKED MARKETS</span></div>
        {right_cards}
      </div>
    </div>
  </section>

  <section class="bottom-row" aria-label="Scan audit and coin comparison">
    <div class="bottom-cell">
      <div class="kicker mono"><span>SCAN VERDICT LOG</span><span>{n_coins} MARKETS</span></div>
      <ul class="log-list mono">{log_items}</ul>
    </div>
    <div class="bottom-cell">
      <div class="tab-bar" role="tablist">
        <button type="button" class="tab-btn mono" role="tab" aria-selected="true" data-tab="pane-coins">COINS</button>
        <button type="button" class="tab-btn mono" role="tab" aria-selected="false" data-tab="pane-eq">TOP EQUITY</button>
      </div>
      <div id="pane-coins" class="tab-pane active" role="tabpanel">
        <div class="readout mono">Click column headers to sort markets by OOS Return, Buy &amp; Hold, Alpha, or Sharpe.</div>
        <div class="table-scroll">
          <table class="sortable">
            <thead>
              <tr>
                <th>Coin</th>
                <th>Gates</th>
                <th class="num"><button type="button" class="sort-btn" data-key="ret">OOS Ret</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="bh">Buy &amp; Hold</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="alpha">Alpha</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="sharpe">Sharpe</button></th>
                <th class="num"><button type="button" class="sort-btn" data-key="p2">G2 p-val</button></th>
              </tr>
            </thead>
            <tbody>{coin_rows}</tbody>
          </table>
        </div>
      </div>
      <div id="pane-eq" class="tab-pane" role="tabpanel">
        <div class="readout mono" id="eqReadout">Top market ({top_sym}) Strategy vs Buy &amp; Hold (dashed gold).</div>
        {eq_svg}
      </div>
    </div>
  </section>

  <footer class="mono">
    <span>NULLGATE · Multi-Coin Parallel Rust Scanner</span>
    <span>Research &amp; simulation only, not financial advice</span>
  </footer>
</div>

<script>window.NULLGATE_DATA = {payload};</script>
<script>{js}</script>
</body>
</html>"#,
        css = DESK_CSS,
        js = DESK_JS,
        payload = payload,
        strategy = best.strategy,
        interval = best.interval,
        n_coins = reports.len(),
        survivors = survivors,
        surv_cls = if survivors > 0 { "pass" } else { "fail" },
        avg_oos = avg_oos,
        avg_cls = if avg_oos >= 0.0 { "pass" } else { "fail" },
        top_sym = best.symbol,
        total_ms = total_ms,
        spark_row_html = spark_row_html,
        right_cards = right_cards,
        log_items = log_items,
        coin_rows = coin_rows,
        eq_svg = eq_svg,
    );

    fs::write(path, html)?;
    Ok(())
}

fn build_decision_log(report: &ValidationReport) -> String {
    let item = |tag: &str, cls: &str, msg: String, right: String| -> String {
        format!(
            "<li class='log-line'>\
               <span class='pill {cls}'>{tag}</span>\
               <span>{msg}</span>\
               <span class='{cls}'>{right}</span>\
             </li>\n"
        )
    };

    let mut out = String::new();
    out.push_str(&item(
        "DATA",
        "teal",
        format!(
            "Loaded {} bars of {} ({}) for {} strategy",
            report.total_bars, report.symbol, report.interval, report.strategy
        ),
        "OK".to_string(),
    ));
    out.push_str(&item(
        "GATE1",
        if report.gate1.passed { "pass" } else { "fail" },
        report.gate1.reason.clone(),
        format!("S {:.2}", report.gate1.best_metrics.sharpe),
    ));
    out.push_str(&item(
        "GATE2",
        if report.gate2.passed { "pass" } else { "fail" },
        report.gate2.reason.clone(),
        format!("p={:.4}", report.gate2.p_value),
    ));
    out.push_str(&item(
        "GATE3",
        if report.gate3.passed { "pass" } else { "fail" },
        report.gate3.reason.clone(),
        format!("{:+.1}%", report.gate3.oos_metrics.total_return_pct),
    ));
    out.push_str(&item(
        "GATE4",
        if report.gate4.passed { "pass" } else { "fail" },
        report.gate4.reason.clone(),
        format!("p={:.4}", report.gate4.p_value),
    ));
    out.push_str(&item(
        "FINAL",
        if report.overall_passed { "pass" } else { "fail" },
        report.verdict.clone(),
        format!("{}ms", report.total_elapsed_ms),
    ));
    out
}

fn build_candlestick_svg(candles: &[Candle], positions: &[i8]) -> String {
    if candles.len() < 4 {
        return "<p class='readout'>Insufficient OHLC candles to plot chart.</p>".to_string();
    }
    let w = 620.0_f64;
    let h = 250.0_f64;
    let pad_l = 12.0_f64;
    let pad_r = 58.0_f64;
    let pad_t = 16.0_f64;
    let pad_b = 50.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;
    let mut max_vol = 1e-9_f64;
    for c in candles {
        if c.low < min_p { min_p = c.low; }
        if c.high > max_p { max_p = c.high; }
        if c.volume > max_vol { max_vol = c.volume; }
    }
    let span = (max_p - min_p).max(1e-6);
    let y_of = |p: f64| pad_t + (1.0 - (p - min_p) / span) * plot_h;

    let mut grid = String::new();
    for k in 0..=3 {
        let p = max_p - (k as f64 / 3.0) * span;
        let y = y_of(p);
        grid.push_str(&format!(
            "<line x1='{pad_l}' y1='{y:.1}' x2='{x2}' y2='{y:.1}' stroke='#182332' stroke-width='1' />\
             <text x='{tx:.1}' y='{ty:.1}' fill='#6e839b' font-size='10' font-family='Consolas,monospace'>{p:.1}</text>",
            x2 = w - pad_r,
            tx = w - pad_r + 6.0,
            ty = y + 3.5
        ));
    }

    let n = candles.len();
    let step_x = plot_w / n as f64;
    let body_w = (step_x * 0.62).clamp(2.0, 9.0);
    let mut shapes = String::new();

    for (i, c) in candles.iter().enumerate() {
        let cx = pad_l + (i as f64 + 0.5) * step_x;
        let is_up = c.close >= c.open;
        let col = if is_up { "#34d399" } else { "#fb7185" };

        let vh = (c.volume / max_vol) * 24.0;
        let vy = (h - 20.0) - vh;
        shapes.push_str(&format!(
            "<rect x='{vx:.1}' y='{vy:.1}' width='{body_w:.1}' height='{vh:.1}' fill='{col}' fill-opacity='0.22' />",
            vx = cx - body_w * 0.5
        ));

        let y_hi = y_of(c.high);
        let y_lo = y_of(c.low);
        shapes.push_str(&format!(
            "<line x1='{cx:.1}' y1='{y_hi:.1}' x2='{cx:.1}' y2='{y_lo:.1}' stroke='{col}' stroke-width='1' />"
        ));

        let y_o = y_of(c.open);
        let y_c = y_of(c.close);
        let top = y_o.min(y_c);
        let bh = (y_o - y_c).abs().max(1.5);
        shapes.push_str(&format!(
            "<rect x='{bx:.1}' y='{top:.1}' width='{body_w:.1}' height='{bh:.1}' fill='{col}' />",
            bx = cx - body_w * 0.5
        ));

        let cur_pos = positions.get(i).copied().unwrap_or(0);
        let prev_pos = if i > 0 { positions.get(i - 1).copied().unwrap_or(0) } else { 0 };
        if cur_pos != prev_pos && cur_pos != 0 {
            if cur_pos > 0 {
                let my = (y_lo + 11.0).min(h - 42.0);
                shapes.push_str(&format!(
                    "<text x='{cx:.1}' y='{my:.1}' fill='#34d399' font-size='9' font-weight='700' font-family='Consolas,monospace' text-anchor='middle'>L</text>"
                ));
            } else {
                let my = (y_hi - 4.0).max(11.0);
                shapes.push_str(&format!(
                    "<text x='{cx:.1}' y='{my:.1}' fill='#fb7185' font-size='9' font-weight='700' font-family='Consolas,monospace' text-anchor='middle'>S</text>"
                ));
            }
        }
    }

    let d_start = fmt_date_short(candles[0].timestamp_ms);
    let d_end = fmt_date_short(candles[n - 1].timestamp_ms);

    format!(
        "<svg id='candleSvg' viewBox='0 0 {w} {h}' width='100%' height='250' role='img' aria-label='Interactive OHLC candlestick chart' xmlns='http://www.w3.org/2000/svg'>\
         {grid}{shapes}\
         <line id='candleCross' x1='{pad_l}' y1='{pad_t}' x2='{pad_l}' y2='{yb}' stroke='#2dd4bf' stroke-width='1.1' opacity='0' />\
         <text x='{pad_l}' y='{xl}' fill='#6e839b' font-size='10' font-family='Consolas,monospace'>{d_start}</text>\
         <text x='{x2}' y='{xl}' fill='#6e839b' font-size='10' font-family='Consolas,monospace' text-anchor='end'>{d_end}</text>\
         </svg>",
        x2 = w - pad_r,
        yb = h - 22.0,
        xl = h - 5.0
    )
}

fn build_sparkline_svg(values: &[f64], positive: bool) -> String {
    if values.len() < 2 {
        return "<svg viewBox='0 0 210 34' width='100%' height='34'></svg>".to_string();
    }
    let min_v = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max_v = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max_v - min_v).max(1e-6);
    let step = (values.len() / 60).max(1);
    let mut pts = String::new();
    for (i, &v) in values.iter().enumerate().step_by(step) {
        let x = 2.0 + (i as f64 / (values.len() - 1) as f64) * 206.0;
        let y = 4.0 + (1.0 - (v - min_v) / span) * 26.0;
        pts.push_str(&format!("{x:.1},{y:.1} "));
    }
    let stroke = if positive { "#34d399" } else { "#2dd4bf" };
    format!(
        "<svg viewBox='0 0 210 34' width='100%' height='34' aria-hidden='true' xmlns='http://www.w3.org/2000/svg'>\
         <polyline fill='none' stroke='{stroke}' stroke-width='1.4' points='{pts}' />\
         </svg>"
    )
}

fn build_equity_svg(curve: &[f64], buy_hold: &[f64], timestamps: &[i64]) -> String {
    if curve.len() < 2 {
        return "<p class='readout'>Insufficient out-of-sample data.</p>".to_string();
    }
    let w = 580.0_f64;
    let h = 240.0_f64;
    let pad_l = 50.0_f64;
    let pad_r = 14.0_f64;
    let pad_t = 12.0_f64;
    let pad_b = 26.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let min_s = curve.iter().copied().fold(f64::INFINITY, f64::min);
    let max_s = curve.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min_b = buy_hold.iter().copied().fold(f64::INFINITY, f64::min);
    let max_b = buy_hold.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min_v = min_s.min(min_b).min(0.95);
    let max_v = max_s.max(max_b).max(1.05);
    let span = (max_v - min_v).max(1e-6);
    let y_of = |v: f64| pad_t + (1.0 - (v - min_v) / span) * plot_h;
    let base_y = y_of(1.0);

    let step = (curve.len() / 220).max(1);
    let mut pts = String::new();
    let mut last_x = pad_l;
    for (i, &val) in curve.iter().enumerate().step_by(step) {
        let x = pad_l + (i as f64 / (curve.len() - 1) as f64) * plot_w;
        let y = y_of(val);
        pts.push_str(&format!("{x:.1},{y:.1} "));
        last_x = x;
    }

    let mut bh_pts = String::new();
    if buy_hold.len() >= 2 {
        let b_step = (buy_hold.len() / 220).max(1);
        for (i, &val) in buy_hold.iter().enumerate().step_by(b_step) {
            let x = pad_l + (i as f64 / (buy_hold.len() - 1) as f64) * plot_w;
            let y = y_of(val);
            bh_pts.push_str(&format!("{x:.1},{y:.1} "));
        }
    }

    let area_pts = format!("{pad_l:.1},{base_y:.1} {pts}{last_x:.1},{base_y:.1}");
    let is_up = *curve.last().unwrap_or(&1.0) >= 1.0;
    let stroke = if is_up { "#34d399" } else { "#fb7185" };
    let fill = if is_up {
        "rgba(52,211,153,0.12)"
    } else {
        "rgba(251,113,133,0.12)"
    };

    let mut grid = String::new();
    for k in 0..=3 {
        let v = max_v - (k as f64 / 3.0) * span;
        let y = y_of(v);
        let pct = (v - 1.0) * 100.0;
        grid.push_str(&format!(
            "<line x1='{pad_l}' y1='{y:.1}' x2='{x2}' y2='{y:.1}' stroke='#182332' stroke-width='1' />\
             <text x='{tx}' y='{ty:.1}' fill='#6e839b' font-size='10' font-family='Consolas,monospace' text-anchor='end'>{pct:+.0}%</text>",
            x2 = w - pad_r,
            tx = pad_l - 6.0,
            ty = y + 3.5
        ));
    }

    let d_start = timestamps.first().map(|&t| fmt_date_short(t)).unwrap_or_else(|| "Start".into());
    let d_end = timestamps.last().map(|&t| fmt_date_short(t)).unwrap_or_else(|| "End".into());

    format!(
        "<svg id='eqSvg' viewBox='0 0 {w} {h}' width='100%' height='240' role='img' aria-label='Strategy vs Buy and Hold equity curve' xmlns='http://www.w3.org/2000/svg'>\
         {grid}\
         <line x1='{pad_l}' y1='{base_y:.1}' x2='{x2}' y2='{base_y:.1}' stroke='#6e839b' stroke-opacity='0.45' stroke-dasharray='4 4' />\
         <polygon points='{area_pts}' fill='{fill}' />\
         <polyline fill='none' stroke='#fbbf24' stroke-opacity='0.75' stroke-dasharray='5 3' stroke-width='1.5' points='{bh_pts}' />\
         <polyline fill='none' stroke='{stroke}' stroke-width='2' points='{pts}' />\
         <line id='eqCross' x1='{pad_l}' y1='{pad_t}' x2='{pad_l}' y2='{yb}' stroke='#2dd4bf' stroke-width='1.2' opacity='0' />\
         <text x='{pad_l}' y='{xl}' fill='#6e839b' font-size='10' font-family='Consolas,monospace'>{d_start}</text>\
         <text x='{x2}' y='{xl}' fill='#6e839b' font-size='10' font-family='Consolas,monospace' text-anchor='end'>{d_end}</text>\
         </svg>",
        x2 = w - pad_r,
        yb = h - pad_b,
        xl = h - 6.0
    )
}

fn build_histogram_svg(samples: &[f64], real_val: f64) -> String {
    let valid: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    if valid.is_empty() {
        return "<p class='readout'>No permutation samples.</p>".to_string();
    }
    let w = 290.0_f64;
    let h = 195.0_f64;
    let pad_l = 12.0_f64;
    let pad_r = 12.0_f64;
    let pad_t = 22.0_f64;
    let pad_b = 24.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let min_v = valid.iter().copied().fold(f64::INFINITY, f64::min).min(real_val);
    let max_v = valid.iter().copied().fold(f64::NEG_INFINITY, f64::max).max(real_val);
    let span = (max_v - min_v).max(1e-6);

    let bins = 20usize;
    let mut counts = vec![0usize; bins];
    for &v in &valid {
        let idx = (((v - min_v) / span) * (bins as f64 - 1.0)).round() as usize;
        counts[idx.min(bins - 1)] += 1;
    }
    let max_c = *counts.iter().max().unwrap_or(&1).max(&1) as f64;
    let bar_w = plot_w / bins as f64;

    let mut bars = String::new();
    for (i, &c) in counts.iter().enumerate() {
        let bh = (c as f64 / max_c) * plot_h;
        let x = pad_l + i as f64 * bar_w;
        let y = pad_t + (plot_h - bh);
        bars.push_str(&format!(
            "<rect x='{x:.1}' y='{y:.1}' width='{bw:.1}' height='{bh:.1}' fill='#25364d' rx='1' />",
            bw = (bar_w - 2.0).max(1.0)
        ));
    }

    let real_x = pad_l + ((real_val - min_v) / span) * plot_w;
    let anchor = if real_x > w * 0.74 {
        "end"
    } else if real_x < w * 0.26 {
        "start"
    } else {
        "middle"
    };

    format!(
        "<svg viewBox='0 0 {w} {h}' width='100%' height='195' role='img' aria-label='Monte Carlo permutation histogram' xmlns='http://www.w3.org/2000/svg'>\
         <line x1='{pad_l}' y1='{yb}' x2='{x2}' y2='{yb}' stroke='#182332' stroke-width='1' />\
         {bars}\
         <line x1='{real_x:.1}' y1='{pad_t}' x2='{real_x:.1}' y2='{yb}' stroke='#fbbf24' stroke-width='2.2' />\
         <text x='{real_x:.1}' y='14' fill='#fbbf24' font-size='10.5' font-weight='700' font-family='Consolas,monospace' text-anchor='{anchor}'>REAL ({real_val:.2})</text>\
         <text x='{pad_l}' y='{xl}' fill='#6e839b' font-size='10' font-family='Consolas,monospace'>{min_v:.2}</text>\
         <text x='{x2}' y='{xl}' fill='#6e839b' font-size='10' font-family='Consolas,monospace' text-anchor='end'>{max_v:.2}</text>\
         </svg>",
        x2 = w - pad_r,
        yb = h - pad_b,
        xl = h - 6.0
    )
}
