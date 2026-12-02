use crate::data::Candle;
use crate::gates::ValidationReport;
use anyhow::Result;
use std::fs;
use std::path::Path;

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

    let candle_svg = build_candlestick_svg(&report.gate3.oos_candles, &report.gate3.oos_positions);
    let eq_svg = build_equity_svg(&report.gate3.oos_equity);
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
        let ret_cls = if m.total_return_pct >= 0.0 {
            "pass"
        } else {
            "fail"
        };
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
        let ret_cls = if m.total_return_pct >= 0.0 {
            "pass"
        } else {
            "fail"
        };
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
    let ring_json = serde_json::to_string(&ring_sample).unwrap_or_else(|_| "[]".into());
    let eq_json = serde_json::to_string(&report.gate3.oos_equity).unwrap_or_else(|_| "[]".into());
    let gate_flags_json = format!(
        "[{},{},{},{}]",
        report.gate1.passed, report.gate2.passed, report.gate3.passed, report.gate4.passed
    );

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>NULLGATE // {symbol} {interval} {strategy}</title>
<style>
  :root {{
    --bg: #06090e;
    --surface: #0a0f16;
    --surface-2: #0f1722;
    --line: #182332;
    --line-hi: #25364d;
    --text: #e6eef7;
    --muted: #6e839b;
    --teal: #2dd4bf;
    --teal-dim: rgba(45, 212, 191, 0.12);
    --pass: #34d399;
    --pass-dim: rgba(52, 211, 153, 0.12);
    --fail: #fb7185;
    --fail-dim: rgba(251, 113, 133, 0.12);
    --gold: #fbbf24;
  }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
    line-height: 1.4;
    -webkit-font-smoothing: antialiased;
  }}
  button {{ cursor: pointer; }}
  button:focus-visible {{ outline: 2px solid var(--teal); outline-offset: 2px; }}
  .mono {{
    font-family: "Cascadia Mono", "JetBrains Mono", Consolas, ui-monospace, monospace;
    font-variant-numeric: tabular-nums;
  }}
  .pass {{ color: var(--pass); }}
  .fail {{ color: var(--fail); }}
  .teal {{ color: var(--teal); }}
  .gold {{ color: var(--gold); }}

  /* Architectural single-frame hairline desk (no nested card-in-card clutter) */
  .shell {{
    max-width: 1360px;
    margin: 0 auto;
    border-left: 1px solid var(--line);
    border-right: 1px solid var(--line);
    min-height: 100vh;
    background: var(--surface);
  }}

  header.topbar {{
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 12px 20px;
    border-bottom: 1px solid var(--line);
  }}
  .brand {{
    display: flex;
    align-items: center;
    gap: 12px;
  }}
  .brand-mark {{
    width: 30px;
    height: 30px;
    border: 1px solid var(--teal);
    background: var(--teal-dim);
    color: var(--teal);
    display: grid;
    place-items: center;
    font-weight: 800;
    font-size: 12px;
  }}
  h1 {{
    margin: 0;
    font-size: 16px;
    letter-spacing: 0.06em;
    font-weight: 800;
  }}
  .brand-sub {{
    font-size: 11px;
    color: var(--muted);
    letter-spacing: 0.04em;
  }}
  .top-stats {{
    display: flex;
    flex-wrap: wrap;
    gap: 24px;
  }}
  .ts-lbl {{
    display: block;
    font-size: 10px;
    color: var(--muted);
    letter-spacing: 0.08em;
  }}
  .ts-val {{ font-size: 14px; font-weight: 700; }}

  .ribbon {{
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    padding: 7px 20px;
    border-bottom: 1px solid var(--line);
    background: var(--bg);
    font-size: 11px;
    color: var(--muted);
  }}
  .pill {{
    display: inline-block;
    font-size: 10px;
    font-weight: 700;
    padding: 2px 7px;
    letter-spacing: 0.05em;
    font-family: "Cascadia Mono", ui-monospace, monospace;
  }}
  .pill.pass {{ background: var(--pass-dim); color: var(--pass); }}
  .pill.fail {{ background: var(--fail-dim); color: var(--fail); }}
  .pill.teal {{ background: var(--teal-dim); color: var(--teal); }}
  .pill.muted-pill {{ background: var(--surface-2); color: var(--muted); }}

  /* Top KPI Split */
  .kpi-row {{
    display: grid;
    grid-template-columns: 1fr 1fr;
    border-bottom: 1px solid var(--line);
  }}
  .kpi-cell {{
    padding: 16px 20px;
  }}
  .kpi-cell:first-child {{
    border-right: 1px solid var(--line);
  }}
  .kicker {{
    font-size: 10.5px;
    color: var(--muted);
    letter-spacing: 0.08em;
    text-transform: uppercase;
    display: flex;
    justify-content: space-between;
    margin-bottom: 6px;
  }}
  .hero-num {{
    font-size: 34px;
    font-weight: 800;
    letter-spacing: -0.02em;
    line-height: 1.1;
    margin-bottom: 10px;
  }}
  .meta-line {{
    display: flex;
    justify-content: space-between;
    font-size: 11.5px;
    color: var(--muted);
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }}
  .split-nums {{
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin-bottom: 10px;
  }}
  .split-big {{ font-size: 26px; font-weight: 800; }}
  .ratio-track {{
    height: 6px;
    background: var(--fail);
    overflow: hidden;
    margin-bottom: 10px;
  }}
  .ratio-fill {{ height: 100%; background: var(--pass); }}

  /* Center 3-Column Stage (Frameless Left Feeds | Seamless 3D Torus | Hairline Right Candidates) */
  .stage-wrap {{
    border-bottom: 1px solid var(--line);
    padding: 14px 20px 18px;
  }}
  .stage {{
    display: grid;
    grid-template-columns: 230px 1fr 250px;
    gap: 0;
    align-items: stretch;
  }}
  .spark-col {{
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 12px 0;
  }}
  .spark-row {{
    padding: 6px 0;
    border-bottom: 1px solid rgba(24, 35, 50, 0.7);
  }}
  .spark-row:last-child {{ border-bottom: none; }}
  .spark-head {{
    display: flex;
    justify-content: space-between;
    font-size: 10.5px;
    letter-spacing: 0.05em;
    margin-bottom: 2px;
  }}

  .ring-stage {{
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    min-height: 360px;
  }}
  #ringCanvas {{
    width: 100%;
    height: 350px;
    display: block;
  }}
  .ring-controls {{
    display: flex;
    gap: 12px;
    align-items: center;
    margin-top: 2px;
  }}
  .ctrl-btn {{
    background: transparent;
    color: var(--muted);
    border: 1px solid var(--line-hi);
    padding: 5px 12px;
    min-height: 34px;
    font-size: 11px;
    font-weight: 600;
  }}
  .ctrl-btn:hover {{ border-color: var(--teal); color: var(--teal); }}

  .cand-col {{
    border-left: 1px solid var(--line);
    padding-left: 16px;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
  }}
  .cand-row {{
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }}
  .cand-row:last-child {{ border-bottom: none; }}
  .cand-top, .cand-mid {{
    display: flex;
    justify-content: space-between;
    align-items: center;
  }}
  .cand-name {{ font-size: 12px; font-weight: 700; }}
  .cand-sub {{ font-size: 10.5px; color: var(--muted); margin-top: 2px; }}

  /* Bottom Split: Decision Log | Tabbed Charts */
  .bottom-row {{
    display: grid;
    grid-template-columns: 1fr 1.35fr;
  }}
  .bottom-cell {{
    padding: 16px 20px;
  }}
  .bottom-cell:first-child {{
    border-right: 1px solid var(--line);
  }}
  .log-list {{
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
  }}
  .log-line {{
    display: grid;
    grid-template-columns: 54px 1fr auto;
    gap: 10px;
    align-items: center;
    font-size: 11.5px;
    padding: 8px 0;
    border-bottom: 1px solid var(--line);
  }}
  .log-line:last-child {{ border-bottom: none; }}

  .tab-bar {{
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    border: 1px solid var(--line);
    margin-bottom: 12px;
  }}
  .tab-btn {{
    background: var(--bg);
    color: var(--muted);
    border: none;
    border-right: 1px solid var(--line);
    padding: 8px 6px;
    min-height: 38px;
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.06em;
  }}
  .tab-btn:last-child {{ border-right: none; }}
  .tab-btn[aria-selected="true"] {{
    background: var(--teal);
    color: #06090e;
  }}
  .tab-pane {{ display: none; }}
  .tab-pane.active {{ display: block; }}
  .readout {{
    font-size: 11px;
    color: var(--muted);
    margin-bottom: 6px;
    min-height: 16px;
  }}
  .hist-pair {{
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }}

  .table-scroll {{
    max-height: 260px;
    overflow: auto;
    border-top: 1px solid var(--line);
  }}
  table {{ width: 100%; border-collapse: collapse; font-size: 11.5px; }}
  th, td {{
    padding: 7px 8px;
    border-bottom: 1px solid var(--line);
    text-align: left;
    white-space: nowrap;
  }}
  th {{
    background: var(--bg);
    color: var(--muted);
    position: sticky;
    top: 0;
  }}
  th button.sort-btn {{
    background: none;
    border: none;
    color: inherit;
    font: inherit;
    padding: 2px 0;
  }}
  th button.sort-btn:hover {{ color: var(--teal); }}
  td.num, th.num {{ text-align: right; }}

  footer {{
    border-top: 1px solid var(--line);
    padding: 12px 20px;
    font-size: 11px;
    color: var(--muted);
    display: flex;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
  }}

  @media (max-width: 980px) {{
    .kpi-row, .stage, .bottom-row, .hist-pair {{ grid-template-columns: 1fr; }}
    .kpi-cell:first-child, .bottom-cell:first-child {{ border-right: none; border-bottom: 1px solid var(--line); }}
    .cand-col {{ border-left: none; border-top: 1px solid var(--line); padding-left: 0; padding-top: 12px; }}
  }}
