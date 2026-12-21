<script>
  /**
   * SyncView.svelte — Unified Streaks, Friends & Progressive Decentralization (Levels 0-3).
   *
   * Zero CLI:
   *   - Manage your local study profile & 1-click shareable Invite Code (`anamnesis://invite/...`)
   *   - Add study friends, view live streaks, and send 1-click accountability Cheers
   *   - Configure Progressive Decentralization tiers (Local -> Direct P2P -> Freenet -> Reticulum)
   *   - Choose your Filesystem-as-Database archive folder via the native OS picker
   */
  import { onMount } from 'svelte';
  import {
    addFriendByInvite,
    checkForAppUpdate,
    createSocialPost,
    downloadAppUpdate,
    fetchFreenetNodeBinary,
    flushFreenetOutboxNow,
    getNetworkStatus,
    getSeedBank,
    getSocialSnapshot,
    listSocialPosts,
    migrateArchiveRoot,
    pickAndSetArchiveRoot,
    pickAndSetPersonalStateFolder,
    pickDirectoryForMigration,
    previewArchiveMigration,
    removeFriendById,
    resetPersonalStateFolder,
    saveNetworkSettings,
    saveSeedBankPreferences,
    sendFriendCheer,
    setSeedBankBudget,
    sweepDownloadsInboxNow,
    syncDirectPeersNow,
    toggleSeedItemPin,
    updateLocalIdentity,
    updateUserPreferences
  } from './api.js';
  import ActionableError from './ActionableError.svelte';

  let { config = null, streak = {}, courses = [], onConfigChanged = () => {} } = $props();

  const AVATARS = ['🧭', '🦊', '📚', '🦉', '🌿', '⚡', '🎵', '🚀'];
  const CHEER_PRESETS = [
    { emoji: '🔥', message: 'Awesome streak — keep it going!' },
    { emoji: '🎉', message: 'Nice work studying today!' },
    { emoji: '💪', message: 'You got this!' }
  ];

  // Archive, safe migration & general feedback state
  let statusMsg = $state('');
  let migrationPlan = $state(null);
  let deleteOldAfterVerify = $state(false);
  let migrating = $state(false);
  let migrationError = $state(null);
  let socialError = $state('');
  let socialNotice = $state('');

  // Social snapshot from `core/src/social.rs`
  let social = $state(null);
  let displayNameInput = $state('');
  let avatarInput = $state('🧭');
  let shareStreaksInput = $state(true);
  let inviteInput = $state('');
  let busySocial = $state(false);
  let showPassportDetails = $state(false);

  // Public Study Feed (Bluesky/AT-Proto-style) & Neighborhood Channels (River/Fluxer-style)
  let activeChannel = $state('public');
  let channelPosts = $state([]);
  let postDraft = $state('');
  let postUdcInput = $state('');
  let busyPost = $state(false);
  let showRoomDirectory = $state(false);
  let syncTab = $state('social'); // 'social' | 'network' | 'storage'

  let subjectGroups = $derived.by(() => {
    const map = new Map();
    for (const c of courses || []) {
      const code = (c?.classification?.code || '0').trim();
      const label = (c?.classification?.label || c?.subject || 'General Studies').trim();
      if (!map.has(code)) {
        map.set(code, {
          udcCode: code,
          subjectLabel: label,
          subjectChannelId: `subject:${code}`,
          courses: []
        });
      }
      map.get(code).courses.push({
        courseId: c.id,
        title: c.title || c.id,
        channelId: `course:${code}:${c.id}`
      });
    }
    return Array.from(map.values()).sort((a, b) => a.udcCode.localeCompare(b.udcCode));
  });

  let activeRoomBreadcrumb = $derived.by(() => {
    if (activeChannel === 'public') return '🌐 Public Study Feed';
    const base = (social?.channels || []).find((ch) => ch.id === activeChannel);
    if (base) return `${base.label}${base.udcCode ? ` · UDC ${base.udcCode}` : ''}`;
    for (const g of subjectGroups) {
      if (g.subjectChannelId === activeChannel) {
        return `📚 Subject: ${g.subjectLabel} (UDC ${g.udcCode})`;
      }
      const match = g.courses.find((c) => c.channelId === activeChannel);
      if (match) {
        return `📚 ${g.subjectLabel} (UDC ${g.udcCode}) › ↳ ${match.title}`;
      }
    }
    return activeChannel;
  });

  // Network config & live transport health from `core/src/network.rs` + `iroh` + `freenet`
  let netConfig = $state({
    activeLevel: 'freenet',
    p2pEnabled: true,
    freenetEnabled: true,
    freenetNodeUrl: 'http://127.0.0.1:7509',
    reticulumEnabled: false,
    reticulumBridgeUrl: 'http://127.0.0.1:47292',
    keepBackgroundTray: true
  });
  let irohStatus = $state({ enabled: true, online: false, nodeId: '', relayUrl: '', lastError: null });
  let freenetStatus = $state({
    enabled: true,
    mode: 'localMirror',
    online: false,
    gatewayUrl: 'http://127.0.0.1:7509',
    wsUrl: 'ws://127.0.0.1:7509/v1/contract/command',
    binaryPath: null,
    pendingOutbox: 0,
    localContracts: 0,
    lastError: null
  });
  let seedBank = $state({
    config: { enabled: true, budgetMb: 1024, monthlyDataCapMb: null },
    totalBytes: 0,
    onDeviceSharedBytes: 0,
    pinnedBytes: 0,
    budgetBytes: 1073741824,
    uploadedBytesThisMonth: 0,
    monthlyDataCapBytes: null,
    dataCapReached: false,
    lastSeederCount: 0,
    items: []
  });
  const SEED_BUDGET_OPTIONS = [
    { mb: 0, label: '0 MB (No watched-cache donation)' },
    { mb: 500, label: '500 MB Space Donation' },
    { mb: 1024, label: '1 GB Space Donation (Default)' },
    { mb: 2048, label: '2 GB Space Donation' },
    { mb: 5120, label: '5 GB Space Donation' },
    { mb: 10240, label: '10 GB Space Donation' },
    { mb: 25600, label: '25 GB Space Donation' }
  ];
  const SEED_DATA_CAP_OPTIONS = [
    { value: 'unlimited', label: 'Unlimited Bandwidth (Default)' },
    { value: '51200', label: '50 GB / mo Donation' },
    { value: '10240', label: '10 GB / mo Donation' },
    { value: '2048', label: '2 GB / mo Donation' },
    { value: '500', label: '500 MB / mo Donation' },
    { value: '0', label: '0 MB (Pause uploads)' }
  ];
  let seedNotice = $state('');
  let updateCheck = $state(null);
  let checkingUpdate = $state(false);
  let downloadingUpdate = $state(false);
  let updateMsg = $state('');
  let transports = $state([]);
  let netNotice = $state('');
  let busySync = $state(false);
  let fetchingFreenet = $state(false);

  async function loadSocialAndNetwork() {
    const [soc, net, bank] = await Promise.all([
      getSocialSnapshot().catch(() => null),
      getNetworkStatus().catch(() => null),
      getSeedBank().catch(() => null)
    ]);
    if (soc) {
      social = soc;
      displayNameInput = soc.identity?.displayName || '';
      avatarInput = soc.identity?.avatarEmoji || '🧭';
      shareStreaksInput = soc.identity?.shareStreaks !== false;
      await loadChannelPosts(activeChannel);
    }
    if (net) {
      netConfig = { ...netConfig, ...(net.config || {}) };
      transports = net.transports || [];
      if (net.iroh) irohStatus = net.iroh;
      if (net.freenet) freenetStatus = net.freenet;
    }
    if (bank) {
      seedBank = bank;
    }
  }

  async function handleFlushFreenet() {
    netNotice = '';
    busySync = true;
    try {
      const st = await flushFreenetOutboxNow();
      if (st) freenetStatus = st;
      await loadSocialAndNetwork();
      netNotice = st && st.online
        ? 'Community Network synced queued updates!'
        : 'Updates remain safely queued in your local mirror until a Freenet node connects.';
    } catch (err) {
      netNotice = 'Could not sync queued updates: ' + String(err);
    } finally {
      busySync = false;
    }
  }

  async function handleFetchFreenet() {
    netNotice = '';
    fetchingFreenet = true;
    try {
      const st = await fetchFreenetNodeBinary();
      if (st) freenetStatus = st;
      await loadSocialAndNetwork();
      netNotice = st && st.online
        ? 'Freenet node downloaded, verified, and running in the background!'
        : (st && st.lastError) || 'Freenet node binary installed — waiting for gateway port.';
    } catch (err) {
      netNotice = 'Could not download Freenet node: ' + String(err);
    } finally {
      fetchingFreenet = false;
    }
  }

  async function handleSeedBudgetChange(event) {
    const mb = Number(event.currentTarget.value);
    seedNotice = '';
    const cap = seedBank.config?.monthlyDataCapMb ?? null;
    const updated = await saveSeedBankPreferences(mb, cap).catch(() =>
      setSeedBankBudget(mb).catch((err) => {
        seedNotice = 'Could not update seed budget: ' + String(err);
        return null;
      })
    );
    if (updated) {
      seedBank = updated;
      seedNotice = mb === 0
        ? 'Watched-cache space donation paused (active on-device & pinned favorites stay protected).'
        : `Thank you! Storage space donation updated to ${mb >= 1024 ? `${(mb / 1024).toFixed(mb % 1024 === 0 ? 0 : 1)} GB` : `${mb} MB`}.`;
    }
  }

  async function handleSeedDataCapChange(event) {
    const raw = event.currentTarget.value;
    const capMb = raw === 'unlimited' ? null : Number(raw);
    const budgetMb = seedBank.config?.budgetMb ?? 1024;
    seedNotice = '';
    const updated = await saveSeedBankPreferences(budgetMb, capMb).catch((err) => {
      seedNotice = 'Could not update bandwidth donation limit: ' + String(err);
      return null;
    });
    if (updated) {
      seedBank = updated;
      seedNotice = capMb === null
        ? 'Monthly bandwidth donation set to Unlimited — thank you for powering community learning!'
        : `Monthly bandwidth donation limit set to ${capMb >= 1024 ? `${(capMb / 1024).toFixed(0)} GB` : `${capMb} MB`} / month.`;
    }
  }

  async function handleCheckUpdates() {
    checkingUpdate = true;
    updateMsg = '';
    try {
      const rep = await checkForAppUpdate();
      updateCheck = rep;
      updateMsg = rep ? rep.message : 'Up to date.';
    } catch (err) {
      updateMsg = 'Update check failed: ' + String(err);
    } finally {
      checkingUpdate = false;
    }
  }

  async function handleDownloadUpdate() {
    if (!updateCheck || !updateCheck.update) return;
    downloadingUpdate = true;
    updateMsg = '';
    try {
      const saved = await downloadAppUpdate(updateCheck.update);
      updateMsg = `Verified installer saved to ${saved}`;
    } catch (err) {
      updateMsg = 'Download failed: ' + String(err);
    } finally {
      downloadingUpdate = false;
    }
  }

  async function handleRerunSetup() {
    await updateUserPreferences({ setupComplete: false }).catch(() => null);
    onConfigChanged();
  }

  async function handleToggleSeedPin(item) {
    seedNotice = '';
    const updated = await toggleSeedItemPin(item.contentHash, !item.pinned).catch(() => null);
    if (updated) seedBank = updated;
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
    return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }

  async function chooseFolder() {
    migrationError = null;
    const updated = await pickAndSetArchiveRoot().catch((err) => {
      migrationError = {
        code: 'switch_archive_failed',
        title: 'Could not switch archive folder',
        explanation: 'Check that the selected folder exists and Anamnesis has permission to read and write there.',
        technicalDetail: String(err)
      };
      return null;
    });
    if (updated) {
      statusMsg = `Archive folder updated to ${updated.archiveRoot}`;
      onConfigChanged();
      await loadSocialAndNetwork();
    }
  }

  async function startMigrationPicker() {
    migrationError = null;
    statusMsg = '';
    const dst = await pickDirectoryForMigration();
    if (!dst) return;
    try {
      migrationPlan = await previewArchiveMigration(dst);
      deleteOldAfterVerify = false;
    } catch (err) {
      migrationPlan = null;
      migrationError = {
        code: 'migration_plan_invalid',
        title: 'Cannot migrate library to that folder',
        explanation: String(err),
        technicalDetail: `destination=${dst}`
      };
    }
  }

  async function confirmMigration() {
    if (!migrationPlan || migrating) return;
    migrating = true;
    migrationError = null;
    try {
      const report = await migrateArchiveRoot(migrationPlan.destinationRoot, deleteOldAfterVerify);
      migrationPlan = null;
      statusMsg =
        `Migrated ${report.copiedFiles} file(s) (${formatBytes(report.copiedBytes)}) to ${report.destinationRoot} — 100% verified.` +
        (report.requiresDownloadsRelay
          ? ` Firefox Downloads Relay is active for ${report.downloadsStagingRoot}.`
          : '');
      onConfigChanged();
      await loadSocialAndNetwork();
    } catch (err) {
      migrationError = {
        code: 'migration_copy_failed',
        title: 'Library migration stopped safely (original files untouched)',
        explanation:
          'No files were deleted from your original folder. Make sure the destination drive has enough free space and write permission, then try again.',
        technicalDetail: String(err)
      };
    } finally {
      migrating = false;
    }
  }

  async function handleSweepInbox() {
    migrationError = null;
    try {
      const res = await sweepDownloadsInboxNow();
      statusMsg =
        res.movedFiles > 0 || res.mergedEvents > 0
          ? `Swept ${res.movedFiles} file(s) and ${res.mergedEvents} event(s) from Firefox Downloads into your library.`
          : 'No completed downloads waiting in the Firefox Downloads staging folder.';
      onConfigChanged();
    } catch (err) {
      migrationError = {
        code: 'inbox_sweep_failed',
        title: 'Could not sweep downloaded files',
        explanation: 'Some files may still be actively downloading or temporarily locked by Firefox.',
        technicalDetail: String(err)
      };
    }
  }

  async function handleChoosePersonalStateFolder() {
    migrationError = null;
    const snap = await pickAndSetPersonalStateFolder().catch((err) => {
      migrationError = {
        code: 'personal_state_folder_failed',
        title: 'Could not use that personal progress folder',
        explanation: 'Make sure Anamnesis has write permission in the chosen folder.',
        technicalDetail: String(err)
      };
      return null;
    });
    if (snap) {
      statusMsg = `Private progress folder set to ${snap.userStateRoot} (courses still read from shared bank).`;
      onConfigChanged();
    }
  }

  async function handleResetPersonalStateFolder() {
    migrationError = null;
    const snap = await resetPersonalStateFolder().catch(() => null);
    if (snap) {
      statusMsg = `Personal progress now stored in ${snap.userStateRoot}.`;
      onConfigChanged();
    }
  }

  async function saveProfile() {
    socialError = '';
    socialNotice = '';
    busySocial = true;
    try {
      const updated = await updateLocalIdentity({
        displayName: displayNameInput,
        avatarEmoji: avatarInput,
        shareStreaks: shareStreaksInput
      });
      if (updated) {
        social = updated;
        socialNotice = 'Study profile saved — your Invite Code is updated!';
      }
    } catch (err) {
      socialError = String(err || 'Could not save profile');
    } finally {
      busySocial = false;
    }
  }

  async function copyInviteCode() {
    if (!social || !social.inviteCode) return;
    try {
      await navigator.clipboard.writeText(social.inviteCode);
      socialNotice = 'Copied your Invite Code! Send it to a friend to connect.';
      socialError = '';
    } catch (_) {
      socialNotice = 'Select and copy your Invite Code from the box below.';
    }
  }

  async function handleAddFriend() {
    socialError = '';
    socialNotice = '';
    if (!inviteInput.trim()) {
      socialError = 'Paste a friend’s Invite Code first.';
      return;
    }
    busySocial = true;
    try {
      const updated = await addFriendByInvite(inviteInput.trim());
      if (updated) {
        social = updated;
        inviteInput = '';
        socialNotice = 'Friend added! Their streak will also appear in your Firefox Sidebar.';
      }
    } catch (err) {
      socialError = String(err || 'Invalid invite code');
    } finally {
      busySocial = false;
    }
  }

  async function handleCheer(friend, preset) {
    socialError = '';
    socialNotice = '';
    try {
      const updated = await sendFriendCheer(friend.peerId, preset.emoji, preset.message);
      if (updated) {
        social = updated;
        socialNotice = `Sent ${preset.emoji} cheer to ${friend.displayName}!`;
      }
    } catch (err) {
      socialError = String(err || 'Could not send cheer');
    }
  }

  async function loadChannelPosts(ch, autoUdc = null) {
    activeChannel = ch;
    if (typeof autoUdc === 'string') {
      postUdcInput = autoUdc;
    }
    const list = await listSocialPosts(ch).catch(() => []);
    channelPosts = list || [];
  }

  async function handlePublishPost() {
    if (!postDraft.trim()) return;
    socialError = '';
    busyPost = true;
    try {
      const created = await createSocialPost(activeChannel, postDraft.trim(), postUdcInput.trim());
      if (created) {
        postDraft = '';
        await loadChannelPosts(activeChannel);
        socialNotice =
          activeChannel === 'public'
            ? 'Published to your Public Study Feed (syncing with paired friends & 3D Loci)!'
            : `Sent to ${activeRoomBreadcrumb} (syncing over encrypted iroh P2P)!`;
      }
    } catch (err) {
      socialError = String(err || 'Could not publish post');
    } finally {
      busyPost = false;
    }
  }

  async function handleRemoveFriend(friend) {
    socialError = '';
    socialNotice = '';
    try {
      const updated = await removeFriendById(friend.peerId);
      if (updated) {
        social = updated;
        socialNotice = `Removed ${friend.displayName} from your friends list.`;
      }
    } catch (err) {
      socialError = String(err || 'Could not remove friend');
    }
  }

  async function handleSaveNetwork() {
    netNotice = '';
    busySync = true;
    try {
      const updated = await saveNetworkSettings(netConfig);
      if (updated) {
        netConfig = updated.config;
        transports = updated.transports || [];
        netNotice = 'Sync settings saved & transport health refreshed!';
        await loadSocialAndNetwork();
      }
    } catch (err) {
      netNotice = 'Could not save network settings: ' + String(err);
    } finally {
      busySync = false;
    }
  }

  async function handleSyncPeersNow() {
    netNotice = '';
    busySync = true;
    try {
      const res = await syncDirectPeersNow();
      await loadSocialAndNetwork();
      if (res.syncedPeers > 0) {
        const parts = [];
        if (res.receivedCheers > 0) parts.push(`${res.receivedCheers} new cheer(s)`);
        if (res.receivedPosts > 0) parts.push(`${res.receivedPosts} new post(s)`);
        netNotice =
          `Synced with ${res.syncedPeers} friend(s) over encrypted iroh P2P` +
          (parts.length > 0 ? ` · ${parts.join(', ')}!` : '!');
      } else if (res.failedPeers > 0) {
        netNotice = `${res.failedPeers} paired friend(s) currently offline — queued cheers stay safe locally.`;
      } else {
        netNotice = 'No paired iroh friends yet — trade Invite Codes to sync automatically across any network!';
      }
    } catch (err) {
      netNotice = 'Sync failed: ' + String(err);
    } finally {
      busySync = false;
    }
  }

  onMount(() => {
    loadSocialAndNetwork();
  });
