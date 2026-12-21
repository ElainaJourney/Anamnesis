<script>
  /**
   * LociAtlas2D.svelte — Exact Top-Down Map of the 3D Godot Hex Honeycomb World.
   *
   * Every coordinate, hexagon, garden tile, UDC Wing archway, Starlight Arcade pavilion,
   * and `lessonsAway` nebula materialization state matches `loci-godot/scripts/heart_library.gd` 1:1!
   *
   *   - **Exact Hex Geometry**: Pointy-top hexagons (`rotation.y = 0`, `R = 62 m`) locked onto the
   *     shared axial `(hexQ, hexR)` grid — zero overlapping tiles at ANY zoom level!
   *   - **Strict UDC Wedges**: German (`811.112.2`) stays strictly inside Wing 8's WNW wedge;
   *     early stages offer 1–2 foundational choices and fan organically outward (1 → 2 → 3 → 4+).
   *   - **1–2 Lessons Away Materialization (Zero Fog)**: Future syllabus hexes fade into view out
   *     of the cosmic nebula as you approach them (`1.0` solid, `0.75` 1 away, `0.45` 2 away,
   *     `0.18` 3 away, `0.0` unrevealed). Toggle `👁 Horizon` to peek ahead anytime.
   *   - **Constant Screen-Size Typography (`12px`)**: Text never shrinks or blurs when zooming;
   *     zooming in reveals fuller titles, badges & mastery bars inside each hex.
   */
  import { onMount } from 'svelte';
  import {
    cancelCourseDownload,
    getComplementaryCourseSuggestions,
    getConceptCartographyMap,
    getCourseDownloadProgress,
    installCurriculumOutline,
    installOpenCatalogDeck
  } from './api.js';

  let {
    courses = [],
    udcWings = [],
    activeWingCode = '',
    streak = { currentStreak: 0, completedLessonsCount: 0 },
    onSelectWing = () => {},
    onOpenCourse = () => {},
    onStartExpedition = null,
    onStartArcade = null,
    onExploreNewSubject = null,
    onBrowseCourses = null,
    onCourseShelved = null,
    onOpenPlacement = null
  } = $props();

  const HEX_RADIUS_M = 62.0;
  const BASE_HEX_PX = 54.0;
  const ARCADE_WORLD_X = 14.5;
  const ARCADE_WORLD_Z = -38.9;
  const FALLBACK_GARDEN = [
    { q: 0, r: 0, worldX: -53.694, worldZ: -31.0 },
    { q: 1, r: 0, worldX: 53.694, worldZ: -31.0 },
    { q: 0, r: 1, worldX: 0.0, worldZ: 62.0 }
  ];
  const DISTRICT_FILLS = {
    starlight_meadow: '#16352c',
    alpine_terrace: '#1d3632',
    luminous_hollow: '#132838',
    skybridge_pass: '#1c2b40',
    prism_promenade: '#1f1738',
    canopy_arcology: '#152c36'
  };
  const STARS = [
    { x: -480, y: -270, r: 1.6, o: 0.65 },
    { x: -370, y: 230, r: 1.2, o: 0.5 },
    { x: -245, y: -360, r: 1.9, o: 0.75 },
    { x: -165, y: 310, r: 1.3, o: 0.55 },
    { x: 185, y: -330, r: 1.8, o: 0.7 },
    { x: 345, y: -215, r: 1.2, o: 0.5 },
    { x: 430, y: 265, r: 1.7, o: 0.68 },
    { x: 240, y: 345, r: 1.4, o: 0.55 },
    { x: -510, y: 40, r: 1.5, o: 0.6 },
    { x: 495, y: -55, r: 1.5, o: 0.62 }
  ];

  const DRAG_THRESHOLD_PX = 5;
  let stageW = $state(820);
  let stageH = $state(550);
  let svgEl = $state(null);
  let libraryHovered = $state(false);
  let zoom = $state(1.0);
  let pan = $state({ x: 0, y: 0 });
  let dragging = $state(false);
  let pointerDown = false;
  let activePointerId = null;
  let suppressClick = false;
  let suppressClickTimer = null;
  let dragStart = { x: 0, y: 0 };
  let panStart = { x: 0, y: 0 };
  let selectedNodeId = $state('');
  let selectedNodeSuggestions = $state([]);
  let hoveredNodeId = $state('');
  let showAllWings = $state(false);
  let peekHorizon = $state(false);
  let hasAutoFittedKey = '';
  let cmap = $state({
    nodes: [],
    edges: [],
    hexRadiusM: HEX_RADIUS_M,
    gardenHexes: FALLBACK_GARDEN,
    wingGateways: [],
    totalCourses: 0,
    totalDecks: 0,
    totalCards: 0,
    recommendedDecks: []
  });
  let installingDeckId = $state('');
  let installMsg = $state('');
  let wingCourseSuggestions = $state([]);
  let shelvingCourseId = $state('');
  let shelvedCourseMsg = $state('');
  let courseDownloadsById = $state({});

  async function refreshDownloads() {
    const list = await getCourseDownloadProgress(null).catch(() => []);
    const map = {};
    if (Array.isArray(list)) {
      for (const p of list) map[p.courseId] = p;
    }
    courseDownloadsById = map;
  }

  $effect(() => {
    const anyRunning = Object.values(courseDownloadsById).some((p) => p && p.state === 'running');
    if (!anyRunning) return;
    const timer = setInterval(() => {
      refreshDownloads();
    }, 1500);
    return () => clearInterval(timer);
  });

  const vw = $derived(Math.max(340, stageW || 820));
  const vh = $derived(Math.max(360, stageH || 550));
  const metersToPx = $derived((BASE_HEX_PX / (cmap.hexRadiusM || HEX_RADIUS_M)) * zoom);
  const hexPx = $derived(BASE_HEX_PX * zoom);
  const hexW = $derived(Math.sqrt(3) * hexPx);

  function toSX(wx) { return vw * 0.5 + pan.x + wx * metersToPx; }
  function toSY(wz) { return vh * 0.5 + pan.y + wz * metersToPx; }

  // Exact pointy-top edge index `i` (vertex `i -> (i+1)%6`) to axial neighbor `(dq, dr)`!
  const EDGE_NEIGHBORS = [
    [1, 0],   // edge v0(-30°) -> v1(+30°): East
    [0, 1],   // edge v1(+30°) -> v2(+90°): South-East
    [-1, 1],  // edge v2(+90°) -> v3(+150°): South-West
    [-1, 0],  // edge v3(+150°) -> v4(+210°): West
    [0, -1],  // edge v4(+210°) -> v5(+270°): North-West
    [1, -1]   // edge v5(+270°) -> v0(+330°): North-East
  ];

  function pointyHexVertices(cx, cy, radius) {
    const r = Math.max(4, radius);
    const verts = [];
    for (let i = 0; i < 6; i++) {
      const a = (Math.PI / 3) * i - Math.PI / 6;
      verts.push([cx + Math.cos(a) * r, cy + Math.sin(a) * r]);
    }
    return verts;
  }

  function pointyHexPoints(cx, cy, radius) {
    return pointyHexVertices(cx, cy, radius)
      .map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`)
      .join(' ');
  }

  function truncateTitle(str, maxLen = 18) {
    const s = String(str || '').trim();
    return s.length > maxLen ? s.slice(0, maxLen - 1) + '…' : s;
  }

  function wrapHexLines(text, maxChars, maxLines = 2) {
    const raw = String(text || '').trim();
    const stageMatch = raw.match(/\s+(\d+)$/);
    const stageSuffix = stageMatch ? stageMatch[1] : '';
    const words = raw.split(/\s+/).filter(Boolean);
    const lines = [];
    let cur = '';
    let consumed = 0;
    for (let i = 0; i < words.length; i++) {
      const w = words[i];
      if (!cur) {
        cur = w;
        consumed = i + 1;
      } else if ((cur + ' ' + w).length <= maxChars) {
        cur += ' ' + w;
        consumed = i + 1;
      } else {
        lines.push(cur);
        cur = w;
        if (lines.length >= maxLines) break;
        consumed = i + 1;
      }
    }
    if (cur && lines.length < maxLines) {
      lines.push(cur);
    }
    const formatted = lines.map((ln) =>
      ln.length > maxChars + 1 ? ln.slice(0, Math.max(3, maxChars - 1)) + '…' : ln
    );
    // Always preserve trailing stage numbers (`1`, `2`, `3`) so multi-stage hexes stay distinguishable.
    if (stageSuffix && formatted.length > 0 && consumed < words.length) {
      const tail = ` ${stageSuffix}`;
      const lastIdx = formatted.length - 1;
      const maxPrefix = Math.max(3, maxChars + 1 - tail.length);
      let prefix = formatted[lastIdx].replace(/…+$/, '').trim();
      if (prefix.length > maxPrefix - 1) {
        prefix = prefix.slice(0, Math.max(2, maxPrefix - 1)).trim() + '…';
      } else if (!prefix.endsWith('…')) {
        prefix += '…';
      }
      formatted[lastIdx] = `${prefix}${tail}`;
    }
    return formatted;
  }

  function modalityIcon(mod) {
    if (mod === 'video') return '🎬';
    if (mod === 'audio') return '🎧';
    if (mod === 'pdf') return '📄';
    if (mod === 'quiz') return '✏️';
    return '📝';
  }

  function cleanLessonTitle(raw) {
    return String(raw || '')
      .replace(/[✏️📝🎬🎧📄]+\s*/g, '')
      .replace(/\s{2,}/g, ' ')
      .trim();
  }

  function materializationLabel(n) {
    if (!n) return '';
    if (n.lessonsAway <= 0 || n.materialization >= 0.99) {
      if (n.masteryPct >= 100) return 'Mastered · Solid in Loci';
      if (n.masteryPct > 0) return `In progress (${n.masteryPct}%) · Solid in Loci`;
      return 'Ready · Solid in Loci';
    }
    if (n.lessonsAway === 1) return 'Materializing · 1 lesson away';
    if (n.lessonsAway <= 3) return `Materializing · ${n.lessonsAway} lessons away`;
    return `Horizon · ${n.lessonsAway} lessons away`;
  }

  function subjectGroupKey(udcCode) {
    const raw = String(udcCode || '001').split('\'')[0].split(':')[0].trim();
    const parts = raw.split('.');
    return parts.slice(0, parts[0] === '811' ? 3 : 2).join('.') || raw || '001';
  }

  function isWrapperLessonTitle(title) {
    const low = String(title || '').trim().toLowerCase();
    return (
      low.startsWith('welcome to') ||
      low.startsWith('before we get started') ||
      low.startsWith('course overview') ||
      low.startsWith('how to use this course') ||
      low === 'welcome' ||
      low === 'getting started'
    );
  }

  function firstPedagogicalLesson(node) {
    if (!node || !Array.isArray(node.lessons) || node.lessons.length === 0) return null;
    const incomplete = node.lessons.filter((l) => !l.completed);
    const pool = incomplete.length > 0 ? incomplete : node.lessons;
    return pool.find((l) => !isWrapperLessonTitle(l.lessonTitle)) || pool[0];
  }

  const subjectStartNodes = $derived.by(() => {
    const groups = new Map();
    for (const n of visibleNodes) {
      const key = subjectGroupKey(n.udcCode);
      if (!groups.has(key)) groups.set(key, []);
      groups.get(key).push(n);
    }
    const starts = [];
    for (const [, list] of groups.entries()) {
      const sorted = [...list].sort((a, b) => {
        const aReady = (a.lessonsAway || 0) === 0 ? 0 : 1;
        const bReady = (b.lessonsAway || 0) === 0 ? 0 : 1;
        if (aReady !== bReady) return aReady - bReady;
        const aInc = (a.masteryPct || 0) < 100 ? 0 : 1;
        const bInc = (b.masteryPct || 0) < 100 ? 0 : 1;
        if (aInc !== bInc) return aInc - bInc;
        const aPri = a.isPrimerFoundation ? 0 : 1;
        const bPri = b.isPrimerFoundation ? 0 : 1;
        if (aPri !== bPri) return aPri - bPri;
        return (a.orderScore || 0) - (b.orderScore || 0);
      });
      if (sorted[0]) starts.push(sorted[0]);
    }
    return starts.sort((a, b) => String(a.title || '').localeCompare(String(b.title || '')));
  });

  const subjectStartNodeIds = $derived(new Set(subjectStartNodes.map((n) => n.id)));

  const selectedNodeFirstLesson = $derived.by(() => firstPedagogicalLesson(selectedNode));

  async function refreshMap() {
    const [res, courseSugs] = await Promise.all([
      getConceptCartographyMap(activeWingCode || null).catch(() => null),
      getComplementaryCourseSuggestions({ udcCode: activeWingCode || null, limit: 4 }).catch(() => [])
    ]);
    wingCourseSuggestions = Array.isArray(courseSugs) ? courseSugs : [];
    if (res) {
      cmap = {
        ...res,
        gardenHexes: (res.gardenHexes && res.gardenHexes.length > 0) ? res.gardenHexes : FALLBACK_GARDEN
      };
      if (selectedNodeId && !res.nodes.some((n) => n.id === selectedNodeId)) {
        selectedNodeId = '';
      }
      if (!selectedNodeId) {
        const distinctSubjects = new Set(res.nodes.map((n) => subjectGroupKey(n.udcCode)));
        // Never assume which subject the learner wants to study on the multi-subject overview map.
        if (activeWingCode || distinctSubjects.size === 1) {
          const best =
            res.nodes.find((n) => n.lessonsAway === 0 && (n.masteryPct || 0) < 100) ||
            res.nodes.find((n) => n.lessonsAway === 0 && (n.state === 'ready' || n.isPrimerFoundation)) ||
            res.nodes[0];
          selectedNodeId = best ? best.id : '';
        }
      }
      const fitKey = `${activeWingCode}:${res.nodes.length}:${peekHorizon ? 1 : 0}`;
      if (fitKey !== hasAutoFittedKey) {
        hasAutoFittedKey = fitKey;
        queueMicrotask(() => autoFitView());
      }
    }
  }

  $effect(() => {
    activeWingCode;
    courses.length;
    refreshMap();
  });

  onMount(refreshMap);

  const visibleNodes = $derived.by(() => {
    const all = cmap.nodes || [];
    if (peekHorizon) return all;
    return all.filter((n) => (n.materialization || 0) > 0 || n.lessonsAway === 0);
  });

  const visibleNodeById = $derived.by(() => {
    const m = new Map();
    for (const n of visibleNodes) m.set(n.id, n);
    return m;
  });

  const hiddenHorizonCount = $derived(
    Math.max(0, (cmap.nodes || []).length - visibleNodes.length)
  );

  const renderedEdges = $derived.by(() => {
    return (cmap.edges || [])
      .map((e) => {
        const a = visibleNodeById.get(e.fromId);
        const b = visibleNodeById.get(e.toId);
        if (!a || !b) return null;
        const ax = toSX(a.worldX);
        const ay = toSY(a.worldZ);
        const bx = toSX(b.worldX);
        const by = toSY(b.worldZ);
        const active =
          (selectedNodeId && (e.fromId === selectedNodeId || e.toId === selectedNodeId)) ||
          (hoveredNodeId && (e.fromId === hoveredNodeId || e.toId === hoveredNodeId));
        const mat = Math.min(
          Math.max(0.22, a.materialization || (peekHorizon ? 0.24 : 0)),
          Math.max(0.22, b.materialization || (peekHorizon ? 0.24 : 0))
        );
        return { ...e, ax, ay, bx, by, active, mat };
      })
      .filter(Boolean);
  });

  const screenNodes = $derived.by(() => {
    const list = visibleNodes.map((n) => {
      const sx = toSX(n.worldX);
      const sy = toSY(n.worldZ);
      const isSel = selectedNodeId === n.id;
      const isHov = hoveredNodeId === n.id;
      const isHorizon = (n.materialization || 0) <= 0;
      const effAlpha = isHorizon ? 0.28 : (n.materialization || 1.0);
      const maxChars = Math.max(8, Math.floor((hexW - 14) / 6.9));
      const lines = wrapHexLines(n.title, maxChars, hexW >= 96 ? 2 : 2);
      return { node: n, sx, sy, isSel, isHov, isHorizon, effAlpha, lines, isMulti: (n.sourceCourses || []).length >= 2 };
    });
    // Render hovered / selected hexes last so highlight borders & callout pills float cleanly on top
    return list.sort((a, b) => (a.isSel ? 2 : a.isHov ? 1 : 0) - (b.isSel ? 2 : b.isHov ? 1 : 0));
  });

  // Compute the 9 midpoint UDC sector boundary rays BETWEEN adjacent wings (`20.45°, 60.0°, ...`)
  const sectorBoundaryRays = $derived.by(() => {
    const gws = (cmap.wingGateways || []).slice().sort((a, b) => a.deg - b.deg);
    if (gws.length < 2) return [];
    const out = [];
    for (let i = 0; i < gws.length; i++) {
      const a = gws[i].deg;
      const b = i + 1 < gws.length ? gws[i + 1].deg : gws[0].deg + 360.0;
      const midDeg = ((a + b) * 0.5) % 360.0;
      out.push({ key: `${gws[i].code}_${gws[(i + 1) % gws.length].code}`, deg: midDeg });
    }
    return out;
  });

  // Shared land lookup (`"q,r"` -> `{ wing, isGarden, alpha }`) for coastline vs interior edges
  const landLookup = $derived.by(() => {
    const m = new Map();
    for (const gh of (cmap.gardenHexes || FALLBACK_GARDEN)) {
      m.set(`${gh.q},${gh.r}`, { wing: 'garden', isGarden: true, alpha: 1.0 });
    }
    for (const sn of screenNodes) {
      const n = sn.node;
      m.set(`${n.hexQ},${n.hexR}`, {
        wing: String(n.udcCode || '0').slice(0, 1),
        isGarden: false,
        alpha: sn.effAlpha
      });
    }
    return m;
  });

  // Compute crisp outer coastline edges vs soft interior parcel borders across the unified landmass
  const landEdgeSegments = $derived.by(() => {
    const segs = [];
    const addEdges = (q, r, cx, cy, selfWing, selfAlpha, isGarden) => {
      const verts = pointyHexVertices(cx, cy, hexPx);
      for (let ei = 0; ei < 6; ei++) {
        const [dq, dr] = EDGE_NEIGHBORS[ei];
        const nb = landLookup.get(`${q + dq},${r + dr}`);
        const [x1, y1] = verts[ei];
        const [x2, y2] = verts[(ei + 1) % 6];
        if (!nb) {
          segs.push({
            x1, y1, x2, y2,
            coast: true,
            stroke: isGarden ? '#2ee59d' : '#17e8e2',
            opacity: Math.max(0.45, Math.min(0.95, selfAlpha)),
            width: 1.9
          });
        } else {
          // Deduplicate shared interior edges (only emit once from the lexicographically smaller cell)
          const nq = q + dq;
          const nr = r + dr;
          if (q > nq || (q === nq && r > nr)) continue;
          const crossWing = !isGarden && !nb.isGarden && nb.wing !== selfWing;
          segs.push({
            x1, y1, x2, y2,
            coast: false,
            stroke: crossWing ? '#7deee8' : isGarden && nb.isGarden ? '#2ee59d' : '#9a86e0',
            opacity: crossWing ? 0.46 : 0.24,
            width: crossWing ? 1.15 : 0.85
          });
        }
      }
    };

    for (const gh of (cmap.gardenHexes || FALLBACK_GARDEN)) {
      addEdges(gh.q, gh.r, toSX(gh.worldX), toSY(gh.worldZ), 'garden', 1.0, true);
    }
    for (const sn of screenNodes) {
      const n = sn.node;
      addEdges(n.hexQ, n.hexR, sn.sx, sn.sy, String(n.udcCode || '0').slice(0, 1), sn.effAlpha, false);
    }
    return segs;
  });

  const selectedNode = $derived(
    selectedNodeId
      ? visibleNodeById.get(selectedNodeId) || (cmap.nodes || []).find((n) => n.id === selectedNodeId) || null
      : null
  );

  const wingChips = $derived.by(() => {
    const gws = cmap.wingGateways || [];
    const list = gws.length > 0
      ? gws.map((g) => ({ code: g.code, label: g.label, chartedCount: g.chartedCount }))
      : udcWings.map((w) => ({ code: w.code, label: w.label, chartedCount: 0 }));
    return showAllWings ? list : list.filter((w) => w.chartedCount > 0 || w.code === activeWingCode);
  });

  function autoFitView() {
    let minX = -110, maxX = 110, minZ = -95, maxZ = 120;
    for (const g of (cmap.gardenHexes || FALLBACK_GARDEN)) {
      minX = Math.min(minX, g.worldX - 65);
      maxX = Math.max(maxX, g.worldX + 65);
      minZ = Math.min(minZ, g.worldZ - 65);
      maxZ = Math.max(maxZ, g.worldZ + 65);
    }
    const fitPool = visibleNodes.length > 0 ? visibleNodes : (cmap.nodes || []);
    for (const n of fitPool) {
      minX = Math.min(minX, n.worldX - 70);
      maxX = Math.max(maxX, n.worldX + 70);
      minZ = Math.min(minZ, n.worldZ - 70);
      maxZ = Math.max(maxZ, n.worldZ + 70);
    }
    const spanX = Math.max(220, maxX - minX);
    const spanZ = Math.max(220, maxZ - minZ);
    const pxPerM = Math.min((vw - 56) / spanX, (vh - 56) / spanZ);
    const nextZoom = pxPerM / (BASE_HEX_PX / (cmap.hexRadiusM || HEX_RADIUS_M));
    zoom = Math.max(0.45, Math.min(2.6, Number(nextZoom.toFixed(2))));
    const midX = (minX + maxX) * 0.5;
    const midZ = (minZ + maxZ) * 0.5;
    const curScale = (BASE_HEX_PX / (cmap.hexRadiusM || HEX_RADIUS_M)) * zoom;
    pan = { x: -midX * curScale, y: -midZ * curScale };
  }

  function handlePointerDown(e) {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    if (suppressClickTimer) {
      clearTimeout(suppressClickTimer);
      suppressClickTimer = null;
    }
    pointerDown = true;
    dragging = false;
    suppressClick = false;
    activePointerId = e.pointerId;
    dragStart = { x: e.clientX, y: e.clientY };
    panStart = { ...pan };
  }
  function handlePointerMove(e) {
    if (!pointerDown || (activePointerId !== null && e.pointerId !== activePointerId)) return;
    const dx = e.clientX - dragStart.x;
    const dy = e.clientY - dragStart.y;
    if (!dragging) {
      if (Math.hypot(dx, dy) < DRAG_THRESHOLD_PX) return;
      dragging = true;
      suppressClick = true;
      try {
        svgEl?.setPointerCapture?.(e.pointerId);
      } catch (_) {}
    }
    e.preventDefault();
    pan = {
      x: panStart.x + dx,
      y: panStart.y + dy
    };
  }
  function handlePointerUp(e) {
    if (activePointerId !== null && e?.pointerId !== undefined && e.pointerId !== activePointerId) {
      return;
    }
    if (dragging && svgEl && e?.pointerId !== undefined && svgEl.hasPointerCapture?.(e.pointerId)) {
      try {
        svgEl.releasePointerCapture(e.pointerId);
      } catch (_) {}
    }
    pointerDown = false;
    dragging = false;
    activePointerId = null;
    if (suppressClick) {
      suppressClickTimer = setTimeout(() => {
        suppressClick = false;
        suppressClickTimer = null;
      }, 80);
    }
  }
  function handlePointerLeave(e) {
    if (!dragging) handlePointerUp(e);
  }
  function handleClickCapture(e) {
    if (suppressClick) {
      e.preventDefault();
      e.stopPropagation();
      suppressClick = false;
      if (suppressClickTimer) {
        clearTimeout(suppressClickTimer);
        suppressClickTimer = null;
      }
    }
  }
  function handleLibraryActivate() {
    if (onBrowseCourses) onBrowseCourses();
    else onSelectWing('');
  }

  function zoomAroundPoint(nextZoom, anchorSX, anchorSY) {
    const clamped = Math.max(0.42, Math.min(3.8, Number(nextZoom.toFixed(2))));
    if (clamped === zoom) return;
    const mScaleOld = (BASE_HEX_PX / (cmap.hexRadiusM || HEX_RADIUS_M)) * zoom;
    const wx = (anchorSX - vw * 0.5 - pan.x) / mScaleOld;
    const wz = (anchorSY - vh * 0.5 - pan.y) / mScaleOld;
    zoom = clamped;
    const mScaleNew = (BASE_HEX_PX / (cmap.hexRadiusM || HEX_RADIUS_M)) * zoom;
    pan = {
      x: anchorSX - vw * 0.5 - wx * mScaleNew,
      y: anchorSY - vh * 0.5 - wz * mScaleNew
    };
  }

  function handleWheel(e) {
    e.preventDefault();
    const rect = e.currentTarget.getBoundingClientRect();
    const factor = e.deltaY < 0 ? 1.18 : 1 / 1.18;
    zoomAroundPoint(zoom * factor, e.clientX - rect.left, e.clientY - rect.top);
  }

  function adjustZoom(delta) {
    zoomAroundPoint(zoom + delta, vw * 0.5, vh * 0.5);
  }

  $effect(() => {
    const udc = selectedNode && selectedNode.udcCode ? String(selectedNode.udcCode) : '';
    if (!udc) {
      selectedNodeSuggestions = [];
      return;
    }
    let cancelled = false;
    getComplementaryCourseSuggestions({ udcCode: udc, limit: 3 })
      .then((res) => {
        if (!cancelled) {
          selectedNodeSuggestions = Array.isArray(res) ? res : [];
        }
      })
      .catch(() => {
        if (!cancelled) selectedNodeSuggestions = [];
      });
    return () => {
      cancelled = true;
    };
  });

  const activeCourseSuggestion = $derived.by(() => {
    const pool = [...selectedNodeSuggestions, ...wingCourseSuggestions];
    if (selectedNode && selectedNode.udcCode) {
      const targetWing = String(selectedNode.udcCode).slice(0, 1);
      const sameWing = pool.filter((s) => String(s.udcCode || '').slice(0, 1) === targetWing);
      if (sameWing.length === 0) return null;
      const prefix = String(selectedNode.udcCode).split('.')[0];
      return (
        sameWing.find((s) => String(s.udcCode || '').startsWith(prefix)) ||
        sameWing[0]
      );
    }
    if (activeWingCode) {
      return (
        wingCourseSuggestions.find(
          (s) => String(s.udcCode || '').slice(0, 1) === String(activeWingCode).slice(0, 1)
        ) || null
      );
    }
    return null;
  });

  async function handleShelveAtlasCourse(sug, mode = 'one_ahead') {
    if (!sug || shelvingCourseId) return;
    shelvingCourseId = sug.frameworkId;
    shelvedCourseMsg = '';
    try {
      const manifest = await installCurriculumOutline(sug.frameworkId, null, mode);
      shelvedCourseMsg =
        mode === 'full_course'
          ? `Added "${manifest.title}" — downloading full course offline!`
          : manifest
            ? `Added "${manifest.title}" (1 lesson ahead)!`
            : 'Added!';
      if (mode === 'full_course') await refreshDownloads();
      if (onCourseShelved) onCourseShelved(manifest);
      await refreshMap();
    } catch (err) {
      shelvedCourseMsg = String(err);
    } finally {
      shelvingCourseId = '';
    }
  }

  async function handleCancelAtlasDownload(courseId) {
    await cancelCourseDownload(courseId).catch(() => {});
    await refreshDownloads();
  }

  async function handleInstallRec(deck) {
    installingDeckId = deck.id;
    installMsg = '';
    try {
      const res = await installOpenCatalogDeck(deck.id);
      installMsg = res ? `Added ${res.importedCount} cards from "${res.deckTitle}"!` : 'Added!';
      await refreshMap();
    } catch (err) {
      installMsg = String(err);
    } finally {
      installingDeckId = '';
    }
  }
</script>

<div class="atlas-studio">
  <div class="atlas-stage card">
    <div class="atlas-toolbar">
      <div class="wing-chips-inline">
        <button type="button" class="mini-chip" class:active={activeWingCode === ''} onclick={() => onSelectWing('')}>
          All World
        </button>
        {#each wingChips as w (w.code)}
          <button
            type="button"
            class="mini-chip"
            class:active={activeWingCode === w.code}
            onclick={() => onSelectWing(activeWingCode === w.code ? '' : w.code)}
          >
            {w.code} · {truncateTitle(w.label.split(',')[0], 11)}{w.chartedCount > 0 ? ` (${w.chartedCount})` : ''}
          </button>
        {/each}
        <button type="button" class="mini-chip subtle" onclick={() => (showAllWings = !showAllWings)}>
          {showAllWings ? 'Fewer' : '+ Wings'}
        </button>
        <button
          type="button"
          class="mini-chip"
          class:active={peekHorizon}
          onclick={() => {
            peekHorizon = !peekHorizon;
            queueMicrotask(() => autoFitView());
          }}
          title="Preview unrevealed future concept hexes beyond 3 lessons away"
        >
          👁 Horizon{hiddenHorizonCount > 0 && !peekHorizon ? ` (+${hiddenHorizonCount})` : ''}
        </button>
        {#if onExploreNewSubject}
          <button type="button" class="mini-chip explore-btn" onclick={onExploreNewSubject}>
            + Add Subject
          </button>
        {/if}
      </div>
      <div class="atlas-zoom-controls">
        <button type="button" class="secondary small" onclick={() => adjustZoom(-0.3)} title="Zoom Out">−</button>
        <span class="muted zoom-readout">{Math.round(zoom * 100)}%</span>
        <button type="button" class="secondary small" onclick={() => adjustZoom(0.3)} title="Zoom In">+</button>
        <button type="button" class="secondary small" onclick={autoFitView}>Fit</button>
      </div>
    </div>

    <div class="atlas-viewport" bind:clientWidth={stageW} bind:clientHeight={stageH}>
      <svg
        bind:this={svgEl}
        class="atlas-svg"
        class:is-dragging={dragging}
        width={vw}
        height={vh}
        viewBox={`0 0 ${vw} ${vh}`}
        role="application"
        aria-label="Unified 2D/3D Hex Honeycomb World Map"
        onpointerdown={handlePointerDown}
        onpointermove={handlePointerMove}
        onpointerup={handlePointerUp}
        onpointercancel={handlePointerUp}
        onpointerleave={handlePointerLeave}
        onclickcapture={handleClickCapture}
        onwheel={handleWheel}
      >
        <defs>
          <radialGradient id="loci-nebula-bg" cx="50%" cy="48%" r="72%">
            <stop offset="0%" stop-color="#26134a" />
            <stop offset="50%" stop-color="#130a2c" />
            <stop offset="100%" stop-color="#06030f" />
          </radialGradient>
        </defs>

        <rect x="0" y="0" width={vw} height={vh} fill="url(#loci-nebula-bg)" />

        {#each STARS as st}
          <circle
            cx={vw * 0.5 + pan.x * 0.2 + st.x}
            cy={vh * 0.5 + pan.y * 0.2 + st.y}
            r={st.r}
            fill="#e9d8ff"
            opacity={st.o}
          />
        {/each}

        <!-- Faint UDC Sector Boundary Rays BETWEEN wings (hex edges/corners naturally cross slightly to fuse into one continuous landmass!) -->
        {#each sectorBoundaryRays as br (br.key)}
          {@const rad = ((br.deg - 90) * Math.PI) / 180}
          <line
            x1={toSX(Math.cos(rad) * 62)}
            y1={toSY(Math.sin(rad) * 62)}
            x2={toSX(Math.cos(rad) * 440)}
            y2={toSY(Math.sin(rad) * 440)}
            stroke="#9a86e0"
            stroke-opacity="0.20"
            stroke-width="1"
            stroke-dasharray="4 7"
          />
        {/each}

        <!-- Wing code labels centered cleanly down each wing's heading just outside the Garden -->
        {#each cmap.wingGateways || [] as gw (gw.code)}
          {@const rad = ((gw.deg - 90) * Math.PI) / 180}
          {@const active = activeWingCode === '' || activeWingCode === gw.code}
          {#if hexW >= 46 && (gw.chartedCount > 0 || showAllWings || activeWingCode === gw.code)}
            {@const gx = toSX(Math.cos(rad) * 90)}
            {@const gy = toSY(Math.sin(rad) * 90)}
            <text
              x={gx}
              y={gy + 4}
              text-anchor="middle"
              font-size="10.5"
              font-weight="700"
              fill={gw.chartedCount > 0 ? '#7deee8' : '#7c6da8'}
              fill-opacity={active ? '0.88' : '0.4'}
              pointer-events="none"
            >
              {gw.code}
            </text>
          {/if}
        {/each}

        <!-- EXACT 3-Hex Trefoil Solarpunk Garden (`hexPx + 0.4` eliminates hairline seams!) -->
        {#each cmap.gardenHexes || FALLBACK_GARDEN as gh (`${gh.q},${gh.r}`)}
          <polygon
            points={pointyHexPoints(toSX(gh.worldX), toSY(gh.worldZ), hexPx + 0.4)}
            fill="#15382c"
            fill-opacity="0.96"
            stroke="none"
          />
        {/each}

        <!-- Heart Library Rotunda (R = 28m exact scale!) -->
        <g
          data-atlas-interactive="true"
          class="atlas-clickable"
          role="button"
          tabindex="0"
          aria-label="Browse individual courses in the Library"
          onclick={handleLibraryActivate}
          onpointerenter={() => (libraryHovered = true)}
          onpointerleave={() => (libraryHovered = false)}
          onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); handleLibraryActivate(); } }}
        >
          <title>Browse individual courses in the Library</title>
          <circle
            cx={toSX(0)}
            cy={toSY(0)}
            r={Math.max(14, 28.0 * metersToPx)}
            fill={libraryHovered ? '#263447' : '#202a38'}
            stroke="#17e8e2"
            stroke-width={libraryHovered ? '2.8' : '2'}
          />
          <circle
            cx={toSX(0)}
            cy={toSY(0)}
            r={Math.max(10, 21.0 * metersToPx)}
            fill="none"
            stroke="#f5efe6"
            stroke-opacity={libraryHovered ? '0.72' : '0.5'}
            stroke-width="1"
            pointer-events="none"
          />
          {#if hexPx >= 26}
            <text x={toSX(0)} y={toSY(0) + 4} text-anchor="middle" font-size="11" font-weight="800" fill="#17e8e2" pointer-events="none">
              {hexPx >= 48 ? 'LIBRARY' : 'LIB'}
            </text>
          {/if}
        </g>

        <!-- Starlight Garden Arcade Pavilion at EXACT Godot coords (14.5m, -38.9m)! -->
        {#if onStartArcade && hexPx >= 28}
          <g
            data-atlas-interactive="true"
            class="atlas-clickable"
            role="button"
            tabindex="0"
            onclick={() => onStartArcade({})}
            onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onStartArcade({}); } }}
          >
            <circle
              cx={toSX(ARCADE_WORLD_X)}
              cy={toSY(ARCADE_WORLD_Z)}
              r="11"
              fill="#1b1138"
              stroke="#f42eb1"
              stroke-width="1.6"
            />
            <text x={toSX(ARCADE_WORLD_X)} y={toSY(ARCADE_WORLD_Z) + 4} text-anchor="middle" font-size="11" pointer-events="none">🕹️</text>
          </g>
        {/if}

        <!-- Concept Territory Hex Fills (seamless edge-to-edge continuous landmass, zero inset gaps!) -->
        {#each screenNodes as sn (sn.node.id)}
          {@const n = sn.node}
          {@const fillHex = DISTRICT_FILLS[n.districtId] || '#181033'}
          <g
            data-atlas-interactive="true"
            class="atlas-clickable"
            role="button"
            tabindex="0"
            onclick={() => (selectedNodeId = n.id)}
            ondblclick={() => {
              selectedNodeId = n.id;
              const fl = firstPedagogicalLesson(n);
              if (fl) onOpenCourse(fl.courseId, fl.moduleId, fl.lessonId);
            }}
            onpointerenter={() => (hoveredNodeId = n.id)}
            onpointerleave={() => { if (hoveredNodeId === n.id) hoveredNodeId = ''; }}
            onkeydown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); selectedNodeId = n.id; } }}
          >
            <polygon
              points={pointyHexPoints(sn.sx, sn.sy, hexPx + 0.4)}
              fill={fillHex}
              fill-opacity={sn.effAlpha * (n.state === 'ready' || n.state === 'charted' || n.state === 'mastered' ? 0.96 : 0.74)}
              stroke={subjectStartNodeIds.has(n.id) ? '#17e8e2' : sn.isHorizon ? '#7b64b8' : 'none'}
              stroke-width={subjectStartNodeIds.has(n.id) ? '2.2' : '1'}
              stroke-opacity={subjectStartNodeIds.has(n.id) ? '0.72' : sn.isHorizon ? '0.45' : '0'}
              stroke-dasharray={subjectStartNodeIds.has(n.id) ? 'none' : sn.isHorizon ? '4 4' : 'none'}
            />

            <!-- Constant screen-size semantic LOD content inside each hex -->
            {#if hexW < 52}
              <text x={sn.sx} y={sn.sy + 4.5} text-anchor="middle" font-size="12" pointer-events="none">{n.icon}</text>
            {:else if hexW < 96}
              <text x={sn.sx} y={sn.sy - 10} text-anchor="middle" font-size="12" pointer-events="none">{n.icon}</text>
              {#each sn.lines as ln, li}
                <text
                  x={sn.sx}
                  y={sn.sy + 6 + li * 13.5}
                  text-anchor="middle"
                  font-size="12"
                  font-weight="650"
                  fill="#f4f0ff"
                  fill-opacity={Math.max(0.55, sn.effAlpha)}
                  pointer-events="none"
                >
                  {ln}
                </text>
              {/each}
            {:else}
              <text x={sn.sx} y={sn.sy - 20} text-anchor="middle" font-size="14" pointer-events="none">{n.icon}</text>
              {#each sn.lines as ln, li}
                <text
                  x={sn.sx}
                  y={sn.sy - 2 + li * 14.5}
                  text-anchor="middle"
                  font-size="12.5"
                  font-weight="700"
                  fill="#f6f2ff"
                  fill-opacity={Math.max(0.65, sn.effAlpha)}
                  pointer-events="none"
                >
                  {ln}
                </text>
              {/each}
              <text
                x={sn.sx}
                y={sn.sy + (sn.lines.length > 1 ? 26 : 16)}
                text-anchor="middle"
                font-size="10.5"
                fill={n.lessonsAway === 0 ? '#8ef5ec' : '#c8b8ef'}
                pointer-events="none"
              >
                {n.lessonsAway === 0
                  ? `${n.level ? n.level + ' · ' : ''}${n.sourceCourses.length >= 2 ? n.sourceCourses.length + ' courses' : 'Ready'}`
                  : `${n.lessonsAway} away`}
              </text>
              {#if n.masteryPct > 0}
                <rect x={sn.sx - 24} y={sn.sy + 33} width="48" height="4" rx="2" fill="rgba(255,255,255,0.16)" pointer-events="none" />
                <rect x={sn.sx - 24} y={sn.sy + 33} width={(48 * n.masteryPct) / 100} height="4" rx="2" fill="#17e8e2" pointer-events="none" />
              {/if}
            {/if}
          </g>
        {/each}

        <!-- Continuous Landmass Coastline & Subtle Interior Parcel Borders -->
        {#each landEdgeSegments as seg}
          <line
            x1={seg.x1}
            y1={seg.y1}
            x2={seg.x2}
            y2={seg.y2}
            stroke={seg.stroke}
            stroke-opacity={seg.opacity}
            stroke-width={seg.width}
            stroke-linecap="round"
            pointer-events="none"
          />
        {/each}

        <!-- Active / Hovered / Multi-Course Gold Hex Highlights cleanly on top -->
        {#each screenNodes.filter((s) => s.isSel || s.isHov || s.isMulti) as hl (`hl_${hl.node.id}`)}
          <polygon
            points={pointyHexPoints(hl.sx, hl.sy, hexPx - 1.2)}
            fill="none"
            stroke={hl.isSel ? '#f42eb1' : hl.isHov ? '#17e8e2' : '#ffd166'}
            stroke-opacity={hl.isSel || hl.isHov ? '1' : '0.68'}
            stroke-width={hl.isSel ? '2.8' : hl.isHov ? '2.2' : '1.4'}
            pointer-events="none"
          />
        {/each}

        <!-- Prerequisite & progression trail edges drawn crisply between hex centers -->
        {#each renderedEdges as e}
          <line
            x1={e.ax}
            y1={e.ay}
            x2={e.bx}
            y2={e.by}
            stroke={e.active ? '#f42eb1' : e.kind === 'prerequisite' ? '#17e8e2' : '#9a86e0'}
            stroke-opacity={e.active ? 0.95 : Math.min(0.62, e.mat)}
            stroke-width={e.active ? 2.6 : e.kind === 'prerequisite' ? 1.8 : 1.1}
            stroke-dasharray={e.kind === 'prerequisite' ? 'none' : '4 5'}
            pointer-events="none"
          />
        {/each}

        <!-- Hover / selected callout pill when zoomed far out -->
        {#if hexW < 56}
          {#each screenNodes.filter((s) => s.isHov || s.isSel) as call (call.node.id)}
            {@const cw = Math.max(76, call.node.title.length * 7.2 + 20)}
            <g pointer-events="none">
              <rect x={call.sx - cw / 2} y={call.sy - hexPx - 28} width={cw} height="22" rx="6" fill="#0b0618" fill-opacity="0.96" stroke={call.isSel ? '#f42eb1' : '#17e8e2'} stroke-width="1.3" />
              <text x={call.sx} y={call.sy - hexPx - 13} text-anchor="middle" font-size="12" font-weight="650" fill="#fff">
                {call.node.title}
              </text>
            </g>
          {/each}
        {/if}
      </svg>
    </div>

    <div class="atlas-hint muted tiny">
      Exact top-down map of the 3D Godot Hex World · Solid tiles are walkable in Loci · Tiles fade into existence 1–2 lessons before you reach them
    </div>
  </div>

  <!-- Docked Concept Territory Inspector -->
  <aside class="card trailhead-panel">
    {#if selectedNode}
      <div class="inspector-kicker">
        {selectedNode.icon} Hex ({selectedNode.hexQ}, {selectedNode.hexR}) · Ring {selectedNode.hexRing} · UDC {selectedNode.udcCode}
      </div>
      <h3 class="panel-title">{selectedNode.title}</h3>
      <div class="mat-status" class:solid={selectedNode.lessonsAway === 0}>
        {materializationLabel(selectedNode)}
      </div>
      <p class="muted panel-sub">{selectedNode.whyOrderedHere}</p>
      <div class="progress-bar" style="margin:0.25rem 0 0.55rem;">
        <div class="progress-fill" style={`width:${selectedNode.masteryPct}%`}></div>
      </div>

      <div class="badge-row">
        {#if selectedNode.level}
          <span class="badge">{selectedNode.level}</span>
        {/if}
        {#if selectedNode.sourceCourses.length >= 2}
          <span class="badge gold">✦ {selectedNode.sourceCourses.length} Courses Merged</span>
        {/if}
        {#if selectedNode.ankiCardCount > 0}
          <span class="badge ok">🗂 {selectedNode.ankiCardCount} Anki Cards</span>
        {/if}
        {#if selectedNode.isPrimerFoundation}
          <span class="badge ok">Primer Foundation</span>
        {/if}
      </div>

      {#if selectedNode.relatedConcepts && selectedNode.relatedConcepts.length > 0}
        <div class="related-chips">
          {#each selectedNode.relatedConcepts as rc}
            <span class="rc-chip">{rc}</span>
          {/each}
        </div>
      {/if}

      <div class="panel-actions">
        {#if selectedNodeFirstLesson}
          <button
            type="button"
            style="width:100%;"
            onclick={() => onOpenCourse(selectedNodeFirstLesson.courseId, selectedNodeFirstLesson.moduleId, selectedNodeFirstLesson.lessonId)}
          >
            ▶ Start: {truncateTitle(cleanLessonTitle(selectedNodeFirstLesson.lessonTitle), 28)}
          </button>
        {/if}
        {#if onStartExpedition}
          <button type="button" class="secondary small" onclick={() => onStartExpedition({ udcWing: String(selectedNode.udcCode || '').slice(0, 1) || null, branchId: selectedNode.id })}>
            ⚡ Quick Drill
          </button>
        {/if}
        {#if onStartArcade}
          <button
            type="button"
            class="secondary small"
            onclick={() => onStartArcade({ udcWing: String(selectedNode.udcCode || '').slice(0, 1) || null, branchId: selectedNode.id, title: selectedNode.title })}
          >
            🕹️ Arcade
          </button>
        {/if}
        {#if onOpenPlacement}
          <button
            type="button"
            class="secondary small"
            onclick={() => onOpenPlacement(selectedNode.udcCode || activeWingCode || null)}
          >
            🎯 Place Out
          </button>
        {/if}
      </div>

      {#if selectedNode.lessons && selectedNode.lessons.length > 0}
        <div class="sub-list">
          <div class="sub-heading">Lessons Across Courses (Same Stage)</div>
          {#each selectedNode.lessons as l}
            <button
              type="button"
              class="branch-item"
              onclick={() => onOpenCourse(l.courseId, l.moduleId, l.lessonId)}
            >
              <span class="branch-text">
                <strong>{l.completed ? '✓' : '○'} {modalityIcon(l.modality)} {truncateTitle(cleanLessonTitle(l.lessonTitle), 28)}</strong>
                <span class="muted tiny">
                  {truncateTitle(l.courseTitle, 22)}{l.isPrimer ? ' · Primer' : ''}{l.bookPages ? ` · ${l.bookPages}` : ''}
                </span>
              </span>
              <span class="muted">→</span>
            </button>
          {/each}
        </div>
      {/if}
    {:else if subjectStartNodes.length > 0}
      <div class="inspector-kicker">Your World Map</div>
      <h3 class="panel-title">Choose a Subject Territory</h3>
      <p class="muted panel-sub">Click any tile on the map to inspect or double-click to start.</p>
      <div class="sub-list">
        <div class="sub-heading">Starting Frontiers</div>
        {#each subjectStartNodes as sn (sn.id)}
          {@const fl = firstPedagogicalLesson(sn)}
          <div style="display:flex;gap:0.35rem;align-items:stretch;">
            <button
              type="button"
              class="branch-item"
              style="flex:1;"
              onclick={() => (selectedNodeId = sn.id)}
            >
              <span class="branch-text">
                <strong>{sn.icon} {truncateTitle(sn.title, 26)}</strong>
                <span class="muted tiny">
                  UDC {sn.udcCode}{sn.level ? ` · ${sn.level}` : ''}{sn.sourceCourses.length ? ` · ${truncateTitle(sn.sourceCourses[0], 20)}` : ''}
                </span>
              </span>
            </button>
            {#if fl}
              <button
                type="button"
                class="small"
                title={`Start ${fl.lessonTitle}`}
                onclick={() => onOpenCourse(fl.courseId, fl.moduleId, fl.lessonId)}
              >
                ▶
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {:else}
      <div class="inspector-kicker">Uncharted Wedge</div>
      <h3 class="panel-title">No concepts materialized here yet</h3>
      <p class="muted panel-sub">Pick another wing or explore a new subject to add starter decks.</p>
      {#if onExploreNewSubject}
        <button type="button" onclick={onExploreNewSubject}>+ Explore Subject</button>
      {/if}
    {/if}

    {#if activeCourseSuggestion}
      {@const cs = activeCourseSuggestion}
      <div class="rec-deck-box">
        <div class="sub-heading" style="display:flex;justify-content:space-between;align-items:center;gap:0.35rem;">
          <span>Suggested Course</span>
          <span class="badge" class:ok={cs.reasonKind === 'struggle_support' || cs.reasonKind === 'course_ending'}>{cs.reasonBadge}</span>
        </div>
        <strong style="font-size:0.86rem;">{cs.title}</strong>
        <div class="muted tiny" style="margin:0.15rem 0 0.45rem;">{cs.reason}</div>
        {#if courseDownloadsById[cs.frameworkId]?.state === 'running'}
          {@const dl = courseDownloadsById[cs.frameworkId]}
          <div style="display:flex;justify-content:space-between;align-items:center;gap:0.35rem;">
            <span class="muted tiny">Downloading {dl.completedLessons}/{dl.totalLessons}…</span>
            <button type="button" class="secondary small" onclick={() => handleCancelAtlasDownload(dl.courseId)}>✕ Stop</button>
          </div>
          <div style="height:5px;border-radius:999px;background:rgba(255,255,255,0.12);overflow:hidden;margin-top:0.25rem;">
            <div style={`height:100%;background:var(--cyan,#17e8e2);width:${dl.totalLessons > 0 ? Math.round((dl.completedLessons / dl.totalLessons) * 100) : 0}%`}></div>
          </div>
        {:else}
          <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
            <button
              type="button"
              class="small"
              disabled={shelvingCourseId === cs.frameworkId}
              onclick={() => handleShelveAtlasCourse(cs, 'one_ahead')}
            >
              {shelvingCourseId === cs.frameworkId ? 'Adding…' : '+ 1 Lesson Ahead'}
            </button>
            <button
              type="button"
              class="secondary small"
              disabled={shelvingCourseId === cs.frameworkId}
              onclick={() => handleShelveAtlasCourse(cs, 'full_course')}
            >
              ⬇ Full Course
            </button>
          </div>
        {/if}
        {#if shelvedCourseMsg}
          <div class="muted tiny" style="margin-top:0.3rem;">{shelvedCourseMsg}</div>
        {/if}
      </div>
    {/if}

    {#if cmap.recommendedDecks && cmap.recommendedDecks.length > 0}
      {@const rec = cmap.recommendedDecks[0]}
      <div class="rec-deck-box">
        <div class="sub-heading">Suggested Beginner Deck</div>
        <strong style="font-size:0.86rem;">{rec.title}</strong>
        <div class="muted tiny" style="margin:0.15rem 0 0.45rem;">{rec.estimatedCards} cards · {rec.license}</div>
        {#if rec.directDownload}
          <button type="button" class="secondary small" disabled={installingDeckId === rec.id} onclick={() => handleInstallRec(rec)}>
            {installingDeckId === rec.id ? 'Adding…' : '⬇ Add Open Deck'}
          </button>
        {:else if onExploreNewSubject}
          <button type="button" class="secondary small" onclick={onExploreNewSubject}>View Starter Decks →</button>
        {/if}
        {#if installMsg}<div class="muted tiny" style="margin-top:0.3rem;">{installMsg}</div>{/if}
      </div>
    {/if}
  </aside>
</div>

<style>
  .atlas-studio { display: grid; grid-template-columns: minmax(0, 1fr) 330px; gap: 0.9rem; align-items: start; }
  @media (max-width: 960px) { .atlas-studio { grid-template-columns: 1fr; } }
  .atlas-stage { padding: 0.75rem; overflow: hidden; margin-bottom: 0; }
  .atlas-toolbar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 0.5rem; margin-bottom: 0.6rem; }
  .wing-chips-inline { display: flex; flex-wrap: wrap; gap: 0.3rem; align-items: center; }
  .mini-chip { background: var(--bg); color: var(--muted); border: 1px solid var(--border); box-shadow: none; padding: 0.2rem 0.55rem; font-size: 0.75rem; border-radius: 999px; font-weight: 600; }
  .mini-chip.active { color: var(--text); border-color: var(--cyan); background: rgba(23, 232, 226, 0.14); }
  .mini-chip.subtle { border-style: dashed; }
  .mini-chip.explore-btn { border-color: rgba(244, 46, 177, 0.5); color: #ff9ad7; }
  .atlas-zoom-controls { display: flex; align-items: center; gap: 0.3rem; }
  .zoom-readout { font-size: 0.78rem; min-width: 40px; text-align: center; }
  .atlas-viewport { width: 100%; height: 550px; border-radius: 12px; border: 1px solid var(--border); overflow: hidden; background: #06030f; -webkit-user-select: none; user-select: none; }
  .atlas-svg { display: block; width: 100%; height: 100%; cursor: grab; -webkit-user-select: none; user-select: none; touch-action: none; }
  .atlas-svg text { -webkit-user-select: none; user-select: none; pointer-events: none; }
  .atlas-svg.is-dragging, .atlas-svg.is-dragging .atlas-clickable { cursor: grabbing; }
  .atlas-clickable { cursor: pointer; outline: none; }
  .atlas-hint { text-align: center; margin-top: 0.4rem; }

  .trailhead-panel { display: flex; flex-direction: column; gap: 0.46rem; border-color: var(--border-glow); margin-bottom: 0; }
  .inspector-kicker { font-size: 0.72rem; font-weight: 800; letter-spacing: 0.06em; color: var(--accent); text-transform: uppercase; }
  .panel-title { margin: 0; font-size: 1.18rem; }
  .mat-status { font-size: 0.78rem; font-weight: 700; color: #c8b8ef; }
  .mat-status.solid { color: #38e8b0; }
  .panel-sub { margin: 0; font-size: 0.83rem; }
  .badge-row { display: flex; flex-wrap: wrap; gap: 0.35rem; }
  .badge.gold { border-color: rgba(255, 209, 102, 0.6); color: #ffd166; background: rgba(255, 209, 102, 0.12); }
  .related-chips { display: flex; flex-wrap: wrap; gap: 0.3rem; margin: 0.15rem 0 0.25rem; }
  .rc-chip { font-size: 0.71rem; padding: 0.16rem 0.48rem; border-radius: 999px; background: rgba(154, 134, 224, 0.12); border: 1px solid rgba(154, 134, 224, 0.32); color: #dcd2ff; }
  .panel-actions { display: flex; flex-direction: column; gap: 0.42rem; }
  .sub-list { display: flex; flex-direction: column; gap: 0.36rem; margin-top: 0.5rem; padding-top: 0.55rem; border-top: 1px solid var(--border); max-height: 280px; overflow-y: auto; }
  .sub-heading { font-size: 0.72rem; font-weight: 800; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); }
  .branch-item { display: flex; justify-content: space-between; align-items: center; gap: 0.4rem; text-align: left; background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.48rem 0.6rem; border-radius: 9px; font-size: 0.82rem; }
  .branch-item:hover { border-color: var(--cyan); }
  .branch-text { display: flex; flex-direction: column; line-height: 1.25; }
  .tiny { font-size: 0.74rem; }
  .rec-deck-box { margin-top: 0.55rem; padding: 0.7rem; border-radius: 10px; background: rgba(23, 232, 226, 0.06); border: 1px solid rgba(23, 232, 226, 0.25); display: flex; flex-direction: column; }
  .progress-bar { height: 7px; border-radius: 999px; background: rgba(154, 134, 224, 0.18); overflow: hidden; }
  .progress-fill { height: 100%; border-radius: 999px; background: linear-gradient(90deg, #17e8e2, #f42eb1); }
</style>
