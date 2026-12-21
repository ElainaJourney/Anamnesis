<script>
  /**
   * ProsodyLabView.svelte — Unified Pronunciation & Intonation Trainer (nested under Languages).
   *
   * Uses native Rust microphone recording (`AudioToolbox` on macOS, `pw-record`/`parecord`/`arecord`
   * on Linux) inside Tauri so `WKWebView`'s missing `navigator.mediaDevices` never blocks learners!
   * Always displays the exact voice & STT engine badges and offers a 1-click installer for
   * offline neural Whisper STT + Piper VITS voices via `sherpa-onnx`.
   */
  import { onDestroy, onMount } from 'svelte';
  import {
    evaluatePronunciation,
    evaluatePronunciationAttempt,
    getNativeMicLiveStatus,
    getOnnxRuntimeStatus,
    getProsodyReferenceAudio,
    getSpeechDownloadProgress,
    installLocalSpeechPack,
    isTauriRuntime,
    listProsodyDrills,
    previewProsodyCurveWav,
    recordEvent,
    releaseNativeMic,
    startNativeMicRecording,
    stopNativeMicRecording,
    toMediaUrl,
    updateUserPreferences,
    warmNativeMic,
    warmSpeechRuntime
  } from './api.js';
  import { toBcp47 as sharedToBcp47, VOICE_LANGUAGES } from './languages.js';

  let {
    characters = [],
    nativeLanguage = 'en',
    practiceVoiceStyle = '',
    practiceVoiceSource = '',
    practiceOverrideInstructor = false,
    onConfigUpdated = () => {},
    onStreakUpdated = () => {},
    onJumpToLesson = null
  } = $props();

  let localGeneratedVoice = $state(null); // null | 'fem' | 'masc' | 'char:<id>'
  let localOverrideInstructor = $state(null); // null | boolean

  let drills = $state([]);
  let selectedIdx = $state(0);
  let recording = $state(false);
  let scoring = $state(false);
  let installingPack = $state(false);
  let selectedTier = $state('auto'); // 'auto' | 'light' | 'balanced' | 'high'
  let selectedVoiceLang = $state('');
  let manualVoiceLangChosen = $state(false);
  let speechStatus = $state(null);
  let liveProgress = $state(null);
  let progressTimer = null;
  let errorMsg = $state('');
  let attemptResult = $state(null);
  let playingVoice = $state(false);
  let playingHum = $state(false);
  let lastEngineLabel = $state('');
  let manualTranscript = $state('');
  let manualReport = $state(null);
  let ttsExtractedCurve = $state(null);
  let usedNativeMic = false;
  let micLevel = $state(0);
  let micWarm = $state(false);
  let micMeterTimer = null;

  // Browser-preview WebAudio fallback internals (used only outside Tauri)
  let audioCtx = null;
  let mediaStream = null;
  let processorNode = null;
  let pcmChunks = [];
  let captureSampleRate = 16000;
  let previewAudio = null;

  let speechRec = null;
  let speechTranscriptParts = [];

  const activeDrill = $derived(drills[selectedIdx] || null);
  const prosodyEval = $derived(attemptResult?.prosody || null);
  const wordReport = $derived(attemptResult?.pronunciation || manualReport || null);
  const hasInstructorClip = $derived(Boolean(activeDrill?.courseId && activeDrill?.mediaAsset));
  const drillLang = $derived(activeDrill?.language || nativeLanguage || 'de');
  const installedStylesForDrill = $derived(
    speechStatus?.installedVoiceStylesByLanguage?.[drillLang] || []
  );
  const savedGeneratedVoice = $derived(practiceVoiceSource || practiceVoiceStyle || '');
  const activeGeneratedVoice = $derived.by(() => {
    const cand = localGeneratedVoice ?? savedGeneratedVoice;
    if (cand.startsWith('char:')) {
      const id = cand.slice(5);
      if (characters.some((c) => c.id === id)) return cand;
    }
    if (cand === 'fem' || cand === 'masc') return cand;
    if (installedStylesForDrill.includes('fem')) return 'fem';
    if (installedStylesForDrill.includes('masc')) return 'masc';
    return 'fem';
  });
  const isOverridingInstructor = $derived(
    localOverrideInstructor ?? Boolean(practiceOverrideInstructor)
  );
  const effectiveSource = $derived(
    hasInstructorClip && !isOverridingInstructor ? 'instructor' : activeGeneratedVoice
  );
  const activeTargetCurve = $derived(
    effectiveSource !== 'instructor' && ttsExtractedCurve?.semitones?.length
      ? ttsExtractedCurve
      : activeDrill?.referenceCurve
  );
  const selectedCharacter = $derived.by(() => {
    if (!effectiveSource.startsWith('char:')) return null;
    const id = effectiveSource.slice(5);
    return characters.find((c) => c.id === id) || null;
  });

  function resolveCharacterFallbackRegister(ch) {
    if (ch && typeof ch.voiceSpectrum === 'number' && Number.isFinite(ch.voiceSpectrum)) {
      return ch.voiceSpectrum < 0 ? 'masc' : 'fem';
    }
    const pack = String(ch?.voicePack || '').toLowerCase();
    if (pack.includes('thorsten') || pack.includes('ryan') || pack.includes('joe') || pack.includes('davefx') || pack.includes('tom')) {
      return 'masc';
    }
    return 'fem';
  }

  $effect(() => {
    if (!manualVoiceLangChosen) {
      const cand = activeDrill?.language || nativeLanguage || 'de';
      selectedVoiceLang = VOICE_LANGUAGES.some((l) => l.iso === cand)
        ? cand
        : (nativeLanguage || 'de');
    }
  });

  function toBcp47(langIso) {
    return sharedToBcp47(langIso, 'de-DE');
  }

  function sttBadgeLabel(src) {
    if (src === 'whisper_local') return 'Whisper Offline STT';
    if (src === 'web_speech') return 'Browser Speech Recognition';
    return 'STT Not Installed';
  }

  function chipTone(score) {
    if (score >= 85) return 'ok';
    if (score >= 60) return 'mid';
    return 'low';
  }

  function curveToPath(values, width = 520, height = 140, pad = 16) {
    if (!values || values.length === 0) return '';
    const clamped = values.map((v) => Math.max(-8, Math.min(8, Number(v) || 0)));
    const stepX = values.length > 1 ? (width - pad * 2) / (values.length - 1) : 0;
    return clamped
      .map((semi, i) => {
        const x = pad + i * stepX;
        const normY = (8 - semi) / 16;
        const y = pad + normY * (height - pad * 2);
        return `${i === 0 ? 'M' : 'L'} ${x.toFixed(1)} ${y.toFixed(1)}`;
      })
      .join(' ');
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

  function stopPlayback() {
    if (previewAudio) {
      previewAudio.pause();
      previewAudio = null;
    }
    if (typeof window !== 'undefined' && window.speechSynthesis) {
      try {
        window.speechSynthesis.cancel();
      } catch (_) {}
    }
    playingVoice = false;
    playingHum = false;
  }

  function resetDrillState() {
    stopPlayback();
    manualVoiceLangChosen = false;
    attemptResult = null;
    manualReport = null;
    manualTranscript = '';
    errorMsg = '';
    lastEngineLabel = '';
    ttsExtractedCurve = null;
  }

  function startProgressPolling() {
    if (progressTimer) return;
    progressTimer = setInterval(async () => {
      const p = await getSpeechDownloadProgress().catch(() => null);
      liveProgress = p;
      if (!p || !p.active) {
        clearInterval(progressTimer);
        progressTimer = null;
        installingPack = false;
        await refreshSpeechStatus();
      }
    }, 350);
  }

  async function refreshSpeechStatus() {
    speechStatus = await getOnnxRuntimeStatus().catch(() => null);
    if (speechStatus?.downloadProgress?.active) {
      liveProgress = speechStatus.downloadProgress;
      startProgressPolling();
    }
  }

  async function loadDrills() {
    drills = (await listProsodyDrills().catch(() => [])) || [];
    selectedIdx = 0;
    resetDrillState();
    await refreshSpeechStatus();
  }

  async function installSpeechPackNow() {
    if (installingPack || liveProgress?.active) return;
    errorMsg = '';
    installingPack = true;
    startProgressPolling();
    try {
      const lang = selectedVoiceLang || activeDrill?.language || nativeLanguage || 'de';
      const styleArg =
        effectiveSource === 'fem' || effectiveSource === 'masc'
          ? effectiveSource
          : selectedCharacter && !selectedCharacter.voicePack
            ? resolveCharacterFallbackRegister(selectedCharacter)
            : null;
      const updated = await installLocalSpeechPack(lang, selectedTier, styleArg);
      if (updated) speechStatus = updated;
      const p = await getSpeechDownloadProgress().catch(() => liveProgress);
      liveProgress = p;
      if (!p || !p.active) {
        installingPack = false;
      }
    } catch (err) {
      errorMsg = `Could not install offline speech pack: ${err}`;
      installingPack = false;
    }
  }

  async function ensureRegisterPackInstalled(reg) {
    if (installedStylesForDrill.includes(reg) || installingPack || liveProgress?.active) return;
    errorMsg = '';
    installingPack = true;
    startProgressPolling();
    try {
      const updated = await installLocalSpeechPack(drillLang, selectedTier, reg);
      if (updated) speechStatus = updated;
      const p = await getSpeechDownloadProgress().catch(() => liveProgress);
      liveProgress = p;
      if (!p || !p.active) {
        installingPack = false;
      }
    } catch (err) {
      errorMsg = `Could not download ${reg === 'fem' ? 'feminine' : 'masculine'} voice: ${err}`;
      installingPack = false;
    }
  }

  function persistVoicePrefs(patch) {
    updateUserPreferences(patch)
      .then((cfg) => {
        if (cfg) onConfigUpdated(cfg);
      })
      .catch(() => {});
  }

  async function handleSourceChange(choice) {
    stopPlayback();
    lastEngineLabel = '';
    ttsExtractedCurve = null;
    if (choice === 'instructor') {
      localOverrideInstructor = false;
      persistVoicePrefs({ practiceOverrideInstructor: false });
      return;
    }

    localGeneratedVoice = choice;
    const patch = { practiceVoiceSource: choice };
    if (choice === 'fem' || choice === 'masc') {
      patch.practiceVoiceStyle = choice;
    }
    // Switching away from Instructor Recording on an instructor drill overrides instructor
    // recordings globally until switched back to Instructor Recording.
    if (hasInstructorClip) {
      localOverrideInstructor = true;
      patch.practiceOverrideInstructor = true;
    }
    persistVoicePrefs(patch);

    if (choice === 'fem' || choice === 'masc') {
      await ensureRegisterPackInstalled(choice);
    } else if (choice.startsWith('char:')) {
      const ch = characters.find((c) => c.id === choice.slice(5));
      if (ch && !ch.voicePack) {
        await ensureRegisterPackInstalled(resolveCharacterFallbackRegister(ch));
      }
    }
  }

  async function playVoiceReference() {
    if (!activeDrill) return;
    errorMsg = '';
    stopPlayback();
    playingVoice = true;

    try {
      const activeChar = selectedCharacter;
      const isTts = effectiveSource === 'fem' || effectiveSource === 'masc';
      const ref = await getProsodyReferenceAudio({
        text: activeDrill.targetText,
        languageIso: activeDrill.language || 'de',
        focus: activeDrill.focus || 'intonation',
        referenceCurve: activeDrill.referenceCurve,
        courseId: activeDrill.courseId || null,
        moduleId: activeDrill.moduleId || null,
        lessonId: activeDrill.lessonId || null,
        mediaAsset: activeDrill.mediaAsset || null,
        voiceStyle: isTts ? effectiveSource : null,
        characterId: activeChar ? activeChar.id : null,
        preferTts: isTts
      });
      lastEngineLabel = ref?.engineLabel || 'System Voice';
      if (ref?.source !== 'teacher_media' && ref?.extractedCurve?.semitones?.length) {
        ttsExtractedCurve = ref.extractedCurve;
      }

      if (ref?.source === 'teacher_media' && ref.filePath) {
        const audio = new Audio(toMediaUrl(ref.filePath));
        previewAudio = audio;
        const startSec = Math.max(0, Number(activeDrill.startSec) || 0);
        const endSec = Number(activeDrill.endSec) || 0;
        audio.onloadedmetadata = () => {
          if (startSec > 0 && startSec < audio.duration) audio.currentTime = startSec;
        };
        audio.ontimeupdate = () => {
          if (endSec > startSec && audio.currentTime >= endSec) {
            audio.pause();
            playingVoice = false;
          }
        };
        audio.onended = () => (playingVoice = false);
        audio.onerror = () => (playingVoice = false);
        await audio.play();
      } else if (ref?.wavDataUrl) {
        const audio = new Audio(ref.wavDataUrl);
        previewAudio = audio;
        audio.onended = () => (playingVoice = false);
        audio.onerror = () => (playingVoice = false);
        await audio.play();
      } else if (typeof window !== 'undefined' && window.speechSynthesis) {
        const utter = new SpeechSynthesisUtterance(ref?.spokenText || activeDrill.targetText);
        utter.lang = toBcp47(activeDrill.language);
        utter.rate = activeDrill.focus === 'vowel_length' ? 0.84 : 0.96;
        utter.pitch = 1.0;
        utter.onend = () => (playingVoice = false);
        utter.onerror = () => (playingVoice = false);
        window.speechSynthesis.speak(utter);
      } else {
        playingVoice = false;
        await playCurveHum();
      }
    } catch (err) {
      errorMsg = `Could not play voice reference: ${err}`;
      playingVoice = false;
    }
  }

  async function playCurveHum() {
    if (!activeDrill) return;
    errorMsg = '';
    stopPlayback();
    playingHum = true;
    lastEngineLabel = 'Harmonic Pitch Guide';
    try {
      const dataUrl = await previewProsodyCurveWav(activeTargetCurve, 196.0);
      if (!dataUrl) {
        playingHum = false;
        return;
      }
      previewAudio = new Audio(dataUrl);
      previewAudio.onended = () => (playingHum = false);
      previewAudio.onerror = () => (playingHum = false);
      await previewAudio.play();
    } catch (err) {
      errorMsg = `Could not play melody preview: ${err}`;
      playingHum = false;
    }
  }

  function startSpeechRecognition() {
    speechTranscriptParts = [];
    if (typeof window === 'undefined') return;
    const Rec = window.SpeechRecognition || window.webkitSpeechRecognition;
    if (!Rec) return;
    try {
      const rec = new Rec();
      rec.lang = toBcp47(activeDrill?.language);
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

  async function stopSpeechRecognition() {
    if (!speechRec) return '';
    const rec = speechRec;
    speechRec = null;
    try {
      rec.stop();
      await new Promise((resolve) => setTimeout(resolve, 140));
    } catch (_) {}
    return speechTranscriptParts.join(' ').trim();
  }

  function cleanupAudioCapture() {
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
      if (st) {
        micWarm = Boolean(st.warm);
        micLevel = Number(st.level || 0);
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

  async function startRecording() {
    errorMsg = '';
    attemptResult = null;
    manualReport = null;
    const wasPlaying = playingVoice || playingHum;
    stopPlayback();
    usedNativeMic = false;

    if (isTauriRuntime()) {
      try {
        await startNativeMicRecording(!wasPlaying);
        usedNativeMic = true;
        recording = true;
        startMicMeterPoll();
        return;
      } catch (nativeErr) {
        if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
          errorMsg = String(nativeErr);
          return;
        }
      }
    }

    if (!navigator.mediaDevices || !navigator.mediaDevices.getUserMedia) {
      errorMsg = 'Microphone capture is unavailable in this environment.';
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
      };
      source.connect(processorNode);
      processorNode.connect(audioCtx.destination);
      recording = true;
      startSpeechRecognition();
    } catch (err) {
      cleanupAudioCapture();
      errorMsg = `Microphone permission denied or unavailable: ${err}`;
    }
  }

  async function stopAndScore() {
    if (!recording || !activeDrill) return;
    recording = false;
    scoring = true;
    try {
      let b64 = '';
      let browserTx = '';
      if (usedNativeMic) {
        const clip = await stopNativeMicRecording();
        b64 = clip?.wavBase64 || '';
        usedNativeMic = false;
      } else {
        const chunks = pcmChunks.slice();
        const sr = captureSampleRate;
        cleanupAudioCapture();
        browserTx = await stopSpeechRecognition();
        if (chunks.length === 0) {
          errorMsg = 'No audio captured — try speaking for at least half a second.';
          scoring = false;
          return;
        }
        b64 = encodePcmToWavBase64(chunks, sr);
      }

      if (!b64) {
        errorMsg = 'No audio captured — check your microphone input and try again.';
        scoring = false;
        return;
      }

      const res = await evaluatePronunciationAttempt({
        wavBase64: b64,
        referenceCurve: activeTargetCurve,
        focus: activeDrill.focus || 'intonation',
        expectedText: activeDrill.targetText,
        languageIso: activeDrill.language || 'de',
        courseId: activeDrill.courseId || null,
        fallbackTranscript: browserTx || null
      });
      attemptResult = res;

      if (res) {
        const scorePct = Number(res.combinedScore ?? res.prosody?.overallScore ?? 0);
        const updatedStreak = await recordEvent({
          id: '',
          timestamp: '',
          client: 'anamnesis-desktop',
          verb: 'practiced',
          modality: 'speaking',
          target: {
            courseId: activeDrill.courseId || 'loci-pronunciation',
            lessonId: activeDrill.lessonId || activeDrill.id,
            itemId: activeDrill.id,
            platform: 'anamnesis-pronunciation-yin-dtw',
            title: activeDrill.targetText
          },
          evaluations: [
            {
              concept: `pronunciation:${activeDrill.focus}`,
              outcome: scorePct >= 65 ? 'pass' : 'fail',
              fsrsRating: scorePct >= 85 ? 4 : scorePct >= 65 ? 3 : 2
            }
          ],
          result: {
            score: Number((scorePct / 100).toFixed(2)),
            durationSec: 10,
            graded: true
          }
        }).catch(() => null);
        if (updatedStreak) onStreakUpdated(updatedStreak);
      }
    } catch (err) {
      errorMsg = `Could not score recording: ${err}`;
    } finally {
      scoring = false;
    }
  }

  async function checkManualTranscript() {
    if (!activeDrill || !manualTranscript.trim()) return;
    errorMsg = '';
    try {
      const rep = await evaluatePronunciation({
        spokenText: manualTranscript.trim(),
        expectedText: activeDrill.targetText,
        languageIso: activeDrill.language || 'de',
        courseId: activeDrill.courseId || null
      });
      manualReport = rep;
    } catch (err) {
      errorMsg = `Could not check transcript: ${err}`;
    }
  }

  onMount(() => {
    loadDrills();
    warmSpeechRuntime().catch(() => null);
    if (isTauriRuntime()) {
      warmNativeMic()
        .then(() => {
          micWarm = true;
          startMicMeterPoll();
        })
        .catch(() => null);
    }
  });
  onDestroy(() => {
    stopPlayback();
    stopSpeechRecognition();
    cleanupAudioCapture();
    stopMicMeterPoll();
    if (isTauriRuntime()) releaseNativeMic().catch(() => null);
    if (progressTimer) clearInterval(progressTimer);
  });
</script>

<div class="prosody-wrap">
  <div class="card prosody-header">
    <div class="header-top">
      <div>
        <div class="title-row">
          <h3>🎙 Pronunciation &amp; Intonation Trainer</h3>
        </div>
        <p class="muted" style="margin:0.35rem 0 0;">
          Listen to the target phrase, then record yourself to compare clarity, pitch, rhythm, and stress.
        </p>
      </div>
      {#if speechStatus}
        <div class="pack-controls">
          <select
            class="tier-select"
            aria-label="Voice pack language"
            value={selectedVoiceLang || activeDrill?.language || nativeLanguage || 'de'}
            onchange={(e) => {
              selectedVoiceLang = e.currentTarget.value;
              manualVoiceLangChosen = true;
            }}
            disabled={installingPack}
          >
            {#each VOICE_LANGUAGES as lang}
              <option value={lang.iso}>{lang.label}</option>
            {/each}
          </select>
          <select
            class="tier-select"
            aria-label="Speech model hardware tier"
            bind:value={selectedTier}
            onchange={() => {
              if (speechStatus?.pluginInstalled && !installingPack && !liveProgress?.active) {
                installSpeechPackNow();
              }
            }}
            disabled={installingPack}
          >
            <option value="auto">✨ Auto ({speechStatus.recommendedTier || 'balanced'})</option>
            <option value="light">⚡ Light (Old PC · Tiny)</option>
            <option value="balanced">⚖️ Balanced (Base)</option>
            <option value="high">🎯 High (Strong CPU · Small)</option>
            <option value="turbo">🚀 Turbo (Large-v3-Turbo · Best Accuracy)</option>
          </select>
          <button
            type="button"
            class="secondary small"
            disabled={installingPack || Boolean(liveProgress?.active)}
            onclick={installSpeechPackNow}
          >
            {#if installingPack || liveProgress?.active}
              ⬇ Installing… {liveProgress?.percent ?? 0}%
            {:else if !speechStatus.piperReady || !speechStatus.whisperReady}
              ⬇ Install Speech Pack
            {:else}
              ↻ Switch / Add Tier
            {/if}
          </button>
        </div>
      {/if}
    </div>
    {#if installingPack || liveProgress?.active}
      <div class="dl-progress-wrap">
        <div class="dl-progress-row">
          <span class="small-txt">
            {liveProgress?.stage || 'Starting download…'}
            {#if liveProgress?.totalMb}
              · {liveProgress.downloadedMb} / {liveProgress.totalMb} MB
            {:else if (liveProgress?.downloadedMb || 0) > 0}
              · {liveProgress.downloadedMb} MB
            {/if}
            {#if (liveProgress?.speedMbps || 0) > 0}
              · {liveProgress.speedMbps} MB/s
            {/if}
          </span>
          <strong class="small-txt" style="color:var(--cyan);">{liveProgress?.percent ?? 0}%</strong>
        </div>
        <div class="bar">
          <div class="fill cyan" style={`width:${liveProgress?.percent ?? 0}%`}></div>
        </div>
      </div>
    {:else if liveProgress?.error}
      <div class="err-box">{liveProgress.error}</div>
    {/if}
    {#if speechStatus}
      <div class="engine-strip">
        <span class={`engine-chip ${speechStatus.piperReady ? 'ok' : ''}`}>
          Voice: {speechStatus.activeTtsEngine === 'none' ? 'Browser Fallback' : speechStatus.activeTtsEngine}
        </span>
        <span class={`engine-chip ${speechStatus.installedVoiceLanguages?.length ? 'ok' : ''}`}>
          Voices: {speechStatus.installedVoiceLanguages?.length
            ? speechStatus.installedVoiceLanguages.map((l) => l.toUpperCase()).join(' · ')
            : 'System Fallback'}
        </span>
        <span class={`engine-chip ${speechStatus.whisperReady ? 'ok' : ''}`}>
          STT: {speechStatus.activeSttEngine === 'none'
            ? 'Not Installed (Prosody Active)'
            : `${speechStatus.activeSttEngine}${speechStatus.installedWhisperTier ? ` (${speechStatus.installedWhisperTier})` : ''}`}
        </span>
        {#if speechStatus.hardwareSummary}
          <span class="engine-chip">{speechStatus.hardwareSummary}</span>
        {/if}
      </div>
    {/if}
  </div>

  {#if drills.length === 0}
    <div class="card muted">Loading pronunciation drills…</div>
  {:else}
    <div class="card drill-bar">
      <label class="drill-label">
        <span class="muted small-txt">Choose Phrase Drill</span>
        <select class="drill-select" bind:value={selectedIdx} onchange={resetDrillState}>
          {#each drills as d, i}
            <option value={i}>
              [{d.focus}] {d.targetText} — {d.title}
            </option>
          {/each}
        </select>
      </label>
      {#if activeDrill && activeDrill.courseId && activeDrill.moduleId && activeDrill.lessonId && onJumpToLesson}
        <button
          type="button"
          class="secondary small"
          onclick={() =>
            onJumpToLesson({
              courseId: activeDrill.courseId,
              moduleId: activeDrill.moduleId,
              lessonId: activeDrill.lessonId,
              startSec: activeDrill.startSec ?? 0
            })
          }
        >
          {activeDrill.mediaKind === 'audio' ? '🎧 Open Source Audio' : '🎬 Open Source Video'}
        </button>
      {/if}
    </div>

    {#if activeDrill}
      <div class="card stage-card">
        <div class="stage-meta">
          <span class="badge ok">{activeDrill.focus.replace('_', ' ')}</span>
          <span class="muted small-txt">{activeDrill.title}</span>
          {#if lastEngineLabel}
            <span class="badge engine-live">Played via: {lastEngineLabel}</span>
          {/if}
        </div>
        <h2 class="target-phrase">"{activeDrill.targetText}"</h2>
        <p class="muted" style="margin-top:0;">{activeDrill.prompt}</p>

        <div class="svg-frame">
          <svg viewBox="0 0 520 140" class="melody-svg" role="img" aria-label="Pitch melody curve">
            <line x1="16" y1="70" x2="504" y2="70" stroke="rgba(255,255,255,0.12)" stroke-dasharray="4 4" />
            <line x1="16" y1="35" x2="504" y2="35" stroke="rgba(255,255,255,0.06)" />
            <line x1="16" y1="105" x2="504" y2="105" stroke="rgba(255,255,255,0.06)" />
            <path
              d={curveToPath(
                prosodyEval ? prosodyEval.alignedRefSemitones : activeTargetCurve.semitones
              )}
              fill="none"
              stroke="#17e8e2"
              stroke-width="3.2"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
            {#if prosodyEval && prosodyEval.alignedAttemptSemitones.length > 0}
              <path
                d={curveToPath(prosodyEval.alignedAttemptSemitones)}
                fill="none"
                stroke="#f42eb1"
                stroke-width="2.8"
                stroke-dasharray="6 4"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
            {/if}
          </svg>
          <div class="legend">
            <span><i class="dot-ref"></i> Target Melody</span>
            {#if prosodyEval}
              <span><i class="dot-att"></i> Your Voice (aligned)</span>
            {/if}
          </div>
        </div>

        <div class="action-row">
          {#key hasInstructorClip}
            <select
              class="voice-select"
              aria-label="Reference voice"
              value={effectiveSource}
              onchange={(e) => handleSourceChange(e.currentTarget.value)}
            >
              {#if hasInstructorClip}
                <option value="instructor">🎙 Instructor Recording</option>
              {/if}
              <option value="fem">🗣 Feminine Voice (TTS)</option>
              <option value="masc">🗣 Masculine Voice (TTS)</option>
              {#if characters.length > 0}
                <optgroup label="Characters">
                  {#each characters as ch (ch.id)}
                    <option value={`char:${ch.id}`}>
                      {ch.name}{ch.role ? ` · ${ch.role}` : ''}
                    </option>
                  {/each}
                </optgroup>
              {/if}
            </select>
          {/key}
          <button type="button" class="secondary" disabled={playingVoice} onclick={playVoiceReference}>
            {playingVoice ? '🔊 Playing…' : '🔊 Hear Voice'}
          </button>
          <button type="button" class="secondary" disabled={playingHum} onclick={playCurveHum}>
            {playingHum ? '🎵 Humming…' : '🎵 Hum Curve'}
          </button>
          {#if !recording}
            <button type="button" disabled={scoring} onclick={startRecording}>
              {scoring ? 'Scoring…' : '🎙 Record & Check'}
            </button>
          {:else}
            <button type="button" class="rec-stop" onclick={stopAndScore}>
              ⏹ Stop &amp; Score
            </button>
          {/if}
          {#if recording || micWarm}
            <span
              class="mic-meter"
              class:live={recording}
              title={recording ? 'Live microphone level' : 'Microphone warm and ready'}
              aria-label="Live microphone level"
            >
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 1.45) * 78)}%`}></i>
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 1.15) * 78)}%`}></i>
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 0.9) * 78)}%`}></i>
              <i style={`height:${Math.round(22 + Math.min(1, micLevel * 0.7) * 78)}%`}></i>
            </span>
          {/if}
        </div>

        {#if errorMsg}
          <div class="err-box">{errorMsg}</div>
        {/if}

        {#if attemptResult || wordReport}
          <div class="score-panel">
            {#if attemptResult}
              <div class="overall-score">
                <strong>{attemptResult.combinedScore}%</strong>
                <span class="muted small-txt">Overall match</span>
                <span class="badge">{sttBadgeLabel(attemptResult.sttSource)}</span>
              </div>
              <div class="meter-grid">
                <div class="meter">
                  <div class="meter-label">
                    <span>Words &amp; Sounds</span>
                    <strong>{attemptResult.pronunciation ? `${attemptResult.pronunciation.overallScore}%` : '—'}</strong>
                  </div>
                  <div class="bar">
                    <div
                      class="fill gold"
                      style={`width:${attemptResult.pronunciation ? attemptResult.pronunciation.overallScore : 0}%`}
                    ></div>
                  </div>
                </div>
                <div class="meter">
                  <div class="meter-label"><span>Pitch Flow</span><strong>{prosodyEval.pitchContourScore}%</strong></div>
                  <div class="bar"><div class="fill cyan" style={`width:${prosodyEval.pitchContourScore}%`}></div></div>
                </div>
                <div class="meter">
                  <div class="meter-label"><span>Rhythm / Length</span><strong>{prosodyEval.rhythmScore}%</strong></div>
                  <div class="bar"><div class="fill purple" style={`width:${prosodyEval.rhythmScore}%`}></div></div>
                </div>
                <div class="meter">
                  <div class="meter-label"><span>Stress Peak</span><strong>{prosodyEval.stressScore}%</strong></div>
                  <div class="bar"><div class="fill pink" style={`width:${prosodyEval.stressScore}%`}></div></div>
                </div>
              </div>
            {/if}

            {#if wordReport}
              <div class="heard-block">
                {#if attemptResult?.transcript}
                  <div class="muted small-txt">Heard: <strong>"{attemptResult.transcript}"</strong></div>
                {/if}
                <div class="word-chips">
                  {#each wordReport.syllables as syl}
                    <span class={`word-chip ${chipTone(syl.score)}`} title={`Expected /${syl.expectedIpa}/`}>
                      <strong>{syl.token}</strong>
                      <span class="ipa-sub">/{syl.expectedIpa}/ · {syl.score}%</span>
                    </span>
                  {/each}
                </div>
              </div>
            {/if}

            {#if attemptResult?.coachingTips?.length}
              <ul class="tips-list">
                {#each attemptResult.coachingTips as tip}
                  <li>{tip}</li>
                {/each}
              </ul>
            {/if}
          </div>
        {/if}

        <details class="manual-escape">
          <summary class="muted small-txt">Check or test transcript manually</summary>
          <div class="manual-row">
            <input
              type="text"
              class="manual-input"
              placeholder={`Type what you said for "${activeDrill.targetText}"…`}
              bind:value={manualTranscript}
              onkeydown={(e) => {
                if (e.key === 'Enter') checkManualTranscript();
              }}
            />
            <button type="button" class="secondary small" onclick={checkManualTranscript}>
              Check Words
            </button>
          </div>
        </details>
      </div>
    {/if}
  {/if}
</div>

<style>
  .prosody-wrap {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .header-top {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .pack-controls {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .tier-select {
    padding: 0.36rem 0.55rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-family: inherit;
    font-size: 0.8rem;
  }

  .engine-strip {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
    margin-top: 0.65rem;
  }

  .dl-progress-wrap {
    margin-top: 0.65rem;
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .dl-progress-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .engine-chip {
    font-size: 0.76rem;
    padding: 0.18rem 0.55rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--muted);
  }

  .engine-chip.ok {
    border-color: rgba(23, 232, 226, 0.5);
    color: var(--text);
  }

  .engine-live {
    border-color: rgba(23, 232, 226, 0.45);
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .title-row h3 {
    margin: 0;
  }

  .drill-bar {
    display: flex;
    justify-content: space-between;
    align-items: flex-end;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .drill-label {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    flex: 1;
    min-width: 240px;
  }

  .drill-select {
    width: 100%;
    padding: 0.48rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-family: inherit;
    font-size: 0.9rem;
  }

  .stage-meta {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .target-phrase {
    margin: 0.65rem 0 0.25rem;
    font-size: 1.45rem;
  }

  .svg-frame {
    background: rgba(15, 10, 30, 0.72);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.65rem 0.75rem 0.5rem;
    margin: 0.9rem 0;
  }

  .melody-svg {
    width: 100%;
    height: 140px;
    display: block;
  }

  .legend {
    display: flex;
    gap: 1.2rem;
    font-size: 0.78rem;
    color: var(--muted);
    margin-top: 0.3rem;
  }

  .dot-ref,
  .dot-att {
    display: inline-block;
    width: 12px;
    height: 3px;
    border-radius: 2px;
    margin-right: 0.35rem;
    vertical-align: middle;
  }

  .dot-ref {
    background: #17e8e2;
  }

  .dot-att {
    background: #f42eb1;
  }

  .action-row {
    display: flex;
    gap: 0.6rem;
    flex-wrap: wrap;
    align-items: center;
  }

  .voice-select {
    padding: 0.45rem 0.72rem;
    font-size: 0.85rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    max-width: 240px;
  }

  .rec-stop {
    background: var(--err);
    border-color: var(--err);
    color: #fff;
  }

  .mic-meter {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    height: 22px;
    padding: 0 7px;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: rgba(255, 255, 255, 0.03);
  }

  .mic-meter i {
    display: block;
    width: 3px;
    border-radius: 2px;
    background: var(--cyan);
    opacity: 0.55;
    transition: height 75ms ease-out, opacity 120ms ease;
  }

  .mic-meter.live {
    border-color: rgba(244, 46, 177, 0.5);
  }

  .mic-meter.live i {
    background: #f42eb1;
    opacity: 0.95;
  }

  .err-box {
    margin-top: 0.75rem;
    padding: 0.6rem 0.75rem;
    border-radius: 8px;
    border-left: 4px solid var(--err);
    background: rgba(255, 107, 157, 0.1);
    font-size: 0.88rem;
  }

  .score-panel {
    margin-top: 1rem;
    padding-top: 1rem;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .overall-score {
    display: flex;
    align-items: baseline;
    gap: 0.55rem;
    flex-wrap: wrap;
  }

  .overall-score strong {
    font-size: 1.8rem;
    color: var(--cyan);
  }

  .meter-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 0.7rem;
  }

  .meter-label {
    display: flex;
    justify-content: space-between;
    font-size: 0.82rem;
    margin-bottom: 0.25rem;
  }

  .bar {
    height: 7px;
    border-radius: 99px;
    background: var(--border);
    overflow: hidden;
  }

  .fill {
    height: 100%;
    border-radius: 99px;
  }

  .fill.gold {
    background: #f6c453;
  }

  .fill.cyan {
    background: #17e8e2;
  }

  .fill.purple {
    background: var(--purple);
  }

  .fill.pink {
    background: #f42eb1;
  }

  .heard-block {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .word-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
  }

  .word-chip {
    display: inline-flex;
    flex-direction: column;
    padding: 0.3rem 0.55rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    font-size: 0.84rem;
    line-height: 1.25;
  }

  .word-chip.ok {
    border-color: rgba(23, 232, 226, 0.45);
    background: rgba(23, 232, 226, 0.1);
  }

  .word-chip.mid {
    border-color: rgba(246, 196, 83, 0.5);
    background: rgba(246, 196, 83, 0.1);
  }

  .word-chip.low {
    border-color: rgba(244, 46, 177, 0.5);
    background: rgba(244, 46, 177, 0.12);
  }

  .ipa-sub {
    font-size: 0.72rem;
    color: var(--muted);
  }

  .tips-list {
    margin: 0;
    padding-left: 1.2rem;
    font-size: 0.9rem;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .manual-escape {
    margin-top: 0.9rem;
    padding-top: 0.65rem;
    border-top: 1px solid var(--border);
  }

  .manual-escape summary {
    cursor: pointer;
    user-select: none;
  }

  .manual-row {
    display: flex;
    gap: 0.5rem;
    margin-top: 0.55rem;
    flex-wrap: wrap;
  }

  .manual-input {
    flex: 1;
    min-width: 200px;
    padding: 0.42rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-family: inherit;
    font-size: 0.88rem;
  }

  .small-txt {
    font-size: 0.8rem;
  }
</style>
