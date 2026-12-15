"""Lightweight TensorBoard-style live web dashboard for Balatro RL runs.

Zero third-party dependencies (Python stdlib + inline Canvas UI). Reads
`runs/*/metrics.jsonl` live without interrupting ongoing training.

Usage:
    python tools/dashboard.py --runs-dir runs --host 0.0.0.0 --port 6006
"""

from __future__ import annotations

import argparse
import json
import subprocess
import time
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, urlparse

HTML_PAGE = r"""<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Balatro RL Dashboard</title>
<style>
  :root {
    --bg: #0e1117;
    --panel: #161b22;
    --panel-border: #2b313a;
    --text: #e6edf3;
    --muted: #8b949e;
    --accent: #58a6ff;
    --green: #3fb950;
    --orange: #f0883e;
    --red: #f85149;
  }
  * { box-sizing: border-box; }
  body {
    margin: 0;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: var(--bg);
    color: var(--text);
  }
  header {
    position: sticky;
    top: 0;
    z-index: 20;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 12px 20px;
    background: rgba(14, 17, 23, 0.94);
    backdrop-filter: blur(8px);
    border-bottom: 1px solid var(--panel-border);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 16px;
    font-weight: 600;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    padding: 3px 9px;
    border-radius: 999px;
    background: var(--panel);
    border: 1px solid var(--panel-border);
    color: var(--muted);
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--green);
  }
  .controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 14px;
    font-size: 13px;
    color: var(--muted);
  }
  .controls label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  select, button {
    background: var(--panel);
    color: var(--text);
    border: 1px solid var(--panel-border);
    border-radius: 6px;
    padding: 4px 10px;
    font-size: 13px;
    cursor: pointer;
  }
  button:hover { border-color: var(--accent); }
  main {
    max-width: 1520px;
    margin: 0 auto;
    padding: 16px 20px 40px;
  }
  .run-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-bottom: 14px;
    padding: 10px 14px;
    background: var(--panel);
    border: 1px solid var(--panel-border);
    border-radius: 10px;
  }
  .run-chip {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 4px 10px;
    border-radius: 8px;
    border: 1px solid var(--panel-border);
    font-size: 13px;
    cursor: pointer;
    user-select: none;
  }
  .swatch {
    width: 10px;
    height: 10px;
    border-radius: 2px;
  }
  .kpi-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(185px, 1fr));
    gap: 12px;
    margin-bottom: 18px;
  }
  .kpi {
    background: var(--panel);
    border: 1px solid var(--panel-border);
    border-radius: 10px;
    padding: 12px 14px;
  }
  .kpi-label {
    font-size: 12px;
    color: var(--muted);
    margin-bottom: 4px;
  }
  .kpi-val {
    font-size: 22px;
    font-weight: 600;
    letter-spacing: -0.3px;
  }
  .kpi-sub {
    font-size: 11px;
    color: var(--muted);
    margin-top: 3px;
  }
  h2 {
    font-size: 14px;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.6px;
    margin: 22px 0 10px;
  }
  .chart-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(420px, 1fr));
    gap: 14px;
  }
  .card {
    background: var(--panel);
    border: 1px solid var(--panel-border);
    border-radius: 10px;
    padding: 12px 14px 10px;
    position: relative;
  }
  .card-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    margin-bottom: 6px;
  }
  .card-title {
    font-size: 14px;
    font-weight: 600;
  }
  .card-latest {
    font-size: 12px;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  canvas {
    width: 100%;
    height: 220px;
    display: block;
  }
  .tooltip {
    position: fixed;
    pointer-events: none;
    z-index: 50;
    display: none;
    background: rgba(13, 17, 23, 0.96);
    border: 1px solid var(--panel-border);
    border-radius: 8px;
    padding: 8px 10px;
    font-size: 12px;
    line-height: 1.45;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.45);
    font-variant-numeric: tabular-nums;
  }
  .bars {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: 8px 16px;
    padding-top: 4px;
  }
  .bar-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
  }
  .bar-name {
    width: 120px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .bar-track {
    flex: 1;
    height: 8px;
    background: #21262d;
    border-radius: 4px;
    overflow: hidden;
  }
  .bar-fill {
    height: 100%;
    background: var(--accent);
    border-radius: 4px;
  }
  .bar-pct {
    width: 48px;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
</style>
</head>
<body>
<header>
  <div class="brand">
    <span>Balatro RL Monitor</span>
    <span class="pill"><span class="dot" id="liveDot"></span><span id="statusText">loading...</span></span>
    <span class="pill" id="gpuPill" style="display:none;"></span>
  </div>
  <div class="controls">
    <label>Smoothing
      <input type="range" id="smoothRange" min="0" max="0.95" step="0.05" value="0.6" />
      <span id="smoothVal">0.60</span>
    </label>
    <label>X-Axis
      <select id="xAxisSel">
        <option value="global_step">global_step</option>
        <option value="update">update</option>
        <option value="elapsed_s">elapsed_s</option>
      </select>
    </label>
    <label>
      <input type="checkbox" id="autoRefresh" checked />
      Auto (5s)
    </label>
    <button id="refreshBtn" type="button">Refresh</button>
  </div>
</header>

<main>
  <div class="run-bar" id="runBar"></div>
  <div class="kpi-grid" id="kpiGrid"></div>

  <h2>Losses &amp; Trust Region</h2>
  <div class="chart-grid" id="lossGrid"></div>

  <h2>256-Seed Evaluation</h2>
  <div class="chart-grid" id="evalGrid"></div>

  <h2>Policy Entropies &amp; Rollout</h2>
  <div class="chart-grid" id="rolloutGrid"></div>

  <h2>Throughput &amp; Schedules</h2>
  <div class="chart-grid" id="sysGrid"></div>

  <h2>Latest Eval Action Mix</h2>
  <div class="card">
    <div class="card-head">
      <span class="card-title" id="opMixTitle">op_ratios</span>
      <span class="card-latest" id="opMixSub"></span>
    </div>
    <div class="bars" id="opBars"></div>
  </div>
</main>

<div class="tooltip" id="tooltip"></div>

<script>
const PALETTE = ["#58a6ff", "#3fb950", "#f0883e", "#bc8cff", "#ff7b72", "#39c5cf"];
const CHART_GROUPS = {
  lossGrid: [
    { id: "vf_loss", title: "Value Loss (vf_loss)", phase: "ppo", key: "vf_loss" },
    { id: "pg_loss", title: "Policy Loss (pg_loss)", phase: "ppo", key: "pg_loss" },
    { id: "aux_loss", title: "Auxiliary Loss (aux_loss)", phase: "ppo", key: "aux_loss" },
    { id: "approx_kl", title: "Approx KL (approx_kl)", phase: "ppo", key: "approx_kl" },
  ],
  evalGrid: [
    { id: "eval_win", title: "Eval Win Rate (%)", phase: "ppo_eval", key: "win_rate", scale: 100 },
    { id: "eval_ante", title: "Eval Mean Ante", phase: "ppo_eval", key: "mean_ante" },
    { id: "eval_blinds", title: "Eval Mean Blinds Won", phase: "ppo_eval", key: "mean_blinds_won" },
    { id: "eval_ret", title: "Eval Avg Return", phase: "ppo_eval", key: "avg_return" },
  ],
  rolloutGrid: [
    { id: "roll_ante", title: "Rollout Mean Ante", phase: "ppo", key: "rollout_mean_ante" },
    { id: "roll_win", title: "Rollout Win Rate (%)", phase: "ppo", key: "rollout_win_rate", scale: 100 },
    { id: "ent_op", title: "Entropy: Op", phase: "ppo", key: "ent_op" },
    { id: "ent_slot", title: "Entropy: Slot", phase: "ppo", key: "ent_slot" },
    { id: "ent_card", title: "Entropy: Card", phase: "ppo", key: "ent_card" },
  ],
  sysGrid: [
    { id: "total_sps", title: "Total SPS", phase: "ppo", key: "total_sps" },
    { id: "env_sps", title: "Env SPS", phase: "ppo", key: "env_sps" },
    { id: "lr", title: "Learning Rate", phase: "ppo", key: "lr" },
    { id: "macro_eps", title: "Macro Explore Eps", phase: "ppo", key: "macro_eps" },
  ],
};

const state = {
  runs: [],
  enabled: new Set(),
  dataByRun: {},
  chartMeta: {},
  initializedSelection: false,
};

function colorForRun(name) {
  const idx = state.runs.findIndex(r => r.name === name);
  return PALETTE[(idx >= 0 ? idx : 0) % PALETTE.length];
}

function emaSmooth(values, weight) {
  if (weight <= 0 || values.length === 0) return values.slice();
  const out = new Array(values.length);
  let last = values[0];
  out[0] = last;
  for (let i = 1; i < values.length; i++) {
    last = weight * last + (1 - weight) * values[i];
    out[i] = last;
  }
  return out;
}

function fmtNum(v) {
  if (v === null || v === undefined || Number.isNaN(v)) return "-";
  const a = Math.abs(v);
  if (a >= 1e6) return (v / 1e6).toFixed(2) + "M";
  if (a >= 1e4) return (v / 1e3).toFixed(1) + "k";
  if (a > 0 && a < 1e-3) return v.toExponential(2);
  if (a >= 100) return v.toFixed(1);
  if (a >= 10) return v.toFixed(2);
  return v.toFixed(4);
}

function buildContainers() {
  for (const [gridId, specs] of Object.entries(CHART_GROUPS)) {
    const grid = document.getElementById(gridId);
    grid.innerHTML = "";
    for (const spec of specs) {
      const card = document.createElement("div");
      card.className = "card";
      card.innerHTML = `
        <div class="card-head">
          <span class="card-title">${spec.title}</span>
          <span class="card-latest" id="latest_${spec.id}"></span>
        </div>
        <canvas id="canvas_${spec.id}"></canvas>
      `;
      grid.appendChild(card);
      const canvas = card.querySelector("canvas");
      canvas.addEventListener("mousemove", (e) => handleHover(spec.id, canvas, e));
      canvas.addEventListener("mouseleave", () => {
        document.getElementById("tooltip").style.display = "none";
      });
    }
  }
}

function renderRunBar() {
  const bar = document.getElementById("runBar");
  bar.innerHTML = '<span style="font-size:12px;color:var(--muted);margin-right:4px;">Runs:</span>';
  for (const r of state.runs) {
    const chip = document.createElement("label");
    chip.className = "run-chip";
    const checked = state.enabled.has(r.name) ? "checked" : "";
    chip.innerHTML = `
      <input type="checkbox" ${checked} data-run="${r.name}" />
      <span class="swatch" style="background:${colorForRun(r.name)}"></span>
      <span>${r.name}</span>
      <span style="color:var(--muted);font-size:11px;">(${fmtNum(r.last_step)})</span>
    `;
    chip.querySelector("input").addEventListener("change", (ev) => {
      if (ev.target.checked) state.enabled.add(r.name);
      else state.enabled.delete(r.name);
      renderAll();
    });
    bar.appendChild(chip);
  }
}

function pickPrimaryRun() {
  const active = state.runs.filter(r => state.enabled.has(r.name));
  if (active.length === 0) return null;
  active.sort((a, b) => b.mtime - a.mtime);
  return active[0].name;
}

function renderKPIs() {
  const grid = document.getElementById("kpiGrid");
  const primary = pickPrimaryRun();
  if (!primary || !state.dataByRun[primary]) {
    grid.innerHTML = "";
    return;
  }
  const rows = state.dataByRun[primary];
  const ppo = rows.filter(r => r.phase === "ppo");
  const evs = rows.filter(r => r.phase === "ppo_eval");
  const lastPpo = ppo[ppo.length - 1] || {};
  const lastEv = evs[evs.length - 1] || {};
  let bestEv = null;
  for (const e of evs) {
    if (!bestEv || e.win_rate > bestEv.win_rate || (e.win_rate === bestEv.win_rate && e.mean_ante > bestEv.mean_ante)) {
      bestEv = e;
    }
  }
  const cards = [
    { label: `Active Run (${primary})`, val: `Upd ${lastPpo.update ?? "-"}`, sub: `step ${fmtNum(lastPpo.global_step)}` },
    { label: "Best Eval Win Rate", val: bestEv ? (bestEv.win_rate * 100).toFixed(2) + "%" : "-", sub: bestEv ? `ante ${bestEv.mean_ante.toFixed(2)} @ ${fmtNum(bestEv.global_step)}` : "waiting for eval" },
    { label: "Latest Eval Ante", val: lastEv.mean_ante !== undefined ? lastEv.mean_ante.toFixed(2) : "-", sub: lastEv.mean_blinds_won !== undefined ? `blinds ${lastEv.mean_blinds_won.toFixed(2)}` : "-" },
    { label: "Latest Value Loss", val: fmtNum(lastPpo.vf_loss), sub: `pg ${fmtNum(lastPpo.pg_loss)} | aux ${fmtNum(lastPpo.aux_loss)}` },
    { label: "Approx KL / Ent", val: fmtNum(lastPpo.approx_kl), sub: `op ${fmtNum(lastPpo.ent_op)} / slot ${fmtNum(lastPpo.ent_slot)}` },
    { label: "Throughput (SPS)", val: fmtNum(lastPpo.total_sps), sub: `env ${fmtNum(lastPpo.env_sps)}` },
  ];
  grid.innerHTML = cards.map(c => `
    <div class="kpi">
      <div class="kpi-label">${c.label}</div>
      <div class="kpi-val">${c.val}</div>
      <div class="kpi-sub">${c.sub}</div>
    </div>
  `).join("");

  const opBars = document.getElementById("opBars");
  const opTitle = document.getElementById("opMixTitle");
  const opSub = document.getElementById("opMixSub");
  if (!lastEv || Object.keys(lastEv).length === 0) {
    opTitle.textContent = `Action Mix (${primary})`;
    opSub.textContent = "No eval yet";
    opBars.innerHTML = "";
    return;
  }
  opTitle.textContent = `Action Mix (${primary})`;
  opSub.textContent = `Update ${lastEv.update} @ ${fmtNum(lastEv.global_step)}`;
  const ratios = Object.entries(lastEv)
    .filter(([k]) => k.startsWith("ratio/"))
    .map(([k, v]) => [k.slice(6), Number(v) * 100])
    .sort((a, b) => b[1] - a[1]);
  opBars.innerHTML = ratios.map(([name, pct]) => `
    <div class="bar-row">
      <span class="bar-name">${name}</span>
      <div class="bar-track"><div class="bar-fill" style="width:${Math.min(pct, 100).toFixed(1)}%"></div></div>
      <span class="bar-pct">${pct.toFixed(1)}%</span>
    </div>
  `).join("");
}

function drawChart(spec) {
  const canvas = document.getElementById(`canvas_${spec.id}`);
  const latestEl = document.getElementById(`latest_${spec.id}`);
  if (!canvas) return;

  const dpr = window.devicePixelRatio || 1;
  const rect = canvas.getBoundingClientRect();
  const w = Math.max(300, Math.floor(rect.width));
  const h = 220;
  canvas.width = w * dpr;
  canvas.height = h * dpr;
  const ctx = canvas.getContext("2d");
  ctx.scale(dpr, dpr);

  ctx.clearRect(0, 0, w, h);

  const smoothW = parseFloat(document.getElementById("smoothRange").value);
  const xKey = document.getElementById("xAxisSel").value;
  const scale = spec.scale || 1;

  const seriesList = [];
  let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;

  for (const r of state.runs) {
    if (!state.enabled.has(r.name)) continue;
    const rows = (state.dataByRun[r.name] || []).filter(row => row.phase === spec.phase && row[spec.key] !== undefined && row[spec.key] !== null);
    if (rows.length === 0) continue;
    const xs = rows.map(row => Number(row[xKey] ?? row.global_step ?? 0));
    const ysRaw = rows.map(row => Number(row[spec.key]) * scale);
    const ysSmooth = emaSmooth(ysRaw, smoothW);
    for (let i = 0; i < xs.length; i++) {
      if (xs[i] < minX) minX = xs[i];
      if (xs[i] > maxX) maxX = xs[i];
      if (ysRaw[i] < minY) minY = ysRaw[i];
      if (ysRaw[i] > maxY) maxY = ysRaw[i];
    }
    seriesList.push({
      run: r.name,
      color: colorForRun(r.name),
      xs,
      ysRaw,
      ysSmooth,
      updates: rows.map(row => row.update),
    });
  }

  const pad = { left: 54, right: 14, top: 10, bottom: 26 };
  const plotW = w - pad.left - pad.right;
  const plotH = h - pad.top - pad.bottom;

  if (seriesList.length === 0) {
    ctx.fillStyle = "#8b949e";
    ctx.font = "12px sans-serif";
    ctx.fillText("No data yet", pad.left + 8, pad.top + 24);
    latestEl.textContent = "-";
    state.chartMeta[spec.id] = null;
    return;
  }

  if (minX === maxX) { minX -= 1; maxX += 1; }
  if (minY === maxY) { minY -= 0.5; maxY += 0.5; }
  const yMargin = (maxY - minY) * 0.08;
  minY -= yMargin;
  maxY += yMargin;

  const toX = (x) => pad.left + ((x - minX) / (maxX - minX)) * plotW;
  const toY = (y) => pad.top + plotH - ((y - minY) / (maxY - minY)) * plotH;

  // Grid & axis labels
  ctx.strokeStyle = "#21262d";
  ctx.lineWidth = 1;
  ctx.fillStyle = "#8b949e";
  ctx.font = "11px monospace";
  const yTicks = 4;
  for (let i = 0; i <= yTicks; i++) {
    const yv = minY + ((maxY - minY) * i) / yTicks;
    const py = toY(yv);
    ctx.beginPath();
    ctx.moveTo(pad.left, py);
    ctx.lineTo(w - pad.right, py);
    ctx.stroke();
    ctx.textAlign = "right";
    ctx.fillText(fmtNum(yv), pad.left - 6, py + 4);
  }
  const xTicks = 4;
  for (let i = 0; i <= xTicks; i++) {
    const xv = minX + ((maxX - minX) * i) / xTicks;
    const px = toX(xv);
    ctx.beginPath();
    ctx.moveTo(px, pad.top);
    ctx.lineTo(px, h - pad.bottom);
    ctx.stroke();
    ctx.textAlign = "center";
    ctx.fillText(fmtNum(xv), px, h - 8);
  }

  // Raw faint traces + smoothed bold curves
  for (const s of seriesList) {
    if (smoothW > 0) {
      ctx.strokeStyle = s.color + "44";
      ctx.lineWidth = 1.1;
      ctx.beginPath();
      for (let i = 0; i < s.xs.length; i++) {
        const px = toX(s.xs[i]), py = toY(s.ysRaw[i]);
        if (i === 0) ctx.moveTo(px, py); else ctx.lineTo(px, py);
      }
      ctx.stroke();
    }
    ctx.strokeStyle = s.color;
    ctx.lineWidth = 2.0;
    ctx.beginPath();
    for (let i = 0; i < s.xs.length; i++) {
      const px = toX(s.xs[i]), py = toY(s.ysSmooth[i]);
      if (i === 0) ctx.moveTo(px, py); else ctx.lineTo(px, py);
    }
    ctx.stroke();
    if (s.xs.length <= 40) {
      ctx.fillStyle = s.color;
      for (let i = 0; i < s.xs.length; i++) {
        ctx.beginPath();
        ctx.arc(toX(s.xs[i]), toY(s.ysRaw[i]), 2.6, 0, Math.PI * 2);
        ctx.fill();
      }
    }
  }

  const lastSummary = seriesList.map(s => `${s.run}: ${fmtNum(s.ysRaw[s.ysRaw.length - 1])}`).join(" | ");
  latestEl.textContent = lastSummary;
  state.chartMeta[spec.id] = { pad, plotW, minX, maxX, seriesList, xKey };
}

function handleHover(specId, canvas, event) {
  const meta = state.chartMeta[specId];
  const tip = document.getElementById("tooltip");
  if (!meta) { tip.style.display = "none"; return; }
  const rect = canvas.getBoundingClientRect();
  const mx = event.clientX - rect.left;
  if (mx < meta.pad.left || mx > rect.width - meta.pad.right) {
    tip.style.display = "none";
    return;
  }
  const targetX = meta.minX + ((mx - meta.pad.left) / meta.plotW) * (meta.maxX - meta.minX);
  const lines = [`<div style="color:#8b949e;margin-bottom:3px;">${meta.xKey}: ${fmtNum(targetX)}</div>`];
  for (const s of meta.seriesList) {
    let bestIdx = 0, bestDist = Infinity;
    for (let i = 0; i < s.xs.length; i++) {
      const d = Math.abs(s.xs[i] - targetX);
      if (d < bestDist) { bestDist = d; bestIdx = i; }
    }
    lines.push(
      `<div><span style="color:${s.color}">&#9632;</span> <b>${s.run}</b> (upd ${s.updates[bestIdx]}): ` +
      `raw <b>${fmtNum(s.ysRaw[bestIdx])}</b> / smooth ${fmtNum(s.ysSmooth[bestIdx])}</div>`
    );
  }
  tip.innerHTML = lines.join("");
  tip.style.display = "block";
  tip.style.left = Math.min(event.clientX + 14, window.innerWidth - 320) + "px";
  tip.style.top = Math.max(event.clientY - 10, 12) + "px";
}

function renderAll() {
  renderRunBar();
  renderKPIs();
  for (const specs of Object.values(CHART_GROUPS)) {
    for (const spec of specs) drawChart(spec);
  }
}

async function fetchAll() {
  try {
    const r = await fetch("/api/runs");
    const info = await r.json();
    state.runs = info.runs || [];
    if (!state.initializedSelection && state.runs.length > 0) {
      const sorted = [...state.runs].sort((a, b) => b.mtime - a.mtime);
      state.enabled.add(sorted[0].name);
      state.initializedSelection = true;
    }
    const fetches = state.runs.map(async (run) => {
      const res = await fetch(`/api/metrics?run=${encodeURIComponent(run.name)}`);
      state.dataByRun[run.name] = await res.json();
    });
    await Promise.all(fetches);

    const gpuPill = document.getElementById("gpuPill");
    if (info.gpu) {
      gpuPill.style.display = "inline-flex";
      gpuPill.textContent = `GPU ${info.gpu}`;
    } else {
      gpuPill.style.display = "none";
    }
    const now = new Date().toLocaleTimeString();
    document.getElementById("statusText").textContent = `Updated ${now}`;
    document.getElementById("liveDot").style.background = "#3fb950";
    renderAll();
  } catch (err) {
    document.getElementById("statusText").textContent = `Error: ${err.message}`;
    document.getElementById("liveDot").style.background = "#f85149";
  }
}

buildContainers();
document.getElementById("smoothRange").addEventListener("input", (e) => {
  document.getElementById("smoothVal").textContent = Number(e.target.value).toFixed(2);
  renderAll();
});
document.getElementById("xAxisSel").addEventListener("change", renderAll);
document.getElementById("refreshBtn").addEventListener("click", fetchAll);
window.addEventListener("resize", renderAll);

fetchAll();
setInterval(() => {
  if (document.getElementById("autoRefresh").checked) fetchAll();
}, 5000);
</script>
</body>
</html>
"""


