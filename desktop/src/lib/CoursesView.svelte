<script>
  /**
   * CoursesView.svelte — Offline SPEC v1.1 Course Library & Lesson Player.
   *
   * Reads archived courses directly from `<archiveRoot>/courses/<slug>/`
   * (playing local `.mp4` + `.vtt` subtitles, rendering `lesson.md`, and logging
   * completion LearningEvents directly to `state/events.jsonl`).
   */
  import {
    getCourse,
    getLessonMarkdown,
    getQuiz,
    recordEvent,
    resolveAssetPath,
    toMediaUrl
  } from './api.js';

  let { courses = [], lociWorld = { characters: [] }, onRefresh = () => {} } = $props();

  let selectedCourse = $state(null);
  let activeMod = $state(null);
  let activeLesson = $state(null);
  let videoUrl = $state('');
  let captionUrl = $state('');
  let lessonNotes = $state('');
  let activeQuiz = $state(null);
  let statusBanner = $state('');

  const companion = $derived((lociWorld.characters && lociWorld.characters[0]) || null);

  async function openCourse(courseId) {
    statusBanner = '';
    const manifest = await getCourse(courseId);
    selectedCourse = manifest;
    const firstMod = manifest.modules && manifest.modules[0];
    const firstLesson = firstMod && firstMod.lessons && firstMod.lessons[0];
    if (firstMod && firstLesson) {
      await selectLesson(firstMod, firstLesson);
    }
  }

  async function selectLesson(mod, lesson) {
    activeMod = mod;
    activeLesson = lesson;
    videoUrl = '';
    captionUrl = '';
    lessonNotes = '';
    activeQuiz = null;
    statusBanner = '';

    const courseId = selectedCourse.id;
    const base = `${mod.id}/${lesson.id}`;
    const assets = lesson.assets || [];

    const vid = assets.find((a) => a.type === 'video' && a.status === 'archived' && a.file);
    if (vid) {
      const abs = await resolveAssetPath(courseId, `${base}/${vid.file}`);
      videoUrl = toMediaUrl(abs);
    }

    const cap = assets.find((a) => a.type === 'captions' && a.status === 'archived' && a.file);
    if (cap) {
      const abs = await resolveAssetPath(courseId, `${base}/${cap.file}`);
      captionUrl = toMediaUrl(abs);
    }

    lessonNotes = await getLessonMarkdown(courseId, mod.id, lesson.id).catch(() => '');

    const quizAsset = assets.find((a) => a.type === 'quiz' && a.status === 'archived' && a.file);
    if (quizAsset) {
      activeQuiz = await getQuiz(courseId, `${base}/${quizAsset.file}`).catch(() => null);
    }
  }

  async function markLessonComplete() {
    if (!selectedCourse || !activeMod || !activeLesson) return;
    await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'completed',
      modality: 'reading',
      target: {
        courseId: selectedCourse.id,
        lessonId: `${activeMod.id}/${activeLesson.id}`,
        platform: selectedCourse.sourcePlatform || 'local',
        title: activeLesson.title
      },
      evaluations: [],
      result: { durationSec: 60 },
      dedupeKey: `desktop_complete:${selectedCourse.id}/${activeMod.id}/${activeLesson.id}:${new Date().toISOString().slice(0, 10)}`
    });
    statusBanner = `Marked "${activeLesson.title}" complete — streak updated!`;
    onRefresh();
  }
</script>

