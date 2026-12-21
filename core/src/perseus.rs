//! `perseus.rs` — Pure-Rust Khan Academy `.perseus` Exercise Parser, Graphie SVG
//! Compositor, and Kolibri HTML5 `.zip` Offline Single-File Bundler.
//!
//! Zero external crates (`--offline` safe) — reuses `anki_apkg::{parse_zip_directory, extract_zip_entry}`.
//! Turns downloaded Kolibri `.perseus` exercise archives into offline SPEC v1.1 `QuizPayload`
//! objects with embedded `data:` images, composited Graphie diagram labels, progressive
//! step-by-step `hints`, and full multi-widget coverage.

use crate::anki_apkg::{extract_zip_entry, parse_zip_directory, ZipEntryMeta};
use crate::spec::{QuizGridRow, QuizMeta, QuizPayload, QuizQuestion};
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const LOCALPATH_TOKENS: [&str; 2] = ["${☣ LOCALPATH}", "${LOCALPATH}"];
const MAX_HTML5_OUTPUT_BYTES: usize = 20 * 1024 * 1024;
const MAX_EMBEDDED_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Pure-Rust standard Base64 encoder (RFC 4648 with `=` padding).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[b2 & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "svg" => Some("image/svg+xml"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn file_ext(path: &str) -> &str {
    path.rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or("")
}

fn normalize_zip_path(path: &str) -> String {
    let clean = path.replace('\\', "/");
    let mut parts = Vec::new();
    for seg in clean.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

fn resolve_relative_zip_path(base_dir: &str, href: &str) -> String {
    let clean_href = href
        .split('#')
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("")
        .trim();
    if let Some(stripped) = clean_href.strip_prefix('/') {
        normalize_zip_path(stripped)
    } else if base_dir.is_empty() {
        normalize_zip_path(clean_href)
    } else {
        normalize_zip_path(&format!("{base_dir}/{clean_href}"))
    }
}

/// Strip simple Perseus/LaTeX markup down to readable Unicode text for SVG `<text>` overlays.
fn clean_svg_label_text(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.starts_with('$') && s.ends_with('$') && s.len() >= 2 {
        s = s[1..s.len() - 1].to_string();
    }
    static RE_TEXT: OnceLock<Regex> = OnceLock::new();
    let re_text = RE_TEXT.get_or_init(|| {
        Regex::new(r"\\(?:text|mathrm|mathbf|mathit|textbf|textit)\{([^{}]+)\}").unwrap()
    });
    s = re_text.replace_all(&s, "$1").to_string();
    static RE_FRAC: OnceLock<Regex> = OnceLock::new();
    let re_frac = RE_FRAC.get_or_init(|| {
        Regex::new(r"\\(?:d|t)?frac\{([^{}]+)\}\{([^{}]+)\}").unwrap()
    });
    s = re_frac.replace_all(&s, "$1/$2").to_string();
    static RE_SQRT: OnceLock<Regex> = OnceLock::new();
    let re_sqrt = RE_SQRT.get_or_init(|| Regex::new(r"\\sqrt\{([^{}]+)\}").unwrap());
    s = re_sqrt.replace_all(&s, "√$1").to_string();
    for (k, v) in [
        ("\\pi", "π"),
        ("\\theta", "θ"),
        ("\\alpha", "α"),
        ("\\beta", "β"),
        ("\\gamma", "γ"),
        ("\\Delta", "Δ"),
        ("\\infty", "∞"),
        ("\\times", "×"),
        ("\\cdot", "·"),
        ("\\div", "÷"),
        ("\\pm", "±"),
        ("\\leq", "≤"),
        ("\\geq", "≥"),
        ("\\neq", "≠"),
        ("\\degree", "°"),
        ("\\circ", "°"),
        ("\\angle", "∠"),
        ("\\left", ""),
        ("\\right", ""),
        ("\\,", " "),
        ("\\;", " "),
        ("\\ ", " "),
        ("\\$", "$"),
    ] {
        s = s.replace(k, v);
    }
    s = s.replace(['{', '}', '$'], "");
    s.trim().to_string()
}

fn parse_svg_dimensions(svg: &str) -> (f64, f64) {
    static RE_VB: OnceLock<Regex> = OnceLock::new();
    static RE_W: OnceLock<Regex> = OnceLock::new();
    static RE_H: OnceLock<Regex> = OnceLock::new();
    let re_w = RE_W.get_or_init(|| Regex::new(r#"(?i)\bwidth=["']([0-9.]+)(?:px)?["']"#).unwrap());
    let re_h = RE_H.get_or_init(|| Regex::new(r#"(?i)\bheight=["']([0-9.]+)(?:px)?["']"#).unwrap());
    let re_vb = RE_VB.get_or_init(|| {
        Regex::new(r#"(?i)\bviewBox=["']\s*[-0-9.]+\s+[-0-9.]+\s+([0-9.]+)\s+([0-9.]+)\s*["']"#)
            .unwrap()
    });
    if let (Some(w), Some(h)) = (
        re_w.captures(svg).and_then(|c| c[1].parse::<f64>().ok()),
        re_h.captures(svg).and_then(|c| c[1].parse::<f64>().ok()),
    ) {
        if w > 0.0 && h > 0.0 {
            return (w, h);
        }
    }
    if let Some(c) = re_vb.captures(svg) {
        if let (Ok(w), Ok(h)) = (c[1].parse::<f64>(), c[2].parse::<f64>()) {
            if w > 0.0 && h > 0.0 {
                return (w, h);
            }
        }
    }
    (400.0, 400.0)
}

/// Composite Graphie `-data.json` coordinate labels directly into a Graphie `.svg` file so
/// number lines, geometry angles, and coordinate axes keep their numbers 100% offline.
fn composite_graphie_svg(svg_raw: &str, data_json: &Value) -> String {
    let Some(close_idx) = svg_raw.rfind("</svg>") else {
        return svg_raw.to_string();
    };
    let Some(range) = data_json.get("range").and_then(Value::as_array) else {
        return svg_raw.to_string();
    };
    if range.len() < 2 {
        return svg_raw.to_string();
    }
    let (Some(x_arr), Some(y_arr)) = (range[0].as_array(), range[1].as_array()) else {
        return svg_raw.to_string();
    };
    if x_arr.len() < 2 || y_arr.len() < 2 {
        return svg_raw.to_string();
    }
    let (Some(xmin), Some(xmax), Some(ymin), Some(ymax)) = (
        x_arr[0].as_f64(),
        x_arr[1].as_f64(),
        y_arr[0].as_f64(),
        y_arr[1].as_f64(),
    ) else {
        return svg_raw.to_string();
    };
    let dx = xmax - xmin;
    let dy = ymax - ymin;
    if dx.abs() < 1e-9 || dy.abs() < 1e-9 {
        return svg_raw.to_string();
    }
    let Some(labels) = data_json.get("labels").and_then(Value::as_array) else {
        return svg_raw.to_string();
    };
    let (w, h) = parse_svg_dimensions(svg_raw);
    let mut overlay = String::new();
    for lbl in labels {
        let Some(content) = lbl.get("content").and_then(Value::as_str) else {
            continue;
        };
        let text = clean_svg_label_text(content);
        if text.is_empty() {
            continue;
        }
        let Some(coords) = lbl.get("coordinates").and_then(Value::as_array) else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let (Some(cx), Some(cy)) = (coords[0].as_f64(), coords[1].as_f64()) else {
            continue;
        };
        let px = ((cx - xmin) / dx) * w;
        let py = ((ymax - cy) / dy) * h;
        let font_size = (h.min(w) * 0.045).clamp(11.0, 16.0);
        let fill = lbl
            .get("color")
            .and_then(Value::as_str)
            .filter(|c| c.starts_with('#') || c.chars().all(|ch| ch.is_ascii_alphabetic()))
            .unwrap_or("#1f2937");
        let anchor = match lbl.get("alignPosition").and_then(Value::as_str).unwrap_or("center") {
            p if p.ends_with("left") => "end",
            p if p.ends_with("right") => "start",
            _ => "middle",
        };
        overlay.push_str(&format!(
            "<text x=\"{px:.1}\" y=\"{py:.1}\" font-family=\"system-ui, sans-serif\" font-size=\"{font_size:.1}\" fill=\"{}\" text-anchor=\"{anchor}\" dominant-baseline=\"central\">{}</text>",
            xml_escape(fill),
            xml_escape(&text)
        ));
    }
    if overlay.is_empty() {
        return svg_raw.to_string();
    }
    let mut out = String::with_capacity(svg_raw.len() + overlay.len() + 32);
    out.push_str(&svg_raw[..close_idx]);
    out.push_str("<g class=\"anamnesis-graphie-labels\">");
    out.push_str(&overlay);
    out.push_str("</g>");
    out.push_str(&svg_raw[close_idx..]);
    out
}

fn build_asset_data_map(
    zip_bytes: &[u8],
    dir: &HashMap<String, ZipEntryMeta>,
) -> HashMap<String, String> {
    let mut graphie_data: HashMap<String, Value> = HashMap::new();
    for (raw_name, meta) in dir {
        let norm = normalize_zip_path(raw_name);
        if norm.to_ascii_lowercase().ends_with("-data.json") {
            if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
                if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                    let key = norm[..norm.len() - "-data.json".len()].to_string();
                    let base = key.rsplit('/').next().unwrap_or(&key).to_string();
                    graphie_data.insert(key, val.clone());
                    graphie_data.insert(base, val);
                }
            }
        }
    }

    let mut out = HashMap::new();
    for (raw_name, meta) in dir {
        let norm = normalize_zip_path(raw_name);
        let ext = file_ext(&norm).to_ascii_lowercase();
        let Some(mime) = mime_for_ext(&ext) else {
            continue;
        };
        let Ok(bytes) = extract_zip_entry(zip_bytes, meta) else {
            continue;
        };
        if bytes.is_empty() || bytes.len() > MAX_EMBEDDED_IMAGE_BYTES {
            continue;
        }
        let encoded_bytes = if ext == "svg" {
            let stem = norm
                .strip_suffix(".svg")
                .or_else(|| norm.strip_suffix(".SVG"))
                .unwrap_or(&norm);
            let stem_base = stem.rsplit('/').next().unwrap_or(stem);
            if let Some(data_val) = graphie_data.get(stem).or_else(|| graphie_data.get(stem_base)) {
                let raw_svg = String::from_utf8_lossy(&bytes);
                composite_graphie_svg(&raw_svg, data_val).into_bytes()
            } else {
                bytes
            }
        } else {
            bytes
        };
        let data_uri = format!("data:{mime};base64,{}", base64_encode(&encoded_bytes));
        let base_name = norm.rsplit('/').next().unwrap_or(&norm).to_string();
        let base_no_ext = base_name
            .rsplit_once('.')
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| base_name.clone());
        let norm_no_ext = norm
            .rsplit_once('.')
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| norm.clone());
        out.insert(norm.clone(), data_uri.clone());
        out.insert(norm_no_ext, data_uri.clone());
        out.insert(base_name, data_uri.clone());
        out.insert(base_no_ext, data_uri);
    }
    out
}

fn resolve_perseus_image_uri(raw_url: &str, asset_map: &HashMap<String, String>) -> Option<String> {
    let mut cleaned = raw_url.trim().to_string();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.starts_with("data:") {
        return Some(cleaned);
    }
    if let Some(rest) = cleaned.strip_prefix("web+graphie://") {
        cleaned = rest.to_string();
    }
    for tok in LOCALPATH_TOKENS {
        if cleaned.contains(tok) {
            cleaned = cleaned.replace(tok, "");
        }
    }
    cleaned = cleaned.split('#').next().unwrap_or("").split('?').next().unwrap_or("").to_string();
    let norm = normalize_zip_path(&cleaned);
    if let Some(uri) = asset_map.get(&norm) {
        return Some(uri.clone());
    }
    let base = norm.rsplit('/').next().unwrap_or(&norm);
    if let Some(uri) = asset_map.get(base) {
        return Some(uri.clone());
    }
    let base_no_ext = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    if let Some(uri) = asset_map.get(base_no_ext) {
        return Some(uri.clone());
    }
    let suffix_svg = format!("{base_no_ext}.svg");
    if let Some(uri) = asset_map.get(&suffix_svg) {
        return Some(uri.clone());
    }
    if raw_url.starts_with("https://") || raw_url.starts_with("http://") {
        return Some(raw_url.to_string());
    }
    None
}

fn extract_markdown_images(
    raw: &str,
    asset_map: &HashMap<String, String>,
    images_out: &mut Vec<String>,
) -> String {
    static RE_MD_IMG: OnceLock<Regex> = OnceLock::new();
    let re = RE_MD_IMG.get_or_init(|| Regex::new(r"!\[([^\]]*)\]\(([^)]+)\)").unwrap());
    let cleaned = re.replace_all(raw, |caps: &regex::Captures<'_>| {
        let alt = caps[1].trim();
        let url = caps[2].trim();
        if let Some(resolved) = resolve_perseus_image_uri(url, asset_map) {
            if !images_out.contains(&resolved) {
                images_out.push(resolved);
            }
            if !alt.is_empty() && alt.len() <= 120 {
                return format!("[Figure: {alt}]");
            }
            return String::new();
        }
        if !alt.is_empty() {
            format!("[Figure: {alt}]")
        } else {
            String::new()
        }
    });
    cleaned.to_string()
}

fn strip_widget_markers_and_inline_passive(
    raw: &str,
    widgets: &serde_json::Map<String, Value>,
    asset_map: &HashMap<String, String>,
    images_out: &mut Vec<String>,
) -> String {
    let mut text = extract_markdown_images(raw, asset_map, images_out);
    static RE_WIDGET: OnceLock<Regex> = OnceLock::new();
    let re_w = RE_WIDGET.get_or_init(|| Regex::new(r"\[\[☃\s*([^\]]+?)\s*\]\]").unwrap());
    text = re_w
        .replace_all(&text, |caps: &regex::Captures<'_>| {
            let wid = caps[1].trim();
            let Some(wobj) = widgets.get(wid) else {
                return String::new();
            };
            let wtype = wobj.get("type").and_then(Value::as_str).unwrap_or("");
            let opts = wobj.get("options").unwrap_or(&Value::Null);
            match wtype {
                "image" => {
                    if let Some(url) = opts
                        .get("backgroundImage")
                        .and_then(|b| b.get("url"))
                        .and_then(Value::as_str)
                    {
                        if let Some(resolved) = resolve_perseus_image_uri(url, asset_map) {
                            if !images_out.contains(&resolved) {
                                images_out.push(resolved);
                            }
                        }
                    }
                    let caption = opts.get("caption").and_then(Value::as_str).unwrap_or("").trim();
                    let title = opts.get("title").and_then(Value::as_str).unwrap_or("").trim();
                    if !title.is_empty() && !caption.is_empty() {
                        format!("\n*{title} — {caption}*\n")
                    } else if !caption.is_empty() {
                        format!("\n*{caption}*\n")
                    } else {
                        String::new()
                    }
                }
                "definition" => {
                    let toggle = opts.get("togglePrompt").and_then(Value::as_str).unwrap_or("").trim();
                    let def = opts.get("definition").and_then(Value::as_str).unwrap_or("").trim();
                    if !def.is_empty() {
                        format!("{toggle} ({def})")
                    } else {
                        toggle.to_string()
                    }
                }
                "explanation" => {
                    let body = opts.get("explanation").and_then(Value::as_str).unwrap_or("").trim();
                    if !body.is_empty() {
                        format!("\nNote: {body}\n")
                    } else {
                        String::new()
                    }
                }
                "group" => {
                    let inner = opts.get("content").and_then(Value::as_str).unwrap_or("");
                    let mut nested = Vec::new();
                    let out = extract_markdown_images(inner, asset_map, &mut nested);
                    for img in nested {
                        if !images_out.contains(&img) {
                            images_out.push(img);
                        }
                    }
                    out
                }
                _ => "___".to_string(),
            }
        })
        .to_string();

    // Collapse excessive blank lines & strip any lingering LOCALPATH fragments.
    for tok in LOCALPATH_TOKENS {
        text = text.replace(tok, "");
    }
    static RE_MULTI_NL: OnceLock<Regex> = OnceLock::new();
    let re_nl = RE_MULTI_NL.get_or_init(|| Regex::new(r"\n{3,}").unwrap());
    re_nl.replace_all(&text, "\n\n").trim().to_string()
}

fn clean_choice_text(raw: &str, asset_map: &HashMap<String, String>) -> String {
    let mut imgs = Vec::new();
    let s = extract_markdown_images(raw, asset_map, &mut imgs);
    s.trim().to_string()
}

fn format_number_clean(val: f64) -> String {
    if (val - val.round()).abs() < 1e-9 && val.abs() < 1e12 {
        format!("{}", val.round() as i64)
    } else {
        let s = format!("{val:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn deterministic_rotate(items: &[String]) -> Vec<String> {
    if items.len() <= 1 {
        return items.to_vec();
    }
    let shift = 1.max(items.len() / 2);
    let mut out = Vec::with_capacity(items.len());
    for i in 0..items.len() {
        out.push(items[(i + shift) % items.len()].clone());
    }
    if out == items {
        out.swap(0, 1);
    }
    out
}

fn extract_hints(item: &Value, asset_map: &HashMap<String, String>) -> Vec<String> {
    let mut hints = Vec::new();
    let Some(arr) = item.get("hints").and_then(Value::as_array) else {
        return hints;
    };
    let empty_map = serde_json::Map::new();
    for h in arr {
        let content = h.get("content").and_then(Value::as_str).unwrap_or("");
        let widgets = h
            .get("widgets")
            .and_then(Value::as_object)
            .unwrap_or(&empty_map);
        let mut ignored_imgs = Vec::new();
        let cleaned = strip_widget_markers_and_inline_passive(
            content,
            widgets,
            asset_map,
            &mut ignored_imgs,
        );
        if !cleaned.is_empty() && cleaned != "___" {
            hints.push(cleaned);
        }
    }
    hints
}

fn is_passive_widget(wtype: &str) -> bool {
    matches!(
        wtype,
        "image" | "definition" | "explanation" | "passage" | "passage-ref" | "passage-ref-target" | "video" | "cs-program"
    )
}

struct WidgetContext<'a> {
    prompt: &'a str,
    images: &'a [String],
    hints: &'a [String],
    concepts: &'a [String],
    asset_map: &'a HashMap<String, String>,
}

fn parse_perseus_widget_to_question(
    base_id: &str,
    wid: &str,
    wobj: &Value,
    ctx: &WidgetContext<'_>,
) -> Option<QuizQuestion> {
    let prompt = ctx.prompt;
    let images = ctx.images;
    let hints = ctx.hints;
    let concepts = ctx.concepts;
    let asset_map = ctx.asset_map;
    let wtype = wobj.get("type").and_then(Value::as_str).unwrap_or("");
    if wtype.is_empty() || is_passive_widget(wtype) {
        return None;
    }
    let opts = wobj.get("options").unwrap_or(&Value::Null);
    let mut feedback_parts: Vec<String> = Vec::new();
    if !hints.is_empty() {
        feedback_parts.push(hints.join("\n"));
    }

    let mut q = QuizQuestion {
        id: format!("{base_id}-{wid}").replace(' ', "_"),
        question: prompt.to_string(),
        question_type: String::new(),
        body: None,
        options: Vec::new(),
        correct: Vec::new(),
        columns: Vec::new(),
        rows: Vec::new(),
        feedback: String::new(),
        images: images.to_vec(),
        concepts: concepts.to_vec(),
        hints: hints.to_vec(),
        numeric_tolerance: None,
    };

    match wtype {
        "radio" => {
            let multiple_select = opts
                .get("multipleSelect")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut choices_out = Vec::new();
            let mut correct_out = Vec::new();
            let mut clues = Vec::new();
            if let Some(choices) = opts.get("choices").and_then(Value::as_array) {
                for ch in choices {
                    let is_none = ch
                        .get("isNoneOfTheAbove")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let raw_c = ch.get("content").and_then(Value::as_str).unwrap_or("");
                    let label = if is_none && raw_c.trim().is_empty() {
                        "None of the above".to_string()
                    } else {
                        clean_choice_text(raw_c, asset_map)
                    };
                    if label.is_empty() {
                        continue;
                    }
                    if ch.get("correct").and_then(Value::as_bool).unwrap_or(false) {
                        correct_out.push(label.clone());
                    }
                    if let Some(clue) = ch.get("clue").and_then(Value::as_str) {
                        let cl = clue.trim();
                        if !cl.is_empty() {
                            clues.push(format!("{label}: {cl}"));
                        }
                    }
                    choices_out.push(label);
                }
            }
            if choices_out.is_empty() {
                return None;
            }
            if opts
                .get("hasNoneOfTheAbove")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                && !choices_out.iter().any(|c| c.eq_ignore_ascii_case("none of the above"))
            {
                choices_out.push("None of the above".to_string());
            }
            if !clues.is_empty() {
                feedback_parts.push(clues.join("\n"));
            }
            q.question_type = if multiple_select || correct_out.len() > 1 {
                "checkbox".to_string()
            } else {
                "radio".to_string()
            };
            q.options = choices_out;
            q.correct = correct_out;
        }
        "dropdown" => {
            let mut choices_out = Vec::new();
            let mut correct_out = Vec::new();
            if let Some(choices) = opts.get("choices").and_then(Value::as_array) {
                for ch in choices {
                    let raw_c = ch.get("content").and_then(Value::as_str).unwrap_or("");
                    let label = clean_choice_text(raw_c, asset_map);
                    if label.is_empty()
                        || label.to_ascii_lowercase().starts_with("select an option")
                    {
                        continue;
                    }
                    if ch.get("correct").and_then(Value::as_bool).unwrap_or(false) {
                        correct_out.push(label.clone());
                    }
                    choices_out.push(label);
                }
            }
            if choices_out.is_empty() {
                return None;
            }
            q.question_type = "select".to_string();
            q.options = choices_out;
            q.correct = correct_out;
        }
        "numeric-input" | "input-number" => {
            let mut correct_out = Vec::new();
            let mut tol: Option<f64> = None;
            if let Some(answers) = opts.get("answers").and_then(Value::as_array) {
                for ans in answers {
                    let status = ans.get("status").and_then(Value::as_str).unwrap_or("correct");
                    if status != "correct" {
                        continue;
                    }
                    if let Some(v) = ans.get("value").and_then(Value::as_f64) {
                        let s = format_number_clean(v);
                        if !correct_out.contains(&s) {
                            correct_out.push(s);
                        }
                    } else if let Some(s) = ans.get("value").and_then(Value::as_str) {
                        let st = s.trim().to_string();
                        if !st.is_empty() && !correct_out.contains(&st) {
                            correct_out.push(st);
                        }
                    }
                    if let Some(err) = ans.get("maxError").and_then(Value::as_f64) {
                        if err >= 0.0 {
                            tol = Some(tol.map_or(err, |prev| prev.max(err)));
                        }
                    }
                    if let Some(msg) = ans.get("message").and_then(Value::as_str) {
                        if !msg.trim().is_empty() {
                            feedback_parts.push(msg.trim().to_string());
                        }
                    }
                }
            } else if let Some(v) = opts.get("value").and_then(Value::as_f64) {
                correct_out.push(format_number_clean(v));
                if let Some(max_err) = opts.get("maxError").and_then(Value::as_f64) {
                    if max_err >= 0.0 {
                        tol = Some(max_err);
                    }
                }
            } else if let Some(s) = opts.get("value").and_then(Value::as_str) {
                let st = s.trim().to_string();
                if !st.is_empty() {
                    correct_out.push(st);
                }
            }
            if correct_out.is_empty() {
                return None;
            }
            q.question_type = "numeric".to_string();
            q.correct = correct_out;
            q.numeric_tolerance = tol;
        }
        "expression" => {
            let mut correct_out = Vec::new();
            if let Some(forms) = opts.get("answerForms").and_then(Value::as_array) {
                for f in forms {
                    let considered = f
                        .get("considered")
                        .and_then(Value::as_str)
                        .unwrap_or("correct");
                    if considered != "correct" {
                        continue;
                    }
                    if let Some(val) = f.get("value").and_then(Value::as_str) {
                        let s = val.trim().to_string();
                        if !s.is_empty() && !correct_out.contains(&s) {
                            correct_out.push(s);
                        }
                    }
                }
            }
            if correct_out.is_empty() {
                if let Some(v) = opts.get("value").and_then(Value::as_str) {
                    let s = v.trim().to_string();
                    if !s.is_empty() {
                        correct_out.push(s);
                    }
                }
            }
            if correct_out.is_empty() {
                return None;
            }
            q.question_type = "expression".to_string();
            q.correct = correct_out;
        }
        "matcher" => {
            let left: Vec<String> = opts
                .get("left")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| clean_choice_text(s, asset_map))
                        .collect()
                })
                .unwrap_or_default();
            let right: Vec<String> = opts
                .get("right")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| clean_choice_text(s, asset_map))
                        .collect()
                })
                .unwrap_or_default();
            if left.is_empty() || right.is_empty() {
                return None;
            }
            let n = left.len().min(right.len());
            let mut cols = right[..n].to_vec();
            cols = deterministic_rotate(&cols);
            let mut rows = Vec::with_capacity(n);
            for i in 0..n {
                rows.push(QuizGridRow {
                    label: left[i].clone(),
                    correct: vec![right[i].clone()],
                });
            }
            q.question_type = "grid-radio".to_string();
            q.columns = cols;
            q.rows = rows;
        }
        "categorizer" => {
            let categories: Vec<String> = opts
                .get("categories")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| clean_choice_text(s, asset_map))
                        .collect()
                })
                .unwrap_or_default();
            let items: Vec<String> = opts
                .get("items")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(|s| clean_choice_text(s, asset_map))
                        .collect()
                })
                .unwrap_or_default();
            let values = opts.get("values").and_then(Value::as_array);
            if categories.is_empty() || items.is_empty() {
                return None;
            }
            let mut any_multi = false;
            let mut rows = Vec::with_capacity(items.len());
            for (i, item_label) in items.iter().enumerate() {
                let mut correct_cats = Vec::new();
                if let Some(vals) = values.and_then(|arr| arr.get(i)) {
                    if let Some(cat_idx) = vals.as_u64() {
                        if let Some(cat) = categories.get(cat_idx as usize) {
                            correct_cats.push(cat.clone());
                        }
                    } else if let Some(bool_arr) = vals.as_array() {
                        for (ci, b) in bool_arr.iter().enumerate() {
                            if b.as_bool().unwrap_or(false) {
                                if let Some(cat) = categories.get(ci) {
                                    correct_cats.push(cat.clone());
                                }
                            }
                        }
                    }
                }
                if correct_cats.len() > 1 {
                    any_multi = true;
                }
                rows.push(QuizGridRow {
                    label: item_label.clone(),
                    correct: correct_cats,
                });
            }
            q.question_type = if any_multi {
                "grid-checkbox".to_string()
            } else {
                "grid-radio".to_string()
            };
            q.columns = categories;
            q.rows = rows;
        }
        "orderer" | "sorter" => {
            let correct_opts: Vec<String> = opts
                .get("correctOptions")
                .or_else(|| opts.get("correct"))
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| {
                            v.get("content")
                                .and_then(Value::as_str)
                                .or_else(|| v.as_str())
                        })
                        .map(|s| clean_choice_text(s, asset_map))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let raw_opts: Vec<String> = opts
                .get("options")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| {
                            v.get("content")
                                .and_then(Value::as_str)
                                .or_else(|| v.as_str())
                        })
                        .map(|s| clean_choice_text(s, asset_map))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            if correct_opts.is_empty() {
                return None;
            }
            let initial = if !raw_opts.is_empty() && raw_opts != correct_opts {
                raw_opts
            } else {
                deterministic_rotate(&correct_opts)
            };
            q.question_type = "order".to_string();
            q.options = initial;
            q.correct = correct_opts;
        }
        "number-line" => {
            let correct_x = opts.get("correctX").and_then(Value::as_f64)?;
            q.question_type = "numeric".to_string();
            q.correct = vec![format_number_clean(correct_x)];
            q.numeric_tolerance = Some(0.01);
        }
        "interactive-graph" => {
            let corr = opts.get("correct")?;
            let gtype = corr.get("type").and_then(Value::as_str).unwrap_or("");
            match gtype {
                "point" => {
                    let coords = corr.get("coords").and_then(Value::as_array)?;
                    let pts: Vec<String> = coords
                        .iter()
                        .filter_map(Value::as_array)
                        .filter(|p| p.len() >= 2)
                        .filter_map(|p| Some(format!("({}, {})", format_number_clean(p[0].as_f64()?), format_number_clean(p[1].as_f64()?))))
                        .collect();
                    if pts.is_empty() {
                        return None;
                    }
                    q.question_type = "text".to_string();
                    q.correct = vec![pts.join(", ")];
                }
                "linear" => {
                    let coords = corr.get("coords").and_then(Value::as_array)?;
                    if coords.len() < 2 {
                        return None;
                    }
                    let (x1, y1) = (coords[0][0].as_f64()?, coords[0][1].as_f64()?);
                    let (x2, y2) = (coords[1][0].as_f64()?, coords[1][1].as_f64()?);
                    let ans = if (x2 - x1).abs() < 1e-9 {
                        format!("x = {}", format_number_clean(x1))
                    } else {
                        let m = (y2 - y1) / (x2 - x1);
                        let b = y1 - m * x1;
                        if b.abs() < 1e-9 {
                            format!("{}x", format_number_clean(m))
                        } else if b > 0.0 {
                            format!("{}x + {}", format_number_clean(m), format_number_clean(b))
                        } else {
                            format!("{}x - {}", format_number_clean(m), format_number_clean(-b))
                        }
                    };
                    q.question_type = "expression".to_string();
                    q.correct = vec![ans];
                }
                "circle" => {
                    let center = corr.get("center").and_then(Value::as_array)?;
                    let radius = corr.get("radius").and_then(Value::as_f64)?;
                    if center.len() < 2 {
                        return None;
                    }
                    q.question_type = "text".to_string();
                    q.correct = vec![format!(
                        "center ({}, {}), radius {}",
                        format_number_clean(center[0].as_f64()?),
                        format_number_clean(center[1].as_f64()?),
                        format_number_clean(radius)
                    )];
                }
                _ => return None,
            }
        }
        "plotter" => {
            let correct_vals: Vec<String> = opts
                .get("correct")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_f64)
                        .map(format_number_clean)
                        .collect()
                })
                .unwrap_or_default();
            if correct_vals.is_empty() {
                return None;
            }
            q.question_type = "text".to_string();
            q.correct = vec![correct_vals.join(", ")];
        }
        "matrix" | "table" => {
            let mut flat = Vec::new();
            if let Some(rows) = opts.get("answers").and_then(Value::as_array) {
                for row in rows {
                    if let Some(cols) = row.as_array() {
                        let vals: Vec<String> = cols
                            .iter()
                            .map(|v| {
                                v.as_f64()
                                    .map(format_number_clean)
                                    .or_else(|| v.as_str().map(|s| s.trim().to_string()))
                                    .unwrap_or_default()
                            })
                            .collect();
                        flat.push(format!("[{}]", vals.join(", ")));
                    }
                }
            }
            if flat.is_empty() {
                return None;
            }
            q.question_type = "text".to_string();
            q.correct = vec![flat.join("; ")];
        }
        "group" => {
            let nested_widgets = opts.get("widgets").and_then(Value::as_object)?;
            let nested_content = opts.get("content").and_then(Value::as_str).unwrap_or("");
            let mut nested_imgs = images.to_vec();
            let nested_prompt = strip_widget_markers_and_inline_passive(
                nested_content,
                nested_widgets,
                asset_map,
                &mut nested_imgs,
            );
            let combined_prompt = if prompt.trim().is_empty() {
                nested_prompt
            } else {
                format!("{prompt}\n\n{nested_prompt}")
            };
            let nested_ctx = WidgetContext {
                prompt: &combined_prompt,
                images: &nested_imgs,
                hints,
                concepts,
                asset_map,
            };
            for (nwid, nwobj) in nested_widgets {
                if let Some(nq) = parse_perseus_widget_to_question(
                    base_id,
                    &format!("{wid}_{nwid}"),
                    nwobj,
                    &nested_ctx,
                ) {
                    return Some(nq);
                }
            }
            return None;
        }
        _ => return None,
    }

    q.feedback = feedback_parts.join("\n\n");
    Some(q)
}

