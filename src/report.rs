use crate::gates::ValidationReport;
use anyhow::Result;
use std::fs;
use std::path::Path;

pub fn write_html_report(report: &ValidationReport, path: &Path) -> Result<()> {
    let verdict_status = if report.overall_passed {
        "SURVIVED ALL 4 GATES"
    } else {
        "REJECTED: DO NOT DEPLOY"
    };
    let verdict_class = if report.overall_passed { "pass" } else { "fail" };

    let plain_summary = build_plain_english_summary(report);
    let eq_svg = build_equity_svg(&report.gate3.oos_equity);
    let g2_hist = build_histogram_svg(
        &report.gate2.permuted_sharpes,
        report.gate2.real_sharpe,
        "Gate 2",
    );
    let g4_hist = build_histogram_svg(
        &report.gate4.permuted_sharpes,
        report.gate4.real_wf_sharpe,
        "Gate 4",
    );

    let max_abs_sharpe = report
        .gate1
        .sweep
        .iter()
        .map(|m| m.sharpe.abs())
        .fold(0.5_f64, f64::max);

    let mut sweep_rows = String::new();
    for m in report.gate1.sweep.iter().take(15) {
        let bar_pct = ((m.sharpe.abs() / max_abs_sharpe) * 100.0).clamp(2.0, 100.0);
        let bar_cls = if m.sharpe >= 0.0 { "pos" } else { "neg" };
        let ret_cls = if m.total_return_pct >= 0.0 {
            "num pos-txt"
        } else {
            "num neg-txt"
        };
        sweep_rows.push_str(&format!(
            "<tr data-ret='{:.6}' data-sharpe='{:.6}' data-pf='{:.6}' data-dd='{:.6}' data-trades='{}'>\
             <td class='mono'>{}</td>\
             <td class='{ret_cls}'>{ret:+.2}%</td>\
             <td class='num'><div class='bar-cell'><span>{sharpe:.2}</span><span class='mini-track' aria-hidden='true'><span class='mini-fill {bar_cls}' style='width:{bar_pct:.1}%'></span></span></div></td>\
             <td class='num'>{pf:.2}</td>\
             <td class='num neg-txt'>-{dd:.2}%</td>\
             <td class='num'>{trades}</td>\
             </tr>\n",
            m.total_return_pct,
            m.sharpe,
            m.profit_factor,
            m.max_drawdown_pct,
            m.num_trades,
            m.params,
            ret = m.total_return_pct,
            sharpe = m.sharpe,
            pf = m.profit_factor,
            dd = m.max_drawdown_pct,
            trades = m.num_trades,
        ));
    }

    let eq_json = serde_json::to_string(&report.gate3.oos_equity).unwrap_or_else(|_| "[]".into());

    let gate_row = |num: &str, name: &str, passed: bool, stat: String, detail: String| -> String {
        let cls = if passed { "pass" } else { "fail" };
        let lbl = if passed { "PASS" } else { "FAIL" };
        format!(
            "<li class='gate-step {cls}'>\
               <div class='gate-head'>\
                 <span class='gate-id'>{num}</span>\
                 <span class='gate-name'>{name}</span>\
                 <span class='gate-stat mono'>{stat}</span>\
                 <span class='gate-tag {cls}'>{lbl}</span>\
               </div>\
               <p class='gate-detail'>{detail}</p>\
             </li>"
        )
    };

    let gate_list = format!(
        "{}\n{}\n{}\n{}",
        gate_row(
            "01",
            "In-Sample Plateau",
            report.gate1.passed,
            format!("Sharpe {:.2}", report.gate1.best_metrics.sharpe),
            format!(
                "Best: {} ({:+.1}% return). {:.0}% of {} tested settings formed a stable plateau.",
                report.gate1.best_params,
                report.gate1.best_metrics.total_return_pct,
                report.gate1.plateau_ratio * 100.0,
                report.gate1.grid_size
            ),
        ),
        gate_row(
            "02",
            "In-Sample Permutation",
            report.gate2.passed,
            format!("p = {:.4}", report.gate2.p_value),
            format!(
                "{} of {} random price shuffles beat the real Sharpe ({} ms). Pass requires p < 0.01.",
                report.gate2.beaten_count,
                report.gate2.permutations,
                report.gate2.elapsed_ms
            ),
        ),
        gate_row(
            "03",
            "Walk-Forward OOS",
            report.gate3.passed,
            format!("Sharpe {:.2}", report.gate3.oos_metrics.sharpe),
            format!(
                "{:+.1}% out-of-sample return across {} rolling folds (max drawdown -{:.1}%).",
                report.gate3.oos_metrics.total_return_pct,
                report.gate3.folds,
                report.gate3.oos_metrics.max_drawdown_pct
            ),
        ),
        gate_row(
            "04",
            "Walk-Forward Permutation",
            report.gate4.passed,
            format!("p = {:.4}", report.gate4.p_value),
            format!(
                "{} of {} shuffled futures beat real OOS Sharpe ({} ms). Pass requires p < {:.2}.",
                report.gate4.beaten_count,
                report.gate4.permutations,
                report.gate4.elapsed_ms,
                report.gate4.threshold_p
            ),
        ),
    );

    let g2_interp = if report.gate2.passed {
        format!(
            "The amber REAL line sits in the top {:.2}% of {} random charts. Statistically unlikely to be luck.",
            report.gate2.p_value * 100.0,
            report.gate2.permutations
        )
    } else {
        format!(
            "The amber REAL line sits inside the noise distribution: {} of {} random charts scored higher (no proven edge).",
            report.gate2.beaten_count, report.gate2.permutations
        )
    };

    let g4_interp = if report.gate4.passed {
        format!(
            "Out-of-sample walk-forward beat {:.1}% of {} shuffled futures (p = {:.4}).",
            (1.0 - report.gate4.p_value) * 100.0,
            report.gate4.permutations,
            report.gate4.p_value
        )
    } else {
        format!(
            "{} of {} random futures beat the walk-forward run (p = {:.4}). Edge did not hold out-of-sample.",
            report.gate4.beaten_count, report.gate4.permutations, report.gate4.p_value
        )
    };

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en" data-theme="dark">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>nullgate: {symbol} {interval} {strategy} validation report</title>
<style>
  :root {{
    --bg: #090b0f;
    --surface: #11151c;
    --surface-2: #171d27;
    --border: #232c3b;
    --text: #eef2f6;
    --muted: #93a1b5;
    --pass: #22c55e;
    --pass-bg: rgba(34, 197, 94, 0.11);
    --fail: #f87171;
    --fail-bg: rgba(248, 113, 113, 0.11);
    --accent: #f59e0b;
    --hist: #475569;
    --grid: #1e2633;
    --focus: #f59e0b;
  }}
  [data-theme="light"] {{
    --bg: #f6f7f9;
    --surface: #ffffff;
    --surface-2: #f0f2f5;
    --border: #d8dee6;
    --text: #0f172a;
    --muted: #475569;
    --pass: #15803d;
    --pass-bg: rgba(21, 128, 61, 0.10);
    --fail: #b91c1c;
    --fail-bg: rgba(185, 28, 28, 0.09);
    --accent: #b45309;
    --hist: #94a3b8;
    --grid: #e2e8f0;
    --focus: #b45309;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font-family: system-ui, -apple-system, "Segoe UI", Roboto, sans-serif;
    line-height: 1.5;
    -webkit-font-smoothing: antialiased;
  }}
  button, a {{ cursor: pointer; }}
  button:focus-visible, a:focus-visible, input:focus-visible {{
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }}
  .mono, .num {{
    font-family: ui-monospace, "SFMono-Regular", Consolas, monospace;
    font-variant-numeric: tabular-nums;
  }}
  header.masthead {{
    border-bottom: 1px solid var(--border);
    background: var(--surface);
  }}
  .masthead-inner {{
    max-width: 1200px;
    margin: 0 auto;
    padding: 14px 24px;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }}
  .brand {{
    display: flex;
    align-items: baseline;
    gap: 14px;
  }}
  .wordmark {{
    font-weight: 700;
    font-size: 16px;
    letter-spacing: -0.02em;
  }}
  .meta-strip {{
    font-size: 13px;
    color: var(--muted);
    display: flex;
    flex-wrap: wrap;
    gap: 12px;
  }}
  .theme-btn {{
    background: var(--surface-2);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 8px 14px;
    min-height: 44px;
    font-size: 13px;
    font-weight: 600;
  }}
  .theme-btn:hover {{ border-color: var(--muted); }}
  main {{
    max-width: 1200px;
    margin: 0 auto;
    padding: 28px 24px 56px;
  }}
  /* Asymmetric Decision Split */
  .decision-split {{
    display: grid;
    grid-template-columns: 1.15fr 1fr;
    gap: 24px;
    margin-bottom: 36px;
    align-items: start;
  }}
  .verdict-panel {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 24px;
  }}
  .verdict-kicker {{
    font-size: 12px;
    font-weight: 700;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    margin-bottom: 8px;
  }}
  .verdict-kicker.pass {{ color: var(--pass); }}
  .verdict-kicker.fail {{ color: var(--fail); }}
  h1 {{
    margin: 0 0 12px;
    font-size: 28px;
    line-height: 1.2;
    letter-spacing: -0.025em;
  }}
  .plain-copy {{
    margin: 0 0 20px;
    color: var(--muted);
    font-size: 15px;
    max-width: 56ch;
  }}
  .key-strip {{
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
    padding-top: 16px;
    border-top: 1px solid var(--border);
  }}
  .kv-label {{
    display: block;
    font-size: 12px;
    color: var(--muted);
    margin-bottom: 2px;
  }}
  .kv-val {{
    font-size: 20px;
    font-weight: 700;
  }}
  .pos-txt {{ color: var(--pass); }}
  .neg-txt {{ color: var(--fail); }}

  /* Sequential 4-Gate Funnel */
  .gate-funnel {{
    list-style: none;
    margin: 0;
    padding: 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
  }}
  .gate-step {{
    padding: 14px 18px;
    border-bottom: 1px solid var(--border);
  }}
  .gate-step:last-child {{ border-bottom: none; }}
  .gate-head {{
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 4px;
  }}
  .gate-id {{
    font-family: ui-monospace, monospace;
    font-size: 12px;
    color: var(--muted);
  }}
  .gate-name {{
    font-weight: 600;
    font-size: 14px;
    flex: 1;
  }}
  .gate-stat {{
    font-size: 13px;
    font-weight: 600;
  }}
  .gate-tag {{
    font-size: 11px;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 4px;
  }}
  .gate-tag.pass {{ background: var(--pass-bg); color: var(--pass); }}
  .gate-tag.fail {{ background: var(--fail-bg); color: var(--fail); }}
  .gate-detail {{
    margin: 0;
    font-size: 12.5px;
    color: var(--muted);
  }}

  /* Sections */
  section {{ margin-bottom: 36px; }}
  .sec-head {{
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 12px;
    margin-bottom: 12px;
  }}
  h2 {{
    margin: 0;
    font-size: 17px;
    letter-spacing: -0.015em;
  }}
  .sec-note {{
    font-size: 13px;
    color: var(--muted);
  }}
  .chart-frame {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 18px 18px 12px;
    position: relative;
  }}
  .chart-readout {{
    font-size: 12.5px;
    color: var(--muted);
    min-height: 20px;
    margin-bottom: 6px;
  }}

  /* Histograms */
  .hist-grid {{
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 20px;
  }}
  .hist-caption {{
    margin: 10px 0 0;
    font-size: 13px;
    color: var(--muted);
  }}

  /* Interactive Sortable Table */
  .table-wrap {{
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow-x: auto;
  }}
  table {{
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
  }}
  th, td {{
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    text-align: left;
    white-space: nowrap;
  }}
  th {{
    background: var(--surface-2);
    color: var(--muted);
    font-weight: 600;
  }}
  th button.sort-btn {{
    background: none;
    border: none;
    color: inherit;
    font: inherit;
    padding: 4px 0;
    min-height: 36px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }}
  th button.sort-btn:hover {{ color: var(--text); }}
  td.num, th.num-col {{ text-align: right; }}
  tbody tr:hover {{ background: var(--surface-2); }}
  .bar-cell {{
    display: inline-flex;
    align-items: center;
    gap: 10px;
    justify-content: flex-end;
  }}
  .mini-track {{
    width: 68px;
    height: 6px;
    background: var(--grid);
    border-radius: 3px;
    overflow: hidden;
    display: inline-block;
  }}
  .mini-fill {{
    height: 100%;
    display: block;
    border-radius: 3px;
  }}
  .mini-fill.pos {{ background: var(--pass); }}
  .mini-fill.neg {{ background: var(--fail); }}

  footer {{
    max-width: 1200px;
    margin: 0 auto;
    padding: 0 24px 36px;
    font-size: 12px;
    color: var(--muted);
  }}

  @media (max-width: 860px) {{
    .decision-split, .hist-grid {{ grid-template-columns: 1fr; }}
    .key-strip {{ grid-template-columns: 1fr 1fr; }}
    main {{ padding: 20px 16px 40px; }}
  }}
