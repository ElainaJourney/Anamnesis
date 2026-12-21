//! `text_hygiene.rs` — Lossless UTF-8 / Windows-1252 / MacRoman decoding, HTML entity unescaping,
//! NFD->NFC combining-mark composition, PDF spacing-diaeresis repair, and unambiguous `U+FFFD`
//! German word recovery.
//!
//! Ensures words like `hören`, `Brötchen`, `für`, `groß`, `español`, and `café` stay intact across
//! archived `.vtt`, `.md`, `.pdf`, `.json`, and Anki deck files, search indexes, and TTS playback.

use std::path::Path;

/// Map a single Windows-1252 byte to its Unicode scalar value.
fn cp1252_byte_to_char(b: u8) -> char {
    match b {
        0x80 => '\u{20AC}', // €
        0x82 => '\u{201A}', // ‚
        0x83 => '\u{0192}', // ƒ
        0x84 => '\u{201E}', // „
        0x85 => '\u{2026}', // …
        0x86 => '\u{2020}', // †
        0x87 => '\u{2021}', // ‡
        0x88 => '\u{02C6}', // ˆ
        0x89 => '\u{2030}', // ‰
        0x8A => '\u{0160}', // Š
        0x8B => '\u{2039}', // ‹
        0x8C => '\u{0152}', // Œ
        0x8E => '\u{017D}', // Ž
        0x91 => '\u{2018}', // ‘
        0x92 => '\u{2019}', // ’
        0x93 => '\u{201C}', // “
        0x94 => '\u{201D}', // ”
        0x95 => '\u{2022}', // •
        0x96 => '\u{2013}', // –
        0x97 => '\u{2014}', // —
        0x98 => '\u{02DC}', // ˜
        0x99 => '\u{2122}', // ™
        0x9A => '\u{0161}', // š
        0x9B => '\u{203A}', // ›
        0x9C => '\u{0153}', // œ
        0x9E => '\u{017E}', // ž
        0x9F => '\u{0178}', // Ÿ
        other => char::from(other),
    }
}

/// Reverse-map a Unicode character back to its Windows-1252 byte for mojibake recovery.
fn char_to_cp1252_byte(c: char) -> Option<u8> {
    let code = c as u32;
    if code <= 0x7F || (0xA0..=0xFF).contains(&code) {
        return Some(code as u8);
    }
    match c {
        '\u{20AC}' => Some(0x80),
        '\u{201A}' => Some(0x82),
        '\u{0192}' => Some(0x83),
        '\u{201E}' => Some(0x84),
        '\u{2026}' => Some(0x85),
        '\u{2020}' => Some(0x86),
        '\u{2021}' => Some(0x87),
        '\u{02C6}' => Some(0x88),
        '\u{2030}' => Some(0x89),
        '\u{0160}' => Some(0x8A),
        '\u{2039}' => Some(0x8B),
        '\u{0152}' => Some(0x8C),
        '\u{017D}' => Some(0x8E),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201C}' => Some(0x93),
        '\u{201D}' => Some(0x94),
        '\u{2022}' => Some(0x95),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        '\u{02DC}' => Some(0x98),
        '\u{2122}' => Some(0x99),
        '\u{0161}' => Some(0x9A),
        '\u{203A}' => Some(0x9B),
        '\u{0153}' => Some(0x9C),
        '\u{017E}' => Some(0x9E),
        '\u{0178}' => Some(0x9F),
        _ => None,
    }
}

/// Decode raw file bytes as UTF-8 (stripping BOM), UTF-16 LE/BE (with BOM), or Windows-1252.
pub fn decode_bytes_utf8_or_windows1252(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if let Ok(s) = std::str::from_utf8(rest) {
            return s.to_string();
        }
        return rest.iter().map(|&b| cp1252_byte_to_char(b)).collect();
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    bytes.iter().map(|&b| cp1252_byte_to_char(b)).collect()
}

/// Read raw text from disk using UTF-8 / UTF-16 / Windows-1252 decoding WITHOUT HTML unescaping.
/// Safe for JSON files before `serde_json::from_str`.
pub fn read_raw_utf8_or_windows1252(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Ok(decode_bytes_utf8_or_windows1252(&bytes))
}

