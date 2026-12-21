<script>
  /**
   * DialogueBeatSandbox.svelte — Multi-Subject Conversations View (Batch 3).
   *
   * Supports BOTH:
   *   1. Scripted Quest Scene (0-LLM human-authored beats + recorded audio -> Rung-1 anchors &
   *      community bridges -> opt-in local LLM GM railroading when enabled)
   *   2. Open Character Practice (grounded in 1-hop character relationships & off-screen arcs)
   *
   * Includes multi-subject fixtures (Language AND Blender/3D Modeling Workbench), native mic
   * capture button, creator-gap inbox logging, and a Post-Session Debrief with cited Teacher Clips
   * and 1-click "+ Add to FSRS Deck".
   */
  import { onDestroy, onMount } from 'svelte';
  import {
    addCustomFlashcard,
    createObsidianStubFromSignal,
    finishConversationDebrief,
    getCharacterSocialContext,
    getCommunityBridgePack,
    getLlmBridgeStatus,
    getLlmDownloadProgress,
    getNativeMicLiveStatus,
    getOnnxRuntimeStatus,
    getProsodyReferenceAudio,
    getSpeechDownloadProgress,
    installLocalLlmPreset,
    installLocalSpeechPack,
    isTauriRuntime,
    listCreatorSignals,
    listPracticeScenarios,
    logCreatorSignal,
    promoteDetourToCommunityBridge,
    recordEvent,
    releaseNativeMic,
    runConversationTurn,
    saveLlmBridgeSettings,
    startNativeMicRecording,
    stopLocalLlmSidecar,
    stopNativeMicRecording,
    syncCommunityBridgePacks,
    toMediaUrl,
    toggleCreatorSignalShare,
    transcribeConversationAudio,
    warmNativeMic,
    warmSpeechRuntime
  } from './api.js';
  import { languageIsoFromUdc, toBcp47, VOICE_LANGUAGES } from './languages.js';

  let {
    lociWorld = { storyBeats: [], characters: [] },
    nativeLanguage = 'en',
    onStreakUpdated = () => {},
    onJumpToLesson = null,
    initialScenarioId = '',
    subjectFilter = 'all'
  } = $props();

  const TEST_FIXTURES = [
    {
      id: 'fixture-terrace-bakery',
      label: '[UI Test Fixture] Terrace Bakery — Marta & Lukas (A1 German)',
      subjectWing: 'languages',
      udcCode: '811.112.2',
      language: 'de',
      level: 'A1',
      characterId: 'marta',
      characterName: 'Marta',
      voiceStyle: 'fem',
      characterSummary: 'Warm neighborhood baker who speaks clear A1 German.',
      socialFallback: {
        currentOffscreenArc: 'Preparing a sourdough showcase for the weekend market.',
        neighbors: [
          {
            name: 'Lukas',
            bond: 'Brother',
            feelings: 'Proud of his sound mixes, worries he skips sleep.',
            currentOffscreenArc: 'Recording rain-garden ambiance for an open film short.'
          }
        ]
      },
      isFixture: true,
      concepts: ['de:vocab:brötchen', 'de:grammar:polite-request'],
      activity: {
        id: 'fixture-terrace-bakery',
        kind: 'activity.quest',
        scenes: [
          {
            kind: 'beat',
            id: 'opening',
            speaker: 'Marta',
            line: 'Guten Morgen! Willkommen in der Bäckerei. Was darf es heute sein?',
            anchors: [
              {
                next: 'ask-quantity',
                intent: 'Greet and ask to buy bread or rolls',
                examples: [
                  'Ich möchte ein Brötchen, bitte.',
                  'Ein Brötchen, bitte.',
                  'Ich hätte gern Brötchen.',
                  'Zwei Brote, bitte.',
                  'Hallo, ich möchte Brot kaufen.'
                ],
                button: 'Ich hätte gern frische Brötchen, bitte.'
              },
              {
                next: 'just-browsing',
                intent: 'Politely say they are just looking or leaving',
                examples: ['Ich schaue nur, danke.', 'Nur gucken, danke.', 'Tschüss!'],
                button: 'Ich schaue mich nur um, danke!'
              }
            ]
          },
          {
            kind: 'beat',
            id: 'ask-quantity',
            speaker: 'Marta',
            line: 'Sehr gern—frisch aus dem Ofen! Wie viele Brötchen darf ich einpacken?',
            anchors: [
              {
                next: 'end',
                intent: 'Order a number of rolls and thank the baker',
                examples: ['Drei Brötchen, bitte.', 'Vier Stück, danke!', 'Zwei bitte.'],
                button: 'Drei Brötchen, bitte. Danke schön!'
              }
            ]
          },
          {
            kind: 'beat',
            id: 'just-browsing',
            speaker: 'Marta',
            line: 'Kein Problem! Nimm dir Zeit und sag einfach Bescheid, wenn du etwas brauchst.',
            next: 'end'
          },
          { kind: 'end', id: 'end' }
        ]
      },
      bridges: [
        {
          sceneId: 'opening',
          detourIntent: 'Ask if card payment is accepted',
          sampleUtterances: ['Kann ich mit Karte zahlen?', 'Akzeptieren Sie Karte?', 'Geht Kartenzahlung?'],
          embeddingQ8: [],
          reply: 'Natürlich, Karte geht ohne Problem! Welche Brötchen darf ich dir einpacken?',
          nextScene: 'ask-quantity',
          author: 'ui-fixture',
          origin: 'user'
        }
      ]
    },
    {
      id: 'fixture-blender-workbench',
      label: '[UI Test Fixture] 3D Workbench Check-In — Kira (Blender 004.9)',
      subjectWing: 'computing',
      udcCode: '004.9',
      language: 'en',
      level: 'Beginner',
      characterId: 'kira',
      characterName: 'Kira',
      voiceStyle: 'fem',
      characterSummary: 'Patient 3D modeling mentor who focuses on clean topology and non-destructive modifiers.',
      socialFallback: {
        currentOffscreenArc: 'Kitbashing modular lantern brackets for the Solarpunk Garden.',
        neighbors: [
          {
            name: 'Devon',
            bond: 'Collaborator',
            feelings: 'Energized by Devon’s shader lighting tests; disagrees slightly on bevel widths.',
            currentOffscreenArc: 'Tuning dusk skylight rigs in Godot 4.8.'
          }
        ]
      },
      isFixture: true,
      concepts: ['3d:modeling:extrude', '3d:modeling:bevel', '3d:modeling:modifier'],
      activity: {
        id: 'fixture-blender-workbench',
        kind: 'activity.quest',
        scenes: [
          {
            kind: 'beat',
            id: 'opening',
            speaker: 'Kira',
            line: 'Hey! Before we apply that Subdivision modifier, how would you sharpen a table edge in Edit Mode?',
            anchors: [
              {
                next: 'next-step',
                intent: 'Mention adding a loop cut (Ctrl+R) or bevel (Ctrl+B)',
                examples: ['Add a loop cut with Ctrl+R', 'Use bevel Ctrl+B', 'Support loops or bevel modifier'],
                button: 'I would add a loop cut with Ctrl+R or a slight bevel.'
              }
            ]
          },
          {
            kind: 'beat',
            id: 'next-step',
            speaker: 'Kira',
            line: 'Nice call! Keeping a non-destructive Bevel modifier makes iterating on the garden lantern so much faster.',
            next: 'end'
          },
          { kind: 'end', id: 'end' }
        ]
      },
      bridges: [
        {
          sceneId: 'opening',
          detourIntent: 'Ask about applying scale first',
          sampleUtterances: ['Should I apply scale?', 'Ctrl+A apply scale', 'Why is my bevel uneven?'],
          embeddingQ8: [],
          reply: 'Always hit Ctrl+A to apply Scale before beveling! Now—which tool tightens that edge?',
          nextScene: 'next-step',
          author: 'ui-fixture',
          origin: 'user'
        }
      ]
    }
  ];

  function wingForUdc(code) {
    const u = String(code || '').trim();
    if (u.startsWith('811') || u.startsWith('81')) return 'languages';
    if (u.startsWith('004') || u.startsWith('00')) return 'computing';
    if (u.startsWith('7')) return 'arts';
    if (u.startsWith('5') || u.startsWith('6')) return 'science';
    return 'all';
  }

  let backendScenarios = $state([]);

  const allScenarios = $derived.by(() => {
    if (backendScenarios.length > 0) {
      const mapped = backendScenarios.map((sc) => ({
        ...sc,
        isFixture: false,
        socialFallback: null
      }));
      return [...mapped, ...TEST_FIXTURES];
    }
    const out = [];
    for (const beat of lociWorld.storyBeats || []) {
      if (beat && beat.activity && Array.isArray(beat.activity.scenes) && beat.activity.scenes.length > 0) {
        const firstChar = (beat.characters || [])[0] || '';
        const charObj = (lociWorld.characters || []).find((c) => c.id === firstChar || c.name === firstChar);
        out.push({
          id: beat.id,
          origin: 'vault',
          label: `${beat.title} (Vault)`,
          subjectWing: wingForUdc(beat.udcCode),
          udcCode: beat.udcCode || '',
          language: languageIsoFromUdc(beat.udcCode, nativeLanguage),
          level: charObj?.cefrLevel || '',
          venue: beat.location || '',
          characterId: charObj?.id || firstChar || 'companion',
          characterName: charObj?.name || firstChar || 'Companion',
          characterSummary: charObj?.role || '',
          socialFallback: null,
          isFixture: false,
          concepts: beat.triggerConcepts || [],
          activity: beat.activity,
          bridges: []
        });
      }
    }
    return [...out, ...TEST_FIXTURES];
  });

  const scenarios = $derived.by(() => {
    if (!subjectFilter || subjectFilter === 'all') return allScenarios;
    const filtered = allScenarios.filter((s) => s.subjectWing === subjectFilter || s.subjectWing === 'all');
    return filtered.length > 0 ? filtered : allScenarios;
  });

  let convoMode = $state('quest_railroad'); // 'quest_railroad' | 'open_practice'
  let interactionMode = $state('text'); // 'text' | 'voice_call'
  let showCallCaptions = $state(true);
  let selectedScenarioId = $state('fixture-terrace-bakery');
  let sessionId = $state(`sess-${Date.now()}`);
  let currentSceneId = $state('opening');
  let transcript = $state([]);
  let inputText = $state('');
  let showHints = $state(false);
  let showSignals = $state(false);
  let showSocial = $state(false);
  let showLlm = $state(false);
  let showVoices = $state(false);
  let voiceStatus = $state(null);
  let addVoiceLang = $state('en');
  let selectedSpeechTier = $state('auto');
  let installingVoice = $state(false);
  let voiceNotice = $state('');
  let busy = $state(false);
  let recordingMic = $state(false);
  let transcribingMic = $state(false);
  let speakingCharacter = $state(false);
  let needsSttBanner = $state(false);
  let liveSpeechProgress = $state(null);
  let lastDetour = $state(null);
  let flaggedGaps = $state([]);
  let creatorSignals = $state([]);
  let signalStatus = $state('');
  let socialContext = $state(null);
  let debrief = $state(null);
  let buildingDebrief = $state(false);
  let persistedBridges = $state([]);
  let showBridgeAuthor = $state(false);
  let draftBridgeReply = $state('');
  let draftBridgeNextScene = $state('');
  let savingBridge = $state(false);
  let addedCardNotice = $state('');
  let activeAudio = null;
  let progressPollTimer = null;
  let sessionEventLogged = false;
  let usedNativeMic = false;
  let autoStopOnPause = $state(true);
  let micLevel = $state(0);
  let micWarm = $state(false);
  let micMeterTimer = null;
  let webSpeechDetected = false;
  let webSilenceMs = 0;
  let webRecordingMs = 0;
  let webNoiseFloor = 0.004;

  // Browser-preview WebAudio/SpeechRecognition fallback internals (used only outside Tauri)
  let audioCtx = null;
  let mediaStream = null;
  let processorNode = null;
  let pcmChunks = [];
  let captureSampleRate = 16000;
  let speechRec = null;
  let speechTranscriptParts = [];

  let llmStatus = $state(null);
  let llmEnabled = $state(false);
  let llmProviderMode = $state('auto');
  let llmSelectedPreset = $state('auto');
  let llmEndpoint = $state('http://127.0.0.1:11434/v1/chat/completions');
  let llmModel = $state('auto');
  let llmAllowComputeBorrow = $state(true);
  let llmInstalling = $state(false);
  let llmProgress = $state(null);
  let llmError = $state('');
  let llmPollTimer = null;

  const activeScenario = $derived(
    scenarios.find((s) => s.id === selectedScenarioId) || scenarios[0]
  );

  const scenesById = $derived.by(() => {
    const map = new Map();
    for (const s of (activeScenario && activeScenario.activity.scenes) || []) {
      map.set(s.id, s);
    }
    return map;
  });

  const currentScene = $derived(scenesById.get(currentSceneId) || null);
  const isEnded = $derived(convoMode === 'quest_railroad' && (!currentScene || currentScene.kind === 'end'));
  const validSceneIds = $derived(
    ((activeScenario && activeScenario.activity.scenes) || []).map((s) => s.id)
  );
  const activeBridges = $derived.by(() => {
    const base = ((activeScenario && activeScenario.bridges) || []).filter(
      (b) => b.sceneId === currentSceneId
    );
    const saved = (persistedBridges || []).filter((b) => b.sceneId === currentSceneId);
    const byKey = new Map();
    for (const b of base) {
      byKey.set(`${b.sceneId}::${String(b.detourIntent || '').toLowerCase()}`, b);
    }
    for (const b of saved) {
      byKey.set(`${b.sceneId}::${String(b.detourIntent || '').toLowerCase()}`, b);
    }
    return [...byKey.values()];
  });

  const displayedSocial = $derived(socialContext || activeScenario?.socialFallback || null);

  $effect(() => {
    if (scenarios.length > 0 && !scenarios.some((s) => s.id === selectedScenarioId)) {
      selectedScenarioId = scenarios[0].id;
      startScenario(scenarios[0]);
    }
  });

  async function refreshSocialContext(scenario) {
    if (!scenario) return;
    const ctx = await getCharacterSocialContext(scenario.characterId).catch(() => null);
    socialContext = ctx || scenario.socialFallback || null;
  }

  const lastCharacterTurn = $derived.by(() => {
    for (let i = transcript.length - 1; i >= 0; i--) {
      if (transcript[i].role === 'character') return transcript[i];
    }
    return null;
  });

  const callState = $derived.by(() => {
    if (recordingMic) return 'listening';
    if (transcribingMic || busy) return 'thinking';
    if (speakingCharacter) return 'speaking';
    return 'idle';
  });

  const callStatusText = $derived.by(() => {
    if (callState === 'listening') return 'Listening… tap Done Speaking (or Space) when finished.';
    if (callState === 'thinking') {
      return transcribingMic ? 'Transcribing locally with Whisper…' : `${activeScenario?.characterName || 'Companion'} is responding…`;
    }
    if (callState === 'speaking') return `${activeScenario?.characterName || 'Companion'} is speaking…`;
    if (isEnded) return 'Call scene complete — view your debrief or restart.';
    return 'Ready — tap Speak (or press Space) to reply naturally.';
  });

  function stopCharacterSpeech() {
    if (activeAudio) {
      activeAudio.pause();
      activeAudio = null;
    }
    if (typeof window !== 'undefined' && window.speechSynthesis) {
      try {
        window.speechSynthesis.cancel();
      } catch (_) {}
    }
    speakingCharacter = false;
  }

  function startSpeechProgressPoll() {
    if (progressPollTimer) return;
    progressPollTimer = setInterval(async () => {
      const p = await getSpeechDownloadProgress().catch(() => null);
      liveSpeechProgress = p;
      if (!p || !p.active) {
        clearInterval(progressPollTimer);
        progressPollTimer = null;
        installingVoice = false;
        if (p?.error) {
          voiceNotice = p.error;
        } else {
          voiceNotice = p?.stage || 'Offline speech pack ready.';
        }
        await refreshVoiceStatus();
        if (voiceStatus?.whisperReady) {
          needsSttBanner = false;
        }
      }
    }, 450);
  }

  async function recordConversationEvent() {
    if (sessionEventLogged || !activeScenario) return;
    sessionEventLogged = true;
    const updated = await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'practiced',
      modality: interactionMode === 'voice_call' ? 'speaking' : 'dialogue',
      target: {
        courseId: activeScenario.isFixture ? 'loci-conversation' : activeScenario.id,
        lessonId: activeScenario.id,
        itemId: sessionId,
        platform: interactionMode === 'voice_call' ? 'anamnesis-voice-call' : 'anamnesis-dialogue',
        title: `${activeScenario.characterName} (${convoMode === 'open_practice' ? 'Open Practice' : 'Quest'})`
      },
      evaluations: [],
      result: {
        durationSec: Math.max(10, transcript.filter((t) => t.role === 'learner').length * 12),
        graded: false
      }
    }).catch(() => null);
    if (updated) onStreakUpdated(updated);
  }

  function startScenario(scenario) {
    if (!scenario) return;
    stopCharacterSpeech();
    sessionId = `sess-${scenario.id}-${Date.now()}`;
    sessionEventLogged = false;
    const first = scenario.activity?.scenes?.[0];
    currentSceneId = first ? first.id : 'end';
    lastDetour = null;
    flaggedGaps = [];
    debrief = null;
    persistedBridges = [];
    showBridgeAuthor = false;
    draftBridgeReply = '';
    draftBridgeNextScene = '';
    signalStatus = '';
    addedCardNotice = '';
    inputText = '';
    getCommunityBridgePack(scenario.id)
      .then((pack) => {
        if (pack && Array.isArray(pack.entries)) {
          persistedBridges = pack.entries;
        }
      })
      .catch(() => null);
    transcript = first && first.kind === 'beat'
      ? [
          {
            role: 'character',
            speaker: first.speaker || scenario.characterName,
            text: first.line,
            audioPath: first.audio || null,
            badge: scenario.isFixture ? 'Scripted Fixture Opening' : 'Vault Beat'
          }
        ]
      : [];
    refreshSocialContext(scenario);
    if (interactionMode === 'voice_call' && first && first.kind === 'beat') {
      speakTurnLine(first.line, first.audio || null);
    }
  }

  async function refreshSignals() {
    creatorSignals = (await listCreatorSignals().catch(() => [])) || [];
  }

  async function refreshLlm() {
    const st = await getLlmBridgeStatus().catch(() => null);
    if (st) {
      llmStatus = st;
      llmEnabled = Boolean(st.config?.enabled);
      llmProviderMode = st.config?.providerMode || 'auto';
      llmSelectedPreset = st.config?.selectedPreset || 'auto';
      llmEndpoint = st.config?.endpointUrl || llmEndpoint;
      llmModel = st.config?.model || 'auto';
      llmAllowComputeBorrow = st.config?.allowPairedComputeBorrow ?? true;
      if (st.downloadProgress?.active) {
        llmProgress = st.downloadProgress;
        startLlmProgressPoll();
      }
    }
  }

  function startLlmProgressPoll() {
    if (llmPollTimer) return;
    llmPollTimer = setInterval(async () => {
      const p = await getLlmDownloadProgress().catch(() => null);
      llmProgress = p;
      if (!p || !p.active) {
        clearInterval(llmPollTimer);
        llmPollTimer = null;
        await refreshLlm();
      }
    }, 500);
  }

  async function saveLlmPrefs(overrideProvider = null) {
    llmError = '';
    const st = await saveLlmBridgeSettings({
      enabled: llmEnabled,
      endpointUrl: llmEndpoint,
      model: llmModel,
      providerMode: overrideProvider ?? llmProviderMode,
      selectedPreset: llmSelectedPreset,
      allowPairedComputeBorrow: llmAllowComputeBorrow
    }).catch((err) => {
      llmError = String(err || 'Could not save local LLM settings.');
      return null;
    });
    if (st) {
      llmStatus = st;
      llmProviderMode = st.config?.providerMode || llmProviderMode;
    }
  }

  async function handleInstallLlmPreset() {
    llmInstalling = true;
    llmError = '';
    startLlmProgressPoll();
    try {
      const st = await installLocalLlmPreset(llmSelectedPreset || 'auto');
      if (st) {
        llmStatus = st;
        llmEnabled = Boolean(st.config?.enabled);
        llmProviderMode = st.config?.providerMode || 'managed';
        llmSelectedPreset = st.config?.selectedPreset || llmSelectedPreset;
      }
    } catch (err) {
      llmError = String(err || 'Could not install local LLM preset.');
    } finally {
      llmInstalling = false;
      if (llmPollTimer) {
        clearInterval(llmPollTimer);
        llmPollTimer = null;
      }
      llmProgress = null;
    }
  }

  async function handleSleepLlm() {
    const st = await stopLocalLlmSidecar().catch(() => null);
    if (st) llmStatus = st;
  }

  async function refreshVoiceStatus() {
    const st = await getOnnxRuntimeStatus().catch(() => null);
    if (st) {
      voiceStatus = st;
      if (st.whisperReady) needsSttBanner = false;
      if (st.downloadProgress?.active) {
        liveSpeechProgress = st.downloadProgress;
        startSpeechProgressPoll();
      }
    }
  }

  const scenarioVocabHints = $derived.by(() => {
    const out = [];
    const seen = new Set();
    const pushTerm = (raw) => {
      const clean = String(raw || '').trim();
      if (!clean) return;
      const key = clean.toLowerCase();
      if (seen.has(key) || out.length >= 40) return;
      seen.add(key);
      out.push(clean);
    };
    const scanText = (txt) => {
      if (!txt) return;
      const shortcuts = String(txt).match(/\b(?:Ctrl|Control|Shift|Alt)\+[A-Za-z0-9]\b/gi) || [];
      for (const sc of shortcuts) pushTerm(sc);
      const words = String(txt).match(/[\p{L}]{4,}/gu) || [];
      for (const w of words) pushTerm(w);
    };

    if (activeScenario?.characterName) pushTerm(activeScenario.characterName);
    for (const nb of displayedSocial?.neighbors || []) {
      if (nb?.name) pushTerm(nb.name);
    }
    for (const c of activeScenario?.concepts || []) {
      const leaf = String(c).split(':').pop().replace(/[-_]/g, ' ');
      scanText(leaf);
    }
    for (const a of currentScene?.anchors || []) {
      scanText(a.intent);
      for (const ex of a.examples || []) scanText(ex);
    }
    for (const br of activeBridges || []) {
      scanText(br.detourIntent);
      for (const ex of br.sampleUtterances || []) scanText(ex);
    }
    return out;
  });

  async function installSelectedVoice(targetLang = null) {
    if (installingVoice || liveSpeechProgress?.active) return;
    const lang =
      (typeof targetLang === 'string' && targetLang) ||
      addVoiceLang ||
      activeScenario?.language ||
      nativeLanguage ||
      'en';
    installingVoice = true;
    voiceNotice = `Starting offline speech pack download (${lang.toUpperCase()} · ${selectedSpeechTier})…`;
    startSpeechProgressPoll();
    try {
      const updated = await installLocalSpeechPack(lang, selectedSpeechTier);
      if (updated) {
        voiceStatus = updated;
        if (updated.whisperReady) needsSttBanner = false;
      }
      const p = await getSpeechDownloadProgress().catch(() => liveSpeechProgress);
      liveSpeechProgress = p;
      if (!p || !p.active) {
        installingVoice = false;
      }
    } catch (err) {
      voiceNotice = `Could not install voice pack: ${err}`;
      installingVoice = false;
    }
  }

  async function speakTurnLine(text, audioRef = null) {
    stopCharacterSpeech();
    if (!text && !audioRef) return;
    speakingCharacter = true;

    try {
      if (audioRef && String(audioRef).startsWith('data:')) {
        const audio = new Audio(audioRef);
        activeAudio = audio;
        audio.onended = () => (speakingCharacter = false);
        audio.onerror = () => (speakingCharacter = false);
        await audio.play();
        return;
      }

      const langIso = activeScenario?.language || nativeLanguage || 'en';
      const ref = await getProsodyReferenceAudio({
        text,
        languageIso: langIso,
        focus: 'neutral',
        referenceCurve: { hopMs: 20, f0Hz: [], energy: [], semitones: [] },
        characterId: activeScenario?.characterId || null,
        voiceStyle: activeScenario?.isFixture ? (activeScenario.voiceStyle || 'fem') : null,
        sceneAudio: audioRef || null
      }).catch(() => null);

      if (ref?.wavDataUrl) {
        const audio = new Audio(ref.wavDataUrl);
        activeAudio = audio;
        audio.onended = () => (speakingCharacter = false);
        audio.onerror = () => (speakingCharacter = false);
        await audio.play();
      } else if (ref?.filePath) {
        const audio = new Audio(toMediaUrl(ref.filePath));
        activeAudio = audio;
        audio.onended = () => (speakingCharacter = false);
        audio.onerror = () => (speakingCharacter = false);
        await audio.play();
      } else if (typeof window !== 'undefined' && window.speechSynthesis) {
        const utter = new SpeechSynthesisUtterance(ref?.spokenText || text);
        utter.lang = toBcp47(langIso);
        utter.onend = () => (speakingCharacter = false);
        utter.onerror = () => (speakingCharacter = false);
        window.speechSynthesis.speak(utter);
      } else {
        speakingCharacter = false;
      }
    } catch (_) {
      speakingCharacter = false;
    }
  }

  function encodePcmToWavBase64(chunks, sampleRate) {
    let total = 0;
    for (const c of chunks) total += c.length;
    const buf = new ArrayBuffer(44 + total * 2);
    const view = new DataView(buf);
    const writeStr = (off, s) => {
      for (let i = 0; i < s.length; i++) view.setUint8(off + i, s.charCodeAt(i));
    };
    writeStr(0, 'RIFF');
    view.setUint32(4, 36 + total * 2, true);
    writeStr(8, 'WAVE');
    writeStr(12, 'fmt ');
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, sampleRate, true);
    view.setUint32(28, sampleRate * 2, true);
    view.setUint16(32, 2, true);
    view.setUint16(34, 16, true);
    writeStr(36, 'data');
    view.setUint32(40, total * 2, true);
    let offset = 44;
    for (const chunk of chunks) {
      for (let i = 0; i < chunk.length; i++) {
        const s = Math.max(-1, Math.min(1, chunk[i]));
        view.setInt16(offset, s < 0 ? s * 0x8000 : s * 0x7fff, true);
        offset += 2;
      }
    }
    const bytes = new Uint8Array(buf);
    let bin = '';
    const step = 0x8000;
    for (let i = 0; i < bytes.length; i += step) {
      bin += String.fromCharCode(...bytes.subarray(i, i + step));
    }
    return btoa(bin);
  }

  function startBrowserSpeechRec() {
    speechTranscriptParts = [];
    if (typeof window === 'undefined') return;
    const Rec = window.SpeechRecognition || window.webkitSpeechRecognition;
    if (!Rec) return;
    try {
      const rec = new Rec();
      rec.lang = toBcp47(activeScenario?.language || nativeLanguage || 'en');
      rec.continuous = true;
      rec.interimResults = false;
      rec.onresult = (ev) => {
        for (let i = ev.resultIndex; i < ev.results.length; i++) {
          const item = ev.results[i];
          if (item.isFinal && item[0]?.transcript) {
            speechTranscriptParts.push(item[0].transcript.trim());
          }
        }
      };
      rec.onerror = () => {};
      rec.start();
      speechRec = rec;
    } catch (_) {
      speechRec = null;
    }
  }

  async function stopBrowserSpeechRec() {
    if (!speechRec) return '';
    const rec = speechRec;
    speechRec = null;
    try {
      rec.stop();
      await new Promise((resolve) => setTimeout(resolve, 140));
    } catch (_) {}
    return speechTranscriptParts.join(' ').trim();
  }

  function cleanupBrowserAudio() {
    if (processorNode) {
      try {
        processorNode.disconnect();
      } catch (_) {}
      processorNode = null;
    }
    if (mediaStream) {
      for (const t of mediaStream.getTracks()) t.stop();
      mediaStream = null;
    }
    if (audioCtx) {
      try {
        audioCtx.close();
      } catch (_) {}
      audioCtx = null;
    }
  }

  function startMicMeterPoll() {
    if (micMeterTimer || !isTauriRuntime()) return;
    micMeterTimer = setInterval(async () => {
      const st = await getNativeMicLiveStatus().catch(() => null);
      if (!st) return;
      micWarm = Boolean(st.warm);
      micLevel = Number(st.level || 0);
      if (
        interactionMode === 'voice_call' &&
        autoStopOnPause &&
        recordingMic &&
        !transcribingMic &&
        !busy &&
        st.shouldAutoStop
      ) {
        toggleMicReply();
      }
    }, 90);
  }

  function stopMicMeterPoll() {
    if (micMeterTimer) {
      clearInterval(micMeterTimer);
      micMeterTimer = null;
    }
    micLevel = 0;
    micWarm = false;
  }

  function ensureVoiceCallMicWarm() {
    if (!isTauriRuntime()) return;
    warmNativeMic()
      .then(() => {
        micWarm = true;
        startMicMeterPoll();
      })
      .catch(() => null);
  }

  function releaseVoiceCallMic() {
    stopMicMeterPoll();
    if (isTauriRuntime()) {
      releaseNativeMic().catch(() => null);
    }
  }

  async function toggleMicReply() {
    if (transcribingMic || busy) return;
    if (!recordingMic) {
      signalStatus = '';
      const wasSpeaking = speakingCharacter;
      stopCharacterSpeech();
      usedNativeMic = false;
      webSpeechDetected = false;
      webSilenceMs = 0;
      webRecordingMs = 0;
      if (isTauriRuntime()) {
        try {
          await startNativeMicRecording(!wasSpeaking);
          usedNativeMic = true;
          recordingMic = true;
          startMicMeterPoll();
          return;
        } catch (nativeErr) {
          if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
            signalStatus = String(nativeErr);
            return;
          }
        }
      }
      if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
        signalStatus = 'Microphone capture is unavailable in this environment.';
        return;
      }
      try {
        mediaStream = await navigator.mediaDevices.getUserMedia({ audio: true });
        const Ctx = window.AudioContext || window.webkitAudioContext;
        audioCtx = new Ctx();
        captureSampleRate = audioCtx.sampleRate || 16000;
        const source = audioCtx.createMediaStreamSource(mediaStream);
        processorNode = audioCtx.createScriptProcessor(4096, 1, 1);
        pcmChunks = [];
        processorNode.onaudioprocess = (ev) => {
          const input = ev.inputBuffer.getChannelData(0);
          pcmChunks.push(new Float32Array(input));
          let sumSq = 0;
          for (let i = 0; i < input.length; i++) sumSq += input[i] * input[i];
          const rms = Math.sqrt(sumSq / Math.max(1, input.length));
          micLevel = Math.max(0, Math.min(1, Math.sqrt(rms * 5.5)));
          const chunkMs = (input.length / Math.max(8000, captureSampleRate)) * 1000;
          webRecordingMs += chunkMs;
          const speechThresh = Math.max(0.012, Math.min(0.045, webNoiseFloor * 2.8));
          const silenceThresh = Math.max(0.008, Math.min(0.032, webNoiseFloor * 2.1));
          if (rms >= speechThresh) {
            webSpeechDetected = true;
            webSilenceMs = 0;
          } else if (!webSpeechDetected && rms < 0.025) {
            webNoiseFloor = 0.95 * webNoiseFloor + 0.05 * rms;
          } else if (webSpeechDetected && rms < silenceThresh) {
            webSilenceMs += chunkMs;
            if (
              interactionMode === 'voice_call' &&
              autoStopOnPause &&
              recordingMic &&
              webSilenceMs >= 920 &&
              webRecordingMs >= 1100
            ) {
              toggleMicReply();
            }
          }
        };
        source.connect(processorNode);
        processorNode.connect(audioCtx.destination);
        recordingMic = true;
        startBrowserSpeechRec();
      } catch (err) {
        cleanupBrowserAudio();
        signalStatus = `Microphone permission denied or unavailable: ${err}`;
      }
      return;
    }

    recordingMic = false;
    transcribingMic = true;
    try {
      let wavBase64 = '';
      let fallbackTranscript = '';
      if (usedNativeMic) {
        const clip = await stopNativeMicRecording();
        wavBase64 = clip?.wavBase64 || '';
        usedNativeMic = false;
      } else {
        const chunks = pcmChunks.slice();
        const sr = captureSampleRate;
        cleanupBrowserAudio();
        fallbackTranscript = await stopBrowserSpeechRec();
        if (chunks.length > 0) {
          wavBase64 = encodePcmToWavBase64(chunks, sr);
        }
      }

      if (!wavBase64 && !fallbackTranscript) {
        signalStatus = 'No audio captured — check your microphone input and try again.';
        return;
      }

      const langIso = activeScenario?.language || nativeLanguage || 'en';
      const txRes = await transcribeConversationAudio({
        wavBase64,
        languageIso: langIso,
        fallbackTranscript: fallbackTranscript || null,
        vocabHints: scenarioVocabHints
      });

      if (txRes?.transcript) {
        needsSttBanner = false;
        signalStatus = '';
        if (interactionMode === 'voice_call') {
          await sendUtterance(txRes.transcript, { spokenTurn: true });
        } else {
          inputText = inputText.trim()
            ? `${inputText.trim()} ${txRes.transcript}`
            : txRes.transcript;
        }
      } else if (txRes?.needsSttInstall) {
        needsSttBanner = true;
        const p = await getSpeechDownloadProgress().catch(() => null);
        liveSpeechProgress = p;
        if (p?.active) startSpeechProgressPoll();
      } else {
        signalStatus = "Didn't catch any speech — tap Speak and talk naturally near your microphone.";
      }
    } catch (err) {
      signalStatus = `Could not transcribe recording: ${err}`;
    } finally {
      transcribingMic = false;
    }
  }

  function handleCallKeydown(event) {
    if (interactionMode !== 'voice_call' || isEnded || busy || transcribingMic) return;
    if (event.code !== 'Space' || event.repeat) return;
    const tag = (event.target && event.target.tagName) || '';
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON') return;
    event.preventDefault();
    toggleMicReply();
  }

  function setInteractionMode(mode) {
    interactionMode = mode;
    if (mode === 'voice_call') {
      ensureVoiceCallMicWarm();
      if (lastCharacterTurn && !isEnded) {
        speakTurnLine(lastCharacterTurn.text, lastCharacterTurn.audioPath || null);
      }
    } else if (mode === 'text') {
      stopCharacterSpeech();
      if (recordingMic) {
        recordingMic = false;
        usedNativeMic = false;
        stopBrowserSpeechRec();
        cleanupBrowserAudio();
      }
      releaseVoiceCallMic();
    }
  }

  async function sendUtterance(rawText, opts = {}) {
    const text = String(rawText || '').trim();
    if (!text || !activeScenario || busy) return;
    const prevSceneId = currentSceneId || 'opening';
    busy = true;
    signalStatus = '';
    lastDetour = null;
    transcript = [...transcript, { role: 'learner', speaker: 'You', text, badge: '' }];
    inputText = '';

    try {
      const res = await runConversationTurn({
        sessionId,
        mode: convoMode,
        activityId: activeScenario.id,
        characterId: activeScenario.characterId,
        characterSummary: activeScenario.characterSummary || '',
        subjectUdc: activeScenario.udcCode || '',
        vocabLevel: activeScenario.level || null,
        allowedConcepts: activeScenario.concepts || [],
        currentSceneId: currentSceneId || 'opening',
        currentLine: currentScene?.line || '',
        anchors: currentScene?.anchors || [],
        bridges: activeBridges,
        validSceneIds,
        utterance: text
      });

      if (!res) {
        busy = false;
        return;
      }

      if (res.kind === 'directAnchor') {
        const nextId = res.nextScene || currentScene?.next || 'end';
        const nextScene = scenesById.get(nextId);
        currentSceneId = nextId;
        const badge = `${res.engineLabel} · ${res.score}%`;
        if (nextScene && nextScene.kind === 'beat') {
          const nextAudio = nextScene.audio || null;
          transcript = [
            ...transcript,
            { role: 'character', speaker: nextScene.speaker || activeScenario.characterName, text: nextScene.line, audioPath: nextAudio, badge }
          ];
          if (interactionMode === 'voice_call' || opts.spokenTurn) {
            speakTurnLine(nextScene.line, nextAudio);
          }
          if ((!nextScene.anchors || nextScene.anchors.length === 0) && nextScene.next === 'end') {
            currentSceneId = 'end';
            await recordConversationEvent();
          }
        } else {
          transcript = [
            ...transcript,
            { role: 'system', speaker: 'Scene Complete', text: 'You reached the end of this scene!', badge }
          ];
          await recordConversationEvent();
        }
      } else if (res.kind === 'communityBridge' || res.kind === 'llmBridge' || res.kind === 'openPractice') {
        if (res.nextScene) currentSceneId = res.nextScene;
        if (res.knowledgeGap?.topic) {
          flaggedGaps = [...flaggedGaps, res.knowledgeGap.topic];
        }
        transcript = [
          ...transcript,
          {
            role: 'character',
            speaker: activeScenario.characterName,
            text: res.reply || '',
            audioPath: res.audioPath || null,
            badge: res.gapLogged ? `${res.engineLabel} · Gap Logged` : res.engineLabel,
            distillSaved: false,
            distillCandidate:
              res.kind === 'llmBridge' && convoMode === 'quest_railroad'
                ? {
                    activityId: activeScenario.id,
                    udcCode: activeScenario.udcCode || '',
                    sceneId: prevSceneId,
                    learnerUtterance: text,
                    reply: res.reply || '',
                    nextScene: res.nextScene || prevSceneId
                  }
                : null
          }
        ];
        if (res.audioPath || interactionMode === 'voice_call' || opts.spokenTurn) {
          speakTurnLine(res.reply || '', res.audioPath || null);
        }
        if (res.nextScene === 'end') await recordConversationEvent();
      } else {
        lastDetour = { utterance: text, score: res.score || 0 };
        transcript = [
          ...transcript,
          {
            role: 'system',
            speaker: 'Off-Script Detour',
            text: res.reply || `No direct anchor matched (${res.score || 0}%). Enable your local LLM below for live detours, or flag this gap for creators.`,
            badge: res.engineLabel
          }
        ];
      }
    } finally {
      busy = false;
    }
  }

  async function flagCurrentDetour() {
    if (!lastDetour || !activeScenario) return;
    const added = await logCreatorSignal(
      'character_lore',
      activeScenario.characterId,
      activeScenario.id,
      lastDetour.utterance
    ).catch(() => false);
    flaggedGaps = [...flaggedGaps, lastDetour.utterance];
    signalStatus = added
      ? 'Logged locally to creator-signals.jsonl (private by default).'
      : 'Already in your local creator-signals.jsonl inbox.';
    showSignals = true;
    await refreshSignals();
  }

  async function saveTurnBridge(turnIndex, candidate) {
    if (!candidate || savingBridge) return;
    savingBridge = true;
    signalStatus = '';
    try {
      const pack = await promoteDetourToCommunityBridge(candidate);
      if (pack && Array.isArray(pack.entries)) {
        persistedBridges = pack.entries;
      }
      transcript = transcript.map((t, i) =>
        i === turnIndex ? { ...t, distillSaved: true } : t
      );
      signalStatus = 'Saved to your 0-LLM Community Bridge Pack — future detours match instantly!';
    } catch (err) {
      signalStatus = `Could not save bridge: ${err}`;
    } finally {
      savingBridge = false;
    }
  }

  async function saveManualDetourBridge(event) {
    if (event) event.preventDefault();
    if (!lastDetour || !activeScenario || !draftBridgeReply.trim() || savingBridge) return;
    savingBridge = true;
    signalStatus = '';
    try {
      const nextScene = draftBridgeNextScene || currentSceneId || 'end';
      const pack = await promoteDetourToCommunityBridge({
        activityId: activeScenario.id,
        udcCode: activeScenario.udcCode || '',
        sceneId: currentSceneId || 'opening',
        detourIntent: lastDetour.utterance,
        learnerUtterance: lastDetour.utterance,
        reply: draftBridgeReply.trim(),
        nextScene
      });
      if (pack && Array.isArray(pack.entries)) {
        persistedBridges = pack.entries;
      }
      draftBridgeReply = '';
      showBridgeAuthor = false;
      lastDetour = null;
      signalStatus = 'Bridge saved locally (0-LLM lookup ready on future runs)!';
    } catch (err) {
      signalStatus = `Could not save bridge: ${err}`;
    } finally {
      savingBridge = false;
    }
  }

  async function runDebrief() {
    if (!activeScenario || buildingDebrief) return;
    buildingDebrief = true;
    try {
      if (transcript.some((t) => t.role === 'learner')) {
        await recordConversationEvent();
      }
      debrief = await finishConversationDebrief({
        sessionId,
        targetConcepts: activeScenario.concepts || [],
        flaggedGaps,
        subjectUdc: activeScenario.udcCode || '',
        vocabLevel: activeScenario.level || null
      }).catch(() => null);
    } finally {
      buildingDebrief = false;
    }
  }

  async function addSuggestedCard(cardText) {
    const parts = String(cardText || '').split(' — ');
    const front = parts[0] || cardText;
    const back =
      parts.length > 1 ? parts.slice(1).join(' — ') : activeScenario?.characterName || 'Practice note';
    await addCustomFlashcard(
      `${activeScenario?.characterName || 'Loci'} Conversation`,
      front,
      back,
      activeScenario?.udcCode || ''
    ).catch(() => null);
    addedCardNotice = `Added "${front}" to your FSRS deck!`;
  }

  async function refreshScenarios(preferId = '') {
    const loaded = (await listPracticeScenarios().catch(() => [])) || [];
    backendScenarios = loaded;
    const targetId = preferId || initialScenarioId;
    if (targetId) {
      const hit = allScenarios.find((s) => s.id === targetId);
      if (hit) {
        selectedScenarioId = hit.id;
        startScenario(hit);
        return;
      }
    }
    if (loaded.length > 0 && String(selectedScenarioId).startsWith('fixture-')) {
      const firstReal = scenarios.find((s) => !s.isFixture) || loaded[0];
      if (firstReal) {
        selectedScenarioId = firstReal.id;
        startScenario(firstReal);
      }
    }
  }

  $effect(() => {
    if (initialScenarioId) {
      const hit = allScenarios.find((s) => s.id === initialScenarioId);
      if (hit && selectedScenarioId !== hit.id) {
        selectedScenarioId = hit.id;
        startScenario(hit);
      }
    }
  });

  onMount(() => {
    addVoiceLang = nativeLanguage || 'en';
    startScenario(activeScenario);
    refreshScenarios(initialScenarioId);
    refreshSignals();
    refreshLlm();
    refreshVoiceStatus();
    warmSpeechRuntime().catch(() => null);
    if (interactionMode === 'voice_call') {
      ensureVoiceCallMicWarm();
    }
  });

  onDestroy(() => {
    stopCharacterSpeech();
    stopBrowserSpeechRec();
    cleanupBrowserAudio();
    releaseVoiceCallMic();
    if (progressPollTimer) clearInterval(progressPollTimer);
    if (llmPollTimer) clearInterval(llmPollTimer);
  });
