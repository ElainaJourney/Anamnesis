//! `curriculum.rs` — Canonical Subject Curriculum Frameworks & On-Demand Open Outlines.
//!
//! Serves two complementary roles across all 9 open UDC knowledge wings:
//!   1. **Zero-bloat starter outlines:** Learners can shelve a structured syllabus in one click
//!      (`0 MB` video upfront) and hydrate individual lessons on demand via:
//!      Local P2P Pack Cache → Active Freenet Node → Kolibri Studio Origin (`studio.learningequality.org`).
//!      Khan Academy outlines preserve `CC-BY-NC-SA-4.0` licensing, the required free-availability
//!      notice, and factual non-endorsement attribution.
//!   2. **Reference progression spine for Tier 1 / Tier 2 structuring:** When unstructured local
//!      media (unnumbered videos, PDFs, notes, or flashcards) is imported without a syllabus,
//!      `match_lesson_to_curriculum_stage` and `subject_prototypes_for_udc` align concepts along
//!      established prerequisite order without ever overwriting higher-ranked `tier2`/`tier3`/`user`/`native`
//!      records (`docs/ANALYSIS_TIERS.md`).

use crate::anki_apkg::{SqlVal, SqliteReader};
use crate::classification::{search_udc_catalog, UdcClassification};
use crate::decks::slugify;
use crate::spec::{CourseLesson, CourseManifest, CourseModule, LessonAsset};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

pub const KHAN_ACADEMY_KOLIBRI_CHANNEL_EN: &str = "c9d7f950ab6b5a1199e3d6c10d7f0103";
pub const KOLIBRI_STUDIO_BASE_URL: &str = "https://studio.learningequality.org";
pub const KHAN_ACADEMY_LICENSE: &str = "CC-BY-NC-SA-4.0";
pub const KHAN_ACADEMY_ATTRIBUTION_NOTICE: &str =
    "Note: All Khan Academy content is available for free at www.khanacademy.org";
pub const KHAN_ACADEMY_ATTRIBUTION_URL: &str = "https://www.khanacademy.org";
pub const OPEN_SPINE_LICENSE: &str = "CC-BY-SA-4.0";
pub const MIT_OCW_LICENSE: &str = "CC-BY-NC-SA-4.0";
pub const MIT_OCW_ATTRIBUTION_URL: &str = "https://ocw.mit.edu";
pub const CC_BY_4_LICENSE: &str = "CC-BY-4.0";
pub const BLENDER_STUDIO_URL: &str = "https://video.blender.org";
pub const PHET_BASE_URL: &str = "https://phet.colorado.edu";
pub const OPENSTAX_BASE_URL: &str = "https://openstax.org";
pub const COERLL_DIB_URL: &str = "https://coerll.utexas.edu/dib/";
pub const BLENDER_TOOL_PLUGIN_ID: &str = "org.anamnesis.tool.blender";

#[derive(Debug, Clone)]
pub struct CurriculumTopic {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    pub keywords: &'static [&'static str],
    pub source_url: &'static str,
    /// Optional explicit on-demand origin descriptor (`ia:<id>:<ord>`, `peertube:<host>:<query>`,
    /// `phet:<slug>`, `pdf:<https-url>`, `dib_kap:<n>`). When `None`, falls back to the
    /// framework's `kolibri_channel_id` if present.
    pub media_source: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct CurriculumUnit {
    pub id: &'static str,
    pub stage_index: u8,
    pub family_key: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    pub summary: &'static str,
    pub keywords: &'static [&'static str],
    pub topics: &'static [CurriculumTopic],
}

#[derive(Debug, Clone)]
pub struct CurriculumFramework {
    pub id: &'static str,
    pub title: &'static str,
    pub udc_code: &'static str,
    pub udc_label: &'static str,
    /// `"khan_academy"` | `"mit_ocw"` | `"blender_studio"` | `"phet_colorado"` | `"openstax"` | `"coerll_utexas"` | `"anamnesis_open_spine"`
    pub provider: &'static str,
    pub instructor: &'static str,
    pub license: &'static str,
    pub attribution_notice: &'static str,
    pub attribution_url: &'static str,
    pub kolibri_channel_id: Option<&'static str>,
    pub requires_plugin_id: Option<&'static str>,
    pub summary: &'static str,
    pub units: &'static [CurriculumUnit],
}

impl CurriculumFramework {
    /// True when at least one lesson in this framework has a linked open-origin media download
    /// (Kolibri, Internet Archive MIT OCW, Blender PeerTube, PhET HTML5 lab, or open PDF).
    pub fn has_downloadable_media(&self) -> bool {
        self.kolibri_channel_id.is_some()
            || self
                .units
                .iter()
                .any(|u| u.topics.iter().any(|t| t.media_source.is_some()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurriculumFrameworkSummary {
    pub id: String,
    pub title: String,
    pub udc_code: String,
    pub udc_label: String,
    pub provider: String,
    pub instructor: String,
    pub license: String,
    pub attribution_notice: String,
    pub attribution_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kolibri_channel_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_plugin_id: Option<String>,
    pub summary: String,
    pub unit_count: usize,
    pub topic_count: usize,
    pub has_downloadable_media: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_course_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CurriculumStageMatch {
    pub framework_id: &'static str,
    pub framework_title: &'static str,
    pub family_key: &'static str,
    pub family_title: &'static str,
    pub icon: &'static str,
    pub stage_index: u8,
    pub total_stages: u8,
    pub score: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KolibriResolvedAsset {
    pub node_id: String,
    pub node_title: String,
    pub node_kind: String,
    pub checksum: String,
    pub extension: String,
    pub preset: String,
    pub file_size: u64,
    pub storage_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assessment_item_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node_description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedRemoteAsset {
    /// Local filename written inside the lesson folder (`video.mp4`, `captions.vtt`, `document.pdf`, `simulation.html`).
    pub target_file: String,
    /// Extension used for the content cache in `p2p-packs/` (`mp4`, `vtt`, `pdf`, `html`).
    pub cache_ext: String,
    /// SPEC `LessonAsset.type` (`"video"`, `"captions"`, `"pdf"`, `"simulation"`).
    pub asset_type: String,
    pub download_url: String,
    /// When `true`, downloaded subtitle bytes are `.srt` and must be converted to WebVTT before saving.
    pub is_srt_caption: bool,
}

/// Complete built-in registry of Tier-A open course outlines (Khan Academy, MIT OpenCourseWare,
/// Blender Foundation, PhET Interactive Simulations, OpenStax, COERLL) and universal open subject
/// spines spanning all 9 open UDC wings.
pub fn canonical_curriculum_frameworks() -> &'static [CurriculumFramework] {
    &FRAMEWORKS
}

/// List available curriculum outlines filtered by optional UDC prefix/wing and search text.
/// Enforces religious neutrality: UDC `2*` frameworks are only returned when `udc_filter`
/// explicitly starts with `'2'`.
pub fn list_curriculum_frameworks(
    archive_root: &Path,
    udc_filter: Option<&str>,
    query: Option<&str>,
) -> Vec<CurriculumFrameworkSummary> {
    let udc_trim = udc_filter.map(str::trim).filter(|s| !s.is_empty());
    let explicit_wing2 = udc_trim.is_some_and(|u| u.starts_with('2'));
    let q_low = query
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let mut out = Vec::new();
    for fw in canonical_curriculum_frameworks() {
        // Religious neutrality: never auto-surface Wing 2 outside explicit Wing 2 browsing.
        if fw.udc_code.starts_with('2') && !explicit_wing2 {
            continue;
        }
        if let Some(u) = udc_trim {
            let matches_prefix = fw.udc_code.starts_with(u) || u.starts_with(fw.udc_code);
            let same_wing = u.chars().next() == fw.udc_code.chars().next();
            if u.len() == 1 {
                if !same_wing {
                    continue;
                }
            } else if !matches_prefix {
                continue;
            }
        }
        if let Some(ref q) = q_low {
            let mut hit = fw.title.to_ascii_lowercase().contains(q)
                || fw.summary.to_ascii_lowercase().contains(q)
                || fw.udc_label.to_ascii_lowercase().contains(q)
                || fw.udc_code.to_ascii_lowercase().contains(q)
                || fw.provider.to_ascii_lowercase().contains(q);
            if !hit {
                hit = fw.instructor.to_ascii_lowercase().contains(q)
                    || fw.units.iter().any(|un| {
                        un.title.to_ascii_lowercase().contains(q)
                            || un.keywords.iter().any(|k| k.to_ascii_lowercase().contains(q))
                            || un
                                .topics
                                .iter()
                                .any(|tp| tp.title.to_ascii_lowercase().contains(q))
                    });
            }
            if !hit {
                continue;
            }
        }

        let installed = archive_root
            .join("courses")
            .join(fw.id)
            .join("course.json")
            .is_file()
            .then(|| fw.id.to_string());
        let topic_count: usize = fw.units.iter().map(|u| u.topics.len()).sum();

        out.push(CurriculumFrameworkSummary {
            id: fw.id.to_string(),
            title: fw.title.to_string(),
            udc_code: fw.udc_code.to_string(),
            udc_label: fw.udc_label.to_string(),
            provider: fw.provider.to_string(),
            instructor: fw.instructor.to_string(),
            license: fw.license.to_string(),
            attribution_notice: fw.attribution_notice.to_string(),
            attribution_url: fw.attribution_url.to_string(),
            kolibri_channel_id: fw.kolibri_channel_id.map(str::to_string),
            requires_plugin_id: fw.requires_plugin_id.map(str::to_string),
            summary: fw.summary.to_string(),
            unit_count: fw.units.len(),
            topic_count,
            has_downloadable_media: fw.has_downloadable_media(),
            installed_course_id: installed,
        });
    }
    // Surface full-content Tier-A providers cleanly ahead of generic reference spines.
    out.sort_by(|a, b| {
        let rank = |p: &str| match p {
            "khan_academy" => 0,
            "mit_ocw" => 1,
            "blender_studio" => 2,
            "phet_colorado" => 3,
            "openstax" => 4,
            "coerll_utexas" => 5,
            _ => 6,
        };
        rank(&a.provider)
            .cmp(&rank(&b.provider))
            .then_with(|| a.udc_code.cmp(&b.udc_code))
            .then_with(|| a.title.cmp(&b.title))
    });
    out
}

/// Find a built-in curriculum framework by ID.
pub fn find_curriculum_framework(framework_id: &str) -> Option<&'static CurriculumFramework> {
    let target = framework_id.trim();
    canonical_curriculum_frameworks()
        .iter()
        .find(|fw| fw.id == target)
}

/// Materialize a lightweight SPEC v1.1 course outline (`0 MB` of downloaded video upfront)
/// inside `<archive_root>/courses/<framework_id>/`.
pub fn materialize_curriculum_outline(
    archive_root: &Path,
    framework_id: &str,
    udc_override: Option<&str>,
) -> Result<CourseManifest, String> {
    let fw = find_curriculum_framework(framework_id)
        .ok_or_else(|| format!("Unknown curriculum outline '{}'.", framework_id))?;

    let udc_code = udc_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fw.udc_code);
    let udc_label = search_udc_catalog(udc_code)
        .into_iter()
        .find(|e| e.code == udc_code)
        .map(|e| e.label)
        .unwrap_or_else(|| fw.udc_label.to_string());

    let course_dir = archive_root.join("courses").join(fw.id);
    let existing_manifest_path = course_dir.join("course.json");
    if existing_manifest_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&existing_manifest_path) {
            if let Ok(mut existing) = serde_json::from_str::<CourseManifest>(&raw) {
                if let Some(ov) = udc_override.map(str::trim).filter(|s| !s.is_empty()) {
                    let current = existing
                        .classification
                        .as_ref()
                        .map(|c| c.code.as_str())
                        .unwrap_or("");
                    if current != ov {
                        let ov_label = search_udc_catalog(ov)
                            .into_iter()
                            .find(|e| e.code == ov)
                            .map(|e| e.label)
                            .unwrap_or_else(|| fw.udc_label.to_string());
                        existing.subject = ov_label.clone();
                        existing.classification = Some(UdcClassification {
                            system: "udc".to_string(),
                            code: ov.to_string(),
                            label: ov_label,
                            relations: Vec::new(),
                        });
                        let json = serde_json::to_string_pretty(&existing)
                            .map_err(|e| format!("Failed serializing updated course manifest: {e}"))?;
                        fs::write(&existing_manifest_path, json).map_err(|e| {
                            format!("Failed updating course.json: {e}")
                        })?;
                    }
                }
                return Ok(existing);
            }
        }
    }
    fs::create_dir_all(&course_dir)
        .map_err(|e| format!("Failed creating course directory {}: {e}", course_dir.display()))?;

    let source_platform = match fw.provider {
        "khan_academy" => "khan-academy-outline",
        "mit_ocw" => "mit-ocw-outline",
        "blender_studio" => "blender-studio-outline",
        "phet_colorado" => "phet-labs-outline",
        "openstax" => "openstax-outline",
        "coerll_utexas" => "coerll-outline",
        _ => "anamnesis-open-spine",
    }
    .to_string();
    let instructor = fw.instructor.to_string();

    let mut modules = Vec::with_capacity(fw.units.len());
    let mut course_concepts = Vec::new();
    let mut seen_concepts = HashSet::new();

    for unit in fw.units {
        if seen_concepts.insert(unit.family_key) {
            course_concepts.push(unit.family_key.to_string());
        }
        let mut lessons = Vec::with_capacity(unit.topics.len());
        for topic in unit.topics {
            let lesson_dir = course_dir.join(unit.id).join(topic.id);
            fs::create_dir_all(&lesson_dir).map_err(|e| {
                format!("Failed creating lesson folder {}: {e}", lesson_dir.display())
            })?;

            let mut md = String::new();
            md.push_str(&format!("# {}\n\n", topic.title));
            md.push_str(&format!("**Unit {}:** {}\n\n", unit.stage_index, unit.title));
            md.push_str(&format!("{}\n\n", topic.summary));
            if !topic.keywords.is_empty() {
                md.push_str("## Key Concepts\n\n");
                for kw in topic.keywords {
                    md.push_str(&format!("- {kw}\n"));
                }
                md.push('\n');
            }
            match fw.provider {
                "khan_academy" => {
                    md.push_str("## License & Attribution\n\n");
                    md.push_str(&format!("> **{}**\n", KHAN_ACADEMY_ATTRIBUTION_NOTICE));
                    md.push_str(&format!(
                        "> Sourced from [Khan Academy]({}) under **{}** (Non-Commercial).\n",
                        topic.source_url, KHAN_ACADEMY_LICENSE
                    ));
                    md.push_str("> Independent open-source player — not affiliated with, sponsored, or endorsed by Khan Academy.\n\n");
                    md.push_str(
                        "Use **Download Lesson Media** above to fetch the video & captions on demand (local P2P cache → Freenet → Kolibri Studio origin).\n",
                    );
                }
                "mit_ocw" => {
                    md.push_str("## License & Attribution\n\n");
                    md.push_str(&format!(
                        "> **{}, {}**, Massachusetts Institute of Technology: [MIT OpenCourseWare]({}).\n",
                        fw.instructor, fw.title, topic.source_url
                    ));
                    md.push_str(&format!(
                        "> Licensed under **{}** (Non-Commercial, ShareAlike).\n",
                        fw.license
                    ));
                    md.push_str("> Independent open-source player — not affiliated with, sponsored, or endorsed by MIT or MIT OpenCourseWare.\n\n");
                    md.push_str(
                        "Use **Download Lesson Media** above to fetch the lecture video, captions & notes on demand (local P2P cache → Freenet → Internet Archive `mit_ocw` origin).\n",
                    );
                }
                "blender_studio" => {
                    md.push_str("## License & Attribution\n\n");
                    md.push_str(&format!(
                        "> **{}**, [Blender Foundation]({}) — licensed under **{}**.\n",
                        fw.instructor, topic.source_url, fw.license
                    ));
                    md.push_str("> Optional companion tool plugin: `org.anamnesis.tool.blender`.\n\n");
                    md.push_str(
                        "Use **Download Lesson Media** above to fetch the video & captions on demand (local P2P cache → Freenet → `video.blender.org` PeerTube).\n",
                    );
                }
                "phet_colorado" => {
                    md.push_str("## License & Attribution\n\n");
                    md.push_str(&format!(
                        "> Interactive HTML5 simulation by [PhET Interactive Simulations, University of Colorado Boulder]({}), licensed under **{}**.\n\n",
                        topic.source_url, fw.license
                    ));
                    md.push_str(
                        "Use **Download Lesson Media** above to save the self-contained offline simulation lab (local P2P cache → Freenet → PhET origin) and run it directly inside this lesson.\n",
                    );
                }
                "openstax" => {
                    md.push_str("## License & Attribution\n\n");
                    md.push_str(&format!(
                        "> **{}** — Access for free at [openstax.org]({}). Licensed under **{}** (Rice University).\n\n",
                        fw.title, topic.source_url, fw.license
                    ));
                    md.push_str(
                        "Use **Download Lesson Media** above to fetch the textbook PDF on demand (local P2P cache → Freenet → OpenStax origin) for offline reading & study.\n",
                    );
                }
                "coerll_utexas" => {
                    md.push_str("## License & Attribution\n\n");
                    md.push_str(&format!(
                        "> **{}**, [COERLL — University of Texas at Austin]({}), licensed under **{}**.\n\n",
                        fw.title, topic.source_url, fw.license
                    ));
                    md.push_str(
                        "Use **Download Lesson Media** above to fetch the chapter *Kurs-Paket* PDF workbook on demand (local P2P cache → Freenet → COERLL origin) and practice inline exercises.\n",
                    );
                }
                _ => {
                    md.push_str("## License & Source\n\n");
                    md.push_str(&format!(
                        "Open curriculum outline licensed under **{}**. Add your own local videos, PDFs, or flashcards to this unit anytime, or open the [reference guide]({}).\n",
                        fw.license, topic.source_url
                    ));
                }
            }
            fs::write(lesson_dir.join("lesson.md"), md).map_err(|e| {
                format!("Failed writing lesson notes for '{}': {e}", topic.title)
            })?;

            let mut assets = Vec::new();
            let resolved_src = topic
                .media_source
                .map(str::to_string)
                .or_else(|| fw.kolibri_channel_id.map(|ch| format!("kolibri:{ch}")));
            if let Some(src) = resolved_src {
                let (asset_type, file) = if src.starts_with("phet:") {
                    ("simulation", "simulation.html")
                } else if src.starts_with("pdf:") || src.starts_with("dib_kap:") {
                    ("pdf", "document.pdf")
                } else {
                    ("video", "video.mp4")
                };
                assets.push(LessonAsset {
                    asset_type: asset_type.to_string(),
                    file: file.to_string(),
                    html_file: None,
                    source_platform: Some(src),
                    external_url: Some(topic.source_url.to_string()),
                    status: "outline".to_string(),
                });
            }

            if let Some(ch) = crate::challenges::builtin_challenge_for_topic(fw.id, unit.id, topic.id) {
                if let Ok(ch_json) = serde_json::to_string_pretty(&ch) {
                    let _ = fs::write(lesson_dir.join("challenge.json"), ch_json);
                }
                assets.push(LessonAsset {
                    asset_type: "challenge".to_string(),
                    file: "challenge.json".to_string(),
                    html_file: None,
                    source_platform: Some("anamnesis-builtin-challenge".to_string()),
                    external_url: Some(topic.source_url.to_string()),
                    status: "archived".to_string(),
                });
            }

            lessons.push(CourseLesson {
                id: topic.id.to_string(),
                title: topic.title.to_string(),
                source_url: topic.source_url.to_string(),
                status: String::new(),
                assets,
            });
        }
        modules.push(CourseModule {
            id: unit.id.to_string(),
            title: format!("Unit {}: {}", unit.stage_index, unit.title),
            lessons,
        });
    }

    let requires_plugins = fw
        .requires_plugin_id
        .map(|pid| {
            vec![crate::plugins::PluginDependencyRef {
                id: pid.to_string(),
                min_version: String::new(),
                optional: true,
            }]
        })
        .unwrap_or_default();

    let manifest = CourseManifest {
        schema_version: 1,
        id: fw.id.to_string(),
        title: fw.title.to_string(),
        instructor,
        subject: udc_label.clone(),
        classification: Some(UdcClassification {
            system: "udc".to_string(),
            code: udc_code.to_string(),
            label: udc_label,
            relations: Vec::new(),
        }),
        license: fw.license.to_string(),
        source_platform,
        source_url: fw.attribution_url.to_string(),
        archived_at: crate::events::now_iso(),
        assets: Vec::new(),
        concepts: course_concepts,
        requires_plugins,
        modules,
    };

    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing course outline manifest: {e}"))?;
    fs::write(course_dir.join("course.json"), json)
        .map_err(|e| format!("Failed writing course.json: {e}"))?;
    Ok(manifest)
}

struct CompiledKeyword {
    lower: String,
    has_space: bool,
    len_ge_5: bool,
}

struct CompiledUnit {
    keywords: Vec<CompiledKeyword>,
    topic_keywords: Vec<CompiledKeyword>,
}

struct CompiledFramework {
    fw_idx: usize,
    units: Vec<CompiledUnit>,
}

fn compile_kw_list(raw: &[&str]) -> Vec<CompiledKeyword> {
    raw.iter()
        .map(|kw| {
            let lower = kw.to_lowercase();
            let has_space = lower.contains(' ');
            let len_ge_5 = lower.len() >= 5;
            CompiledKeyword {
                lower,
                has_space,
                len_ge_5,
            }
        })
        .collect()
}

fn compiled_curriculum_frameworks() -> &'static [CompiledFramework] {
    static COMPILED: std::sync::OnceLock<Vec<CompiledFramework>> = std::sync::OnceLock::new();
    COMPILED
        .get_or_init(|| {
            canonical_curriculum_frameworks()
                .iter()
                .enumerate()
                .map(|(fw_idx, fw)| CompiledFramework {
                    fw_idx,
                    units: fw
                        .units
                        .iter()
                        .map(|u| CompiledUnit {
                            keywords: compile_kw_list(u.keywords),
                            topic_keywords: u
                                .topics
                                .iter()
                                .flat_map(|t| compile_kw_list(t.keywords))
                                .collect(),
                        })
                        .collect(),
                })
                .collect()
        })
        .as_slice()
}

/// Match a lesson headline + keywords against the closest canonical subject curriculum stage
/// matching `udc_code`. Used by Tier 1/2 map & analysis passes to order unstructured imports.
pub fn match_lesson_to_curriculum_stage(
    udc_code: &str,
    headline_text: &str,
    keywords: &[String],
) -> Option<CurriculumStageMatch> {
    let udc = udc_code.trim();
    if udc.is_empty() {
        return None;
    }
    let head_low = headline_text.to_lowercase();
    let kw_joined = if keywords.is_empty() {
        String::new()
    } else {
        keywords.join(" ").to_lowercase()
    };
    let head_tokens: HashSet<&str> = head_low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() >= 3)
        .collect();

    let all_fws = canonical_curriculum_frameworks();
    let mut best: Option<(u32, bool, CurriculumStageMatch)> = None;

    for cfw in compiled_curriculum_frameworks() {
        let fw = &all_fws[cfw.fw_idx];
        // Respect religious neutrality outside Wing 2.
        if fw.udc_code.starts_with('2') && !udc.starts_with('2') {
            continue;
        }
        let exact_prefix = crate::classification::matches_udc_branch(udc, fw.udc_code)
            || crate::classification::matches_udc_branch(fw.udc_code, udc);
        if !exact_prefix {
            continue;
        }
        let prefix_bonus: u32 = if udc == fw.udc_code { 3 } else { 2 };
        let total_stages = fw.units.len() as u8;

        for (unit, cunit) in fw.units.iter().zip(cfw.units.iter()) {
            let mut score = 0u32;
            for kw in cunit.keywords.iter().chain(cunit.topic_keywords.iter()) {
                let hit_head = if kw.has_space {
                    head_low.contains(kw.lower.as_str())
                } else {
                    head_tokens.contains(kw.lower.as_str())
                        || (kw.len_ge_5 && head_low.contains(kw.lower.as_str()))
                };
                if hit_head {
                    score = score.saturating_add(4);
                } else if !kw_joined.is_empty() && kw_joined.contains(kw.lower.as_str()) {
                    score = score.saturating_add(2);
                }
            }
            if score < 4 {
                continue;
            }
            let total_score = score.saturating_add(prefix_bonus);
            let replace = match &best {
                None => true,
                Some((bs, bp, prev)) => {
                    total_score > *bs
                        || (total_score == *bs && exact_prefix && !*bp)
                        || (total_score == *bs
                            && exact_prefix == *bp
                            && unit.stage_index < prev.stage_index)
                }
            };
            if replace {
                best = Some((
                    total_score,
                    exact_prefix,
                    CurriculumStageMatch {
                        framework_id: fw.id,
                        framework_title: fw.title,
                        family_key: unit.family_key,
                        family_title: unit.title,
                        icon: unit.icon,
                        stage_index: unit.stage_index,
                        total_stages,
                        score: total_score,
                    },
                ));
            }
        }
    }
    best.map(|(_, _, m)| m)
}

/// Look up `(framework_id, framework_title, stage_index)` for a concept territory `family_key`
/// within `udc_code`, used to project canonical prerequisite edges on the Concept Map.
pub fn framework_stage_order_for_family(
    udc_code: &str,
    family_key: &str,
) -> Option<(&'static str, &'static str, u8)> {
    let udc = udc_code.trim();
    let fk = family_key.trim();
    if udc.is_empty() || fk.is_empty() {
        return None;
    }
    for fw in canonical_curriculum_frameworks() {
        if fw.udc_code.starts_with('2') && !udc.starts_with('2') {
            continue;
        }
        let exact_prefix = crate::classification::matches_udc_branch(udc, fw.udc_code)
            || crate::classification::matches_udc_branch(fw.udc_code, udc);
        if !exact_prefix {
            continue;
        }
        for unit in fw.units {
            if unit.family_key == fk {
                return Some((fw.id, fw.title, unit.stage_index));
            }
        }
    }
    None
}

/// Build semantic prototype descriptors `(family_key, family_title, icon, descriptor)`
/// for Tier 2 embedding snapping on non-language UDC subjects.
pub fn subject_prototypes_for_udc(
    udc_code: &str,
) -> Vec<(&'static str, &'static str, &'static str, String)> {
    let udc = udc_code.trim();
    if udc.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let push_fw = |fw: &'static CurriculumFramework,
                   out: &mut Vec<(&'static str, &'static str, &'static str, String)>,
                   seen: &mut HashSet<&'static str>| {
        for unit in fw.units {
            if !seen.insert(unit.family_key) {
                continue;
            }
            let mut parts: Vec<&str> = Vec::new();
            parts.push(unit.title);
            parts.push(unit.summary);
            parts.extend_from_slice(unit.keywords);
            for tp in unit.topics {
                parts.push(tp.title);
                parts.extend_from_slice(tp.keywords);
            }
            out.push((unit.family_key, unit.title, unit.icon, parts.join(" ")));
        }
    };

    for fw in canonical_curriculum_frameworks() {
        if fw.udc_code.starts_with('2') && !udc.starts_with('2') {
            continue;
        }
        if crate::classification::matches_udc_branch(udc, fw.udc_code)
            || crate::classification::matches_udc_branch(fw.udc_code, udc)
        {
            push_fw(fw, &mut out, &mut seen);
        }
    }
    out
}

/// Validate a 32-char lowercase hex MD5 checksum + safe extension and build the canonical
/// Kolibri Studio content-addressed storage URL.
pub fn kolibri_storage_url(base_url: &str, checksum: &str, extension: &str) -> Option<String> {
    let cs = checksum.trim().to_ascii_lowercase();
    let ext = extension.trim().trim_start_matches('.').to_ascii_lowercase();
    if cs.len() != 32 || !cs.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if ext.is_empty() || ext.len() > 8 || !ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    let clean_base = base_url.trim().trim_end_matches('/');
    if clean_base.is_empty() {
        return None;
    }
    Some(format!(
        "{clean_base}/content/storage/{}/{}/{}.{}",
        &cs[0..1],
        &cs[1..2],
        cs,
        ext
    ))
}

fn col_index(cols: &[String], name: &str) -> Option<usize> {
    cols.iter().position(|c| c.eq_ignore_ascii_case(name))
}

fn tokenize_match_words(raw: &str) -> HashSet<String> {
    slugify(raw)
        .split('-')
        .filter(|w| {
            w.len() >= 3
                && !matches!(
                    *w,
                    "the" | "and" | "for" | "with" | "from" | "into" | "unit" | "lesson" | "intro"
                        | "introduction" | "basics" | "part" | "khan" | "academy"
                )
        })
        .map(String::from)
        .collect()
}

/// Resolve downloadable lesson media (`mp4` / `vtt` / `pdf` / `mp3`) directly from a Kolibri
/// Studio channel `.sqlite3` database using the pure-Rust read-only SQLite B-tree reader.
pub fn resolve_kolibri_lesson_assets_from_sqlite(
    sqlite_bytes: &[u8],
    course_title: &str,
    unit_title: &str,
    lesson_title: &str,
) -> Result<Vec<KolibriResolvedAsset>, String> {
    resolve_kolibri_lesson_assets_with_base(
        sqlite_bytes,
        KOLIBRI_STUDIO_BASE_URL,
        course_title,
        unit_title,
        lesson_title,
    )
}

