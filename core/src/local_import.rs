//! `local_import.rs` — Zero-CLI Local Folder, Video Lecture & PDF Textbook Course Importer.
//!
//! Turns any local study folder (videos, audio, PDFs, Markdown notes, `.srt`/`.vtt` captions,
//! `*.quiz.json`), any standalone `.pdf` textbook/workbook, or an existing `course.json` folder
//! into a clean, human-readable SPEC v1.1 course inside `<archive_root>/courses/<slug>/`.
//!
//! After import, the caller triggers the automatic assessment pipeline (Tier 1 -> Tier 2 ->
//! optional Tier 3) so the new course immediately lands on the Concept Cartography Map, Smart
//! Coach, and Expedition sessions alongside everything else in the learner's library.

use crate::classification::{normalize_udc_code, suggest_udc_for_course, udc_wing_for_code, UdcClassification};
use crate::decks::slugify;
use crate::pdf::extract_pages;
use crate::spec::{CourseLesson, CourseManifest, CourseModule, LessonAsset};
use crate::vtt::parse_vtt_cues;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const PAGES_PER_PDF_SECTION: usize = 12;

/// Summary returned after importing a local course folder or PDF textbook.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalCourseImportReport {
    pub course_id: String,
    pub title: String,
    pub udc_code: String,
    pub modules_count: usize,
    pub lessons_count: usize,
    pub copied_files: usize,
}

fn clean_display_title(raw: &str) -> String {
    let base = raw.replace(['_', '-'], " ");
    let trimmed = base
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ' ')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if trimmed.is_empty() {
        base.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        trimmed
    }
}

fn resolve_classification(
    title: &str,
    sample_text: &str,
    udc_override: Option<&str>,
) -> UdcClassification {
    if let Some(raw_code) = udc_override.map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(code) = normalize_udc_code(raw_code) {
            let label = crate::classification::search_udc_catalog(&code)
                .into_iter()
                .find(|u| u.code == code)
                .map(|u| u.label)
                .unwrap_or_else(|| udc_wing_for_code(&code).1.to_string());
            return UdcClassification {
                system: "udc".to_string(),
                code,
                label,
                relations: Vec::new(),
            };
        }
    }
    // Prefer a direct course-title match first so incidental body keywords (e.g. "energy" inside
    // a Physics Mechanics lecture) don't override the explicit subject title.
    suggest_udc_for_course(title, "")
        .or_else(|| suggest_udc_for_course(title, sample_text))
        .unwrap_or_else(|| UdcClassification {
            system: "udc".to_string(),
            code: "001".to_string(),
            label: "Research, Study Skills & General Knowledge".to_string(),
            relations: Vec::new(),
        })
}

pub fn convert_srt_to_webvtt(srt_raw: &str) -> String {
    let mut lines = vec!["WEBVTT".to_string(), String::new()];
    for line in srt_raw.replace("\r\n", "\n").lines() {
        let t = line.trim();
        if t.contains("-->") {
            lines.push(t.replace(',', "."));
        } else {
            lines.push(line.to_string());
        }
    }
    lines.join("\n")
}

fn is_hidden_or_appledouble(name: &str) -> bool {
    name.starts_with('.') || name.eq_ignore_ascii_case("Thumbs.db")
}

fn asset_kind_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "mp4" | "mkv" | "webm" | "mov" | "m4v" => Some("video"),
        "mp3" | "m4a" | "wav" | "ogg" | "oga" | "flac" | "opus" => Some("audio"),
        "pdf" => Some("pdf"),
        "md" | "txt" => Some("markdown"),
        "vtt" | "srt" => Some("captions"),
        _ => None,
    }
}

