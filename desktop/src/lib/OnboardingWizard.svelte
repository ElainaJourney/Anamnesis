<script>
  /**
   * OnboardingWizard.svelte — Friendly Zero-CLI First-Run Setup Wizard.
   *
   * Walks new learners through:
   *   1. Library folder (plain human-readable archive on disk)
   *   2. Local capabilities bundle:
   *        - Full Suggested (Tier 2 + STT/TTS + Tier 3)
   *        - Essential Local (Tier 2 + STT/TTS — no Tier 3)
   *        - Barebones (includes Freenet; skips optional voice/indexing/dialogue models)
   *   3. Storage space donation (default 1 GB) & monthly bandwidth/data donation (default Unlimited),
   *      explicitly explaining how centralized data centers can be environmentally destructive and
   *      strictly guaranteeing Anamnesis never downloads unfamiliar content for seeding.
   */
  import { completeOnboardingSetup, pickAndSetArchiveRoot } from './api.js';
  import { detectBrowserLanguageIso, VOICE_LANGUAGES } from './languages.js';

  let {
    config = null,
    onCompleted = () => {},
    onConfigUpdated = () => {},
    onClose = null
  } = $props();

  let selectedBundle = $state('full'); // 'full' | 'essential' | 'barebones'
  let nativeLanguage = $state('en');
  let nativeLangInitialized = $state(false);
  let seedBudgetMb = $state(1024); // 1 GB default
  let monthlyDataCap = $state('unlimited'); // 'unlimited' | numeric MB string
  let busy = $state(false);
  let errorMsg = $state('');

  $effect(() => {
    if (!nativeLangInitialized) {
      nativeLanguage = (config && config.nativeLanguage) || detectBrowserLanguageIso('en');
      if (config && config.nativeLanguage) {
        nativeLangInitialized = true;
      }
    }
  });

  const STORAGE_OPTIONS = [
    { mb: 0, label: '0 MB (No watched-cache donation)' },
    { mb: 500, label: '500 MB Donation' },
    { mb: 1024, label: '1 GB Donation (Default)' },
    { mb: 2048, label: '2 GB Donation' },
    { mb: 5120, label: '5 GB Donation' },
    { mb: 10240, label: '10 GB Donation' },
    { mb: 25600, label: '25 GB Donation' }
  ];

  const DATA_CAP_OPTIONS = [
    { value: 'unlimited', label: 'Unlimited Donation (Default)' },
    { value: '51200', label: '50 GB / month' },
    { value: '10240', label: '10 GB / month' },
    { value: '2048', label: '2 GB / month' },
    { value: '500', label: '500 MB / month' },
    { value: '0', label: '0 MB (Pause all uploads)' }
  ];

  async function handleChooseFolder() {
    errorMsg = '';
    const updated = await pickAndSetArchiveRoot().catch((err) => {
      errorMsg = String(err || 'Could not update library folder.');
      return null;
    });
    if (updated) onConfigUpdated(updated);
  }

  async function handleFinish() {
    busy = true;
    errorMsg = '';
    try {
      const capMb = monthlyDataCap === 'unlimited' ? null : Number(monthlyDataCap);
      const updated = await completeOnboardingSetup({
        bundle: selectedBundle,
        seedBudgetMb: Number(seedBudgetMb),
        monthlyDataCapMb: capMb,
        nativeLanguage
      });
      if (updated) onConfigUpdated(updated);
      onCompleted();
    } catch (err) {
      errorMsg = String(err || 'Could not finish setup.');
    } finally {
      busy = false;
    }
  }
</script>