</style>
</head>
<body>
<header class="masthead">
  <div class="masthead-inner">
    <div class="brand">
      <span class="wordmark">nullgate</span>
      <div class="meta-strip mono">
        <span>{symbol} / {interval}</span>
        <span>strategy: {strategy}</span>
        <span>{bars} bars</span>
        <span>computed in {elapsed} ms</span>
      </div>
    </div>
    <button type="button" class="theme-btn" id="themeToggle" aria-label="Switch color theme">Light mode</button>
  </div>
</header>

<main>
  <section class="decision-split" aria-label="Validation verdict and gate funnel">
    <div class="verdict-panel">
      <div class="verdict-kicker {verdict_class}">{verdict_status}</div>
      <h1>{symbol} {interval} ({strategy})</h1>
      <p class="plain-copy">{plain_summary}</p>
      <div class="key-strip">
        <div>
          <span class="kv-label">OOS Return</span>
          <span class="kv-val mono {oos_ret_cls}">{g3_ret:+.2}%</span>
        </div>
        <div>
          <span class="kv-label">OOS Sharpe</span>
          <span class="kv-val mono">{g3_sharpe:.2}</span>
        </div>
        <div>
          <span class="kv-label">Max Drawdown</span>
          <span class="kv-val mono neg-txt">-{g3_dd:.1}%</span>
        </div>
      </div>
    </div>

    <ol class="gate-funnel" aria-label="Four validation gates">
      {gate_list}
    </ol>
  </section>

  <section aria-label="Walk-forward out-of-sample equity curve">
    <div class="sec-head">
      <h2>Out-of-sample equity curve: how did it trade unseen data?</h2>
      <span class="sec-note">{g3_bars} unseen bars across {g3_folds} rolling folds (dashed line = break-even)</span>
    </div>
    <div class="chart-frame">
      <div class="chart-readout mono" id="eqReadout">Hover or tap across the chart to inspect bar-by-bar equity.</div>
      {eq_svg}
    </div>
  </section>

  <section aria-label="Monte Carlo permutation histograms">
    <div class="sec-head">
      <h2>Permutation tests: did the strategy beat random noise?</h2>
      <span class="sec-note">Grey bars = random shuffled charts. Amber line = real strategy score (further right is better).</span>
    </div>
    <div class="hist-grid">
      <div class="chart-frame">
        <div class="sec-head" style="margin-bottom:6px;">
          <h3 style="margin:0;font-size:14px;">Gate 2: {g2_n} In-Sample Shuffles</h3>
          <span class="mono" style="font-size:12.5px;color:var(--accent);">p = {g2_p:.4}</span>
        </div>
        {g2_hist}
        <p class="hist-caption">{g2_interp}</p>
      </div>
      <div class="chart-frame">
        <div class="sec-head" style="margin-bottom:6px;">
          <h3 style="margin:0;font-size:14px;">Gate 4: {g4_n} Walk-Forward Shuffles</h3>
          <span class="mono" style="font-size:12.5px;color:var(--accent);">p = {g4_p:.4}</span>
        </div>
        {g4_hist}
        <p class="hist-caption">{g4_interp}</p>
      </div>
    </div>
  </section>

  <section aria-label="Parameter sweep table">
    <div class="sec-head">
      <h2>Parameter sweep: stable plateau or lucky spike?</h2>
      <span class="sec-note">Click any column header to sort. Real edges hold up across neighboring settings.</span>
    </div>
    <div class="table-wrap">
      <table id="sweepTable">
        <thead>
          <tr>
            <th>Parameters</th>
            <th class="num-col"><button type="button" class="sort-btn" data-key="ret">Return</button></th>
            <th class="num-col"><button type="button" class="sort-btn" data-key="sharpe">Sharpe</button></th>
            <th class="num-col"><button type="button" class="sort-btn" data-key="pf">Profit Factor</button></th>
            <th class="num-col"><button type="button" class="sort-btn" data-key="dd">Max DD</button></th>
            <th class="num-col"><button type="button" class="sort-btn" data-key="trades">Trades</button></th>
          </tr>
        </thead>
        <tbody>{sweep_rows}</tbody>
      </table>
    </div>
  </section>