fn unique_course_id(archive_root: &Path, desired: &str) -> String {
    let base = {
        let s = slugify(desired);
        if s.is_empty() { "local-course".to_string() } else { s }
    };
    let courses_dir = archive_root.join("courses");
    if !courses_dir.join(&base).exists() {
        return base;
    }
    for n in 2..=99 {
        let cand = format!("{base}-{n}");
        if !courses_dir.join(&cand).exists() {
            return cand;
        }
    }
    format!("{base}-{}", chrono::Utc::now().timestamp())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<usize, String> {
    fs::create_dir_all(dst).map_err(|e| format!("Failed creating {}: {e}", dst.display()))?;
    let mut count = 0usize;
    for entry in fs::read_dir(src).map_err(|e| format!("Failed reading {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("Failed reading directory entry: {e}"))?;
        let fname = entry.file_name().to_string_lossy().to_string();
        if is_hidden_or_appledouble(&fname) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&fname);
        if from.is_dir() {
            count += copy_dir_recursive(&from, &to)?;
        } else if from.is_file() {
            fs::copy(&from, &to)
                .map_err(|e| format!("Failed copying {}: {e}", from.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

fn import_existing_course_dir(
    archive_root: &Path,
    source_dir: &Path,
    title_override: Option<&str>,
    udc_override: Option<&str>,
) -> Result<LocalCourseImportReport, String> {
    let manifest_raw = fs::read_to_string(source_dir.join("course.json"))
        .map_err(|e| format!("Could not read course.json: {e}"))?;
    let mut manifest: CourseManifest = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("Invalid course.json in selected folder: {e}"))?;
    if let Some(t) = title_override.map(str::trim).filter(|s| !s.is_empty()) {
        manifest.title = t.to_string();
    }
    if manifest.classification.is_none() || udc_override.is_some_and(|s| !s.trim().is_empty()) {
        manifest.classification = Some(resolve_classification(
            &manifest.title,
            &manifest.subject,
            udc_override,
        ));
    }
    let course_id = unique_course_id(archive_root, &manifest.id);
    manifest.id = course_id.clone();
    let dst_dir = archive_root.join("courses").join(&course_id);
    let copied_files = copy_dir_recursive(source_dir, &dst_dir)?;
    let out_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing course.json: {e}"))?;
    fs::write(dst_dir.join("course.json"), out_json)
        .map_err(|e| format!("Failed writing course.json: {e}"))?;
    let lessons_count = manifest.modules.iter().map(|m| m.lessons.len()).sum();
    Ok(LocalCourseImportReport {
        course_id,
        title: manifest.title,
        udc_code: manifest
            .classification
            .map(|c| c.code)
            .unwrap_or_else(|| "001".to_string()),
        modules_count: manifest.modules.len(),
        lessons_count,
        copied_files,
    })
}

fn import_pdf_as_course(
    archive_root: &Path,
    pdf_path: &Path,
    title_override: Option<&str>,
    udc_override: Option<&str>,
) -> Result<LocalCourseImportReport, String> {
    let stem = pdf_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "PDF Textbook".to_string());
    let title = title_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| clean_display_title(&stem));
    let course_id = unique_course_id(archive_root, &title);
    let course_dir = archive_root.join("courses").join(&course_id);
    let mod_id = "01_Sections".to_string();
    fs::create_dir_all(course_dir.join(&mod_id))
        .map_err(|e| format!("Failed creating course folder: {e}"))?;

    let pdf_name = pdf_path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "book.pdf".to_string());
    let dst_pdf = course_dir.join(&pdf_name);
    fs::copy(pdf_path, &dst_pdf)
        .map_err(|e| format!("Failed copying PDF '{}': {e}", pdf_path.display()))?;
    let mut copied_files = 1usize;

    let pages = extract_pages(&dst_pdf);
    let sample_text: String = pages
        .iter()
        .take(5)
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(1200)
        .collect();
    let classification = resolve_classification(&title, &sample_text, udc_override);

    let mut lessons: Vec<CourseLesson> = Vec::new();
    let total_pages = pages.len().max(1);
    let chunk_count = total_pages.div_ceil(PAGES_PER_PDF_SECTION);

    for ci in 0..chunk_count {
        let start = ci * PAGES_PER_PDF_SECTION;
        let end = ((ci + 1) * PAGES_PER_PDF_SECTION).min(pages.len());
        let section_text = if pages.is_empty() {
            String::new()
        } else {
            pages[start..end].join("\n\n---\n\n")
        };
        let first_heading = section_text
            .lines()
            .map(str::trim)
            .find(|ln| {
                let len = ln.chars().count();
                (4..=64).contains(&len)
                    && ln.chars().any(|c| c.is_alphabetic())
                    && !ln.chars().all(|c| c.is_ascii_digit() || c == '-')
            })
            .map(clean_display_title)
            .filter(|h| !h.is_empty());
        let p_start = start + 1;
        let p_end = end.max(p_start);
        let lesson_title = match first_heading {
            Some(h) if !crate::expedition::is_generic_container_label(&h) => {
                format!("{h} (pp. {p_start}–{p_end})")
            }
            _ => format!("Pages {p_start}–{p_end}"),
        };
        let lesson_id = format!("{:02}_pp_{}_{}", ci + 1, p_start, p_end);
        let lesson_dir = course_dir.join(&mod_id).join(&lesson_id);
        fs::create_dir_all(&lesson_dir)
            .map_err(|e| format!("Failed creating lesson folder: {e}"))?;

        let md = format!(
            "# {lesson_title}\n\nSource PDF: `{pdf_name}` (pages {p_start}–{p_end})\n\n{}",
            if section_text.trim().is_empty() {
                "_Open the attached PDF workbook to read these pages. If it is scanned, idle OCR will index it automatically._"
            } else {
                section_text.trim()
            }
        );
        fs::write(lesson_dir.join("lesson.md"), md)
            .map_err(|e| format!("Failed writing lesson.md: {e}"))?;
        let rel_pdf = format!("../../{pdf_name}");
        fs::copy(&dst_pdf, lesson_dir.join(&pdf_name)).ok();
        let asset_file = if lesson_dir.join(&pdf_name).is_file() {
            copied_files += 1;
            pdf_name.clone()
        } else {
            rel_pdf
        };
        lessons.push(CourseLesson {
            id: lesson_id,
            title: lesson_title,
            source_url: String::new(),
            status: String::new(),
            assets: vec![
                LessonAsset {
                    asset_type: "text".to_string(),
                    file: "lesson.md".to_string(),
                    html_file: None,
                    source_platform: Some("local-pdf".to_string()),
                    external_url: None,
                    status: "downloaded".to_string(),
                },
                LessonAsset {
                    asset_type: "pdf".to_string(),
                    file: asset_file,
                    html_file: None,
                    source_platform: Some("local-pdf".to_string()),
                    external_url: None,
                    status: "downloaded".to_string(),
                },
            ],
        });
    }

    let udc_code = classification.code.clone();
    let manifest = CourseManifest {
        schema_version: 1,
        id: course_id.clone(),
        title: title.clone(),
        instructor: String::new(),
        subject: classification.label.clone(),
        classification: Some(classification),
        license: "local-personal".to_string(),
        source_platform: "local-pdf".to_string(),
        source_url: String::new(),
        archived_at: crate::events::now_iso(),
        assets: vec![LessonAsset {
            asset_type: "pdf".to_string(),
            file: pdf_name,
            html_file: None,
            source_platform: Some("local-pdf".to_string()),
            external_url: None,
            status: "downloaded".to_string(),
        }],
        concepts: Vec::new(),
        requires_plugins: Vec::new(),
        modules: vec![CourseModule {
            id: mod_id,
            title: "Sections".to_string(),
            lessons,
        }],
    };

    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing course.json: {e}"))?;
    fs::write(course_dir.join("course.json"), json)
        .map_err(|e| format!("Failed writing course.json: {e}"))?;

    Ok(LocalCourseImportReport {
        course_id,
        title,
        udc_code,
        modules_count: 1,
        lessons_count: manifest.modules[0].lessons.len(),
        copied_files,
    })
}

fn collect_module_files(dir: &Path) -> BTreeMap<String, Vec<PathBuf>> {
    let mut groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return groups;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let fname = entry.file_name().to_string_lossy().to_string();
        if !p.is_file() || is_hidden_or_appledouble(&fname) {
            continue;
        }
        let lower = fname.to_ascii_lowercase();
        let is_quiz = lower.ends_with(".quiz.json");
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !is_quiz && asset_kind_for_ext(&ext).is_none() {
            continue;
        }
        let stem = if is_quiz {
            fname[..fname.len() - ".quiz.json".len()].to_string()
        } else {
            p.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| fname.clone())
        };
        groups.entry(stem).or_default().push(p);
    }
    groups
}

