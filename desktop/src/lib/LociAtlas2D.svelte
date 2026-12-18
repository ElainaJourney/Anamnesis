<script>
  /**
   * LociAtlas2D.svelte — Interactive 2D Cartography Atlas of The World of Loci.
   *
   * Mirrors the exact open Universal Decimal Classification (UDC) radial compass
   * headings from `core/src/classification.rs` and `loci-godot/` so 3D Loci feels
   * like zooming directly into the 2D Library of Loci!
   *
   * Visual contract (strictly NO fog):
   *   - Deep cosmic nebula starfield backdrop.
   *   - Central Heart Library of Loci rotunda showing live streak & mastered count.
   *   - Unexplored stepping-stones slowly fade into existence & descend gently
   *     out of the cosmic nebula as you master the preceding lessons.
   */

  let {
    courses = [],
    filteredCourses = [],
    udcWings = [],
    activeWingCode = '',
    streak = { currentStreak: 0, completedLessonsCount: 0, completedLessonsByCourse: {} },
    lastOpened = null,
    onSelectWing = () => {},
    onOpenCourse = () => {},
    onChangeUdc = () => {}
  } = $props();

  const ACTIVE_WINGS = ['0', '1', '2', '3', '5', '6', '7', '8', '9'];
  const STARS = [
    { x: -410, y: -250, r: 1.6, o: 0.65 },
    { x: -330, y: 210, r: 1.2, o: 0.5 },
    { x: -245, y: -310, r: 1.9, o: 0.75 },
    { x: -165, y: 280, r: 1.3, o: 0.55 },
    { x: 185, y: -290, r: 1.8, o: 0.7 },
    { x: 295, y: -195, r: 1.2, o: 0.5 },
    { x: 380, y: 245, r: 1.7, o: 0.68 },
    { x: 240, y: 295, r: 1.4, o: 0.55 },
    { x: -440, y: 40, r: 1.5, o: 0.6 },
    { x: 430, y: -55, r: 1.5, o: 0.62 },
    { x: -90, y: -335, r: 1.3, o: 0.5 },
    { x: 105, y: 330, r: 1.3, o: 0.52 }
  ];

  let zoom = $state(1.0);
  let pan = $state({ x: 0, y: 0 });
  let dragging = $state(false);
  let dragStart = { x: 0, y: 0 };
  let panStart = { x: 0, y: 0 };
  let selectedCourseId = $state('');

  /** Exact match of `core/src/classification.rs::udc_branch_heading_deg`. */
  function udcBranchHeadingDeg(rawCode) {
    const clean = String(rawCode || '0').trim();
    let wingIdx = ACTIVE_WINGS.findIndex((w) => clean.startsWith(w));
    if (wingIdx < 0) wingIdx = 0;
    const sectorStart = wingIdx * 40.0;

    let subFraction = 0.5;
    const digits = clean
      .slice(1)
      .split('')
      .filter((ch) => ch >= '0' && ch <= '9')
      .slice(0, 6)
      .map((ch) => Number(ch));
    if (digits.length > 0) {
      let acc = 0.0;
      let weight = 0.1;
      for (const d of digits) {
        acc += d * weight;
        weight *= 0.1;
      }
      subFraction = Math.max(0.0, Math.min(0.999999, acc));
    }
    return sectorStart + 4.0 + subFraction * 32.0;
  }

  function degToRad(deg) {
    return ((deg - 90) * Math.PI) / 180;
  }

  function hexPoints(cx, cy, radius) {
    const pts = [];
    for (let i = 0; i < 6; i++) {
      const a = (Math.PI / 3) * i - Math.PI / 6;
      pts.push(`${(cx + Math.cos(a) * radius).toFixed(1)},${(cy + Math.sin(a) * radius).toFixed(1)}`);
    }
    return pts.join(' ');
  }

  function courseDoneCount(c) {
    const raw = (streak.completedLessonsByCourse && streak.completedLessonsByCourse[c.id]) || 0;
    return Math.min(c.lessonsCount || 0, raw);
  }

  function truncateTitle(str, maxLen = 22) {
    const s = String(str || '').trim();
    return s.length > maxLen ? s.slice(0, maxLen - 1) + '…' : s;
  }

  // Wing metadata anchored around the outer compass rim
  const wingNodes = $derived.by(() => {
    return udcWings.map((w) => {
      const baseDeg = udcBranchHeadingDeg(w.code);
      const rad = degToRad(baseDeg);
      const count = courses.filter(
        (c) => c.classification && String(c.classification.code || '').startsWith(w.code)
      ).length;
      return {
        ...w,
        headingDeg: baseDeg,
        rad,
        count,
        rimX: Math.cos(rad) * 328,
        rimY: Math.sin(rad) * 328,
        rayX: Math.cos(rad) * 290,
        rayY: Math.sin(rad) * 290
      };
    });
  });

  // Map every filtered course onto its exact UDC radial bearing with smart ring/angle staggering
  const courseNodes = $derived.by(() => {
    const byWing = new Map();
    for (const c of filteredCourses) {
      const code = (c.classification && c.classification.code) || '0';
      const key = ACTIVE_WINGS.find((w) => code.startsWith(w)) || '0';
      if (!byWing.has(key)) byWing.set(key, []);
      byWing.get(key).push(c);
    }

    const out = [];
    for (const list of byWing.values()) {
      list.forEach((c, idx) => {
        const code = (c.classification && c.classification.code) || '0';
        const baseDeg = udcBranchHeadingDeg(code);
        // One course per radial band, stepping straight outward along the wing's bearing.
        // Pure radial spacing avoids the same-wing hex overlaps caused by angular staggering,
        // while the fixed 40° separation between wings keeps neighboring branches clear.
        const radius = 152 + idx * 76;
        const deg = baseDeg;
        const rad = degToRad(deg);
        const cx = Math.cos(rad) * radius;
        const cy = Math.sin(rad) * radius;

        const done = courseDoneCount(c);
        const total = c.lessonsCount || 0;
        const pct = total > 0 ? Math.round((done / total) * 100) : 0;

        // 6 outward frontier stepping-stones (showing mastery vs nebula materialization)
        const stepCount = 6;
        const completedSteps = total > 0 ? Math.round((pct / 100) * stepCount) : 0;
        const frontierSteps = [];
        for (let i = 0; i < stepCount; i++) {
          const stepDist = radius + 44 + i * 24;
          frontierSteps.push({
            index: i,
            x: Math.cos(rad) * stepDist,
            y: Math.sin(rad) * stepDist,
            state:
              i < completedSteps
                ? 'mastered'
                : i === completedSteps && pct < 100
                  ? 'materializing'
                  : 'nebula'
          });
        }

        out.push({
          course: c,
          code,
          headingDeg: Math.round(baseDeg),
          cx,
          cy,
          rad,
          done,
          total,
          pct,
          ringCircumference: 2 * Math.PI * 33,
          frontierSteps
        });
      });
    }
    return out;
  });

  // Keep inspector focused on `lastOpened` or the first visible course (one effortless default!)
  $effect(() => {
    const visibleIds = new Set(filteredCourses.map((c) => c.id));
    if (selectedCourseId && visibleIds.has(selectedCourseId)) return;
    if (lastOpened && visibleIds.has(lastOpened.courseId)) {
      selectedCourseId = lastOpened.courseId;
    } else if (filteredCourses.length > 0) {
      selectedCourseId = filteredCourses[0].id;
    } else {
      selectedCourseId = '';
    }
  });

  const selectedNode = $derived(
    courseNodes.find((n) => n.course.id === selectedCourseId) || courseNodes[0] || null
  );

  const viewBoxStr = $derived.by(() => {
    const baseW = 920 / zoom;
    const baseH = 660 / zoom;
    const vx = -baseW / 2 - pan.x;
    const vy = -baseH / 2 - pan.y;
    return `${vx.toFixed(1)} ${vy.toFixed(1)} ${baseW.toFixed(1)} ${baseH.toFixed(1)}`;
  });

  function handlePointerDown(e) {
    if (e.target && e.target.closest && e.target.closest('[data-atlas-interactive]')) {
      return;
    }
    dragging = true;
    dragStart = { x: e.clientX, y: e.clientY };
    panStart = { ...pan };
  }

  function handlePointerMove(e) {
    if (!dragging) return;
    const dx = (e.clientX - dragStart.x) / zoom;
    const dy = (e.clientY - dragStart.y) / zoom;
    pan = { x: panStart.x + dx, y: panStart.y + dy };
  }

  function handlePointerUp() {
    dragging = false;
  }

  function adjustZoom(delta) {
    zoom = Math.max(0.5, Math.min(2.2, Number((zoom + delta).toFixed(2))));
  }

  function resetView() {
    zoom = 1.0;
    pan = { x: 0, y: 0 };
  }
