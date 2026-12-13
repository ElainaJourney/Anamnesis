/**
 * lib/zip.js — Zero-dependency pure-JS ZIP writer (CRC-32 + STORE + UTF-8 flags).
 *
 * Used by background.js to export an entire SPEC.md `/courses/<slug>/` directory
 * tree as a single downloadable `.zip` archive without external libraries.
 *
 * Uses STORE (uncompressed, method 0) so ZIP generation is instantaneous, works
 * cleanly for already-compressed PDFs/images, and stays small and auditable for AMO.
 *
 * Exposes `globalThis.AnamnesisZip` (and CommonJS `module.exports`).
 */
(function (root) {
  'use strict';

  // Precompute standard IEEE 802.3 CRC-32 lookup table
  const CRC_TABLE = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
    }
    CRC_TABLE[i] = c >>> 0;
  }

  /** Compute unsigned 32-bit CRC-32 checksum for a Uint8Array. */
  function crc32(bytes) {
    let crc = 0xffffffff;
    for (let i = 0; i < bytes.length; i++) {
      crc = CRC_TABLE[(crc ^ bytes[i]) & 0xff] ^ (crc >>> 8);
    }
    return (crc ^ 0xffffffff) >>> 0;
  }

  /** Normalize string / ArrayBuffer / TypedArray input into a Uint8Array. */
  function toUint8Array(data) {
    if (data instanceof Uint8Array) return data;
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    if (ArrayBuffer.isView(data)) {
      return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    }
    const enc = new TextEncoder();
    return enc.encode(String(data || ''));
  }

  /** Pack a JS Date into legacy MS-DOS 16-bit time and date fields for ZIP headers. */
  function dosTimeDate(date) {
    const d = date instanceof Date ? date : new Date();
    const year = Math.max(1980, d.getFullYear());
    const dosTime =
      ((d.getHours() & 0x1f) << 11) |
      ((d.getMinutes() & 0x3f) << 5) |
      ((d.getSeconds() >> 1) & 0x1f);
    const dosDate =
      (((year - 1980) & 0x7f) << 9) |
      (((d.getMonth() + 1) & 0x0f) << 5) |
      (d.getDate() & 0x1f);
    return { dosTime: dosTime, dosDate: dosDate };
  }

  /**
   * Build a valid ZIP archive byte buffer from an array of file entries.
   *
   * @param {Array<{name: string, data: string|Uint8Array|ArrayBuffer, date?: Date}>} entries
   * @returns {Uint8Array}
   */
  function buildZip(entries) {
    const enc = new TextEncoder();
    const localParts = [];
    const centralParts = [];
    let offset = 0;

    // Deduplicate paths so malformed merges never emit duplicate archive entries
    const seenNames = new Set();

    for (const entry of entries) {
      if (!entry || !entry.name) continue;
      const normalizedName = String(entry.name).replace(/^\/+/, '').replace(/\\/g, '/');
      if (!normalizedName || seenNames.has(normalizedName)) continue;
      seenNames.add(normalizedName);

      const nameBytes = enc.encode(normalizedName);
      const dataBytes = toUint8Array(entry.data);
      const crc = crc32(dataBytes);
      const dt = dosTimeDate(entry.date);

      // 1. Local file header (30 bytes + UTF-8 filename)
      const localHeader = new ArrayBuffer(30);
      const lv = new DataView(localHeader);
      lv.setUint32(0, 0x04034b50, true); // Local file header signature
      lv.setUint16(4, 20, true);         // Version needed to extract (2.0)
      lv.setUint16(6, 0x0800, true);     // General purpose bit 11: UTF-8 filename
      lv.setUint16(8, 0, true);          // Compression method: 0 = STORE
      lv.setUint16(10, dt.dosTime, true);
      lv.setUint16(12, dt.dosDate, true);
      lv.setUint32(14, crc, true);
      lv.setUint32(18, dataBytes.length, true); // Compressed size
      lv.setUint32(22, dataBytes.length, true); // Uncompressed size
      lv.setUint16(26, nameBytes.length, true); // Filename length
      lv.setUint16(28, 0, true);                // Extra field length

      localParts.push(new Uint8Array(localHeader), nameBytes, dataBytes);

      // 2. Central directory file header (46 bytes + UTF-8 filename)
      const centralHeader = new ArrayBuffer(46);
      const cv = new DataView(centralHeader);
      cv.setUint32(0, 0x02014b50, true); // Central directory signature
      cv.setUint16(4, 20, true);         // Version made by
      cv.setUint16(6, 20, true);         // Version needed
      cv.setUint16(8, 0x0800, true);     // UTF-8 filename flag
      cv.setUint16(10, 0, true);         // Compression method: STORE
      cv.setUint16(12, dt.dosTime, true);
      cv.setUint16(14, dt.dosDate, true);
      cv.setUint32(16, crc, true);
      cv.setUint32(20, dataBytes.length, true);
      cv.setUint32(24, dataBytes.length, true);
      cv.setUint16(28, nameBytes.length, true);
      cv.setUint16(30, 0, true);         // Extra field length
      cv.setUint16(32, 0, true);         // File comment length
      cv.setUint16(34, 0, true);         // Disk number start
      cv.setUint16(36, 0, true);         // Internal file attributes
      cv.setUint32(38, 0, true);         // External file attributes
      cv.setUint32(42, offset, true);    // Byte offset of local header

      centralParts.push(new Uint8Array(centralHeader), nameBytes);
      offset += 30 + nameBytes.length + dataBytes.length;
    }

    const centralSize = centralParts.reduce((acc, part) => acc + part.length, 0);
    const entryCount = seenNames.size;

    // 3. End of Central Directory (EOCD) record (22 bytes)
    const eocd = new ArrayBuffer(22);
    const ev = new DataView(eocd);
    ev.setUint32(0, 0x06054b50, true); // EOCD signature
    ev.setUint16(4, 0, true);          // Number of this disk
    ev.setUint16(6, 0, true);          // Disk where central dir starts
    ev.setUint16(8, entryCount, true); // Entries on this disk
    ev.setUint16(10, entryCount, true);// Total entries
    ev.setUint32(12, centralSize, true);
    ev.setUint32(16, offset, true);    // Offset of central directory
    ev.setUint16(20, 0, true);         // Archive comment length

    // Concatenate local records + central directory + EOCD into one buffer
    const totalLength = offset + centralSize + 22;
    const output = new Uint8Array(totalLength);
    let pos = 0;
    for (const part of localParts) {
      output.set(part, pos);
      pos += part.length;
    }
    for (const part of centralParts) {
      output.set(part, pos);
      pos += part.length;
    }
    output.set(new Uint8Array(eocd), pos);

    return output;
  }

  const AnamnesisZip = {
    crc32: crc32,
    buildZip: buildZip
  };

  root.AnamnesisZip = AnamnesisZip;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = AnamnesisZip;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