pub fn resolve_kolibri_lesson_assets_with_base(
    sqlite_bytes: &[u8],
    base_url: &str,
    course_title: &str,
    unit_title: &str,
    lesson_title: &str,
) -> Result<Vec<KolibriResolvedAsset>, String> {
    let reader = SqliteReader::open(sqlite_bytes)?;
    let metas = reader.schema_table_metas();

    let node_meta = metas
        .get("content_contentnode")
        .ok_or_else(|| "Kolibri channel database is missing content_contentnode table.".to_string())?;
    let file_meta = metas
        .get("content_file")
        .ok_or_else(|| "Kolibri channel database is missing content_file table.".to_string())?;
    let local_meta = metas
        .get("content_localfile")
        .ok_or_else(|| "Kolibri channel database is missing content_localfile table.".to_string())?;

    let cn_id = col_index(&node_meta.columns, "id").ok_or("content_contentnode.id missing")?;
    let cn_title =
        col_index(&node_meta.columns, "title").ok_or("content_contentnode.title missing")?;
    let cn_kind =
        col_index(&node_meta.columns, "kind").ok_or("content_contentnode.kind missing")?;
    let cn_desc = col_index(&node_meta.columns, "description");
    let cn_parent = col_index(&node_meta.columns, "parent_id");
    let cn_avail = col_index(&node_meta.columns, "available");

    #[derive(Clone)]
    struct NodeRow {
        id: String,
        title: String,
        description: String,
        kind: String,
        parent_id: String,
    }
    let mut topic_tree: HashMap<String, (String, String)> = HashMap::new();
    let mut candidates: Vec<NodeRow> = Vec::new();
    reader.scan_table(node_meta.root_page, |_rid, cols| {
        let id = cols.get(cn_id).and_then(SqlVal::as_str).unwrap_or("");
        let title = cols.get(cn_title).and_then(SqlVal::as_str).unwrap_or("");
        let kind = cols.get(cn_kind).and_then(SqlVal::as_str).unwrap_or("");
        if id.is_empty() || title.is_empty() {
            return;
        }
        let parent_id = cn_parent
            .and_then(|i| cols.get(i))
            .and_then(SqlVal::as_str)
            .unwrap_or("")
            .to_string();
        if kind.eq_ignore_ascii_case("topic") {
            topic_tree.insert(id.to_string(), (title.to_string(), parent_id));
            return;
        }
        let available = cn_avail
            .and_then(|i| cols.get(i))
            .and_then(SqlVal::as_i64)
            .unwrap_or(1)
            != 0;
        if !available {
            return;
        }
        let k_low = kind.to_ascii_lowercase();
        if matches!(
            k_low.as_str(),
            "video" | "document" | "audio" | "exercise" | "html5"
        ) {
            let description = cn_desc
                .and_then(|i| cols.get(i))
                .and_then(SqlVal::as_str)
                .unwrap_or("")
                .to_string();
            candidates.push(NodeRow {
                id: id.to_string(),
                title: title.to_string(),
                description,
                kind: k_low,
                parent_id,
            });
        }
    });

    // Optional `content_assessmentmetadata` table for ordered Perseus item IDs.
    let mut assessment_items_by_node: HashMap<String, Vec<String>> = HashMap::new();
    if let Some(am_meta) = metas.get("content_assessmentmetadata") {
        if let (Some(am_node), Some(am_ids)) = (
            col_index(&am_meta.columns, "contentnode_id"),
            col_index(&am_meta.columns, "assessment_item_ids"),
        ) {
            reader.scan_table(am_meta.root_page, |_rid, cols| {
                let nid = cols.get(am_node).and_then(SqlVal::as_str).unwrap_or("");
                let raw_ids = cols.get(am_ids).and_then(SqlVal::as_str).unwrap_or("");
                if nid.is_empty() || raw_ids.is_empty() {
                    return;
                }
                if let Ok(parsed) = serde_json::from_str::<Vec<String>>(raw_ids) {
                    if !parsed.is_empty() {
                        assessment_items_by_node.insert(nid.to_string(), parsed);
                    }
                }
            });
        }
    }

    let lesson_tokens = tokenize_match_words(lesson_title);
    let ctx_tokens: HashSet<String> = tokenize_match_words(unit_title)
        .into_iter()
        .chain(tokenize_match_words(course_title))
        .collect();
    let lesson_norm = slugify(lesson_title);

    // Enrich matching with canonical topic & unit keywords when this lesson comes from a
    // built-in framework (e.g. `"1D & 2D Motion Equations"` matching `"Projectile motion"`).
    let mut expected_udc = String::new();
    let mut keyword_tokens: HashSet<String> = HashSet::new();
    let course_norm = slugify(course_title);
    let unit_norm = slugify(unit_title);
    for fw in canonical_curriculum_frameworks() {
        let fw_norm = slugify(fw.title);
        if fw_norm != course_norm
            && !fw_norm.contains(&course_norm)
            && !course_norm.contains(&fw_norm)
        {
            continue;
        }
        if expected_udc.is_empty() {
            expected_udc = fw.udc_code.to_string();
        }
        for u in fw.units {
            let u_norm = slugify(u.title);
            let unit_match = unit_norm.contains(&u_norm) || u_norm.contains(&unit_norm);
            for tp in u.topics {
                let t_norm = slugify(tp.title);
                if t_norm == lesson_norm
                    || (!lesson_norm.is_empty()
                        && (t_norm.contains(&lesson_norm) || lesson_norm.contains(&t_norm)))
                {
                    for kw in tp.keywords {
                        keyword_tokens.extend(tokenize_match_words(kw));
                    }
                    if unit_match {
                        for kw in u.keywords {
                            keyword_tokens.extend(tokenize_match_words(kw));
                        }
                    }
                }
            }
        }
    }
    if expected_udc.is_empty() {
        let ct_low = course_title.to_ascii_lowercase();
        if ct_low.contains("computer science")
            || ct_low.contains("programming")
            || ct_low.contains("html")
            || ct_low.contains("sql")
            || ct_low.contains("javascript")
        {
            expected_udc = "004".to_string();
        } else if ct_low.contains("math")
            || ct_low.contains("algebra")
            || ct_low.contains("calculus")
            || ct_low.contains("geometry")
            || ct_low.contains("statistic")
        {
            expected_udc = "51".to_string();
        } else if ct_low.contains("physics") {
            expected_udc = "53".to_string();
        } else if ct_low.contains("chemistry") {
            expected_udc = "54".to_string();
        } else if ct_low.contains("biology") {
            expected_udc = "57".to_string();
        } else if ct_low.contains("economics") || ct_low.contains("finance") {
            expected_udc = "33".to_string();
        }
    }

    let is_generic_kolibri_token = |t: &str| -> bool {
        matches!(
            t,
            "numbers" | "number" | "base" | "bases" | "systems" | "system" | "models" | "model"
                | "problems" | "problem" | "practice" | "review" | "intro" | "introduction"
                | "foundations" | "foundation" | "basics" | "basic" | "concepts" | "concept"
                | "unit" | "quiz" | "test" | "values" | "value" | "data" | "form" | "forms"
        )
    };

    let node_matches_expected_domain = |start_parent: &str, node_title: &str| -> bool {
        if expected_udc.is_empty() || topic_tree.is_empty() {
            return true;
        }
        let mut ancestors: Vec<String> = Vec::new();
        let mut cur = start_parent;
        for _ in 0..14 {
            let Some((ptitle, next_parent)) = topic_tree.get(cur) else {
                break;
            };
            ancestors.push(ptitle.to_ascii_lowercase());
            if next_parent.is_empty() || next_parent == cur {
                break;
            }
            cur = next_parent;
        }
        if ancestors.is_empty() {
            return true;
        }
        let joined = format!("{} | {}", ancestors.join(" | "), node_title.to_ascii_lowercase());
        let has_computing = [
            "computing",
            "computer science",
            "computer programming",
            "ap®︎ computer science",
            "ap computer science",
            "hour of code",
            "pixar in a box",
            "code.org",
            "cryptography",
            "algorithms",
            "internet",
            "computers",
        ]
        .iter()
        .any(|k| ancestors.iter().any(|a| a.contains(k)));
        let has_math = [
            "math",
            "arithmetic",
            "pre-algebra",
            "algebra",
            "geometry",
            "trigonometry",
            "precalculus",
            "calculus",
            "statistics",
            "differential equations",
            "linear algebra",
            "early math",
            "grade",
        ]
        .iter()
        .any(|k| ancestors.iter().any(|a| a.contains(k)));
        let has_science = [
            "science",
            "physics",
            "chemistry",
            "biology",
            "cosmology",
            "astronomy",
            "earth",
            "electrical engineering",
            "organic chemistry",
            "health and medicine",
        ]
        .iter()
        .any(|k| ancestors.iter().any(|a| a.contains(k)));
        let has_economics = [
            "economics",
            "finance",
            "macroeconomics",
            "microeconomics",
            "capital markets",
        ]
        .iter()
        .any(|k| ancestors.iter().any(|a| a.contains(k)));
        let has_humanities = [
            "humanities",
            "arts and humanities",
            "history",
            "government",
            "civics",
            "art history",
            "us history",
            "world history",
            "grammar",
            "reading",
        ]
        .iter()
        .any(|k| ancestors.iter().any(|a| a.contains(k)));

        if expected_udc.starts_with("004") {
            let has_non_ee_science = has_science
                && !ancestors.iter().any(|a| a.contains("electrical engineering"));
            has_computing && !has_math && !has_economics && !has_humanities && !has_non_ee_science
        } else if expected_udc.starts_with("51") {
            has_math && !has_computing && !has_humanities && !has_economics
        } else if expected_udc.starts_with("52")
            || expected_udc.starts_with("53")
            || expected_udc.starts_with("54")
            || expected_udc.starts_with("55")
            || expected_udc.starts_with("57")
            || expected_udc.starts_with("61")
            || expected_udc.starts_with("621.3")
        {
            if !has_science {
                return false;
            }
            if expected_udc.starts_with("53") {
                return !joined.contains("biology") && !joined.contains("organic chemistry");
            }
            if expected_udc.starts_with("54") {
                return !joined.contains("biology") && !joined.contains("cosmology");
            }
            if expected_udc.starts_with("57") {
                return !joined.contains("physics") && !joined.contains("cosmology");
            }
            true
        } else if expected_udc.starts_with("33") {
            has_economics
        } else if expected_udc.starts_with("342")
            || expected_udc.starts_with('7')
            || expected_udc.starts_with('8')
            || expected_udc.starts_with('9')
        {
            has_humanities && !has_math && !has_computing && !has_science
        } else {
            true
        }
    };

    let ancestor_context_score = |start_parent: &str| -> i32 {
        let mut cur = start_parent;
        let mut total = 0i32;
        for _ in 0..5 {
            let Some((ptitle, next_parent)) = topic_tree.get(cur) else {
                break;
            };
            let ptoks = tokenize_match_words(ptitle);
            total += ctx_tokens.intersection(&ptoks).count() as i32;
            if next_parent.is_empty() || next_parent == cur {
                break;
            }
            cur = next_parent;
        }
        total
    };

    let has_specific_overlap = |node: &NodeRow| -> bool {
        let nt = tokenize_match_words(&node.title);
        lesson_tokens
            .iter()
            .chain(keyword_tokens.iter())
            .any(|t| !is_generic_kolibri_token(t) && nt.contains(t))
    };

    let score_node = |node: &NodeRow| -> i32 {
        let nt = tokenize_match_words(&node.title);
        let title_overlap = lesson_tokens.intersection(&nt).count() as i32;
        let kw_overlap = keyword_tokens.intersection(&nt).count() as i32;
        let node_norm = slugify(&node.title);
        let exact_bonus = if !lesson_norm.is_empty() && node_norm == lesson_norm {
            10
        } else if !lesson_norm.is_empty()
            && (node_norm.contains(&lesson_norm) || lesson_norm.contains(&node_norm))
        {
            4
        } else {
            0
        };
        if title_overlap == 0 && kw_overlap == 0 && exact_bonus == 0 {
            return 0;
        }
        let parent_bonus = ancestor_context_score(&node.parent_id);
        let kind_bonus = match node.kind.as_str() {
            "video" => 3,
            "html5" => 2,
            "exercise" => 1,
            _ => 0,
        };
        title_overlap * 4 + kw_overlap * 2 + exact_bonus + parent_bonus * 2 + kind_bonus
    };

    // 0. Hard top-level Kolibri domain isolation BEFORE scoring any candidate node.
    candidates.retain(|node| node_matches_expected_domain(&node.parent_id, &node.title));

    // 1. Pick top instructional media node (video / audio / document / html5).
    let mut best_media: Option<(i32, NodeRow)> = None;
    let mut scored_exercises: Vec<(i32, NodeRow)> = Vec::new();
    for node in candidates {
        let sc = score_node(&node);
        if node.kind == "exercise" {
            if sc > 0 {
                scored_exercises.push((sc, node));
            } else {
                // Keep reference for same-parent companion check below.
                scored_exercises.push((0, node));
            }
        } else if sc > 0 && best_media.as_ref().is_none_or(|(bs, _)| sc > *bs) {
            best_media = Some((sc, node));
        }
    }

    let mut chosen_nodes: Vec<NodeRow> = Vec::new();
    let media_parent_id = best_media.as_ref().map(|(_, n)| n.parent_id.clone());
    if let Some((_, media_node)) = best_media {
        chosen_nodes.push(media_node);
    }

    // 2. Attach up to 2 companion Perseus exercises (directly matched with specific subject
    //    terms and sc >= 8, OR sharing the matched video's exact parent topic).
    scored_exercises.retain(|(sc, ex)| {
        let shares_parent = media_parent_id
            .as_ref()
            .is_some_and(|mp| !mp.is_empty() && *mp == ex.parent_id);
        shares_parent || (*sc >= 8 && has_specific_overlap(ex))
    });
    scored_exercises.sort_by(|(a_sc, a_n), (b_sc, b_n)| {
        let a_sib = media_parent_id
            .as_ref()
            .is_some_and(|mp| !mp.is_empty() && *mp == a_n.parent_id);
        let b_sib = media_parent_id
            .as_ref()
            .is_some_and(|mp| !mp.is_empty() && *mp == b_n.parent_id);
        b_sib
            .cmp(&a_sib)
            .then_with(|| b_sc.cmp(a_sc))
            .then_with(|| a_n.title.cmp(&b_n.title))
    });
    for (_, ex) in scored_exercises.into_iter().take(2) {
        if !chosen_nodes.iter().any(|c| c.id == ex.id) {
            chosen_nodes.push(ex);
        }
    }

    if chosen_nodes.is_empty() {
        return Ok(Vec::new());
    }

    let chosen_map: HashMap<String, &NodeRow> =
        chosen_nodes.iter().map(|n| (n.id.clone(), n)).collect();

    let lf_id = col_index(&local_meta.columns, "id").ok_or("content_localfile.id missing")?;
    let lf_ext = col_index(&local_meta.columns, "extension")
        .ok_or("content_localfile.extension missing")?;
    let lf_size = col_index(&local_meta.columns, "file_size");

    let cf_node =
        col_index(&file_meta.columns, "contentnode_id").ok_or("content_file.contentnode_id missing")?;
    let cf_local =
        col_index(&file_meta.columns, "local_file_id").ok_or("content_file.local_file_id missing")?;
    let cf_preset = col_index(&file_meta.columns, "preset");
    let cf_thumb = col_index(&file_meta.columns, "thumbnail");
    let cf_size = col_index(&file_meta.columns, "file_size");

    struct FileLink {
        node_id: String,
        local_id: String,
        preset: String,
        file_size: u64,
    }
    let mut links: Vec<FileLink> = Vec::new();
    reader.scan_table(file_meta.root_page, |_rid, cols| {
        let nid = cols.get(cf_node).and_then(SqlVal::as_str).unwrap_or("");
        if !chosen_map.contains_key(nid) {
            return;
        }
        let is_thumb = cf_thumb
            .and_then(|i| cols.get(i))
            .and_then(SqlVal::as_i64)
            .unwrap_or(0)
            != 0;
        let preset = cf_preset
            .and_then(|i| cols.get(i))
            .and_then(SqlVal::as_str)
            .unwrap_or("")
            .to_string();
        if is_thumb || preset.eq_ignore_ascii_case("thumbnail") {
            return;
        }
        let local_id = cols.get(cf_local).and_then(SqlVal::as_str).unwrap_or("");
        if local_id.is_empty() {
            return;
        }
        let file_size = cf_size
            .and_then(|i| cols.get(i))
            .and_then(SqlVal::as_i64)
            .unwrap_or(0)
            .max(0) as u64;
        links.push(FileLink {
            node_id: nid.to_string(),
            local_id: local_id.to_string(),
            preset,
            file_size,
        });
    });

    if links.is_empty() {
        return Ok(Vec::new());
    }
    let wanted_ids: HashSet<String> = links.iter().map(|l| l.local_id.clone()).collect();
    let mut local_info: HashMap<String, (String, u64)> = HashMap::new();
    reader.scan_table(local_meta.root_page, |_rid, cols| {
        let id = cols.get(lf_id).and_then(SqlVal::as_str).unwrap_or("");
        if !wanted_ids.contains(id) {
            return;
        }
        let ext = cols
            .get(lf_ext)
            .and_then(SqlVal::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let sz = lf_size
            .and_then(|i| cols.get(i))
            .and_then(SqlVal::as_i64)
            .unwrap_or(0)
            .max(0) as u64;
        local_info.insert(id.to_string(), (ext, sz));
    });

    let mut resolved = Vec::new();
    for link in links {
        let Some(matched_node) = chosen_map.get(&link.node_id) else {
            continue;
        };
        let Some((ext, lf_sz)) = local_info.get(&link.local_id) else {
            continue;
        };
        if !matches!(
            ext.as_str(),
            "mp4" | "webm" | "vtt" | "pdf" | "mp3" | "m4a" | "perseus" | "zip"
        ) {
            continue;
        }
        let Some(url) = kolibri_storage_url(base_url, &link.local_id, ext) else {
            continue;
        };
        let item_ids = assessment_items_by_node
            .get(&matched_node.id)
            .cloned()
            .unwrap_or_default();
        resolved.push(KolibriResolvedAsset {
            node_id: matched_node.id.clone(),
            node_title: matched_node.title.clone(),
            node_kind: matched_node.kind.clone(),
            checksum: link.local_id,
            extension: ext.clone(),
            preset: link.preset,
            file_size: if link.file_size > 0 { link.file_size } else { *lf_sz },
            storage_url: url,
            assessment_item_ids: item_ids,
            node_description: matched_node.description.clone(),
        });
    }
    // Prefer low_res/standard video first (fast download, gentle on peer bandwidth),
    // followed by captions, Perseus exercises, HTML5 interactive apps, PDFs, and audio.
    resolved.sort_by_key(|a| match a.extension.as_str() {
        "mp4" | "webm" => {
            if a.preset.contains("low") {
                0
            } else {
                1
            }
        }
        "vtt" => 2,
        "perseus" => 3,
        "zip" => 4,
        "pdf" => 5,
        _ => 6,
    });
    Ok(resolved)
}

/// Actionable, explainable complementary course suggestion surfaced when a learner struggles,
/// has a gap in their shelved courses, is finishing their current course, or has a clean adjacent
/// branch path to explore.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ComplementaryCourseSuggestion {
    pub framework_id: String,
    pub title: String,
    pub provider: String,
    pub instructor: String,
    pub license: String,
    pub udc_code: String,
    pub udc_label: String,
    pub unit_count: usize,
    pub topic_count: usize,
    pub has_downloadable_media: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires_plugin_id: Option<String>,
    /// `"struggle_support"` | `"gap_fill"` | `"course_ending"` | `"branch_off"`
    pub reason_kind: String,
    pub reason_badge: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor_course_id: Option<String>,
    #[serde(default)]
    pub matched_concepts: Vec<String>,
    pub score: i32,
}

#[derive(Clone, Copy)]
struct BranchPathRule {
    anchor_udc_or_id: &'static str,
    target_framework_id: &'static str,
    blurb: &'static str,
}

/// Curated next-step follow-up courses when a learner is finishing an active course.
const CURATED_NEXT_COURSES: &[BranchPathRule] = &[
    BranchPathRule {
        anchor_udc_or_id: "ka-computer-science",
        target_framework_id: "mit-6-006-algorithms",
        blurb: "natural next step with full MIT lectures on trees, graphs, and dynamic programming",
    },
    BranchPathRule {
        anchor_udc_or_id: "mit-6-0001-python",
        target_framework_id: "mit-6-006-algorithms",
        blurb: "direct MIT follow-up applying Python to data structures, graphs, and dynamic programming",
    },
    BranchPathRule {
        anchor_udc_or_id: "blender-fundamentals",
        target_framework_id: "blender-geometry-nodes",
        blurb: "builds directly on Blender Fundamentals with procedural modeling and instancing",
    },
    BranchPathRule {
        anchor_udc_or_id: "blender-geometry-nodes",
        target_framework_id: "blender-scripting-for-artists",
        blurb: "extends procedural workflows into custom Python operators and reusable add-ons",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-arithmetic",
        target_framework_id: "ka-algebra-foundations",
        blurb: "continues straight from arithmetic foundations into expressions, lines, and quadratics",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-algebra-foundations",
        target_framework_id: "ka-geometry",
        blurb: "pairs Algebra 1 with visual reasoning, congruence, and spatial proof",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-algebra2-precalculus",
        target_framework_id: "ka-calculus",
        blurb: "natural continuation from trigonometry and exponentials into limits and derivatives",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-calculus",
        target_framework_id: "mit-18-02sc-multivariable",
        blurb: "continues straight from single-variable calculus into 3D vectors, gradients, and flux",
    },
    BranchPathRule {
        anchor_udc_or_id: "mit-18-01sc-calculus",
        target_framework_id: "mit-18-02sc-multivariable",
        blurb: "direct MIT OCW Scholar continuation into multivariable calculus",
    },
    BranchPathRule {
        anchor_udc_or_id: "mit-18-02sc-multivariable",
        target_framework_id: "mit-18-06sc-linear-algebra",
        blurb: "deepens vector spaces into Prof. Gilbert Strang's matrices, least squares, and SVD",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-physics",
        target_framework_id: "mit-8-01-mechanics",
        blurb: "steps up to calculus-based MIT Classical Mechanics lectures and problem sets",
    },
    BranchPathRule {
        anchor_udc_or_id: "mit-8-01-mechanics",
        target_framework_id: "mit-8-04-quantum",
        blurb: "advances from classical mechanics into superposition, Schrödinger, and tunneling",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-chemistry",
        target_framework_id: "mit-5-111-chemistry",
        blurb: "continues into university-depth MIT orbitals, bonding, and thermodynamics",
    },
    BranchPathRule {
        anchor_udc_or_id: "ka-biology-ecology",
        target_framework_id: "mit-7-016-biology",
        blurb: "advances into MIT molecular biology, enzyme catalysis, and genetics",
    },
    BranchPathRule {
        anchor_udc_or_id: "811.112.2",
        target_framework_id: "coerll-deutsch-im-blick",
        blurb: "adds downloadable German chapter PDF workbooks for structured reading and practice",
    },
];

/// Curated adjacent side-expedition paths that branch cleanly off a learner's active subject.
const ADJACENT_BRANCH_PATHS: &[BranchPathRule] = &[
    BranchPathRule {
        anchor_udc_or_id: "004.43",
        target_framework_id: "mit-6-006-algorithms",
        blurb: "turn Python fluency into data structures, graph search, and algorithmic problem solving",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.43",
        target_framework_id: "blender-scripting-for-artists",
        blurb: "apply Python creatively to automate 3D scenes and author Blender add-ons",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.021",
        target_framework_id: "ka-html-css-web",
        blurb: "pair CS fundamentals with live HTML & CSS webpage building challenges",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.021",
        target_framework_id: "ka-sql-databases",
        blurb: "master relational queries, aggregation, and joins with interactive SQL challenges",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.021",
        target_framework_id: "mit-6-0001-python",
        blurb: "practice algorithms hands-on through MIT's Python foundations lectures",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.021",
        target_framework_id: "ka-linear-algebra-diffeq",
        blurb: "unlock graphics, simulations, and data science with vectors and matrices",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.92",
        target_framework_id: "blender-geometry-nodes",
        blurb: "branch from manual modeling into procedural node graphs and instancing",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.92",
        target_framework_id: "blender-scripting-for-artists",
        blurb: "branch into Python scripting to build custom Blender operators and tools",
    },
    BranchPathRule {
        anchor_udc_or_id: "004.92",
        target_framework_id: "blender-grease-pencil-story",
        blurb: "explore expressive 2D/3D storyboarding and animatics inside Blender",
    },
    BranchPathRule {
        anchor_udc_or_id: "791",
        target_framework_id: "blender-grease-pencil-story",
        blurb: "storyboard camera lenses and shots interactively in 3D space with Grease Pencil",
    },
    BranchPathRule {
        anchor_udc_or_id: "517.2",
        target_framework_id: "mit-18-02sc-multivariable",
        blurb: "extend derivatives and integrals into 3D surfaces, gradients, and vector fields",
    },
    BranchPathRule {
        anchor_udc_or_id: "517.2",
        target_framework_id: "mit-18-06sc-linear-algebra",
        blurb: "pair calculus with matrices, eigenvalues, and least-squares geometry",
    },
    BranchPathRule {
        anchor_udc_or_id: "517.2",
        target_framework_id: "mit-8-01-mechanics",
        blurb: "see calculus come alive in motion, energy, and orbital mechanics",
    },
    BranchPathRule {
        anchor_udc_or_id: "53",
        target_framework_id: "mit-8-04-quantum",
        blurb: "branch into superposition, wavefunctions, and quantum tunneling",
    },
    BranchPathRule {
        anchor_udc_or_id: "53",
        target_framework_id: "openstax-astronomy",
        blurb: "connect physics laws directly to stars, exoplanets, and cosmology",
    },
    BranchPathRule {
        anchor_udc_or_id: "54",
        target_framework_id: "mit-7-016-biology",
        blurb: "follow molecular bonds straight into proteins, enzymes, and DNA",
    },
    BranchPathRule {
        anchor_udc_or_id: "57",
        target_framework_id: "openstax-anatomy-physiology",
        blurb: "zoom from cells and genetics up into whole-body human physiology",
    },
    BranchPathRule {
        anchor_udc_or_id: "811",
        target_framework_id: "mit-24-900-linguistics",
        blurb: "discover universal sound systems, morphology, and syntax behind every language",
    },
    BranchPathRule {
        anchor_udc_or_id: "811",
        target_framework_id: "ka-grammar-reading",
        blurb: "sharpen sentence clarity, punctuation, and close reading alongside language study",
    },
    BranchPathRule {
        anchor_udc_or_id: "33",
        target_framework_id: "ka-civics-government",
        blurb: "connect economic policy directly to institutions, rights, and civic organizing",
    },
    BranchPathRule {
        anchor_udc_or_id: "33",
        target_framework_id: "ka-world-history",
        blurb: "trace how trade networks, labor, and industrialization shaped modern systems",
    },
    BranchPathRule {
        anchor_udc_or_id: "159.9",
        target_framework_id: "mit-9-00sc-psychology",
        blurb: "explore brain science, memory, and perception through MIT lectures",
    },
    BranchPathRule {
        anchor_udc_or_id: "159.9",
        target_framework_id: "ka-statistics-probability",
        blurb: "strengthen experimental evidence reading with probability and inference",
    },
    BranchPathRule {
        anchor_udc_or_id: "16",
        target_framework_id: "mit-9-00sc-psychology",
        blurb: "pair formal logic and epistemology with how human attention and memory actually work",
    },
];

fn friendly_provider_name(provider: &str) -> &'static str {
    match provider {
        "khan_academy" => "Khan Academy",
        "mit_ocw" => "MIT OpenCourseWare",
        "blender_studio" => "Blender Foundation",
        "phet_colorado" => "PhET Interactive Labs",
        "openstax" => "OpenStax",
        "coerll_utexas" => "COERLL UT Austin",
        _ => "Open Course",
    }
}

fn provider_modality_hint(provider: &str) -> &'static str {
    match provider {
        "phet_colorado" => "hands-on interactive offline HTML5 labs",
        "coerll_utexas" => "downloadable PDF chapter workbooks",
        "openstax" => "a peer-reviewed open textbook",
        "blender_studio" => "official step-by-step Blender video lessons",
        "mit_ocw" => "full university video lectures & notes",
        "khan_academy" => "concise, intuitive visual walkthroughs",
        _ => "structured open lessons",
    }
}

fn framework_udc_compatible_with_anchor(anchor_udc: &str, fw_udc: &str) -> bool {
    if fw_udc.starts_with("811.") {
        return crate::classification::matches_udc_branch(anchor_udc, fw_udc);
    }
    crate::classification::matches_udc_branch(anchor_udc, fw_udc)
        || crate::classification::matches_udc_branch(fw_udc, anchor_udc)
}

fn format_topic_list(titles: &[String]) -> String {
    match titles.len() {
        0 => String::new(),
        1 => titles[0].clone(),
        2 => format!("{} and {}", titles[0], titles[1]),
        _ => format!("{}, {}, and {}", titles[0], titles[1], titles[2]),
    }
}

/// Deterministic, BKT/progress-aware complementary course recommender.
///
/// Evaluates shelved courses (or flashcard decks when no courses are shelved yet) and
/// surfaces unshelved Tier-A open courses for four real situations:
///   1. `"struggle_support"` — weak BKT mastery, low quiz score, or repeated failed reviews
///      mapped to a fresh teaching angle/modality (e.g. PhET lab, COERLL workbook, Khan, MIT).
///   2. `"course_ending"` — active course is >=65% done (or <=2 lessons left).
///   3. `"gap_fill"` — missing prerequisite/core units or missing lab/workbook modality in UDC.
///   4. `"branch_off"` — clean adjacent side-expedition paths connected to the active subject.
///
/// Strictly enforces religious neutrality (Wing `2` only appears during explicit Wing `2`
/// study) and language boundaries (never cross-suggests unrelated `811.*` languages).
pub fn recommend_complementary_courses(
    archive_root: &Path,
    user_state_root: &Path,
    focus_course_id: Option<&str>,
    udc_filter: Option<&str>,
    limit: usize,
) -> Vec<ComplementaryCourseSuggestion> {
    if limit == 0 {
        return Vec::new();
    }

    let courses = crate::spec::scan_courses(archive_root).unwrap_or_default();
    let events = crate::events::load_events(user_state_root).unwrap_or_default();
    let bkt_states = crate::classical_ml::derive_bkt_mastery(&events);
    let analysis = crate::analysis::load_library_analysis(archive_root);
    let loaded_decks = crate::expedition::load_all_decks(archive_root, user_state_root);

    if courses.is_empty() && loaded_decks.is_empty() {
        return Vec::new();
    }

    let shelved_ids: HashSet<String> = courses.iter().map(|c| c.id.clone()).collect();
    let shelved_titles: HashSet<String> = courses
        .iter()
        .map(|c| c.title.trim().to_ascii_lowercase())
        .collect();

    let udc_trim = udc_filter.map(str::trim).filter(|s| !s.is_empty());
    let focus_trim = focus_course_id.map(str::trim).filter(|s| !s.is_empty());
    let focus_udc: Option<String> = focus_trim.and_then(|fid| {
        courses
            .iter()
            .find(|c| c.id == fid)
            .and_then(|c| c.classification.as_ref().map(|cl| cl.code.clone()))
    });

    let allow_wing2 = udc_trim.is_some_and(|u| u.starts_with('2'))
        || focus_udc.as_deref().is_some_and(|u| u.starts_with('2'));

    let mut label_lookup: HashMap<(String, String, String), (String, String)> = HashMap::new();
    let mut kw_lookup: HashMap<(String, String, String), Vec<String>> = HashMap::new();
    if let Some(ref an) = analysis {
        for lbl in &an.lesson_concept_labels {
            label_lookup.insert(
                (lbl.course_id.clone(), lbl.module_id.clone(), lbl.lesson_id.clone()),
                (lbl.family_key.clone(), lbl.family_title.clone()),
            );
        }
        for lk in &an.lesson_keywords {
            kw_lookup.insert(
                (lk.course_id.clone(), lk.module_id.clone(), lk.lesson_id.clone()),
                lk.keywords.clone(),
            );
        }
    }

    struct AnchorProfile {
        course_id: Option<String>,
        title: String,
        udc_code: String,
        source_platform: String,
        provider_guess: String,
        live_lessons: usize,
        done_lessons: usize,
        is_ending: bool,
        covered_families: HashSet<String>,
        max_stage_in_branch: u8,
        struggling_families: HashMap<String, String>,
    }

    let infer_provider = |c: &CourseManifest| -> String {
        let p = c.source_platform.to_ascii_lowercase();
        if p.contains("khan") {
            "khan_academy"
        } else if p.contains("mit-ocw") {
            "mit_ocw"
        } else if p.contains("blender-studio") {
            "blender_studio"
        } else if p.contains("phet") {
            "phet_colorado"
        } else if p.contains("openstax") {
            "openstax"
        } else if p.contains("coerll") {
            "coerll_utexas"
        } else {
            "external"
        }
        .to_string()
    };

    let lang_pack_cache: std::cell::RefCell<
        HashMap<String, Option<crate::lang_pack::LanguagePack>>,
    > = std::cell::RefCell::new(HashMap::new());

    let resolve_lesson_family = |course: &CourseManifest,
                                 udc: &str,
                                 mod_id: &str,
                                 les: &CourseLesson|
     -> Option<(String, String, u8)> {
        if let Some(fw) = find_curriculum_framework(&course.id) {
            if let Some(unit) = fw.units.iter().find(|u| u.id == mod_id) {
                return Some((
                    unit.family_key.to_string(),
                    unit.title.to_string(),
                    unit.stage_index,
                ));
            }
        }
        let lkey = (course.id.clone(), mod_id.to_string(), les.id.clone());
        if let Some((fk, ft)) = label_lookup.get(&lkey) {
            let st = framework_stage_order_for_family(udc, fk)
                .map(|(_, _, idx)| idx)
                .unwrap_or(1);
            return Some((fk.clone(), ft.clone(), st));
        }
        if udc.starts_with('8') {
            let mut cache = lang_pack_cache.borrow_mut();
            let lp_opt = cache
                .entry(udc.to_string())
                .or_insert_with(|| crate::lang_pack::load_language_pack_for_udc(archive_root, udc));
            if let Some(lp) = lp_opt.as_ref() {
                let tags = lp.match_concepts(&les.title, "");
                for tag in tags {
                    if let Some((fk, ft, _, _, band)) =
                        crate::expedition::map_pack_concept_to_family(&tag)
                    {
                        return Some((fk.to_string(), ft.to_string(), band.saturating_add(1)));
                    }
                }
            }
        }
        let lkws = kw_lookup.get(&lkey).map(Vec::as_slice).unwrap_or(&[]);
        match_lesson_to_curriculum_stage(udc, &les.title, lkws)
            .map(|m| (m.family_key.to_string(), m.family_title.to_string(), m.stage_index))
    };

    // Count failed evaluations per `(course_id, lesson_id)`.
    let mut failed_evals_by_lesson: HashMap<(String, String), usize> = HashMap::new();
    for ev in &events {
        let Some(cid) = ev.target.course_id.as_deref() else {
            continue;
        };
        let Some(lid) = ev.target.lesson_id.as_deref() else {
            continue;
        };
        let fails = ev
            .evaluations
            .iter()
            .filter(|e| {
                e.fsrs_rating.is_some_and(|r| r <= 2) || e.outcome.eq_ignore_ascii_case("fail")
            })
            .count();
        if fails > 0 {
            *failed_evals_by_lesson
                .entry((cid.to_string(), lid.to_string()))
                .or_default() += fails;
        }
    }

    let mut anchors: Vec<AnchorProfile> = Vec::new();
    let candidate_courses: Vec<&CourseManifest> = if let Some(fid) = focus_trim {
        courses.iter().filter(|c| c.id == fid).collect()
    } else if let Some(u) = udc_trim {
        courses
            .iter()
            .filter(|c| {
                c.classification.as_ref().is_some_and(|cl| {
                    if u.len() == 1 {
                        cl.code.starts_with(u)
                    } else {
                        crate::classification::matches_udc_branch(&cl.code, u)
                            || crate::classification::matches_udc_branch(u, &cl.code)
                    }
                })
            })
            .collect()
    } else {
        courses.iter().collect()
    };

    for course in candidate_courses {
        let udc = course
            .classification
            .as_ref()
            .map(|cl| cl.code.trim().to_string())
            .unwrap_or_default();
        if udc.is_empty() {
            continue;
        }
        let progress = crate::events::compute_course_progress(&events, &course.id);
        let done_tokens: HashSet<String> = progress
            .completed_lessons
            .iter()
            .cloned()
            .collect();

        let mut live_lessons = 0usize;
        let mut done_lessons = 0usize;
        let mut covered_families: HashSet<String> = HashSet::new();
        let mut max_stage_in_branch = 0u8;
        let mut struggling_families: HashMap<String, String> = HashMap::new();

        for mo in &course.modules {
            for les in &mo.lessons {
                if les.is_removed() {
                    continue;
                }
                live_lessons += 1;
                let full_id = format!("{}/{}", mo.id, les.id);
                let title_tok = format!("title:{}", les.title.trim().to_lowercase());
                let is_done = done_tokens.contains(&full_id)
                    || done_tokens.contains(&les.id)
                    || (!les.source_url.is_empty() && done_tokens.contains(les.source_url.trim()))
                    || done_tokens.contains(&title_tok);
                if is_done {
                    done_lessons += 1;
                }

                let fam = resolve_lesson_family(course, &udc, &mo.id, les);
                if let Some((ref fk, _, st)) = fam {
                    covered_families.insert(fk.clone());
                    max_stage_in_branch = max_stage_in_branch.max(st);
                }

                // Struggle signal 1: low best quiz score (<65% or <0.65).
                let quiz_score = progress
                    .best_quiz_scores
                    .get(&full_id)
                    .or_else(|| progress.best_quiz_scores.get(&les.id))
                    .copied();
                let low_quiz = quiz_score.is_some_and(|s| {
                    if s <= 1.0 {
                        s < 0.65
                    } else {
                        s < 65.0
                    }
                });

                // Struggle signal 2: >=2 failed evaluations targeting this lesson.
                let fail_count = failed_evals_by_lesson
                    .get(&(course.id.clone(), full_id.clone()))
                    .copied()
                    .unwrap_or(0)
                    + failed_evals_by_lesson
                        .get(&(course.id.clone(), les.id.clone()))
                        .copied()
                        .unwrap_or(0);

                if low_quiz || fail_count >= 2 {
                    if let Some((fk, ft, _)) = fam {
                        struggling_families.entry(fk).or_insert(ft);
                    }
                }
            }
        }

        // Struggle signal 3: weak BKT concept states (`p_known < 0.58 && attempts >= 2`).
        for bkt in &bkt_states {
            if bkt.p_known >= 0.58 || bkt.attempts < 2 {
                continue;
            }
            let concept_low = bkt.concept.to_ascii_lowercase();
            // Direct `<course_id>/<lesson_id>` prefix match first.
            if let Some(rest) = bkt.concept.strip_prefix(&format!("{}/", course.id)) {
                let tail = rest.split('/').next().unwrap_or(rest);
                for mo in &course.modules {
                    for les in &mo.lessons {
                        if les.id == tail || format!("{}/{}", mo.id, les.id).starts_with(rest) {
                            if let Some((fk, ft, _)) =
                                resolve_lesson_family(course, &udc, &mo.id, les)
                            {
                                struggling_families.entry(fk).or_insert(ft);
                            }
                        }
                    }
                }
            } else {
                // Keyword match against canonical units in this course's UDC branch.
                for fw in canonical_curriculum_frameworks() {
                    if !framework_udc_compatible_with_anchor(&udc, fw.udc_code) {
                        continue;
                    }
                    for unit in fw.units {
                        let fk_low = unit.family_key.to_ascii_lowercase();
                        let hit = concept_low.contains(&fk_low)
                            || unit
                                .keywords
                                .iter()
                                .any(|k| k.len() >= 4 && concept_low.contains(&k.to_ascii_lowercase()));
                        if hit {
                            struggling_families
                                .entry(unit.family_key.to_string())
                                .or_insert_with(|| unit.title.to_string());
                        }
                    }
                }
            }
        }

        let is_ending = live_lessons >= 2
            && (((done_lessons as f32) / (live_lessons as f32)) >= 0.65
                || live_lessons.saturating_sub(done_lessons) <= 2);

        anchors.push(AnchorProfile {
            course_id: Some(course.id.clone()),
            title: course.title.clone(),
            udc_code: udc,
            source_platform: course.source_platform.clone(),
            provider_guess: infer_provider(course),
            live_lessons,
            done_lessons,
            is_ending,
            covered_families,
            max_stage_in_branch,
            struggling_families,
        });
    }

    // Deck-only libraries: build lightweight UDC anchors so learners still get 1-click courses.
    if anchors.is_empty() && focus_trim.is_none() {
        let mut seen_udcs: HashSet<String> = HashSet::new();
        for (deck, _) in &loaded_decks {
            let Some(ref u) = deck.udc_code else {
                continue;
            };
            let trimmed = u.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(uf) = udc_trim {
                let matches = if uf.len() == 1 {
                    trimmed.starts_with(uf)
                } else {
                    crate::classification::matches_udc_branch(trimmed, uf)
                        || crate::classification::matches_udc_branch(uf, trimmed)
                };
                if !matches {
                    continue;
                }
            }
            if seen_udcs.insert(trimmed.to_string()) {
                anchors.push(AnchorProfile {
                    course_id: None,
                    title: deck.title.clone(),
                    udc_code: trimmed.to_string(),
                    source_platform: "deck".to_string(),
                    provider_guess: "deck".to_string(),
                    live_lessons: 0,
                    done_lessons: 0,
                    is_ending: false,
                    covered_families: HashSet::new(),
                    max_stage_in_branch: 0,
                    struggling_families: HashMap::new(),
                });
            }
        }
    }

    if anchors.is_empty() {
        return Vec::new();
    }

    // Aggregate covered families & providers per matching UDC branch across all shelved courses
    // (so if a learner already covered Limits in Khan, MIT doesn't call Limits a "gap").
    let all_course_families: Vec<(String, String, HashSet<String>)> = courses
        .iter()
        .filter_map(|c| {
            let udc = c.classification.as_ref()?.code.trim().to_string();
            let prov = infer_provider(c);
            let mut fams = HashSet::new();
            for mo in &c.modules {
                for les in &mo.lessons {
                    if les.is_removed() {
                        continue;
                    }
                    if let Some((fk, _, _)) = resolve_lesson_family(c, &udc, &mo.id, les) {
                        fams.insert(fk);
                    }
                }
            }
            Some((udc, prov, fams))
        })
        .collect();

    let mut best_by_fw: HashMap<&'static str, ComplementaryCourseSuggestion> = HashMap::new();
    let consider = |map: &mut HashMap<&'static str, ComplementaryCourseSuggestion>,
                    sug: ComplementaryCourseSuggestion,
                    fw_id: &'static str| {
        let replace = map
            .get(fw_id)
            .is_none_or(|prev| sug.score > prev.score);
        if replace {
            map.insert(fw_id, sug);
        }
    };

    for fw in canonical_curriculum_frameworks() {
        if fw.provider == "anamnesis_open_spine" || !fw.has_downloadable_media() {
            continue;
        }
        if shelved_ids.contains(fw.id)
            || shelved_titles.contains(&fw.title.trim().to_ascii_lowercase())
        {
            continue;
        }
        // Strict religious neutrality.
        if fw.udc_code.starts_with('2') && !allow_wing2 {
            continue;
        }

        let unit_count = fw.units.len();
        let topic_count: usize = fw.units.iter().map(|u| u.topics.len()).sum();

        for anchor in &anchors {
            // Language guard: never suggest an unrelated `811.*` language.
            if fw.udc_code.starts_with("811.")
                && !crate::classification::matches_udc_branch(&anchor.udc_code, fw.udc_code)
            {
                continue;
            }

            let same_branch = framework_udc_compatible_with_anchor(&anchor.udc_code, fw.udc_code);
            let mut branch_covered: HashSet<String> = anchor.covered_families.clone();
            let mut branch_has_lab_or_book = matches!(
                anchor.provider_guess.as_str(),
                "phet_colorado" | "coerll_utexas" | "openstax"
            );
            for (c_udc, c_prov, c_fams) in &all_course_families {
                if framework_udc_compatible_with_anchor(c_udc, fw.udc_code) {
                    branch_covered.extend(c_fams.iter().cloned());
                    if matches!(c_prov.as_str(), "phet_colorado" | "coerll_utexas" | "openstax") {
                        branch_has_lab_or_book = true;
                    }
                }
            }

            let make_sug = |kind: &str,
                            badge: &str,
                            reason: String,
                            matched: Vec<String>,
                            score: i32| ComplementaryCourseSuggestion {
                framework_id: fw.id.to_string(),
                title: fw.title.to_string(),
                provider: fw.provider.to_string(),
                instructor: fw.instructor.to_string(),
                license: fw.license.to_string(),
                udc_code: fw.udc_code.to_string(),
                udc_label: fw.udc_label.to_string(),
                unit_count,
                topic_count,
                has_downloadable_media: fw.has_downloadable_media(),
                requires_plugin_id: fw.requires_plugin_id.map(str::to_string),
                reason_kind: kind.to_string(),
                reason_badge: badge.to_string(),
                reason,
                anchor_course_id: anchor.course_id.clone(),
                matched_concepts: matched,
                score,
            };

            // 1. Struggle support (highest priority).
            if same_branch && !anchor.struggling_families.is_empty() {
                let mut matched_titles = Vec::new();
                for unit in fw.units {
                    if let Some(ft) = anchor.struggling_families.get(unit.family_key) {
                        if !matched_titles.contains(ft) {
                            matched_titles.push(ft.clone());
                        }
                    }
                }
                if !matched_titles.is_empty() {
                    let mod_bonus = if fw.provider != anchor.provider_guess {
                        14
                    } else {
                        0
                    };
                    let lab_bonus = if matches!(fw.provider, "phet_colorado" | "coerll_utexas") {
                        6
                    } else {
                        0
                    };
                    let score = (88 + (matched_titles.len() as i32 * 5) + mod_bonus + lab_bonus).min(118);
                    let reason = format!(
                        "Try a fresh angle on {} with {} from {}.",
                        format_topic_list(&matched_titles),
                        provider_modality_hint(fw.provider),
                        friendly_provider_name(fw.provider)
                    );
                    consider(
                        &mut best_by_fw,
                        make_sug(
                            "struggle_support",
                            "Extra Support",
                            reason,
                            matched_titles.into_iter().take(3).collect(),
                            score,
                        ),
                        fw.id,
                    );
                }
            }

            // 2. Course ending -> natural next step.
            if anchor.is_ending {
                let curated = CURATED_NEXT_COURSES.iter().find(|r| {
                    r.target_framework_id == fw.id
                        && (anchor.course_id.as_deref() == Some(r.anchor_udc_or_id)
                            || crate::classification::matches_udc_branch(
                                &anchor.udc_code,
                                r.anchor_udc_or_id,
                            ))
                });
                if let Some(rule) = curated {
                    let pct = if anchor.live_lessons > 0 {
                        ((anchor.done_lessons as f32 / anchor.live_lessons as f32) * 100.0).round()
                            as u32
                    } else {
                        0
                    };
                    let score = if anchor.course_id.as_deref() == Some(rule.anchor_udc_or_id) {
                        106
                    } else {
                        96
                    };
                    let reason = format!(
                        "You’re {}% through {}: {}.",
                        pct, anchor.title, rule.blurb
                    );
                    consider(
                        &mut best_by_fw,
                        make_sug(
                            "course_ending",
                            "Up Next",
                            reason,
                            Vec::new(),
                            score,
                        ),
                        fw.id,
                    );
                } else if same_branch && fw.provider != anchor.provider_guess {
                    let remaining = anchor.live_lessons.saturating_sub(anchor.done_lessons);
                    let score = if remaining == 0 { 86 } else { 82 };
                    let reason = format!(
                        "Wrapping up {}? Keep momentum with {} from {}.",
                        anchor.title,
                        provider_modality_hint(fw.provider),
                        friendly_provider_name(fw.provider)
                    );
                    consider(
                        &mut best_by_fw,
                        make_sug("course_ending", "Up Next", reason, Vec::new(), score),
                        fw.id,
                    );
                }
            }

            // 3. Gap fill -> missing prerequisite/core units or missing lab/workbook modality.
            if same_branch && !branch_covered.is_empty() {
                let mut missing_titles: Vec<String> = Vec::new();
                let mut has_earlier_prereq_gap = false;
                for unit in fw.units {
                    if !branch_covered.contains(unit.family_key) {
                        let t = unit.title.to_string();
                        if !missing_titles.contains(&t) {
                            missing_titles.push(t);
                        }
                        if anchor.max_stage_in_branch > 1
                            && unit.stage_index < anchor.max_stage_in_branch
                        {
                            has_earlier_prereq_gap = true;
                        }
                    }
                }
                let adds_missing_modality = !branch_has_lab_or_book
                    && matches!(fw.provider, "phet_colorado" | "coerll_utexas" | "openstax");
                if !missing_titles.is_empty() || adds_missing_modality {
                    let mut score = 70 + (missing_titles.len().min(3) as i32 * 4);
                    if has_earlier_prereq_gap {
                        score += 12;
                    }
                    if adds_missing_modality {
                        score += 8;
                    }
                    score = score.min(96);
                    let reason = if !missing_titles.is_empty() {
                        format!(
                            "Fills gaps in your {} shelf ({}) with {}.",
                            anchor.udc_code,
                            format_topic_list(&missing_titles),
                            provider_modality_hint(fw.provider)
                        )
                    } else {
                        format!(
                            "Pairs {} with your current {} lessons for hands-on practice.",
                            provider_modality_hint(fw.provider),
                            friendly_provider_name(&anchor.provider_guess)
                        )
                    };
                    consider(
                        &mut best_by_fw,
                        make_sug(
                            "gap_fill",
                            if has_earlier_prereq_gap {
                                "Fills Prereq Gap"
                            } else {
                                "Fills Gap"
                            },
                            reason,
                            missing_titles.into_iter().take(3).collect(),
                            score,
                        ),
                        fw.id,
                    );
                }
            }

            // 4. Clean adjacent branch-off path.
            if let Some(rule) = ADJACENT_BRANCH_PATHS.iter().find(|r| {
                r.target_framework_id == fw.id
                    && (anchor.course_id.as_deref() == Some(r.anchor_udc_or_id)
                        || crate::classification::matches_udc_branch(
                            &anchor.udc_code,
                            r.anchor_udc_or_id,
                        ))
            }) {
                let score = if anchor.source_platform == "deck" { 62 } else { 70 };
                let reason = format!(
                    "Clean side path from {}: {}.",
                    anchor.title, rule.blurb
                );
                consider(
                    &mut best_by_fw,
                    make_sug("branch_off", "Branch Off", reason, Vec::new(), score),
                    fw.id,
                );
            } else if anchor.source_platform == "deck" && same_branch {
                let reason = format!(
                    "Matches your \"{}\" deck with {}.",
                    anchor.title,
                    provider_modality_hint(fw.provider)
                );
                consider(
                    &mut best_by_fw,
                    make_sug("gap_fill", "Matches Deck", reason, Vec::new(), 66),
                    fw.id,
                );
            }
        }
    }

    let mut ranked: Vec<ComplementaryCourseSuggestion> = best_by_fw.into_values().collect();
    ranked.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));

    // Keep recommendations diverse when limit >= 3: if all top slots share one reason kind,
    // swap in the best `"branch_off"` candidate into the final slot.
    if ranked.len() > limit && limit >= 3 {
        let first_kind = ranked[0].reason_kind.as_str();
        let all_same = ranked[..limit].iter().all(|s| s.reason_kind == first_kind);
        if all_same {
            if let Some(branch_idx) = ranked[limit..]
                .iter()
                .position(|s| s.reason_kind == "branch_off")
                .map(|i| i + limit)
            {
                ranked.swap(limit - 1, branch_idx);
            }
        }
    }

    ranked.truncate(limit);
    ranked
}

