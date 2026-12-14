//! `plugins.rs` — On-Demand Modular Tool Plugin Registry & Companion Add-ons (`SPEC.md` Section 9).
//!
//! Zero external toolsets (Blender, Godot, FreeCAD, Krita, VSCodium) are installed
//! by default. Plugins live strictly on demand inside `<archiveRoot>/plugins/<plugin-id>/`
//! (or bundled inside `<course>/plugins/<plugin-id>/` and promoted once to root `plugins/`),
//! so courses can share dependencies and learners can use installed tools standalone.

use crate::events::now_iso;
use crate::spec::scan_courses;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Optional dependency reference declared inside `course.json -> requiresPlugins`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDependencyRef {
    pub id: String,
    #[serde(default)]
    pub min_version: String,
    #[serde(default)]
    pub optional: bool,
}

/// Manifest (`plugin.json`) describing an on-demand open-source tool plugin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolPluginManifest {
    #[serde(default = "default_plugin_schema")]
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub tool_app: String,
    #[serde(default)]
    pub udc_code: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub modes: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default = "default_true")]
    pub standalone_capable: bool,
    #[serde(default)]
    pub companion_addon_file: String,
}

fn default_plugin_schema() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPluginRecord {
    pub manifest: ToolPluginManifest,
    pub install_dir: String,
    #[serde(default)]
    pub installed_at: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub used_by_courses: Vec<String>,
    #[serde(default)]
    pub companion_addon_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalogItem {
    pub manifest: ToolPluginManifest,
    pub installed: bool,
    #[serde(default)]
    pub available_from_courses: Vec<String>,
    #[serde(default)]
    pub used_by_courses: Vec<String>,
    #[serde(default)]
    pub install_dir: String,
    #[serde(default)]
    pub companion_addon_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginMissingDependency {
    pub course_id: String,
    pub course_title: String,
    pub plugin_id: String,
    pub optional: bool,
    #[serde(default)]
    pub bundled_in_course: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginRegistrySnapshot {
    pub plugins_root: String,
    pub installed: Vec<InstalledPluginRecord>,
    pub catalog: Vec<PluginCatalogItem>,
    pub missing_dependencies: Vec<PluginMissingDependency>,
}

/// Strictly validate a plugin identifier (reverse-DNS `[a-z0-9._-]`, blocking traversal).
pub fn sanitize_plugin_id(raw: &str) -> Result<String, String> {
    let clean = raw.trim().to_ascii_lowercase();
    if clean.is_empty()
        || clean.contains("..")
        || clean.contains('/')
        || clean.contains('\\')
        || !clean
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_' || c == '-')
    {
        return Err(format!("Invalid plugin ID: '{}'", raw));
    }
    Ok(clean)
}

/// Built-in lightweight metadata catalog of modular open-source toolkits.
/// Zero tool files are written to disk until the user installs a plugin or course!
pub fn builtin_tool_catalog() -> Vec<ToolPluginManifest> {
    vec![
        ToolPluginManifest {
            schema_version: 1,
            id: "org.anamnesis.tool.blender".to_string(),
            name: "Blender Spatial Workbench & Bridge".to_string(),
            version: "1.0.0".to_string(),
            tool_app: "Blender 4.x".to_string(),
            udc_code: "004.92".to_string(),
            license: "GPL-3.0-or-later / CC-BY-SA-4.0".to_string(),
            description: "In-world extrude/bevel/material workbench in Loci plus the optional Blender N-panel add-on to export .glb models and log practice streaks.".to_string(),
            modes: vec!["spatial-workbench".to_string(), "companion-bridge".to_string()],
            capabilities: vec![
                "extrude".to_string(),
                "bevel".to_string(),
                "glb-export".to_string(),
                "streak-telemetry".to_string(),
            ],
            standalone_capable: true,
            companion_addon_file: "anamnesis_blender_bridge.py".to_string(),
        },
        ToolPluginManifest {
            schema_version: 1,
            id: "org.anamnesis.tool.godot".to_string(),
            name: "Godot Scene & Physics Sandbox".to_string(),
            version: "1.0.0".to_string(),
            tool_app: "Godot 4.8+".to_string(),
            udc_code: "004.43".to_string(),
            license: "MIT".to_string(),
            description: "Interactive in-world node transform, collider, shader & GDScript lab toolkit for native Godot courses and standalone prototyping.".to_string(),
            modes: vec!["spatial-workbench".to_string(), "companion-bridge".to_string()],
            capabilities: vec!["node-gizmos".to_string(), "physics-lab".to_string(), "gdscript".to_string()],
            standalone_capable: true,
            companion_addon_file: String::new(),
        },
        ToolPluginManifest {
            schema_version: 1,
            id: "org.anamnesis.tool.freecad".to_string(),
            name: "FreeCAD Parametric CAD Bridge".to_string(),
            version: "1.0.0".to_string(),
            tool_app: "FreeCAD 1.0+".to_string(),
            udc_code: "621".to_string(),
            license: "LGPL-2.1-or-later".to_string(),
            description: "Connects external FreeCAD Sketcher & PartDesign exercises to Anamnesis concepts, FSRS decks, and real-world engineering courses.".to_string(),
            modes: vec!["companion-bridge".to_string()],
            capabilities: vec!["sketcher".to_string(), "partdesign".to_string(), "step-export".to_string()],
            standalone_capable: true,
            companion_addon_file: String::new(),
        },
        ToolPluginManifest {
            schema_version: 1,
            id: "org.anamnesis.tool.krita".to_string(),
            name: "Krita Painterly Texture Studio Bridge".to_string(),
            version: "1.0.0".to_string(),
            tool_app: "Krita 5.x".to_string(),
            udc_code: "75".to_string(),
            license: "GPL-3.0-or-later".to_string(),
            description: "Companion bridge for hand-painted anime/environment textures, color palettes, and brush practice logs.".to_string(),
            modes: vec!["companion-bridge".to_string()],
            capabilities: vec!["brush-telemetry".to_string(), "palette-sync".to_string()],
            standalone_capable: true,
            companion_addon_file: String::new(),
        },
        ToolPluginManifest {
            schema_version: 1,
            id: "org.anamnesis.tool.vscodium".to_string(),
            name: "VSCodium / Open Code Workspace Bridge".to_string(),
            version: "1.0.0".to_string(),
            tool_app: "VSCodium".to_string(),
            udc_code: "004.4".to_string(),
            license: "MIT".to_string(),
            description: "Logs hands-on coding exercises, project builds, and test completions from an open-source editor directly into your learning streak.".to_string(),
            modes: vec!["companion-bridge".to_string()],
            capabilities: vec!["code-telemetry".to_string(), "test-runner".to_string()],
            standalone_capable: true,
            companion_addon_file: String::new(),
        },
    ]
}

const BLENDER_BRIDGE_ADDON_PY: &str = r#"bl_info = {
    "name": "Anamnesis Loci Bridge",
    "author": "Anamnesis Community",
    "version": (1, 0, 0),
    "blender": (4, 0, 0),
    "location": "View3D > Sidebar (N) > Anamnesis",
    "description": "Export selected .glb models for Loci and log hands-on Blender practice to your Anamnesis streak.",
    "category": "Import-Export",
}

import json
import os
import urllib.request
import bpy


def _post_telemetry(plugin_id, action, object_name, target_path="", course_id="blender-studio"):
    payload = json.dumps({
        "pluginId": plugin_id,
        "action": action,
        "objectName": object_name,
        "targetPath": target_path,
        "courseId": course_id,
        "concepts": ["3d:blender:modeling", "3d:blender:glb-export"],
        "durationSec": 60,
    }).encode("utf-8")
    req = urllib.request.Request(
        "http://127.0.0.1:47291/api/v1/plugins/telemetry",
        data=payload,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=3) as resp:
        return json.loads(resp.read().decode("utf-8"))


class ANAMNESIS_OT_export_glb(bpy.types.Operator):
    bl_idname = "anamnesis.export_glb"
    bl_label = "Export .glb & Log Practice"
    bl_description = "Export selection to glTF 2.0 Binary (.glb) and send practice telemetry to Anamnesis Desktop"

    def execute(self, context):
        obj = context.active_object
        name = obj.name if obj else "scene"
        out_dir = bpy.path.abspath("//") or os.path.expanduser("~/Downloads/Anamnesis")
        out_path = os.path.join(out_dir, f"{name}.glb")
        bpy.ops.export_scene.gltf(
            filepath=out_path,
            export_format="GLB",
            use_selection=bool(context.selected_objects),
            export_yup=True,
            export_apply=True,
        )
        try:
            _post_telemetry("org.anamnesis.tool.blender", "export-glb", name, out_path)
            self.report({"INFO"}, f"Exported {name}.glb & logged to Anamnesis!")
        except Exception as exc:
            self.report({"WARNING"}, f"Exported {out_path} (Desktop offline: {exc})")
        return {"FINISHED"}


class ANAMNESIS_PT_panel(bpy.types.Panel):
    bl_label = "Anamnesis Loci"
    bl_idname = "ANAMNESIS_PT_panel"
    bl_space_type = "VIEW_3D"
    bl_region_type = "UI"
    bl_category = "Anamnesis"

    def draw(self, context):
        layout = self.layout
        layout.label(text="Zero-Bloat Companion Bridge")
        layout.operator("anamnesis.export_glb", icon="EXPORT")


def register():
    bpy.utils.register_class(ANAMNESIS_OT_export_glb)
    bpy.utils.register_class(ANAMNESIS_PT_panel)


def unregister():
    bpy.utils.unregister_class(ANAMNESIS_PT_panel)
    bpy.utils.unregister_class(ANAMNESIS_OT_export_glb)
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstallMeta {
    #[serde(default)]
    installed_at: String,
    #[serde(default)]
    source: String,
}

fn read_plugin_manifest(dir: &Path) -> Option<ToolPluginManifest> {
    let raw = fs::read_to_string(dir.join("plugin.json")).ok()?;
    serde_json::from_str::<ToolPluginManifest>(&raw).ok()
}

/// List all plugins currently installed inside `<archiveRoot>/plugins/`.
/// Returns an empty vector on fresh installs (zero default bloat!).
pub fn list_installed_plugins(archive_root: &Path) -> Vec<InstalledPluginRecord> {
    let plugins_dir = archive_root.join("plugins");
    let entries = match fs::read_dir(&plugins_dir) {
        Ok(rd) => rd,
        Err(_) => return Vec::new(),
    };

    let mut out = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(manifest) = read_plugin_manifest(&path) else {
            continue;
        };
        let meta = fs::read_to_string(path.join(".install.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<InstallMeta>(&s).ok());
        let addon_path = if !manifest.companion_addon_file.is_empty()
            && path.join(&manifest.companion_addon_file).exists()
        {
            path.join(&manifest.companion_addon_file)
                .to_string_lossy()
                .to_string()
        } else {
            String::new()
        };

        out.push(InstalledPluginRecord {
            manifest,
            install_dir: path.to_string_lossy().to_string(),
            installed_at: meta.as_ref().map(|m| m.installed_at.clone()).unwrap_or_default(),
            source: meta
                .as_ref()
                .map(|m| m.source.clone())
                .unwrap_or_else(|| "disk".to_string()),
            used_by_courses: Vec::new(),
            companion_addon_path: addon_path,
        });
    }
    out.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    out
}

/// Build the full on-demand plugin snapshot combining installed plugins, course-bundled plugins,
/// course `requiresPlugins` dependencies, and the lightweight open-source tool catalog.
pub fn load_plugin_registry_snapshot(archive_root: &Path) -> PluginRegistrySnapshot {
    let mut installed = list_installed_plugins(archive_root);
    let installed_ids: BTreeSet<String> = installed.iter().map(|r| r.manifest.id.clone()).collect();

    let mut used_by: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut bundled_in: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut course_manifests_by_id: BTreeMap<String, ToolPluginManifest> = BTreeMap::new();
    let mut missing_dependencies: Vec<PluginMissingDependency> = Vec::new();

    if let Ok(courses) = scan_courses(archive_root) {
        let courses_root = archive_root.join("courses");
        for course in courses {
            // Check course-bundled plugins in `<course>/plugins/<id>/plugin.json`
            let bundled_dir = courses_root.join(&course.id).join("plugins");
            let mut bundled_ids_for_course = BTreeSet::new();
            if let Ok(entries) = fs::read_dir(&bundled_dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let p = entry.path();
                    if p.is_dir() {
                        if let Some(m) = read_plugin_manifest(&p) {
                            bundled_ids_for_course.insert(m.id.clone());
                            bundled_in
                                .entry(m.id.clone())
                                .or_default()
                                .push(course.id.clone());
                            course_manifests_by_id.entry(m.id.clone()).or_insert(m);
                        }
                    }
                }
            }

            // Evaluate `requiresPlugins` dependencies declared in `course.json`
            for dep in &course.requires_plugins {
                let Ok(clean_id) = sanitize_plugin_id(&dep.id) else {
                    continue;
                };
                used_by.entry(clean_id.clone()).or_default().push(course.id.clone());
                if !installed_ids.contains(&clean_id) {
                    missing_dependencies.push(PluginMissingDependency {
                        course_id: course.id.clone(),
                        course_title: course.title.clone(),
                        plugin_id: clean_id.clone(),
                        optional: dep.optional,
                        bundled_in_course: bundled_ids_for_course.contains(&clean_id),
                    });
                }
            }
        }
    }

    for rec in &mut installed {
        if let Some(courses) = used_by.get(&rec.manifest.id) {
            rec.used_by_courses = courses.clone();
        }
    }

    // Merge catalog entries + installed + course-discovered manifests
    let mut catalog_map: BTreeMap<String, ToolPluginManifest> = BTreeMap::new();
    for m in builtin_tool_catalog() {
        catalog_map.insert(m.id.clone(), m);
    }
    for (id, m) in course_manifests_by_id {
        catalog_map.entry(id).or_insert(m);
    }
    for rec in &installed {
        catalog_map.insert(rec.manifest.id.clone(), rec.manifest.clone());
    }

    let catalog: Vec<PluginCatalogItem> = catalog_map
        .into_values()
        .map(|m| {
            let inst = installed.iter().find(|r| r.manifest.id == m.id);
            PluginCatalogItem {
                used_by_courses: used_by.get(&m.id).cloned().unwrap_or_default(),
                available_from_courses: bundled_in.get(&m.id).cloned().unwrap_or_default(),
                installed: inst.is_some(),
                install_dir: inst.map(|r| r.install_dir.clone()).unwrap_or_default(),
                companion_addon_path: inst.map(|r| r.companion_addon_path.clone()).unwrap_or_default(),
                manifest: m,
            }
        })
        .collect();

    PluginRegistrySnapshot {
        plugins_root: archive_root.join("plugins").to_string_lossy().to_string(),
        installed,
        catalog,
        missing_dependencies,
    }
}

/// Install an on-demand plugin from the open-source catalog into `<archiveRoot>/plugins/<id>/`.
pub fn install_catalog_plugin(
    archive_root: &Path,
    plugin_id: &str,
) -> Result<InstalledPluginRecord, String> {
    let clean_id = sanitize_plugin_id(plugin_id)?;
    let manifest = builtin_tool_catalog()
        .into_iter()
        .find(|m| m.id == clean_id)
        .ok_or_else(|| format!("Unknown catalog plugin '{}'", clean_id))?;

    let target_dir = archive_root.join("plugins").join(&clean_id);
    fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Failed to create {}: {}", target_dir.display(), e))?;

    let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(target_dir.join("plugin.json"), manifest_json)
        .map_err(|e| format!("Failed to write plugin.json: {}", e))?;

    let mut addon_path = String::new();
    if clean_id == "org.anamnesis.tool.blender" && !manifest.companion_addon_file.is_empty() {
        let file_path = target_dir.join(&manifest.companion_addon_file);
        fs::write(&file_path, BLENDER_BRIDGE_ADDON_PY)
            .map_err(|e| format!("Failed to write Blender bridge add-on: {}", e))?;
        addon_path = file_path.to_string_lossy().to_string();
    }

    let meta = InstallMeta {
        installed_at: now_iso(),
        source: "catalog".to_string(),
    };
    let meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    let _ = fs::write(target_dir.join(".install.json"), meta_json);

    Ok(InstalledPluginRecord {
        manifest,
        install_dir: target_dir.to_string_lossy().to_string(),
        installed_at: meta.installed_at,
        source: "catalog".to_string(),
        used_by_courses: Vec::new(),
        companion_addon_path: addon_path,
    })
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Failed to create {}: {}", dst.display(), e))?;
    let entries = fs::read_dir(src).map_err(|e| format!("Failed to read {}: {}", src.display(), e))?;
    for entry in entries.filter_map(|e| e.ok()) {
        let p = entry.path();
        let name = entry.file_name();
        let target = dst.join(name);
        if p.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else if p.is_file() {
            fs::copy(&p, &target)
                .map_err(|e| format!("Failed to copy {} -> {}: {}", p.display(), target.display(), e))?;
        }
    }
    Ok(())
}

/// Promote a plugin bundled inside `<archiveRoot>/courses/<courseId>/plugins/<pluginId>/`
/// into the shared `<archiveRoot>/plugins/<pluginId>/` folder for cross-course & standalone use.
pub fn install_plugin_from_course(
    archive_root: &Path,
    course_id: &str,
    plugin_id: &str,
) -> Result<InstalledPluginRecord, String> {
    let clean_id = sanitize_plugin_id(plugin_id)?;
    let clean_course = sanitize_plugin_id(course_id)?;
    let src_dir = archive_root
        .join("courses")
        .join(&clean_course)
        .join("plugins")
        .join(&clean_id);
    if !src_dir.join("plugin.json").exists() {
        return Err(format!(
            "Course '{}' does not bundle plugin '{}'",
            clean_course, clean_id
        ));
    }

    let dst_dir = archive_root.join("plugins").join(&clean_id);
    copy_dir_recursive(&src_dir, &dst_dir)?;

    let manifest = read_plugin_manifest(&dst_dir)
        .ok_or_else(|| format!("Invalid plugin.json inside '{}'", dst_dir.display()))?;
    let meta = InstallMeta {
        installed_at: now_iso(),
        source: format!("course:{}", clean_course),
    };
    let meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    let _ = fs::write(dst_dir.join(".install.json"), meta_json);

    let addon_path = if !manifest.companion_addon_file.is_empty()
        && dst_dir.join(&manifest.companion_addon_file).exists()
    {
        dst_dir
            .join(&manifest.companion_addon_file)
            .to_string_lossy()
            .to_string()
    } else {
        String::new()
    };

    Ok(InstalledPluginRecord {
        manifest,
        install_dir: dst_dir.to_string_lossy().to_string(),
        installed_at: meta.installed_at,
        source: meta.source,
        used_by_courses: vec![clean_course],
        companion_addon_path: addon_path,
    })
}

/// Remove an installed plugin from `<archiveRoot>/plugins/<pluginId>/`.
pub fn uninstall_plugin(archive_root: &Path, plugin_id: &str) -> Result<(), String> {
    let clean_id = sanitize_plugin_id(plugin_id)?;
    let target_dir: PathBuf = archive_root.join("plugins").join(&clean_id);
    if target_dir.exists() {
        fs::remove_dir_all(&target_dir)
            .map_err(|e| format!("Failed to remove plugin '{}': {}", clean_id, e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_archive_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "anamnesis_plugins_{}_{}_{}",
            tag,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(p.join("courses")).unwrap();
        p
    }

    #[test]
    fn fresh_archive_has_zero_installed_plugins_by_default() {
        let root = temp_archive_dir("fresh");
        let snap = load_plugin_registry_snapshot(&root);
        assert_eq!(snap.installed.len(), 0);
        assert!(snap.catalog.iter().any(|c| c.manifest.id == "org.anamnesis.tool.blender"));
        assert!(snap.catalog.iter().all(|c| !c.installed));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_and_uninstall_blender_catalog_plugin() {
        let root = temp_archive_dir("blender");
        let rec = install_catalog_plugin(&root, "org.anamnesis.tool.blender").unwrap();
        assert_eq!(rec.manifest.id, "org.anamnesis.tool.blender");
        assert!(Path::new(&rec.companion_addon_path).exists());

        let snap = load_plugin_registry_snapshot(&root);
        assert_eq!(snap.installed.len(), 1);
        assert!(snap
            .catalog
            .iter()
            .find(|c| c.manifest.id == "org.anamnesis.tool.blender")
            .unwrap()
            .installed);

        uninstall_plugin(&root, "org.anamnesis.tool.blender").unwrap();
        assert_eq!(list_installed_plugins(&root).len(), 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn course_bundled_plugin_promotes_and_shares_across_courses() {
        let root = temp_archive_dir("promote");

        // Course 1 bundles a custom tool plugin and declares requiresPlugins
        let c1_dir = root.join("courses").join("blender-essentials");
        let c1_plug = c1_dir.join("plugins").join("org.anamnesis.tool.blender");
        fs::create_dir_all(&c1_plug).unwrap();
        fs::write(
            c1_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"blender-essentials","title":"Blender Essentials","requiresPlugins":[{"id":"org.anamnesis.tool.blender","minVersion":"1.0.0"}],"modules":[]}"#,
        )
        .unwrap();
        fs::write(
            c1_plug.join("plugin.json"),
            r#"{"schemaVersion":1,"id":"org.anamnesis.tool.blender","name":"Blender Spatial Workbench","version":"1.0.0","toolApp":"Blender 4.x","udcCode":"004.92","license":"GPL-3.0","modes":["spatial-workbench","companion-bridge"],"standaloneCapable":true,"companionAddonFile":"anamnesis_blender_bridge.py"}"#,
        )
        .unwrap();
        fs::write(c1_plug.join("anamnesis_blender_bridge.py"), "# blender addon\n").unwrap();

        // Course 2 depends on the exact same plugin WITHOUT bundling it
        let c2_dir = root.join("courses").join("architectural-lanterns");
        fs::create_dir_all(&c2_dir).unwrap();
        fs::write(
            c2_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"architectural-lanterns","title":"Architectural Lanterns","requiresPlugins":[{"id":"org.anamnesis.tool.blender","minVersion":"1.0.0"}],"modules":[]}"#,
        )
        .unwrap();

        let before = load_plugin_registry_snapshot(&root);
        assert_eq!(before.installed.len(), 0);
        assert_eq!(before.missing_dependencies.len(), 2);

        install_plugin_from_course(&root, "blender-essentials", "org.anamnesis.tool.blender")
            .unwrap();

        let after = load_plugin_registry_snapshot(&root);
        assert_eq!(after.installed.len(), 1);
        assert_eq!(after.missing_dependencies.len(), 0);
        assert_eq!(after.installed[0].used_by_courses.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_path_traversal_plugin_ids() {
        assert!(sanitize_plugin_id("../evil").is_err());
        assert!(sanitize_plugin_id("org/anamnesis/bad").is_err());
        assert!(sanitize_plugin_id("").is_err());
        assert_eq!(
            sanitize_plugin_id("Org.Anamnesis.Tool.Blender").unwrap(),
            "org.anamnesis.tool.blender"
        );
    }
}