</script>

<h2>Loci Flame, Friends &amp; Decentralized Sync</h2>

<!-- 1. LOCI FLAME METRICS -->
<div class="stats-grid">
  <div class="card stat">
    <div class="stat-val" style="color:var(--cyan);">{(streak.flame && streak.flame.studyPct) || 0}%</div>
    <div class="muted">Learn Flame</div>
  </div>
  <div class="card stat">
    <div class="stat-val">{streak.completedLessonsCount || 0}</div>
    <div class="muted">Lessons Completed</div>
  </div>
  <div class="card stat">
    <div class="stat-val" style="font-size:1.15rem;">
      {(streak.flame && streak.flame.restBufferActive)
        ? `${streak.flame.restBufferHoursLeft || 0}h`
        : (streak.flame && streak.flame.rekindlingBoostActive) ? '2×' : '—'}
    </div>
    <div class="muted">{(streak.flame && streak.flame.statusLabel) || '72h rest buffer ready'}</div>
  </div>
</div>

<!-- CLEAN SUB-TAB SWITCHER (Decluttered default path) -->
<div class="sync-tabs" role="tablist" aria-label="Sync sections">
  <button
    type="button"
    class={syncTab === 'social' ? 'small' : 'secondary small'}
    onclick={() => (syncTab = 'social')}
  >
    👥 Friends &amp; Feed
  </button>
  <button
    type="button"
    class={syncTab === 'network' ? 'small' : 'secondary small'}
    onclick={() => (syncTab = 'network')}
  >
    🌱 Seed Bank &amp; Network
  </button>
  <button
    type="button"
    class={syncTab === 'storage' ? 'small' : 'secondary small'}
    onclick={() => (syncTab = 'storage')}
  >
    📁 Storage &amp; Updates
  </button>