</script>

<div class="atlas-shell">
  <div class="atlas-stage card">
    <div class="atlas-toolbar">
      <div class="atlas-legend">
        <span class="legend-dot solid"></span><span>Mastered Territory</span>
        <span class="legend-dot descending"></span><span>Materializing from Nebula</span>
        <span class="legend-dot cosmic"></span><span>Unexplored Cosmos</span>
      </div>
      <div class="atlas-zoom-controls">
        <button type="button" class="secondary small" onclick={() => adjustZoom(-0.2)}>−</button>
        <span class="muted zoom-readout">{Math.round(zoom * 100)}%</span>
        <button type="button" class="secondary small" onclick={() => adjustZoom(0.2)}>+</button>
        <button type="button" class="secondary small" onclick={resetView}>Reset Map</button>
      </div>
    </div>

    <svg
      class="atlas-svg"
      class:is-dragging={dragging}
      viewBox={viewBoxStr}
      role="application"
      aria-label="2D Cartography Atlas of The World of Loci"
      onpointerdown={handlePointerDown}
      onpointermove={handlePointerMove}
      onpointerup={handlePointerUp}
      onpointerleave={handlePointerUp}
    >
      <defs>
        <radialGradient id="loci-nebula-bg" cx="50%" cy="48%" r="65%">
          <stop offset="0%" stop-color="#27144d" />
          <stop offset="48%" stop-color="#140b2e" />
          <stop offset="100%" stop-color="#070412" />
        </radialGradient>
        <radialGradient id="loci-core-glow" cx="50%" cy="50%" r="50%">
          <stop offset="0%" stop-color="#17e8e2" stop-opacity="0.48" />
          <stop offset="60%" stop-color="#f42eb1" stop-opacity="0.16" />
          <stop offset="100%" stop-color="#17e8e2" stop-opacity="0" />
        </radialGradient>
      </defs>

      <!-- Cosmic Nebula Sky Backdrop -->
      <rect x="-1200" y="-900" width="2400" height="1800" fill="url(#loci-nebula-bg)" />
      <circle cx="0" cy="0" r="240" fill="url(#loci-core-glow)" />

      {#each STARS as st}
        <circle cx={st.x} cy={st.y} r={st.r} fill="#e9d8ff" opacity={st.o} />
      {/each}

      <!-- Concentric Cartography Rings (matching Loci terrain distance bands) -->
      {#each [110, 185, 260, 328] as ringR, idx}
        <circle
          cx="0"
          cy="0"
          r={ringR}
          fill="none"
          stroke={idx === 3 ? '#f42eb1' : '#8b6fd6'}
          stroke-opacity={idx === 3 ? '0.24' : '0.18'}
          stroke-width="1"
          stroke-dasharray={idx === 3 ? '4 6' : '2 5'}
        />
      {/each}

      <!-- 9 Open UDC Compass Trails & Clickable Rim Labels -->
      {#each wingNodes as w (w.code)}
        {@const active = w.count > 0}
        {@const selectedWing = activeWingCode === w.code}
        <line
          x1="0"
          y1="0"
          x2={w.rayX}
          y2={w.rayY}
          stroke={selectedWing ? '#f42eb1' : active ? '#17e8e2' : '#7b64b8'}
          stroke-opacity={selectedWing ? '0.85' : active ? '0.45' : '0.22'}
          stroke-width={selectedWing ? '2.2' : active ? '1.5' : '1'}
          stroke-dasharray={active ? 'none' : '4 6'}
        />
        <g
          data-atlas-interactive="true"
          class="atlas-clickable"
          role="button"
          tabindex="0"
          aria-label={`Filter UDC Wing ${w.code}: ${w.label}`}
          onclick={() => onSelectWing(activeWingCode === w.code ? '' : w.code)}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              onSelectWing(activeWingCode === w.code ? '' : w.code);
            }
          }}
        >
          <rect
            x={w.rimX - 58}
            y={w.rimY - 12}
            width="116"
            height="24"
            rx="12"
            fill={selectedWing ? '#2c154a' : '#130b2b'}
            fill-opacity={active ? '0.92' : '0.68'}
            stroke={selectedWing ? '#f42eb1' : active ? '#17e8e2' : '#65519c'}
            stroke-opacity={active || selectedWing ? '0.9' : '0.45'}
            stroke-width="1.2"
          />
          <text
            x={w.rimX}
            y={w.rimY + 3.5}
            text-anchor="middle"
            font-size="10.5"
            font-weight={active ? '700' : '500'}
            fill={active || selectedWing ? '#f4f0ff' : '#9f8ec9'}
          >
            {w.code} · {truncateTitle(w.label.split(',')[0], 13)}
          </text>
        </g>
      {/each}

      <!-- Central Heart Library of Loci -->
      <g
        data-atlas-interactive="true"
        class="atlas-clickable"
        role="button"
        tabindex="0"
        aria-label="Heart Library of Loci — Show All Wings"
        onclick={() => onSelectWing('')}
        onkeydown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onSelectWing('');
          }
        }}
      >
        <polygon
          points={hexPoints(0, 0, 48)}
          fill="#202a38"
          stroke="#17e8e2"
          stroke-width="2.2"
        />
        <polygon
          points={hexPoints(0, 0, 39)}
          fill="none"
          stroke="#f5efe6"
          stroke-opacity="0.7"
          stroke-width="1.3"
        />
        <text x="0" y="-8" text-anchor="middle" font-size="11" font-weight="800" fill="#17e8e2">
          HEART LIBRARY
        </text>
        <text x="0" y="7" text-anchor="middle" font-size="10" fill="#f5efe6">
          🔥 {streak.currentStreak || 0}d streak
        </text>
        <text x="0" y="21" text-anchor="middle" font-size="9.5" fill="#d3c5ff">
          {streak.completedLessonsCount || 0} mastered
        </text>
      </g>

      <!-- Course Hex Territories + Materializing Frontier Stepping-Stones -->
      {#each courseNodes as node (node.course.id)}
        {@const isSelected = selectedNode && selectedNode.course.id === node.course.id}
        {@const dashOffset = node.ringCircumference * (1 - node.pct / 100)}

        <!-- Connector bridge from Heart Library outward -->
        <line
          x1="0"
          y1="0"
          x2={node.cx}
          y2={node.cy}
          stroke={isSelected ? '#f42eb1' : '#17e8e2'}
          stroke-opacity={isSelected ? '0.85' : '0.42'}
          stroke-width={isSelected ? '2.4' : '1.4'}
        />

        <!-- Frontier stepping stones descending/fading from the cosmic nebula -->
        {#each node.frontierSteps as step}
          {#if step.state === 'mastered'}
            <polygon
              points={hexPoints(step.x, step.y, 9)}
              fill="#17e8e2"
              fill-opacity="0.28"
              stroke="#17e8e2"
              stroke-width="1.2"
            />
          {:else if step.state === 'materializing'}
            <g class="frontier-descending">
              <polygon
                points={hexPoints(step.x, step.y, 9)}
                fill="#f42eb1"
                fill-opacity="0.22"
                stroke="#f42eb1"
                stroke-width="1.3"
              />
            </g>
          {:else}
            <polygon
              points={hexPoints(step.x, step.y, 8)}
              fill="none"
              stroke="#9a86e0"
              stroke-opacity="0.28"
              stroke-width="1"
              stroke-dasharray="2 3"
            />
          {/if}
        {/each}

        <!-- Main Course Hex Territory -->
        <g
          data-atlas-interactive="true"
          class="atlas-clickable"
          role="button"
          tabindex="0"
          aria-label={`${node.course.title}, UDC ${node.code}, ${node.pct}% mastered`}
          onclick={() => (selectedCourseId = node.course.id)}
          ondblclick={() => onOpenCourse(node.course.id)}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              if (selectedCourseId === node.course.id) {
                onOpenCourse(node.course.id);
              } else {
                selectedCourseId = node.course.id;
              }
            }
          }}
        >
          {#if isSelected}
            <polygon
              points={hexPoints(node.cx, node.cy, 38)}
              fill="none"
              stroke="#f42eb1"
              stroke-opacity="0.85"
              stroke-width="2"
            />
          {/if}
          <polygon
            points={hexPoints(node.cx, node.cy, 31)}
            fill="#181033"
            stroke={node.pct >= 100 ? '#17e8e2' : '#7b64b8'}
            stroke-width="1.8"
          />
          <circle
            cx={node.cx}
            cy={node.cy}
            r="33"
            fill="none"
            stroke={node.pct > 0 ? '#17e8e2' : 'transparent'}
            stroke-width="2.5"
            stroke-dasharray={node.ringCircumference}
            stroke-dashoffset={dashOffset}
            transform={`rotate(-90 ${node.cx} ${node.cy})`}
          />
          <text
            x={node.cx}
            y={node.cy - 2}
            text-anchor="middle"
            font-size="11.5"
            font-weight="800"
            fill="#f5efe6"
          >
            {node.pct}%
          </text>
          <text
            x={node.cx}
            y={node.cy + 11}
            text-anchor="middle"
            font-size="8.5"
            fill="#17e8e2"
          >
            UDC {truncateTitle(node.code, 10)}
          </text>
          <rect
            x={node.cx - 66}
            y={node.cy + 36}
            width="132"
            height="19"
            rx="6"
            fill="#0d071d"
            fill-opacity="0.86"
            stroke={isSelected ? '#f42eb1' : '#3a2b66'}
            stroke-width="1"
          />
          <text
            x={node.cx}
            y={node.cy + 48.5}
            text-anchor="middle"
            font-size="10"
            font-weight="650"
            fill="#f4f0ff"
          >
            {truncateTitle(node.course.title, 20)}
          </text>
        </g>
      {/each}
    </svg>
  </div>

  <!-- Selected Territory Inspector (Ruthless Default Action + Clean Escape Hatch) -->
  {#if selectedNode}
    {@const c = selectedNode.course}
    {@const isLastOpened = lastOpened && lastOpened.courseId === c.id}
    <div class="card inspector-card">
      <div class="inspector-main">
        <div>
          <div class="inspector-kicker">
            UDC {selectedNode.code} · Compass Bearing {selectedNode.headingDeg}°
          </div>
          <h3>{c.title}</h3>
          <p class="muted" style="margin: 0.2rem 0 0.5rem;">
            {selectedNode.done}/{selectedNode.total} lessons mapped ({selectedNode.pct}%) ·
            {selectedNode.pct >= 100
              ? 'Full territory materialized!'
              : 'Next frontier tiles descend out of the nebula as you master lessons.'}
          </p>
          <div class="progress-wrap" style="max-width: 360px;">
            <div class="progress-bar">
              <div class="progress-fill" style={`width:${selectedNode.pct}%`}></div>
            </div>
          </div>
        </div>

        <div class="inspector-actions">
          {#if isLastOpened}
            <button
              type="button"
              onclick={() => onOpenCourse(c.id, lastOpened.moduleId, lastOpened.lessonId)}
            >
              Continue Lesson →
            </button>
          {:else}
            <button type="button" onclick={() => onOpenCourse(c.id)}>
              Enter Territory →
            </button>
          {/if}
          <button
            type="button"
            class="secondary small"
            onclick={(e) => onChangeUdc(c, e)}
          >
            {c.classification ? 'Change UDC Bearing…' : '+ Assign UDC…'}
          </button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .atlas-shell {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .atlas-stage {
    padding: 0.85rem;
    overflow: hidden;
  }

  .atlas-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.65rem;
    margin-bottom: 0.65rem;
  }

  .atlas-legend {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.65rem;
    font-size: 0.8rem;
    color: var(--muted);
  }

  .legend-dot {
    width: 10px;
    height: 10px;
    border-radius: 3px;
    display: inline-block;
  }

  .legend-dot.solid {
    background: #17e8e2;
  }

  .legend-dot.descending {
    background: #f42eb1;
    box-shadow: 0 0 8px rgba(244, 46, 177, 0.75);
  }

  .legend-dot.cosmic {
    border: 1px dashed #9a86e0;
  }

  .atlas-zoom-controls {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }

  .zoom-readout {
    font-size: 0.8rem;
    min-width: 42px;
    text-align: center;
  }

  .atlas-svg {
    width: 100%;
    height: 490px;
    border-radius: 12px;
    border: 1px solid var(--border);
    cursor: grab;
    user-select: none;
    display: block;
    background: #070412;
  }

  .atlas-svg.is-dragging {
    cursor: grabbing;
  }

  .atlas-clickable {
    cursor: pointer;
    outline: none;
  }

  .atlas-clickable:focus-visible polygon,
  .atlas-clickable:focus-visible rect {
    stroke: #f42eb1;
    stroke-width: 2.5;
  }

  .frontier-descending {
    animation: loci-descend 2.8s ease-in-out infinite;
  }

  @keyframes loci-descend {
    0% {
      transform: translateY(-5px);
      opacity: 0.38;
    }
    50% {
      transform: translateY(0px);
      opacity: 0.95;
    }
    100% {
      transform: translateY(-5px);
      opacity: 0.38;
    }
  }

  .inspector-card {
    border-color: var(--border-glow);
  }

  .inspector-main {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
  }

  .inspector-kicker {
    font-size: 0.76rem;
    font-weight: 700;
    letter-spacing: 0.06em;
    color: var(--accent);
    text-transform: uppercase;
    margin-bottom: 0.15rem;
  }

  .inspector-main h3 {
    margin: 0;
  }

  .inspector-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    align-items: center;
  }

  .progress-wrap {
    display: flex;
    align-items: center;
    gap: 0.55rem;
  }

  .progress-bar {
    flex: 1;
    height: 7px;
    border-radius: 999px;
    background: rgba(154, 134, 224, 0.18);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    border-radius: 999px;
    background: linear-gradient(90deg, #17e8e2, #f42eb1);
  }
</style>