def _read_jsonl(path: Path) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    if not path.exists():
        return rows
    with path.open("r", encoding="utf-8", errors="ignore") as f:
        for line in f:
            line = line.strip()
            if not line:
                continue
            try:
                rows.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    return rows


def _query_gpu_summary() -> str | None:
    try:
        out = subprocess.check_output(
            [
                "nvidia-smi",
                "--query-gpu=utilization.gpu,temperature.gpu,power.draw",
                "--format=csv,noheader",
            ],
            stderr=subprocess.DEVNULL,
            timeout=1.5,
            text=True,
        ).strip()
        if not out:
            return None
        first = out.splitlines()[0]
        parts = [p.strip() for p in first.split(",")]
        if len(parts) >= 3:
            return f"{parts[0]} | {parts[1]}°C | {parts[2]}"
        return first
    except (OSError, subprocess.SubprocessError):
        return None


def _list_runs(runs_dir: Path) -> list[dict[str, Any]]:
    items: list[dict[str, Any]] = []
    if not runs_dir.exists():
        return items
    for p in sorted(runs_dir.iterdir()):
        mf = p / "metrics.jsonl"
        if not p.is_dir() or not mf.exists():
            continue
        stat = mf.stat()
        rows = _read_jsonl(mf)
        last_step = int(rows[-1].get("global_step", 0)) if rows else 0
        items.append(
            {
                "name": p.name,
                "mtime": stat.st_mtime,
                "size_bytes": stat.st_size,
                "num_records": len(rows),
                "last_step": last_step,
            }
        )
    return items