<div class="card wizard-card">
  <div class="wizard-head">
    <div>
      <div class="wizard-kicker">Welcome to Anamnesis</div>
      <h3>Quick Setup — Make This Library Yours</h3>
      <p class="muted small-text">
        Everything stays in plain folders on your device. You can change any of these choices anytime.
      </p>
    </div>
    {#if onClose}
      <button type="button" class="secondary small" onclick={onClose}>Close</button>
    {/if}
  </div>

  <!-- Step 1: Library Folder & Native Language -->
  <section class="wizard-step">
    <div class="step-label">1. Library &amp; Language</div>
    <div class="folder-row">
      <code class="folder-path">{(config && config.archiveRoot) || '~/Downloads/Anamnesis'}</code>
      <button type="button" class="secondary small" onclick={handleChooseFolder} disabled={busy}>
        Choose Different Folder…
      </button>
    </div>
    <label class="field-col" style="margin-top:0.35rem;">
      <span class="field-title">Native Language</span>
      <select class="wizard-select" bind:value={nativeLanguage} disabled={busy}>
        {#each VOICE_LANGUAGES as lang}
          <option value={lang.iso}>{lang.label}</option>
        {/each}
      </select>
    </label>
  </section>

  <!-- Step 2: Optional Base Bundles -->
  <section class="wizard-step">
    <div class="step-label">2. Base Local Bundles</div>
    <p class="muted tiny">
      Pick how much local indexing, voice, and live practice support to enable now. Courses &amp; lore are always authored by humans.
    </p>
    <div class="bundle-grid">
      <label class="bundle-card" class:selected={selectedBundle === 'full'}>
        <input type="radio" name="setup-bundle" value="full" bind:group={selectedBundle} />
        <div class="bundle-body">
          <div class="bundle-title">
            <strong>Full Suggested</strong>
            <span class="badge ok">Recommended</span>
          </div>
          <p class="muted tiny">
            Includes smart search &amp; PDF/video OCR, <strong>Speech-to-Text (STT) &amp; Text-to-Speech (TTS)</strong>,
            pronunciation feedback, Freenet community backbone, <strong>plus</strong> live dialogue bridging &amp; diagnostic feedback (Tier 3).
          </p>
          <p class="muted tiny" style="margin-top:0.2rem; opacity:0.85;">
            Downloads quietly in the background after setup so you can start exploring right away.
          </p>
        </div>
      </label>

      <label class="bundle-card" class:selected={selectedBundle === 'essential'}>
        <input type="radio" name="setup-bundle" value="essential" bind:group={selectedBundle} />
        <div class="bundle-body">
          <div class="bundle-title">
            <strong>Essential Local</strong>
            <span class="badge">No Tier 3</span>
          </div>
          <p class="muted tiny">
            Includes smart search &amp; PDF/video OCR, <strong>Speech-to-Text (STT) &amp; Text-to-Speech (TTS)</strong>,
            pronunciation feedback, and Freenet community backbone — without the larger Tier 3 dialogue model.
          </p>
          <p class="muted tiny" style="margin-top:0.2rem; opacity:0.85;">
            Downloads quietly in the background after setup so you can start exploring right away.
          </p>
        </div>
      </label>

      <label class="bundle-card" class:selected={selectedBundle === 'barebones'}>
        <input type="radio" name="setup-bundle" value="barebones" bind:group={selectedBundle} />
        <div class="bundle-body">
          <div class="bundle-title">
            <strong>Barebones</strong>
            <span class="badge">Core + Freenet</span>
          </div>
          <p class="muted tiny">
            Includes the <strong>Freenet community backbone</strong> alongside the full course player, quizzes, flashcards &amp; archive tools — while skipping optional voice (STT/TTS), OCR, and dialogue models until you want them.
          </p>
        </div>
      </label>
    </div>
  </section>

  <!-- Step 3: Your Seeding Donation (Space & Bandwidth) -->
  <section class="wizard-step">
    <div class="step-label">3. Your Seeding Donation (Space &amp; Bandwidth)</div>
    <p class="muted tiny eco-note">
      Massive centralized data centers can be <strong>environmentally destructive</strong> — consuming enormous electricity, cooling water, and hardware just to re-stream the same files.
      Anamnesis replaces them with local processing and <strong>your valuable donation of storage space and bandwidth</strong>.
      Because watching a video downloads it once anyway, your Seed Bank simply decides which <strong>already-watched</strong> content to keep on disk to seed (and <strong>never</strong> downloads unfamiliar content onto your device — unless re-seeding something from your own watch history).
      Active voice models, packs, installed plugins, shelved courses, and pinned videos never count toward your watched-content storage cap, and <strong>your monthly bandwidth donation limit applies only to outbound seeding donations</strong> so metered plans are never exceeded.
    </p>
    <div class="seed-fields">
      <label class="field-col">
        <span class="field-title">Storage Space Donation (watched content)</span>
        <select class="wizard-select" bind:value={seedBudgetMb} disabled={busy}>
          {#each STORAGE_OPTIONS as opt}
            <option value={opt.mb}>{opt.label}</option>
          {/each}
        </select>
      </label>
      <label class="field-col">
        <span class="field-title">Monthly Bandwidth / Data Donation</span>
        <select class="wizard-select" bind:value={monthlyDataCap} disabled={busy}>
          {#each DATA_CAP_OPTIONS as opt}
            <option value={opt.value}>{opt.label}</option>
          {/each}
        </select>
      </label>
    </div>
  </section>

  {#if errorMsg}
    <p class="wizard-err">{errorMsg}</p>
  {/if}

  <div class="wizard-footer">
    <button type="button" onclick={handleFinish} disabled={busy}>
      {busy ? 'Setting up your library…' : 'Complete Setup & Enter Library'}
    </button>
  </div>
</div>

<style>
  .wizard-card {
    border-color: var(--border-glow);
    display: flex;
    flex-direction: column;
    gap: 1.05rem;
    margin-bottom: 1.15rem;
  }

  .wizard-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
  }

  .wizard-head h3 {
    margin: 0.15rem 0 0.25rem 0;
  }

  .wizard-kicker {
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.09em;
    color: var(--cyan);
    font-weight: 800;
  }

  .wizard-step {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.85rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
  }

  .step-label {
    font-weight: 750;
    font-size: 0.94rem;
  }

  .folder-row {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.65rem;
  }

  .folder-path {
    word-break: break-all;
    font-size: 0.86rem;
  }

  .bundle-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 0.65rem;
  }

  .bundle-card {
    display: flex;
    align-items: flex-start;
    gap: 0.55rem;
    padding: 0.75rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--card);
    cursor: pointer;
    transition: border-color 0.15s ease;
  }

  .bundle-card.selected {
    border-color: var(--cyan);
    box-shadow: 0 0 0 1px rgba(23, 232, 226, 0.25);
  }

  .bundle-body {
    display: flex;
    flex-direction: column;
    gap: 0.28rem;
  }

  .bundle-title {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.4rem;
  }

  .eco-note {
    line-height: 1.48;
  }

  .seed-fields {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 0.75rem;
  }

  .field-col {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .field-title {
    font-size: 0.82rem;
    font-weight: 700;
  }

  .wizard-select {
    background: var(--card);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.48rem 0.65rem;
    font-size: 0.9rem;
  }

  .wizard-err {
    color: var(--err);
    margin: 0;
    font-size: 0.88rem;
  }

  .wizard-footer {
    display: flex;
    justify-content: flex-end;
  }

  .small-text {
    font-size: 0.86rem;
    margin: 0;
  }

  .tiny {
    font-size: 0.8rem;
    margin: 0;
  }
</style>