fn import_folder_as_course(
    archive_root: &Path,
    source_dir: &Path,
    title_override: Option<&str>,
    udc_override: Option<&str>,
) -> Result<LocalCourseImportReport, String> {
    if source_dir.join("course.json").is_file() {
        return import_existing_course_dir(archive_root, source_dir, title_override, udc_override);
    }

    let dir_name = source_dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Local Course".to_string());
    let title = title_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| clean_display_title(&dir_name));

    let mut raw_modules: Vec<(String, PathBuf)> = Vec::new();
    let root_files = collect_module_files(source_dir);
    if !root_files.is_empty() {
        raw_modules.push(("Main Lessons".to_string(), source_dir.to_path_buf()));
    }
    if let Ok(entries) = fs::read_dir(source_dir) {
        let mut subdirs: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if p.is_dir() && !is_hidden_or_appledouble(&name) {
                    Some((name, p))
                } else {
                    None
                }
            })
            .collect();
        subdirs.sort_by_key(|a| a.0.to_lowercase());
        for (name, p) in subdirs {
            if !collect_module_files(&p).is_empty() {
                raw_modules.push((clean_display_title(&name), p));
            }
        }
    }
    if raw_modules.is_empty() {
        return Err(
            "No supported videos, audio files, PDFs, Markdown notes, or quizzes were found in this folder."
                .to_string(),
        );
    }

    let course_id = unique_course_id(archive_root, &title);
    let course_dir = archive_root.join("courses").join(&course_id);
    fs::create_dir_all(&course_dir)
        .map_err(|e| format!("Failed creating course folder: {e}"))?;

    let mut modules: Vec<CourseModule> = Vec::new();
    let mut copied_files = 0usize;
    let mut sample_parts: Vec<String> = Vec::new();

    for (mi, (mod_title, mod_path)) in raw_modules.into_iter().enumerate() {
        let mod_slug = slugify(&mod_title);
        let mod_id = format!(
            "{:02}_{}",
            mi + 1,
            if mod_slug.is_empty() { "module" } else { &mod_slug }
        );
        let grouped = collect_module_files(&mod_path);
        let mut lessons: Vec<CourseLesson> = Vec::new();

        for (li, (stem, files)) in grouped.into_iter().enumerate() {
            let lesson_title = clean_display_title(&stem);
            if sample_parts.len() < 12 {
                sample_parts.push(lesson_title.clone());
            }
            let l_slug = slugify(&stem);
            let lesson_id = format!(
                "{:02}_{}",
                li + 1,
                if l_slug.is_empty() { "lesson" } else { &l_slug }
            );
            let ldir = course_dir.join(&mod_id).join(&lesson_id);
            fs::create_dir_all(&ldir)
                .map_err(|e| format!("Failed creating lesson directory: {e}"))?;

            let mut assets: Vec<LessonAsset> = Vec::new();
            let mut md_body: Option<String> = None;
            let mut transcript_lines: Vec<String> = Vec::new();

            for src_file in files {
                let fname = src_file
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let lower = fname.to_ascii_lowercase();
                if lower.ends_with(".quiz.json") {
                    let dst = ldir.join(&fname);
                    fs::copy(&src_file, &dst)
                        .map_err(|e| format!("Failed copying {fname}: {e}"))?;
                    copied_files += 1;
                    assets.push(LessonAsset {
                        asset_type: "quiz".to_string(),
                        file: fname,
                        html_file: None,
                        source_platform: Some("local-folder".to_string()),
                        external_url: None,
                        status: "downloaded".to_string(),
                    });
                    continue;
                }
                let ext = src_file
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                match asset_kind_for_ext(&ext) {
                    Some("markdown") => {
                        if let Ok(raw) = fs::read_to_string(&src_file) {
                            if sample_parts.len() < 18 {
                                sample_parts.push(raw.chars().take(240).collect());
                            }
                            md_body = Some(raw);
                        }
                    }
                    Some("captions") => {
                        if let Ok(raw) = fs::read_to_string(&src_file) {
                            let vtt_text = if ext == "srt" {
                                convert_srt_to_webvtt(&raw)
                            } else {
                                raw
                            };
                            let vtt_name = if ext == "srt" {
                                format!("{stem}.vtt")
                            } else {
                                fname.clone()
                            };
                            fs::write(ldir.join(&vtt_name), &vtt_text)
                                .map_err(|e| format!("Failed writing captions {vtt_name}: {e}"))?;
                            copied_files += 1;
                            for cue in parse_vtt_cues(&vtt_text) {
                                if !cue.text.trim().is_empty() {
                                    transcript_lines.push(cue.text.trim().to_string());
                                }
                            }
                            assets.push(LessonAsset {
                                asset_type: "captions".to_string(),
                                file: vtt_name,
                                html_file: None,
                                source_platform: Some("local-folder".to_string()),
                                external_url: None,
                                status: "downloaded".to_string(),
                            });
                        }
                    }
                    Some(kind) => {
                        let dst = ldir.join(&fname);
                        fs::copy(&src_file, &dst)
                            .map_err(|e| format!("Failed copying {fname}: {e}"))?;
                        copied_files += 1;
                        assets.push(LessonAsset {
                            asset_type: kind.to_string(),
                            file: fname,
                            html_file: None,
                            source_platform: Some("local-folder".to_string()),
                            external_url: None,
                            status: "downloaded".to_string(),
                        });
                    }
                    None => {}
                }
            }

            let mut final_md = md_body.unwrap_or_else(|| format!("# {lesson_title}\n"));
            if !transcript_lines.is_empty() && !final_md.contains("## Video Transcript") {
                final_md.push_str("\n\n## Video Transcript\n\n");
                final_md.push_str(&transcript_lines.join(" "));
                final_md.push('\n');
            }
            fs::write(ldir.join("lesson.md"), final_md)
                .map_err(|e| format!("Failed writing lesson.md: {e}"))?;
            assets.insert(
                0,
                LessonAsset {
                    asset_type: "text".to_string(),
                    file: "lesson.md".to_string(),
                    html_file: None,
                    source_platform: Some("local-folder".to_string()),
                    external_url: None,
                    status: "downloaded".to_string(),
                },
            );

            lessons.push(CourseLesson {
                id: lesson_id,
                title: lesson_title,
                source_url: String::new(),
                status: String::new(),
                assets,
            });
        }

        if !lessons.is_empty() {
            modules.push(CourseModule {
                id: mod_id,
                title: mod_title,
                lessons,
            });
        }
    }

    let classification = resolve_classification(&title, &sample_parts.join(" "), udc_override);
    let udc_code = classification.code.clone();
    let lessons_count: usize = modules.iter().map(|m| m.lessons.len()).sum();
    let modules_count = modules.len();

    let manifest = CourseManifest {
        schema_version: 1,
        id: course_id.clone(),
        title: title.clone(),
        instructor: String::new(),
        subject: classification.label.clone(),
        classification: Some(classification),
        license: "local-personal".to_string(),
        source_platform: "local-folder".to_string(),
        source_url: String::new(),
        archived_at: crate::events::now_iso(),
        assets: Vec::new(),
        concepts: Vec::new(),
        requires_plugins: Vec::new(),
        modules,
    };
    let json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("Failed serializing course.json: {e}"))?;
    fs::write(course_dir.join("course.json"), json)
        .map_err(|e| format!("Failed writing course.json: {e}"))?;

    Ok(LocalCourseImportReport {
        course_id,
        title,
        udc_code,
        modules_count,
        lessons_count,
        copied_files,
    })
}