/// Read a text file from disk and run full encoding hygiene (HTML entities, mojibake, NFC, `U+FFFD`).
pub fn read_text_smart(path: &Path) -> Result<String, String> {
    read_raw_utf8_or_windows1252(path).map(|s| sanitize_text_encoding(&s))
}

fn decode_named_html_entity(name: &str) -> Option<&'static str> {
    match name {
        "nbsp" => Some(" "),
        "amp" => Some("&"),
        "lt" => Some("<"),
        "gt" => Some(">"),
        "quot" => Some("\""),
        "apos" => Some("'"),
        "auml" => Some("ä"),
        "Auml" => Some("Ä"),
        "ouml" => Some("ö"),
        "Ouml" => Some("Ö"),
        "uuml" => Some("ü"),
        "Uuml" => Some("Ü"),
        "szlig" => Some("ß"),
        "eacute" => Some("é"),
        "Eacute" => Some("É"),
        "egrave" => Some("è"),
        "ecirc" => Some("ê"),
        "aacute" => Some("á"),
        "iacute" => Some("í"),
        "oacute" => Some("ó"),
        "uacute" => Some("ú"),
        "ntilde" => Some("ñ"),
        "Ntilde" => Some("Ñ"),
        "ccedil" => Some("ç"),
        "Ccedil" => Some("Ç"),
        "rsquo" => Some("’"),
        "lsquo" => Some("‘"),
        "ldquo" => Some("“"),
        "rdquo" => Some("”"),
        "ndash" => Some("–"),
        "mdash" => Some("—"),
        "hellip" => Some("…"),
        _ => None,
    }
}

/// Decode decimal (`&#246;`), hex (`&#xf6;`), and common named (`&ouml;`, `&amp;`) HTML entities.
pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';') {
            if semi > 0 && semi <= 10 {
                let entity = &after_amp[..semi];
                if let Some(num) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    if let Ok(code) = u32::from_str_radix(num, 16) {
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                            rest = &after_amp[semi + 1..];
                            continue;
                        }
                    }
                } else if let Some(num) = entity.strip_prefix('#') {
                    if let Ok(code) = num.parse::<u32>() {
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                            rest = &after_amp[semi + 1..];
                            continue;
                        }
                    }
                } else if let Some(rep) = decode_named_html_entity(entity) {
                    out.push_str(rep);
                    rest = &after_amp[semi + 1..];
                    continue;
                }
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn repair_cp1252_mojibake_token(token: &str) -> String {
    let mut cur = token.to_string();
    for _ in 0..2 {
        if !(cur.contains('Ã') || cur.contains('Â') || cur.contains("â€")) {
            break;
        }
        let mut bytes = Vec::with_capacity(cur.len());
        let mut ok = true;
        for ch in cur.chars() {
            if let Some(b) = char_to_cp1252_byte(ch) {
                bytes.push(b);
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            break;
        }
        if let Ok(decoded) = std::str::from_utf8(&bytes) {
            if decoded.chars().count() < cur.chars().count() {
                cur = decoded.to_string();
                continue;
            }
        }
        break;
    }
    cur
}

fn repair_mojibake(input: &str) -> String {
    let mut s = input
        .replace("√¤", "ä")
        .replace("√¶", "ö")
        .replace("√º", "ü")
        .replace("√Ÿ", "ß")
        .replace("√„", "Ä")
        .replace("√–", "Ö")
        .replace("√œ", "Ü");

    if !(s.contains('Ã') || s.contains('Â') || s.contains("â€")) {
        return s;
    }
    s = s.replace("Â ", " ");

    let mut out = String::with_capacity(s.len());
    let mut i = 0usize;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        let ch = s[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            let start = i;
            while i < bytes.len() {
                let c = s[i..].chars().next().unwrap();
                if c.is_whitespace() {
                    break;
                }
                i += c.len_utf8();
            }
            let tok = &s[start..i];
            if tok.contains('Ã') || tok.contains('Â') || tok.contains("â€") {
                out.push_str(&repair_cp1252_mojibake_token(tok));
            } else {
                out.push_str(tok);
            }
        }
    }
    out
}

