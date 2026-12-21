//! `anki_apkg.rs` — Pure-Rust Native Anki `.apkg` / `.colpkg` Importer.
//!
//! Zero external SQLite or unzip crates required:
//! - Minimal PKZIP reader (`stored` + `DEFLATE` via `flate2`)
//! - Optional `zstd` CLI decompression for Anki 23.10+ (`collection.anki21b` & zstd media)
//! - Pure-Rust read-only SQLite3 B-tree table scanner (handles interior/leaf pages + overflow chains)
//! - Extracts rich note fields (`word`, `sentence`, `sentence_translation`, `cloze_text`,
//!   `occlusion_rects`, `category`, `subdeck`, `note_type`, `tags`) and copies referenced audio/image
//!   assets into `<archive_root>/decks/<deck_id>/media/`.

use crate::decks::{
    clean_anki_html, decks_dir, enrich_deck_metadata, save_deck, slugify, DeckCard,
    DeckImportResult, FlashcardDeck, OcclusionRect,
};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_ZIP_ENTRY_BYTES: usize = 256 * 1024 * 1024;
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

// ---------------------------------------------------------------------------
// 1. Pure-Rust PKZIP reader (Stored + DEFLATE)
// ---------------------------------------------------------------------------

pub(crate) struct ZipEntryMeta {
    pub(crate) method: u16,
    pub(crate) comp_size: usize,
    pub(crate) local_header_offset: usize,
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let b = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub(crate) fn parse_zip_directory(data: &[u8]) -> Result<HashMap<String, ZipEntryMeta>, String> {
    if data.len() < 22 {
        return Err("This file is too small to be a valid Anki .apkg archive.".to_string());
    }
    let min_eocd = data.len().saturating_sub(65_557);
    let mut eocd_off = None;
    let mut pos = data.len() - 22;
    loop {
        if data.get(pos..pos + 4) == Some(&[0x50, 0x4B, 0x05, 0x06]) {
            eocd_off = Some(pos);
            break;
        }
        if pos == min_eocd {
            break;
        }
        pos -= 1;
    }
    let eocd = eocd_off
        .ok_or_else(|| "Could not locate ZIP directory inside this .apkg file.".to_string())?;
    let entry_count = read_u16_le(data, eocd + 10).unwrap_or(0) as usize;
    let cd_offset = read_u32_le(data, eocd + 16).unwrap_or(0) as usize;

    let mut out = HashMap::new();
    let mut cur = cd_offset;
    for _ in 0..entry_count {
        if data.get(cur..cur + 4) != Some(&[0x50, 0x4B, 0x01, 0x02]) {
            break;
        }
        let method = read_u16_le(data, cur + 10).unwrap_or(0);
        let comp_size = read_u32_le(data, cur + 20).unwrap_or(0) as usize;
        let name_len = read_u16_le(data, cur + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(data, cur + 30).unwrap_or(0) as usize;
        let comment_len = read_u16_le(data, cur + 32).unwrap_or(0) as usize;
        let lfh_off = read_u32_le(data, cur + 42).unwrap_or(0) as usize;
        let Some(name_bytes) = data.get(cur + 46..cur + 46 + name_len) else {
            break;
        };
        let name = String::from_utf8_lossy(name_bytes).to_string();
        out.insert(
            name,
            ZipEntryMeta {
                method,
                comp_size,
                local_header_offset: lfh_off,
            },
        );
        cur = cur
            .saturating_add(46)
            .saturating_add(name_len)
            .saturating_add(extra_len)
            .saturating_add(comment_len);
    }
    Ok(out)
}

pub(crate) fn extract_zip_entry(data: &[u8], meta: &ZipEntryMeta) -> Result<Vec<u8>, String> {
    let off = meta.local_header_offset;
    if data.get(off..off + 4) != Some(&[0x50, 0x4B, 0x03, 0x04]) {
        return Err("Corrupt ZIP local header inside .apkg archive.".to_string());
    }
    let name_len = read_u16_le(data, off + 26).unwrap_or(0) as usize;
    let extra_len = read_u16_le(data, off + 28).unwrap_or(0) as usize;
    let start = off
        .saturating_add(30)
        .saturating_add(name_len)
        .saturating_add(extra_len);
    let end = start.saturating_add(meta.comp_size);
    let raw = data
        .get(start..end)
        .ok_or_else(|| "Truncated ZIP entry inside .apkg archive.".to_string())?;

    match meta.method {
        0 => {
            if raw.len() > MAX_ZIP_ENTRY_BYTES {
                return Err("Anki archive entry exceeds 256 MB safety limit.".to_string());
            }
            Ok(raw.to_vec())
        }
        8 => {
            let mut dec = DeflateDecoder::new(raw).take((MAX_ZIP_ENTRY_BYTES + 1) as u64);
            let mut out = Vec::new();
            dec.read_to_end(&mut out)
                .map_err(|e| format!("Failed decompressing .apkg entry: {e}"))?;
            if out.len() > MAX_ZIP_ENTRY_BYTES {
                return Err("Decompressed Anki entry exceeds 256 MB safety limit.".to_string());
            }
            Ok(out)
        }
        other => Err(format!("Unsupported ZIP compression method ({other}) in .apkg.")),
    }
}

fn find_zstd_binary() -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        let exe = if cfg!(windows) { "zstd.exe" } else { "zstd" };
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(exe);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for raw in [
        "/opt/homebrew/bin/zstd",
        "/usr/local/bin/zstd",
        "/usr/bin/zstd",
    ] {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn maybe_decompress_zstd(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if bytes.len() < 4 || bytes[..4] != ZSTD_MAGIC {
        return Ok(bytes);
    }
    let zstd = find_zstd_binary().ok_or_else(|| {
        "This newer Anki deck uses zstd compression (.anki21b). Export it from Anki with 'Support older Anki versions' checked, or install zstd.".to_string()
    })?;
    let mut child = Command::new(zstd)
        .args(["-d", "-c", "-q"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not run zstd to read .anki21b deck: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(&bytes);
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed reading zstd output: {e}"))?;
    if !output.status.success() {
        return Err("Failed decompressing zstd-encoded Anki collection.".to_string());
    }
    if output.stdout.len() > MAX_ZIP_ENTRY_BYTES {
        return Err("Decompressed Anki collection exceeds 256 MB safety limit.".to_string());
    }
    Ok(output.stdout)
}

// ---------------------------------------------------------------------------
// 2. Pure-Rust Read-Only SQLite3 B-Tree Table Scanner
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) enum SqlVal {
    Null,
    Int(i64),
    Float(f64),
    Text(String),
    Blob,
}

impl SqlVal {
    pub(crate) fn as_str(&self) -> Option<&str> {
        match self {
            SqlVal::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
    pub(crate) fn as_i64(&self) -> Option<i64> {
        match self {
            SqlVal::Int(v) => Some(*v),
            _ => None,
        }
    }
    #[allow(dead_code)]
    pub(crate) fn as_f64(&self) -> Option<f64> {
        match self {
            SqlVal::Float(v) => Some(*v),
            SqlVal::Int(v) => Some(*v as f64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SqliteTableMeta {
    pub root_page: u32,
    pub columns: Vec<String>,
}

fn parse_create_table_columns(sql: &str) -> Vec<String> {
    let Some(open_idx) = sql.find('(') else {
        return Vec::new();
    };
    let Some(close_idx) = sql.rfind(')') else {
        return Vec::new();
    };
    if close_idx <= open_idx {
        return Vec::new();
    }
    let body = &sql[open_idx + 1..close_idx];
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut depth = 0i32;
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in body.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '(' if !in_single && !in_double => depth += 1,
            ')' if !in_single && !in_double => depth = (depth - 1).max(0),
            ',' if depth == 0 && !in_single && !in_double => {
                parts.push(body[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = body[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }

    let mut cols = Vec::new();
    for part in parts {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let first_raw = if let Some(rest) = trimmed.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else if let Some(rest) = trimmed.strip_prefix('`') {
            rest.split('`').next().unwrap_or("")
        } else if let Some(rest) = trimmed.strip_prefix('[') {
            rest.split(']').next().unwrap_or("")
        } else {
            trimmed.split_whitespace().next().unwrap_or("")
        };
        let first_clean = first_raw.trim();
        if first_clean.is_empty() {
            continue;
        }
        let upper = first_clean.to_ascii_uppercase();
        if matches!(
            upper.as_str(),
            "PRIMARY" | "FOREIGN" | "UNIQUE" | "CHECK" | "CONSTRAINT"
        ) {
            continue;
        }
        cols.push(first_clean.to_string());
    }
    cols
}

fn read_u16_be(buf: &[u8], off: usize) -> Option<u16> {
    let b = buf.get(off..off + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

fn read_u32_be(buf: &[u8], off: usize) -> Option<u32> {
    let b = buf.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Read an SQLite big-endian Huffman varint (up to 9 bytes), returning `(value, bytes_read)`.
fn read_sqlite_varint(buf: &[u8], off: usize) -> Option<(u64, usize)> {
    let mut val = 0u64;
    for i in 0..9 {
        let byte = *buf.get(off + i)?;
        if i == 8 {
            val = (val << 8) | byte as u64;
            return Some((val, 9));
        }
        val = (val << 7) | (byte & 0x7F) as u64;
        if (byte & 0x80) == 0 {
            return Some((val, i + 1));
        }
    }
    None
}

pub(crate) struct SqliteReader<'a> {
    db: &'a [u8],
    page_size: usize,
    usable_size: usize,
    page_count: u32,
}

impl<'a> SqliteReader<'a> {
    pub(crate) fn open(db: &'a [u8]) -> Result<Self, String> {
        if db.len() < 100 || &db[..16] != b"SQLite format 3\0" {
            return Err("Invalid SQLite database inside .apkg archive.".to_string());
        }
        let raw_ps = read_u16_be(db, 16).unwrap_or(0) as usize;
        let page_size = if raw_ps == 1 { 65_536 } else { raw_ps };
        if page_size < 512 || !page_size.is_power_of_two() {
            return Err(format!("Unsupported SQLite page size: {page_size}"));
        }
        let reserved = db[20] as usize;
        let usable_size = page_size.saturating_sub(reserved);
        if usable_size < 480 {
            return Err("Corrupt SQLite usable page size.".to_string());
        }
        let page_count = (db.len() / page_size) as u32;
        Ok(Self {
            db,
            page_size,
            usable_size,
            page_count,
        })
    }

    fn page(&self, page_num: u32) -> Option<&'a [u8]> {
        if page_num == 0 || page_num > self.page_count {
            return None;
        }
        let start = (page_num as usize - 1) * self.page_size;
        self.db.get(start..start + self.page_size)
    }

    fn read_cell_payload(
        &self,
        page_bytes: &[u8],
        start: usize,
        payload_len: usize,
    ) -> Option<Vec<u8>> {
        let u = self.usable_size;
        let x = u.saturating_sub(35);
        let local_len = if payload_len <= x {
            payload_len
        } else {
            let m = ((u.saturating_sub(12)) * 32 / 255).saturating_sub(23);
            let k = m + ((payload_len - m) % u.saturating_sub(4));
            if k <= x { k } else { m }
        };

        let mut out = Vec::with_capacity(payload_len.min(16 * 1024 * 1024));
        let local = page_bytes.get(start..start + local_len)?;
        out.extend_from_slice(local);

        if local_len < payload_len {
            let mut next_pg = read_u32_be(page_bytes, start + local_len).unwrap_or(0);
            let mut visited = HashSet::new();
            let chunk_cap = u.saturating_sub(4);
            while out.len() < payload_len && next_pg != 0 {
                if !visited.insert(next_pg) {
                    break;
                }
                let Some(ov) = self.page(next_pg) else {
                    break;
                };
                let following = read_u32_be(ov, 0).unwrap_or(0);
                let take = (payload_len - out.len()).min(chunk_cap);
                if let Some(slice) = ov.get(4..4 + take) {
                    out.extend_from_slice(slice);
                } else {
                    break;
                }
                next_pg = following;
            }
        }
        Some(out)
    }

    fn decode_record(payload: &[u8]) -> Vec<SqlVal> {
        let Some((hdr_len_u64, mut hdr_pos)) = read_sqlite_varint(payload, 0) else {
            return Vec::new();
        };
        let hdr_end = (hdr_len_u64 as usize).min(payload.len());
        let mut serials = Vec::new();
        while hdr_pos < hdr_end {
            let Some((st, step)) = read_sqlite_varint(payload, hdr_pos) else {
                break;
            };
            serials.push(st);
            hdr_pos += step;
        }
        let mut data_pos = hdr_end;
        let mut row = Vec::with_capacity(serials.len());
        for st in serials {
            let val = match st {
                0 => SqlVal::Null,
                1 => {
                    let v = payload.get(data_pos).map(|&b| b as i8 as i64).unwrap_or(0);
                    data_pos += 1;
                    SqlVal::Int(v)
                }
                2 => {
                    let v = payload
                        .get(data_pos..data_pos + 2)
                        .map(|b| i16::from_be_bytes([b[0], b[1]]) as i64)
                        .unwrap_or(0);
                    data_pos += 2;
                    SqlVal::Int(v)
                }
                3 => {
                    let v = payload
                        .get(data_pos..data_pos + 3)
                        .map(|b| {
                            let raw = ((b[0] as i32) << 16) | ((b[1] as i32) << 8) | (b[2] as i32);
                            if (raw & 0x0080_0000) != 0 {
                                (raw | !0x00FF_FFFF) as i64
                            } else {
                                raw as i64
                            }
                        })
                        .unwrap_or(0);
                    data_pos += 3;
                    SqlVal::Int(v)
                }
                4 => {
                    let v = payload
                        .get(data_pos..data_pos + 4)
                        .map(|b| i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64)
                        .unwrap_or(0);
                    data_pos += 4;
                    SqlVal::Int(v)
                }
                5 => {
                    let v = payload
                        .get(data_pos..data_pos + 6)
                        .map(|b| {
                            let mut arr = [0u8; 8];
                            arr[2..8].copy_from_slice(b);
                            let raw = i64::from_be_bytes(arr);
                            if (raw & 0x0000_8000_0000_0000) != 0 {
                                raw | !0x0000_FFFF_FFFF_FFFF
                            } else {
                                raw
                            }
                        })
                        .unwrap_or(0);
                    data_pos += 6;
                    SqlVal::Int(v)
                }
                6 => {
                    let v = payload
                        .get(data_pos..data_pos + 8)
                        .map(|b| {
                            i64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
                        })
                        .unwrap_or(0);
                    data_pos += 8;
                    SqlVal::Int(v)
                }
                7 => {
                    let v = payload
                        .get(data_pos..data_pos + 8)
                        .map(|b| {
                            f64::from_be_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
                        })
                        .unwrap_or(0.0);
                    data_pos += 8;
                    SqlVal::Float(v)
                }
                8 => SqlVal::Int(0),
                9 => SqlVal::Int(1),
                n if n >= 12 && n % 2 == 0 => {
                    let len = ((n - 12) / 2) as usize;
                    data_pos = data_pos.saturating_add(len);
                    SqlVal::Blob
                }
                n if n >= 13 && n % 2 == 1 => {
                    let len = ((n - 13) / 2) as usize;
                    let bytes = payload
                        .get(data_pos..data_pos.saturating_add(len).min(payload.len()))
                        .unwrap_or(&[]);
                    data_pos = data_pos.saturating_add(len);
                    SqlVal::Text(String::from_utf8_lossy(bytes).to_string())
                }
                _ => SqlVal::Null,
            };
            row.push(val);
        }
        row
    }

    pub(crate) fn scan_table(
        &self,
        root_page: u32,
        mut on_row: impl FnMut(i64, Vec<SqlVal>),
    ) {
        let mut visited = HashSet::new();
        self.walk_table_page(root_page, &mut visited, &mut on_row);
    }

    fn walk_table_page(
        &self,
        page_num: u32,
        visited: &mut HashSet<u32>,
        on_row: &mut impl FnMut(i64, Vec<SqlVal>),
    ) {
        if !visited.insert(page_num) {
            return;
        }
        let Some(pg) = self.page(page_num) else {
            return;
        };
        let hdr_off = if page_num == 1 { 100 } else { 0 };
        let Some(&page_type) = pg.get(hdr_off) else {
            return;
        };
        let cell_count = read_u16_be(pg, hdr_off + 3).unwrap_or(0) as usize;

        match page_type {
            0x05 => {
                // Table interior B-tree page
                let ptrs_start = hdr_off + 12;
                for i in 0..cell_count {
                    let Some(cell_off) = read_u16_be(pg, ptrs_start + i * 2).map(|v| v as usize)
                    else {
                        break;
                    };
                    if let Some(child_pg) = read_u32_be(pg, cell_off) {
                        self.walk_table_page(child_pg, visited, on_row);
                    }
                }
                if let Some(right_pg) = read_u32_be(pg, hdr_off + 8) {
                    self.walk_table_page(right_pg, visited, on_row);
                }
            }
            0x0D => {
                // Table leaf B-tree page
                let ptrs_start = hdr_off + 8;
                for i in 0..cell_count {
                    let Some(cell_off) = read_u16_be(pg, ptrs_start + i * 2).map(|v| v as usize)
                    else {
                        break;
                    };
                    let Some((payload_len_u64, l1)) = read_sqlite_varint(pg, cell_off) else {
                        continue;
                    };
                    let Some((rowid_u64, l2)) = read_sqlite_varint(pg, cell_off + l1) else {
                        continue;
                    };
                    let payload_start = cell_off + l1 + l2;
                    let payload_len = payload_len_u64 as usize;
                    if let Some(payload) = self.read_cell_payload(pg, payload_start, payload_len) {
                        let vals = Self::decode_record(&payload);
                        on_row(rowid_u64 as i64, vals);
                    }
                }
            }
            _ => {}
        }
    }

    fn schema_tables(&self) -> HashMap<String, u32> {
        self.schema_table_metas()
            .into_iter()
            .map(|(k, v)| (k, v.root_page))
            .collect()
    }

    pub(crate) fn schema_table_metas(&self) -> HashMap<String, SqliteTableMeta> {
        let mut tables = HashMap::new();
        self.scan_table(1, |_rowid, cols| {
            // sqlite_master: (type, name, tbl_name, rootpage, sql)
            let is_table = cols.first().and_then(SqlVal::as_str) == Some("table");
            if is_table {
                if let (Some(name), Some(root)) = (
                    cols.get(1).and_then(SqlVal::as_str),
                    cols.get(3).and_then(SqlVal::as_i64),
                ) {
                    if root > 0 {
                        let sql = cols.get(4).and_then(SqlVal::as_str).unwrap_or("");
                        tables.insert(
                            name.to_string(),
                            SqliteTableMeta {
                                root_page: root as u32,
                                columns: parse_create_table_columns(sql),
                            },
                        );
                    }
                }
            }
        });
        tables
    }
}

// ---------------------------------------------------------------------------
// 3. Anki Media Map (JSON + 23.10+ Protobuf) & Rich Note Extraction
// ---------------------------------------------------------------------------

fn read_pb_varint(buf: &[u8], off: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *off < buf.len() && shift < 64 {
        let b = buf[*off];
        *off += 1;
        val |= ((b & 0x7F) as u64) << shift;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

fn parse_anki_media_manifest(bytes: Vec<u8>) -> HashMap<String, String> {
    let Ok(raw) = maybe_decompress_zstd(bytes) else {
        return HashMap::new();
    };
    if let Ok(text) = std::str::from_utf8(&raw) {
        if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(text.trim()) {
            return map;
        }
    }
    // Anki 23.10+ protobuf `MediaEntries`: repeated MediaEntry (field 1, wire 2) where
    // MediaEntry.name is field 1 (wire 2, UTF-8 string).
    let mut out = HashMap::new();
    let mut off = 0usize;
    let mut idx = 0usize;
    while off < raw.len() {
        let Some(tag) = read_pb_varint(&raw, &mut off) else {
            break;
        };
        let field = tag >> 3;
        let wire = tag & 0x7;
        if field == 1 && wire == 2 {
            let Some(len) = read_pb_varint(&raw, &mut off).map(|v| v as usize) else {
                break;
            };
            let Some(entry_buf) = raw.get(off..off.saturating_add(len)) else {
                break;
            };
            off += len;
            let mut inner = 0usize;
            while inner < entry_buf.len() {
                let Some(itag) = read_pb_varint(entry_buf, &mut inner) else {
                    break;
                };
                let ifield = itag >> 3;
                let iwire = itag & 0x7;
                if ifield == 1 && iwire == 2 {
                    let Some(ilen) = read_pb_varint(entry_buf, &mut inner).map(|v| v as usize) else {
                        break;
                    };
                    if let Some(nb) = entry_buf.get(inner..inner.saturating_add(ilen)) {
                        if let Ok(name) = std::str::from_utf8(nb) {
                            if !name.is_empty() {
                                out.insert(idx.to_string(), name.to_string());
                            }
                        }
                    }
                    break;
                } else if iwire == 0 {
                    let _ = read_pb_varint(entry_buf, &mut inner);
                } else if iwire == 2 {
                    let Some(sk) = read_pb_varint(entry_buf, &mut inner).map(|v| v as usize) else {
                        break;
                    };
                    inner = inner.saturating_add(sk);
                } else if iwire == 5 {
                    inner = inner.saturating_add(4);
                } else if iwire == 1 {
                    inner = inner.saturating_add(8);
                } else {
                    break;
                }
            }
            idx += 1;
        } else if wire == 0 {
            let _ = read_pb_varint(&raw, &mut off);
        } else if wire == 2 {
            let Some(sk) = read_pb_varint(&raw, &mut off).map(|v| v as usize) else {
                break;
            };
            off = off.saturating_add(sk);
        } else {
            break;
        }
    }
    out
}

#[derive(Debug, Clone, Default)]
struct ModelDef {
    name: String,
    fields: Vec<String>,
}

fn sanitize_media_filename(raw: &str) -> Option<String> {
    let base = Path::new(raw.trim()).file_name()?.to_str()?;
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() || clean == "." || clean == ".." {
        None
    } else {
        Some(clean)
    }
}

fn extract_sound_ref(raw: &str) -> Option<String> {
    let start = raw.find("[sound:")?;
    let rest = &raw[start + 7..];
    let end = rest.find(']')?;
    let name = rest[..end].trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn strip_sound_tags(raw: &str) -> String {
    let mut s = raw.to_string();
    while let Some(start) = s.find("[sound:") {
        if let Some(end_rel) = s[start..].find(']') {
            s.replace_range(start..start + end_rel + 1, "");
        } else {
            break;
        }
    }
    s
}

const IMG_SRC_REGEX: &str = r#"(?i)<img[^>]+src\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>]+))"#;

/// Decode URL percent-escapes (`%20` -> `' '`) in media filenames safely.
pub fn percent_decode_filename(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(10 + (b - b'a')),
        b'A'..=b'F' => Some(10 + (b - b'A')),
        _ => None,
    }
}

fn is_local_media_ref(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    !(low.starts_with("http://") || low.starts_with("https://") || low.starts_with("data:"))
}

fn extract_img_src(raw: &str, re: &Regex) -> Option<String> {
    for caps in re.captures_iter(raw) {
        let name = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map(|m| m.as_str().trim())
            .unwrap_or("");
        if is_local_media_ref(name) {
            return Some(name.to_string());
        }
    }
    None
}

fn extract_all_media_refs_in_field(
    raw: &str,
    img_re: &Regex,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let mut rest = raw;
    while let Some(start) = rest.find("[sound:") {
        let after = &rest[start + 7..];
        let Some(end) = after.find(']') else { break };
        let name = after[..end].trim();
        if is_local_media_ref(name) && seen.insert(name.to_string()) {
            out.push(name.to_string());
        }
        rest = &after[end + 1..];
    }
    for caps in img_re.captures_iter(raw) {
        let name = caps
            .get(1)
            .or_else(|| caps.get(2))
            .or_else(|| caps.get(3))
            .map(|m| m.as_str().trim())
            .unwrap_or("");
        if is_local_media_ref(name) && seen.insert(name.to_string()) {
            out.push(name.to_string());
        }
    }
}

fn collect_crowdanki_note_media(
    val: &serde_json::Value,
    img_re: &Regex,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    if let Some(notes) = val.get("notes").and_then(|v| v.as_array()) {
        for note in notes {
            if let Some(fields) = note.get("fields").and_then(|v| v.as_array()) {
                for f in fields {
                    if let Some(s) = f.as_str() {
                        extract_all_media_refs_in_field(s, img_re, out, seen);
                    }
                }
            }
        }
    }
    if let Some(children) = val.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_crowdanki_note_media(child, img_re, out, seen);
        }
    }
}

fn collect_crowdanki_manifest_media(
    val: &serde_json::Value,
    out: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    if let Some(arr) = val.get("media_files").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(name) = item.as_str().map(str::trim) {
                if is_local_media_ref(name) && seen.insert(name.to_string()) {
                    out.push(name.to_string());
                }
            }
        }
    }
    if let Some(children) = val.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_crowdanki_manifest_media(child, out, seen);
        }
    }
}

/// Collect unique local audio/image filenames referenced by a CrowdAnki `deck.json`.
/// Pass 1 collects `[sound:...]` and `<img src="...">` actually used in note fields across all
/// nested subdecks; Pass 2 appends any remaining entries declared in `media_files`.
pub fn collect_crowdanki_media_refs(json_raw: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(json_raw) else {
        return Vec::new();
    };
    let img_re = Regex::new(IMG_SRC_REGEX).unwrap();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    collect_crowdanki_note_media(&val, &img_re, &mut out, &mut seen);
    collect_crowdanki_manifest_media(&val, &mut out, &mut seen);
    out
}

/// Standard IEEE 802.3 CRC-32 checksum used by PKZIP headers.
fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

/// Pack a CrowdAnki `deck.json` and fetched `(leaf_name, bytes)` media entries into a
/// standards-compliant DEFLATE `.zip` archive (`deck.json` + `media/<leaf_name>`).
pub fn pack_crowdanki_zip(deck_json: &[u8], media_files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut entries: Vec<(String, &[u8])> = Vec::with_capacity(1 + media_files.len());
    entries.push(("deck.json".to_string(), deck_json));
    let mut seen_names: HashSet<String> = HashSet::new();
    seen_names.insert("deck.json".to_string());

    for (raw_name, bytes) in media_files {
        let leaf = raw_name
            .trim_start_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(raw_name.as_str())
            .trim();
        if leaf.is_empty() || leaf == "." || leaf == ".." || leaf.contains('\\') {
            continue;
        }
        let zip_name = format!("media/{leaf}");
        if seen_names.insert(zip_name.clone()) {
            entries.push((zip_name, bytes.as_slice()));
        }
    }

    let mut out = Vec::new();
    let mut central = Vec::new();
    let entry_count = entries.len().min(u16::MAX as usize);

    for (name, data) in entries.into_iter().take(entry_count) {
        let name_bytes = name.as_bytes();
        let crc = crc32_ieee(data);
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
        let _ = enc.write_all(data);
        let comp = enc.finish().unwrap_or_else(|_| data.to_vec());
        let method: u16 = if comp.len() < data.len() { 8 } else { 0 };
        let payload = if method == 8 { comp.as_slice() } else { data };
        let lfh_off = out.len() as u32;

        // Local file header
        out.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // mod time/date
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        // Central directory header
        central.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 filename flag
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes()); // mod time/date
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra len
        central.extend_from_slice(&0u16.to_le_bytes()); // comment len
        central.extend_from_slice(&0u16.to_le_bytes()); // disk number start
        central.extend_from_slice(&0u16.to_le_bytes()); // internal file attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external file attrs
        central.extend_from_slice(&lfh_off.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_off = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    // End of central directory
    out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
    out.extend_from_slice(&0u16.to_le_bytes()); // disk number
    out.extend_from_slice(&0u16.to_le_bytes()); // cd start disk
    out.extend_from_slice(&(entry_count as u16).to_le_bytes());
    out.extend_from_slice(&(entry_count as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out
}

fn parse_occlusion_rects(raw: &str, re: &Regex) -> Vec<OcclusionRect> {
    re.captures_iter(raw)
        .enumerate()
        .filter_map(|(idx, caps)| {
            let left = caps.get(1)?.as_str().parse::<f32>().ok()?;
            let top = caps.get(2)?.as_str().parse::<f32>().ok()?;
            let width = caps.get(3)?.as_str().parse::<f32>().ok()?;
            let height = caps.get(4)?.as_str().parse::<f32>().ok()?;
            Some(OcclusionRect {
                id: format!("occ-{}", idx + 1),
                left,
                top,
                width,
                height,
            })
        })
        .collect()
}

fn parse_cloze_note(raw: &str, re: &Regex) -> Option<(String, String, String)> {
    // Returns (blanked_prompt, answer, raw_cloze_text)
    if !re.is_match(raw) {
        return None;
    }
    let mut answers = Vec::new();
    let prompt = re
        .replace_all(raw, |caps: &regex::Captures| {
            let ans = caps.get(1).map(|m| m.as_str()).unwrap_or("").trim();
            if !ans.is_empty() {
                answers.push(clean_anki_html(ans));
            }
            if let Some(hint) = caps.get(2).map(|m| m.as_str().trim()).filter(|h| !h.is_empty()) {
                format!("[{hint}]")
            } else {
                "[...]".to_string()
            }
        })
        .to_string();
    if answers.is_empty() {
        return None;
    }
    Some((
        clean_anki_html(&strip_sound_tags(&prompt)),
        answers.join(" / "),
        clean_anki_html(&strip_sound_tags(raw)),
    ))
}

fn field_role(name: &str) -> &'static str {
    let low = name.trim().to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "front"
            | "word"
            | "expression"
            | "vocab"
            | "vocabulary"
            | "term"
            | "german"
            | "spanish"
            | "french"
            | "italian"
            | "portuguese"
            | "dutch"
            | "japanese"
            | "korean"
            | "chinese"
            | "kanji"
            | "question"
            | "action"
            | "command"
            | "prompt"
            | "text"
            | "target"
            | "country"
    ) {
        "word"
    } else if matches!(
        low.as_str(),
        "back"
            | "meaning"
            | "translation"
            | "english"
            | "definition"
            | "answer"
            | "shortcut"
            | "hotkey"
            | "key"
            | "keys"
            | "capital"
            | "response"
    ) {
        "meaning"
    } else if low.contains("sentence") && (low.contains("trans") || low.contains("eng") || low.contains("mean"))
        || low.contains("example trans")
    {
        "sentence_translation"
    } else if matches!(
        low.as_str(),
        "sentence" | "example" | "context" | "example sentence" | "ziel-satz" | "phrase"
    ) || low.contains("example") && !low.contains("audio")
    {
        "sentence"
    } else if matches!(
        low.as_str(),
        "gender" | "article" | "pos" | "part of speech" | "mode" | "category" | "type"
    ) {
        "category"
    } else if low.contains("question mask") || low == "qmask" || low == "questionmask" {
        "question_mask"
    } else if low.contains("answer mask") || low == "amask" || low == "answermask" {
        "answer_mask"
    } else if matches!(
        low.as_str(),
        "notes" | "extra" | "hint" | "explanation" | "mnemonic" | "info" | "grammar" | "remarks" | "header"
    ) || low.contains("back extra") || low.starts_with("extra ")
    {
        "notes"
    } else if low.contains("audio") || low.contains("sound") {
        "audio"
    } else if low.contains("image") || low.contains("picture") || low.contains("map") || low.contains("flag") {
        "image"
    } else {
        "other"
    }
}

#[allow(clippy::too_many_arguments)]
fn build_card_from_anki_fields<F>(
    card_id: String,
    model: Option<&ModelDef>,
    field_vals: &[&str],
    tags: Vec<String>,
    subdeck: Option<String>,
    img_re: &Regex,
    occ_re: &Regex,
    cloze_re: &Regex,
    extract_media: &mut F,
) -> Option<DeckCard>
where
    F: FnMut(&str) -> Option<String>,
{
    if field_vals.is_empty() {
        return None;
    }

    let mut word: Option<String> = None;
    let mut meaning: Option<String> = None;
    let mut sentence: Option<String> = None;
    let mut sentence_translation: Option<String> = None;
    let mut category: Option<String> = None;
    let mut notes_parts: Vec<String> = Vec::new();
    let mut audio_file: Option<String> = None;
    let mut image_file: Option<String> = None;
    let mut question_mask_file: Option<String> = None;
    let mut answer_mask_file: Option<String> = None;
    let mut occlusion_rects: Vec<OcclusionRect> = Vec::new();
    let mut cloze_hit: Option<(String, String, String)> = None;
    let mut generic_texts: Vec<String> = Vec::new();

    for (i, &val) in field_vals.iter().enumerate() {
        if val.trim().is_empty() {
            continue;
        }
        let fname = model
            .and_then(|m| m.fields.get(i))
            .map(String::as_str)
            .unwrap_or("");
        let role = field_role(fname);
        if audio_file.is_none() {
            if let Some(sname) = extract_sound_ref(val) {
                audio_file = extract_media(&sname);
            }
        }
        if role == "question_mask" {
            if question_mask_file.is_none() {
                if let Some(mname) = extract_img_src(val, img_re) {
                    question_mask_file = extract_media(&mname);
                }
            }
            continue;
        }
        if role == "answer_mask" {
            if answer_mask_file.is_none() {
                if let Some(mname) = extract_img_src(val, img_re) {
                    answer_mask_file = extract_media(&mname);
                }
            }
            continue;
        }
        if image_file.is_none() {
            if let Some(iname) = extract_img_src(val, img_re) {
                image_file = extract_media(&iname);
            }
        }
        if occlusion_rects.is_empty() && val.to_ascii_lowercase().contains("image-occlusion:rect:") {
            occlusion_rects = parse_occlusion_rects(val, occ_re);
        }
        if cloze_hit.is_none() && val.contains("{{c") {
            cloze_hit = parse_cloze_note(val, cloze_re);
        }

        let cleaned = clean_anki_html(&strip_sound_tags(val));
        if cleaned.is_empty() {
            continue;
        }

        match role {
            "word" if word.is_none() => word = Some(cleaned),
            "meaning" if meaning.is_none() => meaning = Some(cleaned),
            "sentence" if sentence.is_none() => sentence = Some(cleaned),
            "sentence_translation" if sentence_translation.is_none() => {
                sentence_translation = Some(cleaned)
            }
            "category" if category.is_none() => category = Some(cleaned),
            "notes" => notes_parts.push(cleaned),
            "audio" | "image" => {}
            _ => generic_texts.push(cleaned),
        }
    }

    let (front, raw_back, cloze_text) =
        if (!occlusion_rects.is_empty() || question_mask_file.is_some()) && image_file.is_some() {
            let label = notes_parts
                .first()
                .cloned()
                .or_else(|| word.clone())
                .unwrap_or_else(|| "Identify the highlighted region".to_string());
            let ans = meaning
                .clone()
                .or_else(|| generic_texts.first().cloned())
                .unwrap_or_else(|| "Highlighted diagram region".to_string());
            (label, ans, None)
    } else if let Some((cprompt, cans, craw)) = cloze_hit {
        if word.is_none() {
            word = Some(cans.clone());
        }
        (cprompt, cans, Some(craw))
    } else {
        let mut fallback = generic_texts.into_iter();
        let f = word
            .clone()
            .or_else(|| fallback.next())
            .unwrap_or_default();
        let b = meaning
            .clone()
            .or_else(|| fallback.next())
            .unwrap_or_default();
        (f, b, None)
    };

    // Split trailing Wiktionary morphological / POS gloss dumps out of `back` into `notes`.
    let back = split_trailing_gloss_lines(&raw_back, &mut notes_parts);

    if front.trim().is_empty() || back.trim().is_empty() {
        return None;
    }

    Some(DeckCard {
        id: card_id,
        front: front.trim().to_string(),
        back: back.trim().to_string(),
        notes: notes_parts.join("\n"),
        tags,
        word,
        sentence,
        sentence_translation,
        audio_file,
        image_file,
        question_mask_file,
        answer_mask_file,
        occlusion_rects,
        cloze_text,
        category,
        subdeck,
        note_type: model.map(|m| m.name.clone()).filter(|n| !n.is_empty()),
    })
}

fn is_wiktionary_gloss_line(line: &str) -> bool {
    let low = format!(" {} ", line.to_lowercase());
    [
        " noun ",
        " verb ",
        " conj ",
        " adj ",
        " adv ",
        " pron ",
        " prep ",
        " postp ",
        "(intransitive)",
        "(transitive)",
    ]
    .iter()
    .any(|m| low.contains(m))
}

fn split_trailing_gloss_lines(raw_back: &str, notes_parts: &mut Vec<String>) -> String {
    let lines: Vec<&str> = raw_back
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() >= 2 && lines[1..].iter().any(|l| is_wiktionary_gloss_line(l)) {
        let gloss = lines[1..].join("\n");
        if !gloss.is_empty() {
            notes_parts.push(gloss);
        }
        return lines[0].to_string();
    }
    raw_back.to_string()
}

/// Fast check for whether a JSON string looks like a CrowdAnki deck export.
pub fn is_crowdanki_json_str(raw: &str) -> bool {
    let trimmed = raw.trim_start();
    if !trimmed.starts_with('{') {
        return false;
    }
    let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return false;
    };
    let Some(obj) = val.as_object() else {
        return false;
    };
    obj.get("__type__").and_then(|v| v.as_str()) == Some("Deck")
        || obj.contains_key("crowdanki_version")
        || (obj.contains_key("note_models")
            && (obj.contains_key("notes") || obj.contains_key("children")))
}

fn collect_crowdanki_models(
    val: &serde_json::Value,
    models: &mut HashMap<String, ModelDef>,
    fallback_model: &mut Option<ModelDef>,
) {
    if let Some(arr) = val.get("note_models").and_then(|v| v.as_array()) {
        for m in arr {
            let name = m
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let fields = m
                .get("flds")
                .and_then(|v| v.as_array())
                .map(|flds| {
                    flds.iter()
                        .filter_map(|f| f.get("name").and_then(|s| s.as_str()).map(String::from))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let def = ModelDef { name, fields };
            if fallback_model.is_none() {
                *fallback_model = Some(def.clone());
            }
            if let Some(uuid) = m.get("crowdanki_uuid").and_then(|v| v.as_str()) {
                models.insert(uuid.to_string(), def);
            }
        }
    }
    if let Some(children) = val.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_crowdanki_models(child, models, fallback_model);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_crowdanki_cards<F>(
    val: &serde_json::Value,
    is_root: bool,
    models: &HashMap<String, ModelDef>,
    fallback_model: Option<&ModelDef>,
    img_re: &Regex,
    occ_re: &Regex,
    cloze_re: &Regex,
    extract_media: &mut F,
    out_cards: &mut Vec<DeckCard>,
) where
    F: FnMut(&str) -> Option<String>,
{
    let subdeck = if is_root {
        None
    } else {
        val.get("name")
            .and_then(|v| v.as_str())
            .map(|n| n.rsplit("::").next().unwrap_or(n).trim().to_string())
            .filter(|s| !s.is_empty())
    };

    if let Some(notes) = val.get("notes").and_then(|v| v.as_array()) {
        for (idx, note) in notes.iter().enumerate() {
            let model = note
                .get("note_model_uuid")
                .and_then(|v| v.as_str())
                .and_then(|uuid| models.get(uuid))
                .or(fallback_model);

            let owned_fields: Vec<String> = note
                .get("fields")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .map(|fv| match fv {
                            serde_json::Value::String(s) => s.clone(),
                            other => other.to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let field_refs: Vec<&str> = owned_fields.iter().map(String::as_str).collect();

            let tags: Vec<String> = match note.get("tags") {
                Some(serde_json::Value::Array(arr)) => arr
                    .iter()
                    .filter_map(|t| t.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect(),
                Some(serde_json::Value::String(s)) => s
                    .split_whitespace()
                    .filter(|t| !t.is_empty())
                    .map(String::from)
                    .collect(),
                _ => Vec::new(),
            };

            let card_id = note
                .get("guid")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|g| format!("crowd-{g}"))
                .unwrap_or_else(|| format!("crowd-{:04}", out_cards.len() + idx + 1));

            if let Some(card) = build_card_from_anki_fields(
                card_id,
                model,
                &field_refs,
                tags,
                subdeck.clone(),
                img_re,
                occ_re,
                cloze_re,
                extract_media,
            ) {
                out_cards.push(card);
            }
        }
    }

    if let Some(children) = val.get("children").and_then(|v| v.as_array()) {
        for child in children {
            collect_crowdanki_cards(
                child,
                false,
                models,
                fallback_model,
                img_re,
                occ_re,
                cloze_re,
                extract_media,
                out_cards,
            );
        }
    }
}

fn import_crowdanki_value<F>(
    archive_root: &Path,
    root_val: &serde_json::Value,
    fallback_title: &str,
    custom_title: Option<&str>,
    extract_media: &mut F,
) -> Result<DeckImportResult, String>
where
    F: FnMut(&str, &Path) -> Option<String>,
{
    let mut models: HashMap<String, ModelDef> = HashMap::new();
    let mut fallback_model: Option<ModelDef> = None;
    collect_crowdanki_models(root_val, &mut models, &mut fallback_model);

    let derived_title = custom_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            root_val
                .get("name")
                .and_then(|v| v.as_str())
                .map(|n| n.split("::").next().unwrap_or(n).trim().to_string())
                .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("default"))
        })
        .unwrap_or_else(|| {
            let trimmed = fallback_title.trim();
            if trimmed.is_empty() {
                "Imported CrowdAnki Deck".to_string()
            } else {
                trimmed.to_string()
            }
        });

    let deck_id = slugify(&derived_title);
    let media_out_dir = decks_dir(archive_root).join(&deck_id).join("media");

    let img_re = Regex::new(IMG_SRC_REGEX).unwrap();
    let occ_re = Regex::new(
        r"(?i)image-occlusion:rect:left=([0-9.]+):top=([0-9.]+):width=([0-9.]+):height=([0-9.]+)",
    )
    .unwrap();
    let cloze_re = Regex::new(r"\{\{c\d+::([^:}]+)(?:::([^}]+))?\}\}").unwrap();

    let mut media_adapter = |orig_name: &str| -> Option<String> { extract_media(orig_name, &media_out_dir) };

    let mut parsed_cards: Vec<DeckCard> = Vec::new();
    collect_crowdanki_cards(
        root_val,
        true,
        &models,
        fallback_model.as_ref(),
        &img_re,
        &occ_re,
        &cloze_re,
        &mut media_adapter,
        &mut parsed_cards,
    );

    if parsed_cards.is_empty() {
        return Err("No readable flashcards were found inside this CrowdAnki deck JSON.".to_string());
    }

    let path = decks_dir(archive_root).join(format!("{deck_id}.deck.json"));
    let mut deck = if path.is_file() {
        let existing_raw = fs::read_to_string(&path).unwrap_or_default();
        serde_json::from_str::<FlashcardDeck>(&existing_raw).unwrap_or(FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "crowdanki".to_string(),
            ..Default::default()
        })
    } else {
        FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "crowdanki".to_string(),
            ..Default::default()
        }
    };

    let mut seen_fronts: HashSet<String> = deck
        .cards
        .iter()
        .map(|c| c.front.trim().to_lowercase())
        .collect();

    let mut imported_count = 0usize;
    for mut card in parsed_cards {
        let key = card.front.trim().to_lowercase();
        if key.is_empty() || seen_fronts.contains(&key) {
            continue;
        }
        seen_fronts.insert(key);
        if card.id.is_empty() {
            card.id = format!("crowd-{:04}", deck.cards.len() + 1);
        }
        deck.cards.push(card);
        imported_count += 1;
    }

    enrich_deck_metadata(&mut deck);
    save_deck(archive_root, &deck)?;

    Ok(DeckImportResult {
        deck_id: deck.id,
        deck_title: deck.title,
        imported_count,
        total_cards_in_deck: deck.cards.len(),
        delivery_source: None,
    })
}

/// Import a CrowdAnki `deck.json` (and optional sibling `media/` folder) into
/// `<archive_root>/decks/<slug>.deck.json`.
pub fn import_crowdanki_json_file(
    archive_root: &Path,
    source_path: &Path,
    custom_title: Option<&str>,
) -> Result<DeckImportResult, String> {
    let raw = crate::text_hygiene::read_text_smart(source_path)
        .map_err(|e| format!("Could not read {}: {e}", source_path.display()))?;
    let val = serde_json::from_str::<serde_json::Value>(&raw)
        .map_err(|e| format!("Invalid CrowdAnki JSON in {}: {e}", source_path.display()))?;
    if !is_crowdanki_json_str(&raw) {
        return Err("This JSON file is not a CrowdAnki deck export (missing __type__: \"Deck\" or note_models).".to_string());
    }

    let fallback_title = source_path
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
        .unwrap_or_else(|| "Imported CrowdAnki Deck".to_string());
    let sibling_media = source_path.parent().map(|p| p.join("media"));
    let mut copied: HashSet<String> = HashSet::new();

    let mut extract_media = |orig_name: &str, media_out_dir: &Path| -> Option<String> {
        let safe_name = sanitize_media_filename(orig_name)?;
        let rel = format!("media/{safe_name}");
        if copied.contains(&rel) {
            return Some(rel);
        }
        let media_dir = sibling_media.as_ref()?;
        let src = media_dir.join(&safe_name);
        let src = if src.is_file() {
            src
        } else {
            let alt = media_dir.join(orig_name.trim_start_matches('/'));
            if alt.is_file() { alt } else { return None; }
        };
        fs::create_dir_all(media_out_dir).ok()?;
        fs::copy(&src, media_out_dir.join(&safe_name)).ok()?;
        copied.insert(rel.clone());
        Some(rel)
    };

    import_crowdanki_value(archive_root, &val, &fallback_title, custom_title, &mut extract_media)
}

/// Import a native Anki `.apkg` / `.colpkg` archive or CrowdAnki `.zip` bundle into
/// `<archive_root>/decks/<slug>.deck.json`, extracting referenced audio/image media into
/// `<archive_root>/decks/<slug>/media/`.
pub fn import_apkg_file(
    archive_root: &Path,
    source_path: &Path,
    custom_title: Option<&str>,
) -> Result<DeckImportResult, String> {
    let zip_bytes = fs::read(source_path)
        .map_err(|e| format!("Could not read {}: {e}", source_path.display()))?;
    let directory = parse_zip_directory(&zip_bytes)?;

    let db_bytes_opt = if let Some(m) = directory.get("collection.anki21b") {
        let raw = extract_zip_entry(&zip_bytes, m)?;
        match maybe_decompress_zstd(raw) {
            Ok(decoded) => Some(decoded),
            Err(zstd_err) => {
                if let Some(alt) = directory
                    .get("collection.anki21")
                    .or_else(|| directory.get("collection.anki2"))
                {
                    Some(extract_zip_entry(&zip_bytes, alt)?)
                } else {
                    return Err(zstd_err);
                }
            }
        }
    } else if let Some(m) = directory
        .get("collection.anki21")
        .or_else(|| directory.get("collection.anki2"))
    {
        Some(extract_zip_entry(&zip_bytes, m)?)
    } else {
        None
    };

    let Some(db_bytes) = db_bytes_opt else {
        // CrowdAnki `.zip` fallback: look for `deck.json` / `*/deck.json` or any CrowdAnki `.json`.
        let mut json_candidates: Vec<&String> = directory
            .keys()
            .filter(|name| {
                let low = name.to_ascii_lowercase();
                low.ends_with(".json") && !low.starts_with("__macosx/") && !low.contains("/__macosx/")
            })
            .collect();
        json_candidates.sort_by_key(|name| {
            let low = name.to_ascii_lowercase();
            let is_deck_json = low == "deck.json" || low.ends_with("/deck.json");
            (!is_deck_json, name.matches('/').count(), name.len())
        });

        let fallback_title = source_path
            .file_stem()
            .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
            .unwrap_or_else(|| "Imported CrowdAnki Deck".to_string());

        for entry_name in json_candidates {
            let Some(meta) = directory.get(entry_name) else { continue };
            let Ok(bytes) = extract_zip_entry(&zip_bytes, meta) else { continue };
            let Ok(raw) = String::from_utf8(bytes) else { continue };
            if !is_crowdanki_json_str(&raw) {
                continue;
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else { continue };
            let prefix = entry_name
                .rsplit_once('/')
                .map(|(dir, _)| format!("{dir}/"))
                .unwrap_or_default();

            let mut extracted: HashSet<String> = HashSet::new();
            let mut extract_media = |orig_name: &str, media_out_dir: &Path| -> Option<String> {
                let safe_name = sanitize_media_filename(orig_name)?;
                let rel = format!("media/{safe_name}");
                if extracted.contains(&rel) {
                    return Some(rel);
                }
                let decoded_name = percent_decode_filename(orig_name);
                let exact_prefixed = format!("{prefix}media/{orig_name}");
                let exact_prefixed_dec = format!("{prefix}media/{decoded_name}");
                let exact_root = format!("media/{orig_name}");
                let exact_root_dec = format!("media/{decoded_name}");
                let suffix_slash = format!("/media/{orig_name}");
                let suffix_slash_dec = format!("/media/{decoded_name}");
                let zip_key = directory
                    .contains_key(&exact_prefixed)
                    .then_some(exact_prefixed.as_str())
                    .or_else(|| {
                        directory
                            .contains_key(&exact_prefixed_dec)
                            .then_some(exact_prefixed_dec.as_str())
                    })
                    .or_else(|| directory.contains_key(&exact_root).then_some(exact_root.as_str()))
                    .or_else(|| {
                        directory
                            .contains_key(&exact_root_dec)
                            .then_some(exact_root_dec.as_str())
                    })
                    .or_else(|| {
                        directory
                            .keys()
                            .find(|k| {
                                k.ends_with(&suffix_slash)
                                    || k.ends_with(&suffix_slash_dec)
                                    || *k == orig_name
                                    || *k == &decoded_name
                            })
                            .map(String::as_str)
                    })
                    .or_else(|| {
                        directory
                            .keys()
                            .find(|k| {
                                (k.starts_with("media/") || k.contains("/media/"))
                                    && sanitize_media_filename(k).as_deref() == Some(safe_name.as_str())
                            })
                            .map(String::as_str)
                    })?;
                let m_meta = directory.get(zip_key)?;
                let raw_bytes = extract_zip_entry(&zip_bytes, m_meta).ok()?;
                fs::create_dir_all(media_out_dir).ok()?;
                fs::write(media_out_dir.join(&safe_name), raw_bytes).ok()?;
                extracted.insert(rel.clone());
                Some(rel)
            };

            return import_crowdanki_value(
                archive_root,
                &val,
                &fallback_title,
                custom_title,
                &mut extract_media,
            );
        }

        return Err("This archive does not contain an Anki database (collection.anki21 / anki2) or a CrowdAnki deck.json.".to_string());
    };

    let media_map: HashMap<String, String> = directory
        .get("media")
        .and_then(|m| extract_zip_entry(&zip_bytes, m).ok())
        .map(parse_anki_media_manifest)
        .unwrap_or_default();
    let media_name_to_zip: HashMap<String, String> = media_map
        .into_iter()
        .map(|(zip_key, filename)| (filename, zip_key))
        .collect();

    let sqlite = SqliteReader::open(&db_bytes)?;
    let tables = sqlite.schema_tables();

    let mut models: HashMap<i64, ModelDef> = HashMap::new();
    let mut deck_names: HashMap<i64, String> = HashMap::new();

    // Classic `col` JSON metadata (present in `anki2` and `anki21`)
    if let Some(&col_root) = tables.get("col") {
        sqlite.scan_table(col_root, |_rowid, cols| {
            // Standard `col`: (id, crt, mod, scm, ver, dty, usn, ls, conf, models, decks, ...)
            if let Some(models_json) = cols.get(9).and_then(SqlVal::as_str) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(models_json) {
                    if let Some(obj) = val.as_object() {
                        for (id_str, mval) in obj {
                            if let Ok(mid) = id_str.parse::<i64>() {
                                let name = mval
                                    .get("name")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let fields = mval
                                    .get("flds")
                                    .and_then(|v| v.as_array())
                                    .map(|arr| {
                                        arr.iter()
                                            .filter_map(|f| {
                                                f.get("name").and_then(|s| s.as_str()).map(String::from)
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default();
                                models.insert(mid, ModelDef { name, fields });
                            }
                        }
                    }
                }
            }
            if let Some(decks_json) = cols.get(10).and_then(SqlVal::as_str) {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(decks_json) {
                    if let Some(obj) = val.as_object() {
                        for (id_str, dval) in obj {
                            if let Ok(did) = id_str.parse::<i64>() {
                                if let Some(name) = dval.get("name").and_then(|v| v.as_str()) {
                                    deck_names.insert(did, name.to_string());
                                }
                            }
                        }
                    }
                }
            }
        });
    }

    // Anki 23.10+ normalized `notetypes`, `fields`, `decks` tables fallback
    if models.is_empty() {
        if let Some(&nt_root) = tables.get("notetypes") {
            sqlite.scan_table(nt_root, |_rowid, cols| {
                if let (Some(mid), Some(name)) = (
                    cols.first().and_then(SqlVal::as_i64),
                    cols.get(1).and_then(SqlVal::as_str),
                ) {
                    models.insert(
                        mid,
                        ModelDef {
                            name: name.to_string(),
                            fields: Vec::new(),
                        },
                    );
                }
            });
        }
        if let Some(&f_root) = tables.get("fields") {
            let mut field_rows: HashMap<i64, Vec<(i64, String)>> = HashMap::new();
            sqlite.scan_table(f_root, |_rowid, cols| {
                if let (Some(ntid), Some(ord), Some(name)) = (
                    cols.first().and_then(SqlVal::as_i64),
                    cols.get(1).and_then(SqlVal::as_i64),
                    cols.get(2).and_then(SqlVal::as_str),
                ) {
                    field_rows
                        .entry(ntid)
                        .or_default()
                        .push((ord, name.to_string()));
                }
            });
            for (ntid, mut rows) in field_rows {
                rows.sort_by_key(|(ord, _)| *ord);
                if let Some(m) = models.get_mut(&ntid) {
                    m.fields = rows.into_iter().map(|(_, n)| n).collect();
                }
            }
        }
    }
    if deck_names.is_empty() {
        if let Some(&d_root) = tables.get("decks") {
            sqlite.scan_table(d_root, |_rowid, cols| {
                if let (Some(did), Some(name)) = (
                    cols.first().and_then(SqlVal::as_i64),
                    cols.get(1).and_then(SqlVal::as_str),
                ) {
                    deck_names.insert(did, name.to_string());
                }
            });
        }
    }

    // Map `nid -> did` from `cards` table so we recover subdeck names
    let mut note_to_deck: HashMap<i64, String> = HashMap::new();
    if let Some(&cards_root) = tables.get("cards") {
        sqlite.scan_table(cards_root, |_rowid, cols| {
            // cards: (id, nid, did, ord, ...)
            if let (Some(nid), Some(did)) = (
                cols.get(1).and_then(SqlVal::as_i64),
                cols.get(2).and_then(SqlVal::as_i64),
            ) {
                if let Some(dname) = deck_names.get(&did) {
                    note_to_deck.entry(nid).or_insert_with(|| dname.clone());
                }
            }
        });
    }

    let derived_title = custom_title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| {
            deck_names
                .values()
                .filter(|n| !n.eq_ignore_ascii_case("default"))
                .min_by_key(|n| n.matches("::").count())
                .map(|n| n.split("::").next().unwrap_or(n).trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            source_path
                .file_stem()
                .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
                .unwrap_or_else(|| "Imported Anki Deck".to_string())
        });

    let deck_id = slugify(&derived_title);
    let media_out_dir = decks_dir(archive_root).join(&deck_id).join("media");

    let Some(&notes_root) = tables.get("notes") else {
        return Err("No `notes` table found inside this Anki package.".to_string());
    };

    let img_re = Regex::new(IMG_SRC_REGEX).unwrap();
    let occ_re = Regex::new(
        r"(?i)image-occlusion:rect:left=([0-9.]+):top=([0-9.]+):width=([0-9.]+):height=([0-9.]+)",
    )
    .unwrap();
    let cloze_re = Regex::new(r"\{\{c\d+::([^:}]+)(?:::([^}]+))?\}\}").unwrap();

    let mut extracted_media_cache: HashSet<String> = HashSet::new();
    let mut extract_media = |orig_name: &str| -> Option<String> {
        let zip_key = media_name_to_zip.get(orig_name)?;
        let meta = directory.get(zip_key)?;
        let safe_name = sanitize_media_filename(orig_name)?;
        let rel = format!("media/{safe_name}");
        if extracted_media_cache.contains(&rel) {
            return Some(rel);
        }
        let raw_bytes = extract_zip_entry(&zip_bytes, meta).ok()?;
        let final_bytes = maybe_decompress_zstd(raw_bytes).ok()?;
        fs::create_dir_all(&media_out_dir).ok()?;
        fs::write(media_out_dir.join(&safe_name), final_bytes).ok()?;
        extracted_media_cache.insert(rel.clone());
        Some(rel)
    };

    let mut parsed_cards: Vec<DeckCard> = Vec::new();
    sqlite.scan_table(notes_root, |rowid, cols| {
        // notes: (id, guid, mid, mod, usn, tags, flds, sfld, ...)
        let nid = cols.first().and_then(SqlVal::as_i64).unwrap_or(rowid);
        let mid = cols.get(2).and_then(SqlVal::as_i64).unwrap_or(0);
        let tags_raw = cols.get(5).and_then(SqlVal::as_str).unwrap_or("");
        let flds_raw = cols.get(6).and_then(SqlVal::as_str).unwrap_or("");
        let field_vals: Vec<&str> = flds_raw.split('\x1f').collect();
        let model = models.get(&mid);
        let tags: Vec<String> = tags_raw
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(String::from)
            .collect();
        let subdeck = note_to_deck.get(&nid).and_then(|full| {
            full.rsplit_once("::")
                .map(|(_, leaf)| leaf.trim().to_string())
                .filter(|s| !s.is_empty())
        });

        if let Some(card) = build_card_from_anki_fields(
            format!("apkg-{nid}"),
            model,
            &field_vals,
            tags,
            subdeck,
            &img_re,
            &occ_re,
            &cloze_re,
            &mut extract_media,
        ) {
            parsed_cards.push(card);
        }
    });

    if parsed_cards.is_empty() {
        return Err("No readable flashcards were found inside this .apkg archive.".to_string());
    }

    let path = decks_dir(archive_root).join(format!("{deck_id}.deck.json"));
    let mut deck = if path.is_file() {
        let existing_raw = fs::read_to_string(&path).unwrap_or_default();
        serde_json::from_str::<FlashcardDeck>(&existing_raw).unwrap_or(FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "anki-apkg".to_string(),
            ..Default::default()
        })
    } else {
        FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "anki-apkg".to_string(),
            ..Default::default()
        }
    };

    let mut seen_fronts: HashSet<String> = deck
        .cards
        .iter()
        .map(|c| c.front.trim().to_lowercase())
        .collect();

    let mut imported_count = 0usize;
    for mut card in parsed_cards {
        let key = card.front.trim().to_lowercase();
        if key.is_empty() || seen_fronts.contains(&key) {
            continue;
        }
        seen_fronts.insert(key);
        if card.id.is_empty() {
            card.id = format!("apkg-{:04}", deck.cards.len() + 1);
        }
        deck.cards.push(card);
        imported_count += 1;
    }

    enrich_deck_metadata(&mut deck);
    save_deck(archive_root, &deck)?;

    Ok(DeckImportResult {
        deck_id: deck.id,
        deck_title: deck.title,
        imported_count,
        total_cards_in_deck: deck.cards.len(),
        delivery_source: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    fn build_deflate_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();

        for (name, data) in entries {
            let name_bytes = name.as_bytes();
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).unwrap();
            let comp = enc.finish().unwrap();
            let lfh_off = out.len() as u32;

            // Local file header
            out.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
            out.extend_from_slice(&20u16.to_le_bytes()); // version
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&8u16.to_le_bytes()); // DEFLATE
            out.extend_from_slice(&0u32.to_le_bytes()); // time/date
            out.extend_from_slice(&0u32.to_le_bytes()); // crc (unused by reader)
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra len
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(&comp);

            // Central directory header
            central.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
            central.extend_from_slice(&20u16.to_le_bytes()); // ver made
            central.extend_from_slice(&20u16.to_le_bytes()); // ver needed
            central.extend_from_slice(&0u16.to_le_bytes()); // flags
            central.extend_from_slice(&8u16.to_le_bytes()); // method
            central.extend_from_slice(&0u32.to_le_bytes()); // time/date
            central.extend_from_slice(&0u32.to_le_bytes()); // crc
            central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes()); // extra
            central.extend_from_slice(&0u16.to_le_bytes()); // comment
            central.extend_from_slice(&0u16.to_le_bytes()); // disk
            central.extend_from_slice(&0u16.to_le_bytes()); // int attrs
            central.extend_from_slice(&0u32.to_le_bytes()); // ext attrs
            central.extend_from_slice(&lfh_off.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }

        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);

        // End of central directory
        out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        out.extend_from_slice(&0u16.to_le_bytes()); // disk
        out.extend_from_slice(&0u16.to_le_bytes()); // cd disk
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment len
        out
    }

    #[test]
    fn imports_native_apkg_with_rich_fields_cloze_occlusion_and_media() {
        let sqlite_bin = Path::new("/usr/bin/sqlite3");
        if !sqlite_bin.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_apkg_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let db_path = dir.join("collection.anki21");
        let models = serde_json::json!({
            "100": {
                "name": "German Vocab",
                "type": 0,
                "flds": [
                    {"name": "Word"},
                    {"name": "Meaning"},
                    {"name": "Sentence"},
                    {"name": "Audio"}
                ]
            },
            "200": {
                "name": "Cloze",
                "type": 1,
                "flds": [{"name": "Text"}, {"name": "Extra"}]
            },
            "300": {
                "name": "Image Occlusion",
                "type": 1,
                "flds": [{"name": "Image"}, {"name": "Header"}, {"name": "Answer"}]
            }
        });
        let decks = serde_json::json!({
            "10": {"name": "German A1::Bakery"}
        });

        let sql = format!(
            "CREATE TABLE col (id INTEGER PRIMARY KEY, crt INTEGER, mod INTEGER, scm INTEGER, ver INTEGER, dty INTEGER, usn INTEGER, ls INTEGER, conf TEXT, models TEXT, decks TEXT);\n\
             CREATE TABLE notes (id INTEGER PRIMARY KEY, guid TEXT, mid INTEGER, mod INTEGER, usn INTEGER, tags TEXT, flds TEXT, sfld TEXT);\n\
             CREATE TABLE cards (id INTEGER PRIMARY KEY, nid INTEGER, did INTEGER, ord INTEGER);\n\
             INSERT INTO col VALUES (1,0,0,0,11,0,0,0,'{{}}','{models_esc}','{decks_esc}');\n\
             INSERT INTO notes VALUES (1,'g1',100,0,0,'bakery','das Brötchen' || char(31) || 'bread roll' || char(31) || 'Ich möchte ein Brötchen, bitte.' || char(31) || '[sound:greet.mp3]','das Brötchen');\n\
             INSERT INTO notes VALUES (2,'g2',200,0,0,'grammar','Ich möchte ein {{{{c1::Brötchen::roll}}}}, bitte.' || char(31) || 'Polite bakery request','Brötchen');\n\
             INSERT INTO notes VALUES (3,'g3',300,0,0,'anatomy','<img src=\"diagram.png\"> {{{{c1::image-occlusion:rect:left=0.1:top=0.2:width=0.3:height=0.25}}}}' || char(31) || 'Point to the part' || char(31) || 'Frontal lobe','diagram');\n\
             INSERT INTO cards VALUES (1001,1,10,0);\n\
             INSERT INTO cards VALUES (1002,2,10,0);\n\
             INSERT INTO cards VALUES (1003,3,10,0);\n",
            models_esc = models.to_string().replace('\'', "''"),
            decks_esc = decks.to_string().replace('\'', "''"),
        );

        let status = Command::new(sqlite_bin)
            .arg(&db_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .and_then(|mut c| {
                c.stdin.as_mut().unwrap().write_all(sql.as_bytes())?;
                c.wait()
            })
            .unwrap();
        assert!(status.success(), "sqlite3 fixture build failed");

        let db_bytes = fs::read(&db_path).unwrap();
        let media_json = serde_json::json!({ "0": "greet.mp3", "1": "diagram.png" }).to_string();
        let apkg_bytes = build_deflate_zip(&[
            ("collection.anki21", &db_bytes),
            ("media", media_json.as_bytes()),
            ("0", b"FAKE_MP3_AUDIO"),
            ("1", b"FAKE_PNG_IMAGE"),
        ]);
        let apkg_path = dir.join("german_a1_bakery.apkg");
        fs::write(&apkg_path, apkg_bytes).unwrap();

        let archive = dir.join("archive");
        let res = import_apkg_file(&archive, &apkg_path, None).unwrap();
        assert_eq!(res.deck_title, "German A1");
        assert_eq!(res.imported_count, 3);

        let loaded = crate::decks::list_decks(&archive).unwrap();
        assert_eq!(loaded.len(), 1);
        let deck = &loaded[0];
        assert_eq!(deck.udc_code.as_deref(), Some("811.112.2"));
        assert_eq!(deck.language_iso.as_deref(), Some("de"));
        assert_eq!(deck.level.as_deref(), Some("A1"));

        let vocab = deck.cards.iter().find(|c| c.word.as_deref() == Some("das Brötchen")).unwrap();
        assert_eq!(vocab.category.as_deref(), Some("das"));
        assert_eq!(vocab.subdeck.as_deref(), Some("Bakery"));
        assert_eq!(vocab.sentence.as_deref(), Some("Ich möchte ein Brötchen, bitte."));
        assert_eq!(vocab.audio_file.as_deref(), Some("media/greet.mp3"));
        assert!(
            crate::decks::resolve_deck_media_path(&archive, &deck.id, "media/greet.mp3")
                .unwrap()
                .is_file()
        );

        let cloze = deck.cards.iter().find(|c| c.cloze_text.is_some()).unwrap();
        assert_eq!(cloze.back, "Brötchen");
        assert!(cloze.front.contains("[roll]"));

        let occ = deck.cards.iter().find(|c| !c.occlusion_rects.is_empty()).unwrap();
        assert_eq!(occ.image_file.as_deref(), Some("media/diagram.png"));
        assert_eq!(occ.occlusion_rects.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_crowdanki_json_and_crowdanki_zip_with_subdecks_and_media() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_crowdanki_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("media")).unwrap();
        fs::write(dir.join("media").join("de_flag.svg"), b"<svg/>").unwrap();

        let crowd_json = serde_json::json!({
            "__type__": "Deck",
            "crowdanki_uuid": "root-uuid",
            "name": "World Geography Open",
            "note_models": [
                {
                    "crowdanki_uuid": "model-basic",
                    "name": "Country Card",
                    "flds": [
                        { "name": "Country" },
                        { "name": "Capital" },
                        { "name": "Flag" }
                    ]
                },
                {
                    "crowdanki_uuid": "model-cloze",
                    "name": "Cloze",
                    "flds": [
                        { "name": "Text" },
                        { "name": "Extra" }
                    ]
                }
            ],
            "notes": [
                {
                    "guid": "geo-1",
                    "note_model_uuid": "model-basic",
                    "fields": ["Germany", "Berlin", "<img src=\"de_flag.svg\">"],
                    "tags": ["europe", "capitals"]
                }
            ],
            "children": [
                {
                    "__type__": "Deck",
                    "name": "World Geography Open::Rivers",
                    "notes": [
                        {
                            "guid": "geo-2",
                            "note_model_uuid": "model-cloze",
                            "fields": ["The capital on the {{c1::Spree}} river is Berlin.", "Central Europe"],
                            "tags": ["rivers"]
                        }
                    ]
                }
            ]
        });

        let json_str = serde_json::to_string_pretty(&crowd_json).unwrap();
        let json_path = dir.join("deck.json");
        fs::write(&json_path, &json_str).unwrap();

        // 1. Direct CrowdAnki deck.json + sibling media/
        let archive_json = dir.join("archive_json");
        let res_json = crate::decks::import_deck_any_file_with_udc(
            &archive_json,
            &json_path,
            None,
            Some("911"),
        )
        .unwrap();
        assert_eq!(res_json.deck_title, "World Geography Open");
        assert_eq!(res_json.imported_count, 2);

        let decks_j = crate::decks::list_decks(&archive_json).unwrap();
        assert_eq!(decks_j.len(), 1);
        let d_j = &decks_j[0];
        assert_eq!(d_j.udc_code.as_deref(), Some("911"));
        assert_eq!(d_j.source, "crowdanki");
        let de = d_j.cards.iter().find(|c| c.front == "Germany").unwrap();
        assert_eq!(de.back, "Berlin");
        assert_eq!(de.image_file.as_deref(), Some("media/de_flag.svg"));
        assert!(
            crate::decks::resolve_deck_media_path(&archive_json, &d_j.id, "media/de_flag.svg")
                .unwrap()
                .is_file()
        );
        let river = d_j.cards.iter().find(|c| c.subdeck.as_deref() == Some("Rivers")).unwrap();
        assert_eq!(river.back, "Spree");
        assert!(river.cloze_text.is_some());

        // 2. Deflated CrowdAnki `.zip` archive with nested root folder & media/
        let zip_bytes = build_deflate_zip(&[
            ("World_Geo/deck.json", json_str.as_bytes()),
            ("World_Geo/media/de_flag.svg", b"<svg/>"),
        ]);
        let zip_path = dir.join("world_geo_crowdanki.zip");
        fs::write(&zip_path, zip_bytes).unwrap();

        let archive_zip = dir.join("archive_zip");
        let res_zip = crate::decks::import_deck_any_file(&archive_zip, &zip_path, None).unwrap();
        assert_eq!(res_zip.deck_title, "World Geography Open");
        assert_eq!(res_zip.imported_count, 2);
        let decks_z = crate::decks::list_decks(&archive_zip).unwrap();
        assert!(
            crate::decks::resolve_deck_media_path(&archive_zip, &decks_z[0].id, "media/de_flag.svg")
                .unwrap()
                .is_file()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collects_crowdanki_media_refs_and_roundtrips_packed_crowdanki_zip() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_crowdanki_pack_test_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let crowd_json = serde_json::json!({
            "__type__": "Deck",
            "name": "Media Pack Test",
            "media_files": ["extra_chart.png", "https://example.com/skip.png"],
            "note_models": [
                {
                    "crowdanki_uuid": "m1",
                    "name": "Basic Media",
                    "flds": [{ "name": "Front" }, { "name": "Back" }]
                }
            ],
            "notes": [
                {
                    "guid": "n1",
                    "note_model_uuid": "m1",
                    "fields": [
                        "Germany <img src=\"flag of de.svg\"> <img src='https://cdn.example/ignore.png'>",
                        "Berlin [sound:berlin.mp3]"
                    ],
                    "tags": ["geo"]
                }
            ],
            "children": [
                {
                    "__type__": "Deck",
                    "name": "Media Pack Test::Encoded",
                    "notes": [
                        {
                            "guid": "n2",
                            "note_model_uuid": "m1",
                            "fields": ["Austria <img src=\"flag%20at.svg\">", "Vienna"],
                            "tags": []
                        }
                    ]
                }
            ]
        });
        let json_bytes = serde_json::to_vec_pretty(&crowd_json).unwrap();
        let refs = collect_crowdanki_media_refs(std::str::from_utf8(&json_bytes).unwrap());
        assert!(refs.contains(&"flag of de.svg".to_string()));
        assert!(refs.contains(&"berlin.mp3".to_string()));
        assert!(refs.contains(&"flag%20at.svg".to_string()));
        assert!(refs.contains(&"extra_chart.png".to_string()));
        assert!(!refs.iter().any(|r| r.starts_with("http")));

        let packed = pack_crowdanki_zip(
            &json_bytes,
            &[
                ("flag of de.svg".to_string(), b"<svg id='de'/>".to_vec()),
                ("berlin.mp3".to_string(), b"MP3_BERLIN".to_vec()),
                ("flag at.svg".to_string(), b"<svg id='at'/>".to_vec()),
                ("extra_chart.png".to_string(), b"PNG_CHART".to_vec()),
            ],
        );
        let zip_path = dir.join("packed.zip");
        fs::write(&zip_path, &packed).unwrap();

        let archive = dir.join("archive");
        let res = crate::decks::import_deck_any_file(&archive, &zip_path, None).unwrap();
        assert_eq!(res.deck_title, "Media Pack Test");
        assert_eq!(res.imported_count, 2);

        let decks = crate::decks::list_decks(&archive).unwrap();
        let deck = &decks[0];
        let de = deck.cards.iter().find(|c| c.front.contains("Germany")).unwrap();
        let at = deck.cards.iter().find(|c| c.front.contains("Austria")).unwrap();
        assert_eq!(de.audio_file.as_deref(), Some("media/berlin.mp3"));
        assert!(de.image_file.is_some());
        assert!(at.image_file.is_some());
        assert!(
            crate::decks::resolve_deck_media_path(&archive, &deck.id, "media/berlin.mp3")
                .unwrap()
                .is_file()
        );
        assert!(
            crate::decks::resolve_deck_media_path(&archive, &deck.id, de.image_file.as_deref().unwrap())
                .unwrap()
                .is_file()
        );
        assert!(
            crate::decks::resolve_deck_media_path(&archive, &deck.id, at.image_file.as_deref().unwrap())
                .unwrap()
                .is_file()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn imports_classic_image_occlusion_enhanced_question_and_answer_masks() {
        let model = ModelDef {
            name: "Image Occlusion Enhanced".to_string(),
            fields: vec![
                "ID".to_string(),
                "Header".to_string(),
                "Image".to_string(),
                "Footer".to_string(),
                "Remarks".to_string(),
                "Question Mask".to_string(),
                "Answer Mask".to_string(),
            ],
        };
        let img_re = Regex::new(r#"(?i)<img[^>]+src=["']([^"']+)["']"#).unwrap();
        let occ_re = Regex::new(r"(?i)image-occlusion:rect:left=([0-9.]+):top=([0-9.]+):width=([0-9.]+):height=([0-9.]+)").unwrap();
        let cloze_re = Regex::new(r"\{\{c\d+::([^:}]+)(?:::([^}]+))?\}\}").unwrap();
        let vals = [
            "io-1",
            "Identify the highlighted bone",
            r#"<img src="skeleton.svg">"#,
            "",
            "Femur",
            r#"<img src="qmask.svg">"#,
            r#"<img src="amask.svg">"#,
        ];
        let card = build_card_from_anki_fields(
            "c-io".to_string(),
            Some(&model),
            &vals,
            vec!["anatomy".to_string()],
            Some("Skeleton".to_string()),
            &img_re,
            &occ_re,
            &cloze_re,
            &mut |name| Some(format!("media/{name}")),
        )
        .expect("should parse classic IO Enhanced note");
        assert_eq!(card.image_file.as_deref(), Some("media/skeleton.svg"));
        assert_eq!(card.question_mask_file.as_deref(), Some("media/qmask.svg"));
        assert_eq!(card.answer_mask_file.as_deref(), Some("media/amask.svg"));

        let deck = FlashcardDeck {
            schema_version: 1,
            id: "anat".into(),
            title: "Anatomy".into(),
            source: "anki-apkg".into(),
            udc_code: Some("611".into()),
            language_iso: None,
            level: None,
            license: None,
            cards: vec![card],
        };
        let step = crate::expedition::synthesize_step_for_card(&deck, &deck.cards[0], &[], 1.0, false, 0);
        assert_eq!(step.kind, "card.occlusion");
        assert_eq!(step.question_mask_path.as_deref(), Some("media/qmask.svg"));
        assert_eq!(step.answer_mask_path.as_deref(), Some("media/amask.svg"));
    }

    #[test]
    fn separates_html_table_glosses_into_notes_without_concatenation() {
        let model = ModelDef {
            name: "Tatoeba".into(),
            fields: vec!["Front".into(), "Back".into()],
        };
        let img_re = Regex::new(IMG_SRC_REGEX).unwrap();
        let occ_re = Regex::new(r"(?i)image-occlusion:rect:([^\s<]+)").unwrap();
        let cloze_re = Regex::new(r"\{\{c\d+::([^}]+)\}\}").unwrap();
        let vals = [
            "Das ist ein Test.",
            "<div>This is a test.</div><table><tr><td>test noun examination</td></tr></table>",
        ];
        let card = build_card_from_anki_fields(
            "c1".into(),
            Some(&model),
            &vals,
            Vec::new(),
            None,
            &img_re,
            &occ_re,
            &cloze_re,
            &mut |_| None,
        )
        .expect("should parse card");
        assert_eq!(card.back, "This is a test.");
        assert!(
            card.notes.contains("test noun examination"),
            "Expected gloss moved into notes, got {:?}",
            card.notes
        );
    }
}
