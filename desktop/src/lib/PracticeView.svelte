<script>
  /**
   * PracticeView.svelte — Character-Led FSRS Spaced-Repetition Flashcards.
   *
   * Brings human-authored *Loci* characters from `world/loci/characters/` right into
   * daily review: Marta (or any companion you add) presents due flashcards pulled
   * from your archived quizzes and reacts as you rate your recall (FSRS 1–4).
   */
  import { onMount } from 'svelte';
  import { listPracticeCards, recordEvent } from './api.js';

  let { lociWorld = { characters: [] }, onStreakUpdated = () => {} } = $props();

  let cards = $state([]);
  let currentIndex = $state(0);
  let revealed = $state(false);
  let lastReaction = $state('');

  const companion = $derived((lociWorld.characters && lociWorld.characters[0]) || {
    name: 'Marta',
    role: 'Bakery Owner',
    greeting: 'Morgen! Ready to practice a few questions?'
  });

  const activeCard = $derived(cards[currentIndex] || null);
  const dueCount = $derived(cards.filter((c) => c.isDue).length);

  async function loadCards() {
    cards = (await listPracticeCards()) || [];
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
        ? `${companion.name}: "Stark! Marked '${label}' — FSRS scheduled your next review."`
        : `${companion.name}: "Kein Problem! We'll bring that one back soon."`;

    revealed = false;
    if (currentIndex < cards.length - 1) {
      currentIndex++;
    } else {
      await loadCards();
    }
  }

  onMount(loadCards);
</script>

<div class="practice-wrap">
  <div class="card character-banner">
    <div class="avatar">{companion.name.slice(0, 1)}</div>
    <div>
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
  </div>

  {#if !activeCard}
    <div class="card">
      <h3>No flashcards ready yet</h3>
      <p class="muted">
        Archive any course quiz with answer keys (via the Firefox extension on View Score) and your
        FSRS flashcards will appear here automatically!
      </p>
      <button class="secondary small" onclick={loadCards}>Scan Archive for Cards</button>
    </div>
  {:else}
    <div class="card flashcard">
      <div class="card-meta-row">
        <span class="badge">{activeCard.courseTitle}</span>
        <span class="muted">
          Card {currentIndex + 1} of {cards.length} · {dueCount} due
        </span>
      </div>

      <h2 class="prompt">{activeCard.question}</h2>

      {#if !revealed}
        <button onclick={() => (revealed = true)}>Reveal Answer</button>
      {:else}
        <div class="answer-box">
          <div class="answer-label">Answer</div>
          <div class="answer-value">{activeCard.answer}</div>
          {#if activeCard.feedback}
            <div class="muted" style="margin-top:0.5rem;">
              <strong>Teacher Notes:</strong> {activeCard.feedback}
            </div>
          {/if}
        </div>

        <div class="rating-row">
          <button class="secondary" onclick={() => submitRating(1, 'Again')}>1 · Again</button>
          <button class="secondary" onclick={() => submitRating(2, 'Hard')}>2 · Hard</button>
          <button onclick={() => submitRating(3, 'Good')}>3 · Good</button>
          <button onclick={() => submitRating(4, 'Easy')}>4 · Easy</button>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .practice-wrap {
    max-width: 760px;
    margin: 0 auto;
  }

  .character-banner {
    display: flex;
    align-items: center;
    gap: 1rem;
    border-left: 4px solid var(--accent);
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

  .flashcard {
    padding: 1.5rem;
  }

  .card-meta-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 1rem;
  }

  .prompt {
    margin: 0 0 1.25rem;
    font-size: 1.3rem;
  }

  .answer-box {
    background: var(--hover);
    border-left: 4px solid var(--ok);
    border-radius: 8px;
    padding: 0.9rem 1rem;
    margin-bottom: 1rem;
  }

  .answer-label {
    font-size: 0.78rem;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--ok);
    font-weight: 700;
  }

  .answer-value {
    font-size: 1.15rem;
    font-weight: 700;
    margin-top: 0.2rem;
  }

  .rating-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
</style>