</script>

<svelte:window onkeydown={handleCallKeydown} />

<div class="beats-wrap">
  <div class="card beats-topbar">
    <div class="beats-select-group">
      <label class="muted tiny" for="beat-scenario-select">Scenario / Companion</label>
      <select
        id="beat-scenario-select"
        class="scenario-select"
        bind:value={selectedScenarioId}
        onchange={() => startScenario(activeScenario)}
      >
        {#each scenarios as sc}
          <option value={sc.id}>{sc.label}</option>
        {/each}
      </select>
      {#if activeScenario && (activeScenario.venue || activeScenario.courseId)}
        <div class="tiny muted" style="display:flex; gap:0.5rem; align-items:center; flex-wrap:wrap; margin-top:0.2rem;">
          {#if activeScenario.venue}
            <span>📍 {activeScenario.venue.replace(/_/g, ' ')}</span>
          {/if}
          {#if activeScenario.level}
            <span>· Level {activeScenario.level}</span>
          {/if}
          {#if activeScenario.courseId && onJumpToLesson}
            <button
              type="button"
              class="secondary small"
              style="padding:0.12rem 0.45rem; font-size:0.74rem;"
              onclick={() =>
                onJumpToLesson({
                  courseId: activeScenario.courseId,
                  lessonId: activeScenario.lessonId || null
                })}
            >
              📖 Open Lesson
            </button>
          {/if}
        </div>
      {/if}
    </div>
    <div class="beats-actions">
      <button
        type="button"
        class={convoMode === 'quest_railroad' ? 'small' : 'secondary small'}
        onclick={() => {
          convoMode = 'quest_railroad';
          startScenario(activeScenario);
        }}
      >
        📜 Quest
      </button>
      <button
        type="button"
        class={convoMode === 'open_practice' ? 'small' : 'secondary small'}
        onclick={() => {
          convoMode = 'open_practice';
          debrief = null;
        }}
      >
        ☕ Open
      </button>
      <button
        type="button"
        class={interactionMode === 'text' ? 'small' : 'secondary small'}
        onclick={() => setInteractionMode('text')}
      >
        💬 Text
      </button>
      <button
        type="button"
        class={interactionMode === 'voice_call' ? 'small' : 'secondary small'}
        onclick={() => setInteractionMode('voice_call')}
      >
        📞 Voice Call
      </button>
      <button type="button" class="secondary small" onclick={() => (showSocial = !showSocial)}>
        🕸 Social
      </button>
      <button
        type="button"
        class="secondary small"
        onclick={() => {
          showVoices = !showVoices;
          if (showVoices) refreshVoiceStatus();
        }}
      >
        🔊 Voices
      </button>
      <button type="button" class="secondary small" onclick={() => (showLlm = !showLlm)}>
        ⚙ LLM
      </button>
      <button type="button" class="secondary small" disabled={buildingDebrief} onclick={runDebrief}>
        {buildingDebrief ? 'Building…' : '✓ Debrief'}
      </button>
    </div>
  </div>

  {#if showSocial && displayedSocial}
    <div class="card social-drawer">
      <div class="tiny muted"><strong>{activeScenario?.characterName}’s Off-Screen Arc:</strong> {displayedSocial.currentOffscreenArc || 'None written yet.'}</div>
      {#if displayedSocial.neighbors?.length}
        <div class="neighbor-list">
          {#each displayedSocial.neighbors as nb}
            <div class="neighbor-chip">
              <strong>{nb.name}</strong>{#if nb.bond} <span class="muted">({nb.bond})</span>{/if}
              {#if nb.feelings}<div class="tiny">{nb.feelings}</div>{/if}
              {#if nb.currentOffscreenArc}<div class="tiny muted">Currently: {nb.currentOffscreenArc}</div>{/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  {#if showVoices}
    <div class="card llm-drawer">
      <div class="llm-row">
        <span class="tiny">
          <strong>Native:</strong> {(nativeLanguage || 'en').toUpperCase()}
          · <strong>Installed:</strong>
          {voiceStatus?.installedVoiceLanguages?.length
            ? voiceStatus.installedVoiceLanguages.map((l) => l.toUpperCase()).join(' · ')
            : 'System Fallback'}
          · <strong>STT:</strong> {voiceStatus?.installedWhisperTier || 'none'}
        </span>
        <select class="scenario-select" aria-label="Voice language to install" bind:value={addVoiceLang} disabled={installingVoice}>
          {#each VOICE_LANGUAGES as lang}
            <option value={lang.iso}>{lang.label}</option>
          {/each}
        </select>
        <select class="scenario-select" aria-label="Speech recognition tier" bind:value={selectedSpeechTier} disabled={installingVoice}>
          <option value="auto">✨ Auto ({voiceStatus?.recommendedTier || 'high'})</option>
          <option value="light">⚡ Light (Tiny)</option>
          <option value="balanced">⚖️ Balanced (Base)</option>
          <option value="high">🎯 High (Small)</option>
          <option value="turbo">🚀 Turbo (Best Accuracy)</option>
        </select>
        <button type="button" class="secondary small" disabled={installingVoice} onclick={() => installSelectedVoice(addVoiceLang)}>
          {installingVoice ? 'Installing…' : '⬇ Install / Upgrade'}
        </button>
      </div>
      {#if voiceNotice}
        <div class="tiny muted" style="margin-top:0.35rem;">{voiceNotice}</div>
      {/if}
    </div>
  {/if}

  {#if showLlm}
    <div class="card llm-drawer">
      <div class="llm-row">
        <label class="tiny">
          <input type="checkbox" bind:checked={llmEnabled} onchange={() => saveLlmPrefs()} />
          <strong>Enable Local Assistant</strong>
        </label>
        <select
          class="scenario-select"
          aria-label="LLM Provider Mode"
          bind:value={llmProviderMode}
          onchange={() => saveLlmPrefs()}
        >
          <option value="auto">Auto (Local → Paired P2P → External)</option>
          <option value="managed">Managed Local GGUF</option>
          <option value="paired_p2p">Paired Device / Homelab (iroh P2P)</option>
          <option value="external">External Endpoint</option>
        </select>
        <select
          class="scenario-select"
          aria-label="Local LLM Preset"
          bind:value={llmSelectedPreset}
          disabled={llmInstalling}
          onchange={() => saveLlmPrefs()}
        >
          <option value="auto">✨ Auto ({llmStatus?.recommendedPreset || 'tiny'})</option>
          {#each llmStatus?.presets || [] as preset (preset.id)}
            <option value={preset.id}>
              {preset.installed ? '✓ ' : ''}{preset.label}
            </option>
          {/each}
        </select>
        <button
          type="button"
          class="small"
          disabled={llmInstalling}
          onclick={handleInstallLlmPreset}
        >
          {llmInstalling
            ? 'Installing…'
            : llmStatus?.sidecarInstalled && llmStatus?.installedGgufs?.length
              ? '⬇ Install / Switch Preset'
              : '⬇ Install & Enable'}
        </button>
        {#if llmStatus?.sidecarRunning}
          <button type="button" class="secondary small" onclick={handleSleepLlm}>
            💤 Free RAM
          </button>
        {/if}
      </div>
      {#if llmStatus?.pairedComputeHosts?.length}
        <div class="tiny" style="margin-top:0.28rem; color:var(--cyan);">
          Online paired compute host(s): {llmStatus.pairedComputeHosts.join(' · ')}
        </div>
      {/if}
      <label class="tiny muted" style="display:inline-flex; gap:0.35rem; align-items:center; margin-top:0.35rem;">
        <input type="checkbox" bind:checked={llmAllowComputeBorrow} onchange={() => saveLlmPrefs()} />
        Let my paired devices borrow this machine's local assistant over encrypted P2P
      </label>
      {#if llmStatus?.hardwareSummary}
        <div class="tiny muted" style="margin-top:0.3rem;">{llmStatus.hardwareSummary}</div>
      {/if}
      {#if llmProgress?.active}
        <div style="margin-top:0.45rem;">
          <div class="stt-banner-row">
            <span class="tiny"><strong>{llmProgress.stage}</strong></span>
            <strong class="tiny" style="color:var(--cyan);">
              {llmProgress.percent ?? 0}%
              {#if llmProgress.totalMb}
                · {llmProgress.downloadedMb.toFixed(0)} / {llmProgress.totalMb.toFixed(0)} MB
              {/if}
            </strong>
          </div>
          <div class="stt-bar">
            <div class="stt-fill" style={`width:${llmProgress.percent ?? 0}%`}></div>
          </div>
        </div>
      {/if}
      {#if llmError}
        <div class="tiny" style="margin-top:0.35rem;color:#ff8ea8;">{llmError}</div>
      {/if}
      {#if llmStatus}
        <div class="tiny muted" style="margin-top:0.35rem;">{llmStatus.message}</div>
      {/if}
      <details style="margin-top:0.5rem;">
        <summary class="tiny muted" style="cursor:pointer;">
          Advanced: External Ollama / LM Studio / Homelab Endpoint
        </summary>
        <div class="llm-row" style="margin-top:0.45rem;">
          <input class="llm-input" bind:value={llmEndpoint} placeholder="http://127.0.0.1:11434/v1/chat/completions" />
          <input class="llm-input small-in" bind:value={llmModel} placeholder="auto" />
          <button
            type="button"
            class="secondary small"
            onclick={() => saveLlmPrefs('external')}
          >
            Use External &amp; Probe
          </button>
          {#if llmProviderMode === 'external'}
            <button
              type="button"
              class="secondary small"
              onclick={() => saveLlmPrefs('auto')}
            >
              Back to Managed
            </button>
          {/if}
        </div>
      </details>
    </div>
  {/if}

  <div class="card transcript-card">
    {#if needsSttBanner || liveSpeechProgress?.active}
      <div class="stt-banner">
        {#if liveSpeechProgress?.active}
          <div class="stt-banner-row">
            <span class="tiny">
              <strong>Downloading offline speech recognition:</strong>
              {liveSpeechProgress.stage}
            </span>
            <strong class="tiny" style="color:var(--cyan);">{liveSpeechProgress.percent ?? 0}%</strong>
          </div>
          <div class="stt-bar">
            <div class="stt-fill" style={`width:${liveSpeechProgress.percent ?? 0}%`}></div>
          </div>
        {:else}
          <div class="stt-banner-row">
            <span class="tiny">
              Offline Whisper speech recognition isn't ready yet for {String(activeScenario?.language || nativeLanguage || 'en').toUpperCase()}.
            </span>
            <button
              type="button"
              class="secondary small"
              disabled={installingVoice}
              onclick={() => installSelectedVoice(activeScenario?.language || nativeLanguage || 'en')}
            >
              ⬇ Enable Offline Speech Recognition
            </button>
          </div>
        {/if}
      </div>
    {/if}

    {#if interactionMode === 'voice_call'}
      <div class="call-stage">
        <div class={`call-avatar ${callState}`}>
          <span class="call-initial">{(activeScenario?.characterName || 'C').slice(0, 1).toUpperCase()}</span>
        </div>
        <div class="call-meta">
          <strong class="call-name">{activeScenario?.characterName || 'Companion'}</strong>
          {#if activeScenario?.characterSummary}
            <div class="muted tiny">{activeScenario.characterSummary}</div>
          {/if}
          <div class="call-status tiny">{callStatusText}</div>
        </div>
        <div class="call-controls">
          {#if !isEnded}
            <button
              type="button"
              class={recordingMic ? 'rec-stop' : ''}
              disabled={transcribingMic || busy}
              onclick={toggleMicReply}
            >
              {#if recordingMic}
                ⏹ Done Speaking
              {:else if transcribingMic}
                Transcribing…
              {:else}
                🎙 Speak
              {/if}
            </button>
          {/if}
          {#if recordingMic || micWarm}
            <span
              class="mic-meter"
              class:live={recordingMic}
              title={recordingMic ? 'Live microphone level' : 'Microphone warm and ready'}
              aria-label="Live microphone level"
            >
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 1.45) * 78)}%`}></i>
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 1.15) * 78)}%`}></i>
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 0.9) * 78)}%`}></i>
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 0.7) * 78)}%`}></i>
            </span>
          {/if}
          <button
            type="button"
            class="secondary small"
            onclick={() => (autoStopOnPause = !autoStopOnPause)}
            title="Automatically send your turn after a brief pause when you finish speaking"
          >
            {autoStopOnPause ? 'Auto-Send: On' : 'Auto-Send: Off'}
          </button>
          <button
            type="button"
            class="secondary small"
            disabled={!lastCharacterTurn || speakingCharacter}
            onclick={() => lastCharacterTurn && speakTurnLine(lastCharacterTurn.text, lastCharacterTurn.audioPath || null)}
          >
            {speakingCharacter ? '🔊 Speaking…' : '🔊 Replay'}
          </button>
          <button
            type="button"
            class="secondary small"
            onclick={() => (showCallCaptions = !showCallCaptions)}
          >
            {showCallCaptions ? 'Captions: On' : 'Captions: Off'}
          </button>
        </div>
      </div>
    {/if}

    {#if interactionMode !== 'voice_call' || showCallCaptions}
      <div class="transcript-list">
        {#each transcript as turn, tIdx}
          <div
            class="turn-bubble"
            class:learner={turn.role === 'learner'}
            class:system={turn.role === 'system'}
          >
            <div class="turn-meta">
              <strong>{turn.speaker}</strong>
              {#if turn.badge}
                <span
                  class="turn-badge"
                  class:bridge={turn.badge.includes('Community Bridge') || turn.badge.includes('Local LLM')}
                  class:needs={turn.badge.includes('Needs Bridge')}
                >
                  {turn.badge}
                </span>
              {/if}
              {#if turn.role === 'character'}
                <button
                  type="button"
                  class="speak-mini"
                  title="Play line"
                  onclick={() => speakTurnLine(turn.text, turn.audioPath || null)}
                >
                  🔊
                </button>
              {/if}
            </div>
            <div class="turn-text">{turn.text}</div>
            {#if turn.distillCandidate}
              <div class="distill-row">
                <button
                  type="button"
                  class="secondary small"
                  disabled={savingBridge || turn.distillSaved}
                  onclick={() => saveTurnBridge(tIdx, turn.distillCandidate)}
                >
                  {turn.distillSaved ? '✓ Saved to 0-LLM Bridge Pack' : '⚡ Save to 0-LLM Bridge Pack'}
                </button>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}

    {#if lastDetour}
      <div class="detour-bar">
        <button type="button" class="secondary small" onclick={flagCurrentDetour}>
          ⚑ Flag Topic Gap to Local Creator Inbox
        </button>
        <button
          type="button"
          class="secondary small"
          onclick={() => {
            showBridgeAuthor = !showBridgeAuthor;
            if (!draftBridgeNextScene) draftBridgeNextScene = currentSceneId || 'end';
          }}
        >
          {showBridgeAuthor ? 'Cancel Bridge' : '✍ Author 0-LLM Bridge'}
        </button>
      </div>
      {#if showBridgeAuthor}
        <form class="bridge-author-form" onsubmit={saveManualDetourBridge}>
          <input
            type="text"
            class="reply-input"
            bind:value={draftBridgeReply}
            placeholder="Write a short in-character reply guiding back to the scene…"
          />
          <select class="scenario-select" bind:value={draftBridgeNextScene}>
            {#each validSceneIds as sid}
              <option value={sid}>→ {sid}</option>
            {/each}
          </select>
          <button type="submit" class="small" disabled={savingBridge || !draftBridgeReply.trim()}>
            Save Bridge
          </button>
        </form>
      {/if}
    {/if}
    {#if signalStatus}
      <div class="muted tiny" style="margin-top:0.4rem;">{signalStatus}</div>
    {/if}

    {#if !isEnded}
      {#if interactionMode !== 'voice_call'}
        <form class="reply-form" onsubmit={(e) => { e.preventDefault(); sendUtterance(inputText); }}>
          <input
            type="text"
            class="reply-input"
            bind:value={inputText}
            placeholder="Type freely as you would speak…"
            disabled={busy || transcribingMic}
          />
          <button
            type="button"
            class={recordingMic ? 'rec-stop small' : 'secondary small'}
            disabled={busy || transcribingMic}
            onclick={toggleMicReply}
            title="Record voice locally"
          >
            {recordingMic ? '⏹ Stop' : transcribingMic ? '…' : '🎙'}
          </button>
          <button type="submit" disabled={busy || transcribingMic || !inputText.trim()}>
            {busy ? 'Thinking…' : 'Send'}
          </button>
        </form>
      {/if}

      {#if convoMode === 'quest_railroad' && currentScene?.anchors?.some((a) => a.button)}
        <div class="hint-section">
          <button type="button" class="link-btn" onclick={() => (showHints = !showHints)}>
            {showHints ? 'Hide suggested replies' : 'Need a hint? Show 1-click reply buttons'}
          </button>
          {#if showHints}
            <div class="hint-buttons">
              {#each currentScene.anchors.filter((a) => a.button) as anchor}
                <button type="button" class="secondary small" onclick={() => sendUtterance(anchor.button)}>
                  {anchor.button}
                </button>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {:else}
      <div class="end-bar">
        <button type="button" class="small" onclick={runDebrief}>✓ View Session Debrief</button>
        <button type="button" class="secondary small" onclick={() => startScenario(activeScenario)}>↻ Restart</button>
      </div>
    {/if}
  </div>

  {#if debrief}
    <div class="card debrief-card">
      <div class="debrief-head">
        <h4 style="margin:0;">📋 Post-Session Debrief</h4>
        {#if debrief.origin}
          <span class="turn-badge" class:bridge={debrief.origin === 'tier3' || debrief.origin === 'tier2'}>
            {debrief.origin}
          </span>
        {/if}
      </div>
      <p style="margin:0.35rem 0 0.6rem;">{debrief.summary}</p>
      {#if debrief.classicalNotes?.length}
        <div class="diag-pills">
          {#each debrief.classicalNotes as note}
            <div class="diag-pill">
              <strong>{note.observed}</strong>
              <span class="tiny"> — {note.suggestion}</span>
            </div>
          {/each}
        </div>
      {/if}
      {#if debrief.recurringPatterns?.length}
        <ul class="debrief-list">
          {#each debrief.recurringPatterns as pat}
            <li>{pat}</li>
          {/each}
        </ul>
      {/if}
      {#if debrief.clipHits?.length}
        <div class="debrief-sub">
          <strong class="tiny muted">Matched Library Clips</strong>
          {#each debrief.clipHits as hit}
            <div class="clip-row">
              <span>
                <strong>{hit.courseTitle}:</strong> {hit.lessonTitle}
                {#if hit.startSec !== null && hit.startSec !== undefined}
                  <span class="muted tiny">({Math.round(hit.startSec)}s)</span>
                {:else if hit.page}
                  <span class="muted tiny">(p. {hit.page})</span>
                {/if}
              </span>
              {#if onJumpToLesson && hit.courseId}
                <button
                  type="button"
                  class="secondary small"
                  onclick={() =>
                    onJumpToLesson({
                      courseId: hit.courseId,
                      moduleId: hit.moduleId || '',
                      lessonId: hit.lessonId || '',
                      startSec: hit.startSec ?? null
                    })}
                >
                  Open
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {:else if debrief.citedClips?.length}
        <div class="debrief-sub">
          <strong class="tiny muted">Matched Library Clips</strong>
          {#each debrief.citedClips as clip}
            <div class="clip-row">
              <span>{clip.asset} ({Math.round(clip.start)}s)</span>
            </div>
          {/each}
        </div>
      {/if}
      {#if debrief.suggestedCards?.length}
        <div class="debrief-sub">
          <strong class="tiny muted">Turn Into FSRS Cards</strong>
          {#each debrief.suggestedCards as cardTxt}
            <div class="clip-row">
              <span class="tiny">{cardTxt}</span>
              <button type="button" class="secondary small" onclick={() => addSuggestedCard(cardTxt)}>
                + Add Card
              </button>
            </div>
          {/each}
          {#if addedCardNotice}
            <div class="tiny" style="color:var(--cyan);margin-top:0.25rem;">{addedCardNotice}</div>
          {/if}
        </div>
      {/if}
    </div>
  {/if}

  {#if showSignals}
    <div class="card signals-card">
      <div class="signals-head">
        <strong>Local Creator Signals Inbox ({creatorSignals.length})</strong>
        <div style="display:flex; gap:0.4rem;">
          <button
            type="button"
            class="secondary small"
            onclick={async () => {
              const added = await syncCommunityBridgePacks().catch(() => 0);
              signalStatus = added > 0
                ? `Synced ${added} new Community Bridge(s) from Freenet/P2P!`
                : 'Community Bridges are up to date (syncing in background).';
            }}
          >
            🔄 Sync Bridges
          </button>
          <button type="button" class="secondary small" onclick={() => (showSignals = false)}>Close</button>
        </div>
      </div>
      {#if signalStatus}
        <p class="tiny" style="color:var(--cyan); margin:0.25rem 0 0.4rem;">{signalStatus}</p>
      {/if}
      {#if creatorSignals.length === 0}
        <p class="muted tiny">No unauthored lore gaps flagged yet.</p>
      {:else}
        <ul class="signals-list">
          {#each creatorSignals as sig (sig.id)}
            <li style="display:flex; justify-content:space-between; align-items:center; gap:0.5rem; flex-wrap:wrap; padding:0.25rem 0;">
              <div>
                <code>{sig.subjectId}</code> · <strong>{sig.topic}</strong>
                <span class="muted tiny">({sig.kind}, {sig.shareApproved ? 'opted-in to share' : 'private'})</span>
              </div>
              <div style="display:flex; gap:0.35rem; flex-wrap:wrap;">
                <button
                  type="button"
                  class="secondary small"
                  onclick={async () => {
                    const path = await createObsidianStubFromSignal(sig.id).catch((e) => {
                      signalStatus = `Could not draft stub: ${e}`;
                      return '';
                    });
                    if (path) signalStatus = `Drafted Obsidian stub: ${path}`;
                  }}
                >
                  📝 Draft Obsidian Stub
                </button>
                <button
                  type="button"
                  class={sig.shareApproved ? 'small' : 'secondary small'}
                  onclick={async () => {
                    const updated = await toggleCreatorSignalShare(sig.id, !sig.shareApproved).catch(() => null);
                    if (updated) {
                      creatorSignals = updated;
                      signalStatus = !sig.shareApproved
                        ? 'Opted in to share this signal with paired friends.'
                        : 'Set back to private (local only).';
                    }
                  }}
                >
                  {sig.shareApproved ? '🌐 Shared (Set Private)' : '🌐 Opt-In Share'}
                </button>
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {/if}
</div>

<style>
  .beats-wrap { display: flex; flex-direction: column; gap: 0.9rem; }
  .beats-topbar { display: flex; justify-content: space-between; align-items: flex-end; gap: 0.75rem; flex-wrap: wrap; }
  .beats-select-group { display: flex; flex-direction: column; gap: 0.25rem; flex: 1; min-width: 220px; }
  .scenario-select { background: var(--bg); color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 0.42rem 0.6rem; font-size: 0.88rem; }
  .beats-actions { display: flex; gap: 0.4rem; flex-wrap: wrap; }
  .social-drawer, .llm-drawer { padding: 0.75rem 0.95rem; }
  .neighbor-list { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-top: 0.5rem; }
  .neighbor-chip { padding: 0.45rem 0.65rem; border: 1px solid var(--border); border-radius: 8px; background: var(--bg); font-size: 0.84rem; max-width: 320px; }
  .llm-row { display: flex; gap: 0.5rem; align-items: center; flex-wrap: wrap; }
  .llm-input { background: var(--bg); color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 0.35rem 0.55rem; font-size: 0.82rem; flex: 1; min-width: 180px; }
  .small-in { flex: 0 0 110px; min-width: 90px; }
  .transcript-list { display: flex; flex-direction: column; gap: 0.65rem; margin-bottom: 0.85rem; }
  .turn-bubble { padding: 0.65rem 0.85rem; border-radius: 10px; border: 1px solid var(--border); background: var(--bg); }
  .turn-bubble.learner { border-color: rgba(23, 232, 226, 0.45); background: rgba(23, 232, 226, 0.08); }
  .turn-bubble.system { border-color: rgba(244, 46, 177, 0.45); background: rgba(244, 46, 177, 0.08); }
  .turn-meta { display: flex; align-items: center; gap: 0.45rem; font-size: 0.8rem; margin-bottom: 0.22rem; flex-wrap: wrap; }
  .turn-badge { font-size: 0.72rem; padding: 0.1rem 0.45rem; border-radius: 999px; border: 1px solid var(--border); color: var(--muted); }
  .turn-badge.bridge { border-color: rgba(23, 232, 226, 0.5); color: var(--cyan); }
  .turn-badge.needs { border-color: rgba(244, 46, 177, 0.5); color: #ff8fd4; }
  .speak-mini { background: transparent; border: none; padding: 0 0.25rem; cursor: pointer; font-size: 0.85rem; color: var(--muted); }
  .reply-form { display: flex; gap: 0.5rem; }
  .reply-input { flex: 1; background: var(--bg); color: var(--text); border: 1px solid var(--border); border-radius: 6px; padding: 0.5rem 0.7rem; font-size: 0.92rem; }
  .rec-stop { background: var(--err); border-color: var(--err); color: #fff; }
  .detour-bar { margin-top: 0.65rem; display: flex; gap: 0.45rem; flex-wrap: wrap; }
  .bridge-author-form { display: flex; gap: 0.45rem; flex-wrap: wrap; margin-top: 0.5rem; align-items: center; }
  .distill-row { margin-top: 0.45rem; }
  .debrief-head { display: flex; justify-content: space-between; align-items: center; gap: 0.5rem; }
  .diag-pills { display: flex; flex-direction: column; gap: 0.35rem; margin-bottom: 0.6rem; }
  .diag-pill { padding: 0.4rem 0.65rem; border-radius: 8px; border: 1px solid rgba(23, 232, 226, 0.35); background: rgba(23, 232, 226, 0.06); font-size: 0.84rem; }
  .hint-section { margin-top: 0.6rem; }
  .link-btn { background: transparent; border: none; padding: 0; color: var(--cyan); font-size: 0.82rem; cursor: pointer; }
  .hint-buttons { display: flex; flex-wrap: wrap; gap: 0.4rem; margin-top: 0.4rem; }
  .end-bar { display: flex; gap: 0.5rem; margin-top: 0.6rem; }
  .debrief-list { margin: 0 0 0.6rem; padding-left: 1.15rem; font-size: 0.88rem; }
  .debrief-sub { margin-top: 0.6rem; display: flex; flex-direction: column; gap: 0.3rem; }
  .clip-row { display: flex; justify-content: space-between; align-items: center; gap: 0.5rem; padding: 0.3rem 0.5rem; border: 1px solid var(--border); border-radius: 6px; font-size: 0.84rem; }
  .signals-head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 0.45rem; }
  .signals-list { margin: 0; padding-left: 1.15rem; font-size: 0.85rem; }
  .stt-banner { margin-bottom: 0.75rem; padding: 0.6rem 0.75rem; border-radius: 8px; border: 1px solid var(--border); background: rgba(23, 232, 226, 0.06); }
  .stt-banner-row { display: flex; align-items: center; justify-content: space-between; gap: 0.65rem; flex-wrap: wrap; }
  .stt-bar { margin-top: 0.4rem; height: 6px; border-radius: 999px; background: rgba(255, 255, 255, 0.08); overflow: hidden; }
  .stt-fill { height: 100%; background: var(--cyan); border-radius: 999px; transition: width 0.25s ease; }
  .call-stage { display: flex; align-items: center; gap: 0.9rem; flex-wrap: wrap; padding: 0.85rem 1rem; margin-bottom: 0.85rem; border-radius: 12px; border: 1px solid var(--border); background: rgba(255, 255, 255, 0.025); }
  .call-avatar { width: 52px; height: 52px; border-radius: 50%; display: grid; place-items: center; background: var(--bg); border: 2px solid var(--border); transition: border-color 0.2s ease, box-shadow 0.2s ease; flex-shrink: 0; }
  .call-avatar.speaking { border-color: var(--cyan); box-shadow: 0 0 18px rgba(23, 232, 226, 0.45); }
  .call-avatar.listening { border-color: #f42eb1; box-shadow: 0 0 18px rgba(244, 46, 177, 0.45); }
  .call-avatar.thinking { border-color: #b47cff; box-shadow: 0 0 18px rgba(180, 124, 255, 0.4); }
  .call-initial { font-size: 1.35rem; font-weight: 700; color: var(--text); }
  .call-meta { flex: 1; min-width: 180px; }
  .call-name { font-size: 1.02rem; }
  .call-status { margin-top: 0.2rem; color: var(--cyan); }
  .call-controls { display: flex; align-items: center; gap: 0.45rem; flex-wrap: wrap; }
  .mic-meter { display: inline-flex; align-items: center; gap: 2px; height: 22px; padding: 0 7px; border-radius: 999px; border: 1px solid var(--border); background: rgba(255, 255, 255, 0.03); }
  .mic-meter i { display: block; width: 3px; border-radius: 2px; background: var(--cyan); opacity: 0.55; transition: height 75ms ease-out, opacity 120ms ease; }
  .mic-meter.live { border-color: rgba(244, 46, 177, 0.5); }
  .mic-meter.live i { background: #f42eb1; opacity: 0.95; }
  .tiny { font-size: 0.78rem; }
</style>
