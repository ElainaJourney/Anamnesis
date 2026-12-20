/**
 * service-worker.js — Chromium MV3 background service worker entry point
 * (Chrome, Edge, Brave, Opera). Loads the exact same shared libraries and
 * background event-page logic used by Firefox MV3's `background.scripts`.
 */
/* global importScripts */
'use strict';

importScripts(
  'lib/spec.js',
  'lib/events.js',
  'lib/desktop-bridge.js',
  'lib/zip.js',
  'lib/exporter.js',
  'lib/gform-parser.js',
  'background.js'
);