</style>
</head>
<body>
<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark mono" aria-hidden="true">NG</div>
      <div>
        <h1 class="mono"><span class="teal">NULLGATE</span> // QUANT LAB</h1>
        <div class="brand-sub mono">4-GATE MONTE CARLO PERMUTATION VALIDATOR · {symbol} {interval} · {strategy}</div>
      </div>
    </div>
    <div class="top-stats mono">
      <div><span class="ts-lbl">GATE 2 P-VAL</span><span class="ts-val {g2_cls}">{g2_p:.4}</span></div>
      <div><span class="ts-lbl">OOS SHARPE</span><span class="ts-val {g3_cls}">{g3_sharpe:.2}</span></div>
      <div><span class="ts-lbl">BARS</span><span class="ts-val">{bars}</span></div>
      <div><span class="ts-lbl">RUNTIME</span><span class="ts-val teal">{elapsed} ms</span></div>
    </div>
  </header>

  <div class="ribbon mono" role="status">
    <span class="pill {verdict_cls}">{verdict_tag}</span>
    <span>BEST SETTING: {g1_best} ({g1_ret:+.1}%)</span>
    <span>|</span>
    <span>PLATEAU: {g1_plat:.0}% OF {g1_grid}</span>
    <span>|</span>
    <span>WALK-FORWARD: {g3_folds} FOLDS ({g3_ret:+.1}% OOS)</span>
  </div>

  <section class="kpi-row" aria-label="Primary metrics">
    <div class="kpi-cell">
      <div class="kicker mono"><span>OUT-OF-SAMPLE WALK-FORWARD RETURN</span><span>{g3_bars} UNSEEN BARS</span></div>
      <div class="hero-num mono {g3_ret_cls}">{g3_ret:+.2}%</div>
      <div class="meta-line mono">
        <span>In-Sample Best: <strong class="teal">{g1_ret:+.2}%</strong></span>
        <span>Max Drawdown: <strong class="fail">-{g3_dd:.1}%</strong></span>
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
        <canvas id="ringCanvas" role="img" aria-label="3D volumetric Monte Carlo permutation torus with orbiting gate status nodes"></canvas>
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
      <ul class="log-list mono">
        {decision_log}
      </ul>
    </div>

    <div class="bottom-cell">
      <div class="tab-bar" role="tablist" aria-label="Analysis views">
        <button type="button" class="tab-btn mono" role="tab" aria-selected="true" data-tab="pane-chart">CHART</button>
        <button type="button" class="tab-btn mono" role="tab" aria-selected="false" data-tab="pane-eq">EQUITY</button>
        <button type="button" class="tab-btn mono" role="tab" aria-selected="false" data-tab="pane-perm">PERMUTATIONS</button>
        <button type="button" class="tab-btn mono" role="tab" aria-selected="false" data-tab="pane-sweep">SWEEP</button>
      </div>

      <div id="pane-chart" class="tab-pane active" role="tabpanel">
        <div class="readout mono">{symbol} {interval} recent out-of-sample OHLC candles · L = long entry · S = short entry</div>
        {candle_svg}
      </div>

      <div id="pane-eq" class="tab-pane" role="tabpanel">
        <div class="readout mono" id="eqReadout">Hover across the equity curve to inspect bar-by-bar OOS return.</div>
        {eq_svg}
      </div>

      <div id="pane-perm" class="tab-pane" role="tabpanel">
        <div class="readout mono">Gold line = real strategy Sharpe. Further right past the slate noise bars means real edge.</div>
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
          <table id="sweepTable">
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