</main>

<footer>
  Generated deterministically by nullgate (parallel Rust + Rayon). Research and simulation output only; not financial advice.
</footer>

<script>
(function() {{
  // 1. Working Light/Dark theme toggle
  var btn = document.getElementById('themeToggle');
  btn.addEventListener('click', function() {{
    var root = document.documentElement;
    var isDark = root.getAttribute('data-theme') === 'dark';
    root.setAttribute('data-theme', isDark ? 'light' : 'dark');
    btn.textContent = isDark ? 'Dark mode' : 'Light mode';
  }});

  // 2. Interactive equity crosshair readout
  var eqData = {eq_json};
  var eqSvg = document.getElementById('eqSvg');
  var readout = document.getElementById('eqReadout');
  var cross = document.getElementById('eqCross');
  if (eqSvg && eqData.length > 1) {{
    eqSvg.addEventListener('mousemove', function(e) {{
      var rect = eqSvg.getBoundingClientRect();
      var padL = 54, padR = 16, vbW = 760;
      var relX = ((e.clientX - rect.left) / rect.width) * vbW;
      var t = Math.max(0, Math.min(1, (relX - padL) / (vbW - padL - padR)));
      var idx = Math.round(t * (eqData.length - 1));
      var pct = (eqData[idx] - 1.0) * 100.0;
      var sign = pct >= 0 ? '+' : '';
      readout.textContent = 'Bar ' + idx + ' / ' + (eqData.length - 1) + '   |   Cumulative OOS return: ' + sign + pct.toFixed(2) + '%';
      if (cross) {{
        var cx = padL + t * (vbW - padL - padR);
        cross.setAttribute('x1', cx.toFixed(1));
        cross.setAttribute('x2', cx.toFixed(1));
        cross.setAttribute('opacity', '0.75');
      }}
    }});
    eqSvg.addEventListener('mouseleave', function() {{
      readout.textContent = 'Hover or tap across the chart to inspect bar-by-bar equity.';
      if (cross) cross.setAttribute('opacity', '0');
    }});
  }}

  // 3. Interactive column sorting on Parameter Sweep table
  var tbody = document.querySelector('#sweepTable tbody');
  var sortState = {{ key: 'sharpe', asc: false }};
  document.querySelectorAll('.sort-btn').forEach(function(b) {{
    b.addEventListener('click', function() {{
      var key = b.getAttribute('data-key');
      if (sortState.key === key) {{ sortState.asc = !sortState.asc; }}
      else {{ sortState.key = key; sortState.asc = false; }}
      var rows = Array.from(tbody.querySelectorAll('tr'));
      rows.sort(function(a, c) {{
        var va = parseFloat(a.getAttribute('data-' + key)) || 0;
        var vc = parseFloat(c.getAttribute('data-' + key)) || 0;
        return sortState.asc ? va - vc : vc - va;
      }});
      rows.forEach(function(r) {{ tbody.appendChild(r); }});
    }});
  }});
}})();
</script>
</body>
</html>"#,
        symbol = report.symbol,
        interval = report.interval,
        strategy = report.strategy,
        bars = report.total_bars,
        elapsed = report.total_elapsed_ms,
        verdict_class = verdict_class,
        verdict_status = verdict_status,
        plain_summary = plain_summary,
        oos_ret_cls = if report.gate3.oos_metrics.total_return_pct >= 0.0 {
            "pos-txt"
        } else {
            "neg-txt"
        },
        g3_ret = report.gate3.oos_metrics.total_return_pct,
        g3_sharpe = report.gate3.oos_metrics.sharpe,
        g3_dd = report.gate3.oos_metrics.max_drawdown_pct,
        g3_bars = report.gate3.oos_bars,
        g3_folds = report.gate3.folds,
        gate_list = gate_list,
        eq_svg = eq_svg,
        g2_n = report.gate2.permutations,
        g2_p = report.gate2.p_value,
        g2_hist = g2_hist,
        g2_interp = g2_interp,
        g4_n = report.gate4.permutations,
        g4_p = report.gate4.p_value,
        g4_hist = g4_hist,
        g4_interp = g4_interp,
        sweep_rows = sweep_rows,
        eq_json = eq_json,
    );

    fs::write(path, html)?;
    Ok(())
}

