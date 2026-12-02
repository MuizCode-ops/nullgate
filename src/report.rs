use crate::gates::ValidationReport;
use anyhow::Result;
use std::fs;
use std::path::Path;

pub fn write_html_report(report: &ValidationReport, path: &Path) -> Result<()> {
    let verdict_class = if report.overall_passed { "pass" } else { "fail" };
    let eq_svg = build_equity_svg(&report.gate3.oos_equity, 680.0, 210.0);
    let g2_hist = build_histogram_svg(
        &report.gate2.permuted_sharpes,
        report.gate2.real_sharpe,
        520.0,
        190.0,
    );
    let g4_hist = build_histogram_svg(
        &report.gate4.permuted_sharpes,
        report.gate4.real_wf_sharpe,
        520.0,
        190.0,
    );

    let mut sweep_rows = String::new();
    for m in report.gate1.sweep.iter().take(10) {
        sweep_rows.push_str(&format!(
            "<tr><td>{}</td><td>{:+.2}%</td><td>{:.2}</td><td>{:.2}</td><td>-{:.2}%</td><td>{}</td></tr>\n",
            m.params, m.total_return_pct, m.sharpe, m.profit_factor, m.max_drawdown_pct, m.num_trades
        ));
    }

    let badge = |ok: bool| {
        if ok {
            "<span class='badge pass'>PASS</span>"
        } else {
            "<span class='badge fail'>FAIL</span>"
        }
    };

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>nullgate — {symbol} ({interval}) {strategy} Validation Report</title>
<style>
  :root {{
    --bg: #0b0e12; --card: #12171f; --border: #202938;
    --text: #e6edf3; --muted: #8b98a9; --green: #22c55e; --red: #ef4444; --accent: #38bdf8;
  }}
  * {{ box-sizing: border-box; }}
  body {{ margin: 0; font-family: ui-sans-serif, system-ui, -apple-system, sans-serif; background: var(--bg); color: var(--text); padding: 28px; }}
  .wrap {{ max-width: 1140px; margin: 0 auto; }}
  h1 {{ margin: 0 0 6px; font-size: 24px; letter-spacing: -0.02em; }}
  .sub {{ color: var(--muted); font-size: 13px; margin-bottom: 18px; }}
  .verdict {{ padding: 14px 18px; border-radius: 10px; font-weight: 600; margin-bottom: 22px; border: 1px solid var(--border); }}
  .verdict.pass {{ background: rgba(34,197,94,0.12); border-color: rgba(34,197,94,0.4); color: #86efac; }}
  .verdict.fail {{ background: rgba(239,68,68,0.12); border-color: rgba(239,68,68,0.4); color: #fca5a5; }}
  .grid {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(240px, 1fr)); gap: 14px; margin-bottom: 22px; }}
  .card {{ background: var(--card); border: 1px solid var(--border); border-radius: 10px; padding: 16px; }}
  .card h2 {{ margin: 0 0 8px; font-size: 14px; color: var(--muted); display: flex; justify-content: space-between; align-items: center; }}
  .metric {{ font-size: 22px; font-weight: 700; margin-bottom: 6px; }}
  .reason {{ font-size: 12.5px; color: var(--muted); line-height: 1.45; }}
  .badge {{ font-size: 11px; padding: 2px 8px; border-radius: 999px; font-weight: 700; }}
  .badge.pass {{ background: rgba(34,197,94,0.2); color: #86efac; }}
  .badge.fail {{ background: rgba(239,68,68,0.2); color: #fca5a5; }}
  .charts {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(460px, 1fr)); gap: 16px; margin-bottom: 22px; }}
  table {{ width: 100%; border-collapse: collapse; font-size: 13px; }}
  th, td {{ text-align: left; padding: 8px 10px; border-bottom: 1px solid var(--border); }}
  th {{ color: var(--muted); font-weight: 600; }}
</style>
</head>
<body>
<div class="wrap">
  <h1>nullgate — {symbol} · {interval} · {strategy}</h1>
  <div class="sub">{bars} bars evaluated deterministically in {elapsed} ms (parallel Rayon)</div>
  <div class="verdict {verdict_class}">{verdict}</div>

  <div class="grid">
    <div class="card">
      <h2>Gate 1 · In-Sample Plateau {g1_badge}</h2>
      <div class="metric">Sharpe {g1_sharpe:.2}</div>
      <div class="reason">{g1_best} · Return {g1_ret:+.1}% · {g1_reason}</div>
    </div>
    <div class="card">
      <h2>Gate 2 · In-Sample Perm ({g2_n}) {g2_badge}</h2>
      <div class="metric">p = {g2_p:.4}</div>
      <div class="reason">{g2_reason} ({g2_ms} ms)</div>
    </div>
    <div class="card">
      <h2>Gate 3 · Walk-Forward OOS {g3_badge}</h2>
      <div class="metric">Sharpe {g3_sharpe:.2}</div>
      <div class="reason">Return {g3_ret:+.1}% · MaxDD -{g3_dd:.1}% · {g3_reason}</div>
    </div>
    <div class="card">
      <h2>Gate 4 · WF Perm ({g4_n}) {g4_badge}</h2>
      <div class="metric">p = {g4_p:.4}</div>
      <div class="reason">{g4_reason} ({g4_ms} ms)</div>
    </div>
  </div>

  <div class="card" style="margin-bottom: 18px;">
    <h2>Gate 3 · Out-of-Sample Walk-Forward Equity Curve ({g3_bars} bars)</h2>
    {eq_svg}
  </div>

  <div class="charts">
    <div class="card">
      <h2>Gate 2 · In-Sample Permutation Histogram (Green Line = Real Sharpe)</h2>
      {g2_hist}
    </div>
    <div class="card">
      <h2>Gate 4 · Walk-Forward Permutation Histogram (Green Line = Real OOS Sharpe)</h2>
      {g4_hist}
    </div>
  </div>

  <div class="card">
    <h2>Gate 1 · Top 10 Parameter Sweep Results</h2>
    <table>
      <thead><tr><th>Parameters</th><th>Return</th><th>Sharpe</th><th>Profit Factor</th><th>Max DD</th><th>Trades</th></tr></thead>
      <tbody>{sweep_rows}</tbody>
    </table>
  </div>
</div>
</body>
</html>"#,
        symbol = report.symbol,
        interval = report.interval,
        strategy = report.strategy,
        bars = report.total_bars,
        elapsed = report.total_elapsed_ms,
        verdict_class = verdict_class,
        verdict = report.verdict,
        g1_badge = badge(report.gate1.passed),
        g1_sharpe = report.gate1.best_metrics.sharpe,
        g1_best = report.gate1.best_params,
        g1_ret = report.gate1.best_metrics.total_return_pct,
        g1_reason = report.gate1.reason,
        g2_n = report.gate2.permutations,
        g2_badge = badge(report.gate2.passed),
        g2_p = report.gate2.p_value,
        g2_reason = report.gate2.reason,
        g2_ms = report.gate2.elapsed_ms,
        g3_badge = badge(report.gate3.passed),
        g3_sharpe = report.gate3.oos_metrics.sharpe,
        g3_ret = report.gate3.oos_metrics.total_return_pct,
        g3_dd = report.gate3.oos_metrics.max_drawdown_pct,
        g3_reason = report.gate3.reason,
        g3_bars = report.gate3.oos_bars,
        g4_n = report.gate4.permutations,
        g4_badge = badge(report.gate4.passed),
        g4_p = report.gate4.p_value,
        g4_reason = report.gate4.reason,
        g4_ms = report.gate4.elapsed_ms,
        eq_svg = eq_svg,
        g2_hist = g2_hist,
        g4_hist = g4_hist,
        sweep_rows = sweep_rows,
    );

    fs::write(path, html)?;
    Ok(())
}

fn build_equity_svg(curve: &[f64], w: f64, h: f64) -> String {
    if curve.len() < 2 {
        return "<div class='reason'>Insufficient data for equity curve.</div>".to_string();
    }
    let min_v = curve.iter().copied().fold(f64::INFINITY, f64::min).min(0.95);
    let max_v = curve.iter().copied().fold(f64::NEG_INFINITY, f64::max).max(1.05);
    let span = (max_v - min_v).max(1e-6);

    let pad = 16.0;
    let plot_w = w - pad * 2.0;
    let plot_h = h - pad * 2.0;
    let step = (curve.len() / 220).max(1);

    let mut pts = String::new();
    for (i, &val) in curve.iter().enumerate().step_by(step) {
        let x = pad + (i as f64 / (curve.len() - 1) as f64) * plot_w;
        let y = pad + (1.0 - (val - min_v) / span) * plot_h;
        pts.push_str(&format!("{x:.1},{y:.1} "));
    }

    let base_y = pad + (1.0 - (1.0 - min_v) / span) * plot_h;
    format!(
        "<svg viewBox='0 0 {w} {h}' width='100%' height='{h}' xmlns='http://www.w3.org/2000/svg'>\
        <line x1='{pad}' y1='{base_y:.1}' x2='{x2}' y2='{base_y:.1}' stroke='#334155' stroke-dasharray='4 4' />\
        <polyline fill='none' stroke='#22c55e' stroke-width='2' points='{pts}' />\
        </svg>",
        x2 = w - pad
    )
}

fn build_histogram_svg(samples: &[f64], real_val: f64, w: f64, h: f64) -> String {
    if samples.is_empty() {
        return "<div class='reason'>No permutation samples.</div>".to_string();
    }
    let valid: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    if valid.is_empty() {
        return "<div class='reason'>No finite samples.</div>".to_string();
    }

    let min_v = valid
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min)
        .min(real_val);
    let max_v = valid
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max)
        .max(real_val);
    let span = (max_v - min_v).max(1e-6);

    let bins = 24usize;
    let mut counts = vec![0usize; bins];
    for &v in &valid {
        let idx = (((v - min_v) / span) * (bins as f64 - 1.0)).round() as usize;
        counts[idx.min(bins - 1)] += 1;
    }
    let max_c = *counts.iter().max().unwrap_or(&1).max(&1) as f64;

    let pad = 16.0;
    let plot_w = w - pad * 2.0;
    let plot_h = h - pad * 2.0;
    let bar_w = plot_w / bins as f64;

    let mut bars = String::new();
    for (i, &c) in counts.iter().enumerate() {
        let bh = (c as f64 / max_c) * plot_h;
        let x = pad + i as f64 * bar_w;
        let y = pad + (plot_h - bh);
        bars.push_str(&format!(
            "<rect x='{x:.1}' y='{y:.1}' width='{bw:.1}' height='{bh:.1}' fill='#38bdf8' fill-opacity='0.55' rx='2' />",
            bw = (bar_w - 2.0).max(1.0)
        ));
    }

    let real_x = pad + ((real_val - min_v) / span) * plot_w;
    format!(
        "<svg viewBox='0 0 {w} {h}' width='100%' height='{h}' xmlns='http://www.w3.org/2000/svg'>\
        {bars}\
        <line x1='{real_x:.1}' y1='{pad}' x2='{real_x:.1}' y2='{y2}' stroke='#22c55e' stroke-width='2.5' />\
        </svg>",
        y2 = h - pad
    )
}
