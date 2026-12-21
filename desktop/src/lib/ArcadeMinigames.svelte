<script>
  /**
   * ArcadeMinigames.svelte — Starlight Arcade Lobby & 5 Playable Flashcard Minigames.
   *
   * 100% non-toxic, zero loot boxes; every hit/miss writes genuine FSRS `reviewed` events to
   * `state/events.jsonl`, charges the Learn Flame, and advances cross-ecosystem cabinet unlocks!
   *
   * Responsive Thumbnail Grid:
   *   - Wide Desktop (`>= 1180px`): 5 cabinets per row
   *   - Medium Desktop (`900–1179px`): 4 per row
   *   - Tablet (`560–899px`): 2 per row
   *   - Mobile (`<= 559px`): 1 per row
   *
   * 5 Playable Cabinets (3 Starter + 2 Milestone Rewards, all unlocked for playtesting):
   *   1. `nebula_breaker`       — Vector Space Shooter (Asteroids-style 60 FPS canvas)
   *   2. `starfall_relay`       — Comet Shield Defense (typo-forgiving type or `1–4` pads)
   *   3. `gantry_sorter`        — Library Conveyor Robotics (route moving crates to chutes `1–4`)
   *   4. `constellation_weaver` — Starlight Pair Weaving (connect matching Prompt ↔ Answer stars)
   *   5. `echo_volley`          — Solarpunk Paddle Rally (4-lane 60 FPS volley canvas)
   */
  import { onDestroy, onMount } from 'svelte';
  import {
    getArcadeCards,
    getArcadeCatalog,
    gradeExpeditionTypedAnswer,
    recordEvent,
    synthesizeReadAloud,
    toMediaUrl
  } from './api.js';

  let {
    initialScope = null, // { udcWing, branchId, deckId, title, gameId }
    preloadedCards = null,
    practiceVoiceStyle = '',
    onStreakUpdated = () => {},
    onExit = null
  } = $props();

  let activeGameId = $state(''); // '' = Lobby, or cabinet id
  let catalog = $state({
    games: [],
    totalReviews: 0,
    completedLessons: 0,
    learnFlamePct: 0,
    testingUnlockAll: true
  });
  let pool = $state([]);
  let loading = $state(true);
  let cardCursor = $state(0);
  let score = $state(0);
  let combo = $state(0);
  let bestCombo = $state(0);
  let shields = $state(3);
  let wave = $state(1);
  let gameOver = $state(false);
  let statusHint = $state('');

  // Audio playback
  let activeAudio = null;
  let playingAudio = $state(false);

  // Asteroids (`nebula_breaker`) canvas state
  let canvasEl = $state(null);
  let rafId = 0;
  let ship = { x: 380, y: 215, vx: 0, vy: 0, angle: -Math.PI / 2 };
  let keys = new Set();
  let asteroids = [];
  let bullets = [];
  let particles = [];
  let highlightTrueUntil = 0;
  let trueHintLabel = '';
  let nextWaveAt = 0;
  let lastFrameMs = 0;

  // Starfall Relay state
  let comets = $state([]);
  let starInput = $state('');
  let starTimer = null;
  let starOptions = $state([]);
  let starBeam = $state(null);

  // Gantry Sorter state
  let gantryTimer = null;
  let gantryProgress = $state(0);
  let gantrySelectedLane = $state(0);
  let gantryOptions = $state([]);
  let gantryFlash = $state(null);

  // Constellation Weaver state
  let weaverPairs = $state([]); // [{ id, card, prompt, answer }]
  let weaverLeftOrder = $state([]);
  let weaverRightOrder = $state([]);
  let weaverMatchedIds = $state({}); // { [id]: true }
  let weaverSelectedLeft = $state(null);
  let weaverErrorId = $state(null);

  // Echo Volley (`echo_volley`) canvas state
  let volleyCanvasEl = $state(null);
  let volleyRafId = 0;
  let volleyLastMs = 0;
  let volleyLane = $state(1);
  let volleyOptions = $state([]);
  let volleyOrb = { lane: 1, y: 40, speed: 78, rising: false, flashOkUntil: 0, flashErrUntil: 0 };

  const currentCard = $derived(pool.length > 0 ? pool[cardCursor % pool.length] : null);
  const activeGameMeta = $derived(
    (catalog.games || []).find((g) => g.id === activeGameId) || null
  );

  function shuffle(arr) {
    const out = [...arr];
    for (let i = out.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [out[i], out[j]] = [out[j], out[i]];
    }
    return out;
  }

  function wrapLines(text, maxChars = 18) {
    const words = String(text || '').trim().split(/\s+/);
    const lines = [];
    let cur = '';
    for (const w of words) {
      if (!cur) cur = w;
      else if ((cur + ' ' + w).length <= maxChars) cur += ' ' + w;
      else {
        lines.push(cur);
        cur = w;
        if (lines.length >= 2) break;
      }
    }
    if (cur && lines.length < 2) lines.push(cur);
    return lines.map((l) => (l.length > maxChars + 2 ? l.slice(0, maxChars) + '…' : l));
  }

  function makeAsteroidPoly(radius) {
    const pts = [];
    const n = 9;
    for (let i = 0; i < n; i++) {
      const a = (Math.PI * 2 * i) / n;
      const r = radius * (0.82 + Math.random() * 0.28);
      pts.push({ x: Math.cos(a) * r, y: Math.sin(a) * r });
    }
    return pts;
  }

  function buildChoices(card) {
    if (!card) return [];
    return shuffle([card.answer, ...(card.distractors || []).slice(0, 3)]);
  }

  async function logArcadeReview(card, passed, platformId) {
    if (!card) return;
    const updated = await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'reviewed',
      modality: 'game',
      target: {
        courseId: card.courseId,
        lessonId: card.lessonId,
        itemId: card.cardKey,
        platform: `loci-${platformId}`,
        title: card.prompt
      },
      evaluations: [{ concept: card.cardKey, outcome: passed ? 'pass' : 'fail', fsrsRating: passed ? 3 : 1 }],
      result: { score: passed ? 1.0 : 0.0, durationSec: 8, graded: true }
    }).catch(() => null);
    if (updated) onStreakUpdated(updated);
    getArcadeCatalog()
      .then((cat) => { if (cat && cat.games) catalog = cat; })
      .catch(() => {});
  }

  function spawnBurst(x, y, color, count = 18) {
    for (let i = 0; i < count; i++) {
      const a = Math.random() * Math.PI * 2;
      const sp = 55 + Math.random() * 145;
      particles.push({
        x, y,
        vx: Math.cos(a) * sp,
        vy: Math.sin(a) * sp,
        life: 0.45 + Math.random() * 0.35,
        maxLife: 0.8,
        color
      });
    }
  }

  // =========================================================================
  // 1. NEBULA BREAKER (60 FPS Asteroids Vector Shooter)
  // =========================================================================
  function spawnAsteroidWave(card) {
    if (!card) return;
    const w = 760;
    const h = 430;
    ship.x = w / 2;
    ship.y = h / 2;
    ship.vx = 0;
    ship.vy = 0;
    bullets = [];
    const choices = shuffle([
      { text: card.answer, correct: true },
      ...(card.distractors || []).slice(0, 3).map((d) => ({ text: d, correct: false }))
    ]);
    const corners = [
      { x: 115, y: 85 },
      { x: w - 115, y: 90 },
      { x: 120, y: h - 85 },
      { x: w - 120, y: h - 85 }
    ];
    const baseSpeed = Math.min(54, 24 + wave * 3);
    asteroids = choices.map((c, idx) => {
      const pos = corners[idx % corners.length];
      const ang = Math.atan2(h / 2 - pos.y, w / 2 - pos.x) + (Math.random() - 0.5) * 1.1;
      const r = 46;
      return {
        id: idx,
        x: pos.x + (Math.random() - 0.5) * 32,
        y: pos.y + (Math.random() - 0.5) * 24,
        vx: Math.cos(ang) * baseSpeed,
        vy: Math.sin(ang) * baseSpeed,
        r,
        rot: Math.random() * Math.PI * 2,
        vrot: (Math.random() - 0.5) * 0.7,
        poly: makeAsteroidPoly(r),
        text: c.text,
        lines: wrapLines(c.text, 15),
        correct: c.correct,
        alive: true
      };
    });
  }

  function firePlasma(targetAngle = null) {
    if (gameOver || !currentCard || nextWaveAt > 0) return;
    const ang = targetAngle ?? ship.angle;
    ship.angle = ang;
    bullets.push({
      x: ship.x + Math.cos(ang) * 20,
      y: ship.y + Math.sin(ang) * 20,
      vx: Math.cos(ang) * 520,
      vy: Math.sin(ang) * 520,
      life: 1.2
    });
  }

  function handleCanvasMove(e) {
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = (e.clientX - rect.left) * (760 / rect.width);
    const sy = (e.clientY - rect.top) * (430 / rect.height);
    ship.angle = Math.atan2(sy - ship.y, sx - ship.x);
  }

  function handleCanvasClick(e) {
    handleCanvasMove(e);
    firePlasma();
  }

  function tickAsteroids(nowMs) {
    if (!canvasEl || activeGameId !== 'nebula_breaker') { rafId = 0; return; }
    const ctx = canvasEl.getContext('2d');
    if (!ctx) { rafId = 0; return; }
    const dt = Math.min(0.05, lastFrameMs ? (nowMs - lastFrameMs) / 1000 : 0.016);
    lastFrameMs = nowMs;

    const W = 760;
    const H = 430;

    if (!gameOver) {
      if (keys.has('ArrowLeft') || keys.has('KeyA')) ship.angle -= 3.2 * dt;
      if (keys.has('ArrowRight') || keys.has('KeyD')) ship.angle += 3.2 * dt;
      if (keys.has('ArrowUp') || keys.has('KeyW')) {
        ship.vx += Math.cos(ship.angle) * 190 * dt;
        ship.vy += Math.sin(ship.angle) * 190 * dt;
      }
      ship.vx *= 0.96;
      ship.vy *= 0.96;
      ship.x = (ship.x + ship.vx * dt + W) % W;
      ship.y = (ship.y + ship.vy * dt + H) % H;
    }

    if (nextWaveAt > 0 && nowMs >= nextWaveAt) {
      nextWaveAt = 0;
      if (!gameOver) {
        cardCursor = (cardCursor + 1) % pool.length;
        wave += 1;
        spawnAsteroidWave(pool[cardCursor]);
      }
    }

    for (let i = bullets.length - 1; i >= 0; i--) {
      const b = bullets[i];
      b.x += b.vx * dt;
      b.y += b.vy * dt;
      b.life -= dt;
      if (b.life <= 0 || b.x < -10 || b.x > W + 10 || b.y < -10 || b.y > H + 10) {
        bullets.splice(i, 1);
        continue;
      }
      for (const a of asteroids) {
        if (!a.alive) continue;
        if (Math.hypot(b.x - a.x, b.y - a.y) <= a.r) {
          bullets.splice(i, 1);
          if (a.correct) {
            a.alive = false;
            spawnBurst(a.x, a.y, '#17e8e2', 20);
            spawnBurst(a.x, a.y, '#f42eb1', 12);
            combo += 1;
            if (combo > bestCombo) bestCombo = combo;
            score += 100 + combo * 25;
            statusHint = `Hit! +${100 + combo * 25} · Combo ${combo}×`;
            logArcadeReview(currentCard, true, 'nebula-breaker');
            nextWaveAt = nowMs + 520;
          } else {
            a.alive = false;
            spawnBurst(a.x, a.y, '#ffd166', 14);
            combo = 0;
            shields = Math.max(0, shields - 1);
            highlightTrueUntil = nowMs + 1150;
            trueHintLabel = currentCard.answer;
            statusHint = `Missed — answer: "${currentCard.answer}"`;
            logArcadeReview(currentCard, false, 'nebula-breaker');
            if (shields <= 0) gameOver = true;
            else nextWaveAt = nowMs + 1150;
          }
          break;
        }
      }
    }

    for (const a of asteroids) {
      if (!a.alive) continue;
      a.x += a.vx * dt;
      a.y += a.vy * dt;
      a.rot += a.vrot * dt;
      if (a.x < a.r + 12) { a.x = a.r + 12; a.vx = Math.abs(a.vx); }
      if (a.x > W - a.r - 12) { a.x = W - a.r - 12; a.vx = -Math.abs(a.vx); }
      if (a.y < a.r + 12) { a.y = a.r + 12; a.vy = Math.abs(a.vy); }
      if (a.y > H - a.r - 12) { a.y = H - a.r - 12; a.vy = -Math.abs(a.vy); }
    }

    for (let i = particles.length - 1; i >= 0; i--) {
      const p = particles[i];
      p.x += p.vx * dt;
      p.y += p.vy * dt;
      p.life -= dt;
      if (p.life <= 0) particles.splice(i, 1);
    }

    ctx.fillStyle = '#070412';
    ctx.fillRect(0, 0, W, H);
    ctx.strokeStyle = 'rgba(139, 111, 214, 0.09)';
    ctx.lineWidth = 1;
    for (let x = 40; x < W; x += 40) { ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, H); ctx.stroke(); }
    for (let y = 40; y < H; y += 40) { ctx.beginPath(); ctx.moveTo(0, y); ctx.lineTo(W, y); ctx.stroke(); }

    const showCue = nowMs < highlightTrueUntil;
    for (const a of asteroids) {
      if (!a.alive) continue;
      ctx.save();
      ctx.translate(a.x, a.y);
      ctx.rotate(a.rot);
      ctx.beginPath();
      a.poly.forEach((pt, idx) => (idx === 0 ? ctx.moveTo(pt.x, pt.y) : ctx.lineTo(pt.x, pt.y)));
      ctx.closePath();
      ctx.fillStyle = '#181033';
      ctx.fill();
      ctx.lineWidth = showCue && a.correct ? 3.5 : 2;
      ctx.strokeStyle = showCue && a.correct ? '#38e8b0' : '#9a86e0';
      ctx.stroke();
      ctx.restore();

      ctx.font = 'bold 12px system-ui, -apple-system, sans-serif';
      const maxLineW = Math.max(...a.lines.map((l) => ctx.measureText(l).width), 40);
      const pw = maxLineW + 18;
      const ph = a.lines.length * 15 + 10;
      ctx.fillStyle = showCue && a.correct ? 'rgba(56,232,176,0.22)' : 'rgba(10,6,22,0.88)';
      ctx.strokeStyle = showCue && a.correct ? '#38e8b0' : 'rgba(23,232,226,0.45)';
      ctx.lineWidth = 1.2;
      ctx.beginPath();
      ctx.roundRect(a.x - pw / 2, a.y - ph / 2, pw, ph, 8);
      ctx.fill();
      ctx.stroke();

      ctx.fillStyle = '#f3f1fa';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      a.lines.forEach((ln, idx) => {
        const yOff = (idx - (a.lines.length - 1) / 2) * 14;
        ctx.fillText(ln, a.x, a.y + yOff);
      });
    }

    for (const b of bullets) {
      ctx.fillStyle = '#f42eb1';
      ctx.beginPath();
      ctx.arc(b.x, b.y, 4.5, 0, Math.PI * 2);
      ctx.fill();
    }
    for (const p of particles) {
      ctx.globalAlpha = Math.max(0, p.life / p.maxLife);
      ctx.fillStyle = p.color;
      ctx.beginPath();
      ctx.arc(p.x, p.y, 2.8, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.globalAlpha = 1;

    ctx.save();
    ctx.translate(ship.x, ship.y);
    ctx.rotate(ship.angle);
    ctx.beginPath();
    ctx.moveTo(19, 0);
    ctx.lineTo(-14, -11);
    ctx.lineTo(-8, 0);
    ctx.lineTo(-14, 11);
    ctx.closePath();
    ctx.fillStyle = 'rgba(23, 23, 226, 0.25)';
    ctx.fill();
    ctx.strokeStyle = '#17e8e2';
    ctx.lineWidth = 2.2;
    ctx.stroke();
    ctx.restore();

    if (showCue && trueHintLabel) {
      ctx.fillStyle = '#38e8b0';
      ctx.font = 'bold 14px system-ui, sans-serif';
      ctx.textAlign = 'center';
      ctx.fillText(`Answer: ${trueHintLabel}`, W / 2, H - 18);
    }

    rafId = requestAnimationFrame(tickAsteroids);
  }

  // =========================================================================
  // 2. STARFALL RELAY (Comet Shield Defense)
  // =========================================================================
  function startStarfallRound() {
    if (!currentCard) return;
    starInput = '';
    starOptions = buildChoices(currentCard);
    comets = [{ id: cardCursor, y: 12, text: currentCard.prompt }];
  }

  async function interceptStarfall(answerText, isTyped = false) {
    if (gameOver || !currentCard) return;
    let passed = false;
    if (isTyped) {
      const g = await gradeExpeditionTypedAnswer(answerText, currentCard.answer, currentCard.languageIso || 'en');
      passed = g.passed;
    } else {
      passed = String(answerText).trim().toLowerCase() === currentCard.answer.trim().toLowerCase();
    }
    starBeam = passed ? 'ok' : 'err';
    setTimeout(() => (starBeam = null), 280);
    await logArcadeReview(currentCard, passed, 'starfall-relay');
    if (passed) {
      combo += 1;
      if (combo > bestCombo) bestCombo = combo;
      score += 100 + combo * 20;
      statusHint = `Intercepted! +${100 + combo * 20}`;
    } else {
      combo = 0;
      shields = Math.max(0, shields - 1);
      statusHint = `Answer: "${currentCard.answer}"`;
      if (shields <= 0) { gameOver = true; return; }
    }
    cardCursor = (cardCursor + 1) % pool.length;
    wave += 1;
    startStarfallRound();
  }

  // =========================================================================
  // 3. GANTRY SORTER (Conveyor Belt Chute Routing)
  // =========================================================================
  function startGantryRound() {
    if (!currentCard) return;
    gantryProgress = 0;
    gantryOptions = buildChoices(currentCard);
    gantrySelectedLane = Math.min(gantrySelectedLane, Math.max(0, gantryOptions.length - 1));
  }

  async function routeGantryLane(laneIdx) {
    if (gameOver || !currentCard || !gantryOptions[laneIdx]) return;
    gantrySelectedLane = laneIdx;
    const chosen = gantryOptions[laneIdx];
    const passed = String(chosen).trim().toLowerCase() === currentCard.answer.trim().toLowerCase();
    gantryFlash = passed ? 'ok' : 'err';
    setTimeout(() => (gantryFlash = null), 280);
    await logArcadeReview(currentCard, passed, 'gantry-sorter');
    if (passed) {
      combo += 1;
      if (combo > bestCombo) bestCombo = combo;
      score += 110 + combo * 20;
      statusHint = `Sorted into chute ${laneIdx + 1}! +${110 + combo * 20}`;
    } else {
      combo = 0;
      shields = Math.max(0, shields - 1);
      statusHint = `Wrong chute — belonged in "${currentCard.answer}"`;
      if (shields <= 0) { gameOver = true; return; }
    }
    cardCursor = (cardCursor + 1) % pool.length;
    wave += 1;
    startGantryRound();
  }

  // =========================================================================
  // 4. CONSTELLATION WEAVER (Starlight Pair Matching)
  // =========================================================================
  function startWeaverWave() {
    if (pool.length === 0) return;
    const count = Math.min(4, pool.length);
    const items = [];
    for (let i = 0; i < count; i++) {
      const card = pool[(cardCursor + i) % pool.length];
      items.push({ id: `${wave}_${i}`, card, prompt: card.prompt, answer: card.answer });
    }
    weaverPairs = items;
    weaverLeftOrder = items.map((_, i) => i);
    weaverRightOrder = shuffle(items.map((_, i) => i));
    weaverMatchedIds = {};
    weaverSelectedLeft = null;
    weaverErrorId = null;
  }

  const weaverThreads = $derived.by(() => {
    const out = [];
    for (let li = 0; li < weaverLeftOrder.length; li++) {
      const pIdx = weaverLeftOrder[li];
      const pair = weaverPairs[pIdx];
      if (!pair || !weaverMatchedIds[pair.id]) continue;
      const ri = weaverRightOrder.indexOf(pIdx);
      if (ri < 0) continue;
      const y1 = 15 + (li + 0.5) * (70 / Math.max(1, weaverLeftOrder.length));
      const y2 = 15 + (ri + 0.5) * (70 / Math.max(1, weaverRightOrder.length));
      out.push({ id: pair.id, y1, y2 });
    }
    return out;
  });

  async function pickWeaverRight(pairIdx) {
    if (gameOver || weaverSelectedLeft === null) return;
    const leftPair = weaverPairs[weaverSelectedLeft];
    const rightPair = weaverPairs[pairIdx];
    if (!leftPair || !rightPair || weaverMatchedIds[rightPair.id]) return;

    if (leftPair.id === rightPair.id) {
      weaverMatchedIds = { ...weaverMatchedIds, [leftPair.id]: true };
      weaverSelectedLeft = null;
      combo += 1;
      if (combo > bestCombo) bestCombo = combo;
      score += 120 + combo * 20;
      statusHint = `Constellation linked! +${120 + combo * 20}`;
      await logArcadeReview(leftPair.card, true, 'constellation-weaver');
      if (Object.keys(weaverMatchedIds).length >= weaverPairs.length) {
        setTimeout(() => {
          if (gameOver || activeGameId !== 'constellation_weaver') return;
          cardCursor = (cardCursor + weaverPairs.length) % pool.length;
          wave += 1;
          startWeaverWave();
        }, 420);
      }
    } else {
      weaverErrorId = rightPair.id;
      setTimeout(() => { if (weaverErrorId === rightPair.id) weaverErrorId = null; }, 350);
      combo = 0;
      shields = Math.max(0, shields - 1);
      statusHint = `Not linked — "${leftPair.prompt}" → "${leftPair.answer}"`;
      await logArcadeReview(leftPair.card, false, 'constellation-weaver');
      if (shields <= 0) gameOver = true;
    }
  }

  // =========================================================================
  // 5. ECHO VOLLEY (4-Lane Solarpunk Paddle Rally)
  // =========================================================================
  function startVolleyRound() {
    if (!currentCard) return;
    volleyOptions = buildChoices(currentCard);
    volleyOrb = {
      lane: Math.floor(Math.random() * 4),
      y: 42,
      speed: Math.min(185, 76 + wave * 8),
      rising: false,
      flashOkUntil: volleyOrb.flashOkUntil,
      flashErrUntil: volleyOrb.flashErrUntil
    };
  }

  function handleVolleyMove(e) {
    if (!volleyCanvasEl) return;
    const rect = volleyCanvasEl.getBoundingClientRect();
    const x = (e.clientX - rect.left) * (760 / rect.width);
    volleyLane = Math.max(0, Math.min(3, Math.floor(x / (760 / 4))));
  }

  function tickVolley(nowMs) {
    if (!volleyCanvasEl || activeGameId !== 'echo_volley') { volleyRafId = 0; return; }
    const ctx = volleyCanvasEl.getContext('2d');
    if (!ctx) { volleyRafId = 0; return; }
    const dt = Math.min(0.05, volleyLastMs ? (nowMs - volleyLastMs) / 1000 : 0.016);
    volleyLastMs = nowMs;

    const W = 760;
    const H = 380;
    const laneW = W / 4;
    const paddleY = H - 78;

    if (!gameOver && currentCard && volleyOptions.length === 4) {
      if (volleyOrb.rising) {
        volleyOrb.y -= 390 * dt;
        if (volleyOrb.y <= 34) {
          cardCursor = (cardCursor + 1) % pool.length;
          wave += 1;
          startVolleyRound();
        }
      } else {
        volleyOrb.y += volleyOrb.speed * dt;
        if (volleyOrb.y >= paddleY - 12) {
          const chosen = volleyOptions[volleyLane] || '';
          const passed = String(chosen).trim().toLowerCase() === currentCard.answer.trim().toLowerCase();
          if (passed) {
            combo += 1;
            if (combo > bestCombo) bestCombo = combo;
            score += 120 + combo * 25;
            statusHint = `Volley returned! +${120 + combo * 25}`;
            volleyOrb.flashOkUntil = nowMs + 280;
            volleyOrb.rising = true;
            volleyOrb.lane = volleyLane;
            logArcadeReview(currentCard, true, 'echo-volley');
          } else {
            combo = 0;
            shields = Math.max(0, shields - 1);
            statusHint = `Missed volley — answer: "${currentCard.answer}"`;
            volleyOrb.flashErrUntil = nowMs + 420;
            logArcadeReview(currentCard, false, 'echo-volley');
            if (shields <= 0) {
              gameOver = true;
            } else {
              cardCursor = (cardCursor + 1) % pool.length;
              wave += 1;
              startVolleyRound();
            }
          }
        }
      }
    }

    // Draw background & 4 lanes
    ctx.fillStyle = '#070412';
    ctx.fillRect(0, 0, W, H);
    for (let i = 0; i < 4; i++) {
      const lx = i * laneW;
      const isActive = i === volleyLane;
      ctx.fillStyle = isActive ? 'rgba(56, 232, 176, 0.08)' : 'rgba(139, 111, 214, 0.03)';
      ctx.fillRect(lx + 4, 10, laneW - 8, H - 20);
      ctx.strokeStyle = isActive ? '#38e8b0' : 'rgba(139, 111, 214, 0.22)';
      ctx.lineWidth = isActive ? 2 : 1;
      ctx.strokeRect(lx + 4, 10, laneW - 8, H - 20);

      // Answer label inside bottom pad
      ctx.fillStyle = isActive ? '#122624' : '#120b24';
      ctx.fillRect(lx + 10, paddleY + 14, laneW - 20, 44);
      ctx.strokeStyle = isActive ? '#38e8b0' : 'rgba(154,134,224,0.3)';
      ctx.strokeRect(lx + 10, paddleY + 14, laneW - 20, 44);

      const lbl = `${i + 1}. ${volleyOptions[i] || ''}`;
      ctx.fillStyle = '#f3f1fa';
      ctx.font = 'bold 12px system-ui, sans-serif';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      const lines = wrapLines(lbl, 19);
      lines.forEach((ln, idx) => {
        ctx.fillText(ln, lx + laneW / 2, paddleY + 36 + (idx - (lines.length - 1) / 2) * 14);
      });
    }

    // Player paddle bar
    const px = volleyLane * laneW + 14;
    ctx.fillStyle = '#38e8b0';
    ctx.beginPath();
    ctx.roundRect(px, paddleY, laneW - 28, 10, 5);
    ctx.fill();

    // Volley orb drifting down the center
    const ox = volleyOrb.rising ? (volleyOrb.lane * laneW + laneW / 2) : W / 2;
    const oy = volleyOrb.y;
    const orbColor =
      nowMs < volleyOrb.flashOkUntil ? '#38e8b0' : nowMs < volleyOrb.flashErrUntil ? '#ff6b9d' : '#17e8e2';
    ctx.fillStyle = orbColor;
    ctx.beginPath();
    ctx.arc(ox, oy, 16, 0, Math.PI * 2);
    ctx.fill();
    ctx.strokeStyle = '#ffffff';
    ctx.lineWidth = 2;
    ctx.stroke();

    // Prompt banner riding cleanly beside the orb
    if (currentCard) {
      ctx.font = 'bold 14px system-ui, sans-serif';
      const pText = currentCard.prompt.length > 42 ? currentCard.prompt.slice(0, 40) + '…' : currentCard.prompt;
      const bw = Math.min(W - 40, Math.max(180, ctx.measureText(pText).width + 30));
      ctx.fillStyle = 'rgba(11, 6, 24, 0.92)';
      ctx.strokeStyle = orbColor;
      ctx.lineWidth = 1.5;
      ctx.beginPath();
      ctx.roundRect(W / 2 - bw / 2, Math.max(20, oy - 48), bw, 28, 14);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = '#f8f6ff';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(pText, W / 2, Math.max(34, oy - 34));
    }

    volleyRafId = requestAnimationFrame(tickVolley);
  }

  // =========================================================================
  // Shared Lifecycle & Controls
  // =========================================================================
  async function playCardAudio() {
    if (!currentCard) return;
    if (activeAudio) { try { activeAudio.pause(); } catch (_) {} }
    playingAudio = true;
    try {
      let src = '';
      if (currentCard.audioPath) {
        src = toMediaUrl(currentCard.audioPath);
      } else {
        const res = await synthesizeReadAloud(currentCard.prompt, currentCard.languageIso || 'en', practiceVoiceStyle || null);
        if (res && res.audioBase64) src = `data:${res.mime || 'audio/wav'};base64,${res.audioBase64}`;
      }
      if (!src) { playingAudio = false; return; }
      const audio = new Audio(src);
      activeAudio = audio;
      audio.onended = () => (playingAudio = false);
      audio.onerror = () => (playingAudio = false);
      await audio.play();
    } catch (_) {
      playingAudio = false;
    }
  }

  function startGame(gameId) {
    activeGameId = gameId;
    score = 0;
    combo = 0;
    shields = 3;
    wave = 1;
    gameOver = false;
    statusHint = '';
    nextWaveAt = 0;
    highlightTrueUntil = 0;
    cardCursor = 0;
    if (pool.length === 0) return;
    if (gameId === 'nebula_breaker') spawnAsteroidWave(pool[0]);
    else if (gameId === 'starfall_relay') startStarfallRound();
    else if (gameId === 'gantry_sorter') startGantryRound();
    else if (gameId === 'constellation_weaver') startWeaverWave();
    else if (gameId === 'echo_volley') startVolleyRound();
  }

  function returnToLobby() {
    activeGameId = '';
    gameOver = false;
    statusHint = '';
  }

  function handleKeydown(e) {
    if (!activeGameId || gameOver) return;
    const tag = (e.target && e.target.tagName) || '';
    if (tag === 'INPUT') return;

    if (activeGameId === 'nebula_breaker') {
      if (['ArrowLeft', 'ArrowRight', 'ArrowUp', 'Space'].includes(e.code)) e.preventDefault();
      keys.add(e.code);
      if (e.code === 'Space') firePlasma();
      const quickIdx = ['1', '2', '3', '4'].indexOf(e.key);
      if (quickIdx >= 0 && asteroids[quickIdx]?.alive) {
        const a = asteroids[quickIdx];
        firePlasma(Math.atan2(a.y - ship.y, a.x - ship.x));
      }
    } else if (activeGameId === 'starfall_relay') {
      const idx = ['1', '2', '3', '4'].indexOf(e.key);
      if (idx >= 0 && starOptions[idx]) interceptStarfall(starOptions[idx], false);
    } else if (activeGameId === 'gantry_sorter') {
      if (e.code === 'ArrowLeft' || e.code === 'KeyA') {
        e.preventDefault();
        gantrySelectedLane = (gantrySelectedLane + 3) % 4;
      } else if (e.code === 'ArrowRight' || e.code === 'KeyD') {
        e.preventDefault();
        gantrySelectedLane = (gantrySelectedLane + 1) % 4;
      } else if (e.code === 'Space' || e.code === 'Enter') {
        e.preventDefault();
        routeGantryLane(gantrySelectedLane);
      } else {
        const idx = ['1', '2', '3', '4'].indexOf(e.key);
        if (idx >= 0) routeGantryLane(idx);
      }
    } else if (activeGameId === 'constellation_weaver') {
      const li = ['1', '2', '3', '4'].indexOf(e.key);
      if (li >= 0 && li < weaverLeftOrder.length) {
        const pIdx = weaverLeftOrder[li];
        if (!weaverMatchedIds[weaverPairs[pIdx]?.id]) weaverSelectedLeft = pIdx;
      }
      const ri = ['q', 'w', 'e', 'r'].indexOf(String(e.key || '').toLowerCase());
      if (ri >= 0 && ri < weaverRightOrder.length) {
        pickWeaverRight(weaverRightOrder[ri]);
      }
    } else if (activeGameId === 'echo_volley') {
      if (e.code === 'ArrowLeft' || e.code === 'KeyA') {
        e.preventDefault();
        volleyLane = Math.max(0, volleyLane - 1);
      } else if (e.code === 'ArrowRight' || e.code === 'KeyD') {
        e.preventDefault();
        volleyLane = Math.min(3, volleyLane + 1);
      } else {
        const idx = ['1', '2', '3', '4'].indexOf(e.key);
        if (idx >= 0) volleyLane = idx;
      }
    }
  }

  function handleKeyup(e) { keys.delete(e.code); }

  async function loadAll() {
    loading = true;
    try {
      const cat = await getArcadeCatalog().catch(() => null);
      if (cat && cat.games) catalog = cat;

      if (Array.isArray(preloadedCards) && preloadedCards.length > 0) {
        const merged = shuffle(preloadedCards);
        const seen = new Set(merged.map((c) => c.cardKey || c.prompt));
        if (merged.length < 6) {
          const extra = await getArcadeCards({
            udcWing: initialScope?.udcWing || null,
            branchId: initialScope?.branchId || null,
            deckId: initialScope?.deckId || null,
            limit: 18
          }).catch(() => []);
          for (const item of shuffle(extra || [])) {
            const k = item.cardKey || item.prompt;
            if (!seen.has(k)) {
              seen.add(k);
              merged.push(item);
            }
          }
        }
        pool = merged;
      } else {
        const items = await getArcadeCards({
          udcWing: initialScope?.udcWing || null,
          branchId: initialScope?.branchId || null,
          deckId: initialScope?.deckId || null,
          limit: 36
        }).catch(() => []);
        pool = shuffle(items || []);
      }
      if (initialScope?.gameId) startGame(initialScope.gameId);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (activeGameId === 'nebula_breaker' && canvasEl && pool.length > 0 && !rafId) {
      lastFrameMs = 0;
      if (asteroids.length === 0) spawnAsteroidWave(pool[cardCursor % pool.length]);
      rafId = requestAnimationFrame(tickAsteroids);
    } else if (activeGameId !== 'nebula_breaker' && rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }

    if (activeGameId === 'echo_volley' && volleyCanvasEl && pool.length > 0 && !volleyRafId) {
      volleyLastMs = 0;
      if (volleyOptions.length === 0) startVolleyRound();
      volleyRafId = requestAnimationFrame(tickVolley);
    } else if (activeGameId !== 'echo_volley' && volleyRafId) {
      cancelAnimationFrame(volleyRafId);
      volleyRafId = 0;
    }
  });

  onMount(async () => {
    await loadAll();
    starTimer = setInterval(() => {
      if (activeGameId !== 'starfall_relay' || gameOver || comets.length === 0) return;
      const speed = 2.0 + Math.min(2.8, wave * 0.16);
      comets = comets.map((c) => ({ ...c, y: c.y + speed }));
      if (comets[0].y >= 88) interceptStarfall('', false);
    }, 350);
    gantryTimer = setInterval(() => {
      if (activeGameId !== 'gantry_sorter' || gameOver || !currentCard) return;
      const step = 2.4 + Math.min(2.4, wave * 0.14);
      gantryProgress = Math.min(100, gantryProgress + step);
      if (gantryProgress >= 100) routeGantryLane(gantrySelectedLane);
    }, 220);
  });

  onDestroy(() => {
    if (rafId) cancelAnimationFrame(rafId);
    if (volleyRafId) cancelAnimationFrame(volleyRafId);
    if (starTimer) clearInterval(starTimer);
    if (gantryTimer) clearInterval(gantryTimer);
    if (activeAudio) { try { activeAudio.pause(); } catch (_) {} }
  });
</script>

<svelte:window onkeydown={handleKeydown} onkeyup={handleKeyup} />

<div class="arcade-wrap">
  {#if !activeGameId}
    <!-- BIG-THUMBNAIL STARLIGHT ARCADE LOBBY -->
    <div class="arcade-lobby-head">
      <div>
        <div class="kicker">Cross-Ecosystem Starlight Arcade · Garden &amp; Desktop</div>
        <h2 style="margin:0.1rem 0 0;">
          Choose a Cabinet{initialScope?.title ? ` · ${initialScope.title}` : ''}
        </h2>
        <p class="muted tiny" style="margin:0.2rem 0 0;">
          Walk up to these exact same 5 cabinets inside the <strong>Solarpunk Garden</strong> in Godot! Every hit logs to your FSRS memory log &amp; unlocks reward cabinets across every app.
        </p>
      </div>
      <div class="lobby-stats">
        <span class="pill">Reviews <strong>{catalog.totalReviews || 0}</strong></span>
        <span class="pill">Lessons <strong>{catalog.completedLessons || 0}</strong></span>
        {#if catalog.testingUnlockAll}
          <span class="badge test-badge">Playtest: All Unlocked</span>
        {/if}
      </div>
    </div>

    {#if loading}
      <div class="card muted">Warming up arcade cabinets…</div>
    {:else if pool.length === 0}
      <div class="card">
        <h3>Need at least 4 flashcards for the Arcade</h3>
        <p class="muted">
          Import an Anki <code>.apkg</code> / <code>.csv</code> deck (like <em>Ultimate Geography</em> or <em>Kaishi 1.5k</em>) or archive a course lesson with quizzes/captions to power all 5 cabinets!
        </p>
      </div>
    {:else}
      <div class="cabinet-grid">
        {#each catalog.games || [] as g (g.id)}
          {@const pct = g.unlockTarget > 0 ? Math.min(100, Math.round((g.unlockCurrent / g.unlockTarget) * 100)) : 100}
          <button
            type="button"
            class="card cabinet-card"
            style={`--cab-accent:${g.accentHex};`}
            onclick={() => startGame(g.id)}
          >
            <!-- Custom Hand-Coded Geometric Vector CRT Marquee Thumbnail (16:10) -->
            <div class="cab-thumb">
              <svg viewBox="0 0 240 150" aria-hidden="true">
                <defs>
                  <radialGradient id={`bg_${g.id}`} cx="50%" cy="48%" r="70%">
                    <stop offset="0%" stop-color={g.accentHex} stop-opacity="0.28" />
                    <stop offset="100%" stop-color="#070412" />
                  </radialGradient>
                </defs>
                <rect width="240" height="150" fill={`url(#bg_${g.id})`} />
                <g stroke={g.accentHex} stroke-opacity="0.14" stroke-width="1">
                  <line x1="0" y1="30" x2="240" y2="30" /><line x1="0" y1="60" x2="240" y2="60" />
                  <line x1="0" y1="90" x2="240" y2="90" /><line x1="0" y1="120" x2="240" y2="120" />
                  <line x1="48" y1="0" x2="48" y2="150" /><line x1="96" y1="0" x2="96" y2="150" />
                  <line x1="144" y1="0" x2="144" y2="150" /><line x1="192" y1="0" x2="192" y2="150" />
                </g>
                {#if g.id === 'nebula_breaker'}
                  <polygon points="48,38 72,26 88,42 78,66 50,62" fill="#181033" stroke="#9a86e0" stroke-width="2" />
                  <polygon points="168,36 196,32 206,54 184,70 162,56" fill="#181033" stroke="#17e8e2" stroke-width="2.4" />
                  <polygon points="56,102 84,96 92,122 62,128" fill="#181033" stroke="#9a86e0" stroke-width="2" />
                  <line x1="124" y1="78" x2="162" y2="54" stroke="#f42eb1" stroke-width="2.5" stroke-dasharray="6 5" />
                  <polygon points="128,68 112,88 120,84 128,94" fill="rgba(23,232,226,0.35)" stroke="#17e8e2" stroke-width="2.4" />
                {:else if g.id === 'starfall_relay'}
                  <line x1="120" y1="16" x2="120" y2="74" stroke="#f42eb1" stroke-width="3" stroke-opacity="0.45" />
                  <circle cx="120" cy="76" r="14" fill="rgba(244,46,177,0.35)" stroke="#f42eb1" stroke-width="2.4" />
                  <line x1="120" y1="124" x2="120" y2="92" stroke="#17e8e2" stroke-width="2.6" stroke-dasharray="4 3" />
                  <path d="M 16 126 Q 120 100 224 126" fill="none" stroke="#17e8e2" stroke-width="3.2" />
                  <circle cx="52" cy="40" r="3" fill="#ffd166" /><circle cx="188" cy="36" r="2.5" fill="#17e8e2" />
                {:else if g.id === 'gantry_sorter'}
                  <rect x="22" y="42" width="196" height="12" rx="6" fill="#202a38" stroke="#ffd166" stroke-width="1.6" />
                  <rect x="94" y="20" width="38" height="24" rx="4" fill="#ffd166" fill-opacity="0.32" stroke="#ffd166" stroke-width="2.2" />
                  <rect x="24" y="96" width="38" height="36" rx="5" fill="#181033" stroke="#9a86e0" stroke-width="1.8" />
                  <rect x="74" y="96" width="38" height="36" rx="5" fill="#181033" stroke="#ffd166" stroke-width="2.6" />
                  <rect x="126" y="96" width="38" height="36" rx="5" fill="#181033" stroke="#9a86e0" stroke-width="1.8" />
                  <rect x="176" y="96" width="38" height="36" rx="5" fill="#181033" stroke="#9a86e0" stroke-width="1.8" />
                  <line x1="113" y1="54" x2="93" y2="94" stroke="#ffd166" stroke-width="2.2" stroke-dasharray="5 4" />
                {:else if g.id === 'constellation_weaver'}
                  <line x1="56" y1="36" x2="184" y2="78" stroke="#b388ff" stroke-width="2.6" />
                  <line x1="56" y1="78" x2="184" y2="36" stroke="#17e8e2" stroke-width="2.4" />
                  <line x1="56" y1="118" x2="184" y2="118" stroke="#f42eb1" stroke-width="2" stroke-dasharray="5 4" />
                  <circle cx="56" cy="36" r="7" fill="#b388ff" /><circle cx="56" cy="78" r="7" fill="#17e8e2" /><circle cx="56" cy="118" r="7" fill="#f42eb1" />
                  <circle cx="184" cy="36" r="7" fill="#17e8e2" /><circle cx="184" cy="78" r="7" fill="#b388ff" /><circle cx="184" cy="118" r="7" fill="#f42eb1" />
                {:else}
                  <line x1="60" y1="10" x2="60" y2="140" stroke="#38e8b0" stroke-opacity="0.24" />
                  <line x1="120" y1="10" x2="120" y2="140" stroke="#38e8b0" stroke-opacity="0.24" />
                  <line x1="180" y1="10" x2="180" y2="140" stroke="#38e8b0" stroke-opacity="0.24" />
                  <circle cx="150" cy="54" r="12" fill="#17e8e2" stroke="#fff" stroke-width="2" />
                  <line x1="150" y1="68" x2="150" y2="112" stroke="#38e8b0" stroke-width="2" stroke-dasharray="4 4" />
                  <rect x="128" y="118" width="44" height="10" rx="5" fill="#38e8b0" />
                {/if}
              </svg>
              <span class="cab-icon">{g.icon}</span>
              <span class="cab-badge" class:starter={g.isStarter} class:earned={!g.isStarter && g.earnedByProgress}>
                {#if g.isStarter}Starter{:else if g.earnedByProgress}Earned{:else}Playtest{/if}
              </span>
            </div>

            <div class="cab-body">
              <div class="cab-genre">{g.genre}</div>
              <strong class="cab-title">{g.title}</strong>
              <p class="muted tiny cab-desc">{g.tagline}</p>

              {#if !g.isStarter}
                <div class="cab-unlock">
                  <div class="cab-unlock-row">
                    <span>{g.unlockLabel}</span>
                    <strong>{Math.min(g.unlockCurrent, g.unlockTarget)}/{g.unlockTarget}</strong>
                  </div>
                  <div class="cab-bar"><div class="cab-bar-fill" style={`width:${pct}%;background:${g.accentHex};`}></div></div>
                </div>
              {/if}

              <div class="cab-play">Play Cabinet →</div>
            </div>
          </button>
        {/each}
      </div>
    {/if}
  {:else}
    <!-- ACTIVE CABINET VIEW -->
    <div class="arcade-top">
      <div class="mode-switch">
        <button type="button" class="secondary small" onclick={returnToLobby}>← All Cabinets</button>
        <span class="active-cab-label">
          {activeGameMeta?.icon || '🕹️'} <strong>{activeGameMeta?.title || activeGameId}</strong>
        </span>
      </div>

      <div class="hud-pills">
        <span class="pill">Score <strong>{score}</strong></span>
        <span class="pill">Combo <strong>{combo}×</strong></span>
        <span class="pill">Shields <strong>{'◆'.repeat(shields)}{'◇'.repeat(Math.max(0, 3 - shields))}</strong></span>
        {#if onExit}
          <button type="button" class="secondary small" onclick={onExit}>Exit Arcade</button>
        {/if}
      </div>
    </div>

    {#if gameOver}
      <div class="card over-card">
        <div class="kicker">Run Complete</div>
        <h2>Score: {score}</h2>
        <p class="muted">Wave {wave} · Best Combo {bestCombo}× · Every hit logged to your FSRS log &amp; Learn Flame.</p>
        <div style="display:flex;gap:0.55rem;justify-content:center;">
          <button type="button" onclick={() => startGame(activeGameId)}>Play Again ⚡</button>
          <button type="button" class="secondary" onclick={returnToLobby}>Choose Another Cabinet</button>
        </div>
      </div>
    {:else if activeGameId === 'nebula_breaker'}
      <div class="card prompt-strip">
        <div>
          <div class="kicker">Shoot the matching asteroid</div>
          <strong class="prompt-big">{currentCard?.prompt || ''}</strong>
        </div>
        <div style="display:flex;align-items:center;gap:0.5rem;">
          <button type="button" class="secondary small" onclick={playCardAudio}>{playingAudio ? '🔊…' : '🔊'}</button>
          {#if statusHint}<span class="muted tiny">{statusHint}</span>{/if}
        </div>
      </div>
      <div class="canvas-frame card">
        <canvas bind:this={canvasEl} width="760" height="430" onpointermove={handleCanvasMove} onclick={handleCanvasClick}></canvas>
        <div class="controls-hint muted tiny">
          Aim with <strong>Mouse</strong> &amp; <strong>Click</strong> · or <strong>A/D</strong> + <strong>Space</strong> · quick-fire keys <strong>1–4</strong>
        </div>
      </div>
    {:else if activeGameId === 'starfall_relay'}
      <div class="card starfall-arena" class:beam-ok={starBeam === 'ok'} class:beam-err={starBeam === 'err'}>
        <div class="comet-sky">
          {#each comets as c (c.id)}
            <div class="comet" style={`top:${c.y}%;`}>
              <span>☄️</span>
              <strong>{c.text}</strong>
            </div>
          {/each}
          <div class="shield-dome">HEART LIBRARY SHIELD</div>
        </div>
        <form class="star-form" onsubmit={(e) => { e.preventDefault(); if (starInput.trim()) interceptStarfall(starInput.trim(), true); }}>
          <input type="text" bind:value={starInput} placeholder="Type the answer to fire the interceptor…" />
          <button type="submit" class="small" disabled={!starInput.trim()}>Fire</button>
        </form>
        <div class="pad-grid">
          {#each starOptions as opt, i}
            <button type="button" class="pad-btn" onclick={() => interceptStarfall(opt, false)}>
              <span class="pad-num">{i + 1}</span>
              <span>{opt}</span>
            </button>
          {/each}
        </div>
        {#if statusHint}<div class="muted tiny" style="text-align:center;margin-top:0.5rem;">{statusHint}</div>{/if}
      </div>
    {:else if activeGameId === 'gantry_sorter'}
      <div class="card gantry-arena" class:beam-ok={gantryFlash === 'ok'} class:beam-err={gantryFlash === 'err'}>
        <div class="kicker">Conveyor Active · Route the crate before it drops</div>
        <div class="conveyor-rail">
          <div class="crate" style={`left:${Math.min(84, Math.max(4, gantryProgress * 0.8))}%;`}>
            <span>📦</span>
            <strong>{currentCard?.prompt || ''}</strong>
          </div>
        </div>
        <div class="chute-grid">
          {#each gantryOptions as opt, i}
            <button
              type="button"
              class="chute-btn"
              class:selected={gantrySelectedLane === i}
              onclick={() => routeGantryLane(i)}
            >
              <span class="pad-num">{i + 1}</span>
              <span class="chute-label">{opt}</span>
            </button>
          {/each}
        </div>
        <div class="controls-hint muted tiny">
          Keys <strong>1–4</strong> to route immediately · or <strong>A/D</strong> + <strong>Space</strong> · {statusHint}
        </div>
      </div>
    {:else if activeGameId === 'constellation_weaver'}
      <div class="card weaver-arena">
        <div class="kicker" style="margin-bottom:0.55rem;">Weave matching stars · Select a left star (`1–4`), then its right match (`Q/W/E/R` or click)</div>
        <div class="weaver-board">
          <div class="weaver-col">
            {#each weaverLeftOrder as pIdx, li (weaverPairs[pIdx]?.id)}
              {@const pair = weaverPairs[pIdx]}
              {@const matched = Boolean(weaverMatchedIds[pair.id])}
              <button
                type="button"
                class="star-node"
                class:selected={weaverSelectedLeft === pIdx}
                class:matched
                disabled={matched}
                onclick={() => (weaverSelectedLeft = pIdx)}
              >
                <span class="pad-num">{li + 1}</span>
                <span>{pair.prompt}</span>
                <span class="star-dot">★</span>
              </button>
            {/each}
          </div>

          <svg class="weaver-svg" viewBox="0 0 120 100" preserveAspectRatio="none" aria-hidden="true">
            {#each weaverThreads as th (th.id)}
              <line x1="0" y1={th.y1} x2="120" y2={th.y2} stroke="#b388ff" stroke-width="2.5" />
            {/each}
          </svg>

          <div class="weaver-col">
            {#each weaverRightOrder as pIdx, ri (weaverPairs[pIdx]?.id)}
              {@const pair = weaverPairs[pIdx]}
              {@const matched = Boolean(weaverMatchedIds[pair.id])}
              {@const keyLabel = ['Q', 'W', 'E', 'R'][ri] || ''}
              <button
                type="button"
                class="star-node"
                class:matched
                class:err-flash={weaverErrorId === pair.id}
                disabled={matched}
                onclick={() => pickWeaverRight(pIdx)}
              >
                <span class="star-dot">★</span>
                <span>{pair.answer}</span>
                <span class="pad-num">{keyLabel}</span>
              </button>
            {/each}
          </div>
        </div>
        {#if statusHint}<div class="muted tiny" style="text-align:center;margin-top:0.55rem;">{statusHint}</div>{/if}
      </div>
    {:else if activeGameId === 'echo_volley'}
      <div class="canvas-frame card">
        <canvas bind:this={volleyCanvasEl} width="760" height="380" onpointermove={handleVolleyMove} onclick={handleVolleyMove}></canvas>
        <div class="controls-hint muted tiny">
          Move your paddle with <strong>Mouse</strong>, <strong>A/D</strong> / <strong>←/→</strong>, or lane keys <strong>1–4</strong> · {statusHint}
        </div>
      </div>
    {/if}
  {/if}
</div>

<style>
  .arcade-wrap { max-width: 1280px; margin: 0 auto; display: flex; flex-direction: column; gap: 0.85rem; }
  .arcade-lobby-head { display: flex; justify-content: space-between; align-items: flex-end; gap: 1rem; flex-wrap: wrap; }
  .lobby-stats { display: flex; align-items: center; gap: 0.45rem; flex-wrap: wrap; }
  .test-badge { border-color: rgba(255, 209, 102, 0.55); color: #ffd166; background: rgba(255, 209, 102, 0.12); }

  /* Responsive Big-Thumbnail Arcade Grid: 5 wide desktop · 4 medium · 2 tablet · 1 mobile */
  .cabinet-grid { display: grid; gap: 0.9rem; grid-template-columns: repeat(5, minmax(0, 1fr)); }
  @media (max-width: 1179px) { .cabinet-grid { grid-template-columns: repeat(4, minmax(0, 1fr)); } }
  @media (max-width: 899px) { .cabinet-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); } }
  @media (max-width: 559px) { .cabinet-grid { grid-template-columns: 1fr; } }

  .cabinet-card {
    padding: 0;
    margin-bottom: 0;
    overflow: hidden;
    text-align: left;
    display: flex;
    flex-direction: column;
    background: var(--card);
    color: var(--text);
    border: 1px solid var(--border);
    box-shadow: var(--shadow-card);
    border-radius: 14px;
    transition: transform 0.16s ease, border-color 0.16s ease, box-shadow 0.16s ease;
  }
  .cabinet-card:hover { transform: translateY(-3px); border-color: var(--cab-accent, var(--cyan)); box-shadow: 0 10px 26px rgba(0, 0, 0, 0.42); }
  .cab-thumb { position: relative; aspect-ratio: 16 / 10; width: 100%; background: #070412; border-bottom: 2px solid var(--cab-accent, var(--cyan)); overflow: hidden; }
  .cab-thumb svg { width: 100%; height: 100%; display: block; }
  .cab-icon { position: absolute; left: 0.55rem; bottom: 0.45rem; font-size: 1.25rem; filter: drop-shadow(0 2px 6px rgba(0,0,0,0.8)); }
  .cab-badge { position: absolute; right: 0.55rem; top: 0.55rem; font-size: 0.68rem; font-weight: 800; text-transform: uppercase; letter-spacing: 0.05em; padding: 0.18rem 0.5rem; border-radius: 999px; background: rgba(255, 209, 102, 0.2); border: 1px solid rgba(255, 209, 102, 0.6); color: #ffd166; }
  .cab-badge.starter { background: rgba(23, 232, 226, 0.18); border-color: rgba(23, 232, 226, 0.6); color: #9beee9; }
  .cab-badge.earned { background: rgba(56, 232, 176, 0.2); border-color: rgba(56, 232, 176, 0.6); color: #8af7d0; }
  .cab-body { padding: 0.85rem; display: flex; flex-direction: column; gap: 0.28rem; flex: 1; }
  .cab-genre { font-size: 0.68rem; font-weight: 800; letter-spacing: 0.06em; text-transform: uppercase; color: var(--cab-accent, var(--cyan)); }
  .cab-title { font-size: 1.02rem; }
  .cab-desc { margin: 0.08rem 0 0.45rem; line-height: 1.38; flex: 1; }
  .cab-unlock { margin-bottom: 0.5rem; }
  .cab-unlock-row { display: flex; justify-content: space-between; font-size: 0.7rem; color: var(--muted); margin-bottom: 0.2rem; }
  .cab-bar { height: 5px; border-radius: 999px; background: rgba(154,134,224,0.2); overflow: hidden; }
  .cab-bar-fill { height: 100%; border-radius: 999px; }
  .cab-play { font-size: 0.8rem; font-weight: 700; color: var(--cab-accent, var(--cyan)); }

  .arcade-top { display: flex; justify-content: space-between; align-items: center; gap: 0.75rem; flex-wrap: wrap; max-width: 860px; margin: 0 auto; width: 100%; }
  .mode-switch { display: inline-flex; align-items: center; gap: 0.55rem; }
  .active-cab-label { font-size: 0.96rem; }
  .hud-pills { display: flex; align-items: center; gap: 0.45rem; flex-wrap: wrap; }
  .pill { font-size: 0.8rem; padding: 0.2rem 0.6rem; border-radius: 999px; background: var(--card); border: 1px solid var(--border); }
  .prompt-strip, .canvas-frame, .starfall-arena, .gantry-arena, .weaver-arena, .over-card { max-width: 860px; margin: 0 auto; width: 100%; }
  .prompt-strip { display: flex; justify-content: space-between; align-items: center; gap: 0.75rem; flex-wrap: wrap; border-color: var(--border-glow); padding: 0.85rem 1.1rem; }
  .kicker { font-size: 0.72rem; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; color: var(--cyan); }
  .prompt-big { font-size: 1.25rem; }
  .canvas-frame { padding: 0.6rem; }
  canvas { width: 100%; height: auto; display: block; border-radius: 10px; cursor: crosshair; background: #070412; }
  .controls-hint { text-align: center; margin-top: 0.45rem; }
  .over-card { text-align: center; padding: 2rem; }

  .starfall-arena, .gantry-arena, .weaver-arena { padding: 1rem; border-color: var(--border-glow); }
  .beam-ok { border-color: var(--ok) !important; }
  .beam-err { border-color: var(--err) !important; }
  .comet-sky { position: relative; height: 240px; border-radius: 11px; background: radial-gradient(ellipse at bottom, rgba(23,232,226,0.12), #070412 68%); border: 1px solid var(--border); overflow: hidden; margin-bottom: 0.75rem; }
  .comet { position: absolute; left: 50%; transform: translateX(-50%); display: inline-flex; align-items: center; gap: 0.45rem; padding: 0.45rem 0.9rem; border-radius: 999px; background: rgba(244, 46, 177, 0.2); border: 1px solid #f42eb1; white-space: nowrap; transition: top 0.34s linear; }
  .shield-dome { position: absolute; left: 0; right: 0; bottom: 0; text-align: center; padding: 0.4rem; font-size: 0.72rem; font-weight: 800; letter-spacing: 0.1em; color: var(--cyan); border-top: 2px solid var(--cyan); background: rgba(23, 232, 226, 0.1); }
  .star-form { display: flex; gap: 0.5rem; margin-bottom: 0.7rem; }
  .star-form input { flex: 1; padding: 0.6rem 0.8rem; border-radius: 8px; border: 1px solid var(--border); background: var(--bg); color: var(--text); }
  .pad-grid, .chute-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(175px, 1fr)); gap: 0.55rem; }
  .pad-btn, .chute-btn { display: flex; align-items: center; gap: 0.55rem; text-align: left; background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.78rem 0.85rem; border-radius: 10px; }
  .pad-btn:hover, .chute-btn:hover, .chute-btn.selected { border-color: #ffd166; }
  .chute-btn.selected { background: rgba(255, 209, 102, 0.12); }
  .chute-label { font-weight: 600; }
  .conveyor-rail { position: relative; height: 92px; margin: 0.8rem 0 1rem; border-radius: 12px; background: repeating-linear-gradient(90deg, rgba(255,209,102,0.08) 0 22px, rgba(7,4,18,0.85) 22px 44px); border: 2px solid rgba(255, 209, 102, 0.35); overflow: hidden; }
  .crate { position: absolute; top: 50%; transform: translateY(-50%); display: inline-flex; align-items: center; gap: 0.45rem; padding: 0.5rem 0.9rem; border-radius: 9px; background: #1c1532; border: 2px solid #ffd166; white-space: nowrap; transition: left 0.2s linear; }

  .weaver-board { display: grid; grid-template-columns: minmax(0, 1fr) 110px minmax(0, 1fr); align-items: stretch; gap: 0; }
  .weaver-col { display: flex; flex-direction: column; gap: 0.55rem; }
  .weaver-svg { width: 100%; height: 100%; min-height: 210px; }
  .star-node { display: flex; align-items: center; justify-content: space-between; gap: 0.45rem; background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.72rem 0.8rem; border-radius: 10px; font-size: 0.86rem; }
  .star-node.selected { border-color: #b388ff; background: rgba(179, 136, 255, 0.16); }
  .star-node.matched { border-color: var(--ok); background: rgba(56, 232, 176, 0.14); opacity: 0.72; }
  .star-node.err-flash { border-color: var(--err); }
  .star-dot { color: #b388ff; font-size: 0.9rem; }
  .pad-num { width: 22px; height: 22px; border-radius: 5px; display: grid; place-items: center; background: var(--hover); font-size: 0.76rem; color: var(--muted); flex-shrink: 0; }
  .tiny { font-size: 0.76rem; }
</style>