/// Import any local course folder (videos/audio/PDFs/Markdown/quizzes/captions or existing
/// `course.json` package) or any standalone `.pdf` textbook into `<archive_root>/courses/`.
pub fn import_local_course_source(
    archive_root: &Path,
    source_path: &Path,
    title_override: Option<&str>,
    udc_override: Option<&str>,
) -> Result<LocalCourseImportReport, String> {
    if !source_path.exists() {
        return Err(format!("Selected path does not exist: {}", source_path.display()));
    }
    fs::create_dir_all(archive_root.join("courses"))
        .map_err(|e| format!("Failed creating courses directory: {e}"))?;
    if source_path.is_dir() {
        import_folder_as_course(archive_root, source_path, title_override, udc_override)
    } else if source_path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    {
        import_pdf_as_course(archive_root, source_path, title_override, udc_override)
    } else {
        Err("Choose a lecture folder or a .pdf textbook/workbook to import as a course.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_local_lecture_folder_with_srt_and_materializes_on_map() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_local_import_test_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let src = dir.join("src_physics_course");
        let archive = dir.join("archive");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(src.join("01_Mechanics")).unwrap();
        fs::create_dir_all(&archive).unwrap();

        fs::write(src.join("01_Mechanics").join("01_Newton_Laws.mp4"), b"fake mp4").unwrap();
        fs::write(
            src.join("01_Mechanics").join("01_Newton_Laws.srt"),
            "1\n00:00:01,000 --> 00:00:04,000\nNewton's second law relates force, mass, and acceleration.\n",
        )
        .unwrap();
        fs::write(
            src.join("01_Mechanics").join("02_Energy_Conservation.md"),
            "# Energy Conservation\nKinetic and potential energy transform in closed systems.\n",
        )
        .unwrap();

        let report = import_local_course_source(
            &archive,
            &src,
            Some("Physics Mechanics Intro"),
            None,
        )
        .unwrap();
        assert_eq!(report.modules_count, 1);
        assert_eq!(report.lessons_count, 2);
        assert!(report.udc_code.starts_with('5'), "expected Physics UDC wing 5, got {}", report.udc_code);

        let manifest_raw = fs::read_to_string(
            archive.join("courses").join(&report.course_id).join("course.json"),
        )
        .unwrap();
        let manifest: CourseManifest = serde_json::from_str(&manifest_raw).unwrap();
        let m0 = &manifest.modules[0];
        let l0 = &m0.lessons[0];
        let l1_md = fs::read_to_string(
            archive
                .join("courses")
                .join(&report.course_id)
                .join(&m0.id)
                .join(&l0.id)
                .join("lesson.md"),
        )
        .unwrap();
        assert!(l1_md.contains("## Video Transcript"));
        assert!(l1_md.contains("acceleration"));

        let snap = crate::expedition::build_concept_cartography_map(&archive, &archive, &archive, None);
        assert!(!snap.nodes.is_empty());
        assert!(snap.nodes.iter().any(|n| n.udc_code.starts_with('5')));

        let _ = fs::remove_dir_all(&dir);
    }
}