def make_handler(runs_dir: Path) -> type[BaseHTTPRequestHandler]:
    gpu_cache: dict[str, Any] = {"ts": 0.0, "val": None}

    class DashboardHandler(BaseHTTPRequestHandler):
        def log_message(self, format: str, *args: Any) -> None:
            return

        def _send_json(self, payload: Any, status: int = HTTPStatus.OK) -> None:
            raw = json.dumps(payload).encode("utf-8")
            self.send_response(status)
            self.send_header("Content-Type", "application/json; charset=utf-8")
            self.send_header("Content-Length", str(len(raw)))
            self.send_header("Cache-Control", "no-store")
            self.end_headers()
            self.wfile.write(raw)

        def do_GET(self) -> None:
            parsed = urlparse(self.path)
            if parsed.path in ("/", "/index.html"):
                raw = HTML_PAGE.encode("utf-8")
                self.send_response(HTTPStatus.OK)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.send_header("Content-Length", str(len(raw)))
                self.send_header("Cache-Control", "no-store")
                self.end_headers()
                self.wfile.write(raw)
                return

            if parsed.path == "/api/runs":
                now = time.monotonic()
                if now - gpu_cache["ts"] > 4.0:
                    gpu_cache["val"] = _query_gpu_summary()
                    gpu_cache["ts"] = now
                self._send_json({"runs": _list_runs(runs_dir), "gpu": gpu_cache["val"]})
                return

            if parsed.path == "/api/metrics":
                qs = parse_qs(parsed.query)
                run_name = (qs.get("run") or [""])[0]
                if not run_name or "/" in run_name or "\\" in run_name or ".." in run_name:
                    self._send_json({"error": "invalid run name"}, HTTPStatus.BAD_REQUEST)
                    return
                mf = runs_dir / run_name / "metrics.jsonl"
                self._send_json(_read_jsonl(mf))
                return

            self.send_error(HTTPStatus.NOT_FOUND, "Not Found")

    return DashboardHandler


def main() -> None:
    parser = argparse.ArgumentParser(description="Live web dashboard for Balatro RL metrics")
    parser.add_argument("--runs-dir", type=Path, default=Path("runs"), help="Runs directory")
    parser.add_argument("--host", type=str, default="0.0.0.0", help="Bind host")
    parser.add_argument("--port", type=int, default=6006, help="Bind port")
    args = parser.parse_args()

    server = ThreadingHTTPServer((args.host, args.port), make_handler(args.runs_dir))
    print(f"[DASHBOARD] Serving {args.runs_dir.resolve()} at http://{args.host}:{args.port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