fn build_plain_english_summary(report: &ValidationReport) -> String {
    if report.overall_passed {
        format!(
            "This strategy passed all 4 statistical gates on {} {} ({} bars). It held up across {} unseen walk-forward folds with {:+.1}% return and beat {:.1}% of random price shuffles. Next step: run 2 weeks of live paper trading before risking capital.",
            report.symbol,
            report.interval,
            report.total_bars,
            report.gate3.folds,
            report.gate3.oos_metrics.total_return_pct,
            (1.0 - report.gate2.p_value) * 100.0
        )
    } else if !report.gate2.passed {
        format!(
            "Do not trade this setup. Across {} randomly shuffled price paths, {} beat the real strategy (p = {:.4}). Even though the top setting returned {:+.1}% in-sample, the result is indistinguishable from coin-flip noise.",
            report.gate2.permutations,
            report.gate2.beaten_count,
            report.gate2.p_value,
            report.gate1.best_metrics.total_return_pct
        )
    } else if !report.gate1.passed {
        format!(
            "Rejected at Gate 1: {}. A viable strategy must show strong risk-adjusted returns across a wide plateau of neighboring settings.",
            report.gate1.reason
        )
    } else {
        format!(
            "The strategy looked promising in-sample, but failed out-of-sample walk-forward validation (OOS Sharpe {:.2}, Gate 4 p = {:.4}). Do not deploy.",
            report.gate3.oos_metrics.sharpe, report.gate4.p_value
        )
    }
}