</div>

{#if syncTab === 'social'}
<!-- 2. FRIENDS & ACCOUNTABILITY -->
<div class="two-col">
  <div class="card">
    <h3>Your Study Card &amp; Invite Code</h3>
    <p class="muted">
      Share your Invite Code with friends so you can cheer each other’s streaks without any central account or server.
    </p>

    <div class="field-row">
      <label class="field">
        <span class="field-label">Display Name</span>
        <input type="text" bind:value={displayNameInput} placeholder="Your name" />
      </label>
      <div class="field">
        <span class="field-label">Avatar</span>
        <div class="avatar-picker">
          {#each AVATARS as emoji}
            <button
              type="button"
              class="avatar-btn"
              class:selected={avatarInput === emoji}
              onclick={() => (avatarInput = emoji)}
            >
              {emoji}
            </button>
          {/each}
        </div>
      </div>
    </div>

    <label class="check-row">
      <input type="checkbox" bind:checked={shareStreaksInput} />
      <span>Include my Loci Flame (Study &amp; Craft) &amp; completed lesson count on my shared card</span>
    </label>

    <div class="btn-row">
      <button onclick={saveProfile} disabled={busySocial}>Save Profile</button>
      <button class="secondary" onclick={copyInviteCode} disabled={!social?.inviteCode}>
        Copy My Invite Code
      </button>
    </div>

    {#if social?.inviteCode}
      <div class="invite-box">
        <div class="field-label">Your Invite Code</div>
        <textarea readonly rows="2" value={social.inviteCode}></textarea>
      </div>
    {/if}

    {#if social?.didKey}
      <div class="passport-row">
        <span class="badge ok">Universal Open Passport (Ed25519 · did:key)</span>
        <button
          type="button"
          class="secondary small"
          onclick={() => (showPassportDetails = !showPassportDetails)}
        >
          {showPassportDetails ? 'Hide ID' : 'Inspect Passport'}
        </button>
      </div>
      {#if showPassportDetails}
        <div class="passport-box">
          <code>{social.didKey}</code>
          <p class="muted small-text" style="margin-top:0.35rem;">
            One portable Ed25519 identity across iroh P2P, Freenet, Reticulum, and AT-Protocol-compatible apps.
          </p>
        </div>
      {/if}
    {/if}
  </div>

  <div class="card">
    <div class="card-head-row">
      <h3>Friends ({social?.friends?.length || 0})</h3>
      <button class="secondary small" onclick={handleSyncPeersNow} disabled={busySync}>
        {busySync ? 'Syncing…' : 'Sync Friends Now'}
      </button>
    </div>

    <div class="add-friend-row">
      <input
        type="text"
        bind:value={inviteInput}
        placeholder="Paste a friend's anamnesis://invite/... code"
      />
      <button onclick={handleAddFriend} disabled={busySocial}>Add</button>
    </div>

    {#if socialError}
      <p class="msg error">{socialError}</p>
    {/if}
    {#if socialNotice}
      <p class="msg ok">{socialNotice}</p>
    {/if}

    {#if social?.friends && social.friends.length > 0}
      <div class="friends-list">
        {#each social.friends as friend}
          <div class="friend-row">
            <div class="friend-main">
              <span class="friend-avatar">{friend.avatarEmoji || '🧭'}</span>
              <div>
                <div class="friend-name">
                  {friend.displayName}
                  <span class="mini-pill">{friend.transport || 'invite'}</span>
                  {#if friend.studiedToday}
                    <span class="mini-pill today-pill">✓ Studied today</span>
                  {/if}
                </div>
                <div class="muted small-text">
                  🔥 Study {friend.studyFlame || 0}% · Craft {friend.craftFlame || 0}%
                  {#if friend.completedLessonsCount > 0}
                    · {friend.completedLessonsCount} done
                  {/if}
                  · {friend.statusText || 'Ready to study'}
                </div>
              </div>
            </div>
            <div class="friend-actions">
              <button
                class="secondary small"
                title="Send a flame cheer"
                onclick={() => handleCheer(friend, CHEER_PRESETS[0])}
              >
                🔥 Cheer
              </button>
              <button
                class="secondary small"
                title="Celebrate today's study session"
                onclick={() => handleCheer(friend, CHEER_PRESETS[1])}
              >
                🎉
              </button>
              <button
                class="secondary small"
                title="Remove friend"
                onclick={() => handleRemoveFriend(friend)}
              >
                ×
              </button>
            </div>
          </div>
        {/each}
      </div>
    {:else}
      <p class="muted small-text" style="margin-top:0.75rem;">
        No friends added yet. Copy your Invite Code on the left and trade codes with a study buddy!
      </p>
    {/if}

    {#if social?.recentCheers && social.recentCheers.length > 0}
      <div class="cheers-feed">
        <div class="field-label">Recent Cheers</div>
        {#each social.recentCheers.slice(0, 5) as ch}
          <div class="cheer-item">
            <span>{ch.emoji}</span>
            <span>
              <strong>{ch.direction === 'received' ? ch.fromName : 'You'}</strong>: {ch.message}
            </span>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</div>

<!-- 2.5 PUBLIC STUDY FEED, SUBJECT ROOMS & NESTED COURSE CHATS -->
<div class="card feed-card">
  <div class="card-head-row">
    <div>
      <h3 style="margin:0;">Public Study Feed, Subject &amp; Course Chats</h3>
      <p class="muted small-text" style="margin-top:0.2rem;">
        Syncs automatically with online paired friends via encrypted <strong>iroh P2P</strong> and mirrors to your <strong>3D Loci Holo-Tablet (Tab)</strong>.
      </p>
    </div>
    <div style="display:flex; gap:0.4rem;">
      {#if subjectGroups.length > 0}
        <button class="secondary small" type="button" onclick={() => (showRoomDirectory = !showRoomDirectory)}>
          {showRoomDirectory ? 'Hide Course Rooms' : 'Show Course Rooms'}
        </button>
      {/if}
      <button class="secondary small" onclick={() => loadChannelPosts(activeChannel)}>Refresh</button>
    </div>
  </div>

  <div class="channel-pills">
    {#each social?.channels || [] as ch}
      <button
        type="button"
        class="channel-pill"
        class:active={activeChannel === ch.id}
        onclick={() => loadChannelPosts(ch.id, ch.udcCode || '')}
      >
        {ch.label}
      </button>
    {/each}
  </div>

  {#if showRoomDirectory && subjectGroups.length > 0}
    <div class="subject-tree">
      <div class="field-label" style="margin-bottom:0.4rem;">Subjects &amp; Course Chats</div>
      {#each subjectGroups as group (group.udcCode)}
        <div class="subject-group">
          <button
            type="button"
            class="channel-pill subject-pill"
            class:active={activeChannel === group.subjectChannelId}
            onclick={() => loadChannelPosts(group.subjectChannelId, group.udcCode)}
          >
            📚 {group.subjectLabel} <span class="udc-chip">UDC {group.udcCode}</span>
          </button>
          <div class="nested-courses">
            {#each group.courses as course (course.courseId)}
              <button
                type="button"
                class="channel-pill course-pill"
                class:active={activeChannel === course.channelId}
                onclick={() => loadChannelPosts(course.channelId, group.udcCode)}
              >
                ↳ {course.title}
              </button>
            {/each}
          </div>
        </div>
      {/each}
    </div>
  {/if}

  <div class="active-room-banner">
    <span class="badge ok">Active Room</span>
    <strong>{activeRoomBreadcrumb}</strong>
  </div>

  <div class="composer-box">
    <textarea
      rows="2"
      bind:value={postDraft}
      placeholder={activeChannel === 'public'
        ? 'Share a study milestone, German win, or open resource to your public feed…'
        : `Message ${activeRoomBreadcrumb}…`}
    ></textarea>
    <div class="composer-bar">
      <input
        type="text"
        class="udc-tag-input"
        bind:value={postUdcInput}
        placeholder="Optional UDC tag (e.g. 811.112.2)"
      />
      <button onclick={handlePublishPost} disabled={busyPost || !postDraft.trim()}>
        {busyPost ? 'Sending…' : activeChannel === 'public' ? 'Post to Feed' : 'Send Message'}
      </button>
    </div>
  </div>

  {#if channelPosts.length > 0}
    <div class="posts-list">
      {#each channelPosts as post}
        <div class="post-item">
          <div class="post-head">
            <span class="post-author">
              {post.authorAvatar || '🧭'} <strong>{post.authorName}</strong>
            </span>
            <div class="post-meta">
              {#if post.udcCode}
                <span class="badge">UDC {post.udcCode}</span>
              {/if}
              <span class="muted small-text">{new Date(post.createdAt).toLocaleString()}</span>
            </div>
          </div>
          <p class="post-text">{post.text}</p>
        </div>
      {/each}
    </div>
  {:else}
    <p class="muted small-text" style="margin-top:0.75rem;">
      No posts in <strong>{activeChannel}</strong> yet — write your first update above, or post right from inside 3D Loci!
    </p>
  {/if}
</div>
{/if}

{#if syncTab === 'network'}
<!-- 3. PROGRESSIVE DECENTRALIZATION (LEVELS 0-3) -->
<div class="card">
  <div class="card-head-row">
    <div>
      <h3>Sync &amp; Network</h3>
      <p class="muted small-text">
        Your data stays plain JSON/Markdown on disk. Turn on higher sync tiers anytime — zero terminal required.
      </p>
    </div>
    <button onclick={handleSaveNetwork} disabled={busySync}>
      {busySync ? 'Checking…' : 'Save & Probe Transports'}
    </button>
  </div>

  {#if transports.length > 0}
    <div class="transport-grid">
      {#each transports as t}
        <div class="transport-card" class:active={t.enabled && t.reachable}>
          <div class="transport-top">
            <strong>{t.label}</strong>
            <span class="status-pill" class:ok={t.enabled && t.reachable} class:warn={t.enabled && !t.reachable}>
              {#if !t.enabled}
                Off
              {:else if t.reachable}
                Ready
              {:else}
                Waiting
              {/if}
            </span>
          </div>
          <p class="muted small-text">{t.summary}</p>
        </div>
      {/each}
    </div>
  {/if}

  <div class="net-controls">
    <label class="check-row">
      <input type="checkbox" bind:checked={netConfig.p2pEnabled} />
      <span>
        <strong>Level 1 · Personal P2P (iroh Encrypted QUIC)</strong> — encrypted peer-to-peer sync with your paired devices and friends. No port forwarding or VPN needed.
      </span>
    </label>
    {#if netConfig.p2pEnabled}
      <p class="muted small-text inline-field">
        {#if irohStatus.online}
          Encrypted P2P node is <strong>online</strong> — your Invite Code automatically includes your secure peer ticket. Only paired friends can connect.
        {:else}
          Starting encrypted P2P endpoint… your Invite Code updates automatically once ready.
        {/if}
      </p>
    {/if}

    <label class="check-row">
      <input type="checkbox" bind:checked={netConfig.freenetEnabled} />
      <span><strong>Level 2 · Community Network (Freenet — Default)</strong> — automatic sync for shared feeds, Language/Bridge/World Packs &amp; friend streaks</span>
    </label>
    {#if netConfig.freenetEnabled}
      <div class="freenet-summary-row inline-field">
        <span class="muted small-text">
          {#if freenetStatus.online}
            <strong>Online via {freenetStatus.mode === 'managedSidecar' ? 'managed Freenet node' : 'local Freenet node'}</strong>
          {:else}
            <strong>Local Mirror + P2P Active</strong> — {freenetStatus.localContracts} contract(s), {freenetStatus.pendingOutbox} queued. Syncs automatically when a node connects.
          {/if}
        </span>
        <div class="composer-bar">
          {#if !freenetStatus.online && !freenetStatus.binaryPath}
            <button type="button" class="small" disabled={fetchingFreenet || busySync} onclick={handleFetchFreenet}>
              {fetchingFreenet ? 'Downloading & Verifying…' : 'Download & Start Freenet Node'}
            </button>
          {/if}
          {#if freenetStatus.pendingOutbox > 0}
            <button type="button" class="secondary small" disabled={busySync || fetchingFreenet} onclick={handleFlushFreenet}>
              Sync Queued ({freenetStatus.pendingOutbox})
            </button>
          {/if}
        </div>
      </div>
    {/if}

    <label class="check-row">
      <input type="checkbox" bind:checked={netConfig.reticulumEnabled} />
      <span><strong>Level 3 · Reticulum / LXMF (Preview)</strong> — optional off-grid mesh / LoRa sync (requires local Reticulum bridge)</span>
    </label>

    <label class="check-row">
      <input type="checkbox" bind:checked={netConfig.keepBackgroundTray} />
      <span><strong>Background System Tray Mode</strong> — keep the lightweight bridge &amp; community node running when window is closed</span>
    </label>

    <details class="advanced-net">
      <summary class="muted small-text">Advanced Network Settings (local gateway endpoints)</summary>
      <div class="advanced-net-body">
        <label class="field">
          <span class="field-label">Local Freenet Node Gateway</span>
          <input type="text" bind:value={netConfig.freenetNodeUrl} placeholder="http://127.0.0.1:7509" />
        </label>
        <label class="field">
          <span class="field-label">Local Reticulum Bridge (Preview)</span>
          <input type="text" bind:value={netConfig.reticulumBridgeUrl} placeholder="http://127.0.0.1:47292" />
        </label>
      </div>
    </details>
  </div>

  {#if netNotice}
    <p class="msg ok">{netNotice}</p>
  {/if}
</div>

<!-- 3B. DYNAMIC COMMUNITY SEED BANK -->
<div class="card">
  <div class="card-head-row">
    <div>
      <h3>Community Seed Bank — Your Space &amp; Bandwidth Donation</h3>
      <p class="muted small-text">
        Centralized data centers can be <strong>environmentally destructive</strong>. Every bit of storage space and bandwidth you share here is a valuable <strong>donation</strong> that replaces data centers with neighbor-to-neighbor seeding (defaults: <strong>1 GB</strong> space, <strong>Unlimited</strong> bandwidth).
      </p>
      <details class="advanced-net" style="border-top:none;padding-top:0;margin-top:0.15rem;">
        <summary class="muted small-text">How your space &amp; bandwidth donation works</summary>
        <p class="muted small-text" style="margin-top:0.35rem;line-height:1.45;">
          Your Seed Bank only keeps content you have <strong>already watched or used</strong> (never downloading unfamiliar files onto your machine), protects rare 1-seeder items so community knowledge never reaches 0 seeds, and lets you pin favorites to support creators. <strong>Active voice models, packs, installed plugins, shelved courses, and pinned videos never count toward your watched-cache storage cap</strong>, while your monthly bandwidth donation limit is strictly respected across all outbound P2P seeding donations.
        </p>
      </details>
    </div>
    <div class="seed-select-group">
      <select
        class="seed-select"
        aria-label="Storage space donation for watched content"
        value={seedBank.config?.budgetMb ?? 1024}
        onchange={handleSeedBudgetChange}
      >
        {#each SEED_BUDGET_OPTIONS as opt}
          <option value={opt.mb}>{opt.label}</option>
        {/each}
      </select>
      <select
        class="seed-select"
        aria-label="Monthly bandwidth donation limit"
        value={seedBank.config?.monthlyDataCapMb === null || seedBank.config?.monthlyDataCapMb === undefined ? 'unlimited' : String(seedBank.config.monthlyDataCapMb)}
        onchange={handleSeedDataCapChange}
      >
        {#each SEED_DATA_CAP_OPTIONS as opt}
          <option value={opt.value}>{opt.label}</option>
        {/each}
      </select>
    </div>
  </div>

  {#if (seedBank.budgetBytes || 0) > 0}
    {@const usedPct = Math.min(100, Math.round(((seedBank.totalBytes || 0) / seedBank.budgetBytes) * 100))}
    <div class="seed-meter-row">
      <div class="seed-bar"><div class="seed-fill" style={`width:${usedPct}%`}></div></div>
      <span class="muted small-text">
        {formatBytes(seedBank.totalBytes)} / {formatBytes(seedBank.budgetBytes)} watched-cache space donated
        {#if (seedBank.onDeviceSharedBytes || 0) > 0}
          · {formatBytes(seedBank.onDeviceSharedBytes)} in use / packs (exempt)
        {/if}
        {#if (seedBank.pinnedBytes || 0) > 0}
          · {formatBytes(seedBank.pinnedBytes)} pinned (exempt)
        {/if}
      </span>
    </div>
  {/if}
  <p class="muted small-text" style="margin-top:-0.25rem;">
    Bandwidth donated this month: <strong>{formatBytes(seedBank.uploadedBytesThisMonth || 0)}</strong>
    {#if seedBank.monthlyDataCapBytes !== null && seedBank.monthlyDataCapBytes !== undefined}
      / {formatBytes(seedBank.monthlyDataCapBytes)}
      {#if seedBank.dataCapReached}
        <span class="badge warn">Donation limit reached — uploads paused</span>
      {/if}
    {:else}
      (Unlimited donation)
    {/if}
    {#if (seedBank.lastSeederCount || 0) > 0}
      · <strong>{seedBank.lastSeederCount}</strong> last-seeder item(s) protected
    {/if}
  </p>

  {#if (seedBank.items || []).length === 0}
    <p class="muted small-text">
      Nothing in your Seed Bank yet — as you watch Open Videos or install shared packs, content you’ve already watched or used will appear here within your donated space.
    </p>
  {:else}
    <div class="seed-list">
      {#each seedBank.items as item (item.contentHash)}
        <div class="seed-item">
          <div>
            <strong>{item.title}</strong>
            {#if item.estimatedSeeders <= 1}
              <span class="badge ok">Last Seeder Protected</span>
            {/if}
            {#if item.pinned}
              <span class="badge">Pinned (Exempt)</span>
            {:else if item.activeOnDevice || String(item.kind || '').endsWith('_pack') || ['pack', 'plugin', 'voice', 'model', 'course'].includes(String(item.kind || '').toLowerCase())}
              <span class="badge">In Use (Exempt)</span>
            {/if}
            <div class="muted small-text">
              {item.kind} · {formatBytes(item.sizeBytes)} ·
              {item.estimatedSeeders <= 3 ? `Rare (${item.estimatedSeeders} seeders)` : `${item.estimatedSeeders} seeders`}
              {#if item.creator} · {item.creator}{/if}
            </div>
          </div>
          <button
            type="button"
            class="small"
            class:secondary={!item.pinned}
            onclick={() => handleToggleSeedPin(item)}
          >
            {item.pinned ? '★ Pinned' : '☆ Pin'}
          </button>
        </div>
      {/each}
    </div>
  {/if}
  {#if seedNotice}
    <p class="msg ok">{seedNotice}</p>
  {/if}
</div>
{/if}

{#if syncTab === 'storage'}
<!-- 3C. SOFTWARE UPDATES & SETUP -->
<div class="card">
  <div class="card-head-row">
    <div>
      <h3>Software Updates &amp; Setup</h3>
      <p class="muted small-text">
        Anamnesis v{(config && config.appVersion) || '1.1.0'} · Checks Freenet first, then signed GitHub Releases (offline-safe).
      </p>
    </div>
    <div class="composer-bar">
      <button type="button" class="secondary small" disabled={checkingUpdate} onclick={handleCheckUpdates}>
        {checkingUpdate ? 'Checking…' : 'Check for Updates'}
      </button>
      <button type="button" class="secondary small" onclick={handleRerunSetup}>
        Re-run Setup Wizard…
      </button>
    </div>
  </div>
  {#if updateCheck && updateCheck.available && updateCheck.update}
    <div class="composer-bar" style="margin-top:0.5rem;">
      <button type="button" class="small" disabled={downloadingUpdate} onclick={handleDownloadUpdate}>
        {downloadingUpdate ? 'Downloading…' : `Download Verified Update (v${updateCheck.latestVersion})`}
      </button>
    </div>
  {/if}
  {#if updateMsg}
    <p class="msg ok">{updateMsg}</p>
  {/if}
</div>

<!-- 4. ARCHIVE LOCATION & COMPANION BRIDGE -->
<div class="two-col">
  <div class="card">
    <h3>Archive Location &amp; Safe Migration</h3>
    <p class="muted">
      Current library folder: <code>{(config && config.archiveRoot) || '~/Downloads/Anamnesis'}</code>
    </p>

    {#if config && config.usesDownloadsRelay}
      <p class="muted small-text">
        <strong>Firefox Downloads Auto-Relay active:</strong> New browser downloads land in
        <code>{config.downloadsStagingFolder}</code> and automatically move into this library.
      </p>
    {/if}

    <div class="composer-bar">
      <button onclick={startMigrationPicker} disabled={migrating}>
        Migrate Entire Library to New Folder…
      </button>
      <button class="secondary" onclick={chooseFolder} disabled={migrating}>
        Switch Folder Without Copying…
      </button>
      {#if config && config.usesDownloadsRelay}
        <button class="secondary small" onclick={handleSweepInbox} disabled={migrating}>
          Sweep Downloads Now
        </button>
      {/if}
    </div>

    {#if migrationPlan}
      <div class="post-item" style="margin-top: 0.75rem;">
        <div class="banner-title"><strong>Ready to migrate {migrationPlan.coursesCount} course(s)</strong></div>
        <p class="muted small-text">
          From: <code>{migrationPlan.sourceRoot}</code><br />
          To: <code>{migrationPlan.destinationRoot}</code><br />
          Payload: <strong>{migrationPlan.totalFiles} file(s)</strong> ({formatBytes(migrationPlan.totalBytes)})
        </p>
        {#each migrationPlan.warnings as w}
          <p class="muted small-text" style="margin-top: 0.3rem;">• {w}</p>
        {/each}
        <label class="check-row" style="margin: 0.5rem 0;">
          <input type="checkbox" bind:checked={deleteOldAfterVerify} />
          <span class="small-text">
            Remove copied subfolders from old location after 100% file verification passes
            (keeps a safe forwarding marker)
          </span>
        </label>
        <div class="composer-bar">
          <button onclick={confirmMigration} disabled={migrating}>
            {migrating ? 'Copying & Verifying…' : 'Start Verified Migration'}
          </button>
          <button class="secondary" onclick={() => (migrationPlan = null)} disabled={migrating}>
            Cancel
          </button>
        </div>
      </div>
    {/if}

    {#if migrationError}
      <div style="margin-top: 0.75rem;">
        <ActionableError
          title={migrationError.title}
          explanation={migrationError.explanation}
          severity="error"
          code={migrationError.code}
          technicalDetail={migrationError.technicalDetail}
          appVersion={(config && config.appVersion) || ''}
          onDismiss={() => (migrationError = null)}
        />
      </div>
    {/if}

    {#if statusMsg}
      <p class="msg ok">{statusMsg}</p>
    {/if}

    <details style="margin-top: 0.85rem;">
      <summary class="muted small-text" style="cursor: pointer;">
        Shared Homelab / Read-Only Course Bank (Per-User State Folder)
      </summary>
      <div style="margin-top: 0.5rem;">
        <p class="muted small-text">
          Multiple learners can point to the exact same <code>courses/</code> bank while keeping
          each learner's progress, quiz answers, and flashcards separate.<br />
          Active learner's state folder: <code>{(config && config.userStateRoot) || 'users/default'}</code>
        </p>
        <div class="composer-bar">
          <button class="secondary small" type="button" onclick={handleChoosePersonalStateFolder}>
            Choose Separate Private Progress Folder…
          </button>
          {#if config && config.userStateRootOverride}
            <button class="secondary small" type="button" onclick={handleResetPersonalStateFolder}>
              Use Default Shared Library Folder
            </button>
          {/if}
        </div>
      </div>
    </details>
  </div>

  <div class="card">
    <h3>Live Companion Bridge (Firefox + Godot)</h3>
    <p class="muted">
      Listening locally on <code>{(config && config.bridgeUrl) || 'http://127.0.0.1:47291'}</code>.
      The Firefox Archiver, Firefox Native Sidebar, and Godot <em>Loci</em> games all sync through this loopback bridge.
    </p>
  </div>
</div>
{/if}

<style>
  .sync-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    margin-bottom: 1rem;
  }
  .stats-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
    gap: 0.85rem;
    margin-bottom: 1rem;
  }

  .stat {
    text-align: center;
    margin-bottom: 0;
  }

  .stat-val {
    font-size: 1.75rem;
    font-weight: 800;
    color: var(--accent);
  }

  .two-col {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
    gap: 1rem;
    margin-bottom: 1rem;
  }

  .card-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    margin-bottom: 0.75rem;
  }

  .card-head-row h3 {
    margin: 0;
  }

  .field-row {
    display: flex;
    flex-direction: column;
    gap: 0.7rem;
    margin: 0.75rem 0;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .inline-field {
    margin: 0.15rem 0 0.65rem 1.5rem;
  }

  .freenet-summary-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  .advanced-net {
    margin-top: 0.35rem;
    border-top: 1px dashed var(--border);
    padding-top: 0.5rem;
  }

  .advanced-net summary {
    cursor: pointer;
  }

  .advanced-net-body {
    margin-top: 0.6rem;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .seed-select-group {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    align-items: center;
  }

  .seed-select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.4rem 0.65rem;
    font-size: 0.88rem;
  }

  .seed-meter-row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 0.75rem;
  }

  .seed-bar {
    flex: 1;
    height: 9px;
    border-radius: 999px;
    background: var(--bg);
    border: 1px solid var(--border);
    overflow: hidden;
  }

  .seed-fill {
    height: 100%;
    background: var(--grad-bar);
  }

  .seed-list {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .seed-item {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding: 0.55rem 0.75rem;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
  }

  .field-label {
    font-size: 0.78rem;
    font-weight: 600;
    color: var(--muted);
    text-transform: uppercase;
    letter-spacing: 0.03em;
  }

  input[type='text'],
  textarea {
    width: 100%;
    padding: 0.5rem 0.65rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 0.9rem;
  }

  textarea {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.78rem;
    resize: none;
  }

  .avatar-picker {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .avatar-btn {
    width: 34px;
    height: 34px;
    padding: 0;
    font-size: 1.05rem;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 8px;
  }

  .avatar-btn.selected {
    border-color: var(--accent);
    background: rgba(124, 109, 240, 0.22);
  }

  .check-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.9rem;
    margin: 0.5rem 0;
    cursor: pointer;
  }

  .btn-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.7rem;
  }

  .invite-box {
    margin-top: 0.85rem;
  }

  .add-friend-row {
    display: flex;
    gap: 0.5rem;
  }

  .friends-list {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
    margin-top: 0.85rem;
  }

  .friend-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.65rem;
    padding: 0.6rem 0.75rem;
    border-radius: 8px;
    background: var(--bg);
    border: 1px solid var(--border);
  }

  .friend-main {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    min-width: 0;
  }

  .friend-avatar {
    font-size: 1.35rem;
  }

  .friend-name {
    font-weight: 700;
    display: flex;
    align-items: center;
    gap: 0.4rem;
  }

  .friend-actions {
    display: flex;
    gap: 0.35rem;
    flex-shrink: 0;
  }

  .mini-pill {
    font-size: 0.7rem;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--muted);
  }

  .cheers-feed {
    margin-top: 0.9rem;
    padding-top: 0.75rem;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .cheer-item {
    display: flex;
    gap: 0.45rem;
    font-size: 0.86rem;
  }

  .transport-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 0.7rem;
    margin-bottom: 0.85rem;
  }

  .transport-card {
    padding: 0.7rem 0.8rem;
    border-radius: 8px;
    background: var(--bg);
    border: 1px solid var(--border);
  }

  .transport-card.active {
    border-color: var(--ok);
  }

  .transport-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    margin-bottom: 0.3rem;
    font-size: 0.88rem;
  }

  .status-pill {
    font-size: 0.72rem;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--surface);
    color: var(--muted);
  }

  .status-pill.ok {
    background: rgba(52, 211, 153, 0.16);
    color: var(--ok);
  }

  .status-pill.warn {
    background: rgba(251, 191, 36, 0.16);
    color: #fbbf24;
  }

  .net-controls {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .small-text {
    font-size: 0.84rem;
    margin: 0;
  }

  .msg {
    margin-top: 0.6rem;
    font-size: 0.88rem;
  }

  .msg.ok {
    color: var(--ok);
  }

  .msg.error {
    color: #f28b82;
  }

  .passport-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-top: 0.75rem;
  }

  .passport-box {
    margin-top: 0.5rem;
    padding: 0.65rem 0.75rem;
    border-radius: 10px;
    background: var(--hover);
    border: 1px solid var(--border);
    word-break: break-all;
  }

  .feed-card {
    border-color: var(--border-glow);
  }

  .channel-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin: 0.85rem 0;
  }

  .channel-pill {
    background: var(--hover);
    color: var(--text);
    border: 1px solid var(--border);
    box-shadow: none;
    border-radius: 999px;
    padding: 0.34rem 0.78rem;
    font-size: 0.82rem;
  }

  .channel-pill.active {
    background: var(--grad-brand);
    color: #fff;
    border-color: transparent;
  }

  .today-pill {
    background: rgba(56, 232, 176, 0.14);
    color: var(--ok);
    border-color: rgba(56, 232, 176, 0.4);
  }

  .subject-tree {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
    padding: 0.75rem 0.85rem;
    margin-bottom: 0.85rem;
    border-radius: 10px;
    background: var(--bg);
    border: 1px solid var(--border);
  }

  .subject-group {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .subject-pill {
    align-self: flex-start;
    font-weight: 600;
  }

  .udc-chip {
    opacity: 0.78;
    font-size: 0.75rem;
    margin-left: 0.25rem;
  }

  .nested-courses {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    margin-left: 1.15rem;
    padding-left: 0.7rem;
    border-left: 2px solid var(--border);
  }

  .course-pill {
    font-size: 0.78rem;
    padding: 0.28rem 0.68rem;
  }

  .active-room-banner {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-bottom: 0.6rem;
    font-size: 0.88rem;
  }

  .composer-box {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .composer-box textarea,
  .udc-tag-input {
    width: 100%;
    padding: 0.55rem 0.75rem;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 0.88rem;
  }

  .composer-bar {
    display: flex;
    gap: 0.55rem;
    align-items: center;
    flex-wrap: wrap;
  }

  .udc-tag-input {
    flex: 1;
    min-width: 180px;
  }

  .posts-list {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
    margin-top: 0.9rem;
  }

  .post-item {
    padding: 0.8rem 0.95rem;
    border-radius: 10px;
    background: var(--hover);
    border: 1px solid var(--border);
  }

  .post-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.45rem;
    margin-bottom: 0.35rem;
  }

  .post-meta {
    display: flex;
    align-items: center;
    gap: 0.45rem;
  }

  .post-text {
    margin: 0;
    white-space: pre-wrap;
    font-size: 0.92rem;
  }
</style>