fn collect_ordered_item_keys(
    zip_bytes: &[u8],
    dir: &HashMap<String, ZipEntryMeta>,
    ordered_item_ids: Option<&[String]>,
) -> Vec<String> {
    let mut json_by_stem: HashMap<String, String> = HashMap::new();
    let mut all_item_keys = Vec::new();
    for raw_name in dir.keys() {
        let norm = normalize_zip_path(raw_name);
        let low = norm.to_ascii_lowercase();
        if !low.ends_with(".json") || low.ends_with("-data.json") {
            continue;
        }
        let base = norm.rsplit('/').next().unwrap_or(&norm);
        let base_low = base.to_ascii_lowercase();
        if base_low == "exercise.json" || base_low == "assessment.json" {
            continue;
        }
        let stem = base.strip_suffix(".json").unwrap_or(base).to_string();
        json_by_stem.insert(stem, norm.clone());
        all_item_keys.push(norm);
    }
    all_item_keys.sort();

    if let Some(ids) = ordered_item_ids {
        if !ids.is_empty() {
            let mut matched = Vec::new();
            let mut seen = HashSet::new();
            for id in ids {
                let clean = id.trim().trim_end_matches(".json");
                if let Some(k) = json_by_stem.get(clean) {
                    if seen.insert(k.clone()) {
                        matched.push(k.clone());
                    }
                }
            }
            if !matched.is_empty() {
                return matched;
            }
        }
    }

    // Fallback: inspect exercise.json / assessment.json inside the archive.
    for manifest_name in ["exercise.json", "assessment.json"] {
        if let Some((_, meta)) = dir
            .iter()
            .find(|(k, _)| normalize_zip_path(k).eq_ignore_ascii_case(manifest_name))
        {
            if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
                if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                    if let Some(arr) = val
                        .get("all_assessment_items")
                        .or_else(|| val.get("assessment_items"))
                        .and_then(Value::as_array)
                    {
                        let mut matched = Vec::new();
                        let mut seen = HashSet::new();
                        for entry in arr {
                            let id = entry
                                .as_str()
                                .or_else(|| entry.get("id").and_then(Value::as_str))
                                .unwrap_or("")
                                .trim()
                                .trim_end_matches(".json");
                            if let Some(k) = json_by_stem.get(id) {
                                if seen.insert(k.clone()) {
                                    matched.push(k.clone());
                                }
                            }
                        }
                        if !matched.is_empty() {
                            return matched;
                        }
                    }
                }
            }
        }
    }

    all_item_keys
}