fn compose_diacritic(base: char, mark: char) -> Option<char> {
    match (base, mark) {
        ('a', '\u{0308}') => Some('ä'),
        ('o', '\u{0308}') => Some('ö'),
        ('u', '\u{0308}') => Some('ü'),
        ('A', '\u{0308}') => Some('Ä'),
        ('O', '\u{0308}') => Some('Ö'),
        ('U', '\u{0308}') => Some('Ü'),
        ('e', '\u{0308}') => Some('ë'),
        ('i', '\u{0308}') => Some('ï'),
        ('a', '\u{0301}') => Some('á'),
        ('e', '\u{0301}') => Some('é'),
        ('i', '\u{0301}') => Some('í'),
        ('o', '\u{0301}') => Some('ó'),
        ('u', '\u{0301}') => Some('ú'),
        ('A', '\u{0301}') => Some('Á'),
        ('E', '\u{0301}') => Some('É'),
        ('I', '\u{0301}') => Some('Í'),
        ('O', '\u{0301}') => Some('Ó'),
        ('U', '\u{0301}') => Some('Ú'),
        ('a', '\u{0300}') => Some('à'),
        ('e', '\u{0300}') => Some('è'),
        ('i', '\u{0300}') => Some('ì'),
        ('o', '\u{0300}') => Some('ò'),
        ('u', '\u{0300}') => Some('ù'),
        ('a', '\u{0302}') => Some('â'),
        ('e', '\u{0302}') => Some('ê'),
        ('i', '\u{0302}') => Some('î'),
        ('o', '\u{0302}') => Some('ô'),
        ('u', '\u{0302}') => Some('û'),
        ('n', '\u{0303}') => Some('ñ'),
        ('N', '\u{0303}') => Some('Ñ'),
        ('a', '\u{0303}') => Some('ã'),
        ('o', '\u{0303}') => Some('õ'),
        ('c', '\u{0327}') => Some('ç'),
        ('C', '\u{0327}') => Some('Ç'),
        _ => None,
    }
}

