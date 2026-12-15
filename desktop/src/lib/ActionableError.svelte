<script>
  /**
   * ActionableError.svelte — 3-Part Self-Explaining & Self-Healing Error Banner.
   *
   * Never shows a dead-end cryptic failure:
   *   1. Plain-English "What happened & why"
   *   2. Optional 1-click Auto-Fix button
   *   3. Expandable Technical Details escape hatch + "Copy Diagnostics" button
   */
  let {
    title = 'Something needs attention',
    explanation = '',
    severity = 'warning', // 'error' | 'warning' | 'info'
    code = '',
    technicalDetail = '',
    autoFixLabel = '',
    appVersion = '',
    onFix = null,
    onDismiss = null
  } = $props();

  let fixing = $state(false);
  let copied = $state(false);
  let localNote = $state('');

  async function handleFix() {
    if (!onFix || fixing) return;
    fixing = true;
    localNote = '';
    try {
      const msg = await onFix();
      if (typeof msg === 'string' && msg) {
        localNote = msg;
      }
    } catch (err) {
      localNote = String(err || 'Auto-fix could not complete.');
    } finally {
      fixing = false;
    }
  }

  async function copyDiagnostics() {
    const payload = JSON.stringify(
      {
        code: code || 'anamnesis_issue',
        severity,
        title,
        explanation,
        technicalDetail,
        appVersion: appVersion || undefined,
        capturedAt: new Date().toISOString()
      },
      null,
      2
    );
    try {
      if (navigator && navigator.clipboard && navigator.clipboard.writeText) {
        await navigator.clipboard.writeText(payload);
        copied = true;
        setTimeout(() => (copied = false), 2500);
      }
    } catch (_) {
      // Clipboard blocked in sandboxed preview
    }
  }
</script>

<div class="actionable-banner sev-{severity}" role="alert">
  <div class="banner-main">
    <div class="banner-copy">
      <div class="banner-title">{title}</div>
      {#if explanation}
        <p class="banner-desc">{explanation}</p>
      {/if}
      {#if localNote}
        <p class="banner-note">{localNote}</p>
      {/if}
    </div>

    <div class="banner-actions">
      {#if onFix && autoFixLabel}
        <button class="small" disabled={fixing} onclick={handleFix}>
          {fixing ? 'Working…' : autoFixLabel}
        </button>
      {/if}
      {#if onDismiss}
        <button class="secondary small" onclick={onDismiss}>Dismiss</button>
      {/if}
    </div>
  </div>

  {#if technicalDetail || code}
    <details class="tech-details">
      <summary>Technical Details</summary>
      <div class="tech-body">
        <code>{code ? `[${code}] ` : ''}{technicalDetail}</code>
        <button class="secondary small" type="button" onclick={copyDiagnostics}>
          {copied ? 'Copied Diagnostics!' : 'Copy Diagnostics'}
        </button>
      </div>
    </details>
  {/if}
</div>

<style>
  .actionable-banner {
    border-radius: 12px;
    padding: 0.85rem 1rem;
    margin-bottom: 1rem;
    border: 1px solid var(--border);
    background: var(--hover);
  }

  .actionable-banner.sev-error {
    border-color: rgba(244, 46, 177, 0.55);
    background: rgba(244, 46, 177, 0.08);
  }

  .actionable-banner.sev-warning {
    border-color: rgba(245, 180, 65, 0.55);
    background: rgba(245, 180, 65, 0.08);
  }

  .actionable-banner.sev-info {
    border-color: rgba(23, 232, 226, 0.45);
    background: rgba(23, 232, 226, 0.07);
  }

  .banner-main {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    justify-content: space-between;
    gap: 0.75rem;
  }

  .banner-copy {
    flex: 1;
    min-width: 240px;
  }

  .banner-title {
    font-weight: 700;
    font-size: 0.96rem;
    margin-bottom: 0.25rem;
  }

  .banner-desc {
    margin: 0;
    font-size: 0.88rem;
    color: var(--muted);
    line-height: 1.45;
  }

  .banner-note {
    margin: 0.45rem 0 0;
    font-size: 0.84rem;
    color: var(--accent);
    font-weight: 600;
  }

  .banner-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    align-items: center;
  }

  .tech-details {
    margin-top: 0.55rem;
    font-size: 0.8rem;
    color: var(--muted);
  }

  .tech-details summary {
    cursor: pointer;
    user-select: none;
  }

  .tech-body {
    margin-top: 0.4rem;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    padding: 0.5rem 0.65rem;
    border-radius: 8px;
    background: var(--bg);
    border: 1px solid var(--border);
  }

  .tech-body code {
    font-size: 0.76rem;
    word-break: break-all;
  }
</style>