/// Sample `cap` indices evenly across `0..total` so large Khan exercise banks keep beginner,
/// intermediate, and mastery-tier items cleanly represented.
fn select_even_indices(total: usize, cap: usize) -> Vec<usize> {
    if total <= cap || cap == 0 {
        return (0..total).collect();
    }
    if cap == 1 {
        return vec![0];
    }
    let mut out = Vec::with_capacity(cap);
    for i in 0..cap {
        let idx = (i * (total - 1)) / (cap - 1);
        if out.last().copied() != Some(idx) {
            out.push(idx);
        }
    }
    out
}

/// Parse a Kolibri `.perseus` PKZIP archive into a complete offline SPEC v1.1 `QuizPayload`.
#[allow(clippy::too_many_arguments)]
pub fn parse_perseus_zip_to_quiz(
    zip_bytes: &[u8],
    title: &str,
    course_id: Option<&str>,
    lesson_id: Option<&str>,
    source_url: &str,
    ordered_item_ids: Option<&[String]>,
    concepts: &[String],
    max_questions: usize,
) -> Result<QuizPayload, String> {
    let dir = parse_zip_directory(zip_bytes)?;
    let asset_map = build_asset_data_map(zip_bytes, &dir);
    let ordered_keys = collect_ordered_item_keys(zip_bytes, &dir, ordered_item_ids);

    let cap = max_questions.max(1);
    let mut questions: Vec<QuizQuestion> = Vec::new();
    let empty_map = serde_json::Map::new();

    // First check inline `assessment_items` array inside `assessment.json` if there are no per-item JSONs.
    let mut item_values: Vec<(String, Value)> = Vec::new();
    if !ordered_keys.is_empty() {
        let picked_indices = select_even_indices(ordered_keys.len(), cap);
        for idx in picked_indices {
            let key = &ordered_keys[idx];
            if let Some(meta) = dir.get(key).or_else(|| {
                dir.iter()
                    .find(|(k, _)| normalize_zip_path(k) == *key)
                    .map(|(_, m)| m)
            }) {
                if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
                    if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                        let stem = key
                            .rsplit('/')
                            .next()
                            .unwrap_or(key)
                            .trim_end_matches(".json")
                            .to_string();
                        item_values.push((stem, val));
                    }
                }
            }
        }
    } else if let Some((_, meta)) = dir
        .iter()
        .find(|(k, _)| normalize_zip_path(k).eq_ignore_ascii_case("assessment.json"))
    {
        if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
            if let Ok(val) = serde_json::from_slice::<Value>(&bytes) {
                if let Some(arr) = val.get("assessment_items").and_then(Value::as_array) {
                    for (i, entry) in arr.iter().take(cap).enumerate() {
                        if entry.is_object() {
                            let id = entry
                                .get("id")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .unwrap_or_else(|| format!("item_{}", i + 1));
                            item_values.push((id, entry.clone()));
                        }
                    }
                }
            }
        }
    }

    for (item_id, item) in item_values {
        if questions.len() >= cap {
            break;
        }
        let q_obj = item.get("question").unwrap_or(&item);
        let content = q_obj.get("content").and_then(Value::as_str).unwrap_or("");
        let widgets = q_obj
            .get("widgets")
            .and_then(Value::as_object)
            .unwrap_or(&empty_map);
        let mut images = Vec::new();
        let base_prompt =
            strip_widget_markers_and_inline_passive(content, widgets, &asset_map, &mut images);
        let hints = extract_hints(&item, &asset_map);

        let mut active_wids: Vec<&String> = widgets
            .iter()
            .filter(|(_, wv)| {
                let wt = wv.get("type").and_then(Value::as_str).unwrap_or("");
                !wt.is_empty() && !is_passive_widget(wt)
            })
            .map(|(wk, _)| wk)
            .collect();
        active_wids.sort();

        if active_wids.is_empty() {
            if !base_prompt.is_empty() {
                questions.push(QuizQuestion {
                    id: item_id,
                    question: title.to_string(),
                    question_type: "context".to_string(),
                    body: Some(base_prompt),
                    options: Vec::new(),
                    correct: Vec::new(),
                    columns: Vec::new(),
                    rows: Vec::new(),
                    feedback: hints.join("\n"),
                    images,
                    concepts: concepts.to_vec(),
                    hints,
                    numeric_tolerance: None,
                });
            }
            continue;
        }

        let multi_part = active_wids.len() > 1;
        for (part_idx, wid) in active_wids.iter().enumerate() {
            if questions.len() >= cap {
                break;
            }
            let Some(wobj) = widgets.get(*wid) else {
                continue;
            };
            let part_prompt = if multi_part {
                format!("{base_prompt}\n\n*(Part {} of {})*", part_idx + 1, active_wids.len())
            } else {
                base_prompt.clone()
            };
            let w_ctx = WidgetContext {
                prompt: &part_prompt,
                images: &images,
                hints: &hints,
                concepts,
                asset_map: &asset_map,
            };
            if let Some(q) = parse_perseus_widget_to_question(&item_id, wid, wobj, &w_ctx) {
                questions.push(q);
            }
        }
    }

    if questions.is_empty() {
        return Err("No supported Perseus exercise questions were found in this archive.".to_string());
    }

    Ok(QuizPayload {
        schema_version: 1,
        meta: QuizMeta {
            title: title.trim().to_string(),
            description: "Interactive Khan Academy practice exercise converted for 100% offline study (CC BY-NC-SA 4.0).".to_string(),
            course_id: course_id.map(str::to_string),
            lesson_id: lesson_id.map(str::to_string),
            source_platform: "khan-academy-perseus".to_string(),
            source_url: source_url.to_string(),
            exported_at: crate::events::now_iso(),
            graded: true,
        },
        questions,
    })
}