fn build_equity_svg(curve: &[f64]) -> String {
    if curve.len() < 2 {
        return "<p class='sec-note'>Insufficient out-of-sample data to plot an equity curve.</p>"
            .to_string();
    }
    let w = 760.0_f64;
    let h = 230.0_f64;
    let pad_l = 54.0_f64;
    let pad_r = 16.0_f64;
    let pad_t = 14.0_f64;
    let pad_b = 26.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let min_v = curve.iter().copied().fold(f64::INFINITY, f64::min).min(0.95);
    let max_v = curve.iter().copied().fold(f64::NEG_INFINITY, f64::max).max(1.05);
    let span = (max_v - min_v).max(1e-6);

    let y_of = |v: f64| pad_t + (1.0 - (v - min_v) / span) * plot_h;
    let base_y = y_of(1.0);

    let step = (curve.len() / 260).max(1);
    let mut pts = String::new();
    let mut last_x = pad_l;
    for (i, &val) in curve.iter().enumerate().step_by(step) {
        let x = pad_l + (i as f64 / (curve.len() - 1) as f64) * plot_w;
        let y = y_of(val);
        pts.push_str(&format!("{x:.1},{y:.1} "));
        last_x = x;
    }
    if (curve.len() - 1) % step != 0 {
        let x = pad_l + plot_w;
        let y = y_of(*curve.last().unwrap_or(&1.0));
        pts.push_str(&format!("{x:.1},{y:.1} "));
        last_x = x;
    }

    let area_pts = format!("{pad_l:.1},{base_y:.1} {pts}{last_x:.1},{base_y:.1}");
    let end_color = if *curve.last().unwrap_or(&1.0) >= 1.0 {
        "var(--pass)"
    } else {
        "var(--fail)"
    };
    let fill_color = if *curve.last().unwrap_or(&1.0) >= 1.0 {
        "var(--pass-bg)"
    } else {
        "var(--fail-bg)"
    };

    // 4 horizontal gridlines with % return labels
    let mut grid = String::new();
    for k in 0..=3 {
        let frac = k as f64 / 3.0;
        let v = max_v - frac * span;
        let y = y_of(v);
        let pct = (v - 1.0) * 100.0;
        grid.push_str(&format!(
            "<line x1='{pad_l}' y1='{y:.1}' x2='{x2}' y2='{y:.1}' stroke='var(--grid)' stroke-width='1' />\
             <text x='{tx}' y='{ty:.1}' fill='var(--muted)' font-size='10.5' font-family='ui-monospace,monospace' text-anchor='end'>{pct:+.0}%</text>",
            x2 = w - pad_r,
            tx = pad_l - 8.0,
            ty = y + 3.5
        ));
    }

    format!(
        "<svg id='eqSvg' viewBox='0 0 {w} {h}' width='100%' height='230' role='img' aria-label='Out-of-sample equity curve' xmlns='http://www.w3.org/2000/svg'>\
         {grid}\
         <line x1='{pad_l}' y1='{base_y:.1}' x2='{x2}' y2='{base_y:.1}' stroke='var(--muted)' stroke-opacity='0.5' stroke-dasharray='4 4' />\
         <polygon points='{area_pts}' fill='{fill_color}' />\
         <polyline fill='none' stroke='{end_color}' stroke-width='2' points='{pts}' />\
         <line id='eqCross' x1='{pad_l}' y1='{pad_t}' x2='{pad_l}' y2='{yb}' stroke='var(--accent)' stroke-width='1.2' opacity='0' />\
         <text x='{pad_l}' y='{xl}' fill='var(--muted)' font-size='10.5' font-family='ui-monospace,monospace'>Bar 0</text>\
         <text x='{x2}' y='{xl}' fill='var(--muted)' font-size='10.5' font-family='ui-monospace,monospace' text-anchor='end'>Bar {last_bar}</text>\
         </svg>",
        x2 = w - pad_r,
        yb = h - pad_b,
        xl = h - 6.0,
        last_bar = curve.len() - 1
    )
}