{#if !selectedCourse}
  <div class="library-header">
    <div>
      <h2>Your Offline Courses</h2>
      <p class="muted">
        Courses archived with the Anamnesis Firefox extension appear here automatically.
      </p>
    </div>
    <button class="secondary small" onclick={onRefresh}>Refresh Folder</button>
  </div>

  {#if companion}
    <div class="card companion-strip">
      <strong>{companion.name}</strong> ({companion.role}):
      <span class="muted">"{companion.greeting || 'Ready to learn something new today?'}"</span>
    </div>
  {/if}

  {#if courses.length === 0}
    <div class="card">
      <h3>No courses found in your archive folder yet</h3>
      <p class="muted">
        Download any Thinkific lesson or course with the Firefox extension, or point Anamnesis to your
        existing archive folder in the <strong>Streaks &amp; Sync</strong> tab.
      </p>
    </div>
  {:else}
    <div class="course-grid">
      {#each courses as c}
        <button class="course-card" onclick={() => openCourse(c.id)}>
          {#if c.logoPath}
            <img class="course-logo" src={toMediaUrl(c.logoPath)} alt={c.title} />
          {/if}
          <div class="course-title">{c.title}</div>
          <div class="muted">{c.modulesCount} modules · {c.lessonsCount} lessons</div>
        </button>
      {/each}
    </div>
  {/if}
{:else}
  <div class="player-topbar">
    <button class="secondary small" onclick={() => (selectedCourse = null)}>← All Courses</button>
    <strong>{selectedCourse.title}</strong>
    {#if activeLesson}
      <button class="small" onclick={markLessonComplete}>✓ Mark Lesson Complete</button>
    {/if}
  </div>

  {#if statusBanner}
    <div class="card status-ok">{statusBanner}</div>
  {/if}

  <div class="player-layout">
    <aside class="sidebar">
      {#each selectedCourse.modules || [] as mod}
        <details class="mod-box" open>
          <summary>{mod.title}</summary>
          {#each mod.lessons || [] as lesson}
            <button
              class="lesson-row"
              class:active={activeLesson && activeLesson.id === lesson.id}
              onclick={() => selectLesson(mod, lesson)}
            >
              {lesson.title}
            </button>
          {/each}
        </details>
      {/each}
    </aside>

    <section class="lesson-pane">
      {#if activeLesson}
        <h2>{activeLesson.title}</h2>

        {#if videoUrl}
          <div class="card">
            <video controls playsinline src={videoUrl}>
              {#if captionUrl}
                <track kind="subtitles" label="Subtitles" src={captionUrl} default />
              {/if}
            </video>
          </div>
        {/if}

        {#if activeQuiz}
          <div class="card">
            <h3>Lesson Quiz: {activeQuiz.meta.title}</h3>
            <p class="muted">
              {activeQuiz.questions.length} item(s) archived ({activeQuiz.meta.graded ? 'Answer keys ready' : 'Ungraded'}).
              Practice these as Loci character flashcards in the <strong>Practice &amp; Flashcards</strong> tab!
            </p>
          </div>
        {/if}

        {#if lessonNotes}
          <div class="card">
            <h3>Lesson Notes &amp; Transcript</h3>
            <pre class="notes-pre">{lessonNotes}</pre>
          </div>
        {/if}
      {/if}
    </section>
  </div>
{/if}

<style>
  .library-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 1rem;
  }

  .library-header h2 {
    margin: 0;
  }

  .companion-strip {
    border-left: 4px solid var(--accent);
  }

  .course-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(260px, 1fr));
    gap: 1rem;
  }

  .course-card {
    text-align: left;
    background: var(--card);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .course-card:hover {
    border-color: var(--accent);
  }

  .course-logo {
    max-height: 44px;
    max-width: 160px;
    object-fit: contain;
    margin-bottom: 0.25rem;
  }

  .course-title {
    font-size: 1rem;
    font-weight: 700;
  }

  .player-topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 1rem;
  }

  .status-ok {
    border-color: var(--ok);
    color: var(--ok);
  }

  .player-layout {
    display: grid;
    grid-template-columns: 290px 1fr;
    gap: 1.25rem;
  }

  .sidebar {
    max-height: 75vh;
    overflow-y: auto;
  }

  .mod-box {
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 8px;
    margin-bottom: 0.65rem;
    padding: 0.4rem;
  }

  .mod-box summary {
    cursor: pointer;
    font-weight: 600;
    padding: 0.35rem 0.5rem;
    font-size: 0.88rem;
  }

  .lesson-row {
    width: 100%;
    text-align: left;
    background: transparent;
    color: var(--text);
    padding: 0.45rem 0.6rem;
    font-weight: 400;
    font-size: 0.85rem;
    border-radius: 5px;
  }

  .lesson-row:hover {
    background: var(--hover);
  }

  .lesson-row.active {
    background: var(--accent-soft);
    font-weight: 600;
  }

  video {
    width: 100%;
    max-height: 480px;
    border-radius: 6px;
    background: #000;
  }

  .notes-pre {
    white-space: pre-wrap;
    font-family: inherit;
    font-size: 0.92rem;
    margin: 0;
  }
</style>
