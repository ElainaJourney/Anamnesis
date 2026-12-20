<script>
  /**
   * PracticeView.svelte — Character-Led FSRS Spaced-Repetition Flashcards.
   *
   * Phase 1 UX features:
   *   - Unified deck pool: pulls from BOTH archived course quizzes AND custom/
   *     Anki-imported `.deck.json` files (`<archiveRoot>/decks/`)
   *   - Course/Deck filter dropdown, "Due Only" toggle, and Due / New / Mastered stats
   *   - Fast keyboard review shortcuts (Space/Enter = Reveal, 1–4 = Again/Hard/Good/Easy)
   *   - One-click GUI Anki CSV/TXT deck importer + inline "+ Add Card" creator
   *   - Human-authored *Loci* companion selector & live reactions
   */
  import { onMount } from 'svelte';
  import {
    addCustomFlashcard,
    listPracticeCards,
    pickAndImportDeckFile,
    recordEvent
  } from './api.js';
  import DialogueBeatSandbox from './DialogueBeatSandbox.svelte';

  let { lociWorld = { characters: [], storyBeats: [] }, onStreakUpdated = () => {} } = $props();

  let practiceMode = $state('flashcards'); // 'flashcards' | 'beats'
  let allCards = $state([]);
  let selectedDeckFilter = $state('all');
  let dueOnly = $state(false);
  let selectedCharIdx = $state(0);
  let currentIndex = $state(0);
  let revealed = $state(false);
  let lastReaction = $state('');
  let statusNotice = $state('');

  // Inline "+ Add Card" form state
  let showAddForm = $state(false);
  let newDeckTitle = $state('My Study Deck');
  let newFront = $state('');
  let newBack = $state('');
  let newNotes = $state('');

  const characters = $derived(
    lociWorld.characters && lociWorld.characters.length > 0
      ? lociWorld.characters
      : [
          {
            name: 'Marta',
            role: 'Bakery Owner',
            greeting: 'Morgen! Ready to practice a few questions?'
          }
        ]
  );
  const companion = $derived(characters[selectedCharIdx] || characters[0]);

  // Distinct courses/decks available in the filter dropdown
  const deckOptions = $derived.by(() => {
    const map = new Map();
    for (const c of allCards) {
      if (!map.has(c.courseId)) {
        map.set(c.courseId, {
          id: c.courseId,
          title: c.courseTitle,
          sourceType: c.sourceType
        });
      }
    }
    return Array.from(map.values());
  });

  // Active filtered card list
  const cards = $derived.by(() => {
    return allCards.filter((c) => {
      if (selectedDeckFilter !== 'all' && c.courseId !== selectedDeckFilter) return false;
      if (dueOnly && !c.isDue) return false;
      return true;
    });
  });

  // Reset cursor safely when filter changes
  $effect(() => {
    selectedDeckFilter;
    dueOnly;
    if (currentIndex >= cards.length) {
      currentIndex = 0;
      revealed = false;
    }
  });

  const activeCard = $derived(cards[currentIndex] || null);
  const dueCount = $derived(allCards.filter((c) => c.isDue).length);
  const newCount = $derived(allCards.filter((c) => (c.reps || 0) === 0).length);
  const masteredCount = $derived(allCards.filter((c) => (c.stabilityDays || 0) >= 14).length);

  async function loadCards() {
    allCards = (await listPracticeCards()) || [];
    currentIndex = 0;
    revealed = false;
  }

  async function submitRating(rating, label) {
    if (!activeCard) return;
    const outcome = rating >= 3 ? 'pass' : 'fail';
    const updatedStreak = await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'reviewed',
      modality: 'reading',
      target: {
        courseId: activeCard.courseId,
        lessonId: activeCard.lessonId,
        itemId: activeCard.cardKey,
        platform: 'anamnesis-fsrs',
        title: activeCard.question
      },
      evaluations: [
        {
          concept: activeCard.cardKey,
          outcome,
          fsrsRating: rating
        }
      ],
      result: {
        score: outcome === 'pass' ? 1.0 : 0.0,
        durationSec: 15,
        graded: true
      }
    });

    if (updatedStreak) onStreakUpdated(updatedStreak);
    lastReaction =
      outcome === 'pass'
        ? `${companion.name}: "Stark! Marked '${label}' — scheduled your next review."`
        : `${companion.name}: "Kein Problem! We'll bring that one back soon."`;

    revealed = false;
    if (currentIndex < cards.length - 1) {
      currentIndex++;
    } else {
      await loadCards();
    }
  }

  async function handleAddCard(event) {
    event.preventDefault();
    if (!newFront.trim() || !newBack.trim()) return;
    try {
      const count = await addCustomFlashcard(
        newDeckTitle.trim() || 'My Study Deck',
        newFront.trim(),
        newBack.trim(),
        newNotes.trim()
      );
      statusNotice = `Added card to "${newDeckTitle.trim() || 'My Study Deck'}" (${count} total cards).`;
      newFront = '';
      newBack = '';
      newNotes = '';
      showAddForm = false;
      await loadCards();
    } catch (err) {
      statusNotice = `Could not save card: ${err}`;
    }
  }

  async function handleImportDeck() {
    statusNotice = '';
    try {
      const res = await pickAndImportDeckFile();
      if (!res) return;
      statusNotice = `Imported ${res.importedCount} new card(s) into "${res.deckTitle}" (${res.totalCardsInDeck} total)!`;
      await loadCards();
      selectedDeckFilter = `deck:${res.deckId}`;
    } catch (err) {
      statusNotice = `Import failed: ${err}`;
    }
  }

  /** Keyboard shortcuts: Space/Enter reveals; 1-4 rates card when revealed. */
  function handleKeydown(event) {
    if (practiceMode !== 'flashcards' || showAddForm || !activeCard) return;
    const tag = (event.target && event.target.tagName) || '';
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;

    if (!revealed && (event.code === 'Space' || event.code === 'Enter')) {
      event.preventDefault();
      revealed = true;
    } else if (revealed) {
      if (event.key === '1') submitRating(1, 'Again');
      else if (event.key === '2') submitRating(2, 'Hard');
      else if (event.key === '3') submitRating(3, 'Good');
      else if (event.key === '4') submitRating(4, 'Easy');
    }
  }

  onMount(loadCards);
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="practice-wrap">
  <!-- Loci Companion Header -->
  <div class="card character-banner">
    <div class="avatar">{companion.name.slice(0, 1)}</div>
    <div class="char-copy">
      <div class="char-name">
        <strong>{companion.name}</strong>
        <span class="badge">{companion.role || 'Loci Companion'}</span>
        {#if companion.cefrLevel}
          <span class="badge ok">{companion.cefrLevel}</span>
        {/if}
      </div>
      <div class="muted">
        "{lastReaction || companion.greeting || 'Let us review your cards together.'}"
      </div>
    </div>
    {#if characters.length > 1}
      <select
        class="char-select"
        aria-label="Choose Loci Companion"
        bind:value={selectedCharIdx}
      >
        {#each characters as ch, i}
          <option value={i}>{ch.name}</option>
        {/each}
      </select>
    {/if}
  </div>

  <!-- Mode Toggle (Flashcards default | Dialogue Beats sandbox) -->
  <div class="practice-mode-bar">
    <button
      type="button"
      class={practiceMode === 'flashcards' ? 'small' : 'secondary small'}
      onclick={() => (practiceMode = 'flashcards')}
    >
      🗂 Flashcards
    </button>
    <button
      type="button"
      class={practiceMode === 'beats' ? 'small' : 'secondary small'}
      onclick={() => (practiceMode = 'beats')}
    >
      💬 Dialogue Beats
    </button>
  </div>

  {#if practiceMode === 'beats'}
    <DialogueBeatSandbox {lociWorld} {onStreakUpdated} />
  {:else}
  <!-- FSRS Summary Stats + Deck Controls -->
  <div class="card controls-bar">
    <div class="fsrs-pills">
      <span class="pill due"><strong>{dueCount}</strong> Due</span>
      <span class="pill"><strong>{newCount}</strong> New</span>
      <span class="pill ok"><strong>{masteredCount}</strong> Mastered</span>
      <span class="pill"><strong>{allCards.length}</strong> Total</span>
    </div>

    <div class="deck-actions">
      <select class="deck-select" aria-label="Filter by course or deck" bind:value={selectedDeckFilter}>
        <option value="all">All Courses &amp; Decks ({allCards.length})</option>
        {#each deckOptions as d}
          <option value={d.id}>
            {d.sourceType === 'deck' ? '🗂 ' : '📚 '}{d.title}
          </option>
        {/each}
      </select>

      <label class="due-toggle">
        <input type="checkbox" bind:checked={dueOnly} />
        <span>Due only</span>
      </label>

      <button type="button" class="secondary small" onclick={() => (showAddForm = !showAddForm)}>
        {showAddForm ? 'Close' : '+ New Card'}
      </button>
      <button type="button" class="secondary small" onclick={handleImportDeck}>
        Import Anki CSV/TXT…
      </button>
    </div>
  </div>

  {#if statusNotice}
    <div class="card notice-ok">{statusNotice}</div>
  {/if}

  <!-- Inline "+ New Card" Form -->
  {#if showAddForm}
    <form class="card add-form" onsubmit={handleAddCard}>
      <h3>Create Flashcard</h3>
      <label>
        <span class="field-label">Deck Name</span>
        <input type="text" bind:value={newDeckTitle} placeholder="e.g. German Vocabulary" required />
      </label>
      <label>
        <span class="field-label">Front (Prompt / Question)</span>
        <textarea rows="2" bind:value={newFront} placeholder="e.g. das Brot" required></textarea>
      </label>
      <label>
        <span class="field-label">Back (Answer)</span>
        <textarea rows="2" bind:value={newBack} placeholder="e.g. the bread (neuter)" required></textarea>
      </label>
      <label>
        <span class="field-label">Notes (Optional)</span>
        <input type="text" bind:value={newNotes} placeholder="e.g. Marta sells fresh Brötchen!" />
      </label>
      <div class="form-btns">
        <button type="submit">Save Flashcard</button>
        <button type="button" class="secondary" onclick={() => (showAddForm = false)}>Cancel</button>
      </div>
    </form>
  {/if}

  <!-- Active Flashcard Stage -->
  {#if !activeCard}
    <div class="card">
      {#if dueOnly && allCards.length > 0}
        <h3>All caught up for now! 🎉</h3>
        <p class="muted">
          You have no due cards in this filter. Uncheck <strong>Due only</strong> to practice ahead,
          or import another Anki deck.
        </p>
        <button class="secondary small" onclick={() => (dueOnly = false)}>Show All Cards</button>
      {:else}
        <h3>No flashcards ready yet</h3>
        <p class="muted">
          Archive a graded course quiz with the Firefox extension, click <strong>+ New Card</strong>,
          or use <strong>Import Anki CSV/TXT…</strong> to load your existing decks!
        </p>
        <button class="secondary small" onclick={loadCards}>Scan Archive for Cards</button>
      {/if}
    </div>
  {:else}
    <div class="card flashcard">
      <div class="card-meta-row">
        <span class="badge">
          {activeCard.sourceType === 'deck' ? '🗂 ' : '📚 '}{activeCard.courseTitle}
        </span>
        <span class="muted">
          Card {currentIndex + 1} of {cards.length}
          {#if activeCard.stabilityDays > 0}
            · Stability {activeCard.stabilityDays.toFixed(1)}d
          {:else}
            · New
          {/if}
        </span>
      </div>

      <h2 class="prompt">{activeCard.question}</h2>

      {#if !revealed}
        <div class="reveal-row">
          <button data-gp-reveal="true" onclick={() => (revealed = true)}>Reveal Answer</button>
          <span class="muted shortcut-hint">Press Space</span>
        </div>
      {:else}
        <div class="answer-box">
          <div class="answer-label">Answer</div>
          <div class="answer-value">{activeCard.answer}</div>
          {#if activeCard.feedback}
            <div class="muted feedback-note">
              <strong>Notes:</strong> {activeCard.feedback}
            </div>
          {/if}
        </div>

        <div class="rating-row">
          <button class="secondary rate-again" data-gp-rate="1" onclick={() => submitRating(1, 'Again')}>1 · Again</button>
          <button class="secondary rate-hard" data-gp-rate="2" onclick={() => submitRating(2, 'Hard')}>2 · Hard</button>
          <button class="rate-good" data-gp-rate="3" onclick={() => submitRating(3, 'Good')}>3 · Good</button>
          <button class="secondary rate-easy" data-gp-rate="4" onclick={() => submitRating(4, 'Easy')}>4 · Easy</button>
        </div>
        <div class="muted shortcut-hint" style="margin-top:0.5rem;">
          Tip: Press keys 1–4 to rate rapidly
        </div>
      {/if}
    </div>
  {/if}
  {/if}
</div>

<style>
  .practice-mode-bar {
    display: flex;
    gap: 0.45rem;
    margin-bottom: 0.85rem;
  }

  .practice-wrap {
    max-width: 780px;
    margin: 0 auto;
  }

  .character-banner {
    display: flex;
    align-items: center;
    gap: 1rem;
    border-left: 4px solid var(--accent);
  }

  .char-copy {
    flex: 1;
  }

  .char-select,
  .deck-select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 0.35rem 0.55rem;
    font-size: 0.85rem;
  }

  .avatar {
    width: 48px;
    height: 48px;
    border-radius: 50%;
    background: var(--accent-strong);
    color: #fff;
    font-size: 1.35rem;
    font-weight: 800;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .char-name {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    margin-bottom: 0.2rem;
  }

  .controls-bar {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .fsrs-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  .pill {
    font-size: 0.82rem;
    padding: 0.22rem 0.6rem;
    border-radius: 999px;
    background: var(--hover);
    border: 1px solid var(--border);
  }

  .pill.due {
    border-color: var(--accent);
    color: var(--accent);
  }

  .pill.ok {
    border-color: var(--ok);
    color: var(--ok);
  }

  .deck-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
  }

  .due-toggle {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.85rem;
    cursor: pointer;
    padding: 0 0.25rem;
  }

  .notice-ok {
    border-color: var(--ok);
    color: var(--ok);
  }

  .add-form {
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
  }

  .add-form h3 {
    margin: 0;
  }

  .add-form label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .field-label {
    font-size: 0.82rem;
    color: var(--muted);
    font-weight: 600;
  }

  .add-form input,
  .add-form textarea {
    width: 100%;
    padding: 0.5rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-family: inherit;
    font-size: 0.92rem;
  }

  .form-btns {
    display: flex;
    gap: 0.5rem;
  }

  .flashcard {
    position: relative;
    overflow: hidden;
    padding: 1.75rem;
    border-color: var(--border-glow);
  }

  .flashcard::before {
    content: '';
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 3px;
    background: var(--grad-bar);
  }

  .card-meta-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-bottom: 1.15rem;
  }

  .prompt {
    margin: 0 0 1.4rem;
    font-size: 1.38rem;
    line-height: 1.42;
    white-space: pre-wrap;
  }

  .reveal-row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .shortcut-hint {
    font-size: 0.8rem;
  }

  .answer-box {
    background: rgba(23, 232, 226, 0.08);
    border: 1px solid rgba(23, 232, 226, 0.28);
    border-left: 4px solid var(--cyan);
    border-radius: 10px;
    padding: 1rem 1.15rem;
    margin-bottom: 1.15rem;
  }

  .answer-label {
    font-size: 0.74rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--cyan);
    font-weight: 800;
  }

  .answer-value {
    font-size: 1.2rem;
    font-weight: 750;
    margin-top: 0.25rem;
    white-space: pre-wrap;
  }

  .feedback-note {
    margin-top: 0.6rem;
    white-space: pre-wrap;
  }

  .rating-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.55rem;
  }

  .rate-again {
    border-color: rgba(255, 107, 157, 0.45);
    color: var(--err);
  }

  .rate-hard {
    border-color: rgba(255, 209, 102, 0.45);
    color: var(--warn);
  }

  .rate-easy {
    border-color: rgba(204, 0, 255, 0.45);
    color: var(--purple);
  }
</style>