fn build_histogram_svg(samples: &[f64], real_val: f64, label: &str) -> String {
    let valid: Vec<f64> = samples.iter().copied().filter(|v| v.is_finite()).collect();
    if valid.is_empty() {
        return "<p class='sec-note'>No permutation samples available.</p>".to_string();
    }

    let w = 520.0_f64;
    let h = 195.0_f64;
    let pad_l = 16.0_f64;
    let pad_r = 16.0_f64;
    let pad_t = 22.0_f64;
    let pad_b = 26.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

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
    let bar_w = plot_w / bins as f64;

    let mut bars = String::new();
    for (i, &c) in counts.iter().enumerate() {
        let bh = (c as f64 / max_c) * plot_h;
        let x = pad_l + i as f64 * bar_w;
        let y = pad_t + (plot_h - bh);
        bars.push_str(&format!(
            "<rect x='{x:.1}' y='{y:.1}' width='{bw:.1}' height='{bh:.1}' fill='var(--hist)' fill-opacity='0.65' rx='1.5' />",
            bw = (bar_w - 2.0).max(1.0)
        ));
    }

    let real_x = pad_l + ((real_val - min_v) / span) * plot_w;
    let label_anchor = if real_x > w * 0.78 {
        "end"
    } else if real_x < w * 0.22 {
        "start"
    } else {
        "middle"
    };

    format!(
        "<svg viewBox='0 0 {w} {h}' width='100%' height='195' role='img' aria-label='{label} permutation histogram' xmlns='http://www.w3.org/2000/svg'>\
         <line x1='{pad_l}' y1='{yb}' x2='{x2}' y2='{yb}' stroke='var(--border)' stroke-width='1' />\
         {bars}\
         <line x1='{real_x:.1}' y1='{pad_t}' x2='{real_x:.1}' y2='{yb}' stroke='var(--accent)' stroke-width='2.2' />\
         <text x='{real_x:.1}' y='14' fill='var(--accent)' font-size='11' font-weight='700' font-family='ui-monospace,monospace' text-anchor='{label_anchor}'>REAL ({real_val:.2})</text>\
         <text x='{pad_l}' y='{xl}' fill='var(--muted)' font-size='10.5' font-family='ui-monospace,monospace'>{min_v:.2}</text>\
         <text x='{xm:.1}' y='{xl}' fill='var(--muted)' font-size='10.5' font-family='ui-monospace,monospace' text-anchor='middle'>Sharpe</text>\
         <text x='{x2}' y='{xl}' fill='var(--muted)' font-size='10.5' font-family='ui-monospace,monospace' text-anchor='end'>{max_v:.2}</text>\
         </svg>",
        x2 = w - pad_r,
        yb = h - pad_b,
        xl = h - 6.0,
        xm = pad_l + plot_w * 0.5
    )
}
