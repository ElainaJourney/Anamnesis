/**
 * lib/desktop-bridge.js — Pluggable Desktop Companion App transport (SPEC Section 4).
 *
 * Keeps the Firefox extension 100% offline-first while ready to stream `LearningEvent`s
 * (streaks, quiz grades, lesson completions, and future handoffs) straight into the
 * Anamnesis Tauri Desktop App as soon as it is installed/running.
 *
 * Supported transports (tried in order based on `settings.desktopSyncMode`):
 *   1. Native Messaging (`org.anamnesis.companion`) — zero-port OS bridge (requires
 *      optional `nativeMessaging` permission granted on user click).
 *   2. Local Companion HTTP (`http://127.0.0.1:47291/api/v1/{ping,events}`) — handy
 *      for local dev or self-hosted companion instances.
 *   3. Offline Queue + `<archiveFolder>/state/events.extension.jsonl` outbox (handled in
 *      background.js whenever neither live channel is reachable).
 *
 * Exposes `globalThis.AnamnesisDesktopBridge` (and CommonJS `module.exports`).
 */
(function (root) {
  'use strict';

  const PROTOCOL_VERSION = 1;
  const NATIVE_HOST_ID = 'org.anamnesis.companion';
  const DEFAULT_HTTP_BASE = 'http://127.0.0.1:47291';

  function getSpec() {
    return root.AnamnesisSpec || null;
  }

  function getExtApi() {
    const Spec = getSpec();
    return Spec ? Spec.extApi : null;
  }

  /** Build a versioned Desktop Bridge protocol message envelope. */
  function buildEnvelope(type, payload) {
    return Object.assign(
      {
        protocolVersion: PROTOCOL_VERSION,
        type: type,
        client: 'firefox-extension',
        sentAt: new Date().toISOString()
      },
      payload || {}
    );
  }

  /** Check whether Firefox has been granted the optional `nativeMessaging` permission. */
  async function hasNativePermission() {
    const ext = getExtApi();
    if (!ext || !ext.permissions || !ext.permissions.contains) return false;
    try {
      return Boolean(await ext.permissions.contains({ permissions: ['nativeMessaging'] }));
    } catch (_) {
      return false;
    }
  }

  /** Send a single request/response message to the Tauri native messaging host. */
  async function sendNative(message) {
    const ext = getExtApi();
    const Spec = getSpec();
    if (!ext || !ext.runtime || !ext.runtime.sendNativeMessage) {
      return { ok: false, channel: 'native', error: 'Native messaging API unavailable' };
    }
    const allowed = await hasNativePermission();
    if (!allowed) {
      return { ok: false, channel: 'native', error: 'Native messaging permission not granted' };
    }

    try {
      if (Spec && Spec.isBrowserPromiseApi) {
        const reply = await ext.runtime.sendNativeMessage(NATIVE_HOST_ID, message);
        return Object.assign({ ok: Boolean(reply && reply.ok !== false), channel: 'native' }, reply || {});
      }
      return await new Promise((resolve) => {
        ext.runtime.sendNativeMessage(NATIVE_HOST_ID, message, (reply) => {
          if (ext.runtime.lastError) {
            resolve({ ok: false, channel: 'native', error: ext.runtime.lastError.message });
          } else {
            resolve(Object.assign({ ok: Boolean(reply && reply.ok !== false), channel: 'native' }, reply || {}));
          }
        });
      });
    } catch (err) {
      return { ok: false, channel: 'native', error: err ? err.message : String(err) };
    }
  }

  /** Normalize and validate that an HTTP bridge URL points strictly to loopback (`127.0.0.1` / `localhost`). */
  function sanitizeLoopbackBaseUrl(rawUrl) {
    const fallback = DEFAULT_HTTP_BASE;
    if (!rawUrl) return fallback;
    try {
      const parsed = new URL(String(rawUrl).trim());
      if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return fallback;
      if (parsed.hostname !== '127.0.0.1' && parsed.hostname !== 'localhost') return fallback;
      return parsed.origin;
    } catch (_) {
      return fallback;
    }
  }

  /** Send a request to the optional localhost Companion HTTP API with a configurable timeout. */
  async function sendLocalHttp(baseUrl, path, method, bodyObj, timeoutMs) {
    const safeBase = sanitizeLoopbackBaseUrl(baseUrl);
    const controller = typeof AbortController !== 'undefined' ? new AbortController() : null;
    const ms = typeof timeoutMs === 'number' && timeoutMs > 0 ? timeoutMs : 3000;
    const timer = controller ? setTimeout(() => controller.abort(), ms) : null;

    try {
      const init = {
        method: method || 'GET',
        headers: { 'Content-Type': 'application/json' }
      };
      if (controller) init.signal = controller.signal;
      if (bodyObj !== undefined) init.body = JSON.stringify(bodyObj);

      const resp = await fetch(safeBase + path, init);
      if (!resp.ok) {
        return { ok: false, channel: 'http', error: 'HTTP ' + resp.status };
      }
      const data = await resp.json().catch(() => ({}));
      return Object.assign({ ok: data.ok !== false, channel: 'http' }, data);
    } catch (err) {
      return { ok: false, channel: 'http', error: err ? err.message : String(err) };
    } finally {
      if (timer) clearTimeout(timer);
    }
  }

  /**
   * Probe whether the Anamnesis Desktop App is reachable via Native Messaging
   * and/or Local Companion HTTP.
   */
  async function pingDesktop(settings) {
    const s = settings || {};
    const mode = s.desktopSyncMode || 'auto';
    if (mode === 'off') {
      return { ok: false, connected: false, channel: 'off', reason: 'Desktop sync disabled' };
    }

    if (mode === 'auto' || mode === 'native') {
      const nat = await sendNative(buildEnvelope('PING'));
      if (nat && nat.ok) {
        return {
          ok: true,
          connected: true,
          channel: 'native',
          appVersion: nat.appVersion || '',
          archiveRoot: nat.archiveRoot || '',
          activeUser: nat.activeUser || null,
          lastMigratedAt: nat.lastMigratedAt || null,
          usesDownloadsRelay: Boolean(nat.usesDownloadsRelay),
          downloadsStagingRoot: nat.downloadsStagingRoot || ''
        };
      }
      if (mode === 'native') {
        return { ok: false, connected: false, channel: 'native', error: nat.error || 'Desktop app not installed' };
      }
    }

    if (mode === 'auto' || mode === 'http') {
      const httpRes = await sendLocalHttp(s.desktopBridgeUrl, '/api/v1/ping', 'GET');
      if (httpRes && httpRes.ok) {
        return {
          ok: true,
          connected: true,
          channel: 'http',
          appVersion: httpRes.appVersion || '',
          archiveRoot: httpRes.archiveRoot || '',
          activeUser: httpRes.activeUser || null,
          lastMigratedAt: httpRes.lastMigratedAt || null,
          usesDownloadsRelay: Boolean(httpRes.usesDownloadsRelay),
          downloadsStagingRoot: httpRes.downloadsStagingRoot || ''
        };
      }
      return { ok: false, connected: false, channel: 'offline', error: httpRes.error || 'Desktop app offline' };
    }

    return { ok: false, connected: false, channel: 'offline', error: 'Desktop app offline' };
  }

  /**
   * Push a batch of clean SPEC v1.1 `LearningEvent` objects to the Desktop App.
   * Returns `{ ok, channel, acceptedIds }` so background.js marks only ACKed IDs as synced.
   */
  async function pushEvents(events, settings) {
    const list = Array.isArray(events) ? events : [];
    if (list.length === 0) {
      return { ok: true, channel: 'none', acceptedIds: [] };
    }
    const s = settings || {};
    const mode = s.desktopSyncMode || 'auto';
    if (mode === 'off') {
      return { ok: false, channel: 'off', acceptedIds: [], error: 'Desktop sync disabled' };
    }

    const envelope = buildEnvelope('APPEND_EVENTS', { events: list });

    if (mode === 'auto' || mode === 'native') {
      const nat = await sendNative(envelope);
      if (nat && nat.ok) {
        const accepted = Array.isArray(nat.acceptedIds) ? nat.acceptedIds : list.map((e) => e.id);
        return { ok: true, channel: 'native', acceptedIds: accepted };
      }
      if (mode === 'native') {
        return { ok: false, channel: 'native', acceptedIds: [], error: nat.error || 'Native host unreachable' };
      }
    }

    if (mode === 'auto' || mode === 'http') {
      const httpRes = await sendLocalHttp(s.desktopBridgeUrl, '/api/v1/events', 'POST', envelope);
      if (httpRes && httpRes.ok) {
        const accepted = Array.isArray(httpRes.acceptedIds) ? httpRes.acceptedIds : list.map((e) => e.id);
        return { ok: true, channel: 'http', acceptedIds: accepted };
      }
      return { ok: false, channel: 'offline', acceptedIds: [], error: httpRes.error || 'Desktop app offline' };
    }

    return { ok: false, channel: 'offline', acceptedIds: [], error: 'Desktop app offline' };
  }

  /**
   * Pull the unified live sidebar snapshot (streaks, due FSRS cards, desktop courses,
   * Loci companion, and friends' accountability stats) from the Desktop App when running.
   * Returns `{ ok: false, connected: false }` cleanly when offline so the sidebar falls
   * back to local IndexedDB/archive stats without showing an error.
   */
  async function fetchSidebarSnapshot(settings) {
    const s = settings || {};
    const mode = s.desktopSyncMode || 'auto';
    if (mode === 'off') {
      return { ok: false, connected: false, channel: 'off' };
    }

    if (mode === 'auto' || mode === 'native') {
      const nat = await sendNative(buildEnvelope('GET_SIDEBAR_SNAPSHOT'));
      if (nat && nat.ok && nat.summary) {
        return Object.assign({ ok: true, connected: true, channel: 'native' }, nat);
      }
    }

    if (mode === 'auto' || mode === 'http') {
      const httpRes = await sendLocalHttp(s.desktopBridgeUrl, '/api/v1/sidebar', 'GET');
      if (httpRes && httpRes.ok && httpRes.summary) {
        return Object.assign({ ok: true, connected: true, channel: 'http' }, httpRes);
      }
    }

    return { ok: false, connected: false, channel: 'offline' };
  }

  /** Send a 1-click accountability Cheer to a friend via the Desktop App Companion Bridge. */
  async function sendFriendCheer(toPeerId, emoji, message, settings) {
    const s = settings || {};
    const mode = s.desktopSyncMode || 'auto';
    if (mode === 'off') {
      return { ok: false, error: 'Desktop sync disabled' };
    }
    const payload = {
      toPeerId: String(toPeerId || ''),
      emoji: String(emoji || '🔥'),
      message: String(message || 'Keep that streak going!')
    };
    if (mode === 'auto' || mode === 'http') {
      const httpRes = await sendLocalHttp(s.desktopBridgeUrl, '/api/v1/social/cheer', 'POST', payload);
      if (httpRes && httpRes.ok) {
        return httpRes;
      }
      return { ok: false, error: (httpRes && httpRes.error) || 'Desktop app offline' };
    }
    return { ok: false, error: 'Desktop app offline' };
  }

  /** Pull full on-disk course archive snapshot from Desktop Companion Bridge (`GET /api/v1/archive/hydrate`). */
  async function fetchArchiveHydration(settings, opts) {
    const s = settings || {};
    const mode = s.desktopSyncMode || 'auto';
    if (mode === 'off') {
      return { ok: false, connected: false, channel: 'off' };
    }
    if (mode === 'native') {
      return { ok: false, connected: false, channel: 'native' };
    }
    const o = opts || {};
    const params = [];
    if (o.course) params.push('course=' + encodeURIComponent(String(o.course)));
    if (o.metadataOnly) params.push('metadataOnly=1');
    const path = '/api/v1/archive/hydrate' + (params.length ? '?' + params.join('&') : '');
    const httpRes = await sendLocalHttp(s.desktopBridgeUrl, path, 'GET', undefined, 12000);
    if (httpRes && httpRes.ok && Array.isArray(httpRes.courses)) {
      return Object.assign({ ok: true, connected: true, channel: 'http' }, httpRes);
    }
    return { ok: false, connected: false, channel: 'offline', error: httpRes && httpRes.error };
  }

  /** Trigger Desktop to sweep newly downloaded files from Firefox Downloads into a migrated library. */
  async function triggerDesktopArchiveIngest(settings) {
    const s = settings || {};
    const mode = s.desktopSyncMode || 'auto';
    if (mode === 'off' || mode === 'native') {
      return { ok: false, movedFiles: 0, error: 'HTTP bridge disabled' };
    }
    const httpRes = await sendLocalHttp(s.desktopBridgeUrl, '/api/v1/archive/ingest', 'POST', {}, 12000);
    if (httpRes && httpRes.ok) {
      return httpRes;
    }
    return { ok: false, movedFiles: 0, error: (httpRes && httpRes.error) || 'Desktop app offline' };
  }

  const AnamnesisDesktopBridge = {
    PROTOCOL_VERSION: PROTOCOL_VERSION,
    NATIVE_HOST_ID: NATIVE_HOST_ID,
    DEFAULT_HTTP_BASE: DEFAULT_HTTP_BASE,
    buildEnvelope: buildEnvelope,
    sanitizeLoopbackBaseUrl: sanitizeLoopbackBaseUrl,
    hasNativePermission: hasNativePermission,
    pingDesktop: pingDesktop,
    pushEvents: pushEvents,
    fetchSidebarSnapshot: fetchSidebarSnapshot,
    fetchArchiveHydration: fetchArchiveHydration,
    triggerDesktopArchiveIngest: triggerDesktopArchiveIngest,
    sendFriendCheer: sendFriendCheer
  };

  root.AnamnesisDesktopBridge = AnamnesisDesktopBridge;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = AnamnesisDesktopBridge;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