fn normalize_nfc_and_pdf_diaeresis(input: &str) -> String {
    let has_combining = input.chars().any(|c| {
        matches!(
            c,
            '\u{0300}' | '\u{0301}' | '\u{0302}' | '\u{0303}' | '\u{0308}' | '\u{0327}' | '\u{00A8}'
        )
    });
    if !has_combining {
        return input.to_string();
    }

    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        // PDF Type1 spacing diaeresis before vowel: `h¨oren` -> `hören`
        if ch == '\u{00A8}' && i + 1 < chars.len() {
            if let Some(composed) = compose_diacritic(chars[i + 1], '\u{0308}') {
                out.push(composed);
                i += 2;
                continue;
            }
        }
        // Combining mark after vowel (NFD -> NFC) or PDF spacing diaeresis after vowel (`ho¨ren` -> `hören`).
        if i + 1 < chars.len() {
            let next = chars[i + 1];
            let mark = if next == '\u{00A8}' {
                Some('\u{0308}')
            } else if matches!(
                next,
                '\u{0300}' | '\u{0301}' | '\u{0302}' | '\u{0303}' | '\u{0308}' | '\u{0327}'
            ) {
                Some(next)
            } else {
                None
            };
            if let Some(m) = mark {
                if let Some(composed) = compose_diacritic(ch, m) {
                    out.push(composed);
                    i += 2;
                    continue;
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn recover_unambiguous_fffd_word(word_low: &str) -> Option<&'static str> {
    match word_low {
        "h\u{fffd}ren" => Some("hören"),
        "h\u{fffd}rst" => Some("hörst"),
        "h\u{fffd}rt" => Some("hört"),
        "geh\u{fffd}rt" => Some("gehört"),
        "zuh\u{fffd}ren" => Some("zuhören"),
        "k\u{fffd}nnen" => Some("können"),
        "k\u{fffd}nnte" => Some("könnte"),
        "m\u{fffd}ssen" => Some("müssen"),
        "m\u{fffd}chte" => Some("möchte"),
        "m\u{fffd}chten" => Some("möchten"),
        "f\u{fffd}r" => Some("für"),
        "\u{fffd}ber" => Some("über"),
        "br\u{fffd}tchen" => Some("brötchen"),
        "sch\u{fffd}n" => Some("schön"),
        "nat\u{fffd}rlich" => Some("natürlich"),
        "gro\u{fffd}" => Some("groß"),
        "gro\u{fffd}e" => Some("große"),
        "hei\u{fffd}t" => Some("heißt"),
        "hei\u{fffd}en" => Some("heißen"),
        "wei\u{fffd}" => Some("weiß"),
        "stra\u{fffd}e" => Some("straße"),
        "\u{fffd}bung" => Some("übung"),
        "w\u{fffd}rter" => Some("wörter"),
        "b\u{fffd}cher" => Some("bücher"),
        "s\u{fffd}tze" => Some("sätze"),
        "tsch\u{fffd}ss" => Some("tschüss"),
        "zur\u{fffd}ck" => Some("zurück"),
        "f\u{fffd}nf" => Some("fünf"),
        "zw\u{fffd}lf" => Some("zwölf"),
        "erkl\u{fffd}rung" => Some("erklärung"),
        "anf\u{fffd}nger" => Some("anfänger"),
        "l\u{fffd}sung" => Some("lösung"),
        _ => None,
    }
}

fn match_case_like(src: &str, replacement: &str) -> String {
    let mut s_chars = src.chars();
    let first_upper = s_chars.next().is_some_and(|c| c.is_uppercase());
    if first_upper {
        let mut r_chars = replacement.chars();
        if let Some(first) = r_chars.next() {
            let mut out = first.to_uppercase().to_string();
            out.push_str(r_chars.as_str());
            return out;
        }
    }
    replacement.to_string()
}

fn repair_fffd_german_words(input: &str) -> String {
    if !input.contains('\u{fffd}') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut i = 0usize;
    let bytes = input.as_bytes();
    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap();
        if ch.is_alphanumeric() || ch == '\u{fffd}' {
            let start = i;
            while i < bytes.len() {
                let c = input[i..].chars().next().unwrap();
                if !(c.is_alphanumeric() || c == '\u{fffd}') {
                    break;
                }
                i += c.len_utf8();
            }
            let tok = &input[start..i];
            if tok.contains('\u{fffd}') {
                let low = tok.to_lowercase();
                if let Some(fixed) = recover_unambiguous_fffd_word(&low) {
                    out.push_str(&match_case_like(tok, fixed));
                    continue;
                }
            }
            out.push_str(tok);
        } else {
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Full text encoding repair pipeline:
/// HTML entities -> Windows-1252/MacRoman UTF-8 mojibake -> NFC/PDF diaeresis -> unambiguous `U+FFFD`.
pub fn sanitize_text_encoding(input: &str) -> String {
    if input.is_ascii() && !input.contains('&') {
        return input.to_string();
    }
    let s1 = decode_html_entities(input);
    let s2 = repair_mojibake(&s1);
    let s3 = normalize_nfc_and_pdf_diaeresis(&s2);
    repair_fffd_german_words(&s3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_horen_mojibake_entities_nfd_pdf_diaeresis_and_fffd() {
        assert_eq!(
            sanitize_text_encoding("Wir hÃ¶ren uns morgen"),
            "Wir hören uns morgen"
        );
        assert_eq!(sanitize_text_encoding("Wir hÃƒÂ¶ren uns"), "Wir hören uns");
        assert_eq!(sanitize_text_encoding("Wir h√¶ren uns"), "Wir hören uns");
        assert_eq!(
            sanitize_text_encoding("Wir h&#246;ren &amp; h&ouml;ren"),
            "Wir hören & hören"
        );
        let nfd_fixed = sanitize_text_encoding("Wir ho\u{0308}ren zu");
        assert_eq!(nfd_fixed, "Wir hören zu");
        assert!(nfd_fixed
            .chars()
            .filter(|c| !c.is_whitespace())
            .all(|c| c.is_alphabetic()));
        assert_eq!(sanitize_text_encoding("Wir h\u{00a8}oren zu"), "Wir hören zu");
        assert_eq!(sanitize_text_encoding("Wir ho\u{00a8}ren zu"), "Wir hören zu");
        assert_eq!(
            sanitize_text_encoding("Wir h\u{fffd}ren ein Br\u{fffd}tchen f\u{fffd}r Anf\u{fffd}nger"),
            "Wir hören ein Brötchen für Anfänger"
        );
        assert_eq!(
            decode_bytes_utf8_or_windows1252(b"Wir h\xf6ren gro\xdf"),
            "Wir hören groß"
        );
    }
}