// ---------------------------------------------------------------------------
// Multi-Origin Open Media Resolvers (MIT OCW / IA, Blender PeerTube, PhET, COERLL)
// ---------------------------------------------------------------------------

const MAX_REMOTE_VIDEO_BYTES: u64 = 250 * 1024 * 1024;

fn encode_url_path_segments(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            let mut out = String::with_capacity(seg.len());
            for b in seg.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn parse_size_u64(val: Option<&serde_json::Value>) -> u64 {
    match val {
        Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(serde_json::Value::String(s)) => s.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn file_stem_lower(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((stem, _)) => stem.to_ascii_lowercase(),
        None => base.to_ascii_lowercase(),
    }
}

fn file_ext_lower(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default()
}

fn extract_lecture_ordinal(raw: &str) -> Option<usize> {
    let low = raw.to_ascii_lowercase();
    let bytes = low.as_bytes();
    let prefixes = ["lecture", "lec", "ses", "session", "class", "ch", "l"];
    for prefix in prefixes {
        let mut idx = 0;
        while let Some(pos) = low[idx..].find(prefix) {
            let start = idx + pos;
            let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
            let mut p = start + prefix.len();
            if p < bytes.len() && matches!(bytes[p], b'_' | b'-' | b' ') {
                p += 1;
            }
            let num_start = p;
            while p < bytes.len() && bytes[p].is_ascii_digit() {
                p += 1;
            }
            if before_ok && p > num_start && p - num_start <= 3 {
                // Avoid matching trailing digits inside years like `2016`.
                if let Ok(n) = low[num_start..p].parse::<usize>() {
                    if (1..=120).contains(&n) {
                        return Some(n);
                    }
                }
            }
            idx = start + 1;
        }
    }
    None
}

/// Resolve lecture video (`.mp4`), subtitle (`.vtt` or `.srt`), and optional `.pdf` notes
/// from an Internet Archive `https://archive.org/metadata/{item_id}` JSON payload.
pub fn resolve_ia_ocw_lesson_assets(
    metadata_json: &str,
    item_id: &str,
    lecture_ord: usize,
    lesson_title: &str,
) -> Result<Vec<ResolvedRemoteAsset>, String> {
    let root: serde_json::Value = serde_json::from_str(metadata_json)
        .map_err(|e| format!("Invalid Internet Archive metadata JSON: {e}"))?;
    let files = root
        .get("files")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "Internet Archive metadata is missing a files array.".to_string())?;

    struct IaFile {
        name: String,
        stem: String,
        ext: String,
        format: String,
        title: String,
        size: u64,
    }

    let mut videos: Vec<IaFile> = Vec::new();
    let mut captions: Vec<IaFile> = Vec::new();
    let mut pdfs: Vec<IaFile> = Vec::new();

    for entry in files {
        let name = entry
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let low_name = name.to_ascii_lowercase();
        if low_name.contains("thumb") || low_name.contains("__ia_") {
            continue;
        }
        let ext = file_ext_lower(name);
        let size = parse_size_u64(entry.get("size"));
        let item = IaFile {
            name: name.to_string(),
            stem: file_stem_lower(name),
            ext: ext.clone(),
            format: entry
                .get("format")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase(),
            title: entry
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            size,
        };
        match ext.as_str() {
            "mp4" if size > 100_000 && size <= MAX_REMOTE_VIDEO_BYTES => {
                if !low_name.contains("sample") && !low_name.contains("trailer") {
                    videos.push(item);
                }
            }
            "vtt" | "srt" if size <= 5 * 1024 * 1024 => captions.push(item),
            "pdf" if size > 1_000 && size <= 80 * 1024 * 1024 => pdfs.push(item),
            _ => {}
        }
    }

    if videos.is_empty() {
        return Ok(Vec::new());
    }

    // Group MP4 derivatives by stem and pick the best bandwidth-friendly H.264/512Kb copy per lecture.
    let mut by_stem: HashMap<String, Vec<IaFile>> = HashMap::new();
    for v in videos {
        let group_key = v
            .stem
            .trim_end_matches("_512kb")
            .trim_end_matches("_300k")
            .trim_end_matches("_360p")
            .trim_end_matches("_480p")
            .trim_end_matches("_720p")
            .trim_end_matches(".ia")
            .to_string();
        by_stem.entry(group_key).or_default().push(v);
    }
    let mut canonical_videos: Vec<IaFile> = by_stem
        .into_values()
        .filter_map(|mut group| {
            group.sort_by_key(|f| {
                let fmt_rank = if f.format.contains("512kb") || f.name.to_ascii_lowercase().contains("512kb") {
                    0
                } else if f.format.contains("h.264") || f.format.contains("mpeg4") {
                    1
                } else {
                    2
                };
                (fmt_rank, f.size)
            });
            group.into_iter().next()
        })
        .collect();
    canonical_videos.sort_by(|a, b| a.name.cmp(&b.name));

    let lesson_tokens = tokenize_match_words(lesson_title);
    let mut scored: Vec<(i32, usize, &IaFile)> = canonical_videos
        .iter()
        .enumerate()
        .map(|(idx, v)| {
            let hay = format!("{} {}", v.name, v.title);
            let ftoks = tokenize_match_words(&hay);
            let overlap = lesson_tokens.intersection(&ftoks).count() as i32;
            let ord_bonus = if lecture_ord > 0 && extract_lecture_ordinal(&hay) == Some(lecture_ord) {
                20
            } else {
                0
            };
            (overlap * 5 + ord_bonus, idx, v)
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let chosen_video = if scored[0].0 > 0 {
        scored[0].2
    } else if lecture_ord >= 1 && lecture_ord <= canonical_videos.len() {
        &canonical_videos[lecture_ord - 1]
    } else {
        &canonical_videos[0]
    };

    let clean_item = item_id.trim();
    let make_url = |rel: &str| {
        format!(
            "https://archive.org/download/{}/{}",
            encode_url_path_segments(clean_item),
            encode_url_path_segments(rel)
        )
    };

    let mut out = vec![ResolvedRemoteAsset {
        target_file: "video.mp4".to_string(),
        cache_ext: "mp4".to_string(),
        asset_type: "video".to_string(),
        download_url: make_url(&chosen_video.name),
        is_srt_caption: false,
    }];

    let video_stem_base = chosen_video
        .stem
        .trim_end_matches("_512kb")
        .trim_end_matches("_300k")
        .trim_end_matches("_720p")
        .to_string();
    let chosen_ord = extract_lecture_ordinal(&chosen_video.name).or((lecture_ord > 0).then_some(lecture_ord));

    let best_caption = captions
        .iter()
        .filter_map(|c| {
            let mut score = 0i32;
            if c.stem.starts_with(&video_stem_base) {
                score += 30;
            }
            if let Some(o) = chosen_ord {
                if extract_lecture_ordinal(&c.name) == Some(o) {
                    score += 18;
                }
            }
            let ctoks = tokenize_match_words(&c.name);
            score += (lesson_tokens.intersection(&ctoks).count() as i32) * 4;
            if c.name.to_ascii_lowercase().contains(".en.")
                || c.name.to_ascii_lowercase().contains("_en")
            {
                score += 6;
            }
            if c.ext == "vtt" {
                score += 3;
            }
            (score >= 10).then_some((score, c))
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, c)| c);

    if let Some(cap) = best_caption {
        out.push(ResolvedRemoteAsset {
            target_file: "captions.vtt".to_string(),
            cache_ext: "vtt".to_string(),
            asset_type: "captions".to_string(),
            download_url: make_url(&cap.name),
            is_srt_caption: cap.ext == "srt",
        });
    }

    let best_pdf = pdfs
        .iter()
        .filter_map(|p| {
            let mut score = 0i32;
            if p.stem.starts_with(&video_stem_base) {
                score += 25;
            }
            if let Some(o) = chosen_ord {
                if extract_lecture_ordinal(&p.name) == Some(o) {
                    score += 16;
                }
            }
            let ptoks = tokenize_match_words(&format!("{} {}", p.name, p.title));
            score += (lesson_tokens.intersection(&ptoks).count() as i32) * 4;
            if p.name.to_ascii_lowercase().contains("lec")
                || p.name.to_ascii_lowercase().contains("notes")
            {
                score += 2;
            }
            (score >= 16).then_some((score, p))
        })
        .max_by_key(|(s, _)| *s)
        .map(|(_, p)| p);

    if let Some(pdf) = best_pdf {
        out.push(ResolvedRemoteAsset {
            target_file: "document.pdf".to_string(),
            cache_ext: "pdf".to_string(),
            asset_type: "pdf".to_string(),
            download_url: make_url(&pdf.name),
            is_srt_caption: false,
        });
    }

    Ok(out)
}

/// Choose the closest PeerTube video UUID from `/api/v1/search/videos` JSON.
pub fn pick_best_peertube_video_uuid(search_json: &str, lesson_title: &str) -> Option<String> {
    let root: serde_json::Value = serde_json::from_str(search_json).ok()?;
    let data = root.get("data")?.as_array()?;
    let target_tokens = tokenize_match_words(lesson_title);

    let mut best: Option<(i32, String)> = None;
    for entry in data {
        let uuid = entry
            .get("uuid")
            .and_then(|v| v.as_str())
            .or_else(|| entry.get("shortUUID").and_then(|v| v.as_str()))
            .unwrap_or("")
            .trim();
        if uuid.is_empty() {
            continue;
        }
        let name = entry.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let ntoks = tokenize_match_words(name);
        let overlap = target_tokens.intersection(&ntoks).count() as i32;
        let contains_bonus = if !lesson_title.trim().is_empty()
            && name
                .to_ascii_lowercase()
                .contains(&lesson_title.trim().to_ascii_lowercase())
        {
            8
        } else {
            0
        };
        let score = overlap * 4 + contains_bonus;
        if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
            best = Some((score, uuid.to_string()));
        }
    }
    best.map(|(_, u)| u)
}

/// Extract the best downloadable `.mp4` (preferring 720p, then 480p, then 1080p, then 360p)
/// and English `.vtt` caption URL from PeerTube v1 `/videos/{uuid}` and optional `/captions` JSON.
pub fn resolve_peertube_lesson_assets(
    video_json: &str,
    captions_json: Option<&str>,
    host: &str,
) -> Result<Vec<ResolvedRemoteAsset>, String> {
    let root: serde_json::Value = serde_json::from_str(video_json)
        .map_err(|e| format!("Invalid PeerTube video JSON: {e}"))?;
    let clean_host = host
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');

    let mut mp4_candidates: Vec<(u8, u64, String)> = Vec::new();
    let mut collect_files = |arr: &[serde_json::Value]| {
        for f in arr {
            let size = parse_size_u64(f.get("size"));
            if size > MAX_REMOTE_VIDEO_BYTES {
                continue;
            }
            let url = f
                .get("fileDownloadUrl")
                .and_then(|v| v.as_str())
                .or_else(|| f.get("fileUrl").and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim();
            if url.is_empty() || (!url.to_ascii_lowercase().contains(".mp4") && !url.contains("download")) {
                continue;
            }
            let res_id = f
                .get("resolution")
                .and_then(|r| r.get("id"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let res_rank = match res_id {
                720 => 0,
                480 => 1,
                1080 => 2,
                360 => 3,
                _ => 4,
            };
            let full_url = if url.starts_with("http://") || url.starts_with("https://") {
                url.to_string()
            } else if url.starts_with('/') {
                format!("https://{clean_host}{url}")
            } else {
                continue;
            };
            mp4_candidates.push((res_rank, size, full_url));
        }
    };

    if let Some(files) = root.get("files").and_then(|v| v.as_array()) {
        collect_files(files);
    }
    if let Some(playlists) = root.get("streamingPlaylists").and_then(|v| v.as_array()) {
        for pl in playlists {
            if let Some(files) = pl.get("files").and_then(|v| v.as_array()) {
                collect_files(files);
            }
        }
    }
    mp4_candidates.sort_by_key(|(rank, size, _)| (*rank, *size));

    let mut out = Vec::new();
    if let Some((_, _, url)) = mp4_candidates.into_iter().next() {
        out.push(ResolvedRemoteAsset {
            target_file: "video.mp4".to_string(),
            cache_ext: "mp4".to_string(),
            asset_type: "video".to_string(),
            download_url: url,
            is_srt_caption: false,
        });
    }

    if let Some(cap_raw) = captions_json {
        if let Ok(cap_root) = serde_json::from_str::<serde_json::Value>(cap_raw) {
            if let Some(arr) = cap_root.get("data").and_then(|v| v.as_array()) {
                let best_cap = arr
                    .iter()
                    .filter_map(|c| {
                        let lang = c
                            .get("language")
                            .and_then(|l| l.get("id"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let path = c
                            .get("captionPath")
                            .and_then(|v| v.as_str())
                            .or_else(|| c.get("fileUrl").and_then(|v| v.as_str()))
                            .unwrap_or("")
                            .trim();
                        if path.is_empty() {
                            return None;
                        }
                        let score = if lang == "en" || lang.starts_with("en-") || lang.starts_with("en_") {
                            0
                        } else {
                            return None;
                        };
                        let url = if path.starts_with("http://") || path.starts_with("https://") {
                            path.to_string()
                        } else if path.starts_with('/') {
                            format!("https://{clean_host}{path}")
                        } else {
                            return None;
                        };
                        Some((score, url))
                    })
                    .min_by_key(|(s, _)| *s);
                if let Some((_, cap_url)) = best_cap {
                    let is_srt = cap_url.to_ascii_lowercase().ends_with(".srt");
                    out.push(ResolvedRemoteAsset {
                        target_file: "captions.vtt".to_string(),
                        cache_ext: "vtt".to_string(),
                        asset_type: "captions".to_string(),
                        download_url: cap_url,
                        is_srt_caption: is_srt,
                    });
                }
            }
        }
    }

    Ok(out)
}

/// Build the official single-file offline HTML5 download URL for a PhET simulation (`CC-BY-4.0`).
pub fn phet_simulation_download_url(sim_slug: &str) -> Option<String> {
    let s = sim_slug.trim().to_ascii_lowercase();
    if s.is_empty()
        || s.len() > 80
        || !s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        || s.starts_with('-')
        || s.ends_with('-')
    {
        return None;
    }
    Some(format!("{PHET_BASE_URL}/sims/html/{s}/latest/{s}_en.html"))
}

/// Find the chapter *Kurs-Paket* PDF URL inside COERLL *Deutsch im Blick* HTML index.
fn contains_whole_token_before_non_digit(hay: &str, needle: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = hay[start..].find(needle) {
        let abs = start + rel;
        let end = abs + needle.len();
        let next_ch = hay[end..].chars().next();
        if !next_ch.is_some_and(|c| c.is_ascii_digit()) {
            return true;
        }
        start = end;
    }
    false
}

fn contains_whole_alpha_word(hay: &str, word: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = hay[start..].find(word) {
        let abs = start + rel;
        let end = abs + word.len();
        let prev_ok = hay[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphabetic());
        let next_ok = hay[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphabetic());
        if prev_ok && next_ok {
            return true;
        }
        start = end;
    }
    false
}

fn matches_dib_chapter(low_text: &str, n: usize) -> bool {
    if !(1..=10).contains(&n) {
        return false;
    }
    let ch_pad = format!("{n:02}");
    let padded = [
        format!("kap{ch_pad}"),
        format!("kap_{ch_pad}"),
        format!("kap-{ch_pad}"),
        format!("kapitel{ch_pad}"),
        format!("kapitel_{ch_pad}"),
        format!("kapitel-{ch_pad}"),
        format!("k_{ch_pad}"),
        format!("k-{ch_pad}"),
        format!("k{ch_pad}"),
        format!("ch{ch_pad}"),
        format!("chapter{ch_pad}"),
        format!("chapter_{ch_pad}"),
    ];
    if padded.iter().any(|p| low_text.contains(p.as_str())) {
        return true;
    }
    let unpadded = [
        format!("kap{n}"),
        format!("kap_{n}"),
        format!("kap-{n}"),
        format!("kapitel {n}"),
        format!("kapitel{n}"),
        format!("kapitel_{n}"),
        format!("k_{n}"),
        format!("k-{n}"),
        format!("k{n}"),
        format!("ch{n}"),
        format!("chapter {n}"),
        format!("chapter{n}"),
    ];
    if unpadded
        .iter()
        .any(|p| contains_whole_token_before_non_digit(low_text, p.as_str()))
    {
        return true;
    }
    let german_words = [
        "", "eins", "zwei", "drei", "vier", "fuenf", "sechs", "sieben", "acht", "neun", "zehn",
    ];
    let german_umlaut = [
        "", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn",
    ];
    contains_whole_alpha_word(low_text, german_words[n])
        || contains_whole_alpha_word(low_text, german_umlaut[n])
}

/// Extract ranked HTTPS candidate PDF URLs for a *Deutsch im Blick* chapter (`1..=10`) from a
/// COERLL chapter ToC (`toc.php?k=N`) or site index page (`siteindex.php` / `sitemap.php`).
pub fn resolve_dib_chapter_pdf_candidates(
    html: &str,
    chapter_num: usize,
    is_chapter_toc_page: bool,
) -> Vec<String> {
    if !(1..=10).contains(&chapter_num) {
        return Vec::new();
    }
    let lower_html = html.to_ascii_lowercase();
    let mut scored: Vec<(i32, String)> = Vec::new();
    let mut scan_pos = 0usize;

    while let Some(rel) = lower_html[scan_pos..].find("href=") {
        let abs_href = scan_pos + rel;
        let val_start = abs_href + 5;
        let after = &html[val_start..];
        let Some(quote) = after.chars().next() else {
            break;
        };
        let (href, after_val_abs) = if quote == '"' || quote == '\'' {
            let inner = &after[1..];
            let Some(end) = inner.find(quote) else {
                scan_pos = val_start + 1;
                continue;
            };
            (&inner[..end], val_start + 1 + end + 1)
        } else {
            let end = after.find([' ', '>', '\n', '\r']).unwrap_or(after.len());
            (&after[..end], val_start + end)
        };
        scan_pos = after_val_abs;

        let trimmed = href.trim();
        let low_href = trimmed.to_ascii_lowercase();
        let mut before_start = abs_href.saturating_sub(140);
        while before_start < abs_href && !html.is_char_boundary(before_start) {
            before_start += 1;
        }
        let close_rel = html[after_val_abs..]
            .to_ascii_lowercase()
            .find("</a>")
            .unwrap_or_else(|| html[after_val_abs..].len().min(80));
        let mut ctx_end = (after_val_abs + close_rel + 60).min(html.len());
        while ctx_end > after_val_abs && !html.is_char_boundary(ctx_end) {
            ctx_end -= 1;
        }
        let low_ctx = format!(
            "{} {low_href} {}",
            html[before_start..abs_href].to_ascii_lowercase(),
            html[after_val_abs..ctx_end].to_ascii_lowercase()
        );

        let is_pdf_link = low_href.contains(".pdf")
            || ((low_href.contains("box.com/") || low_href.contains("utexas.edu/"))
                && low_ctx.contains("pdf"));
        if !is_pdf_link {
            continue;
        }

        let href_matches_target = matches_dib_chapter(&low_href, chapter_num);
        let ctx_matches_target = matches_dib_chapter(&low_ctx, chapter_num);
        let href_matches_other = !href_matches_target
            && (1..=10).any(|other| other != chapter_num && matches_dib_chapter(&low_href, other));
        if href_matches_other {
            continue;
        }
        if !href_matches_target && !ctx_matches_target && !is_chapter_toc_page {
            continue;
        }

        let mut score = if is_chapter_toc_page { 20 } else { 0 };
        if href_matches_target {
            score += 140;
        }
        if ctx_matches_target {
            score += 100;
        }
        if ["kurspaket", "kurs-paket", "mb]", " mb", "complete", "full"]
            .iter()
            .any(|k| low_ctx.contains(k) || low_href.contains(k))
        {
            score += 80;
        }
        if ["vocab", "wortschatz", "flashcard", "answer", "key"]
            .iter()
            .any(|k| low_href.contains(k) || low_ctx.contains(k))
        {
            score -= 60;
        }

        let resolved_url = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            trimmed.replace("http://coerll.utexas.edu", "https://coerll.utexas.edu")
        } else if trimmed.starts_with('/') {
            format!("https://coerll.utexas.edu{trimmed}")
        } else {
            format!("{COERLL_DIB_URL}{}", trimmed.trim_start_matches("./"))
        };
        scored.push((score, resolved_url));
    }

    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for (_, url) in scored {
        if seen.insert(url.clone()) {
            out.push(url);
        }
    }
    out
}

pub fn resolve_dib_chapter_pdf_url(index_html: &str, chapter_num: usize) -> Option<String> {
    resolve_dib_chapter_pdf_candidates(index_html, chapter_num, false)
        .into_iter()
        .next()
}

/// Direct HTTPS probe URLs for *Deutsch im Blick* chapter PDFs if HTML pages change layout.
pub fn dib_direct_pdf_fallback_urls(chapter_num: usize) -> Vec<String> {
    if !(1..=10).contains(&chapter_num) {
        return Vec::new();
    }
    let ch_pad = format!("{chapter_num:02}");
    vec![
        format!("https://coerll.utexas.edu/dib/pdfs/kap_{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/kap{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/dib_kap{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/k_{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/k{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/Kapitel_{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/Kapitel{ch_pad}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/kap_{chapter_num}.pdf"),
        format!("https://coerll.utexas.edu/dib/pdfs/k_{chapter_num}.pdf"),
    ]
}

// ---------------------------------------------------------------------------
// Canonical Curriculum Framework Data (Khan Academy, MIT OCW, Blender, PhET, OpenStax, COERLL & 9-Wing Spines)
// ---------------------------------------------------------------------------

macro_rules! topic {
    ($id:expr, $title:expr, $summary:expr, [$($kw:expr),* $(,)?], $url:expr) => {
        CurriculumTopic {
            id: $id,
            title: $title,
            summary: $summary,
            keywords: &[$($kw),*],
            source_url: $url,
            media_source: None,
        }
    };
    ($id:expr, $title:expr, $summary:expr, [$($kw:expr),* $(,)?], $url:expr, $media:expr) => {
        CurriculumTopic {
            id: $id,
            title: $title,
            summary: $summary,
            keywords: &[$($kw),*],
            source_url: $url,
            media_source: Some($media),
        }
    };
}

macro_rules! unit {
    ($id:expr, $idx:expr, $fk:expr, $title:expr, $icon:expr, $summary:expr, [$($kw:expr),* $(,)?], [$($tp:expr),* $(,)?]) => {
        CurriculumUnit {
            id: $id,
            stage_index: $idx,
            family_key: $fk,
            title: $title,
            icon: $icon,
            summary: $summary,
            keywords: &[$($kw),*],
            topics: &[$($tp),*],
        }
    };
}

const FRAMEWORKS: [CurriculumFramework; 59] = [
    // =======================================================================
    // WING 0 — Computing, Algorithms, 3D Design & Game Engines
    // =======================================================================
    CurriculumFramework {
        id: "ka-computer-science",
        title: "Computer Science & Algorithms",
        udc_code: "004.021",
        udc_label: "Algorithms & Computer Science",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy starter outline covering binary information, internet protocols, programming fundamentals, algorithms, and cryptography.",
        units: &[
            unit!("u1-binary-info", 1, "cs_binary_info", "Information & Binary", "0️⃣", "Bits, binary representation, compression, and encoding.", ["binary", "bits", "bytes", "encoding", "ascii", "compression"], [
                topic!("t1-bits", "Bits & Binary Numbers", "How computers represent numbers using powers of two.", ["binary", "base 2", "bits"], "https://www.khanacademy.org/computing/computers-and-internet/xcae6f4a7ff015e7d:digital-information"),
                topic!("t2-text-images", "Text, Images & Audio Encoding", "Pixels, color depth, sampling rates, and character sets.", ["pixels", "rgb", "sampling", "unicode"], "https://www.khanacademy.org/computing/computers-and-internet/xcae6f4a7ff015e7d:digital-information"),
                topic!("t3-compression", "Lossless & Lossy Compression", "Run-length encoding, Huffman trees, and media codecs.", ["compression", "lossless", "huffman"], "https://www.khanacademy.org/computing/computers-and-internet/xcae6f4a7ff015e7d:digital-information"),
            ]),
            unit!("u2-programming", 2, "cs_programming", "Programming Fundamentals", "💻", "Variables, conditionals, loops, functions, and data structures.", ["variable", "loop", "conditional", "function", "array", "programming"], [
                topic!("t1-variables", "Variables & Expressions", "Storing and transforming values in programs.", ["variable", "expression", "type"], "https://www.khanacademy.org/computing/computer-programming"),
                topic!("t2-logic-loops", "Conditionals & Loops", "Controlling execution flow with branches and iteration.", ["if statement", "loop", "iteration"], "https://www.khanacademy.org/computing/computer-programming"),
                topic!("t3-functions", "Functions & Arrays", "Composing reusable logic over ordered collections.", ["function", "array", "list"], "https://www.khanacademy.org/computing/computer-programming"),
            ]),
            unit!("u3-algorithms", 3, "cs_algorithms", "Algorithms & Complexity", "📈", "Searching, sorting, recursion, graphs, and Big-O growth.", ["algorithm", "binary search", "sorting", "recursion", "big o", "graph"], [
                topic!("t1-search", "Binary Search & Asymptotic Notation", "Logarithmic search and runtime growth analysis.", ["binary search", "big o", "complexity"], "https://www.khanacademy.org/computing/computer-science/algorithms"),
                topic!("t2-sorting", "Selection, Insertion, Merge & Quick Sort", "Divide-and-conquer sorting tradeoffs.", ["merge sort", "quicksort", "sorting"], "https://www.khanacademy.org/computing/computer-science/algorithms"),
                topic!("t3-graphs", "Recursion & Breadth-First Search", "Traversing trees and shortest-path graphs.", ["recursion", "bfs", "graph traversal"], "https://www.khanacademy.org/computing/computer-science/algorithms"),
            ]),
            unit!("u4-internet", 4, "cs_internet", "Internet & Networking", "🌐", "IP addressing, packets, DNS, TCP/UDP, and HTTP.", ["packet", "dns", "tcp", "http", "routing", "network"], [
                topic!("t1-ip-dns", "IP Addresses, DNS & Routing", "How packets find peers across decentralized routers.", ["ip address", "dns", "routing"], "https://www.khanacademy.org/computing/computers-and-internet/xcae6f4a7ff015e7d:the-internet"),
                topic!("t2-tcp-http", "TCP, TLS & HTTP", "Reliable delivery, framing, and transport encryption.", ["tcp", "udp", "http", "tls"], "https://www.khanacademy.org/computing/computers-and-internet/xcae6f4a7ff015e7d:the-internet"),
                topic!("t3-web-security", "Authentication & Network Resilience", "Certificates, fault tolerance, and redundancy.", ["certificate", "redundancy", "firewall"], "https://www.khanacademy.org/computing/computers-and-internet/xcae6f4a7ff015e7d:online-data-security"),
            ]),
            unit!("u5-crypto", 5, "cs_cryptography", "Cryptography & Information Theory", "🔐", "Modular arithmetic, ciphers, public-key crypto, and entropy.", ["cryptography", "cipher", "rsa", "public key", "entropy", "hash"], [
                topic!("t1-ciphers", "Classical Ciphers & Frequency Analysis", "Substitution ciphers and statistical attacks.", ["cipher", "caesar", "frequency analysis"], "https://www.khanacademy.org/computing/computer-science/cryptography"),
                topic!("t2-public-key", "Modular Arithmetic & Public-Key Crypto", "Diffie-Hellman key exchange and RSA signatures.", ["rsa", "public key", "modular arithmetic"], "https://www.khanacademy.org/computing/computer-science/cryptography"),
                topic!("t3-entropy", "Information Entropy & Error Correction", "Shannon entropy and reliable transmission.", ["entropy", "shannon", "checksum"], "https://www.khanacademy.org/computing/computer-science/informationtheory"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-3d-blender",
        title: "3D Modeling & Blender Studio",
        udc_code: "004.92",
        udc_label: "Computer Graphics & 3D Design",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://docs.blender.org/manual/en/latest/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Canonical 3D workflow progression from viewport navigation and mesh modeling to shading, UVs, rigging, and Geometry Nodes.",
        units: &[
            unit!("u1-viewport", 1, "b3d_viewport", "Viewport & Transforms", "🧭", "Orbiting, object origin, snapping, and grab/rotate/scale.", ["viewport", "orbit", "transform", "origin", "snapping", "3d cursor", "blender"], [
                topic!("t1-nav", "3D Viewport & Navigation", "Camera orbit, pan, zoom, and orthographic views.", ["viewport", "orthographic", "orbit"], "https://docs.blender.org/manual/en/latest/editors/3dview/index.html"),
                topic!("t2-transforms", "Grab, Rotate, Scale & Axis Locking", "Precise transforms with G/R/S and local axes.", ["grab", "rotate", "scale", "hotkey"], "https://docs.blender.org/manual/en/latest/scene_layout/object/editing/transform/index.html"),
                topic!("t3-collections", "Outliner & Collections", "Organizing scenes cleanly for export.", ["outliner", "collection", "pivot"], "https://docs.blender.org/manual/en/latest/scene_layout/collections/index.html"),
            ]),
            unit!("u2-modeling", 2, "b3d_modeling", "Mesh Modeling & Topology", "🧱", "Vertices, edges, faces, extrude, bevel, and loop cuts.", ["mesh", "extrude", "bevel", "loop cut", "inset", "topology", "vertex", "edit mode"], [
                topic!("t1-edit-mode", "Vertices, Edges & Faces", "Clean quad topology in Edit Mode.", ["vertex", "edge", "face", "topology"], "https://docs.blender.org/manual/en/latest/modeling/meshes/index.html"),
                topic!("t2-extrude-bevel", "Extrude, Inset & Bevel", "Building hard-surface silhouettes and crisp edges.", ["extrude", "inset", "bevel"], "https://docs.blender.org/manual/en/latest/modeling/meshes/editing/face/extrude_faces.html"),
                topic!("t3-loopcuts", "Loop Cuts & Knife Tool", "Controlling edge flow and subdivision creases.", ["loop cut", "knife", "edge flow"], "https://docs.blender.org/manual/en/latest/modeling/meshes/tools/loop.html"),
            ]),
            unit!("u3-modifiers", 3, "b3d_modifiers", "Non-Destructive Modifiers", "🔧", "Mirror, subdivision surface, array, solidify, and boolean stacks.", ["modifier", "mirror", "subdivision", "boolean", "solidify", "array"], [
                topic!("t1-mirror-subsurf", "Mirror & Subdivision Surface", "Symmetry and smooth organic forms.", ["mirror modifier", "subdivision", "subsurf"], "https://docs.blender.org/manual/en/latest/modeling/modifiers/generate/mirror.html"),
                topic!("t2-array-solidify", "Array, Curve & Solidify", "Modular architectural and prop repetition.", ["array modifier", "solidify", "curve"], "https://docs.blender.org/manual/en/latest/modeling/modifiers/generate/array.html"),
                topic!("t3-boolean", "Booleans & Weighted Normals", "Clean cutouts without shading artifacts.", ["boolean", "normals", "bevel modifier"], "https://docs.blender.org/manual/en/latest/modeling/modifiers/generate/booleans.html"),
            ]),
            unit!("u4-shading-lighting", 4, "b3d_shading", "Shading, Materials & Lighting", "💡", "Principled BSDF, roughness, HDRI, Cycles/EEVEE, and three-point lights.", ["shader", "material", "principled bsdf", "roughness", "lighting", "hdri", "eevee", "cycles"], [
                topic!("t1-bsdf", "Principled BSDF & PBR Properties", "Albedo, roughness, metallic, and emission strips.", ["principled bsdf", "pbr", "roughness"], "https://docs.blender.org/manual/en/latest/render/shader_nodes/shader/principled.html"),
                topic!("t2-lighting", "Three-Point & Atmospheric Lighting", "Key, fill, rim lights and sky worlds.", ["three-point", "lighting", "hdri"], "https://docs.blender.org/manual/en/latest/render/lights/index.html"),
                topic!("t3-nodes", "Procedural Shader Nodes", "Noise, Voronoi, color ramps, and painterly looks.", ["shader node", "color ramp", "voronoi"], "https://docs.blender.org/manual/en/latest/editors/shader_editor.html"),
            ]),
            unit!("u5-uv-texturing", 5, "b3d_uv", "UV Unwrapping & Texturing", "🗺️", "Seams, UV islands, texel density, and texture baking.", ["uv", "unwrap", "seam", "texture", "bake", "normal map"], [
                topic!("t1-seams", "Marking Seams & UV Unwrapping", "Flattening meshes cleanly with minimal distortion.", ["uv unwrap", "seam", "island"], "https://docs.blender.org/manual/en/latest/modeling/meshes/uv/index.html"),
                topic!("t2-painting", "Texture Painting & Baking", "Packing roughness/normal maps for real-time glTF.", ["texture paint", "baking", "normal map"], "https://docs.blender.org/manual/en/latest/render/cycles/baking.html"),
                topic!("t3-gltf", "glTF / .glb Export Pipeline", "Single-asset exports shared with Godot and VR.", ["gltf", "glb", "export"], "https://docs.blender.org/manual/en/latest/addons/import_export/scene_gltf2.html"),
            ]),
            unit!("u6-rigging-anim", 6, "b3d_rigging", "Rigging, Keyframes & Animation", "🦴", "Armatures, weight painting, keyframes, graph editor, and NLA.", ["armature", "rigging", "weight paint", "keyframe", "animation", "inverse kinematics"], [
                topic!("t1-armatures", "Armatures & Weight Painting", "Building humanoid bones and clean skin deformation.", ["armature", "weight paint", "bones"], "https://docs.blender.org/manual/en/latest/animation/armatures/index.html"),
                topic!("t2-keyframes", "Keyframes & Graph Editor", "Timing, spacing, and F-curve easing.", ["keyframe", "graph editor", "easing"], "https://docs.blender.org/manual/en/latest/editors/graph_editor/index.html"),
                topic!("t3-ik", "Inverse Kinematics & VRM Export", "Natural limb targets for full-body avatars.", ["inverse kinematics", "ik", "vrm"], "https://docs.blender.org/manual/en/latest/animation/constraints/tracking/ik_solver.html"),
            ]),
            unit!("u7-geonodes", 7, "b3d_geonodes", "Geometry Nodes & Proceduralism", "🕸️", "Fields, instancing, curves, and procedural scatter tools.", ["geometry nodes", "procedural", "instance", "attribute", "scatter"], [
                topic!("t1-instances", "Instancing on Points & Curves", "Building forests, fences, and modular balconies.", ["geometry nodes", "instance on points", "scatter"], "https://docs.blender.org/manual/en/latest/modeling/geometry_nodes/index.html"),
                topic!("t2-fields", "Attributes & Vector Math Fields", "Driving scale, tilt, and color procedurally.", ["field", "vector math", "attribute"], "https://docs.blender.org/manual/en/latest/modeling/geometry_nodes/fields.html"),
                topic!("t3-groups", "Reusable Node Groups", "Packaging parametric creators for other learners.", ["node group", "parametric", "asset browser"], "https://docs.blender.org/manual/en/latest/interface/controls/nodes/groups.html"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-game-engines",
        title: "Game Engines & OpenXR Worlds",
        udc_code: "004.9",
        udc_label: "Interactive Software & Game Dev",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://docs.godotengine.org/en/stable/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Structured real-time engine progression from scene trees and physics to shaders, audio, and OpenXR VR interaction.",
        units: &[
            unit!("u1-scenes", 1, "ge_scenes", "Scene Trees & Nodes", "🌳", "Node hierarchies, transforms, signals, and reusable scenes.", ["scene tree", "godot", "node", "signal", "transform"], [
                topic!("t1-tree", "Nodes, Scenes & Composition", "Structuring clean reusable prefabs and signals.", ["scene", "node", "signal"], "https://docs.godotengine.org/en/stable/getting_started/step_by_step/nodes_and_scenes.html"),
                topic!("t2-scripting", "Scripting Lifecycle & Input", "Ready, process, physics ticks, and action maps.", ["gdscript", "input map", "physics process"], "https://docs.godotengine.org/en/stable/getting_started/step_by_step/scripting_first_script.html"),
            ]),
            unit!("u2-physics", 2, "ge_physics", "Physics & Character Controllers", "🏃", "Collision shapes, raycasts, rigid bodies, and kinesthetics.", ["collision", "raycast", "characterbody", "rigidbody", "physics"], [
                topic!("t1-bodies", "Static, Rigid & Character Bodies", "Grounding avatars cleanly on terrain meshes.", ["characterbody3d", "collision shape", "trimesh"], "https://docs.godotengine.org/en/stable/tutorials/physics/index.html"),
                topic!("t2-raycast", "RayCasts & Interaction Areas", "Proximity detection and grab triggers.", ["raycast", "area3d", "trigger"], "https://docs.godotengine.org/en/stable/tutorials/physics/ray-casting.html"),
            ]),
            unit!("u3-state-ui", 3, "ge_state", "State Machines & Spatial UI", "🎮", "HUD layouts, dialogue states, save files, and accessibility.", ["state machine", "hud", "ui", "control node", "save system"], [
                topic!("t1-fsm", "Finite State Machines", "Clean movement, combat, and dialogue transitions.", ["state machine", "transition", "dialogue"], "https://docs.godotengine.org/en/stable/tutorials/scripting/index.html"),
                topic!("t2-ui", "Responsive UI & Controller Focus", "Keyboard, gamepad, and world-space viewports.", ["control", "viewport", "gamepad"], "https://docs.godotengine.org/en/stable/tutorials/ui/index.html"),
            ]),
            unit!("u4-shaders-audio", 4, "ge_shaders", "Shaders, Lighting & Spatial Audio", "✨", "Custom shaders, post-processing, and directional audio buses.", ["shader", "spatial audio", "bus", "post processing", "environment"], [
                topic!("t1-shaders", "Vertex & Fragment Shaders", "Water ripples, sky domes, and emissive trims.", ["fragment shader", "vertex shader", "uniform"], "https://docs.godotengine.org/en/stable/tutorials/shaders/index.html"),
                topic!("t2-audio", "3D Audio Attenuation & Reverb", "Grounding spaces with ambient soundscapes.", ["audio", "reverb", "attenuation"], "https://docs.godotengine.org/en/stable/tutorials/audio/index.html"),
            ]),
            unit!("u5-openxr", 5, "ge_openxr", "OpenXR & VR Spatial Interaction", "🥽", "Stereoscopic rigs, hand tracking, locomotion, and comfort.", ["openxr", "vr", "hand tracking", "locomotion", "comfort", "haptics"], [
                topic!("t1-xr-rig", "XROrigin3D & Tracking Setup", "Cross-headset cameras and controller profiles.", ["xrorigin3d", "openxr", "headset"], "https://docs.godotengine.org/en/stable/tutorials/xr/index.html"),
                topic!("t2-comfort", "Teleport, Snap-Turn & Haptics", "Motion-comfort best practices and feedback buses.", ["teleport", "snap turn", "haptic"], "https://docs.godotengine.org/en/stable/tutorials/xr/index.html"),
            ]),
        ],
    },

    // =======================================================================
    // WING 1 — Philosophy, Logic, Epistemology & Cognitive Science
    // =======================================================================
    CurriculumFramework {
        id: "spine-logic-epistemology",
        title: "Logic, Epistemology & Ethics",
        udc_code: "16",
        udc_label: "Logic & Epistemology",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://plato.stanford.edu/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Critical inquiry from informal reasoning and formal logic to scientific epistemology and cooperative ethics.",
        units: &[
            unit!("u1-arguments", 1, "phil_arguments", "Arguments & Fallacies", "⚖️", "Premises, conclusions, validity, soundness, and bias checks.", ["argument", "premise", "fallacy", "validity", "soundness", "critical thinking"], [
                topic!("t1-structure", "Premises, Conclusions & Validity", "Distinguishing deductive strength from persuasion.", ["premise", "conclusion", "deduction"], "https://plato.stanford.edu/entries/logic-classical/"),
                topic!("t2-fallacies", "Informal Fallacies & Cognitive Biases", "Spotting straw men, false dilemmas, and motte-and-bailey claims.", ["fallacy", "straw man", "confirmation bias"], "https://plato.stanford.edu/entries/fallacies/"),
            ]),
            unit!("u2-formal-logic", 2, "phil_formal_logic", "Propositional & Predicate Logic", "⊢", "Truth tables, quantifiers, natural deduction, and proofs.", ["truth table", "propositional logic", "predicate", "quantifier", "modus ponens"], [
                topic!("t1-truth-tables", "Boolean Connectives & Truth Tables", "Negation, conjunction, disjunction, and implication.", ["truth table", "connective", "implication"], "https://plato.stanford.edu/entries/logic-classical/"),
                topic!("t2-quantifiers", "First-Order Logic & Quantifiers", "Translating universal and existential statements.", ["quantifier", "predicate logic", "proof"], "https://plato.stanford.edu/entries/logic-classical/"),
            ]),
            unit!("u3-evidence", 3, "phil_evidence", "Philosophy of Science & Evidence", "🔬", "Falsifiability, Bayesian updating, replication, and measurement.", ["falsifiability", "bayesian", "hypothesis", "replication", "evidence", "science"], [
                topic!("t1-induction", "Induction, Models & Falsification", "How scientific theories evolve under evidence.", ["induction", "falsification", "model"], "https://plato.stanford.edu/entries/scientific-method/"),
                topic!("t2-bayesian", "Probabilistic Reasoning & Replication", "Base rates, uncertainty, and open science.", ["base rate", "replication", "bayesian"], "https://plato.stanford.edu/entries/epistemology-bayesian/"),
            ]),
            unit!("u4-epistemology", 4, "phil_epistemology", "Epistemology & Ways of Knowing", "👁️", "Justification, testimony, social epistemology, and disagreement.", ["epistemology", "knowledge", "justification", "testimony", "skepticism"], [
                topic!("t1-justification", "Belief, Truth & Justification", "Foundationalism, coherentism, and epistemic humility.", ["justification", "coherentism", "skepticism"], "https://plato.stanford.edu/entries/epistemology/"),
                topic!("t2-social", "Social Epistemology & Collective Inquiry", "How communities verify claims and share trustworthy sources.", ["social epistemology", "testimony", "peer review"], "https://plato.stanford.edu/entries/epistemology-social/"),
            ]),
            unit!("u5-ethics", 5, "phil_ethics", "Solidarity, Care & Cooperative Ethics", "🤝", "Care ethics, capabilities, justice, and ecological responsibility.", ["ethics", "care ethics", "justice", "mutual aid", "solidarity", "capabilities"], [
                topic!("t1-normative", "Care Ethics, Virtue & Consequentialism", "Comparing ethical frameworks for everyday decisions.", ["care ethics", "virtue ethics", "deontology"], "https://plato.stanford.edu/entries/ethics-virtue/"),
                topic!("t2-collective", "Interdependence & Intergenerational Justice", "Obligations toward neighbors, ecosystems, and future generations.", ["intergenerational", "justice", "solidarity"], "https://plato.stanford.edu/entries/justice-intergenerational/"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-cognitive-memory",
        title: "Cognitive Science & Memory",
        udc_code: "159.9",
        udc_label: "Psychology & Cognitive Science",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Cognitive_science",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "How attention, encoding, sleep, spaced retrieval, and spatial memory palace techniques reinforce lifelong learning.",
        units: &[
            unit!("u1-attention", 1, "cog_attention", "Perception & Attention", "👁️", "Working memory capacity, cognitive load, and focus cues.", ["attention", "working memory", "cognitive load", "focus"], [
                topic!("t1-load", "Working Memory & Cognitive Load", "Chunking information to avoid overload.", ["working memory", "chunking", "cognitive load"], "https://en.wikipedia.org/wiki/Cognitive_load"),
                topic!("t2-selective", "Selective Attention & Context Switching", "Protecting deep focus sessions.", ["attention", "task switching", "deep work"], "https://en.wikipedia.org/wiki/Attention"),
            ]),
            unit!("u2-encoding", 2, "cog_encoding", "Encoding & Dual Coding", "🧠", "Elaborative rehearsal, imagery, and spatial loci anchors.", ["encoding", "dual coding", "method of loci", "memory palace", "imagery"], [
                topic!("t1-loci", "Method of Loci & Spatial Maps", "Grounding abstract ideas inside memorable rooms.", ["method of loci", "memory palace", "hippocampus"], "https://en.wikipedia.org/wiki/Method_of_loci"),
                topic!("t2-dual", "Dual Coding & Elaboration", "Combining visuals, sound, and self-explanation.", ["dual coding", "elaboration", "mental model"], "https://en.wikipedia.org/wiki/Dual-coding_theory"),
            ]),
            unit!("u3-retrieval", 3, "cog_retrieval", "Spaced Repetition & Retrieval", "🔁", "Testing effect, forgetting curves, FSRS stability, and sleep.", ["spaced repetition", "retrieval practice", "testing effect", "fsrs", "sleep", "forgetting curve"], [
                topic!("t1-testing", "Active Recall & Desirable Difficulty", "Why retrieval beats passive rereading.", ["active recall", "testing effect", "interleaving"], "https://en.wikipedia.org/wiki/Testing_effect"),
                topic!("t2-spacing", "Forgetting Curves & Memory Stability", "Scheduling reviews right before forgetting.", ["forgetting curve", "spaced repetition", "consolidation"], "https://en.wikipedia.org/wiki/Spaced_repetition"),
            ]),
            unit!("u4-metacognition", 4, "cog_metacognition", "Metacognition & Sustainable Pacing", "🌱", "Self-monitoring, transfer, and avoiding burnout.", ["metacognition", "transfer", "reflection", "burnout", "rest"], [
                topic!("t1-calibration", "Illusions of Competence & Calibration", "Checking real mastery honestly and kindly.", ["metacognition", "fluency illusion", "calibration"], "https://en.wikipedia.org/wiki/Metacognition"),
                topic!("t2-rest", "Rest Buffers & Long-Horizon Mastery", "Consolidating habits across months without guilt.", ["rest", "habit", "transfer"], "https://en.wikipedia.org/wiki/Consolidation_(memory)"),
            ]),
        ],
    },

    // =======================================================================
    // WING 2 — Comparative World Traditions (Strictly gated to explicit Wing 2)
    // =======================================================================
    CurriculumFramework {
        id: "spine-comparative-religions",
        title: "Comparative World Traditions",
        udc_code: "2",
        udc_label: "Religions & World Traditions",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Comparative_religion",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Neutral, respectful historical overview across global religious and philosophical traditions.",
        units: &[
            unit!("u1-method", 1, "rel_method", "Comparative Study Methods", "🪷", "Academic neutrality, primary texts, and lived practice.", ["comparative religion", "hermeneutics", "ritual", "tradition"], [
                topic!("t1-approach", "Descriptive & Historical Inquiry", "Studying traditions on their own terms.", ["neutrality", "primary text", "ritual"], "https://en.wikipedia.org/wiki/Comparative_religion"),
            ]),
            unit!("u2-dharmic", 2, "rel_dharmic", "Dharmic Traditions", "☸️", "Hinduism, Buddhism, Jainism, and Sikhism in historical context.", ["buddhism", "hinduism", "jainism", "sikhism", "dharma"], [
                topic!("t1-overview", "Dharma, Karman & Ahimsa", "Shared vocabulary and distinct paths across South Asia.", ["dharma", "ahimsa", "sangha"], "https://en.wikipedia.org/wiki/Indian_religions"),
            ]),
            unit!("u3-east-asian", 3, "rel_east_asian", "East Asian Traditions", "☯️", "Daoism, Confucian ethics, Shinto, and Chan/Zen lineages.", ["daoism", "taoism", "confucianism", "shinto", "zen"], [
                topic!("t1-overview", "Harmony, Way & Ancestral Practice", "Texts and practices of China, Korea, and Japan.", ["dao", "ren", "shinto"], "https://en.wikipedia.org/wiki/East_Asian_religions"),
            ]),
            unit!("u4-abrahamic-indigenous", 4, "rel_global", "Abrahamic & Indigenous Traditions", "🌍", "Judaism, Christianity, Islam, Bahá’í, and land-based cosmologies.", ["judaism", "christianity", "islam", "indigenous", "cosmology"], [
                topic!("t1-overview", "Covenant, Community & Land Stewardship", "Comparative ethics and sacred oral histories.", ["covenant", "oral history", "stewardship"], "https://en.wikipedia.org/wiki/World_religions"),
            ]),
        ],
    },

    // =======================================================================
    // WING 3 — Social Sciences, Ecological & Cooperative Economy, Civics, Pedagogy
    // =======================================================================
    CurriculumFramework {
        id: "spine-ecological-cooperative-economy",
        title: "Ecological, Commons & Cooperative Economy",
        udc_code: "330",
        udc_label: "Economics & Commons Governance",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Ecological_economics",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Systems economics grounded in planetary boundaries, commons governance, worker cooperatives, resource accounting, and democratic planning.",
        units: &[
            unit!("u1-biophysical", 1, "econ_biophysical", "Biophysical & Planetary Boundaries", "🌍", "Energy, entropy, ecosystems, and material throughput.", ["ecological economics", "planetary boundary", "throughput", "doughnut", "thermodynamics", "sustainability"], [
                topic!("t1-boundaries", "Economy Embedded in the Biosphere", "Safe operating spaces versus unbounded GDP growth.", ["biosphere", "gdp", "carrying capacity"], "https://en.wikipedia.org/wiki/Ecological_economics"),
                topic!("t2-metabolism", "Social Metabolism & Material Flow", "Tracing energy, water, and mineral lifecycles.", ["material flow", "social metabolism", "entropy"], "https://en.wikipedia.org/wiki/Social_metabolism"),
            ]),
            unit!("u2-commons", 2, "econ_commons", "Commons Governance & Public Goods", "🌾", "Ostrom's design principles, open-source commons, and stewardship.", ["commons", "ostrom", "public good", "stewardship", "open source", "land trust"], [
                topic!("t1-ostrom", "Governing Shared Resources", "Collective rules, monitoring, and polycentric stewardship.", ["ostrom", "polycentric", "commons"], "https://en.wikipedia.org/wiki/Elinor_Ostrom"),
                topic!("t2-digital-commons", "Knowledge & Digital Commons", "Free software, open archives, and peer-to-peer sharing.", ["knowledge commons", "copyleft", "peer production"], "https://en.wikipedia.org/wiki/Commons-based_peer_production"),
            ]),
            unit!("u3-cooperatives", 3, "econ_cooperatives", "Cooperative Enterprise & Labor", "🤝", "Worker ownership, mutualism, federations, and workplace democracy.", ["cooperative", "worker owned", "mutualism", "labor", "union", "solidarity economy"], [
                topic!("t1-worker-coops", "Worker, Consumer & Platform Co-ops", "One-member-one-vote governance and surplus sharing.", ["worker cooperative", "democracy", "rochdale"], "https://en.wikipedia.org/wiki/Worker_cooperative"),
                topic!("t2-solidarity", "Care Work & Unpaid Reproduction", "Accounting for essential care, education, and community labor.", ["care economy", "social reproduction", "mutual aid"], "https://en.wikipedia.org/wiki/Solidarity_economy"),
            ]),
            unit!("u4-resource-accounting", 4, "econ_resource", "Resource-Based Accounting & Circular Systems", "♻️", "Direct biophysical metrics, lifecycle repair, and participatory allocation.", ["resource based", "circular economy", "repair", "right to repair", "degrowth", "planning", "socialism"], [
                topic!("t1-metrics", "Measuring Well-Being & Physical Needs", "Housing, nutrition, energy, health, and ecological footprints.", ["resource accounting", "well-being", "basic needs"], "https://en.wikipedia.org/wiki/Steady-state_economy"),
                topic!("t2-circular", "Durability, Modularity & Open Standards", "Eliminating planned obsolescence through repairable design.", ["circular", "obsolescence", "open hardware"], "https://en.wikipedia.org/wiki/Circular_economy"),
            ]),
            unit!("u5-political-economy", 5, "econ_political", "Comparative Political Economy", "🏛️", "Historical modes of production, public finance, and global trade.", ["political economy", "modes of production", "imperialism", "monetary", "taxation", "trade"], [
                topic!("t1-systems", "Gift, Feudal, Market & Planned Systems", "How societies have organized production and distribution.", ["political economy", "gift economy", "planning"], "https://en.wikipedia.org/wiki/Political_economy"),
                topic!("t2-global", "Unequal Exchange & Global Development", "Supply chains, debt relief, and sovereign capacity.", ["unequal exchange", "sovereignty", "debt"], "https://en.wikipedia.org/wiki/Unequal_exchange"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-economics-finance",
        title: "Economics Foundations (Khan Academy)",
        udc_code: "33",
        udc_label: "Economics",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy outline covering scarcity, microeconomics, macroeconomics, banking, and international trade.",
        units: &[
            unit!("u1-scarcity", 1, "ka_econ_basics", "Scarcity & Opportunity Cost", "⚖️", "Production possibilities, comparative advantage, and tradeoffs.", ["scarcity", "opportunity cost", "ppf", "comparative advantage"], [
                topic!("t1-scarcity", "Basic Economic Concepts", "Tradeoffs, resources, and allocation choices.", ["scarcity", "tradeoff"], "https://www.khanacademy.org/economics-finance-domain/microeconomics/basic-economic-concepts-micro"),
            ]),
            unit!("u2-supply-demand", 2, "ka_econ_markets", "Supply, Demand & Externalities", "📊", "Price signals, elasticity, public goods, and market failures.", ["supply", "demand", "elasticity", "externality", "market failure"], [
                topic!("t1-sd", "Supply, Demand & Equilibrium", "How quantities and prices interact in competitive markets.", ["supply", "demand", "equilibrium"], "https://www.khanacademy.org/economics-finance-domain/microeconomics/supply-demand-equilibrium"),
                topic!("t2-ext", "Externalities & Public Goods", "Pollution, free-rider problems, and collective remedies.", ["externality", "public good"], "https://www.khanacademy.org/economics-finance-domain/microeconomics/market-failure-and-the-role-of-government"),
            ]),
            unit!("u3-macro", 3, "ka_econ_macro", "National Indicators & Macroeconomics", "🏦", "Inflation, employment, fiscal policy, and monetary systems.", ["inflation", "unemployment", "fiscal policy", "central bank", "gdp"], [
                topic!("t1-indicators", "Inflation, Employment & Output", "Reading headline macroeconomic metrics critically.", ["inflation", "unemployment"], "https://www.khanacademy.org/economics-finance-domain/macroeconomics"),
                topic!("t2-policy", "Fiscal & Monetary Stabilization", "Public budgets, interest rates, and aggregate demand.", ["fiscal", "monetary", "interest rate"], "https://www.khanacademy.org/economics-finance-domain/macroeconomics/macro-monetary-policy"),
            ]),
            unit!("u4-trade", 4, "ka_econ_trade", "International Trade & Exchange", "🚢", "Balance of payments, tariffs, and currency regimes.", ["tariff", "exchange rate", "balance of payments", "trade"], [
                topic!("t1-trade", "Open Economy & Trade Balances", "Cross-border capital flows and development impacts.", ["exchange rate", "trade balance"], "https://www.khanacademy.org/economics-finance-domain/macroeconomics/macro-open-economy"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-civics-government",
        title: "Civics, Law & Collective Governance",
        udc_code: "342",
        udc_label: "Constitutional Law & Civics",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy civics outline on constitutional foundations, institutions, civil rights, and democratic participation.",
        units: &[
            unit!("u1-foundations", 1, "civ_foundations", "Foundations of Governance", "📜", "Constitutions, representation, and division of powers.", ["constitution", "separation of powers", "federalism", "democracy"], [
                topic!("t1-const", "Constitutional Frameworks", "Checks, balances, and accountability mechanisms.", ["constitution", "checks and balances"], "https://www.khanacademy.org/humanities/us-government-and-civics"),
            ]),
            unit!("u2-institutions", 2, "civ_institutions", "Legislative, Executive & Judicial Roles", "🏛️", "How laws are drafted, administered, and interpreted.", ["legislature", "executive", "judiciary", "court", "statute"], [
                topic!("t1-branches", "Branches & Public Administration", "Local assemblies, agencies, and courts.", ["legislature", "judiciary"], "https://www.khanacademy.org/humanities/us-government-and-civics"),
            ]),
            unit!("u3-rights", 3, "civ_rights", "Civil Liberties & Human Rights", "🕊️", "Speech, due process, equality, and social movements.", ["civil rights", "civil liberties", "human rights", "due process", "voting"], [
                topic!("t1-liberties", "Due Process & Equal Protection", "Legal safeguards won through civic organizing.", ["due process", "equality", "rights"], "https://www.khanacademy.org/humanities/us-government-and-civics"),
            ]),
            unit!("u4-participation", 4, "civ_participation", "Organizing & Civic Participation", "🗳️", "Coalitions, municipal budgets, media literacy, and voting.", ["civic", "voting", "coalition", "media literacy", "municipal"], [
                topic!("t1-local", "Civic Engagement & Media Literacy", "Evaluating sources and participating in local decisions.", ["civic", "media literacy"], "https://www.khanacademy.org/humanities/us-government-and-civics"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-open-pedagogy",
        title: "Open Pedagogy & Teaching Craft",
        udc_code: "37",
        udc_label: "Education & Pedagogy",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Open_education",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Course design, scaffolding, formative feedback, inclusive accessibility, and open educational resources.",
        units: &[
            unit!("u1-backward", 1, "edu_design", "Backward Design & Learning Goals", "🎯", "Clarifying outcomes before writing lessons or assessments.", ["learning objective", "backward design", "curriculum", "syllabus"], [
                topic!("t1-outcomes", "Observable Outcomes & Scope", "Sequencing beginner foundations gently.", ["objective", "syllabus", "scope"], "https://en.wikipedia.org/wiki/Backward_design"),
            ]),
            unit!("u2-scaffolding", 2, "edu_scaffolding", "Scaffolding & Worked Examples", "🪜", "Gradual release from guided practice to autonomy.", ["scaffolding", "worked example", "zpd", "differentiation"], [
                topic!("t1-zpd", "Zone of Proximal Development", "Matching challenge to learner readiness.", ["scaffolding", "zone of proximal development"], "https://en.wikipedia.org/wiki/Instructional_scaffolding"),
            ]),
            unit!("u3-feedback", 3, "edu_feedback", "Formative Assessment & Feedback", "💬", "Actionable diagnostics without punitive grading.", ["formative assessment", "rubric", "feedback", "mastery learning"], [
                topic!("t1-mastery", "Mastery Learning Loops", "Helping every learner close gaps at their own pace.", ["mastery learning", "formative"], "https://en.wikipedia.org/wiki/Mastery_learning"),
            ]),
            unit!("u4-accessibility", 4, "edu_oer", "Universal Design & OER Sharing", "🌍", "Captions, screen readers, plain language, and CC licensing.", ["universal design", "accessibility", "oer", "creative commons", "captions"], [
                topic!("t1-udl", "Universal Design for Learning", "Designing offline-first courses anyone can reuse.", ["universal design", "oer", "creative commons"], "https://en.wikipedia.org/wiki/Universal_Design_for_Learning"),
            ]),
        ],
    },

    // =======================================================================
    // WING 5 — Mathematics, Physics, Chemistry, Biology & Astronomy (Khan Academy)
    // =======================================================================
    CurriculumFramework {
        id: "ka-arithmetic",
        title: "Arithmetic & Number Sense",
        udc_code: "511",
        udc_label: "Arithmetic & Number Theory",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy core number foundations: place value, four operations, fractions, decimals, ratios, and negative numbers.",
        units: &[
            unit!("u1-whole", 1, "math_whole_numbers", "Place Value & Whole Numbers", "🔢", "Addition, subtraction, rounding, and number lines.", ["place value", "addition", "subtraction", "rounding", "number line"], [
                topic!("t1-add-sub", "Addition & Subtraction Strategies", "Mental math, regrouping, and estimation.", ["addition", "subtraction"], "https://www.khanacademy.org/math/arithmetic"),
            ]),
            unit!("u2-mult-div", 2, "math_mult_div", "Multiplication, Division & Factors", "✖️", "Arrays, area models, primes, GCD, and LCM.", ["multiplication", "division", "factor", "prime", "lcm", "gcd"], [
                topic!("t1-mult", "Multiplication & Division Models", "Area models and inverse relationships.", ["multiplication", "division"], "https://www.khanacademy.org/math/arithmetic"),
                topic!("t2-factors", "Primes, Factors & Multiples", "Fundamental theorem of arithmetic.", ["prime", "factor", "multiple"], "https://www.khanacademy.org/math/arithmetic"),
            ]),
            unit!("u3-fractions", 3, "math_fractions", "Fractions & Equivalence", "½", "Parts of a whole, common denominators, and fraction arithmetic.", ["fraction", "numerator", "denominator", "equivalent fraction"], [
                topic!("t1-frac", "Adding, Multiplying & Dividing Fractions", "Visualizing fractions on number lines.", ["fraction", "denominator"], "https://www.khanacademy.org/math/arithmetic/fraction-arithmetic"),
            ]),
            unit!("u4-decimals-pct", 4, "math_decimals", "Decimals, Ratios & Percents", "💯", "Proportional reasoning, unit rates, and conversions.", ["decimal", "percent", "ratio", "proportion", "unit rate"], [
                topic!("t1-dec", "Decimal Operations & Percents", "Connecting fractions, decimals, and percentages.", ["decimal", "percent", "ratio"], "https://www.khanacademy.org/math/arithmetic"),
            ]),
            unit!("u5-negatives", 5, "math_integers", "Negative Numbers & Exponents", "➖", "Integers, absolute value, order of operations, and roots.", ["negative", "integer", "absolute value", "exponent", "pemdas"], [
                topic!("t1-neg", "Signed Numbers & Order of Operations", "Working fluently below zero and with powers.", ["negative", "absolute value", "exponent"], "https://www.khanacademy.org/math/arithmetic"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-algebra-foundations",
        title: "Pre-Algebra & Algebra 1",
        udc_code: "512",
        udc_label: "Algebra",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy Algebra 1 sequence from linear equations and graphing to systems, factoring, and quadratics.",
        units: &[
            unit!("u1-expressions", 1, "alg_expressions", "Expressions & Variables", "🔤", "Combining like terms, distributive property, and evaluating formulas.", ["variable", "expression", "distributive", "like terms", "algebra"], [
                topic!("t1-vars", "Variables & Equivalent Expressions", "Translating word problems into symbolic form.", ["variable", "distributive"], "https://www.khanacademy.org/math/algebra"),
            ]),
            unit!("u2-linear", 2, "alg_linear", "Linear Equations & Inequalities", "⚖️", "Balancing equations, multi-step solving, and compound inequalities.", ["linear equation", "inequality", "solve for x", "one step"], [
                topic!("t1-solve", "Solving Linear Equations", "Maintaining equality across both sides.", ["linear equation", "solve"], "https://www.khanacademy.org/math/algebra"),
                topic!("t2-ineq", "Inequalities & Solution Intervals", "Graphing solution sets on number lines.", ["inequality", "interval"], "https://www.khanacademy.org/math/algebra"),
            ]),
            unit!("u3-graphing", 3, "alg_graphing", "Slope, Intercepts & Functions", "📉", "Cartesian plane, slope-intercept form, domain, and range.", ["slope", "intercept", "graph", "domain", "range", "function"], [
                topic!("t1-slope", "Slope & Linear Functions", "Connecting tables, graphs, and y = mx + b.", ["slope", "y-intercept", "linear function"], "https://www.khanacademy.org/math/algebra"),
            ]),
            unit!("u4-systems", 4, "alg_systems", "Systems of Equations", "🔀", "Substitution, elimination, and intersection points.", ["system of equations", "substitution", "elimination"], [
                topic!("t1-sys", "Substitution & Elimination", "Solving simultaneous constraints algebraically.", ["system", "elimination", "substitution"], "https://www.khanacademy.org/math/algebra"),
            ]),
            unit!("u5-quadratics", 5, "alg_quadratics", "Polynomials & Quadratics", "📈", "Multiplying binomials, factoring, completing the square, and parabolas.", ["polynomial", "quadratic", "factoring", "parabola", "quadratic formula", "binomial"], [
                topic!("t1-factor", "Multiplying & Factoring Polynomials", "Special products and zero-product property.", ["polynomial", "factoring", "binomial"], "https://www.khanacademy.org/math/algebra"),
                topic!("t2-quad", "Quadratic Formula & Parabolas", "Vertex form, roots, and discriminant.", ["quadratic", "parabola", "discriminant"], "https://www.khanacademy.org/math/algebra"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-geometry",
        title: "Geometry & Spatial Proof",
        udc_code: "514",
        udc_label: "Geometry",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy geometry spine covering angles, rigid transformations, congruence, similarity, right triangles, and circles.",
        units: &[
            unit!("u1-angles", 1, "geo_angles", "Lines, Angles & Transformations", "📐", "Parallel lines, transversals, translations, rotations, and reflections.", ["angle", "parallel", "transversal", "rotation", "reflection", "geometry"], [
                topic!("t1-lines", "Angles & Rigid Transformations", "Isometries and angle relationships.", ["angle", "transformation", "parallel"], "https://www.khanacademy.org/math/geometry"),
            ]),
            unit!("u2-congruence", 2, "geo_congruence", "Congruence & Deductive Proof", "🔺", "SSS, SAS, ASA triangle proofs and quadrilaterals.", ["congruence", "triangle", "sas", "sss", "asa", "proof", "quadrilateral"], [
                topic!("t1-proofs", "Triangle Congruence Proofs", "Writing clear step-by-step geometric justifications.", ["congruence", "triangle proof"], "https://www.khanacademy.org/math/geometry"),
            ]),
            unit!("u3-similarity", 3, "geo_similarity", "Similarity & Right Triangles", "📏", "Scale factors, Pythagorean theorem, and sine/cosine/tangent.", ["similarity", "pythagorean", "hypotenuse", "right triangle", "tangent", "sine", "cosine"], [
                topic!("t1-pyth", "Pythagorean Theorem & Similarity", "Proportional scaling and distance formulas.", ["pythagorean", "similarity"], "https://www.khanacademy.org/math/geometry"),
            ]),
            unit!("u4-circles", 4, "geo_circles", "Circles, Area & 3D Volume", "⭕", "Arcs, chords, radians, surface area, and Cavalieri's principle.", ["circle", "radius", "arc", "circumference", "area", "volume", "surface area"], [
                topic!("t1-circles", "Circle Properties & Radian Measure", "Chords, inscribed angles, and sector area.", ["circle", "inscribed", "arc"], "https://www.khanacademy.org/math/geometry"),
                topic!("t2-solids", "3D Solids, Volume & Cross-Sections", "Prisms, cylinders, cones, and spheres.", ["volume", "sphere", "cylinder"], "https://www.khanacademy.org/math/geometry"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-algebra2-precalculus",
        title: "Algebra 2, Trig & Precalculus",
        udc_code: "517",
        udc_label: "Analysis & Precalculus",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Complex numbers, logarithms, rational functions, unit-circle trigonometry, polar coordinates, and series.",
        units: &[
            unit!("u1-complex", 1, "precalc_complex", "Complex Numbers & Higher Polynomials", "🌀", "Imaginary unit i, synthetic division, and polynomial end behavior.", ["complex number", "imaginary", "cubic", "rational root", "algebra 2"], [
                topic!("t1-complex", "Complex Arithmetic & Polynomial Roots", "Factoring over the complex plane.", ["complex", "imaginary"], "https://www.khanacademy.org/math/algebra2"),
            ]),
            unit!("u2-exp-log", 2, "precalc_logs", "Exponentials & Logarithms", "📈", "Compound growth, natural base e, and logarithmic identities.", ["logarithm", "exponential", "euler", "ln", "half-life"], [
                topic!("t1-logs", "Logarithm Rules & Exponential Models", "Inverting growth equations cleanly.", ["logarithm", "exponential"], "https://www.khanacademy.org/math/algebra2"),
            ]),
            unit!("u3-trig", 3, "precalc_trig", "Unit Circle & Trigonometry", "🌊", "Radians, periodic waveforms, identities, and inverse trig.", ["trigonometry", "unit circle", "radian", "sine", "cosine", "identity", "amplitude"], [
                topic!("t1-circle", "Unit Circle & Sinusoids", "Modeling waves, oscillations, and phase shifts.", ["unit circle", "sinusoid", "radian"], "https://www.khanacademy.org/math/trigonometry"),
            ]),
            unit!("u4-vectors-polar", 4, "precalc_polar", "Vectors, Polar Curves & Series", "🧭", "2D vectors, parametric curves, conic sections, and sequences.", ["polar", "conic", "parametric", "vector", "sequence", "precalculus"], [
                topic!("t1-polar", "Parametric & Polar Coordinates", "Representing orbits, spirals, and trajectories.", ["polar", "parametric", "conic"], "https://www.khanacademy.org/math/precalculus"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-calculus",
        title: "Differential & Integral Calculus",
        udc_code: "517.2",
        udc_label: "Calculus",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy Calculus outline spanning limits, continuity, derivatives, optimization, integrals, and infinite series.",
        units: &[
            unit!("u1-limits", 1, "calc_limits", "Limits & Continuity", "🎯", "Instantaneous intuition, limit laws, squeeze theorem, and asymptotes.", ["limit", "limits", "continuity", "epsilon", "asymptote", "squeeze theorem"], [
                topic!("t1-limits", "Estimating & Evaluating Limits", "One-sided limits, algebraic simplification, and infinity.", ["limit", "continuity"], "https://www.khanacademy.org/math/calculus-1"),
            ]),
            unit!("u2-derivatives", 2, "calc_derivatives", "Derivatives & Differentiation Rules", "∂", "Secant-to-tangent slope, power, product, quotient, and chain rules.", ["derivative", "derivatives", "differentiation", "chain rule", "product rule", "power rule", "tangent line"], [
                topic!("t1-def", "Derivative Definition & Basic Rules", "Instantaneous rate of change.", ["derivative", "tangent line"], "https://www.khanacademy.org/math/calculus-1"),
                topic!("t2-chain", "Chain Rule & Implicit Differentiation", "Differentiating composite and implicit curves.", ["chain rule", "implicit"], "https://www.khanacademy.org/math/calculus-1"),
            ]),
            unit!("u3-applications", 3, "calc_applications", "Optimization & Related Rates", "⛰️", "Critical points, concavity, curve sketching, and L'Hôpital's rule.", ["optimization", "related rates", "concavity", "critical point", "l'hopital"], [
                topic!("t1-opt", "Extrema, Concavity & Optimization", "Finding maxima and minima under constraints.", ["optimization", "concavity"], "https://www.khanacademy.org/math/calculus-1"),
            ]),
            unit!("u4-integrals", 4, "calc_integrals", "Integrals & Fundamental Theorem", "∫", "Riemann sums, antiderivatives, u-substitution, and integration by parts.", ["integral", "integrals", "riemann sum", "antiderivative", "substitution", "area under curve"], [
                topic!("t1-riemann", "Riemann Sums & Definite Integrals", "Accumulating continuous change.", ["riemann", "definite integral"], "https://www.khanacademy.org/math/calculus-1"),
                topic!("t2-ftc", "Fundamental Theorem & Integration Methods", "Linking differentiation and area accumulation.", ["fundamental theorem", "u-substitution", "by parts"], "https://www.khanacademy.org/math/calculus-2"),
            ]),
            unit!("u5-series", 5, "calc_series", "Infinite Series & Taylor Polynomials", "∑", "Convergence tests, power series, and local approximations.", ["taylor series", "power series", "convergence", "maclaurin", "infinite series"], [
                topic!("t1-taylor", "Convergence Tests & Taylor Series", "Approximating transcendental functions with polynomials.", ["taylor", "convergence", "power series"], "https://www.khanacademy.org/math/calculus-2"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-linear-algebra-diffeq",
        title: "Linear Algebra & Differential Equations",
        udc_code: "512.64",
        udc_label: "Linear Algebra & Differential Equations",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Vectors, matrices, determinants, eigenvalues, multivariable gradients, and ordinary differential equations.",
        units: &[
            unit!("u1-vectors", 1, "la_vectors", "Vectors, Dot Products & Spans", "➡️", "Linear combinations, basis vectors, norms, and projections.", ["vector", "dot product", "cross product", "linear combination", "basis", "span"], [
                topic!("t1-span", "Linear Combinations, Span & Independence", "Building vector spaces from basis directions.", ["span", "linear independence"], "https://www.khanacademy.org/math/linear-algebra"),
            ]),
            unit!("u2-matrices", 2, "la_matrices", "Matrices, Transformations & Determinants", "▦", "Matrix multiplication, row reduction, rank, and inverses.", ["matrix", "determinant", "row reduction", "null space", "column space", "inverse"], [
                topic!("t1-transform", "Matrices as Linear Transformations", "Shears, rotations, scaling, and volume determinants.", ["matrix", "determinant", "transformation"], "https://www.khanacademy.org/math/linear-algebra"),
            ]),
            unit!("u3-eigen", 3, "la_eigen", "Eigenvalues, Eigenvectors & Projections", "λ", "Spectral intuition, least squares, and orthogonalization.", ["eigenvalue", "eigenvector", "orthogonal", "least squares", "pca"], [
                topic!("t1-eigen", "Eigenvalues & Diagonalization", "Finding invariant axes of a transformation.", ["eigenvalue", "eigenvector"], "https://www.khanacademy.org/math/linear-algebra"),
            ]),
            unit!("u4-diffeq", 4, "la_diffeq", "Differential Equations & Laplace", "📉", "Slope fields, separable ODEs, harmonic oscillators, and transforms.", ["differential equation", "ode", "slope field", "laplace", "harmonic"], [
                topic!("t1-ode", "First-Order & Second-Order ODEs", "Modeling growth, decay, circuits, and springs.", ["differential equation", "separable"], "https://www.khanacademy.org/math/differential-equations"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-statistics-probability",
        title: "Probability & Statistics",
        udc_code: "519.2",
        udc_label: "Probability & Statistics",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Exploring distributions, probability rules, Bayes' theorem, sampling, confidence intervals, and hypothesis testing.",
        units: &[
            unit!("u1-descriptive", 1, "stat_descriptive", "Distributions & Summary Statistics", "📊", "Mean, median, IQR, variance, standard deviation, and z-scores.", ["mean", "median", "variance", "standard deviation", "histogram", "boxplot", "z-score"], [
                topic!("t1-spread", "Center, Spread & Normal Curves", "Reading distributions without being fooled by averages.", ["standard deviation", "normal distribution"], "https://www.khanacademy.org/math/statistics-probability"),
            ]),
            unit!("u2-probability", 2, "stat_probability", "Probability & Combinatorics", "🎲", "Conditional probability, Bayes' theorem, and random variables.", ["probability", "bayes", "conditional", "binomial", "expected value", "permutation"], [
                topic!("t1-bayes", "Conditional Probability & Bayes", "Updating beliefs accurately with new observations.", ["bayes", "conditional probability"], "https://www.khanacademy.org/math/statistics-probability"),
            ]),
            unit!("u3-inference", 3, "stat_inference", "Sampling & Confidence Intervals", "📏", "Central limit theorem, standard error, and interval estimation.", ["central limit", "confidence interval", "sampling", "margin of error"], [
                topic!("t1-clt", "Sampling Distributions & Confidence", "Connecting sample statistics to population parameters.", ["central limit", "confidence interval"], "https://www.khanacademy.org/math/statistics-probability"),
            ]),
            unit!("u4-hypothesis", 4, "stat_hypothesis", "Hypothesis Testing & Regression", "📉", "Significance tests, p-values, chi-square, and correlation.", ["hypothesis test", "p-value", "t-test", "chi-square", "regression", "correlation"], [
                topic!("t1-reg", "Linear Regression & Residuals", "Correlation versus causation and model diagnostics.", ["regression", "correlation", "residual"], "https://www.khanacademy.org/math/statistics-probability"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-physics",
        title: "Physics: Mechanics to Modern",
        udc_code: "53",
        udc_label: "Physics",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy physics spine from kinematics and forces to energy, electromagnetism, optics, and quantum basics.",
        units: &[
            unit!("u1-kinematics", 1, "phys_kinematics", "Kinematics & Motion", "🚀", "Displacement, velocity, acceleration, and projectile motion.", ["kinematics", "velocity", "acceleration", "projectile", "displacement", "motion"], [
                topic!("t1-motion", "1D & 2D Motion Equations", "Vectors, free fall, and motion graphs.", ["velocity", "acceleration", "projectile"], "https://www.khanacademy.org/science/physics"),
            ]),
            unit!("u2-forces", 2, "phys_forces", "Forces & Newton's Laws", "⚖️", "Free-body diagrams, friction, circular motion, and gravitation.", ["newton", "force", "friction", "gravity", "free body", "centripetal"], [
                topic!("t1-newton", "Newton's Laws & Free-Body Diagrams", "Resolving net forces and static equilibrium.", ["newton", "friction", "gravity"], "https://www.khanacademy.org/science/physics"),
            ]),
            unit!("u3-energy-momentum", 3, "phys_energy", "Work, Energy & Momentum", "⚡", "Conservation laws, kinetic/potential energy, torque, and collisions.", ["kinetic energy", "potential energy", "work", "momentum", "impulse", "torque", "conservation"], [
                topic!("t1-cons", "Conservation of Energy & Momentum", "Solving elastic and inelastic interactions.", ["energy", "momentum", "conservation"], "https://www.khanacademy.org/science/physics"),
            ]),
            unit!("u4-thermo-fluids", 4, "phys_thermo", "Fluids & Thermodynamics", "🌡️", "Pressure, buoyancy, ideal gas law, entropy, and heat engines.", ["thermodynamics", "entropy", "buoyancy", "pressure", "fluid", "heat"], [
                topic!("t1-thermo", "Heat, Entropy & Fluid Statics", "Microscopic motion and macroscopic temperature.", ["thermodynamics", "entropy", "buoyancy"], "https://www.khanacademy.org/science/physics"),
            ]),
            unit!("u5-em-optics", 5, "phys_em", "Electricity, Magnetism & Waves", "🧲", "Electric fields, circuits, Faraday induction, sound, and optics.", ["electric field", "magnetic", "faraday", "optics", "wavelength", "lens", "wave"], [
                topic!("t1-em", "Fields, Circuits & Induction", "Linking charge, current, and magnetic flux.", ["electric field", "magnetic", "induction"], "https://www.khanacademy.org/science/physics"),
                topic!("t2-optics", "Waves, Interference & Optics", "Snell's law, diffraction, and camera lenses.", ["optics", "refraction", "wavelength"], "https://www.khanacademy.org/science/physics"),
            ]),
            unit!("u6-modern", 6, "phys_modern", "Modern & Quantum Physics", "⚛️", "Photons, photoelectric effect, relativity, and atomic spectra.", ["quantum", "photon", "photoelectric", "relativity", "de broglie", "nuclear"], [
                topic!("t1-quantum", "Photons, Spectra & Wave-Particle Duality", "How light and matter behave at small scales.", ["quantum", "photon", "relativity"], "https://www.khanacademy.org/science/physics"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-chemistry",
        title: "General & Organic Chemistry",
        udc_code: "54",
        udc_label: "Chemistry",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Atoms, periodic trends, bonding, stoichiometry, equilibrium, acids/bases, and reaction mechanisms.",
        units: &[
            unit!("u1-atoms", 1, "chem_atoms", "Atoms & Periodic Trends", "⚛️", "Orbitals, isotopes, electronegativity, and ionization energy.", ["atom", "isotope", "orbital", "periodic table", "electron", "electronegativity"], [
                topic!("t1-atom", "Atomic Structure & Electron Configuration", "How shells predict chemical behavior.", ["atom", "electron", "periodic"], "https://www.khanacademy.org/science/chemistry"),
            ]),
            unit!("u2-bonding", 2, "chem_bonding", "Bonding & Molecular Geometry", "🔗", "Ionic, covalent, metallic bonds, Lewis structures, and VSEPR.", ["covalent", "ionic", "lewis structure", "vsepr", "polarity", "hydrogen bond"], [
                topic!("t1-bonds", "Lewis Structures & Intermolecular Forces", "Predicting shape, polarity, and boiling points.", ["covalent", "lewis", "vsepr"], "https://www.khanacademy.org/science/chemistry"),
            ]),
            unit!("u3-stoich", 3, "chem_stoich", "Stoichiometry & Reactions", "🧪", "Moles, balancing equations, limiting reactants, and redox.", ["stoichiometry", "mole", "molarity", "limiting reactant", "redox", "balancing"], [
                topic!("t1-moles", "The Mole & Balancing Equations", "Conserving mass across chemical transformations.", ["mole", "stoichiometry"], "https://www.khanacademy.org/science/chemistry"),
            ]),
            unit!("u4-equilibrium", 4, "chem_equilibrium", "Kinetics, Equilibrium & Acids/Bases", "⚖️", "Rate laws, Le Chatelier's principle, pH, buffers, and Gibbs energy.", ["equilibrium", "le chatelier", "acid", "base", "buffer", "enthalpy", "kinetics"], [
                topic!("t1-ph", "Equilibrium Constants, pH & Buffers", "Dynamic balance in aqueous solutions.", ["equilibrium", "acid", "buffer"], "https://www.khanacademy.org/science/chemistry"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-biology-ecology",
        title: "Biology, Genetics & Ecology",
        udc_code: "57",
        udc_label: "Biology & Ecology",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Cells, metabolism, DNA & genetics, evolution, and interconnected ecosystems.",
        units: &[
            unit!("u1-cells", 1, "bio_cells", "Cells, Membranes & Energy", "🦠", "Organelles, osmosis, cellular respiration, and photosynthesis.", ["cell", "membrane", "mitochondria", "photosynthesis", "respiration", "atp"], [
                topic!("t1-cell", "Cell Structure & Bioenergetics", "How living cells convert sunlight and nutrients into ATP.", ["cell", "photosynthesis", "atp"], "https://www.khanacademy.org/science/biology"),
            ]),
            unit!("u2-genetics", 2, "bio_genetics", "DNA, Genetics & Gene Expression", "🧬", "Mitosis, meiosis, transcription, translation, and inheritance.", ["dna", "rna", "genetics", "mitosis", "meiosis", "allele", "mutation"], [
                topic!("t1-dna", "Central Dogma & Inheritance", "From DNA sequences to proteins and variation.", ["dna", "rna", "genetics"], "https://www.khanacademy.org/science/biology"),
            ]),
            unit!("u3-evolution", 3, "bio_evolution", "Evolution & Biodiversity", "🦴", "Natural selection, genetic drift, speciation, and phylogeny.", ["evolution", "natural selection", "speciation", "phylogeny", "adaptation"], [
                topic!("t1-evo", "Mechanisms of Evolution", "How populations diversify over deep time.", ["evolution", "natural selection"], "https://www.khanacademy.org/science/biology"),
            ]),
            unit!("u4-ecology", 4, "bio_ecology", "Ecology, Carbon Cycles & Symbiosis", "🌿", "Food webs, keystone species, biogeochemical cycles, and biomes.", ["ecology", "ecosystem", "symbiosis", "food web", "carbon cycle", "biodiversity", "biome"], [
                topic!("t1-eco", "Ecosystems & Biogeochemical Cycles", "Mutualism, resilience, and planetary nutrient loops.", ["ecosystem", "symbiosis", "carbon cycle"], "https://www.khanacademy.org/science/biology/ecology"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-astronomy-earth",
        title: "Astronomy & Earth Systems",
        udc_code: "52",
        udc_label: "Astronomy & Cosmology",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "From orbits and plate tectonics to stellar nucleosynthesis, exoplanets, and cosmic timescales.",
        units: &[
            unit!("u1-orbits", 1, "astro_orbits", "Solar System & Orbital Mechanics", "🪐", "Kepler's laws, eclipses, tides, and planetary geology.", ["orbit", "kepler", "solar system", "planet", "eclipse", "moon"], [
                topic!("t1-kepler", "Kepler's Laws & Scale of the Solar System", "Elliptical orbits and gravitational resonance.", ["kepler", "orbit"], "https://www.khanacademy.org/science/cosmology-and-astronomy"),
            ]),
            unit!("u2-stars", 2, "astro_stars", "Stars, Fusion & Nebulae", "⭐", "H-R diagrams, fusion lifecycles, supernovae, and black holes.", ["star", "nebula", "supernova", "fusion", "black hole", "galaxy"], [
                topic!("t1-stars", "Stellar Evolution & Nucleosynthesis", "How stars forge heavy elements and seed nebulae.", ["fusion", "supernova", "nebula"], "https://www.khanacademy.org/science/cosmology-and-astronomy"),
            ]),
            unit!("u3-earth", 3, "astro_earth", "Earth Climate & Plate Tectonics", "🌏", "Atmosphere, greenhouse forcing, ocean currents, and geology.", ["tectonic", "atmosphere", "climate", "geology", "fossil", "ocean current"], [
                topic!("t1-climate", "Atmosphere & Deep Earth Cycles", "Connecting rock cycles to climate stability.", ["tectonic", "atmosphere", "climate"], "https://www.khanacademy.org/science/cosmology-and-astronomy"),
            ]),
        ],
    },

    // =======================================================================
    // WING 6 — Applied Sciences, Health/Anatomy, Electronics & Culinary
    // =======================================================================
    CurriculumFramework {
        id: "spine-anatomy-physiology",
        title: "Human Anatomy & Physiology",
        udc_code: "611",
        udc_label: "Human Anatomy & Medicine",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Outline_of_human_anatomy",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Anatomical directions, musculoskeletal mechanics, nervous, cardiovascular, respiratory, and immune systems.",
        units: &[
            unit!("u1-orientation", 1, "anat_orientation", "Anatomical Planes & Tissues", "🧍", "Sagittal/coronal/transverse planes and epithelial/connective tissues.", ["anatomical plane", "sagittal", "coronal", "tissue", "epithelium", "anatomy"], [
                topic!("t1-planes", "Directional Terms & Major Tissues", "Shared vocabulary for spatial body maps.", ["sagittal", "anterior", "posterior"], "https://en.wikipedia.org/wiki/Anatomical_plane"),
            ]),
            unit!("u2-musculoskeletal", 2, "anat_musculoskeletal", "Skeletal & Muscular Systems", "🦴", "Bones, joints, muscle attachments, levers, and movement.", ["bone", "femur", "muscle", "tendon", "joint", "skeleton", "ligament"], [
                topic!("t1-skel", "Axial & Appendicular Skeleton", "Joints, cartilage, and biomechanical levers.", ["skeleton", "joint", "muscle"], "https://en.wikipedia.org/wiki/Human_skeleton"),
            ]),
            unit!("u3-cardio-resp", 3, "anat_cardio", "Cardiovascular & Respiratory Systems", "🫀", "Heart chambers, circulation loops, alveoli, and gas exchange.", ["heart", "artery", "vein", "lung", "alveoli", "oxygen", "blood pressure"], [
                topic!("t1-heart", "Heart Valves & Pulmonary Circulation", "Tracing blood and oxygen delivery.", ["heart", "artery", "alveoli"], "https://en.wikipedia.org/wiki/Circulatory_system"),
            ]),
            unit!("u4-nervous", 4, "anat_nervous", "Nervous System & Senses", "🧠", "Neurons, action potentials, cranial nerves, and brain regions.", ["neuron", "synapse", "action potential", "brain", "cortex", "spinal cord"], [
                topic!("t1-neuron", "Neurons, Synapses & Sensory Pathways", "Electrical signaling and homeostasis.", ["neuron", "synapse", "cortex"], "https://en.wikipedia.org/wiki/Nervous_system"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-electronics-embedded",
        title: "Electronics, Circuits & KiCad",
        udc_code: "621.38",
        udc_label: "Electronics & Electrical Engineering",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://docs.kicad.org/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Voltage, current, DC/AC circuits, semiconductors, microcontrollers, sensors, and open PCB layout.",
        units: &[
            unit!("u1-ohm", 1, "elec_ohm", "Voltage, Current & Ohm's Law", "⚡", "Charge flow, resistance, power, series and parallel networks.", ["voltage", "current", "resistor", "ohm", "series", "parallel", "circuit"], [
                topic!("t1-ohm", "Ohm's Law & Kirchhoff Rules", "Analyzing simple resistive loops.", ["ohm", "kirchhoff", "resistor"], "https://en.wikipedia.org/wiki/Ohm%27s_law"),
            ]),
            unit!("u2-reactive", 2, "elec_reactive", "Capacitors, Inductors & AC", "〰️", "RC timing, filters, impedance, and decoupling.", ["capacitor", "inductor", "impedance", "filter", "decoupling", "pwm"], [
                topic!("t1-rc", "RC Filters & Energy Storage", "Smoothing power rails and shaping audio signals.", ["capacitor", "filter", "impedance"], "https://en.wikipedia.org/wiki/RC_circuit"),
            ]),
            unit!("u3-semiconductors", 3, "elec_semi", "Diodes, Transistors & Op-Amps", "💡", "Rectifiers, MOSFET switching, amplification, and voltage regulators.", ["diode", "transistor", "mosfet", "op-amp", "led", "regulator"], [
                topic!("t1-mosfet", "Switching Loads with Transistors", "Driving motors and LEDs safely from logic pins.", ["mosfet", "diode", "op-amp"], "https://en.wikipedia.org/wiki/MOSFET"),
            ]),
            unit!("u4-pcb", 4, "elec_pcb", "Schematics, PCB Layout & Microcontrollers", "🔌", "KiCad schematics, footprints, ground planes, I2C/SPI, and soldering.", ["kicad", "pcb", "schematic", "footprint", "microcontroller", "i2c", "spi", "soldering"], [
                topic!("t1-kicad", "From Schematic to Gerber Files", "Open-hardware boards you can inspect and repair.", ["kicad", "pcb", "gerber"], "https://docs.kicad.org/"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-culinary-agroecology",
        title: "Culinary Science & Agroecology",
        udc_code: "641",
        udc_label: "Culinary Arts & Food Systems",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Agroecology",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Knife safety, heat transfer, fermentation, baking chemistry, nutrition, and regenerative soil-to-table stewardship.",
        units: &[
            unit!("u1-prep", 1, "cook_prep", "Knife Skills & Mise en Place", "🔪", "Safe cuts, sanitation, station setup, and flavor foundations.", ["knife", "mise en place", "sanitation", "dice", "julienne", "cooking"], [
                topic!("t1-knife", "Grip, Cuts & Kitchen Workflow", "Building calm repeatable cooking habits.", ["knife", "mise en place"], "https://en.wikipedia.org/wiki/Mise_en_place"),
            ]),
            unit!("u2-heat", 2, "cook_heat", "Heat Transfer & Seasoning", "🔥", "Maillard browning, steaming, braising, salt/acid/fat balance.", ["maillard", "braise", "sear", "steam", "seasoning", "acidity", "emulsion"], [
                topic!("t1-maillard", "Browning, Emulsions & Balance", "Controlling texture and aromatics across cuisines.", ["maillard", "emulsion"], "https://en.wikipedia.org/wiki/Maillard_reaction"),
            ]),
            unit!("u3-ferment-bake", 3, "cook_ferment", "Baking & Fermentation", "🍞", "Gluten networks, sourdough starters, lactic ferments, and preservation.", ["sourdough", "fermentation", "yeast", "gluten", "pickle", "baking"], [
                topic!("t1-ferment", "Wild Yeast & Lactic Fermentation", "Living cultures for bread and long-keeping foods.", ["sourdough", "fermentation"], "https://en.wikipedia.org/wiki/Fermentation_in_food_processing"),
            ]),
            unit!("u4-agroecology", 4, "cook_soil", "Soil Health & Community Gardens", "🌱", "Composting, companion planting, seed saving, and local food webs.", ["compost", "agroecology", "seed saving", "companion planting", "soil", "permaculture"], [
                topic!("t1-soil", "Compost & Polyculture Growing", "Closing nutrient loops close to home.", ["compost", "agroecology"], "https://en.wikipedia.org/wiki/Agroecology"),
            ]),
        ],
    },

    // =======================================================================
    // WING 7 — Arts, Music, Filmmaking & Solarpunk Architecture
    // =======================================================================
    CurriculumFramework {
        id: "spine-music-theory",
        title: "Music Theory & Composition",
        udc_code: "781",
        udc_label: "Music Theory",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Music_theory",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Pitch, rhythm, scales, intervals, chords, voice leading, form, and ear training.",
        units: &[
            unit!("u1-pitch-rhythm", 1, "mus_rhythm", "Pitch, Clefs & Rhythm", "🎼", "Time signatures, subdivisions, syncopation, and reading staves.", ["rhythm", "meter", "time signature", "tempo", "treble clef", "bass clef", "note"], [
                topic!("t1-meter", "Beat, Subdivision & Syncopation", "Internalizing groove before writing notation.", ["rhythm", "meter", "syncopation"], "https://en.wikipedia.org/wiki/Rhythm"),
            ]),
            unit!("u2-scales", 2, "mus_scales", "Scales, Modes & Intervals", "🎹", "Half/whole steps, circle of fifths, major/minor, and modes.", ["scale", "interval", "circle of fifths", "major", "minor", "mode", "dorian"], [
                topic!("t1-intervals", "Intervals & Key Signatures", "Recognizing emotional color by ear.", ["interval", "circle of fifths", "scale"], "https://en.wikipedia.org/wiki/Interval_(music)"),
            ]),
            unit!("u3-chords", 3, "mus_chords", "Triads, Seventh Chords & Harmony", "🎸", "Diatonic progressions, cadences, inversions, and borrowing.", ["chord", "triad", "cadence", "inversion", "harmony", "progression", "seventh"], [
                topic!("t1-harmony", "Functional Harmony & Cadences", "Tension, suspension, and resolution.", ["chord", "cadence", "progression"], "https://en.wikipedia.org/wiki/Chord_progression"),
            ]),
            unit!("u4-form", 4, "mus_form", "Voice Leading, Counterpoint & Form", "🎧", "Motif development, phrasing, arrangement, and dynamics.", ["voice leading", "counterpoint", "motif", "arrangement", "form", "timbre"], [
                topic!("t1-motif", "Developing Melodies & Texture", "Turning short motifs into complete pieces.", ["counterpoint", "motif", "arrangement"], "https://en.wikipedia.org/wiki/Musical_form"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-drawing-color",
        title: "Drawing, Form & Color Theory",
        udc_code: "741",
        udc_label: "Drawing & Visual Art",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Drawing",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Line confidence, perspective construction, value & light, color harmony, anatomy gesture, and composition.",
        units: &[
            unit!("u1-line", 1, "art_line", "Line Control & Observation", "✏️", "Gesture, contour drawing, sighting proportions, and negative space.", ["gesture", "contour", "line weight", "proportion", "sketch", "drawing"], [
                topic!("t1-gesture", "Gesture & Negative Space", "Drawing what you actually see with fluid energy.", ["gesture", "contour"], "https://en.wikipedia.org/wiki/Gesture_drawing"),
            ]),
            unit!("u2-perspective", 2, "art_perspective", "Perspective & 3D Construction", "📐", "1/2/3-point perspective, ellipses, horizon lines, and boxes in space.", ["perspective", "vanishing point", "horizon line", "foreshortening", "ellipse"], [
                topic!("t1-vp", "Vanishing Points & Horizon Lines", "Grounding environments and props convincingly.", ["perspective", "vanishing point"], "https://en.wikipedia.org/wiki/Perspective_(graphical)"),
            ]),
            unit!("u3-value", 3, "art_value", "Value, Light & Shadow", "🌗", "Core shadows, bounce light, cast shadows, and atmospheric depth.", ["value", "shading", "core shadow", "rim light", "chiaroscuro", "contrast"], [
                topic!("t1-light", "Light Planes & Terminators", "Sculpting readable form before touching color.", ["value", "core shadow", "bounce light"], "https://en.wikipedia.org/wiki/Chiaroscuro"),
            ]),
            unit!("u4-color-comp", 4, "art_color", "Color Harmony & Composition", "🎨", "Hue/chroma/value, temperature contrast, focal points, and pacing.", ["color theory", "chroma", "complementary", "composition", "rule of thirds", "palette"], [
                topic!("t1-palette", "Color Temperature & Visual Hierarchy", "Painterly palettes with electric focal accents.", ["color theory", "temperature", "composition"], "https://en.wikipedia.org/wiki/Color_theory"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-filmmaking-cinematography",
        title: "Filmmaking & Virtual Cinema Studio",
        udc_code: "791",
        udc_label: "Film & Cinematography",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Filmmaking",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "End-to-end narrative and documentary craft: script, storyboards, lenses, lighting, camera rigs, sound, editing, and open distribution.",
        units: &[
            unit!("u1-story", 1, "film_story", "Story, Script & Documentary Structure", "📝", "Fountain scripts, three-act beats, documentary ethics, and outlines.", ["screenplay", "fountain", "storyboard", "documentary", "story", "previs"], [
                topic!("t1-script", "Writing Narrative & Documentary Treatments", "Clear visual storytelling from idea to shot list.", ["screenplay", "treatment", "storyboard"], "https://en.wikipedia.org/wiki/Screenwriting"),
            ]),
            unit!("u2-optics", 2, "film_optics", "Lenses, Exposure & Framing", "📷", "Focal length, aperture/DoF, shutter angle, aspect ratios, and blocking.", ["focal length", "aperture", "depth of field", "shutter", "framing", "lens", "camera"], [
                topic!("t1-dof", "Focal Length, Aperture & Shutter", "How physical and virtual optics shape emotion.", ["focal length", "aperture", "depth of field"], "https://en.wikipedia.org/wiki/Cinematography"),
            ]),
            unit!("u3-lighting-rigs", 3, "film_lighting", "Lighting Eras & Camera Movement", "🎬", "Silent/noir/Technicolor/16mm lighting, dolly, crane, and Steadicam.", ["dolly", "crane", "steadicam", "noir", "technicolor", "three-point", "cinematography"], [
                topic!("t1-eras", "Historical & Modern Lighting Labs", "High-key, chiaroscuro, practicals, and LUT grading.", ["noir", "technicolor", "lighting"], "https://en.wikipedia.org/wiki/Film_lighting"),
                topic!("t2-rigs", "Dolly, Crane, Gimbal & Handheld Rigs", "Motivated camera movement and actor blocking.", ["dolly", "crane", "steadicam"], "https://en.wikipedia.org/wiki/Camera_movement"),
            ]),
            unit!("u4-sound-edit", 4, "film_post", "Sound Design, Editing & Color", "🎞️", "Foley, ADR, Ardour mixing, Kdenlive continuity cuts, and pacing.", ["editing", "montage", "kdenlive", "ardour", "foley", "color grading", "lut", "subtitle"], [
                topic!("t1-cut", "Continuity Editing & Montage", "Rhythm, Kuleshov effect, J/L cuts, and sound bridges.", ["editing", "montage", "j-cut"], "https://en.wikipedia.org/wiki/Film_editing"),
            ]),
            unit!("u5-distribution", 5, "film_dist", "Open Captions & P2P Distribution", "📡", "Aegisub subtitles, PeerTube/ActivityPub federation, and archival masters.", ["peertube", "subtitle", "aegisub", "distribution", "archive", "open video"], [
                topic!("t1-share", "Open Video & Peer-to-Peer Publishing", "Sharing films with captions and zero platform lock-in.", ["peertube", "aegisub", "open video"], "https://en.wikipedia.org/wiki/PeerTube"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-solarpunk-architecture",
        title: "Sustainable & Civic Architecture",
        udc_code: "72",
        udc_label: "Architecture",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Sustainable_architecture",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Site analysis, passive solar comfort, accessible circulation, structural massing, and open BIM documentation.",
        units: &[
            unit!("u1-site", 1, "arch_site", "Site, Climate & Sun Paths", "☀️", "Prevailing winds, shading, rainwater harvesting, and ecology.", ["site analysis", "passive solar", "ventilation", "shading", "microclimate", "architecture"], [
                topic!("t1-solar", "Passive Solar & Natural Ventilation", "Designing cozy spaces that work with climate.", ["passive solar", "ventilation"], "https://en.wikipedia.org/wiki/Passive_solar_building_design"),
            ]),
            unit!("u2-circulation", 2, "arch_space", "Spatial Program & Universal Access", "♿", "Ramps, clear widths, sightlines, acoustics, and civic gathering spaces.", ["circulation", "accessibility", "ramp", "floor plan", "acoustic", "public space"], [
                topic!("t1-access", "Barrier-Free Inclusive Design", "Designing welcoming spaces for every body and mobility aid.", ["accessibility", "universal design", "ramp"], "https://en.wikipedia.org/wiki/Universal_design"),
            ]),
            unit!("u3-materials", 3, "arch_materials", "Timber, Earth & Low-Carbon Materials", "🪵", "Thermal mass, insulation, repairable assemblies, and lifecycle carbon.", ["mass timber", "rammed earth", "insulation", "thermal mass", "embodied carbon"], [
                topic!("t1-timber", "Biogenic & Repairable Assemblies", "Balancing strength, warmth, and local sourcing.", ["mass timber", "embodied carbon"], "https://en.wikipedia.org/wiki/Sustainable_architecture"),
            ]),
            unit!("u4-bim", 4, "arch_bim", "Open BIM & Plans (IFC)", "📐", "Plans, sections, elevations, and interoperable IFC models.", ["ifc", "bim", "bonsai", "elevation", "section drawing", "cad"], [
                topic!("t1-ifc", "Interoperable Open BIM Workflows", "Coordinating structure, daylight, and models cleanly.", ["ifc", "bim", "elevation"], "https://en.wikipedia.org/wiki/Industry_Foundation_Classes"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-art-history",
        title: "Art History & Visual Culture",
        udc_code: "7.03",
        udc_label: "Art History",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy global art history survey from ancient craft to modern design movements.",
        units: &[
            unit!("u1-ancient", 1, "ah_ancient", "Prehistoric & Ancient Visual Traditions", "🏺", "Cave art, Mesopotamia, Egypt, Indus, and Mesoamerican monuments.", ["cave art", "ancient art", "sculpture", "relief", "mesopotamia"], [
                topic!("t1-anc", "Early Symbolism & Sacred Spaces", "Material craft and communal memory.", ["ancient", "sculpture"], "https://www.khanacademy.org/humanities/art-history"),
            ]),
            unit!("u2-medieval-global", 2, "ah_global", "Medieval, Silk Road & Global Craft", "🕌", "Mosaics, illuminated manuscripts, calligraphy, ceramics, and textiles.", ["mosaic", "manuscript", "calligraphy", "silk road", "ceramics", "textile"], [
                topic!("t1-craft", "Cross-Cultural Exchange in Craft", "Pigments, weaving, and architecture along trade routes.", ["calligraphy", "ceramics"], "https://www.khanacademy.org/humanities/art-history"),
            ]),
            unit!("u3-modern", 3, "ah_modern", "Modernism, Design & New Media", "🖼️", "Impressionism, Bauhaus, muralism, cinema, and contemporary public art.", ["impressionism", "bauhaus", "mural", "modernism", "contemporary art"], [
                topic!("t1-mod", "From Atelier to Community Mural & Film", "Expanding who makes and owns visual culture.", ["bauhaus", "mural", "modernism"], "https://www.khanacademy.org/humanities/art-history"),
            ]),
        ],
    },

    // =======================================================================
    // WING 8 — Languages, Linguistics & Writing
    // =======================================================================
    CurriculumFramework {
        id: "spine-language-acquisition",
        title: "Language Learning Roadmap",
        udc_code: "811",
        udc_label: "World Languages",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Common_European_Framework_of_Reference_for_Languages",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Universal CEFR-aligned acquisition progression reference used to organize loose vocabulary, audio, and grammar lessons for any language.",
        units: &[
            unit!("u1-sounds", 1, "pronunciation", "Pronunciation & Alphabet", "🗣️", "Phonemes, script, stress, rhythm, and intonation.", ["alphabet", "pronunciation", "umlaut", "phonetics", "tone", "script", "vowel"], [
                topic!("t1-sounds", "Core Sounds, Rhythm & Writing System", "Listening accurately before memorizing spelling.", ["alphabet", "pronunciation"], "https://en.wikipedia.org/wiki/International_Phonetic_Alphabet"),
            ]),
            unit!("u2-greetings", 2, "greetings_intro", "Greetings & Introductions", "👋", "Hello, goodbye, names, polite requests, and basic pronouns.", ["greeting", "hello", "goodbye", "introduce", "name", "polite", "courtesy"], [
                topic!("t1-hello", "Meeting Neighbors & Polite Openers", "Everyday opening expressions.", ["greeting", "introduce"], "https://en.wikipedia.org/wiki/Common_European_Framework_of_Reference_for_Languages"),
            ]),
            unit!("u3-nouns", 3, "nouns_gender", "Nouns & Gender", "🏷️", "Articles, grammatical gender, plurals, and classifiers.", ["noun", "gender", "article", "plural", "der die das", "classifier"], [
                topic!("t1-gender", "Articles, Gender & Plurals", "Pairing every noun with its article and sound.", ["noun", "gender", "plural"], "https://en.wikipedia.org/wiki/Grammatical_gender"),
            ]),
            unit!("u4-verbs", 4, "verbs", "Verbs & Tenses", "⚡", "Present conjugation, modals, separable verbs, and past tenses.", ["verb", "conjugation", "present", "modal", "past tense", "perfekt"], [
                topic!("t1-present", "Core Verbs & Present Tense", "Describing everyday actions and abilities.", ["verb", "conjugation"], "https://en.wikipedia.org/wiki/Grammatical_conjugation"),
            ]),
            unit!("u5-syntax", 5, "sentence_structure", "Sentence Structure", "🔗", "Word order, questions, negation, and subordinate clauses.", ["word order", "question", "negation", "clause", "syntax", "conjunction"], [
                topic!("t1-order", "Questions, Negation & Word Order", "Building clear natural sentences.", ["word order", "negation", "question"], "https://en.wikipedia.org/wiki/Word_order"),
            ]),
            unit!("u6-cases", 6, "cases", "Cases & Prepositions", "🧭", "Subjects, objects, recipients, location vs. movement.", ["case", "nominative", "accusative", "dative", "genitive", "declension"], [
                topic!("t1-cases", "Marking Roles in a Sentence", "Connecting verbs, prepositions, and noun roles.", ["nominative", "accusative", "dative"], "https://en.wikipedia.org/wiki/Grammatical_case"),
            ]),
            unit!("u7-everyday", 7, "food_dining", "Everyday Scenes & Practical Dialogue", "🍽️", "Cafés, markets, transit, time, home, and health.", ["food", "coffee", "cafe", "bakery", "restaurant", "menu", "ordering"], [
                topic!("t1-cafe", "Ordering, Shopping & Navigating Daily Life", "Practicing real conversations step by step.", ["food", "restaurant", "shopping"], "https://en.wikipedia.org/wiki/Common_European_Framework_of_Reference_for_Languages"),
            ]),
            unit!("u8-moods", 8, "passive_subjunctive", "Passive & Polite Moods", "🎭", "Conditional, hypothetical, subjunctive, and nuanced discourse.", ["passive", "subjunctive", "conditional", "konjunktiv", "polite mood"], [
                topic!("t1-mood", "Nuance, Requests & Hypotheticals", "Expressing possibilities smoothly.", ["subjunctive", "passive"], "https://en.wikipedia.org/wiki/Subjunctive_mood"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-grammar-reading",
        title: "Grammar, Composition & Rhetoric",
        udc_code: "808",
        udc_label: "Rhetoric & Writing",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Parts of speech, punctuation, syntax clarity, close reading, and persuasive writing structure.",
        units: &[
            unit!("u1-pos", 1, "writ_pos", "Parts of Speech & Phrases", "🔤", "Nouns, verbs, modifiers, prepositional phrases, and agreement.", ["parts of speech", "noun", "verb", "modifier", "grammar"], [
                topic!("t1-pos", "Clear Subjects, Verbs & Modifiers", "Spotting structure inside complex prose.", ["parts of speech", "agreement"], "https://www.khanacademy.org/humanities/grammar"),
            ]),
            unit!("u2-punctuation", 2, "writ_punct", "Punctuation & Sentence Rhythm", "✒️", "Commas, colons, semicolons, dashes, and parallel structure.", ["punctuation", "comma", "semicolon", "colon", "clause"], [
                topic!("t1-punct", "Punctuating for Clarity & Breath", "Guiding the reader cleanly through ideas.", ["punctuation", "semicolon"], "https://www.khanacademy.org/humanities/grammar"),
            ]),
            unit!("u3-rhetoric", 3, "writ_rhetoric", "Reading Closely & Argument Writing", "📖", "Claims, evidence, counterarguments, tone, and revision.", ["rhetoric", "essay", "thesis", "counterargument", "revision", "tone"], [
                topic!("t1-essay", "Evidence, Voice & Revision", "Editing drafts down to vivid, honest prose.", ["thesis", "rhetoric", "revision"], "https://www.khanacademy.org/humanities/grammar"),
            ]),
        ],
    },

    // =======================================================================
    // WING 9 — Geography, World History & Social/Labor History
    // =======================================================================
    CurriculumFramework {
        id: "ka-world-history",
        title: "World History Foundations",
        udc_code: "94",
        udc_label: "World History",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Khan Academy global history outline spanning early agrarian societies, trade networks, cultural exchange, industrialization, and modern interdependence.",
        units: &[
            unit!("u1-early", 1, "wh_early", "Early Societies & Agriculture", "🌾", "Foraging, domestication, river valleys, writing, and cities.", ["agriculture", "mesopotamia", "neolithic", "bronze age", "civilization", "history"], [
                topic!("t1-agri", "Neolithic Transition & Early Cities", "Water, grain, writing, and early communal storage.", ["neolithic", "agriculture"], "https://www.khanacademy.org/humanities/world-history"),
            ]),
            unit!("u2-networks", 2, "wh_networks", "Regional Networks & Exchange", "🐫", "Silk Roads, Indian Ocean trade, Saharan routes, and scientific exchange.", ["silk road", "indian ocean", "trade network", "exchange", "medieval"], [
                topic!("t1-silk", "Knowledge & Goods Across Continents", "How diverse regions exchanged astronomy, paper, and textiles.", ["silk road", "exchange"], "https://www.khanacademy.org/humanities/world-history"),
            ]),
            unit!("u3-industrial", 3, "wh_industrial", "Enclosures, Industry & Labor", "⚙️", "Agrarian change, steam power, migration, and labor organizing.", ["industrial revolution", "enclosure", "labor", "union", "factory", "steam"], [
                topic!("t1-ind", "Industrial Transformation & Workers", "Everyday life, urban growth, and collective bargaining.", ["industrial", "labor", "enclosure"], "https://www.khanacademy.org/humanities/world-history"),
            ]),
            unit!("u4-modern", 4, "wh_modern", "Decolonization & Global Interdependence", "🌐", "Anti-colonial movements, non-alignment, climate diplomacy, and cooperation.", ["decolonization", "non-aligned", "globalization", "20th century", "diplomacy"], [
                topic!("t1-decol", "Self-Determination & Contemporary Commons", "Shaping equitable international futures.", ["decolonization", "interdependence"], "https://www.khanacademy.org/humanities/world-history"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "spine-geography-social-history",
        title: "Cartography, Biomes & Social History",
        udc_code: "930.85",
        udc_label: "Social, Labor & Cultural History",
        provider: "anamnesis_open_spine",
        instructor: "Anamnesis Subject Roadmap",
        license: OPEN_SPINE_LICENSE,
        attribution_notice: "Open subject roadmap maintained by the Anamnesis Commons (CC BY-SA 4.0).",
        attribution_url: "https://en.wikipedia.org/wiki/Social_history",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Connecting physical geography and OpenStreetMap cartography with everyday social, labor, and cooperative history.",
        units: &[
            unit!("u1-cartography", 1, "geo_cartography", "Cartography, Projections & OSM", "🗺️", "Map projections, elevation contours, scale, and OpenStreetMap.", ["cartography", "projection", "openstreetmap", "osm", "contour", "latitude", "geography"], [
                topic!("t1-proj", "Map Projections & Bias Awareness", "Equal-area projections and community-maintained maps.", ["projection", "openstreetmap"], "https://en.wikipedia.org/wiki/Map_projection"),
            ]),
            unit!("u2-biomes", 2, "geo_biomes", "Watersheds, Biomes & Settlement", "⛰️", "Rivers, climates, transit corridors, and resilient towns.", ["watershed", "biome", "settlement", "river", "mountain", "climate zone"], [
                topic!("t1-water", "Watersheds & Bioregional Thinking", "Mapping neighborhoods by water and ecology.", ["watershed", "bioregion"], "https://en.wikipedia.org/wiki/Bioregionalism"),
            ]),
            unit!("u3-labor-history", 3, "hist_labor", "Guilds, Commons & Labor History", "⚒️", "Peasant commons, printing guilds, mutual-aid societies, and labor movements.", ["labor history", "guild", "mutual aid", "strike", "cooperative history", "commons"], [
                topic!("t1-mutual", "Everyday Organizing & Mutual Aid", "How working communities built schools, libraries, and safety nets.", ["mutual aid", "labor history"], "https://en.wikipedia.org/wiki/Social_history"),
            ]),
            unit!("u4-solidarity", 4, "hist_solidarity", "Global Solidarities & Shared Futures", "🕊️", "Anti-colonial solidarity, public science, and ecological cooperation.", ["solidarity", "internationalism", "public library", "open knowledge", "history"], [
                topic!("t1-public", "Public Libraries & Universal Knowledge", "Preserving cultural heritage as a living commons.", ["public library", "solidarity"], "https://en.wikipedia.org/wiki/History_of_libraries"),
            ]),
        ],
    },

    // =======================================================================
    // MIT OPENCOURSEWARE — 12 Flagship Video Lecture & OCW Scholar Courses
    // (Appended after Khan/Spine defaults to preserve canonical stage lookup.)
    // =======================================================================
    CurriculumFramework {
        id: "mit-6-0001-python",
        title: "MIT 6.0001: CS & Programming in Python",
        udc_code: "004.43",
        udc_label: "Python Programming",
        provider: "mit_ocw",
        instructor: "Prof. Ana Bell, Prof. Eric Grimson & Prof. John Guttag",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Complete MIT video lecture course introducing computational thinking, Python data structures, recursion, testing, OOP, and algorithmic efficiency.",
        units: &[
            unit!("u1-computation", 1, "cs_programming", "What Is Computation & Branching", "🐍", "Objects, expressions, conditionals, strings, and loops.", ["python", "computation", "branching", "loop", "string"], [
                topic!("t1-comp", "Lecture 1: What Is Computation?", "Declarative vs. imperative knowledge, recipes, and Python basics.", ["computation", "python", "algorithm"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-1-what-is-computation/", "ia:MIT6.0001F16:1"),
                topic!("t2-branch", "Lecture 2: Branching & Iteration", "Strings, input/output, comparisons, while and for loops.", ["branching", "iteration", "while loop", "for loop"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-2-branching-and-iteration/", "ia:MIT6.0001F16:2"),
                topic!("t3-strings", "Lecture 3: String Manipulation & Bisection", "Guess-and-check, approximation, and bisection search.", ["bisection search", "approximation", "strings"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-3-string-manipulation-guess-and-check-approximations-bisection/", "ia:MIT6.0001F16:3"),
            ]),
            unit!("u2-abstraction", 2, "cs_programming", "Functions, Collections & Recursion", "🧩", "Decomposition, tuples, lists, dictionaries, and recursion.", ["function", "tuple", "list", "dictionary", "recursion"], [
                topic!("t1-decomp", "Lecture 4: Decomposition & Functions", "Scope, abstraction, and clean modular Python functions.", ["decomposition", "abstraction", "scope"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-4-decomposition-abstraction-and-functions/", "ia:MIT6.0001F16:4"),
                topic!("t2-lists", "Lecture 5: Tuples, Lists & Mutability", "Aliasing, cloning, and side effects in Python collections.", ["tuple", "list", "aliasing", "mutability"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-5-tuples-lists-aliasing-mutability-and-cloning/", "ia:MIT6.0001F16:5"),
                topic!("t3-recursion", "Lecture 6: Recursion & Dictionaries", "Base cases, recursive calls, Fibonacci, and memoization.", ["recursion", "dictionary", "memoization"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-6-recursion-and-dictionaries/", "ia:MIT6.0001F16:6"),
            ]),
            unit!("u3-testing-oop", 3, "cs_programming", "Testing, Debugging & OOP", "🧪", "Black/glass-box testing, exceptions, classes, and inheritance.", ["testing", "debugging", "exception", "class", "inheritance", "oop"], [
                topic!("t1-debug", "Lecture 7: Testing, Debugging & Exceptions", "Defensive programming, assertions, and systematic debugging.", ["testing", "debugging", "exceptions"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-7-testing-debugging-exceptions-and-assertions/", "ia:MIT6.0001F16:7"),
                topic!("t2-oop", "Lecture 8: Object-Oriented Programming", "Defining classes, methods, attributes, and data abstraction.", ["oop", "class", "method"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-8-object-oriented-programming/", "ia:MIT6.0001F16:8"),
                topic!("t3-inherit", "Lecture 9: Python Classes & Inheritance", "Class hierarchies, overriding methods, and class variables.", ["inheritance", "subclass", "python class"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-9-python-classes-and-inheritance/", "ia:MIT6.0001F16:9"),
            ]),
            unit!("u4-complexity", 4, "cs_algorithms", "Program Efficiency & Sorting", "⚡", "Big-O growth orders, binary search, merge sort, and complexity.", ["big o", "complexity", "searching", "sorting", "merge sort"], [
                topic!("t1-eff1", "Lecture 10: Program Efficiency (Part 1)", "Measuring growth rate and asymptotic notation.", ["efficiency", "big o", "orders of growth"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-10-understanding-program-efficiency-part-1/", "ia:MIT6.0001F16:10"),
                topic!("t2-eff2", "Lecture 11: Program Efficiency (Part 2)", "Constant, logarithmic, polynomial, and exponential complexity.", ["complexity classes", "logarithmic", "exponential"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-11-understanding-program-efficiency-part-2/", "ia:MIT6.0001F16:11"),
                topic!("t3-sort", "Lecture 12: Searching & Sorting", "Bubble, selection, and divide-and-conquer merge sort.", ["searching", "sorting", "merge sort"], "https://ocw.mit.edu/courses/6-0001-introduction-to-computer-science-and-programming-in-python-fall-2016/resources/lecture-12-searching-and-sorting/", "ia:MIT6.0001F16:12"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-6-006-algorithms",
        title: "MIT 6.006: Introduction to Algorithms",
        udc_code: "004.021",
        udc_label: "Algorithms & Data Structures",
        provider: "mit_ocw",
        instructor: "Prof. Erik Demaine, Dr. Jason Ku & Prof. Justin Solomon",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Full MIT Spring 2020 video lecture series on data structures, sorting, hashing, trees, graphs, shortest paths, and dynamic programming.",
        units: &[
            unit!("u1-foundations", 1, "cs_algorithms", "Data Structures & Hashing", "🗃️", "Asymptotics, arrays, linked lists, sorting, and hash tables.", ["algorithms", "data structures", "hashing", "sorting"], [
                topic!("t1-intro", "Lecture 1: Algorithms & Computation", "Models of computation, problem specifications, and asymptotic analysis.", ["algorithms", "asymptotics", "computation"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:1"),
                topic!("t2-ds", "Lecture 2: Data Structures & Dynamic Arrays", "Interfaces, sequences, linked lists, and amortized resizing.", ["dynamic array", "linked list", "amortized"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:2"),
                topic!("t3-hash", "Lecture 4: Hashing & Direct Access", "Universal hash functions, chaining, and expected O(1) lookup.", ["hashing", "hash table", "collision"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:4"),
            ]),
            unit!("u2-trees", 2, "cs_algorithms", "Binary Trees, AVL & Heaps", "🌳", "Balanced search trees, augmentation, and priority queues.", ["binary tree", "avl", "heap", "priority queue"], [
                topic!("t1-bst", "Lecture 6: Binary Trees", "Traversal order, successor/predecessor, and height bounds.", ["binary tree", "bst", "traversal"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:6"),
                topic!("t2-avl", "Lecture 7: Balanced Binary Trees (AVL)", "Rotations, balance factors, and worst-case O(log n) updates.", ["avl tree", "rotation", "balanced"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:7"),
                topic!("t3-heap", "Lecture 8: Binary Heaps & Heapsort", "Priority queue interface and in-place sorting.", ["heap", "heapsort", "priority queue"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:8"),
            ]),
            unit!("u3-graphs", 3, "cs_algorithms", "Graphs & Shortest Paths", "🕸️", "BFS, DFS, topological sort, Bellman-Ford, and Dijkstra.", ["bfs", "dfs", "dijkstra", "bellman ford", "shortest path", "graph"], [
                topic!("t1-bfs", "Lecture 9: Breadth-First Search", "Graph representations and unweighted shortest paths.", ["bfs", "graph", "shortest path"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:9"),
                topic!("t2-dfs", "Lecture 10: Depth-First Search", "Cycle detection, edge classification, and topological ordering.", ["dfs", "topological sort", "cycle"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:10"),
                topic!("t3-dijkstra", "Lecture 13: Dijkstra's Algorithm", "Greedy edge relaxation for non-negative edge weights.", ["dijkstra", "weighted graph", "shortest path"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:13"),
            ]),
            unit!("u4-dp", 4, "cs_algorithms", "Dynamic Programming", "🧮", "Memoization, subproblem DAGs, bottom-up tables, and knapsack.", ["dynamic programming", "memoization", "knapsack", "subproblem"], [
                topic!("t1-dp1", "Lecture 15: Dynamic Programming I (SRTBOT)", "Systematic framework for recursive subproblems and memoization.", ["dynamic programming", "memoization"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:15"),
                topic!("t2-dp2", "Lecture 16: Dynamic Programming II (LCS & LIS)", "Comparing sequences and optimal substructures.", ["lcs", "lis", "dynamic programming"], "https://ocw.mit.edu/courses/6-006-introduction-to-algorithms-spring-2020/", "ia:MIT6.006S20:16"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-18-01sc-calculus",
        title: "MIT 18.01SC: Single Variable Calculus",
        udc_code: "517.2",
        udc_label: "Calculus",
        provider: "mit_ocw",
        instructor: "Prof. David Jerison",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "MIT OCW Scholar complete calculus sequence with Prof. David Jerison's video lectures on differentiation, integration, and infinite series.",
        units: &[
            unit!("u1-limits", 1, "calc_limits", "Limits & Continuity", "🎯", "Left/right limits, continuity, and differentiability.", ["limit", "limits", "continuity"], [
                topic!("t1-limits", "Lecture 2: Limits & Continuity", "Right/left limits, continuity, and differentiability.", ["limit", "continuity"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:2"),
            ]),
            unit!("u2-diff", 2, "calc_derivatives", "Derivatives & Rules", "∂", "Geometric slope, velocity, chain rule, and implicit differentiation.", ["derivative", "slope", "chain rule", "implicit"], [
                topic!("t1-geom", "Lecture 1: Derivatives, Slope & Velocity", "Tangent lines and instantaneous rates of change.", ["derivative", "tangent line", "velocity"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:1"),
                topic!("t2-chain", "Lecture 4: Chain Rule & Higher Derivatives", "Composite functions and physical acceleration.", ["chain rule", "higher derivative"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:4"),
            ]),
            unit!("u3-apps", 3, "calc_applications", "Applications of Differentiation", "⛰️", "Linear approximation, curve sketching, max/min, and related rates.", ["optimization", "max min", "related rates", "newton method"], [
                topic!("t1-approx", "Lecture 9: Linear & Quadratic Approximations", "Approximating nonlinear curves near a point.", ["linear approximation", "quadratic approximation"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:9"),
                topic!("t2-opt", "Lecture 11: Max-Min Problems", "Solving applied optimization problems cleanly.", ["optimization", "extrema"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:11"),
            ]),
            unit!("u4-int", 4, "calc_integrals", "Definite Integrals & Techniques", "∫", "Fundamental Theorem of Calculus, volumes, substitution, and parts.", ["integral", "fundamental theorem", "substitution", "volume"], [
                topic!("t1-riem", "Lecture 18: Definite Integrals", "Riemann sums and area accumulation.", ["definite integral", "riemann sum"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:18"),
                topic!("t2-ftc", "Lecture 19: First Fundamental Theorem of Calculus", "Connecting differentiation and integration directly.", ["fundamental theorem", "antiderivative"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:19"),
            ]),
            unit!("u5-series", 5, "calc_series", "Infinite Series & Power Series", "∑", "L'Hôpital's rule, improper integrals, convergence, and Taylor series.", ["taylor series", "power series", "improper integral", "convergence"], [
                topic!("t1-taylor", "Lecture 37: Power Series & Taylor's Formula", "Representing smooth functions as convergent series.", ["taylor series", "power series"], "https://ocw.mit.edu/courses/18-01sc-single-variable-calculus-fall-2010/", "ia:MIT18_01SCF10:37"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-18-02sc-multivariable",
        title: "MIT 18.02SC: Multivariable Calculus",
        udc_code: "517.3",
        udc_label: "Multivariable Calculus",
        provider: "mit_ocw",
        instructor: "Prof. Denis Auroux",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Prof. Denis Auroux's acclaimed MIT OCW Scholar video course on vectors, partial derivatives, multiple integrals, Green's, Stokes', and Divergence theorems.",
        units: &[
            unit!("u1-vectors", 1, "la_vectors", "Vectors, Planes & Matrices", "➡️", "Dot products, determinants, cross products, and 3D lines/planes.", ["dot product", "cross product", "determinant", "plane"], [
                topic!("t1-dot", "Lecture 1: Dot Product & Angles", "3D vectors, length, orthogonality, and projections.", ["dot product", "vector"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:1"),
                topic!("t2-cross", "Lecture 2: Determinants & Cross Product", "Signed area, volume, and normal vectors in 3D space.", ["cross product", "determinant"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:2"),
            ]),
            unit!("u2-partials", 2, "calc_derivatives", "Partial Derivatives & Gradients", "∇", "Tangent planes, chain rule, directional derivatives, and Lagrange multipliers.", ["partial derivative", "gradient", "lagrange multiplier"], [
                topic!("t1-partial", "Lecture 8: Partial Derivatives", "Level curves, slices, and tangent planes.", ["partial derivative", "tangent plane"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:8"),
                topic!("t2-grad", "Lecture 12: Gradient & Directional Derivatives", "Steepest ascent and perpendicularity to level surfaces.", ["gradient", "directional derivative"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:12"),
                topic!("t3-lagrange", "Lecture 13: Lagrange Multipliers", "Constrained optimization in higher dimensions.", ["lagrange multiplier", "constrained optimization"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:13"),
            ]),
            unit!("u3-flux", 3, "calc_integrals", "Multiple Integrals & Vector Fields", "∬", "Double/triple integrals, line integrals, Green's and Stokes' theorems.", ["double integral", "line integral", "green theorem", "stokes theorem"], [
                topic!("t1-double", "Lecture 16: Double Integrals", "Integrating over planar regions and changing order.", ["double integral", "volume"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:16"),
                topic!("t2-green", "Lecture 21: Green's Theorem", "Linking circulation around a boundary to interior curl.", ["green theorem", "curl", "circulation"], "https://ocw.mit.edu/courses/18-02sc-multivariable-calculus-fall-2010/", "ia:MIT18.02SCF10:21"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-18-06sc-linear-algebra",
        title: "MIT 18.06SC: Linear Algebra",
        udc_code: "512.64",
        udc_label: "Linear Algebra",
        provider: "mit_ocw",
        instructor: "Prof. Gilbert Strang",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Prof. Gilbert Strang's legendary MIT OCW Scholar video lecture series on Ax = b, subspaces, least squares, determinants, eigenvalues, and SVD.",
        units: &[
            unit!("u1-axb", 1, "la_matrices", "Ax = b & Four Subspaces", "▦", "Row/column pictures, elimination, LU factorization, and rank.", ["elimination", "matrix", "subspace", "nullspace", "rank"], [
                topic!("t1-geom", "Lecture 1: Geometry of Linear Equations", "Row picture, column picture, and solvability of Ax = b.", ["linear equation", "column picture", "matrix"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:1"),
                topic!("t2-elim", "Lecture 2: Elimination with Matrices", "Forward elimination, pivots, and elementary matrices.", ["gaussian elimination", "pivot"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:2"),
                topic!("t3-spaces", "Lecture 10: The Four Fundamental Subspaces", "Row space, column space, nullspace, and left nullspace.", ["four subspaces", "nullspace", "column space"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:10"),
            ]),
            unit!("u2-ortho", 2, "la_vectors", "Orthogonality & Least Squares", "⊥", "Projections, best-fit lines, and Gram-Schmidt orthonormalization.", ["orthogonality", "projection", "least squares", "gram schmidt"], [
                topic!("t1-proj", "Lecture 15: Projections onto Subspaces", "Projection matrices and minimum-error geometry.", ["projection", "orthogonal"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:15"),
                topic!("t2-lsq", "Lecture 16: Least Squares Approximations", "Normal equations A^T A x̂ = A^T b.", ["least squares", "normal equations"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:16"),
            ]),
            unit!("u3-eigen", 3, "la_eigen", "Eigenvalues, Symmetric Matrices & SVD", "λ", "Determinants, diagonalization, positive definiteness, and singular value decomposition.", ["eigenvalue", "eigenvector", "symmetric", "svd", "determinant"], [
                topic!("t1-eig", "Lecture 21: Eigenvalues & Eigenvectors", "Solving det(A - λI) = 0 and geometric intuition.", ["eigenvalue", "eigenvector"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:21"),
                topic!("t2-svd", "Lecture 29: Singular Value Decomposition", "Factoring every matrix into orthogonal rotations and scaling.", ["svd", "singular value"], "https://ocw.mit.edu/courses/18-06sc-linear-algebra-fall-2011/", "ia:MIT18.06SCF11:29"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-8-01-mechanics",
        title: "MIT 8.01: Classical Mechanics (Physics I)",
        udc_code: "531",
        udc_label: "Classical Mechanics",
        provider: "mit_ocw",
        instructor: "Prof. Peter Dourmashkin",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Calculus-based MIT Physics I video lectures covering kinematics, Newton's laws, momentum, energy, angular momentum, and gravitation.",
        units: &[
            unit!("u1-kinematics", 1, "phys_kinematics", "Vectors & Kinematics", "🚀", "1D/2D motion, circular motion, and coordinate frames.", ["kinematics", "velocity", "acceleration", "circular motion"], [
                topic!("t1-kin", "Lecture 1: Dimensional Analysis & Vectors", "Units, scaling, and vector kinematics.", ["dimensional analysis", "vector", "kinematics"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:1"),
                topic!("t2-proj", "Lecture 3: Vectors & 2D Motion", "Projectile trajectories and relative motion.", ["projectile", "2d motion"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:3"),
            ]),
            unit!("u2-forces", 2, "phys_forces", "Newton's Laws & Friction", "⚖️", "Free-body diagrams, tension, normal forces, and drag.", ["newton", "force", "friction", "free body"], [
                topic!("t1-newt", "Lecture 4: Newton's Laws of Motion", "Inertial frames, F = ma, and action-reaction pairs.", ["newton laws", "force", "free body"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:4"),
                topic!("t2-fric", "Lecture 6: Friction & Pulleys", "Static vs. kinetic friction and coupled constraints.", ["friction", "pulley", "tension"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:6"),
            ]),
            unit!("u3-energy", 3, "phys_energy", "Momentum, Work & Energy", "⚡", "Conservation theorems, collisions, torque, and angular momentum.", ["momentum", "work", "energy", "angular momentum", "torque"], [
                topic!("t1-mom", "Lecture 10: Conservation of Momentum", "Center of mass and elastic/inelastic collisions.", ["momentum", "collision"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:10"),
                topic!("t2-eng", "Lecture 13: Work & Mechanical Energy", "Potential energy curves and conservative forces.", ["work", "potential energy", "conservation"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:13"),
                topic!("t3-ang", "Lecture 21: Angular Momentum & Gyroscopes", "Torque, rotational inertia, and precession.", ["angular momentum", "torque", "gyroscope"], "https://ocw.mit.edu/courses/8-01sc-classical-mechanics-fall-2016/", "ia:MIT8.01F16:21"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-8-04-quantum",
        title: "MIT 8.04: Quantum Physics I",
        udc_code: "530.145",
        udc_label: "Quantum Physics",
        provider: "mit_ocw",
        instructor: "Prof. Barton Zwiebach",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/8-04-quantum-physics-i-spring-2016/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Prof. Barton Zwiebach's acclaimed video lecture course on superposition, wavefunctions, the Schrödinger equation, uncertainty, and tunneling.",
        units: &[
            unit!("u1-superposition", 1, "phys_modern", "Superposition & Uncertainty", "⚛️", "Double-slit interference, photons, operators, and Heisenberg uncertainty.", ["quantum", "superposition", "double slit", "uncertainty"], [
                topic!("t1-intro", "Lecture 1: Introduction to Superposition", "Why classical intuition breaks and quantum amplitudes add.", ["superposition", "quantum", "interference"], "https://ocw.mit.edu/courses/8-04-quantum-physics-i-spring-2016/", "ia:MIT8.04S16:1"),
                topic!("t2-uncert", "Lecture 4: Wave Packets & Uncertainty", "Fourier conjugates, de Broglie waves, and ΔxΔp.", ["wave packet", "heisenberg", "uncertainty"], "https://ocw.mit.edu/courses/8-04-quantum-physics-i-spring-2016/", "ia:MIT8.04S16:4"),
            ]),
            unit!("u2-schrodinger", 2, "phys_modern", "Schrödinger Equation & Bound States", "🌊", "Infinite wells, finite wells, tunneling, and the harmonic oscillator.", ["schrodinger", "bound state", "tunneling", "harmonic oscillator"], [
                topic!("t1-schr", "Lecture 6: The Schrödinger Equation", "Time evolution, probability current, and stationary states.", ["schrodinger equation", "wavefunction"], "https://ocw.mit.edu/courses/8-04-quantum-physics-i-spring-2016/", "ia:MIT8.04S16:6"),
                topic!("t2-well", "Lecture 9: Infinite & Finite Square Wells", "Energy quantization and bound-state nodes.", ["square well", "quantization"], "https://ocw.mit.edu/courses/8-04-quantum-physics-i-spring-2016/", "ia:MIT8.04S16:9"),
                topic!("t3-tunnel", "Lecture 13: Quantum Tunneling", "Barrier transmission and scattering amplitudes.", ["tunneling", "barrier", "scattering"], "https://ocw.mit.edu/courses/8-04-quantum-physics-i-spring-2016/", "ia:MIT8.04S16:13"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-5-111-chemistry",
        title: "MIT 5.111: Principles of Chemical Science",
        udc_code: "54",
        udc_label: "Chemistry",
        provider: "mit_ocw",
        instructor: "Prof. Catherine Drennan",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Full MIT freshman chemistry lecture series spanning atomic theory, quantum orbitals, bonding, thermodynamics, equilibrium, and kinetics.",
        units: &[
            unit!("u1-atomic", 1, "chem_atoms", "Atomic Structure & Orbitals", "⚛️", "Wave-particle duality, hydrogen orbitals, and periodic trends.", ["atom", "orbital", "quantum number", "periodic"], [
                topic!("t1-atom", "Lecture 1: Discovery of Atomic Structure", "Subatomic experiments and nuclear models.", ["atom", "electron", "nucleus"], "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/", "ia:MIT5.111F14:1"),
                topic!("t2-orb", "Lecture 7: Hydrogen Atom Orbitals", "Nodes, probability densities, and shell structure.", ["orbital", "quantum number", "hydrogen"], "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/", "ia:MIT5.111F14:7"),
            ]),
            unit!("u2-bonding", 2, "chem_bonding", "Chemical Bonding & Geometry", "🔗", "Lewis structures, VSEPR, hybridization, and molecular orbitals.", ["bonding", "vsepr", "molecular orbital", "lewis"], [
                topic!("t1-lewis", "Lecture 10: Covalent Bonds & Lewis Structures", "Resonance, formal charge, and octets.", ["lewis structure", "covalent", "resonance"], "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/", "ia:MIT5.111F14:10"),
                topic!("t2-vsepr", "Lecture 12: VSEPR & Molecular Shapes", "3D electron geometry and dipole moments.", ["vsepr", "geometry", "polarity"], "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/", "ia:MIT5.111F14:12"),
            ]),
            unit!("u3-eq", 3, "chem_equilibrium", "Thermodynamics, Equilibrium & Acids", "🧪", "Enthalpy, Gibbs free energy, equilibrium constants, and acid-base titrations.", ["thermodynamics", "equilibrium", "gibbs", "acid", "base"], [
                topic!("t1-gibbs", "Lecture 18: Free Energy & Equilibrium", "Predicting spontaneity with ΔG = ΔH - TΔS.", ["gibbs", "enthalpy", "entropy"], "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/", "ia:MIT5.111F14:18"),
                topic!("t2-acids", "Lecture 22: Acid-Base Equilibrium", "pH, buffers, and biological homeostasis.", ["acid", "base", "buffer", "ph"], "https://ocw.mit.edu/courses/5-111sc-principles-of-chemical-science-fall-2014/", "ia:MIT5.111F14:22"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-7-016-biology",
        title: "MIT 7.016: Introductory Biology",
        udc_code: "57",
        udc_label: "Biology",
        provider: "mit_ocw",
        instructor: "Prof. Barbara Imperiali, Prof. Adam Martin & Prof. Matthew Vander Heiden",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/7-016-introductory-biology-fall-2018/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Modern MIT introductory biology video lectures covering biochemistry, genetics, molecular biology, cell signaling, and immunology.",
        units: &[
            unit!("u1-biochem", 1, "bio_cells", "Biochemistry & Cell Architecture", "🦠", "Macromolecules, enzymes, proteins, and cellular respiration.", ["biochemistry", "enzyme", "protein", "cell", "metabolism"], [
                topic!("t1-macro", "Lecture 2: Chemical Bonds & Macromolecules", "Water, hydrogen bonds, carbohydrates, and lipids.", ["macromolecule", "lipid", "hydrogen bond"], "https://ocw.mit.edu/courses/7-016-introductory-biology-fall-2018/", "ia:MIT7.016F18:2"),
                topic!("t2-prot", "Lecture 4: Proteins & Enzyme Catalysis", "Folding, active sites, and reaction energetics.", ["protein", "enzyme", "catalysis"], "https://ocw.mit.edu/courses/7-016-introductory-biology-fall-2018/", "ia:MIT7.016F18:4"),
            ]),
            unit!("u2-genetics", 2, "bio_genetics", "Genetics & Molecular Biology", "🧬", "Mendelian inheritance, DNA replication, transcription, and translation.", ["dna", "rna", "genetics", "transcription", "translation"], [
                topic!("t1-mendel", "Lecture 8: Mendelian Genetics", "Pedigrees, segregation, and independent assortment.", ["mendel", "genetics", "allele"], "https://ocw.mit.edu/courses/7-016-introductory-biology-fall-2018/", "ia:MIT7.016F18:8"),
                topic!("t2-dna", "Lecture 11: DNA Replication & Transcription", "Polymerases, mRNA processing, and genetic code.", ["dna replication", "transcription", "mrna"], "https://ocw.mit.edu/courses/7-016-introductory-biology-fall-2018/", "ia:MIT7.016F18:11"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-9-00sc-psychology",
        title: "MIT 9.00SC: Introduction to Psychology",
        udc_code: "159.9",
        udc_label: "Psychology",
        provider: "mit_ocw",
        instructor: "Prof. John Gabrieli",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/9-00sc-introduction-to-psychology-fall-2011/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Complete MIT OCW Scholar psychology lectures exploring brain science, vision, attention, memory, language, development, and social cognition.",
        units: &[
            unit!("u1-brain", 1, "cog_attention", "Brain, Vision & Attention", "👁️", "Neural architecture, sensory perception, and selective attention.", ["brain", "vision", "perception", "attention"], [
                topic!("t1-brain", "Lecture 2: The Brain & Neuroscience", "Hemispheres, plasticity, and imaging human thought.", ["brain", "neuroscience", "plasticity"], "https://ocw.mit.edu/courses/9-00sc-introduction-to-psychology-fall-2011/", "ia:MIT9.00SCF11:2"),
                topic!("t2-attn", "Lecture 6: Attention & Awareness", "Inattentional blindness and executive focus.", ["attention", "awareness", "focus"], "https://ocw.mit.edu/courses/9-00sc-introduction-to-psychology-fall-2011/", "ia:MIT9.00SCF11:6"),
            ]),
            unit!("u2-memory", 2, "cog_encoding", "Learning & Memory Systems", "🧠", "Working memory, episodic encoding, amnesia, and consolidation.", ["memory", "encoding", "hippocampus", "learning"], [
                topic!("t1-mem1", "Lecture 8: Memory Systems (Part 1)", "Declarative vs. procedural memory and brain regions.", ["memory", "episodic", "procedural"], "https://ocw.mit.edu/courses/9-00sc-introduction-to-psychology-fall-2011/", "ia:MIT9.00SCF11:8"),
                topic!("t2-mem2", "Lecture 9: Memory & Forgetting (Part 2)", "Retrieval cues, interference, and consolidation.", ["forgetting", "retrieval", "consolidation"], "https://ocw.mit.edu/courses/9-00sc-introduction-to-psychology-fall-2011/", "ia:MIT9.00SCF11:9"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-14-01-microeconomics",
        title: "MIT 14.01: Principles of Microeconomics",
        udc_code: "33",
        udc_label: "Economics",
        provider: "mit_ocw",
        instructor: "Prof. Jonathan Gruber",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/14-01-principles-of-microeconomics-spring-2023/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "University-level MIT microeconomics lectures analyzing consumer choice, production costs, public goods, externalities, and market failures.",
        units: &[
            unit!("u1-basics", 1, "ka_econ_basics", "Supply, Demand & Choice", "⚖️", "Preferences, budget constraints, elasticity, and tradeoffs.", ["microeconomics", "supply", "demand", "elasticity"], [
                topic!("t1-intro", "Lecture 1: Introduction & Supply/Demand", "Economic models, equilibrium, and empirical testing.", ["supply", "demand", "equilibrium"], "https://ocw.mit.edu/courses/14-01-principles-of-microeconomics-spring-2023/", "ia:mit14_01s23:1"),
                topic!("t2-prefs", "Lecture 2: Preferences & Utility Functions", "Indifference curves and household tradeoffs.", ["utility", "indifference curve"], "https://ocw.mit.edu/courses/14-01-principles-of-microeconomics-spring-2023/", "ia:mit14_01s23:2"),
            ]),
            unit!("u2-public", 2, "econ_commons", "Externalities, Public Goods & Welfare", "🌍", "Environmental externalities, non-rivalrous goods, and policy remedies.", ["externality", "public good", "welfare", "commons"], [
                topic!("t1-ext", "Lecture 19: Externalities & Public Goods", "Climate costs, Pigouvian pricing, and collective provision.", ["externality", "public good"], "https://ocw.mit.edu/courses/14-01-principles-of-microeconomics-spring-2023/", "ia:mit14_01s23:19"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "mit-24-900-linguistics",
        title: "MIT 24.900: Introduction to Linguistics",
        udc_code: "81",
        udc_label: "Linguistics",
        provider: "mit_ocw",
        instructor: "Prof. Norvin Richards",
        license: MIT_OCW_LICENSE,
        attribution_notice: "MIT OpenCourseWare (CC BY-NC-SA 4.0) — Free at ocw.mit.edu. Independent open player, not endorsed by MIT.",
        attribution_url: "https://ocw.mit.edu/courses/24-900-introduction-to-linguistics-spring-2022/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Full MIT video lecture series examining phonetics, phonology, morphology, syntax, semantics, and how human languages change.",
        units: &[
            unit!("u1-sounds", 1, "pronunciation", "Phonetics & Phonology", "🗣️", "Articulatory sounds, IPA transcription, phonemes, and sound rules.", ["phonetics", "phonology", "ipa", "phoneme"], [
                topic!("t1-phon", "Lecture 2: Phonetics & Vocal Tract", "Consonants, vowels, and universal sound features.", ["phonetics", "ipa", "vowel"], "https://ocw.mit.edu/courses/24-900-introduction-to-linguistics-spring-2022/", "ia:MIT24.900S22:2"),
                topic!("t2-rule", "Lecture 4: Phonological Rules", "Allophones, assimilation, and syllable structure.", ["phonology", "allophone", "syllable"], "https://ocw.mit.edu/courses/24-900-introduction-to-linguistics-spring-2022/", "ia:MIT24.900S22:4"),
            ]),
            unit!("u2-structure", 2, "sentence_structure", "Morphology & Syntax", "🔗", "Morphemes, word formation, constituency, and phrase trees.", ["morphology", "syntax", "morpheme", "phrase tree"], [
                topic!("t1-morph", "Lecture 7: Morphology", "Roots, affixes, and typological diversity across languages.", ["morphology", "morpheme", "affix"], "https://ocw.mit.edu/courses/24-900-introduction-to-linguistics-spring-2022/", "ia:MIT24.900S22:7"),
                topic!("t2-syn", "Lecture 10: Syntax & Phrase Structure", "How languages organize subjects, verbs, and nested clauses.", ["syntax", "phrase structure", "clause"], "https://ocw.mit.edu/courses/24-900-introduction-to-linguistics-spring-2022/", "ia:MIT24.900S22:10"),
            ]),
        ],
    },

    // =======================================================================
    // BLENDER FOUNDATION — 4 Official Open Video Courses (CC BY 4.0)
    // Automatically paired with optional `org.anamnesis.tool.blender`.
    // =======================================================================
    CurriculumFramework {
        id: "blender-fundamentals",
        title: "Blender Foundation: Blender Fundamentals",
        udc_code: "004.92",
        udc_label: "Computer Graphics & 3D Design",
        provider: "blender_studio",
        instructor: "Blender Foundation",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Official Blender Foundation open training (CC BY 4.0) — video.blender.org.",
        attribution_url: "https://video.blender.org/c/blender_fundamentals/videos",
        kolibri_channel_id: None,
        requires_plugin_id: Some(BLENDER_TOOL_PLUGIN_ID),
        summary: "Official Blender Foundation beginner-to-pro video series covering viewport navigation, modeling, sculpting, modifiers, shading, UVs, animation, and rendering.",
        units: &[
            unit!("u1-viewport", 1, "b3d_viewport", "First Steps & Viewport", "🧭", "Interface, camera navigation, selecting, and transforms.", ["blender", "viewport", "interface", "transform"], [
                topic!("t1-first", "First Steps in Blender", "Navigating the workspace, menus, and default scene.", ["first steps", "blender fundamentals"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals First Steps"),
                topic!("t2-nav", "Viewport Navigation & Selecting", "Orbit, pan, zoom, orthographic views, and selection tools.", ["viewport navigation", "selecting"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Viewport Navigation"),
                topic!("t3-transform", "Transforms & 3D Cursor", "Grab, rotate, scale, snapping, and pivot points.", ["transform", "3d cursor", "snapping"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Transform Tools"),
            ]),
            unit!("u2-modeling", 2, "b3d_modeling", "Mesh Modeling & Sculpting", "🧱", "Edit Mode, extrude, bevel, loop cuts, and organic brushes.", ["mesh", "modeling", "extrude", "sculpting"], [
                topic!("t1-edit", "Object Mode & Edit Mode", "Vertices, edges, faces, and clean base meshes.", ["edit mode", "modeling"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Object Edit Mode"),
                topic!("t2-tools", "Extrude, Inset & Bevel", "Shaping hard-surface models cleanly.", ["extrude", "bevel", "modeling"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Modeling Tools"),
            ]),
            unit!("u3-modifiers", 3, "b3d_modifiers", "Modifiers & Non-Destructive Workflow", "🔧", "Mirror, subdivision surface, array, boolean, and solidify stacks.", ["modifier", "mirror", "subdivision", "boolean"], [
                topic!("t1-mods", "Modifiers Overview", "Stacking reversible procedural operations.", ["modifiers", "blender"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Modifiers"),
            ]),
            unit!("u4-shading", 4, "b3d_shading", "Materials, Lighting & Rendering", "💡", "Principled BSDF, EEVEE/Cycles lights, cameras, and render settings.", ["material", "shader", "lighting", "rendering"], [
                topic!("t1-mat", "Materials & Principled BSDF", "Building believable surfaces with shader nodes.", ["materials", "principled bsdf"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Materials"),
                topic!("t2-light", "Lighting & Rendering", "Three-point setups, world light, and Cycles vs. EEVEE.", ["lighting", "rendering", "eevee"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Lighting"),
            ]),
            unit!("u5-rigging", 5, "b3d_rigging", "Animation & Rigging Basics", "🦴", "Keyframes, graph editor, armatures, and character posing.", ["animation", "keyframe", "rigging", "armature"], [
                topic!("t1-anim", "Keyframes & Animation Basics", "Setting timing, easing, and motion arcs.", ["animation", "keyframes"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Animation"),
                topic!("t2-rig", "Armatures & Rigging", "Building skeletons and binding character meshes.", ["rigging", "armature"], "https://video.blender.org/", "peertube:video.blender.org:Blender Fundamentals Character Rigging"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "blender-geometry-nodes",
        title: "Blender Foundation: Geometry Nodes",
        udc_code: "004.92",
        udc_label: "Procedural 3D Modeling",
        provider: "blender_studio",
        instructor: "Blender Foundation",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Official Blender Foundation open training (CC BY 4.0) — video.blender.org.",
        attribution_url: "https://video.blender.org/",
        kolibri_channel_id: None,
        requires_plugin_id: Some(BLENDER_TOOL_PLUGIN_ID),
        summary: "Official open Geometry Nodes tutorials for instancing, fields, procedural environments, and reusable asset modifiers.",
        units: &[
            unit!("u1-geonodes", 1, "b3d_geonodes", "Fields, Instancing & Procedural Trees", "🕸️", "Non-destructive node graphs, attributes, and scatter systems.", ["geometry nodes", "fields", "instancing", "procedural"], [
                topic!("t1-intro", "Getting Started with Geometry Nodes", "Modifier inputs, geometry sockets, and output pipelines.", ["geometry nodes", "intro"], "https://video.blender.org/", "peertube:video.blender.org:Geometry Nodes Getting Started"),
                topic!("t2-fields", "Understanding Fields & Attributes", "Driving per-point scale, rotation, and variation.", ["geometry nodes", "fields"], "https://video.blender.org/", "peertube:video.blender.org:Geometry Nodes Fields"),
                topic!("t3-scatter", "Scattering & Instancing Assets", "Populating landscapes efficiently with instances.", ["geometry nodes", "scattering"], "https://video.blender.org/", "peertube:video.blender.org:Geometry Nodes Instancing"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "blender-scripting-for-artists",
        title: "Blender Foundation: Scripting for Artists",
        udc_code: "004.92",
        udc_label: "Blender Python & Add-ons",
        provider: "blender_studio",
        instructor: "Dr. Sybren Stüvel (Blender Foundation)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Official Blender Foundation open training (CC BY 4.0) — video.blender.org.",
        attribution_url: "https://video.blender.org/",
        kolibri_channel_id: None,
        requires_plugin_id: Some(BLENDER_TOOL_PLUGIN_ID),
        summary: "Official open series teaching artists how to automate Blender with Python, build custom operators, panels, and shareable add-ons.",
        units: &[
            unit!("u1-scripting", 1, "b3d_geonodes", "Python Automation & Add-ons", "🐍", "Using bpy, operators, UI panels, and reusable Blender tools.", ["bpy", "python", "blender addon", "operator"], [
                topic!("t1-s1", "Scripting for Artists: Automating Blender", "Using the Info log, Python console, and bpy.ops.", ["scripting for artists", "bpy"], "https://video.blender.org/", "peertube:video.blender.org:Scripting for Artists Sybren"),
                topic!("t2-s2", "Creating Your First Add-on", "Structuring bl_info, registration, and custom menus.", ["blender addon", "scripting for artists"], "https://video.blender.org/", "peertube:video.blender.org:Scripting for Artists Add-on"),
                topic!("t3-s3", "Custom Operators & UI Panels", "Building artist-friendly controls right inside the sidebar.", ["operator", "panel", "scripting for artists"], "https://video.blender.org/", "peertube:video.blender.org:Scripting for Artists Custom Operator"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "blender-grease-pencil-story",
        title: "Blender Foundation: Grease Pencil & Storyboarding",
        udc_code: "791",
        udc_label: "2D/3D Animation & Storyboarding",
        provider: "blender_studio",
        instructor: "Blender Foundation",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Official Blender Foundation open training (CC BY 4.0) — video.blender.org.",
        attribution_url: "https://video.blender.org/",
        kolibri_channel_id: None,
        requires_plugin_id: Some(BLENDER_TOOL_PLUGIN_ID),
        summary: "Official open Grease Pencil lessons for drawing, animating, and storyboarding expressive 2D shots directly inside 3D Blender scenes.",
        units: &[
            unit!("u1-story", 1, "film_story", "2D/3D Storyboarding & Animation", "🎨", "Strokes, onion skinning, layers, camera timing, and animatics.", ["grease pencil", "storyboard", "animatic", "2d animation"], [
                topic!("t1-gp", "Grease Pencil Basics", "Brushes, layers, fills, and drawing in 3D space.", ["grease pencil", "basics"], "https://video.blender.org/", "peertube:video.blender.org:Grease Pencil Basics Blender"),
                topic!("t2-sb", "Storyboarding in 3D Space", "Blocking camera lenses and animatic timing cleanly.", ["grease pencil", "storyboard"], "https://video.blender.org/", "peertube:video.blender.org:Grease Pencil Storyboarding"),
            ]),
        ],
    },

    // =======================================================================
    // PHET INTERACTIVE SIMULATIONS — University of Colorado Boulder (CC BY 4.0)
    // Self-contained offline HTML5 labs playable inline in CoursesView.
    // =======================================================================
    CurriculumFramework {
        id: "phet-physics-labs",
        title: "PhET Interactive Physics Labs",
        udc_code: "53",
        udc_label: "Physics Labs",
        provider: "phet_colorado",
        instructor: "PhET Interactive Simulations (CU Boulder)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "PhET Interactive Simulations, University of Colorado Boulder (CC BY 4.0) — phet.colorado.edu.",
        attribution_url: "https://phet.colorado.edu/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Interactive offline HTML5 physics simulations for hands-on experimentation with forces, energy, waves, circuits, optics, and gravity.",
        units: &[
            unit!("u1-mechanics-lab", 1, "phys_forces", "Forces, Energy & Gravity Labs", "🔬", "Explore Newton's laws, skate-park energy conservation, and orbits.", ["simulation", "forces", "energy", "gravity", "pendulum"], [
                topic!("t1-forces", "Forces and Motion: Basics", "Push carts, inspect friction vectors, and balance net forces.", ["forces", "friction", "newton"], "https://phet.colorado.edu/en/simulations/forces-and-motion-basics", "phet:forces-and-motion-basics"),
                topic!("t2-energy", "Energy Skate Park", "Observe kinetic, potential, and thermal energy conservation live.", ["kinetic energy", "potential energy", "conservation"], "https://phet.colorado.edu/en/simulations/energy-skate-park", "phet:energy-skate-park"),
                topic!("t3-gravity", "Gravity and Orbits", "Test orbital velocity, mass, and Keplerian trajectories.", ["gravity", "orbit", "kepler"], "https://phet.colorado.edu/en/simulations/gravity-and-orbits", "phet:gravity-and-orbits"),
            ]),
            unit!("u2-em-waves-lab", 2, "phys_em", "Circuits, Waves & Optics Labs", "⚡", "Wire DC circuits, measure voltage/current, and bend light rays.", ["circuit", "ohm", "wave", "interference", "refraction"], [
                topic!("t1-dc", "Circuit Construction Kit: DC", "Build circuits with batteries, bulbs, resistors, and meters.", ["circuit", "voltage", "current"], "https://phet.colorado.edu/en/simulations/circuit-construction-kit-dc", "phet:circuit-construction-kit-dc"),
                topic!("t2-waves", "Wave on a String", "Experiment with amplitude, frequency, damping, and reflections.", ["wave", "frequency", "amplitude"], "https://phet.colorado.edu/en/simulations/wave-on-a-string", "phet:wave-on-a-string"),
                topic!("t3-bend", "Bending Light (Optics)", "Explore Snell's law, prisms, and total internal reflection.", ["optics", "refraction", "snell"], "https://phet.colorado.edu/en/simulations/bending-light", "phet:bending-light"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "phet-chemistry-labs",
        title: "PhET Interactive Chemistry Labs",
        udc_code: "54",
        udc_label: "Chemistry Labs",
        provider: "phet_colorado",
        instructor: "PhET Interactive Simulations (CU Boulder)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "PhET Interactive Simulations, University of Colorado Boulder (CC BY 4.0) — phet.colorado.edu.",
        attribution_url: "https://phet.colorado.edu/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Hands-on offline HTML5 chemistry labs for building atoms, balancing equations, exploring molecular shapes, gas laws, and pH.",
        units: &[
            unit!("u1-atom-lab", 1, "chem_atoms", "Atoms & Molecule Shapes", "⚛️", "Assemble protons/neutrons/electrons and rotate 3D VSEPR models.", ["atom", "molecule", "vsepr", "polarity"], [
                topic!("t1-build-atom", "Build an Atom", "Discover isotopes, charge, and mass numbers interactively.", ["atom", "isotope", "proton"], "https://phet.colorado.edu/en/simulations/build-an-atom", "phet:build-an-atom"),
                topic!("t2-shapes", "Molecule Shapes", "Explore linear, trigonal planar, tetrahedral, and bent geometry.", ["vsepr", "molecule shape"], "https://phet.colorado.edu/en/simulations/molecule-shapes", "phet:molecule-shapes"),
            ]),
            unit!("u2-rxn-lab", 2, "chem_stoich", "Equations, Gases & pH Scale", "🧪", "Balance reactions, heat gas chambers, and test everyday solutions.", ["balancing", "gas law", "ph", "acid", "base"], [
                topic!("t1-balance", "Balancing Chemical Equations", "Visual mass-conservation scales for stoichiometric coefficients.", ["balancing", "stoichiometry"], "https://phet.colorado.edu/en/simulations/balancing-chemical-equations", "phet:balancing-chemical-equations"),
                topic!("t2-ph", "pH Scale", "Measure acidity and dilution across real-world liquids.", ["ph", "acid", "base"], "https://phet.colorado.edu/en/simulations/ph-scale", "phet:ph-scale"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "phet-math-labs",
        title: "PhET Interactive Math Labs",
        udc_code: "51",
        udc_label: "Mathematics Labs",
        provider: "phet_colorado",
        instructor: "PhET Interactive Simulations (CU Boulder)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "PhET Interactive Simulations, University of Colorado Boulder (CC BY 4.0) — phet.colorado.edu.",
        attribution_url: "https://phet.colorado.edu/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Interactive visual math sandboxes connecting equations, graphs, vectors, probability, and calculus intuition.",
        units: &[
            unit!("u1-visual-math", 1, "alg_graphing", "Lines, Quadratics & Vectors", "📈", "Manipulate sliders to see slopes, parabolas, and vector sums immediately.", ["graphing", "slope", "quadratic", "vector", "plinko"], [
                topic!("t1-lines", "Graphing Lines", "Connect slope-intercept and point-slope equations to geometry.", ["slope", "line", "graphing"], "https://phet.colorado.edu/en/simulations/graphing-lines", "phet:graphing-lines"),
                topic!("t2-quad", "Graphing Quadratics", "Explore vertex form, focus, directrix, and roots interactively.", ["quadratic", "parabola"], "https://phet.colorado.edu/en/simulations/graphing-quadratics", "phet:graphing-quadratics"),
                topic!("t3-vec", "Vector Addition", "Drag components and inspect resultant magnitude and angle.", ["vector", "components"], "https://phet.colorado.edu/en/simulations/vector-addition", "phet:vector-addition"),
            ]),
        ],
    },

    // =======================================================================
    // OPENSTAX — Rice University Peer-Reviewed Open Textbooks (CC BY 4.0)
    // =======================================================================
    CurriculumFramework {
        id: "openstax-anatomy-physiology",
        title: "OpenStax: Anatomy & Physiology 2e",
        udc_code: "611",
        udc_label: "Human Anatomy & Physiology",
        provider: "openstax",
        instructor: "OpenStax (Rice University)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Access for free at openstax.org — OpenStax Anatomy & Physiology 2e (CC BY 4.0).",
        attribution_url: "https://openstax.org/details/books/anatomy-and-physiology-2e",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Peer-reviewed open college textbook covering cellular tissues, musculoskeletal, nervous, cardiovascular, and respiratory physiology.",
        units: &[
            unit!("u1-full-text", 1, "anat_orientation", "Full Open Textbook & Study Units", "🫀", "Complete peer-reviewed PDF edition alongside chapter study links.", ["anatomy", "physiology", "openstax", "human body"], [
                topic!("t1-pdf", "Anatomy & Physiology 2e — Complete PDF", "Download the full open-licensed textbook PDF for offline reading.", ["anatomy", "physiology", "textbook"], "https://openstax.org/details/books/anatomy-and-physiology-2e", "pdf:https://assets.openstax.org/oscms-prodcms/media/documents/anatomy-and-physiology-2e_-_WEB.pdf"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "openstax-astronomy",
        title: "OpenStax: Astronomy 2e",
        udc_code: "52",
        udc_label: "Astronomy & Astrophysics",
        provider: "openstax",
        instructor: "OpenStax (Rice University)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Access for free at openstax.org — OpenStax Astronomy 2e (CC BY 4.0).",
        attribution_url: "https://openstax.org/details/books/astronomy-2e",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Peer-reviewed open astronomy textbook spanning planetary science, stellar evolution, exoplanets, galaxies, and cosmology.",
        units: &[
            unit!("u1-full-text", 1, "astro_orbits", "Full Open Textbook & Star Systems", "🪐", "Download the illustrated peer-reviewed Astronomy 2e textbook.", ["astronomy", "cosmology", "openstax", "stars"], [
                topic!("t1-pdf", "Astronomy 2e — Complete PDF", "Full offline-ready open textbook covering the solar system to the Big Bang.", ["astronomy", "textbook"], "https://openstax.org/details/books/astronomy-2e", "pdf:https://assets.openstax.org/oscms-prodcms/media/documents/Astronomy-2e-WEB_6qnoaIc.pdf"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "openstax-psychology",
        title: "OpenStax: Psychology 2e",
        udc_code: "159.9",
        udc_label: "Psychology",
        provider: "openstax",
        instructor: "OpenStax (Rice University)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Access for free at openstax.org — OpenStax Psychology 2e (CC BY 4.0).",
        attribution_url: "https://openstax.org/details/books/psychology-2e",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Peer-reviewed open psychology survey covering research methods, biopsychology, sensation, memory, lifespan development, and health.",
        units: &[
            unit!("u1-chapters", 1, "cog_attention", "Research, Cognition & Behavior", "🧠", "Structured open chapters paired with the free OpenStax web reader.", ["psychology", "openstax", "cognition", "memory"], [
                topic!("t1-intro", "Psychological Research & Biopsychology", "Scientific methods, neural communication, and brain structures.", ["psychology", "research", "brain"], "https://openstax.org/books/psychology-2e/pages/1-introduction"),
                topic!("t2-mem", "Learning, Thinking & Memory", "Encoding, retrieval, problem-solving, and cognitive biases.", ["memory", "learning", "cognition"], "https://openstax.org/books/psychology-2e/pages/8-introduction"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "openstax-chemistry",
        title: "OpenStax: Chemistry 2e",
        udc_code: "54",
        udc_label: "Chemistry",
        provider: "openstax",
        instructor: "OpenStax (Rice University)",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Access for free at openstax.org — OpenStax Chemistry 2e (CC BY 4.0).",
        attribution_url: "https://openstax.org/details/books/chemistry-2e",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "Peer-reviewed general chemistry textbook with worked examples covering stoichiometry, bonding, kinetics, equilibrium, and electrochemistry.",
        units: &[
            unit!("u1-chapters", 1, "chem_atoms", "General Chemistry Reference Chapters", "🧪", "High-clarity worked examples aligned with the free OpenStax web reader.", ["chemistry", "openstax", "stoichiometry", "equilibrium"], [
                topic!("t1-atoms", "Atoms, Molecules & Stoichiometry", "Atomic theory, chemical formulas, and balanced reactions.", ["atoms", "stoichiometry"], "https://openstax.org/books/chemistry-2e/pages/2-introduction"),
                topic!("t2-eq", "Thermodynamics & Chemical Equilibrium", "Enthalpy, Gibbs energy, acids, bases, and buffers.", ["equilibrium", "thermodynamics"], "https://openstax.org/books/chemistry-2e/pages/13-introduction"),
            ]),
        ],
    },

    // =======================================================================
    // COERLL — University of Texas at Austin Open German (CC BY 4.0)
    // Chapter Kurs-Paket PDFs hydrate directly into inline PDF viewer & drills.
    // =======================================================================
    CurriculumFramework {
        id: "coerll-deutsch-im-blick",
        title: "COERLL: Deutsch im Blick (Chapters 1–10)",
        udc_code: "811.112.2",
        udc_label: "German Language",
        provider: "coerll_utexas",
        instructor: "COERLL — University of Texas at Austin",
        license: CC_BY_4_LICENSE,
        attribution_notice: "Deutsch im Blick by COERLL, University of Texas at Austin (CC BY 4.0) — coerll.utexas.edu/dib.",
        attribution_url: "https://coerll.utexas.edu/dib/",
        kolibri_channel_id: None,
        requires_plugin_id: None,
        summary: "First-year university German course with downloadable chapter Kurs-Paket PDF workbooks covering real spoken German from greetings to culture.",
        units: &[
            unit!("u1-greetings", 1, "greetings_intro", "Willkommen & Daily Life", "👋", "Introductions, alphabet, numbers, campus, and everyday expressions.", ["german", "deutsch im blick", "greetings", "willkommen"], [
                topic!("t1-kap1", "Kapitel 1: Willkommen! (Kurs-Paket PDF)", "Greetings, introductions, basic questions, and German sounds.", ["kapitel 1", "greetings", "willkommen"], "https://coerll.utexas.edu/dib/toc.php?k=1", "dib_kap:1"),
                topic!("t2-kap2", "Kapitel 2: Das bin ich (Kurs-Paket PDF)", "Describing yourself, studies, hobbies, and present-tense verbs.", ["kapitel 2", "present tense", "hobbies"], "https://coerll.utexas.edu/dib/toc.php?k=2", "dib_kap:2"),
            ]),
            unit!("u2-nouns", 2, "nouns_gender", "Home, Family & Possessions", "🏷️", "Nouns, articles, gender, plurals, and describing rooms and family.", ["noun", "gender", "family", "home"], [
                topic!("t1-kap3", "Kapitel 3: Meine Familie & Freunde (PDF)", "Family vocabulary, possessive articles, and accusative basics.", ["kapitel 3", "family", "accusative"], "https://coerll.utexas.edu/dib/toc.php?k=3", "dib_kap:3"),
                topic!("t2-kap4", "Kapitel 4: Wie ich wohne (PDF)", "Apartments, furniture, colors, and adjectives.", ["kapitel 4", "home", "housing"], "https://coerll.utexas.edu/dib/toc.php?k=4", "dib_kap:4"),
            ]),
            unit!("u3-verbs", 3, "verbs", "Food, Routines & Past Tense", "🍽️", "Dining, shopping, separable verbs, and conversational Perfekt.", ["food", "routine", "perfekt", "past tense"], [
                topic!("t1-kap5", "Kapitel 5: Freizeit & Sport (PDF)", "Free-time activities, modal verbs, and scheduling.", ["kapitel 5", "modal verb", "leisure"], "https://coerll.utexas.edu/dib/toc.php?k=5", "dib_kap:5"),
                topic!("t2-kap6", "Kapitel 6: Guten Appetit! (PDF)", "Ordering food, markets, groceries, and dining etiquette.", ["kapitel 6", "food", "ordering"], "https://coerll.utexas.edu/dib/toc.php?k=6", "dib_kap:6"),
            ]),
            unit!("u4-cases", 4, "cases", "Travel, City & Cultural Perspectives", "🧭", "Transit, directions, dative/two-way prepositions, and storytelling.", ["dative", "preposition", "travel", "directions"], [
                topic!("t1-kap7", "Kapitel 7: Feste & Feiertage (PDF)", "Dates, celebrations, and cultural traditions.", ["kapitel 7", "dates", "holidays"], "https://coerll.utexas.edu/dib/toc.php?k=7", "dib_kap:7"),
                topic!("t2-kap8", "Kapitel 8: Multikulturelle Gesellschaft (PDF)", "Diversity, migration, and contemporary German society.", ["kapitel 8", "society", "dative"], "https://coerll.utexas.edu/dib/toc.php?k=8", "dib_kap:8"),
                topic!("t3-kap9", "Kapitel 9: Reisen & Orientierung (PDF)", "Trains, directions, past narratives, and travel plans.", ["kapitel 9", "travel", "directions"], "https://coerll.utexas.edu/dib/toc.php?k=9", "dib_kap:9"),
                topic!("t4-kap10", "Kapitel 10: Medien, Umwelt & Zukunft (PDF)", "Media, ecology, and expressing opinions in German.", ["kapitel 10", "media", "environment"], "https://coerll.utexas.edu/dib/toc.php?k=10", "dib_kap:10"),
            ]),
        ],
    },

    // =======================================================================
    // Additional Khan Academy Computing Courses with Live Interactive Challenges
    // =======================================================================
    CurriculumFramework {
        id: "ka-html-css-web",
        title: "Intro to HTML/CSS: Making Webpages (Khan Academy)",
        udc_code: "004.738.5",
        udc_label: "Web Development (HTML & CSS)",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Interactive offline HTML/CSS course covering semantic structure, selectors, colors, the box model, and accessible flexbox navigation.",
        units: &[
            unit!("u1-html-structure", 1, "web_html_structure", "Semantic HTML Structure", "🧱", "Headings, paragraphs, lists, and accessible document outlines.", ["html", "heading", "list", "semantic", "webpage"], [
                topic!("t1-headings-lists", "HTML Basics: Headings, Paragraphs & Lists", "Author clear semantic page structure with h1, p, ul, and li.", ["html", "headings", "lists"], "https://www.khanacademy.org/computing/computer-programming/html-css/intro-to-html"),
            ]),
            unit!("u2-css-selectors", 2, "web_css_styling", "CSS Selectors & Color", "🎨", "Class selectors, colors, contrast, and typography styling.", ["css", "selector", "class", "color", "background"], [
                topic!("t1-colors-classes", "CSS Classes, Colors & Contrast", "Style elements cleanly with class selectors and readable palettes.", ["css", "class", "color"], "https://www.khanacademy.org/computing/computer-programming/html-css/intro-to-css"),
            ]),
            unit!("u3-box-layout", 3, "web_layout", "Box Model & Spacing", "📦", "Content, padding, border, and margin layout spacing.", ["box model", "padding", "border", "margin", "layout"], [
                topic!("t1-box-model", "The CSS Box Model", "Control inner breathing room, borders, and outer margins.", ["box model", "padding", "margin"], "https://www.khanacademy.org/computing/computer-programming/html-css/css-layout-properties"),
            ]),
            unit!("u4-flexbox-a11y", 4, "web_accessibility", "Flexbox Navigation & Accessibility", "♿", "Accessible landmarks, aria labels, and horizontal flex layouts.", ["flexbox", "navigation", "aria", "accessibility", "gap"], [
                topic!("t1-flex-nav", "Accessible Flexbox Navigation", "Build clean keyboard-friendly navigation bars with Flexbox.", ["flexbox", "aria", "nav"], "https://www.khanacademy.org/computing/computer-programming/html-css/css-layout-properties"),
            ]),
        ],
    },
    CurriculumFramework {
        id: "ka-sql-databases",
        title: "Intro to SQL: Querying & Managing Data (Khan Academy)",
        udc_code: "004.65",
        udc_label: "Databases & SQL",
        provider: "khan_academy",
        instructor: "Khan Academy",
        license: KHAN_ACADEMY_LICENSE,
        attribution_notice: KHAN_ACADEMY_ATTRIBUTION_NOTICE,
        attribution_url: KHAN_ACADEMY_ATTRIBUTION_URL,
        kolibri_channel_id: Some(KHAN_ACADEMY_KOLIBRI_CHANNEL_EN),
        requires_plugin_id: None,
        summary: "Interactive offline SQL course with pre-seeded relational tables covering CREATE TABLE, SELECT, filtering, GROUP BY/HAVING, and JOINs.",
        units: &[
            unit!("u1-sql-basics", 1, "sql_basics", "Tables, INSERT & SELECT", "🗄️", "Designing relational tables, inserting rows, and querying data.", ["sql", "create table", "insert", "select", "database"], [
                topic!("t1-create-select", "Creating Tables & Querying Data", "Define schema columns, insert rows, and inspect results with SELECT.", ["create table", "insert", "select"], "https://www.khanacademy.org/computing/computer-programming/sql/sql-basics"),
            ]),
            unit!("u2-sql-filter", 2, "sql_filtering", "Filtering & Sorting Queries", "🔍", "WHERE predicates, boolean AND/OR filters, and ORDER BY sorting.", ["where", "and", "or", "order by", "filter"], [
                topic!("t1-where-order", "WHERE Filtering & ORDER BY Sorting", "Query targeted records cleanly and sort results.", ["where", "order by", "desc"], "https://www.khanacademy.org/computing/computer-programming/sql/sql-basics"),
            ]),
            unit!("u3-sql-aggregate", 3, "sql_aggregation", "Grouping & Aggregates", "📊", "COUNT, SUM, AVG, GROUP BY summaries, and HAVING filters.", ["group by", "having", "sum", "count", "aggregate"], [
                topic!("t1-group-having", "GROUP BY Summaries & HAVING", "Aggregate study logs and filter grouped totals.", ["group by", "having", "sum"], "https://www.khanacademy.org/computing/computer-programming/sql/more-advanced-sql-queries"),
            ]),
            unit!("u4-sql-joins", 4, "sql_joins", "Relational Table JOINs", "🔗", "Connecting normalized tables with primary and foreign keys.", ["join", "inner join", "foreign key", "relational"], [
                topic!("t1-inner-join", "Combining Tables with INNER JOIN", "Match learners with courses using foreign-key joins.", ["inner join", "foreign key", "on"], "https://www.khanacademy.org/computing/computer-programming/sql/relational-queries-in-sql"),
            ]),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_curr_{tag}_{}_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0),
            seq
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn all_nine_udc_wings_covered_and_religious_neutrality_enforced() {
        let dir = temp_dir("wings");
        let default_list = list_curriculum_frameworks(&dir, None, None);
        assert!(default_list.len() >= 25);
        // Religious neutrality: UDC Wing 2 MUST NOT appear unless explicitly requested.
        assert!(
            default_list.iter().all(|f| !f.udc_code.starts_with('2')),
            "Wing 2 must be omitted outside explicit Wing 2 browsing"
        );
        for wing in ['0', '1', '3', '5', '6', '7', '8', '9'] {
            let wing_str = wing.to_string();
            let list = list_curriculum_frameworks(&dir, Some(&wing_str), None);
            assert!(
                !list.is_empty(),
                "Expected canonical curriculum frameworks in UDC wing {wing}"
            );
        }
        // Explicitly querying Wing 2 surfaces comparative traditions.
        let wing2 = list_curriculum_frameworks(&dir, Some("2"), None);
        assert!(!wing2.is_empty());
        assert!(wing2.iter().all(|f| f.udc_code.starts_with('2')));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn khan_academy_outline_materialization_preserves_cc_by_nc_sa_and_required_attribution() {
        let dir = temp_dir("ka_outline");
        let manifest = materialize_curriculum_outline(&dir, "ka-calculus", None).unwrap();
        assert_eq!(manifest.id, "ka-calculus");
        assert_eq!(manifest.license, KHAN_ACADEMY_LICENSE);
        assert_eq!(manifest.source_platform, "khan-academy-outline");
        assert!(manifest.modules.len() >= 4);

        let first_mod = &manifest.modules[0];
        let first_les = &first_mod.lessons[0];
        assert_eq!(first_les.assets[0].status, "outline");
        assert_eq!(
            first_les.assets[0].source_platform.as_deref(),
            Some("kolibri:c9d7f950ab6b5a1199e3d6c10d7f0103")
        );

        let md = fs::read_to_string(
            dir.join("courses")
                .join("ka-calculus")
                .join(&first_mod.id)
                .join(&first_les.id)
                .join("lesson.md"),
        )
        .unwrap();
        assert!(md.contains(KHAN_ACADEMY_ATTRIBUTION_NOTICE));
        assert!(md.contains("CC-BY-NC-SA-4.0"));
        assert!(md.contains("not affiliated with, sponsored, or endorsed by Khan Academy"));

        // Verify installed status shows up in listing.
        let list = list_curriculum_frameworks(&dir, Some("517.2"), None);
        let entry = list.iter().find(|f| f.id == "ka-calculus").unwrap();
        assert_eq!(entry.installed_course_id.as_deref(), Some("ka-calculus"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn curriculum_spine_orders_unstructured_calculus_and_blender_lessons_in_prerequisite_order() {
        let lim = match_lesson_to_curriculum_stage("517.2", "Limits and Continuity Intro", &[]).unwrap();
        let deriv = match_lesson_to_curriculum_stage("517.2", "Chain Rule Derivatives", &[]).unwrap();
        let integ = match_lesson_to_curriculum_stage("517.2", "Riemann Sums & Definite Integrals", &[]).unwrap();
        assert!(lim.stage_index < deriv.stage_index);
        assert!(deriv.stage_index < integ.stage_index);
        assert_eq!(lim.family_key, "calc_limits");
        assert_eq!(deriv.family_key, "calc_derivatives");
        assert_eq!(integ.family_key, "calc_integrals");

        let vp = match_lesson_to_curriculum_stage("004.92", "Viewport Transform Hotkeys", &[]).unwrap();
        let mesh = match_lesson_to_curriculum_stage("004.92", "Extrude and Bevel Topology", &[]).unwrap();
        let rig = match_lesson_to_curriculum_stage("004.92", "Armature Weight Paint Rigging", &[]).unwrap();
        assert!(vp.stage_index < mesh.stage_index);
        assert!(mesh.stage_index < rig.stage_index);

        // Religious neutrality on matching too.
        assert!(match_lesson_to_curriculum_stage("9", "Comparative Dharma Ritual", &[]).is_none());
    }

    #[test]
    fn kolibri_storage_url_and_sqlite_column_parser() {
        let hash = "0123456789abcdef0123456789abcdef";
        let url = kolibri_storage_url(KOLIBRI_STUDIO_BASE_URL, hash, "mp4").unwrap();
        assert_eq!(
            url,
            "https://studio.learningequality.org/content/storage/0/1/0123456789abcdef0123456789abcdef.mp4"
        );
        assert!(kolibri_storage_url(KOLIBRI_STUDIO_BASE_URL, "badhash", "mp4").is_none());
        assert!(kolibri_storage_url(KOLIBRI_STUDIO_BASE_URL, hash, "mp4/../../x").is_none());

        let cols = crate::anki_apkg::SqliteReader::open(b"SQLite format 3\0");
        assert!(cols.is_err());
    }

    #[test]
    fn curriculum_stage_lookup_projects_canonical_order_for_known_families() {
        let (fw_id, _, s1) = framework_stage_order_for_family("517.2", "calc_limits").unwrap();
        let (fw_id2, _, s2) = framework_stage_order_for_family("517.2", "calc_integrals").unwrap();
        assert_eq!(fw_id, "ka-calculus");
        assert_eq!(fw_id, fw_id2);
        assert!(s1 < s2);

        let protos = subject_prototypes_for_udc("004.92");
        assert!(protos.iter().any(|(k, _, _, _)| *k == "b3d_modeling"));
        assert!(protos.iter().any(|(k, _, _, _)| *k == "b3d_rigging"));
    }

    #[test]
    fn curriculum_tier1_respects_higher_tier_origin_precedence() {
        let dir = temp_dir("precedence");
        let course_dir = dir.join("courses").join("loose-calc");
        fs::create_dir_all(course_dir.join("m1").join("l1")).unwrap();
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "id": "loose-calc",
            "title": "Loose Calculus Videos",
            "sourcePlatform": "local-import",
            "classification": { "system": "udc", "code": "517.2", "label": "Calculus" },
            "modules": [{
                "id": "m1",
                "title": "Chapter 1",
                "lessons": [
                    { "id": "l1", "title": "Riemann Sums & Integrals" },
                    { "id": "l2", "title": "Limits and Continuity" }
                ]
            }]
        });
        fs::write(course_dir.join("course.json"), manifest.to_string()).unwrap();

        // Seed a higher-ranked `user` label on `l1`.
        let user_lbl = crate::analysis::LessonConceptLabel {
            course_id: "loose-calc".to_string(),
            module_id: "m1".to_string(),
            lesson_id: "l1".to_string(),
            family_key: "custom_area".to_string(),
            family_title: "Custom Area Study".to_string(),
            icon: "⭐".to_string(),
            evidence: "user edit".to_string(),
            origin: "user".to_string(),
        };
        crate::analysis::set_user_lesson_concept_label(&dir, user_lbl, false).unwrap();

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, None);
        let l1_node = snap
            .nodes
            .iter()
            .find(|n| n.lessons.iter().any(|l| l.lesson_id == "l1"))
            .unwrap();
        let l2_node = snap
            .nodes
            .iter()
            .find(|n| n.lessons.iter().any(|l| l.lesson_id == "l2"))
            .unwrap();

        // User label wins on l1, while tier1 curriculum spine structures l2 cleanly!
        assert_eq!(l1_node.title, "Custom Area Study");
        assert_eq!(l1_node.label_origin, "user");
        assert_eq!(l2_node.concept_key, "calc_limits");
        assert_eq!(l2_node.label_origin, "tier1");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_course_german_map_forms_compact_fan_wedge_with_zero_garden_overlaps() {
        type TestLesson<'a> = (&'a str, &'a str);
        type TestModule<'a> = (&'a str, &'a str, Vec<TestLesson<'a>>);
        let dir = temp_dir("german_fan_wedge");
        let write_course = |id: &str, title: &str, modules: Vec<TestModule<'_>>| {
            let cdir = dir.join("courses").join(id);
            fs::create_dir_all(&cdir).unwrap();
            let mods_json: Vec<serde_json::Value> = modules
                .into_iter()
                .map(|(mid, mtitle, lessons)| {
                    let les_json: Vec<serde_json::Value> = lessons
                        .into_iter()
                        .map(|(lid, ltitle)| {
                            fs::create_dir_all(cdir.join(mid).join(lid)).unwrap();
                            serde_json::json!({ "id": lid, "title": ltitle })
                        })
                        .collect();
                    serde_json::json!({ "id": mid, "title": mtitle, "lessons": les_json })
                })
                .collect();
            let manifest = serde_json::json!({
                "schemaVersion": 1,
                "id": id,
                "title": title,
                "sourcePlatform": "thinkific",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": mods_json
            });
            fs::write(cdir.join("course.json"), manifest.to_string()).unwrap();
        };

        write_course(
            "german-primer",
            "Unlocking German Grammar",
            vec![(
                "m1",
                "Module 1",
                vec![
                    ("l1", "What is noun gender?"),
                    ("l2", "Alphabet and pronunciation"),
                    ("l3", "Overview of German cases"),
                ],
            )],
        );
        write_course(
            "german-a1",
            "German A1 Complete",
            vec![
                ("m1", "Module 1", vec![("l1", "Greetings and introductions")]),
                ("m2", "Module 2", vec![("l1", "Present verb conjugation")]),
                ("m3", "Module 3", vec![("l1", "Word order and questions")]),
                ("m4", "Module 4", vec![("l1", "Accusative case objects")]),
                ("m5", "Module 5", vec![("l1", "Ordering food at the cafe")]),
                ("m6", "Module 6", vec![("l1", "Numbers, time and dates")]),
            ],
        );
        write_course(
            "german-a2",
            "German A2 Complete",
            vec![
                ("m1", "Module 1", vec![("l1", "Dative case prepositions")]),
                ("m2", "Module 2", vec![("l1", "Past tense Perfekt")]),
                ("m3", "Module 3", vec![("l1", "Subordinate clauses")]),
                ("m4", "Module 4", vec![("l1", "Adjective endings declension")]),
                ("m5", "Module 5", vec![("l1", "Genitive case usage")]),
                ("m6", "Module 6", vec![("l1", "Passive voice and Konjunktiv")]),
            ],
        );

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, None);

        let garden: HashSet<(i32, i32)> =
            crate::expedition::GARDEN_HEXES.iter().copied().collect();
        let mut coords: HashSet<(i32, i32)> = HashSet::new();
        let mut ring_counts: HashMap<u8, usize> = HashMap::new();
        let mut max_ring = 0u8;

        for n in &snap.nodes {
            assert!(
                !garden.contains(&(n.hex_q, n.hex_r)),
                "Node '{}' overlapped central garden hex ({}, {})",
                n.title,
                n.hex_q,
                n.hex_r
            );
            assert!(
                coords.insert((n.hex_q, n.hex_r)),
                "Duplicate hex coordinate ({}, {}) on node '{}'",
                n.hex_q,
                n.hex_r,
                n.title
            );
            *ring_counts.entry(n.hex_ring).or_default() += 1;
            max_ring = max_ring.max(n.hex_ring);
        }

        assert!(
            ring_counts.get(&2).copied().unwrap_or(0) >= 2,
            "Ring 2 should branch into >=2 hexes, got {ring_counts:?}"
        );
        assert!(
            ring_counts.get(&3).copied().unwrap_or(0) >= 2,
            "Ring 3 should branch into >=2 hexes, got {ring_counts:?}"
        );
        assert!(
            max_ring <= 6,
            "Map should stay a compact fan wedge (max ring <= 6), got {max_ring} ({ring_counts:?})"
        );

        let cases_1 = snap.nodes.iter().find(|n| n.title == "Cases 1");
        let cases_2 = snap.nodes.iter().find(|n| n.title == "Cases 2");
        if let (Some(c1), Some(c2)) = (cases_1, cases_2) {
            assert!(
                c1.hex_ring < c2.hex_ring,
                "Cases 1 (ring {}) must sit inside Cases 2 (ring {})",
                c1.hex_ring,
                c2.hex_ring
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unstructured_calculus_import_orders_limits_before_derivatives_before_integrals_without_cross_branch_bleed() {
        let dir = temp_dir("calc_unstructured");
        let cdir = dir.join("courses").join("scrambled-calc");
        fs::create_dir_all(cdir.join("m1").join("l1")).unwrap();
        fs::create_dir_all(cdir.join("m1").join("l2")).unwrap();
        fs::create_dir_all(cdir.join("m1").join("l3")).unwrap();
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "id": "scrambled-calc",
            "title": "Loose Calculus Lectures",
            "sourcePlatform": "local-import",
            "classification": { "system": "udc", "code": "517.2", "label": "Calculus" },
            "modules": [{
                "id": "m1",
                "title": "Imported Videos",
                "lessons": [
                    { "id": "l1", "title": "01_Riemann_Sums_Integrals" },
                    { "id": "l2", "title": "02_Chain_Rule_Derivatives" },
                    { "id": "l3", "title": "03_Limits_and_Continuity" }
                ]
            }]
        });
        fs::write(cdir.join("course.json"), manifest.to_string()).unwrap();

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, None);

        let lim = snap
            .nodes
            .iter()
            .find(|n| n.concept_key == "calc_limits")
            .unwrap();
        let deriv = snap
            .nodes
            .iter()
            .find(|n| n.concept_key == "calc_derivatives")
            .unwrap();
        let integ = snap
            .nodes
            .iter()
            .find(|n| n.concept_key == "calc_integrals")
            .unwrap();

        assert!(lim.order_score < deriv.order_score);
        assert!(deriv.order_score < integ.order_score);
        assert!(lim.hex_ring <= deriv.hex_ring);
        assert!(deriv.hex_ring <= integ.hex_ring);

        // Cross-branch guard: Blender `004.92` must NOT match CS Algorithms `004.021`.
        let b_match = match_lesson_to_curriculum_stage("004.92", "Array Modifier & Graph Editor", &[]);
        assert!(
            b_match.is_none_or(|m| m.framework_id != "ka-computer-science"),
            "Blender lesson must never match Computer Science algorithms framework"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn visible_hexes_always_form_single_garden_connected_landmass_without_floating_islands() {
        type TestLesson<'a> = (&'a str, &'a str);
        type TestModule<'a> = (&'a str, &'a str, Vec<TestLesson<'a>>);
        let dir = temp_dir("connected_landmass");
        let write_course = |id: &str, title: &str, mods: Vec<TestModule<'_>>| {
            let cdir = dir.join("courses").join(id);
            fs::create_dir_all(&cdir).unwrap();
            let mods_json: Vec<serde_json::Value> = mods
                .into_iter()
                .map(|(mid, mtitle, lessons)| {
                    let les_json: Vec<serde_json::Value> = lessons
                        .into_iter()
                        .map(|(lid, ltitle)| {
                            fs::create_dir_all(cdir.join(mid).join(lid)).unwrap();
                            serde_json::json!({ "id": lid, "title": ltitle })
                        })
                        .collect();
                    serde_json::json!({ "id": mid, "title": mtitle, "lessons": les_json })
                })
                .collect();
            let manifest = serde_json::json!({
                "schemaVersion": 1,
                "id": id,
                "title": title,
                "sourcePlatform": "thinkific",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": mods_json
            });
            fs::write(cdir.join("course.json"), manifest.to_string()).unwrap();
        };

        write_course(
            "de-a1",
            "German A1",
            vec![
                ("m1", "Module 1", vec![("l1", "Greetings and introductions")]),
                ("m2", "Module 2", vec![("l1", "Alphabet and pronunciation")]),
                ("m3", "Module 3", vec![("l1", "Noun gender articles")]),
                ("m4", "Module 4", vec![("l1", "Present verb conjugation")]),
                ("m5", "Module 5", vec![("l1", "Word order and questions")]),
            ],
        );
        write_course(
            "de-a2",
            "German A2",
            vec![
                ("m1", "Module 1", vec![("l1", "Dative case prepositions")]),
                ("m2", "Module 2", vec![("l1", "Past tense Perfekt")]),
                ("m3", "Module 3", vec![("l1", "Subordinate clauses")]),
                ("m4", "Module 4", vec![("l1", "Adjective endings")]),
                ("m5", "Module 5", vec![("l1", "Genitive case")]),
                ("m6", "Module 6", vec![("l1", "Passive voice and Konjunktiv")]),
            ],
        );
        // Simulate completing an outer-ring lesson while leaving middle rings unstarted.
        fs::create_dir_all(dir.join("state")).unwrap();
        let ev = serde_json::json!({
            "id": "ev-1",
            "timestamp": "2026-12-21T12:00:00Z",
            "client": "test",
            "verb": "completed",
            "modality": "video",
            "target": { "courseId": "de-a2", "lessonId": "m6/l1", "title": "Passive voice and Konjunktiv" },
            "evaluations": []
        });
        fs::write(dir.join("state").join("events.jsonl"), format!("{ev}\n")).unwrap();

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, None);
        let ax_dist = |q1: i32, r1: i32, q2: i32, r2: i32| {
            ((q1 - q2).abs() + (q1 + r1 - q2 - r2).abs() + (r1 - r2).abs()) / 2
        };

        let visible: Vec<_> = snap
            .nodes
            .iter()
            .filter(|n| n.materialization > 0.0)
            .collect();
        assert!(!visible.is_empty());

        let mut reached: HashSet<usize> = HashSet::new();
        let mut q = std::collections::VecDeque::new();
        for (i, n) in visible.iter().enumerate() {
            if crate::expedition::GARDEN_HEXES
                .iter()
                .any(|&(gq, gr)| ax_dist(n.hex_q, n.hex_r, gq, gr) == 1)
            {
                reached.insert(i);
                q.push_back(i);
            }
        }
        while let Some(cur) = q.pop_front() {
            for (j, nb) in visible.iter().enumerate() {
                if !reached.contains(&j)
                    && ax_dist(visible[cur].hex_q, visible[cur].hex_r, nb.hex_q, nb.hex_r) == 1
                {
                    reached.insert(j);
                    q.push_back(j);
                }
            }
        }
        assert_eq!(
            reached.len(),
            visible.len(),
            "All visible hexes must be edge-connected to the central garden with zero floating islands"
        );

        let ring_by_id: HashMap<&str, u8> = snap
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.hex_ring))
            .collect();
        for e in &snap.edges {
            let fr = ring_by_id[e.from_id.as_str()];
            let tr = ring_by_id[e.to_id.as_str()];
            assert!(
                tr >= fr && tr - fr <= 1,
                "Expected short-hop outward edges (<= 1 ring), got {fr} -> {tr}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shelved_computer_science_outline_groups_into_clean_units_without_weather_or_home_bleed() {
        let dir = temp_dir("cs_clean_units");
        materialize_curriculum_outline(&dir, "ka-computer-science", None).unwrap();
        let _ = crate::analysis::refresh_library_analysis(&dir).unwrap();

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, Some("0"));

        let titles: HashSet<&str> = snap.nodes.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(snap.nodes.len(), 5, "Expected 5 CS units, got {titles:?}");
        for expected in [
            "Information & Binary",
            "Programming Fundamentals",
            "Algorithms & Complexity",
            "Internet & Networking",
            "Cryptography & Information Theory",
        ] {
            assert!(
                titles.contains(expected),
                "Missing expected CS unit '{expected}' in {titles:?}"
            );
        }
        assert!(!titles.contains("Home & Daily Life"));
        assert!(!titles.contains("Weather & Seasons"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mit_ocw_outline_materialization_preserves_faculty_and_cc_by_nc_sa_citation() {
        let dir = temp_dir("mit_ocw_mat");
        let manifest =
            materialize_curriculum_outline(&dir, "mit-18-06sc-linear-algebra", None).unwrap();
        assert_eq!(manifest.license, MIT_OCW_LICENSE);
        assert_eq!(manifest.source_platform, "mit-ocw-outline");
        assert!(manifest.instructor.contains("Gilbert Strang"));

        let first_mod = &manifest.modules[0];
        let first_les = &first_mod.lessons[0];
        assert_eq!(first_les.assets[0].status, "outline");
        assert_eq!(
            first_les.assets[0].source_platform.as_deref(),
            Some("ia:MIT18.06SCF11:1")
        );

        let md = fs::read_to_string(
            dir.join("courses")
                .join("mit-18-06sc-linear-algebra")
                .join(&first_mod.id)
                .join(&first_les.id)
                .join("lesson.md"),
        )
        .unwrap();
        assert!(md.contains("Gilbert Strang"));
        assert!(md.contains("MIT OpenCourseWare"));
        assert!(md.contains("CC-BY-NC-SA-4.0"));
        assert!(md.contains("not affiliated with, sponsored, or endorsed by MIT"));

        let py = materialize_curriculum_outline(&dir, "mit-6-0001-python", None).unwrap();
        assert!(py.instructor.contains("Ana Bell"));
        assert_eq!(
            py.modules[0].lessons[0].assets[0].source_platform.as_deref(),
            Some("ia:MIT6.0001F16:1")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blender_foundation_outline_stamps_optional_blender_bridge_plugin() {
        let dir = temp_dir("blender_mat");
        let manifest = materialize_curriculum_outline(&dir, "blender-fundamentals", None).unwrap();
        assert_eq!(manifest.license, CC_BY_4_LICENSE);
        assert_eq!(manifest.source_platform, "blender-studio-outline");
        assert_eq!(manifest.requires_plugins.len(), 1);
        assert_eq!(manifest.requires_plugins[0].id, BLENDER_TOOL_PLUGIN_ID);
        assert!(manifest.requires_plugins[0].optional);
        assert!(manifest.modules[0].lessons[0].assets[0]
            .source_platform
            .as_deref()
            .unwrap()
            .starts_with("peertube:video.blender.org:"));

        let list = list_curriculum_frameworks(&dir, Some("004.92"), None);
        let entry = list
            .iter()
            .find(|f| f.id == "blender-fundamentals")
            .unwrap();
        assert_eq!(
            entry.requires_plugin_id.as_deref(),
            Some(BLENDER_TOOL_PLUGIN_ID)
        );
        assert_eq!(entry.installed_course_id.as_deref(), Some("blender-fundamentals"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn internet_archive_ocw_metadata_resolver_pairs_512kb_mp4_srt_and_notes() {
        let sample = serde_json::json!({
            "files": [
                { "name": "MIT6_0001F16_Lec01_orig.mp4", "format": "MPEG4", "size": "180000000" },
                { "name": "MIT6_0001F16_Lec01_512kb.mp4", "format": "512Kb MPEG4", "size": "42000000" },
                { "name": "MIT6_0001F16_Lec01.en.srt", "format": "SubRip", "size": "18400" },
                { "name": "MIT6_0001F16_Lec01_notes.pdf", "format": "Text PDF", "size": "320000" },
                { "name": "MIT6_0001F16_Lec02_512kb.mp4", "format": "512Kb MPEG4", "size": "41000000" },
                { "name": "MIT6_0001F16_Lec01_thumb.mp4", "format": "Thumbnail", "size": "150000" }
            ]
        })
        .to_string();

        let assets = resolve_ia_ocw_lesson_assets(
            &sample,
            "MIT6.0001F16",
            1,
            "Lecture 1: What Is Computation?",
        )
        .unwrap();
        assert!(assets.len() >= 2);
        let vid = assets.iter().find(|a| a.asset_type == "video").unwrap();
        assert!(vid.download_url.contains("MIT6_0001F16_Lec01_512kb.mp4"));
        let cap = assets.iter().find(|a| a.asset_type == "captions").unwrap();
        assert!(cap.is_srt_caption);
        assert_eq!(cap.target_file, "captions.vtt");
        let pdf = assets.iter().find(|a| a.asset_type == "pdf").unwrap();
        assert_eq!(pdf.target_file, "document.pdf");
    }

    #[test]
    fn peertube_search_and_video_resolvers_extract_mp4_and_english_vtt() {
        let search = serde_json::json!({
            "data": [
                { "uuid": "aaa-111", "name": "Blender Render Demo" },
                { "uuid": "bbb-222", "name": "First Steps - Blender Fundamentals" }
            ]
        })
        .to_string();
        assert_eq!(
            pick_best_peertube_video_uuid(&search, "First Steps in Blender").as_deref(),
            Some("bbb-222")
        );

        let video = serde_json::json!({
            "files": [],
            "streamingPlaylists": [{
                "files": [
                    { "resolution": { "id": 1080 }, "size": 90000000, "fileDownloadUrl": "https://video.blender.org/download/videos/bbb-1080.mp4" },
                    { "resolution": { "id": 720 }, "size": 45000000, "fileDownloadUrl": "https://video.blender.org/download/videos/bbb-720.mp4" }
                ]
            }]
        })
        .to_string();
        let captions = serde_json::json!({
            "data": [
                { "language": { "id": "de" }, "captionPath": "/lazy-static/video-captions/bbb-de.vtt" },
                { "language": { "id": "en" }, "captionPath": "/lazy-static/video-captions/bbb-en.vtt" }
            ]
        })
        .to_string();

        let assets =
            resolve_peertube_lesson_assets(&video, Some(&captions), "video.blender.org").unwrap();
        let vid = assets.iter().find(|a| a.asset_type == "video").unwrap();
        assert!(vid.download_url.ends_with("bbb-720.mp4"));
        let cap = assets.iter().find(|a| a.asset_type == "captions").unwrap();
        assert_eq!(
            cap.download_url,
            "https://video.blender.org/lazy-static/video-captions/bbb-en.vtt"
        );
        assert!(!cap.is_srt_caption);
    }

    #[test]
    fn phet_url_validation_and_coerll_dib_chapter_pdf_extraction() {
        assert_eq!(
            phet_simulation_download_url("circuit-construction-kit-dc").as_deref(),
            Some("https://phet.colorado.edu/sims/html/circuit-construction-kit-dc/latest/circuit-construction-kit-dc_en.html")
        );
        assert!(phet_simulation_download_url("../etc/passwd").is_none());
        assert!(phet_simulation_download_url("Bad Slug!").is_none());

        let html = r#"
          <ul>
            <li><a href="pdfs/dib_kap01.pdf">Kapitel Eins</a></li>
            <li><a href="/dib/pdfs/dib_kap02.pdf">Kapitel Zwei</a></li>
          </ul>
        "#;
        assert_eq!(
            resolve_dib_chapter_pdf_url(html, 1).as_deref(),
            Some("https://coerll.utexas.edu/dib/pdfs/dib_kap01.pdf")
        );
        assert_eq!(
            resolve_dib_chapter_pdf_url(html, 2).as_deref(),
            Some("https://coerll.utexas.edu/dib/pdfs/dib_kap02.pdf")
        );
        assert!(resolve_dib_chapter_pdf_url(html, 11).is_none());

        // Preceding context + size marker picks the full chapter workbook over vocab sheet
        let toc_html = r#"
          <div><h3>Kapitel Drei</h3> [<a href="pdfs/k_03.pdf">pdf, 3.6 MB</a>]</div>
          <div><a href="pdfs/vocab_03.pdf">Wortschatz PDF</a></div>
        "#;
        let cands = resolve_dib_chapter_pdf_candidates(toc_html, 3, true);
        assert_eq!(
            cands.first().map(String::as_str),
            Some("https://coerll.utexas.edu/dib/pdfs/k_03.pdf")
        );

        // Boundary safety: chapter 1 must NEVER match chapter 10
        let index_html = r#"
          <a href="pdfs/kap10.pdf">Kapitel Zehn</a>
          <a href="pdfs/kap1.pdf">Kapitel Eins</a>
        "#;
        assert_eq!(
            resolve_dib_chapter_pdf_url(index_html, 1).as_deref(),
            Some("https://coerll.utexas.edu/dib/pdfs/kap1.pdf")
        );
    }

    #[test]
    fn multi_provider_calculus_outlines_merge_into_connected_landmass() {
        let dir = temp_dir("multi_calc_merge");
        materialize_curriculum_outline(&dir, "ka-calculus", None).unwrap();
        materialize_curriculum_outline(&dir, "mit-18-01sc-calculus", None).unwrap();
        let _ = crate::analysis::refresh_library_analysis(&dir).unwrap();

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, Some("5"));

        let deriv = snap
            .nodes
            .iter()
            .find(|n| n.concept_key == "calc_derivatives")
            .expect("Expected merged calc_derivatives territory");
        let course_ids: HashSet<&str> = deriv
            .lessons
            .iter()
            .map(|l| l.course_id.as_str())
            .collect();
        assert!(
            course_ids.contains("ka-calculus") && course_ids.contains("mit-18-01sc-calculus"),
            "Khan and MIT OCW calculus lessons should merge into one territory, got {course_ids:?}"
        );

        let ax_dist = |q1: i32, r1: i32, q2: i32, r2: i32| {
            ((q1 - q2).abs() + (q1 + r1 - q2 - r2).abs() + (r1 - r2).abs()) / 2
        };
        let visible: Vec<_> = snap
            .nodes
            .iter()
            .filter(|n| n.materialization > 0.0)
            .collect();
        assert!(!visible.is_empty());
        let mut reached = HashSet::new();
        let mut q = std::collections::VecDeque::new();
        for (i, n) in visible.iter().enumerate() {
            if crate::expedition::GARDEN_HEXES
                .iter()
                .any(|&(gq, gr)| ax_dist(n.hex_q, n.hex_r, gq, gr) == 1)
            {
                reached.insert(i);
                q.push_back(i);
            }
        }
        while let Some(cur) = q.pop_front() {
            for (j, nb) in visible.iter().enumerate() {
                if !reached.contains(&j)
                    && ax_dist(visible[cur].hex_q, visible[cur].hex_r, nb.hex_q, nb.hex_r) == 1
                {
                    reached.insert(j);
                    q.push_back(j);
                }
            }
        }
        assert_eq!(reached.len(), visible.len());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn complementary_suggestions_detect_struggle_support_with_fresh_modality() {
        let dir = temp_dir("comp_struggle");
        materialize_curriculum_outline(&dir, "ka-physics", None).unwrap();
        fs::create_dir_all(dir.join("state")).unwrap();
        // Two failed evaluations on the Forces & Newton's Laws lesson.
        let ev1 = serde_json::json!({
            "id": "e1",
            "timestamp": "2026-12-21T10:00:00Z",
            "client": "test",
            "verb": "answered",
            "modality": "quiz",
            "target": { "courseId": "ka-physics", "lessonId": "u2-forces/t1-newton" },
            "evaluations": [
                { "outcome": "fail", "fsrsRating": 1, "concept": "phys_forces" },
                { "outcome": "fail", "fsrsRating": 1, "concept": "phys_forces" }
            ]
        });
        fs::write(dir.join("state").join("events.jsonl"), format!("{ev1}\n")).unwrap();

        let sugs = recommend_complementary_courses(&dir, &dir, Some("ka-physics"), None, 3);
        assert!(
            sugs.iter()
                .any(|s| s.reason_kind == "struggle_support"
                    && (s.framework_id == "phet-physics-labs"
                        || s.framework_id == "mit-8-01-mechanics")),
            "Expected struggle_support suggestion for Physics Forces, got {sugs:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn complementary_suggestions_detect_prerequisite_gap_fill() {
        let dir = temp_dir("comp_gap");
        let cdir = dir.join("courses").join("custom-integrals");
        fs::create_dir_all(cdir.join("m1").join("l1")).unwrap();
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "id": "custom-integrals",
            "title": "Applied Integrals Workshop",
            "sourcePlatform": "local-import",
            "classification": { "system": "udc", "code": "517.2", "label": "Calculus" },
            "modules": [{
                "id": "m1",
                "title": "Integration",
                "lessons": [
                    { "id": "l1", "title": "Riemann Sums & Definite Integrals" }
                ]
            }]
        });
        fs::write(cdir.join("course.json"), manifest.to_string()).unwrap();

        let sugs = recommend_complementary_courses(&dir, &dir, Some("custom-integrals"), None, 4);
        let gap = sugs
            .iter()
            .find(|s| {
                s.reason_kind == "gap_fill"
                    && (s.framework_id == "ka-calculus"
                        || s.framework_id == "mit-18-01sc-calculus")
            })
            .expect("Expected calculus gap_fill suggestion");
        assert!(
            !gap.matched_concepts.is_empty(),
            "Gap suggestion should name missing prerequisite concepts"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn complementary_suggestions_detect_course_ending_for_external_german_course() {
        let dir = temp_dir("comp_ending_de");
        let cdir = dir.join("courses").join("speedy-de-a1");
        fs::create_dir_all(&cdir).unwrap();
        let lessons: Vec<serde_json::Value> = (1..=5)
            .map(|i| {
                fs::create_dir_all(cdir.join("m1").join(format!("l{i}"))).unwrap();
                serde_json::json!({ "id": format!("l{i}"), "title": format!("German Lesson {i}") })
            })
            .collect();
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "id": "speedy-de-a1",
            "title": "Speedy German A1",
            "sourcePlatform": "thinkific",
            "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
            "modules": [{ "id": "m1", "title": "Core", "lessons": lessons }]
        });
        fs::write(cdir.join("course.json"), manifest.to_string()).unwrap();
        fs::create_dir_all(dir.join("state")).unwrap();
        let mut log = String::new();
        for i in 1..=4 {
            let ev = serde_json::json!({
                "id": format!("done-{i}"),
                "timestamp": format!("2026-12-21T10:0{i}:00Z"),
                "client": "test",
                "verb": "completed",
                "modality": "video",
                "target": { "courseId": "speedy-de-a1", "lessonId": format!("m1/l{i}") },
                "evaluations": []
            });
            log.push_str(&ev.to_string());
            log.push('\n');
        }
        fs::write(dir.join("state").join("events.jsonl"), log).unwrap();

        let sugs = recommend_complementary_courses(&dir, &dir, Some("speedy-de-a1"), None, 3);
        assert!(
            sugs.iter()
                .any(|s| s.framework_id == "coerll-deutsch-im-blick"
                    && s.reason_kind == "course_ending"),
            "Expected course_ending suggestion for Deutsch im Blick, got {sugs:?}"
        );
        // Language guard: zero unrelated `811.*` languages.
        assert!(sugs
            .iter()
            .all(|s| !s.udc_code.starts_with("811.") || s.udc_code.starts_with("811.112.2")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn complementary_suggestions_offer_branch_paths_and_enforce_religious_neutrality() {
        let dir = temp_dir("comp_branch");
        materialize_curriculum_outline(&dir, "blender-fundamentals", None).unwrap();

        let sugs = recommend_complementary_courses(&dir, &dir, Some("blender-fundamentals"), None, 4);
        assert!(
            sugs.iter().all(|s| s.framework_id != "blender-fundamentals"),
            "Must never suggest an already-shelved course"
        );
        assert!(
            sugs.iter().all(|s| !s.udc_code.starts_with('2')),
            "Wing 2 must never auto-surface outside explicit Wing 2 study"
        );
        assert!(
            sugs.iter().any(|s| s.framework_id == "blender-geometry-nodes"
                || s.framework_id == "blender-scripting-for-artists"
                || s.framework_id == "blender-grease-pencil-story"),
            "Expected adjacent Blender branch suggestions, got {sugs:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn materialize_curriculum_outline_is_idempotent_and_preserves_archived_lessons() {
        let dir = temp_dir("idempotent_mat");
        let mut first = materialize_curriculum_outline(&dir, "mit-6-0001-python", None).unwrap();
        assert_eq!(first.modules[0].lessons[0].assets[0].status, "outline");
        first.modules[0].lessons[0].assets[0].status = "archived".to_string();
        let manifest_path = dir.join("courses").join("mit-6-0001-python").join("course.json");
        fs::write(&manifest_path, serde_json::to_string_pretty(&first).unwrap()).unwrap();

        let second = materialize_curriculum_outline(&dir, "mit-6-0001-python", None).unwrap();
        assert_eq!(
            second.modules[0].lessons[0].assets[0].status, "archived",
            "Re-shelving must preserve already-downloaded lessons"
        );

        let updated =
            materialize_curriculum_outline(&dir, "mit-6-0001-python", Some("004.4")).unwrap();
        assert_eq!(updated.modules[0].lessons[0].assets[0].status, "archived");
        assert_eq!(
            updated.classification.as_ref().map(|c| c.code.as_str()),
            Some("004.4")
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn has_downloadable_media_distinguishes_tier_a_courses_from_reference_roadmaps() {
        for id in [
            "ka-calculus",
            "mit-18-06sc-linear-algebra",
            "blender-fundamentals",
            "phet-physics-labs",
            "coerll-deutsch-im-blick",
        ] {
            let fw = find_curriculum_framework(id).unwrap();
            assert!(fw.has_downloadable_media(), "{id} should be downloadable");
        }
        let spine = find_curriculum_framework("spine-3d-blender").unwrap();
        assert!(!spine.has_downloadable_media());

        let dir = temp_dir("downloadable_only_sugs");
        materialize_curriculum_outline(&dir, "ka-physics", None).unwrap();
        let sugs = recommend_complementary_courses(&dir, &dir, Some("ka-physics"), None, 8);
        assert!(!sugs.is_empty());
        assert!(sugs.iter().all(|s| s.has_downloadable_media));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn khan_cs_web_sql_materialize_and_backfill_challenges_cleanly() {
        let dir = temp_dir("ka_challenges");

        // 1. Fresh materialization includes challenge.json and `challenge` asset for all 15 KA CS lessons.
        let cs = materialize_curriculum_outline(&dir, "ka-computer-science", None).unwrap();
        let mut cs_count = 0usize;
        for m in &cs.modules {
            for l in &m.lessons {
                assert!(
                    l.assets.iter().any(|a| a.asset_type == "challenge" && a.file == "challenge.json"),
                    "Missing challenge asset on {}/{}",
                    m.id,
                    l.id
                );
                assert!(dir
                    .join("courses/ka-computer-science")
                    .join(&m.id)
                    .join(&l.id)
                    .join("challenge.json")
                    .is_file());
                cs_count += 1;
            }
        }
        assert_eq!(cs_count, 15);

        // 2. HTML/CSS and SQL courses materialize with live coding challenges.
        for (cid, expected_lang) in [("ka-html-css-web", "html_css"), ("ka-sql-databases", "sql")] {
            let man = materialize_curriculum_outline(&dir, cid, None).unwrap();
            let m0 = &man.modules[0];
            let l0 = &m0.lessons[0];
            let ch = crate::challenges::load_or_backfill_lesson_challenge(
                &dir.join("courses").join(cid),
                cid,
                &m0.id,
                &l0.id,
            )
            .unwrap()
            .expect("Expected built-in challenge");
            assert_eq!(ch.language, expected_lang);
        }

        // 3. Backfill upgrades an existing pre-challenge `ka-computer-science` folder in place.
        let mut legacy = cs.clone();
        for m in &mut legacy.modules {
            for l in &mut m.lessons {
                l.assets.retain(|a| a.asset_type != "challenge");
            }
        }
        let changed = crate::challenges::backfill_course_builtin_challenges(
            &dir.join("courses/ka-computer-science"),
            &mut legacy,
        );
        assert!(changed);
        assert!(legacy.modules[0].lessons[0]
            .assets
            .iter()
            .any(|a| a.asset_type == "challenge"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kolibri_resolver_matches_video_plus_companion_perseus_exercise_with_item_ids() {
        let tmp = temp_dir("kolibri_multi");
        let db_path = tmp.join("channel.sqlite3");
        let status = std::process::Command::new("python3")
            .arg("-c")
            .arg(
                r#"
import json, sqlite3, sys
con = sqlite3.connect(sys.argv[1])
cur = con.cursor()
cur.execute("CREATE TABLE content_contentnode (id TEXT, title TEXT, description TEXT, kind TEXT, parent_id TEXT, available INTEGER)")
cur.execute("CREATE TABLE content_file (id TEXT, contentnode_id TEXT, local_file_id TEXT, preset TEXT, thumbnail INTEGER, file_size INTEGER)")
cur.execute("CREATE TABLE content_localfile (id TEXT, extension TEXT, file_size INTEGER)")
cur.execute("CREATE TABLE content_assessmentmetadata (id TEXT, contentnode_id TEXT, assessment_item_ids TEXT)")
cur.executemany("INSERT INTO content_contentnode VALUES (?,?,?,?,?,?)", [
    ("root", "Math", "", "topic", "", 1),
    ("alg", "Algebra Foundations", "", "topic", "root", 1),
    ("unit_lin", "Linear Equations", "", "topic", "alg", 1),
    ("vid1", "Solving Linear Equations", "Walkthrough", "video", "unit_lin", 1),
    ("ex1", "Practice Linear Equations", "Perseus set", "exercise", "unit_lin", 1),
])
vhash = "11111111111111111111111111111111"
ehash = "22222222222222222222222222222222"
cur.executemany("INSERT INTO content_localfile VALUES (?,?,?)", [
    (vhash, "mp4", 500000),
    (ehash, "perseus", 12000),
])
cur.executemany("INSERT INTO content_file VALUES (?,?,?,?,?,?)", [
    ("f1", "vid1", vhash, "low_res_video", 0, 500000),
    ("f2", "ex1", ehash, "exercise", 0, 12000),
])
cur.execute("INSERT INTO content_assessmentmetadata VALUES (?,?,?)", ("a1", "ex1", json.dumps(["item_b", "item_a"])))
con.commit()
con.close()
"#,
            )
            .arg(&db_path)
            .status();

        if status.is_ok_and(|s| s.success()) {
            let bytes = fs::read(&db_path).unwrap();
            let resolved = resolve_kolibri_lesson_assets_from_sqlite(
                &bytes,
                "Pre-Algebra & Algebra 1",
                "Unit 2: Linear Equations & Inequalities",
                "Solving Linear Equations",
            )
            .unwrap();
            assert!(
                resolved.iter().any(|a| a.node_kind == "video" && a.extension == "mp4"),
                "Expected video asset, got {resolved:?}"
            );
            let ex = resolved
                .iter()
                .find(|a| a.node_kind == "exercise" && a.extension == "perseus")
                .expect("Expected companion Perseus exercise asset");
            assert_eq!(ex.assessment_item_ids, vec!["item_b", "item_a"]);
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn kolibri_resolver_matches_via_canonical_topic_keywords() {
        let tmp = temp_dir("kolibri_kw");
        let db_path = tmp.join("channel.sqlite3");
        let status = std::process::Command::new("python3")
            .arg("-c")
            .arg(
                r#"
import json, sqlite3, sys
con = sqlite3.connect(sys.argv[1])
cur = con.cursor()
cur.execute("CREATE TABLE content_contentnode (id TEXT, title TEXT, description TEXT, kind TEXT, parent_id TEXT, available INTEGER)")
cur.execute("CREATE TABLE content_file (id TEXT, contentnode_id TEXT, local_file_id TEXT, preset TEXT, thumbnail INTEGER, file_size INTEGER)")
cur.execute("CREATE TABLE content_localfile (id TEXT, extension TEXT, file_size INTEGER)")
cur.executemany("INSERT INTO content_contentnode VALUES (?,?,?,?,?,?)", [
    ("root", "Physics", "", "topic", "", 1),
    ("kin", "Kinematics", "", "topic", "root", 1),
    ("vid_proj", "Projectile Velocity Basics", "", "video", "kin", 1),
])
vhash = "33333333333333333333333333333333"
cur.execute("INSERT INTO content_localfile VALUES (?,?,?)", (vhash, "mp4", 400000))
cur.execute("INSERT INTO content_file VALUES (?,?,?,?,?,?)", ("f1", "vid_proj", vhash, "low_res_video", 0, 400000))
con.commit()
con.close()
"#,
            )
            .arg(&db_path)
            .status();

        if status.is_ok_and(|s| s.success()) {
            let bytes = fs::read(&db_path).unwrap();
            let resolved = resolve_kolibri_lesson_assets_from_sqlite(
                &bytes,
                "Physics: Mechanics to Modern",
                "Unit 1: Kinematics & Motion",
                "1D & 2D Motion Equations",
            )
            .unwrap();
            assert!(
                resolved.iter().any(|a| a.node_id == "vid_proj"),
                "Expected keyword-matched Kolibri node `vid_proj`, got {resolved:?}"
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn kolibri_resolver_isolates_computing_from_math_exercises() {
        let tmp = temp_dir("kolibri_domain_iso");
        let db_path = tmp.join("channel.sqlite3");
        let status = std::process::Command::new("python3")
            .arg("-c")
            .arg(
                r#"
import json, sqlite3, sys
con = sqlite3.connect(sys.argv[1])
cur = con.cursor()
cur.execute("CREATE TABLE content_contentnode (id TEXT, title TEXT, description TEXT, kind TEXT, parent_id TEXT, available INTEGER)")
cur.execute("CREATE TABLE content_file (id TEXT, contentnode_id TEXT, local_file_id TEXT, preset TEXT, thumbnail INTEGER, file_size INTEGER)")
cur.execute("CREATE TABLE content_localfile (id TEXT, extension TEXT, file_size INTEGER)")
cur.execute("CREATE TABLE content_assessmentmetadata (id TEXT, contentnode_id TEXT, assessment_item_ids TEXT)")
cur.executemany("INSERT INTO content_contentnode VALUES (?,?,?,?,?,?)", [
    ("math_root", "Math", "", "topic", "", 1),
    ("arith", "Arithmetic", "", "topic", "math_root", 1),
    ("math_ex", "Multiplying numbers in different bases", "", "exercise", "arith", 1),
    ("cs_root", "Computing", "", "topic", "", 1),
    ("cs_inet", "Computers and the Internet", "", "topic", "cs_root", 1),
    ("cs_vid", "Bits and binary", "", "video", "cs_inet", 1),
    ("cs_ex", "Binary numbers practice", "", "exercise", "cs_inet", 1),
])
mhash = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
vhash = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
chash = "cccccccccccccccccccccccccccccccc"
cur.executemany("INSERT INTO content_localfile VALUES (?,?,?)", [
    (mhash, "perseus", 10000),
    (vhash, "mp4", 400000),
    (chash, "perseus", 11000),
])
cur.executemany("INSERT INTO content_file VALUES (?,?,?,?,?,?)", [
    ("f1", "math_ex", mhash, "exercise", 0, 10000),
    ("f2", "cs_vid", vhash, "low_res_video", 0, 400000),
    ("f3", "cs_ex", chash, "exercise", 0, 11000),
])
cur.execute("INSERT INTO content_assessmentmetadata VALUES (?,?,?)", ("a1", "cs_ex", json.dumps(["bin_1"])))
con.commit()
con.close()
"#,
            )
            .arg(&db_path)
            .status();

        if status.is_ok_and(|s| s.success()) {
            let bytes = fs::read(&db_path).unwrap();
            let resolved = resolve_kolibri_lesson_assets_from_sqlite(
                &bytes,
                "AP Computer Science Principles",
                "Unit 1: Binary, Bits & Information",
                "Bits & Binary Numbers",
            )
            .unwrap();
            assert!(
                resolved.iter().all(|a| a.node_id != "math_ex"),
                "Math exercise leaked into Computer Science lesson: {resolved:?}"
            );
            assert!(
                resolved.iter().any(|a| a.node_id == "cs_vid"),
                "Expected CS video `cs_vid`, got {resolved:?}"
            );
            assert!(
                resolved.iter().any(|a| a.node_id == "cs_ex"),
                "Expected CS exercise `cs_ex`, got {resolved:?}"
            );
        }

        let _ = fs::remove_dir_all(&tmp);
    }
}