<script>
(function() {{
  // 1. Tab switching
  var tabs = document.querySelectorAll('.tab-btn');
  var panes = document.querySelectorAll('.tab-pane');
  tabs.forEach(function(btn) {{
    btn.addEventListener('click', function() {{
      var target = btn.getAttribute('data-tab');
      tabs.forEach(function(b) {{ b.setAttribute('aria-selected', b === btn ? 'true' : 'false'); }});
      panes.forEach(function(p) {{ p.classList.toggle('active', p.id === target); }});
    }});
  }});

  // 2. Interactive equity crosshair
  var eqData = {eq_json};
  var eqSvg = document.getElementById('eqSvg');
  var readout = document.getElementById('eqReadout');
  var cross = document.getElementById('eqCross');
  if (eqSvg && eqData.length > 1) {{
    eqSvg.addEventListener('mousemove', function(e) {{
      var rect = eqSvg.getBoundingClientRect();
      var padL = 50, padR = 14, vbW = 580;
      var relX = ((e.clientX - rect.left) / rect.width) * vbW;
      var t = Math.max(0, Math.min(1, (relX - padL) / (vbW - padL - padR)));
      var idx = Math.round(t * (eqData.length - 1));
      var pct = (eqData[idx] - 1.0) * 100.0;
      readout.textContent = 'Bar ' + idx + ' / ' + (eqData.length - 1) + '  |  OOS Return: ' + (pct >= 0 ? '+' : '') + pct.toFixed(2) + '%';
      if (cross) {{
        var cx = padL + t * (vbW - padL - padR);
        cross.setAttribute('x1', cx.toFixed(1));
        cross.setAttribute('x2', cx.toFixed(1));
        cross.setAttribute('opacity', '0.9');
      }}
    }});
    eqSvg.addEventListener('mouseleave', function() {{
      readout.textContent = 'Hover across the equity curve to inspect bar-by-bar OOS return.';
      if (cross) cross.setAttribute('opacity', '0');
    }});
  }}

  // 3. Sortable sweep table
  var tbody = document.querySelector('#sweepTable tbody');
  var sortState = {{ key: 'sharpe', asc: false }};
  document.querySelectorAll('.sort-btn').forEach(function(b) {{
    b.addEventListener('click', function() {{
      var key = b.getAttribute('data-key');
      sortState.asc = (sortState.key === key) ? !sortState.asc : false;
      sortState.key = key;
      var rows = Array.from(tbody.querySelectorAll('tr'));
      rows.sort(function(a, c) {{
        var va = parseFloat(a.getAttribute('data-' + key)) || 0;
        var vc = parseFloat(c.getAttribute('data-' + key)) || 0;
        return sortState.asc ? va - vc : vc - va;
      }});
      rows.forEach(function(r) {{ tbody.appendChild(r); }});
    }});
  }});

  // 4. HiDPI 3D Volumetric Torus Mesh + Seamless Curved Filaments
  var canvas = document.getElementById('ringCanvas');
  var toggleBtn = document.getElementById('toggleRingBtn');
  if (canvas && canvas.getContext) {{
    var ctx = canvas.getContext('2d');
    var perms = {ring_json};
    var realSharpe = {g1_sharpe:.4};
    var gateFlags = {gate_flags_json};
    var overallPassed = {overall_passed};
    var symbol = "{symbol}";
    var verdictLabel = overallPassed ? "EDGE VERIFIED" : "NOISE KILLED";
    var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    var running = !reduced;
    var phase = 0;

    function resizeCanvas() {{
      var dpr = Math.min(window.devicePixelRatio || 1, 2.5);
      var rect = canvas.getBoundingClientRect();
      var cssW = Math.max(320, rect.width || 560);
      var cssH = 350;
      canvas.width = Math.round(cssW * dpr);
      canvas.height = Math.round(cssH * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      return {{ w: cssW, h: cssH }};
    }}

    var dims = resizeCanvas();
    window.addEventListener('resize', function() {{ dims = resizeCanvas(); if (!running) draw(); }});

    if (!running && toggleBtn) toggleBtn.textContent = 'Play Orbit';
    if (toggleBtn) {{
      toggleBtn.addEventListener('click', function() {{
        running = !running;
        toggleBtn.textContent = running ? 'Pause Orbit' : 'Play Orbit';
        if (running) requestAnimationFrame(draw);
      }});
    }}

    // Project a 3D point on a tilted torus (R major radius, r minor tube radius)
    function projectTorus(u, v, R, r, cx, cy, tiltX, tiltZ) {{
      var x0 = (R + r * Math.cos(v)) * Math.cos(u);
      var y0 = (R + r * Math.cos(v)) * Math.sin(u);
      var z0 = r * Math.sin(v);
      // Tilt around X then Z
      var y1 = y0 * Math.cos(tiltX) - z0 * Math.sin(tiltX);
      var z1 = y0 * Math.sin(tiltX) + z0 * Math.cos(tiltX);
      var x2 = x0 * Math.cos(tiltZ) - y1 * Math.sin(tiltZ);
      var y2 = x0 * Math.sin(tiltZ) + y1 * Math.cos(tiltZ);
      var persp = 460 / (460 - z1);
      return {{ x: cx + x2 * persp, y: cy + y2 * persp, z: z1 }};
    }}

    function draw() {{
      var w = dims.w, h = dims.h;
      var cx = w * 0.54, cy = h * 0.50;
      ctx.clearRect(0, 0, w, h);

      // Seamless Bezier filaments starting flush from left edge (x=0) right into the torus rim
      var leftYs = [44, 128, 214, 298];
      for (var g = 0; g < 4; g++) {{
        var sy = leftYs[g];
        var passed = gateFlags[g];
        var targetU = Math.PI * (0.82 + g * 0.12);
        var pt = projectTorus(targetU, 0, 122, 24, cx, cy, 0.82, -0.14);
        ctx.strokeStyle = passed ? 'rgba(52, 211, 153, 0.50)' : 'rgba(45, 212, 191, 0.26)';
        ctx.lineWidth = passed ? 1.5 : 1.0;
        ctx.beginPath();
        ctx.moveTo(0, sy);
        ctx.bezierCurveTo(w * 0.14, sy, cx - 175, pt.y, pt.x, pt.y);
        ctx.stroke();

        ctx.fillStyle = passed ? '#34d399' : '#2dd4bf';
        ctx.beginPath();
        ctx.arc(pt.x, pt.y, 2.5, 0, Math.PI * 2);
        ctx.fill();
      }}

      // Subtle radial core aura
      var aura = ctx.createRadialGradient(cx, cy, 12, cx, cy, 155);
      aura.addColorStop(0, overallPassed ? 'rgba(52, 211, 153, 0.16)' : 'rgba(45, 212, 191, 0.12)');
      aura.addColorStop(0.55, 'rgba(45, 212, 191, 0.04)');
      aura.addColorStop(1, 'rgba(6, 9, 14, 0)');
      ctx.fillStyle = aura;
      ctx.beginPath();
      ctx.arc(cx, cy, 155, 0, Math.PI * 2);
      ctx.fill();

      // Volumetric 3D silk torus mesh: 54 helical silk threads sampled from real permutation data
      var count = Math.max(1, perms.length);
      var R = Math.min(118, w * 0.23);
      var rTube = R * 0.31;
      var tiltX = 0.84;
      var tiltZ = -0.14;

      for (var sIdx = 0; sIdx < 72; sIdx++) {{
        var pVal = perms[sIdx % count];
        var beatReal = pVal >= realSharpe;
        var uOffset = (sIdx / 72) * Math.PI * 2 + phase * 0.55;
        var vOffset = (sIdx * 1.618) % (Math.PI * 2);
        var radiusJitter = rTube * (0.72 + ((sIdx * 13) % 10) * 0.045);

        ctx.beginPath();
        for (var seg = 0; seg <= 28; seg++) {{
          var t = seg / 28;
          var u = uOffset + t * Math.PI * 1.45;
          var v = vOffset + t * Math.PI * 4.0 + phase * 1.4;
          var p = projectTorus(u, v, R, radiusJitter, cx, cy, tiltX, tiltZ);
          if (seg === 0) ctx.moveTo(p.x, p.y);
          else ctx.lineTo(p.x, p.y);
        }}
        ctx.strokeStyle = beatReal ? 'rgba(251, 113, 133, 0.18)' : 'rgba(52, 211, 153, 0.20)';
        ctx.lineWidth = 0.65;
        ctx.stroke();
      }}

      // Specular silver-teal dust particles embedded on the torus surface
      for (var d = 0; d < 160; d++) {{
        var du = (d * 2.39996) + phase * (0.35 + (d % 3) * 0.08);
        var dv = (d * 1.17) + phase * 0.9;
        var dp = projectTorus(du, dv, R, rTube * 0.96, cx, cy, tiltX, tiltZ);
        var alpha = dp.z > 0 ? 0.55 : 0.18;
        ctx.fillStyle = (perms[d % count] >= realSharpe)
          ? 'rgba(251, 113, 133,' + alpha + ')'
          : 'rgba(220, 245, 242,' + alpha + ')';
        ctx.fillRect(dp.x, dp.y, 1.3, 1.3);
      }}

      // Orbiting G1..G4 nodes on the outer equatorial halo
      for (var n = 0; n < 4; n++) {{
        var na = (n * Math.PI / 2) + phase * 0.45;
        var np = projectTorus(na, 0, R + 44, 0, cx, cy, tiltX, tiltZ);
        var ok = gateFlags[n];
        ctx.fillStyle = '#0a0f16';
        ctx.strokeStyle = ok ? '#34d399' : '#fb7185';
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        ctx.arc(np.x, np.y, 13, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();

        ctx.fillStyle = ok ? '#34d399' : '#fb7185';
        ctx.font = '700 10px "Cascadia Mono", Consolas, monospace';
        ctx.textAlign = 'center';
        ctx.fillText('G' + (n + 1), np.x, np.y + 3.5);
      }}

      // Clean inner core badge
      ctx.fillStyle = '#06090e';
      ctx.strokeStyle = overallPassed ? '#34d399' : '#2dd4bf';
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.arc(cx, cy, 46, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();

      ctx.fillStyle = '#e6eef7';
      ctx.font = '700 12px "Cascadia Mono", Consolas, monospace';
      ctx.textAlign = 'center';
      ctx.fillText(symbol + ' · NG', cx, cy - 6);
      ctx.fillStyle = overallPassed ? '#34d399' : '#fb7185';
      ctx.font = '700 10px "Cascadia Mono", Consolas, monospace';
      ctx.fillText(verdictLabel, cx, cy + 10);
      ctx.fillStyle = '#6e839b';
      ctx.font = '10px "Cascadia Mono", Consolas, monospace';
      ctx.fillText('p=' + {g2_p:.4}.toFixed(4), cx, cy + 24);

      if (running) {{
        phase += 0.005;
        requestAnimationFrame(draw);
      }}
    }}
    draw();
  }}
}})();
</script>
</body>
</html>"#,
        symbol = report.symbol,
        interval = report.interval,
        strategy = report.strategy,
        bars = report.total_bars,
        elapsed = report.total_elapsed_ms,
        verdict_tag = verdict_tag,
        verdict_cls = verdict_cls,
        g1_cls = if report.gate1.passed { "pass" } else { "fail" },
        g2_cls = if report.gate2.passed { "pass" } else { "fail" },
        g3_cls = if report.gate3.passed { "pass" } else { "fail" },
        g4_cls = if report.gate4.passed { "pass" } else { "fail" },
        g3_ret_cls = if report.gate3.oos_metrics.total_return_pct >= 0.0 {
            "pass"
        } else {
            "fail"
        },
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
        g3_dd = report.gate3.oos_metrics.max_drawdown_pct,
        g3_bars = report.gate3.oos_bars,
        g3_folds = report.gate3.folds,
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
        ring_json = ring_json,
        eq_json = eq_json,
        gate_flags_json = gate_flags_json,
        overall_passed = if report.overall_passed { "true" } else { "false" },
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
    let h = 245.0_f64;
    let pad_l = 12.0_f64;
    let pad_r = 58.0_f64;
    let pad_t = 16.0_f64;
    let pad_b = 46.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;
    let mut max_vol = 1e-9_f64;
    for c in candles {
        if c.low < min_p {
            min_p = c.low;
        }
        if c.high > max_p {
            max_p = c.high;
        }
        if c.volume > max_vol {
            max_vol = c.volume;
        }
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

        let vh = (c.volume / max_vol) * 28.0;
        let vy = (h - 10.0) - vh;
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
        let prev_pos = if i > 0 {
            positions.get(i - 1).copied().unwrap_or(0)
        } else {
            0
        };
        if cur_pos != prev_pos && cur_pos != 0 {
            if cur_pos > 0 {
                let my = (y_lo + 11.0).min(h - 38.0);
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

    format!(
        "<svg viewBox='0 0 {w} {h}' width='100%' height='245' role='img' aria-label='Out-of-sample OHLC candlestick chart' xmlns='http://www.w3.org/2000/svg'>\
         {grid}{shapes}\
         </svg>"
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

fn build_equity_svg(curve: &[f64]) -> String {
    if curve.len() < 2 {
        return "<p class='readout'>Insufficient out-of-sample data.</p>".to_string();
    }
    let w = 580.0_f64;
    let h = 235.0_f64;
    let pad_l = 50.0_f64;
    let pad_r = 14.0_f64;
    let pad_t = 12.0_f64;
    let pad_b = 24.0_f64;
    let plot_w = w - pad_l - pad_r;
    let plot_h = h - pad_t - pad_b;

    let min_v = curve.iter().copied().fold(f64::INFINITY, f64::min).min(0.95);
    let max_v = curve.iter().copied().fold(f64::NEG_INFINITY, f64::max).max(1.05);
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

    format!(
        "<svg id='eqSvg' viewBox='0 0 {w} {h}' width='100%' height='235' role='img' aria-label='Walk-forward equity curve' xmlns='http://www.w3.org/2000/svg'>\
         {grid}\
         <line x1='{pad_l}' y1='{base_y:.1}' x2='{x2}' y2='{base_y:.1}' stroke='#6e839b' stroke-opacity='0.5' stroke-dasharray='4 4' />\
         <polygon points='{area_pts}' fill='{fill}' />\
         <polyline fill='none' stroke='{stroke}' stroke-width='2' points='{pts}' />\
         <line id='eqCross' x1='{pad_l}' y1='{pad_t}' x2='{pad_l}' y2='{yb}' stroke='#2dd4bf' stroke-width='1.2' opacity='0' />\
         </svg>",
        x2 = w - pad_r,
        yb = h - pad_b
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