/// Bundle a Kolibri `html5` `.zip` package into a single self-contained offline HTML file
/// by inlining relative stylesheets, scripts, and images so it runs inside `<iframe sandbox="allow-scripts">`.
pub fn unpack_kolibri_html5_zip_to_html(zip_bytes: &[u8]) -> Result<String, String> {
    let dir = parse_zip_directory(zip_bytes)?;
    let mut norm_map: HashMap<String, &ZipEntryMeta> = HashMap::new();
    for (raw, meta) in &dir {
        norm_map.insert(normalize_zip_path(raw), meta);
    }

    // Locate shallowest `index.html`.
    let mut index_candidates: Vec<String> = norm_map
        .keys()
        .filter(|k| k.eq_ignore_ascii_case("index.html") || k.to_ascii_lowercase().ends_with("/index.html"))
        .cloned()
        .collect();
    index_candidates.sort_by_key(|k| (k.matches('/').count(), k.len()));
    let index_path = index_candidates
        .into_iter()
        .next()
        .ok_or_else(|| "HTML5 archive does not contain an index.html entry point.".to_string())?;
    let base_dir = index_path
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default();

    let raw_html_bytes = extract_zip_entry(zip_bytes, norm_map[&index_path])?;
    let mut html = String::from_utf8_lossy(&raw_html_bytes).to_string();

    // 1. Inline relative `<link rel="stylesheet" href="...">`
    static RE_CSS: OnceLock<Regex> = OnceLock::new();
    let re_css = RE_CSS.get_or_init(|| {
        Regex::new(r#"(?is)<link\b[^>]*rel=["']stylesheet["'][^>]*href=["']([^"']+)["'][^>]*>"#)
            .unwrap()
    });
    html = re_css
        .replace_all(&html, |caps: &regex::Captures<'_>| {
            let href = caps[1].trim();
            if href.starts_with("http://") || href.starts_with("https://") || href.starts_with("data:") {
                return caps[0].to_string();
            }
            let target = resolve_relative_zip_path(&base_dir, href);
            if let Some(meta) = norm_map.get(&target) {
                if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
                    let css = String::from_utf8_lossy(&bytes);
                    return format!("<style>\n{css}\n</style>");
                }
            }
            caps[0].to_string()
        })
        .to_string();

    // 2. Inline relative `<script src="..."></script>`
    static RE_JS: OnceLock<Regex> = OnceLock::new();
    let re_js = RE_JS.get_or_init(|| {
        Regex::new(r#"(?is)<script\b[^>]*\bsrc=["']([^"']+)["'][^>]*>\s*</script>"#).unwrap()
    });
    let safe_close = "</script".to_string() + ">";
    html = re_js
        .replace_all(&html, |caps: &regex::Captures<'_>| {
            let src = caps[1].trim();
            if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("data:") {
                return caps[0].to_string();
            }
            let target = resolve_relative_zip_path(&base_dir, src);
            if let Some(meta) = norm_map.get(&target) {
                if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
                    let js = String::from_utf8_lossy(&bytes)
                        .replace("</script>", "<\\/script>")
                        .replace("</SCRIPT>", "<\\/SCRIPT>");
                    return format!("<script>\n{js}\n{safe_close}");
                }
            }
            caps[0].to_string()
        })
        .to_string();

    // 3. Inline relative `<img src="...">`
    static RE_IMG: OnceLock<Regex> = OnceLock::new();
    let re_img = RE_IMG.get_or_init(|| {
        Regex::new(r#"(?i)(<img\b[^>]*\bsrc=["'])([^"']+)(["'])"#).unwrap()
    });
    html = re_img
        .replace_all(&html, |caps: &regex::Captures<'_>| {
            let src = caps[2].trim();
            if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("data:") {
                return caps[0].to_string();
            }
            let target = resolve_relative_zip_path(&base_dir, src);
            if let Some(mime) = mime_for_ext(file_ext(&target)) {
                if let Some(meta) = norm_map.get(&target) {
                    if let Ok(bytes) = extract_zip_entry(zip_bytes, meta) {
                        if bytes.len() <= MAX_EMBEDDED_IMAGE_BYTES {
                            let uri = format!("data:{mime};base64,{}", base64_encode(&bytes));
                            return format!("{}{uri}{}", &caps[1], &caps[3]);
                        }
                    }
                }
            }
            caps[0].to_string()
        })
        .to_string();

    if html.len() > MAX_HTML5_OUTPUT_BYTES {
        return Err("Unpacked HTML5 simulation exceeded 20 MB safety limit.".to_string());
    }
    Ok(html)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn build_test_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).unwrap();
            let comp = enc.finish().unwrap();
            let lfh_off = out.len() as u32;
            let nb = name.as_bytes();

            // Local file header
            out.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes()); // DEFLATE
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // CRC (unchecked by reader)
            out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(nb);
            out.extend_from_slice(&comp);

            // Central directory header
            central.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&8u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(nb.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&lfh_off.to_le_bytes());
            central.extend_from_slice(nb);
        }
        let cd_off = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        // EOCD
        out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn parses_multi_widget_perseus_zip_with_graphie_svg_and_hints() {
        let exercise_json = serde_json::json!({
            "all_assessment_items": [
                "item_radio", "item_multi", "item_dd", "item_num",
                "item_expr", "item_match", "item_cat", "item_order"
            ]
        })
        .to_string();

        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100"><line x1="0" y1="50" x2="200" y2="50" stroke="#000"/></svg>"##;
        let svg_data = serde_json::json!({
            "range": [[0, 10], [-2, 2]],
            "labels": [{ "content": "$\\pi$", "coordinates": [5, 0] }]
        })
        .to_string();
        let fake_png = b"\x89PNG\r\n\x1a\nfake";

        let item_radio = serde_json::json!({
            "question": {
                "content": "Look at the diagram:\n![axis](web+graphie://${☣ LOCALPATH}/images/axes)\n![pic](${☣ LOCALPATH}/images/diagram.png)\n\nWhich is prime?\n\n[[☃ radio 1]]",
                "widgets": {
                    "radio 1": {
                        "type": "radio",
                        "options": {
                            "choices": [
                                { "content": "4", "correct": false },
                                { "content": "7", "correct": true, "clue": "Only divisible by 1 and 7." }
                            ]
                        }
                    }
                }
            },
            "hints": [{ "content": "Check divisors of each choice." }]
        })
        .to_string();

        let item_multi = serde_json::json!({
            "question": {
                "content": "Select all even numbers:\n[[☃ radio 1]]",
                "widgets": {
                    "radio 1": {
                        "type": "radio",
                        "options": {
                            "multipleSelect": true,
                            "choices": [
                                { "content": "2", "correct": true },
                                { "content": "3", "correct": false },
                                { "content": "6", "correct": true }
                            ]
                        }
                    }
                }
            }
        })
        .to_string();

        let item_dd = serde_json::json!({
            "question": {
                "content": "Pick the derivative of $x^2$: [[☃ dropdown 1]]",
                "widgets": {
                    "dropdown 1": {
                        "type": "dropdown",
                        "options": {
                            "choices": [
                                { "content": "Select an option...", "correct": false },
                                { "content": "2x", "correct": true },
                                { "content": "x", "correct": false }
                            ]
                        }
                    }
                }
            }
        })
        .to_string();

        let item_num = serde_json::json!({
            "question": {
                "content": "Compute $9/2$: [[☃ numeric-input 1]]",
                "widgets": {
                    "numeric-input 1": {
                        "type": "numeric-input",
                        "options": {
                            "answers": [{ "value": 4.5, "status": "correct", "maxError": 0.05 }]
                        }
                    }
                }
            }
        })
        .to_string();

        let item_expr = serde_json::json!({
            "question": {
                "content": "Factor $x^2 - 1$: [[☃ expression 1]]",
                "widgets": {
                    "expression 1": {
                        "type": "expression",
                        "options": {
                            "answerForms": [{ "value": "(x-1)(x+1)", "considered": "correct" }]
                        }
                    }
                }
            }
        })
        .to_string();

        let item_match = serde_json::json!({
            "question": {
                "content": "Match terms: [[☃ matcher 1]]",
                "widgets": {
                    "matcher 1": {
                        "type": "matcher",
                        "options": {
                            "left": ["Bit", "Byte"],
                            "right": ["1 binary digit", "8 bits"]
                        }
                    }
                }
            }
        })
        .to_string();

        let item_cat = serde_json::json!({
            "question": {
                "content": "Classify numbers: [[☃ categorizer 1]]",
                "widgets": {
                    "categorizer 1": {
                        "type": "categorizer",
                        "options": {
                            "categories": ["Rational", "Irrational"],
                            "items": ["1/2", "$\\sqrt{2}$"],
                            "values": [0, 1]
                        }
                    }
                }
            }
        })
        .to_string();

        let item_order = serde_json::json!({
            "question": {
                "content": "Order the steps: [[☃ orderer 1]]",
                "widgets": {
                    "orderer 1": {
                        "type": "orderer",
                        "options": {
                            "options": ["Step 1", "Step 2", "Step 3"],
                            "correctOptions": ["Step 1", "Step 2", "Step 3"]
                        }
                    }
                }
            }
        })
        .to_string();

        let zip = build_test_zip(&[
            ("exercise.json", exercise_json.as_bytes()),
            ("images/axes.svg", svg.as_bytes()),
            ("images/axes-data.json", svg_data.as_bytes()),
            ("images/diagram.png", fake_png),
            ("item_radio.json", item_radio.as_bytes()),
            ("item_multi.json", item_multi.as_bytes()),
            ("item_dd.json", item_dd.as_bytes()),
            ("item_num.json", item_num.as_bytes()),
            ("item_expr.json", item_expr.as_bytes()),
            ("item_match.json", item_match.as_bytes()),
            ("item_cat.json", item_cat.as_bytes()),
            ("item_order.json", item_order.as_bytes()),
        ]);

        let quiz = parse_perseus_zip_to_quiz(
            &zip,
            "Sample Perseus Exercise",
            Some("ka-computer-science"),
            Some("u1/t1"),
            "https://www.khanacademy.org/computing",
            None,
            &["cs_binary_info".to_string()],
            16,
        )
        .unwrap();

        assert_eq!(quiz.questions.len(), 8);
        assert_eq!(quiz.meta.source_platform, "khan-academy-perseus");

        // Zero leaked widget markers or LOCALPATH tokens.
        for q in &quiz.questions {
            assert!(!q.question.contains("[[☃"), "Leaked widget marker in {}", q.id);
            assert!(!q.question.contains("LOCALPATH"), "Leaked LOCALPATH in {}", q.id);
        }

        // Radio + Graphie SVG composited label + PNG data URL + progressive hint.
        let r = &quiz.questions[0];
        assert_eq!(r.question_type, "radio");
        assert_eq!(r.correct, vec!["7"]);
        assert_eq!(r.hints, vec!["Check divisors of each choice."]);
        assert_eq!(r.images.len(), 2);
        assert!(r.images[0].starts_with("data:image/svg+xml;base64,"));
        assert!(r.images[1].starts_with("data:image/png;base64,"));

        // Confirm SVG label `π` was composited into the SVG before encoding.
        let composited = composite_graphie_svg(svg, &serde_json::from_str(&svg_data).unwrap());
        assert!(composited.contains("π"));
        assert!(composited.contains("anamnesis-graphie-labels"));

        assert_eq!(quiz.questions[1].question_type, "checkbox");
        assert_eq!(quiz.questions[1].correct, vec!["2", "6"]);
        assert_eq!(quiz.questions[2].question_type, "select");
        assert_eq!(quiz.questions[2].correct, vec!["2x"]);
        assert_eq!(quiz.questions[3].question_type, "numeric");
        assert_eq!(quiz.questions[3].correct, vec!["4.5"]);
        assert_eq!(quiz.questions[3].numeric_tolerance, Some(0.05));
        assert_eq!(quiz.questions[4].question_type, "expression");
        assert_eq!(quiz.questions[4].correct, vec!["(x-1)(x+1)"]);
        assert_eq!(quiz.questions[5].question_type, "grid-radio");
        assert_eq!(quiz.questions[5].rows[0].correct, vec!["1 binary digit"]);
        assert_eq!(quiz.questions[6].question_type, "grid-radio");
        assert_eq!(quiz.questions[6].rows[1].correct, vec!["Irrational"]);
        assert_eq!(quiz.questions[7].question_type, "order");
        assert_eq!(quiz.questions[7].correct, vec!["Step 1", "Step 2", "Step 3"]);
        assert_ne!(quiz.questions[7].options, quiz.questions[7].correct);
    }

    #[test]
    fn unpacks_kolibri_html5_zip_into_self_contained_html() {
        let index = br#"<!doctype html><html><head><link rel="stylesheet" href="app.css"></head><body><img src="logo.png"><script src="main.js"></script></body></html>"#;
        let css = b"body { color: cyan; }";
        let js = b"console.log('ready');";
        let png = b"\x89PNG\r\n\x1a\npng";
        let zip = build_test_zip(&[
            ("app/index.html", index),
            ("app/app.css", css),
            ("app/main.js", js),
            ("app/logo.png", png),
        ]);
        let bundled = unpack_kolibri_html5_zip_to_html(&zip).unwrap();
        assert!(bundled.contains("<style>\nbody { color: cyan; }\n</style>"));
        assert!(bundled.contains("console.log('ready');"));
        assert!(bundled.contains("data:image/png;base64,"));
    }
}
