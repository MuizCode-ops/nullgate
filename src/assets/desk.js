(function() {
  var data = window.NULLGATE_DATA || {};

  // 1. Tab switching
  var tabs = document.querySelectorAll('.tab-btn');
  var panes = document.querySelectorAll('.tab-pane');
  tabs.forEach(function(btn) {
    btn.addEventListener('click', function() {
      var target = btn.getAttribute('data-tab');
      tabs.forEach(function(b) { b.setAttribute('aria-selected', b === btn ? 'true' : 'false'); });
      panes.forEach(function(p) { p.classList.toggle('active', p.id === target); });
    });
  });

  // 2. Interactive OHLC Candlestick Crosshair
  var candles = data.candles || [];
  var positions = data.positions || [];
  var candleSvg = document.getElementById('candleSvg');
  var candleReadout = document.getElementById('candleReadout');
  var candleCross = document.getElementById('candleCross');
  if (candleSvg && candles.length > 0) {
    var defaultCandleTxt = candleReadout ? candleReadout.textContent : '';
    candleSvg.addEventListener('mousemove', function(e) {
      var rect = candleSvg.getBoundingClientRect();
      var padL = 12, padR = 58, vbW = 620;
      var relX = ((e.clientX - rect.left) / rect.width) * vbW;
      var t = Math.max(0, Math.min(1, (relX - padL) / (vbW - padL - padR)));
      var idx = Math.min(candles.length - 1, Math.floor(t * candles.length));
      var c = candles[idx];
      var pos = positions[idx] || 0;
      var posTxt = pos > 0 ? 'LONG' : (pos < 0 ? 'SHORT' : 'FLAT');
      if (candleReadout && c) {
        candleReadout.textContent =
          c.dt + ' | O ' + c.o.toFixed(2) + ' H ' + c.h.toFixed(2) +
          ' L ' + c.l.toFixed(2) + ' C ' + c.c.toFixed(2) + ' | Pos: ' + posTxt;
      }
      if (candleCross) {
        var stepX = (vbW - padL - padR) / candles.length;
        var cx = padL + (idx + 0.5) * stepX;
        candleCross.setAttribute('x1', cx.toFixed(1));
        candleCross.setAttribute('x2', cx.toFixed(1));
        candleCross.setAttribute('opacity', '0.85');
      }
    });
    candleSvg.addEventListener('mouseleave', function() {
      if (candleReadout) candleReadout.textContent = defaultCandleTxt;
      if (candleCross) candleCross.setAttribute('opacity', '0');
    });
  }

  // 3. Interactive Equity + Buy-and-Hold Crosshair
  var eqData = data.equity || [];
  var bhData = data.buyHold || [];
  var eqDates = data.eqDates || [];
  var eqSvg = document.getElementById('eqSvg');
  var eqReadout = document.getElementById('eqReadout');
  var eqCross = document.getElementById('eqCross');
  if (eqSvg && eqData.length > 1) {
    var defaultEqTxt = eqReadout ? eqReadout.textContent : '';
    eqSvg.addEventListener('mousemove', function(e) {
      var rect = eqSvg.getBoundingClientRect();
      var padL = 50, padR = 14, vbW = 580;
      var relX = ((e.clientX - rect.left) / rect.width) * vbW;
      var t = Math.max(0, Math.min(1, (relX - padL) / (vbW - padL - padR)));
      var idx = Math.round(t * (eqData.length - 1));
      var stratPct = (eqData[idx] - 1.0) * 100.0;
      var bhVal = bhData[idx] || 1.0;
      var bhPct = (bhVal - 1.0) * 100.0;
      var alpha = stratPct - bhPct;
      var dt = eqDates[idx] || ('Bar ' + idx);
      if (eqReadout) {
        eqReadout.textContent =
          dt + ' | Strategy: ' + (stratPct >= 0 ? '+' : '') + stratPct.toFixed(2) + '%' +
          ' | Buy & Hold: ' + (bhPct >= 0 ? '+' : '') + bhPct.toFixed(2) + '%' +
          ' | Alpha: ' + (alpha >= 0 ? '+' : '') + alpha.toFixed(2) + '%';
      }
      if (eqCross) {
        var cx = padL + t * (vbW - padL - padR);
        eqCross.setAttribute('x1', cx.toFixed(1));
        eqCross.setAttribute('x2', cx.toFixed(1));
        eqCross.setAttribute('opacity', '0.9');
      }
    });
    eqSvg.addEventListener('mouseleave', function() {
      if (eqReadout) eqReadout.textContent = defaultEqTxt;
      if (eqCross) eqCross.setAttribute('opacity', '0');
    });
  }

  // 4. Sortable table columns
  document.querySelectorAll('table.sortable').forEach(function(tbl) {
    var tbody = tbl.querySelector('tbody');
    var sortState = { key: 'sharpe', asc: false };
    tbl.querySelectorAll('.sort-btn').forEach(function(b) {
      b.addEventListener('click', function() {
        var key = b.getAttribute('data-key');
        sortState.asc = (sortState.key === key) ? !sortState.asc : false;
        sortState.key = key;
        var rows = Array.from(tbody.querySelectorAll('tr'));
        rows.sort(function(a, c) {
          var va = parseFloat(a.getAttribute('data-' + key)) || 0;
          var vc = parseFloat(c.getAttribute('data-' + key)) || 0;
          return sortState.asc ? va - vc : vc - va;
        });
        rows.forEach(function(r) { tbody.appendChild(r); });
      });
    });
  });

  // 5. HiDPI 3D Volumetric Silk Torus + Bezier Filaments + Orbiting Nodes
  var canvas = document.getElementById('ringCanvas');
  var toggleBtn = document.getElementById('toggleRingBtn');
  if (canvas && canvas.getContext) {
    var ctx = canvas.getContext('2d');
    var perms = data.ringPerms || [];
    var realSharpe = data.realSharpe || 0;
    var nodes = data.orbitNodes || [
      { label: 'G1', ok: false },
      { label: 'G2', ok: false },
      { label: 'G3', ok: false },
      { label: 'G4', ok: false }
    ];
    var overallPassed = !!data.overallPassed;
    var coreTitle = data.coreTitle || 'NULLGATE';
    var coreSub = data.coreSub || (overallPassed ? 'EDGE VERIFIED' : 'NOISE KILLED');
    var coreMeta = data.coreMeta || '';
    var reduced = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    var running = !reduced;
    var phase = 0;

    function resizeCanvas() {
      var dpr = Math.min(window.devicePixelRatio || 1, 2.5);
      var rect = canvas.getBoundingClientRect();
      var cssW = Math.max(320, rect.width || 560);
      var cssH = 350;
      canvas.width = Math.round(cssW * dpr);
      canvas.height = Math.round(cssH * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      return { w: cssW, h: cssH };
    }

    var dims = resizeCanvas();
    window.addEventListener('resize', function() { dims = resizeCanvas(); if (!running) draw(); });

    if (!running && toggleBtn) toggleBtn.textContent = 'Play Orbit';
    if (toggleBtn) {
      toggleBtn.addEventListener('click', function() {
        running = !running;
        toggleBtn.textContent = running ? 'Pause Orbit' : 'Play Orbit';
        if (running) requestAnimationFrame(draw);
      });
    }

    function projectTorus(u, v, R, r, cx, cy, tiltX, tiltZ) {
      var x0 = (R + r * Math.cos(v)) * Math.cos(u);
      var y0 = (R + r * Math.cos(v)) * Math.sin(u);
      var z0 = r * Math.sin(v);
      var y1 = y0 * Math.cos(tiltX) - z0 * Math.sin(tiltX);
      var z1 = y0 * Math.sin(tiltX) + z0 * Math.cos(tiltX);
      var x2 = x0 * Math.cos(tiltZ) - y1 * Math.sin(tiltZ);
      var y2 = x0 * Math.sin(tiltZ) + y1 * Math.cos(tiltZ);
      var persp = 460 / (460 - z1);
      return { x: cx + x2 * persp, y: cy + y2 * persp, z: z1 };
    }

    function draw() {
      var w = dims.w, h = dims.h;
      var cx = w * 0.54, cy = h * 0.50;
      ctx.clearRect(0, 0, w, h);

      var R = Math.min(118, w * 0.23);
      var rTube = R * 0.31;
      var tiltX = 0.84;
      var tiltZ = -0.14;

      // Seamless Bezier filaments from left edge (x=0) into torus rim
      var filCount = Math.min(4, nodes.length);
      for (var g = 0; g < filCount; g++) {
        var sy = 44 + g * 85;
        var ok = nodes[g].ok;
        var targetU = Math.PI * (0.82 + g * 0.12);
        var pt = projectTorus(targetU, 0, R + 4, rTube * 0.75, cx, cy, tiltX, tiltZ);
        ctx.strokeStyle = ok ? 'rgba(52, 211, 153, 0.50)' : 'rgba(45, 212, 191, 0.26)';
        ctx.lineWidth = ok ? 1.5 : 1.0;
        ctx.beginPath();
        ctx.moveTo(0, sy);
        ctx.bezierCurveTo(w * 0.14, sy, cx - 175, pt.y, pt.x, pt.y);
        ctx.stroke();

        ctx.fillStyle = ok ? '#34d399' : '#2dd4bf';
        ctx.beginPath();
        ctx.arc(pt.x, pt.y, 2.5, 0, Math.PI * 2);
        ctx.fill();
      }

      // Subtle core aura
      var aura = ctx.createRadialGradient(cx, cy, 12, cx, cy, 155);
      aura.addColorStop(0, overallPassed ? 'rgba(52, 211, 153, 0.16)' : 'rgba(45, 212, 191, 0.12)');
      aura.addColorStop(0.55, 'rgba(45, 212, 191, 0.04)');
      aura.addColorStop(1, 'rgba(6, 9, 14, 0)');
      ctx.fillStyle = aura;
      ctx.beginPath();
      ctx.arc(cx, cy, 155, 0, Math.PI * 2);
      ctx.fill();

      // 72 helical 3D silk torus threads
      var count = Math.max(1, perms.length);
      for (var sIdx = 0; sIdx < 72; sIdx++) {
        var pVal = perms[sIdx % count];
        var beatReal = pVal >= realSharpe;
        var uOffset = (sIdx / 72) * Math.PI * 2 + phase * 0.55;
        var vOffset = (sIdx * 1.618) % (Math.PI * 2);
        var radiusJitter = rTube * (0.72 + ((sIdx * 13) % 10) * 0.045);

        ctx.beginPath();
        for (var seg = 0; seg <= 28; seg++) {
          var t = seg / 28;
          var u = uOffset + t * Math.PI * 1.45;
          var v = vOffset + t * Math.PI * 4.0 + phase * 1.4;
          var p = projectTorus(u, v, R, radiusJitter, cx, cy, tiltX, tiltZ);
          if (seg === 0) ctx.moveTo(p.x, p.y);
          else ctx.lineTo(p.x, p.y);
        }
        ctx.strokeStyle = beatReal ? 'rgba(251, 113, 133, 0.18)' : 'rgba(52, 211, 153, 0.20)';
        ctx.lineWidth = 0.65;
        ctx.stroke();
      }

      // Surface specular dust
      for (var d = 0; d < 160; d++) {
        var du = (d * 2.39996) + phase * (0.35 + (d % 3) * 0.08);
        var dv = (d * 1.17) + phase * 0.9;
        var dp = projectTorus(du, dv, R, rTube * 0.96, cx, cy, tiltX, tiltZ);
        var alpha = dp.z > 0 ? 0.55 : 0.18;
        ctx.fillStyle = (perms[d % count] >= realSharpe)
          ? 'rgba(251, 113, 133,' + alpha + ')'
          : 'rgba(220, 245, 242,' + alpha + ')';
        ctx.fillRect(dp.x, dp.y, 1.3, 1.3);
      }

      // Orbiting perimeter nodes (G1-G4 or Multi-Coin tickers)
      for (var n = 0; n < nodes.length; n++) {
        var na = (n * (Math.PI * 2) / nodes.length) + phase * 0.42;
        var np = projectTorus(na, 0, R + 44, 0, cx, cy, tiltX, tiltZ);
        var okNode = nodes[n].ok;
        ctx.fillStyle = '#0a0f16';
        ctx.strokeStyle = okNode ? '#34d399' : '#fb7185';
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        ctx.arc(np.x, np.y, 15, 0, Math.PI * 2);
        ctx.fill();
        ctx.stroke();

        ctx.fillStyle = okNode ? '#34d399' : '#fb7185';
        ctx.font = '700 9.5px "Cascadia Mono", Consolas, monospace';
        ctx.textAlign = 'center';
        ctx.fillText(nodes[n].label, np.x, np.y + 3.5);
      }

      // Inner core badge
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
      ctx.fillText(coreTitle, cx, cy - 6);
      ctx.fillStyle = overallPassed ? '#34d399' : '#fb7185';
      ctx.font = '700 10px "Cascadia Mono", Consolas, monospace';
      ctx.fillText(coreSub, cx, cy + 10);
      ctx.fillStyle = '#6e839b';
      ctx.font = '10px "Cascadia Mono", Consolas, monospace';
      ctx.fillText(coreMeta, cx, cy + 24);

      if (running) {
        phase += 0.005;
        requestAnimationFrame(draw);
      }
    }
    draw();
  }
})();
