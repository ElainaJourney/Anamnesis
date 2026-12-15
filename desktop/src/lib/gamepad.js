/**
 * gamepad.js — Native W3C Gamepad API navigation for Big-Screen TVs & Handhelds (Steam Deck).
 *
 * Works completely offline with zero external dependencies using `navigator.getGamepads()`:
 *   - D-Pad / Left Stick: spatial 2D focus navigation across interactive elements
 *   - A (button 0): Activate focused element (or Reveal flashcard answer)
 *   - B (button 1): Back / close popover / blur input
 *   - X (button 2): Flashcard "Again" (`data-gp-rate="1"`) or secondary action
 *   - Y (button 3): Flashcard "Good" (`data-gp-rate="3"`) or toggle fullscreen
 *   - LB / RB (buttons 4 / 5): Switch top navigation tabs
 *   - Start (button 9): Toggle fullscreen Big Screen view
 */

const FOCUSABLE_SELECTOR =
  'button:not(:disabled), a[href], input:not([type="hidden"]):not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex="0"], [data-gp-focusable]';

function getVisibleFocusables() {
  const nodes = Array.from(document.querySelectorAll(FOCUSABLE_SELECTOR));
  return nodes.filter((el) => {
    if (!el || typeof el.getBoundingClientRect !== 'function') return false;
    const style = window.getComputedStyle(el);
    if (style.display === 'none' || style.visibility === 'hidden' || style.pointerEvents === 'none') {
      return false;
    }
    const r = el.getBoundingClientRect();
    return r.width > 1 && r.height > 1;
  });
}

function moveSpatialFocus(direction) {
  const items = getVisibleFocusables();
  if (items.length === 0) return;

  const active = document.activeElement;
  const activeIdx = items.indexOf(active);
  if (activeIdx === -1) {
    items[0].focus({ preventScroll: false });
    items[0].scrollIntoView({ block: 'nearest', inline: 'nearest' });
    return;
  }

  const cur = active.getBoundingClientRect();
  const cx = cur.left + cur.width / 2;
  const cy = cur.top + cur.height / 2;

  let best = null;
  let bestScore = Infinity;

  for (const el of items) {
    if (el === active) continue;
    const r = el.getBoundingClientRect();
    const tx = r.left + r.width / 2;
    const ty = r.top + r.height / 2;
    const dx = tx - cx;
    const dy = ty - cy;

    let isCandidate = false;
    let primary = 0;
    let secondary = 0;
    if (direction === 'left' && dx < -6) {
      isCandidate = true;
      primary = -dx;
      secondary = Math.abs(dy);
    } else if (direction === 'right' && dx > 6) {
      isCandidate = true;
      primary = dx;
      secondary = Math.abs(dy);
    } else if (direction === 'up' && dy < -6) {
      isCandidate = true;
      primary = -dy;
      secondary = Math.abs(dx);
    } else if (direction === 'down' && dy > 6) {
      isCandidate = true;
      primary = dy;
      secondary = Math.abs(dx);
    }
    if (!isCandidate) continue;

    // Strongly favor aligned candidates on the movement axis
    const score = primary + secondary * 2.2;
    if (score < bestScore) {
      bestScore = score;
      best = el;
    }
  }

  // Fallback linear step if no candidate exists strictly in that direction
  if (!best) {
    const step = direction === 'left' || direction === 'up' ? -1 : 1;
    best = items[(activeIdx + step + items.length) % items.length];
  }

  if (best) {
    best.focus({ preventScroll: false });
    best.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
}

function clickSelector(selector) {
  const el = document.querySelector(selector);
  if (el && typeof el.click === 'function') {
    const r = el.getBoundingClientRect();
    if (r.width > 1 && r.height > 1) {
      el.click();
      return true;
    }
  }
  return false;
}

export function startGamepadController({
  onActivate = () => {},
  onSwitchTab = () => {},
  onToggleFullscreen = () => {},
  onBack = () => {}
} = {}) {
  if (typeof navigator === 'undefined' || typeof navigator.getGamepads !== 'function') {
    return () => {};
  }

  let rafId = 0;
  let activated = false;
  let lastDirAt = 0;
  const prevButtons = new Map();

  function pressedEdge(padIndex, btnIdx, isDown) {
    const key = `${padIndex}:${btnIdx}`;
    const wasDown = prevButtons.get(key) === true;
    prevButtons.set(key, isDown);
    return isDown && !wasDown;
  }

  function tick(now) {
    const pads = navigator.getGamepads ? navigator.getGamepads() : [];
    for (let i = 0; i < pads.length; i++) {
      const pad = pads[i];
      if (!pad || !pad.connected) continue;

      const btns = pad.buttons || [];
      const axes = pad.axes || [];
      const b = (idx) => Boolean(btns[idx] && (btns[idx].pressed || btns[idx].value > 0.5));

      const anyButton = btns.some((btn) => btn && (btn.pressed || btn.value > 0.5));
      const axX = axes[0] || 0;
      const axY = axes[1] || 0;
      const anyAxis = Math.abs(axX) > 0.55 || Math.abs(axY) > 0.55;

      if (!activated && (anyButton || anyAxis)) {
        activated = true;
        onActivate(pad.id || 'Controller');
      }

      // Directional navigation with 200ms repeat cooldown
      let dir = null;
      if (b(12) || axY < -0.55) dir = 'up';
      else if (b(13) || axY > 0.55) dir = 'down';
      else if (b(14) || axX < -0.55) dir = 'left';
      else if (b(15) || axX > 0.55) dir = 'right';

      if (dir && now - lastDirAt >= 200) {
        lastDirAt = now;
        moveSpatialFocus(dir);
      }

      // Edge-triggered face & shoulder buttons
      if (pressedEdge(i, 0, b(0))) {
        const active = document.activeElement;
        if (active && active !== document.body && typeof active.click === 'function') {
          active.click();
        } else {
          clickSelector('[data-gp-reveal="true"]');
        }
      }
      if (pressedEdge(i, 1, b(1))) {
        onBack();
      }
      if (pressedEdge(i, 2, b(2))) {
        if (!clickSelector('[data-gp-rate="1"]')) {
          clickSelector('[data-gp-secondary="true"]');
        }
      }
      if (pressedEdge(i, 3, b(3))) {
        if (!clickSelector('[data-gp-rate="3"]')) {
          onToggleFullscreen();
        }
      }
      if (pressedEdge(i, 4, b(4))) {
        onSwitchTab(-1);
      }
      if (pressedEdge(i, 5, b(5))) {
        onSwitchTab(1);
      }
      if (pressedEdge(i, 9, b(9))) {
        onToggleFullscreen();
      }
    }

    rafId = window.requestAnimationFrame(tick);
  }

  const onGamepadConnected = (e) => {
    if (!activated && e?.gamepad) {
      activated = true;
      onActivate(e.gamepad.id || 'Controller');
    }
  };

  window.addEventListener('gamepadconnected', onGamepadConnected);
  rafId = window.requestAnimationFrame(tick);

  return () => {
    window.removeEventListener('gamepadconnected', onGamepadConnected);
    if (rafId) window.cancelAnimationFrame(rafId);
  };
}
