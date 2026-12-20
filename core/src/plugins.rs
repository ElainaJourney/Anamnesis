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
    /// Empty means cross-platform; otherwise OS constants (e.g. `["windows"]`).
    #[serde(default)]
    pub supported_os: Vec<String>,
    #[serde(default)]
    pub hardware_requirement: String,
    #[serde(default)]
    pub fallback_plugin_id: String,
    #[serde(default)]
    pub upstream_url: String,
    /// UI category slug (`"3d-creative"`, `"engineering"`, `"architecture"`, `"sewing"`, `"music"`, `"cartography"`, `"science"`, `"code-media"`, `"indexing-voice"`).
    #[serde(default)]
    pub category: String,
    /// `"native-vr-workbench"` (target full VR implementation) or `"spatial-window-fallback"` (2D fallback only when native VR is not yet built/possible).
    #[serde(default = "default_vr_strategy")]
    pub vr_strategy: String,
    /// Open cross-app interchange formats supported by this tool (`.glb`, `.step`, `.3mf`, `.ifc`, `.dxf`, `.musicxml`, `.osm`, ...).
    #[serde(default)]
    pub handoff_formats: Vec<String>,
    /// Sibling plugin IDs this tool can 1-click hand projects off to.
    #[serde(default)]
    pub handoff_targets: Vec<String>,
    /// Highlights user-preferred flagship tool when alternatives share a workflow.
    #[serde(default)]
    pub preferred: bool,
}

fn default_plugin_schema() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

fn default_vr_strategy() -> String {
    "native-vr-workbench".to_string()
}

impl Default for ToolPluginManifest {
    fn default() -> Self {
        Self {
            schema_version: 1,
            id: String::new(),
            name: String::new(),
            version: "1.0.0".to_string(),
            tool_app: String::new(),
            udc_code: String::new(),
            license: String::new(),
            description: String::new(),
            modes: vec!["companion-bridge".to_string()],
            capabilities: Vec::new(),
            standalone_capable: true,
            companion_addon_file: String::new(),
            supported_os: Vec::new(),
            hardware_requirement: String::new(),
            fallback_plugin_id: String::new(),
            upstream_url: String::new(),
            category: "code-media".to_string(),
            vr_strategy: default_vr_strategy(),
            handoff_formats: Vec::new(),
            handoff_targets: Vec::new(),
            preferred: false,
        }
    }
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
    #[serde(default = "default_true")]
    pub compatible_with_host: bool,
    #[serde(default)]
    pub compatibility_note: String,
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
    let s = |v: &str| v.to_string();
    let vec_s = |items: &[&str]| -> Vec<String> { items.iter().map(|x| (*x).to_string()).collect() };

    vec![
        // --- 3D, Game Engines & Creative Art ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.blender"),
            name: s("Blender Spatial Workbench & Bridge"),
            tool_app: s("Blender 4.x / 5.x"),
            udc_code: s("004.92"),
            license: s("GPL-3.0-or-later / CC-BY-SA-4.0"),
            description: s("1-to-1 parity Blender workbench in Loci VR (Object/Edit/Sculpt modes) plus optional Blender N-panel add-on for .glb + .modifiers.json round-tripping and streak logs."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["extrude", "bevel", "glb-export", "modifiers-sidecar", "streak-telemetry"]),
            companion_addon_file: s("anamnesis_blender_bridge.py"),
            upstream_url: s("https://www.blender.org/"),
            category: s("3d-creative"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".glb", ".modifiers.json", ".gltf"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.godot", "org.anamnesis.tool.orcaslicer", "org.anamnesis.tool.ac9-cloth"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.godot"),
            name: s("Godot Scene & Physics Sandbox"),
            tool_app: s("Godot 4.8+"),
            udc_code: s("004.43"),
            license: s("MIT"),
            description: s("Interactive in-world node transform, collider, shader & GDScript lab toolkit for native Godot courses and Loci world creation."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["node-gizmos", "physics-lab", "gdscript"]),
            upstream_url: s("https://godotengine.org/"),
            category: s("3d-creative"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".tscn", ".gd", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.blender", "org.anamnesis.tool.vscodium"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.krita"),
            name: s("Krita Painterly Texture Studio"),
            tool_app: s("Krita 5.x"),
            udc_code: s("75"),
            license: s("GPL-3.0-or-later"),
            description: s("Hand-painted painterly/anime texture & material painting synced directly with Blender & Loci."),
            capabilities: vec_s(&["brush-telemetry", "palette-sync"]),
            upstream_url: s("https://krita.org/"),
            category: s("3d-creative"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".kra", ".png"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.blender", "org.anamnesis.tool.godot"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.tahoma2d"),
            name: s("Tahoma2D Traditional Animation"),
            tool_app: s("Tahoma2D"),
            udc_code: s("74"),
            license: s("BSD-3-Clause"),
            description: s("Frame-by-frame 2D & stop-motion animation studio feeding sprites, cutscenes & storyboards into Loci and Kdenlive."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["frame-animation", "onion-skin", "camera-stage"]),
            upstream_url: s("https://tahoma2d.org/"),
            category: s("3d-creative"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".png", ".mp4"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.kdenlive", "org.anamnesis.tool.krita"]),
            ..ToolPluginManifest::default()
        },

        // --- Engineering, Electronics & 3D Printing ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.orcaslicer"),
            name: s("OrcaSlicer 3D Print Studio"),
            tool_app: s("OrcaSlicer"),
            udc_code: s("621.7"),
            license: s("AGPL-3.0-or-later"),
            description: s("Preferred open-source 3D print slicer: 1:1 VR build-plate inspection, overhang/tolerance visualization, and direct .3mf/.step handoff from FreeCAD & Blender."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["slicing", "3mf-project", "buildplate-vr-preview", "tolerance-lab"]),
            upstream_url: s("https://github.com/OrcaSlicer/OrcaSlicer"),
            category: s("engineering"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".3mf", ".step", ".stl"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.freecad", "org.anamnesis.tool.prusaslicer"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.prusaslicer"),
            name: s("PrusaSlicer 3D Print Bridge"),
            tool_app: s("PrusaSlicer"),
            udc_code: s("621.7"),
            license: s("AGPL-3.0-or-later"),
            description: s("Open-source 3D print slicing companion for Prusa & Klipper/Marlin fabrication workflows sharing .3mf and .step files seamlessly with OrcaSlicer."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["slicing", "3mf-project", "organic-supports"]),
            upstream_url: s("https://github.com/prusa3d/PrusaSlicer"),
            category: s("engineering"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".3mf", ".step", ".stl"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.orcaslicer", "org.anamnesis.tool.freecad"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.freecad"),
            name: s("FreeCAD Parametric CAD"),
            tool_app: s("FreeCAD 1.0+"),
            udc_code: s("621"),
            license: s("LGPL-2.1-or-later"),
            description: s("Parametric Sketcher & PartDesign engineering with 3D assembly inspection in Loci and 1-click export to OrcaSlicer, PrusaSlicer, and KiCad."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["sketcher", "partdesign", "step-export", "assembly-inspect"]),
            upstream_url: s("https://www.freecad.org/"),
            category: s("engineering"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".step", ".3mf", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.orcaslicer", "org.anamnesis.tool.prusaslicer", "org.anamnesis.tool.kicad", "org.anamnesis.tool.blender"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.openscad"),
            name: s("OpenSCAD Code-Driven CAD"),
            tool_app: s("OpenSCAD"),
            udc_code: s("621"),
            license: s("GPL-2.0-or-later"),
            description: s("Scripted constructive solid geometry in VR & desktop—edit parametric formulas and inspect generated parts live for math & 3D printing."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["parametric-code", "csg-preview", "stl-3mf-export"]),
            upstream_url: s("https://openscad.org/"),
            category: s("engineering"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".scad", ".stl", ".3mf"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.orcaslicer", "org.anamnesis.tool.freecad"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.kicad"),
            name: s("KiCad Schematic & 3D PCB Studio"),
            tool_app: s("KiCad 8+"),
            udc_code: s("621.3"),
            license: s("GPL-3.0-or-later"),
            description: s("Full schematic capture & PCB layout with 1:1 3D board inspection in Loci VR and .step handoff to FreeCAD for custom enclosures."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["schematic", "pcb-3d-view", "step-export", "glb-export"]),
            upstream_url: s("https://www.kicad.org/"),
            category: s("engineering"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".kicad_pcb", ".step", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.freecad", "org.anamnesis.tool.simulide"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.simulide"),
            name: s("SimulIDE / ngspice Circuit Lab"),
            tool_app: s("SimulIDE + ngspice"),
            udc_code: s("621.3"),
            license: s("GPL-3.0-or-later"),
            description: s("Tactile VR breadboard & real-time SPICE electronics simulator for microcontrollers, sensors, and KiCad schematics."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["breadboard-vr", "spice-sim", "mcu-debug"]),
            upstream_url: s("https://simulide.com/"),
            category: s("engineering"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".sim1", ".cir"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.kicad"]),
            ..ToolPluginManifest::default()
        },

        // --- Architecture & OpenBIM ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.bonsai"),
            name: s("Bonsai OpenBIM Architecture"),
            tool_app: s("Blender + Bonsai BIM"),
            udc_code: s("72"),
            license: s("GPL-3.0-or-later"),
            description: s("OpenBIM (IFC) architecture inside Blender paired with 1:1 human-scale & wheelchair-accessibility VR walkthroughs inside Loci."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["openbim-ifc", "1to1-walkthrough", "wheelchair-clearance-check", "sun-study"]),
            upstream_url: s("https://bonsaibim.org/"),
            category: s("architecture"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".ifc", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.blender", "org.anamnesis.tool.sweethome3d", "org.anamnesis.tool.librecad"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.sweethome3d"),
            name: s("Sweet Home 3D Interior & Neighborhood Planner"),
            tool_app: s("Sweet Home 3D"),
            udc_code: s("72"),
            license: s("GPL-2.0-or-later"),
            description: s("Approachable floorplan & interior furnishing designer with 1:1 VR room visits—also great for designing Loci Neighborhood homes."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["floorplan-3d", "interior-walkthrough", "loci-home-export"]),
            upstream_url: s("https://www.sweethome3d.com/"),
            category: s("architecture"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".obj", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.bonsai", "org.anamnesis.tool.blender"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.librecad"),
            name: s("LibreCAD 2D Architectural Drafting"),
            tool_app: s("LibreCAD"),
            udc_code: s("72"),
            license: s("GPL-2.0-only"),
            description: s("Clean 2D CAD floorplans, elevations & DXF blueprints feeding directly into Bonsai BIM or FreeCAD (floating desktop view in VR)."),
            capabilities: vec_s(&["2d-drafting", "dxf-blueprints"]),
            upstream_url: s("https://librecad.org/"),
            category: s("architecture"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".dxf", ".svg"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.bonsai", "org.anamnesis.tool.freecad"]),
            ..ToolPluginManifest::default()
        },

        // --- Sewing & Garment Pattern Drafting ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.ac9-cloth"),
            name: s("AC9 Cloth Sim — 2D Pattern & 3D Garment Draping"),
            tool_app: s("Blender 5.2+ + AC9 Cloth Sim"),
            udc_code: s("687.016"),
            license: s("GPL-3.0-or-later"),
            description: s("Open-source 2D sewing pattern drafting & NVIDIA Newton (VBD) 3D garment draping in Blender with fit heatmaps, fabric presets, DXF import & VRM avatar wearables."),
            capabilities: vec_s(&["2d-pattern-drafting", "3d-cloth-draping", "fit-heatmap", "dxf-import", "glb-avatar-garment"]),
            supported_os: vec_s(&["windows"]),
            hardware_requirement: s("Windows + NVIDIA CUDA GPU"),
            fallback_plugin_id: s("org.anamnesis.tool.seamly2d"),
            upstream_url: s("https://github.com/openfashion-labs/ac9_cloth_sim"),
            category: s("sewing"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".dxf", ".glb", ".fabric.json"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.seamly2d", "org.anamnesis.tool.blender"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.seamly2d"),
            name: s("Seamly2D + Blender Sewing Pattern Studio"),
            tool_app: s("Seamly2D + Blender Cloth"),
            udc_code: s("687.016"),
            license: s("GPL-3.0-or-later"),
            description: s("Cross-platform parametric 2D sewing pattern drafting (macOS, Linux, Windows) exporting .dxf/.svg patterns for IRL sewing and Blender Sewing Springs draping."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["parametric-patterns", "dxf-export", "svg-export", "blender-sewing-springs", "glb-avatar-garment"]),
            upstream_url: s("https://seamly.io/"),
            category: s("sewing"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".dxf", ".svg", ".glb", ".fabric.json"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.ac9-cloth", "org.anamnesis.tool.blender", "org.anamnesis.tool.inkscape"]),
            ..ToolPluginManifest::default()
        },

        // --- Music & Ear Training (fee[dB]ack flagship) ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.feedback"),
            name: s("fee[dB]ack — Interactive Music & Instrument Studio"),
            tool_app: s("fee[dB]ack"),
            udc_code: s("78"),
            license: s("GPL-3.0-or-later"),
            description: s("Open-source interactive guitar, bass, drums & keys trainer with native VR 3D note highways, MIDI/audio-interface detection, Virtuoso skill ladders & chart authoring."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["3d-note-highway-vr", "midi-audio-detect", "virtuoso-practice", "musicxml-charts"]),
            upstream_url: s("https://github.com/got-feedBack"),
            category: s("music"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".musicxml", ".mid", ".gp"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.musescore", "org.anamnesis.tool.ardour"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.musescore"),
            name: s("MuseScore Studio Notation & Theory"),
            tool_app: s("MuseScore 4+"),
            udc_code: s("78"),
            license: s("GPL-3.0"),
            description: s("Open sheet music composition, counterpoint & theory workbench exporting MusicXML/MIDI straight into fee[dB]ack highways and spatial VR scores."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["notation", "musicxml", "midi-export"]),
            upstream_url: s("https://musescore.org/"),
            category: s("music"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".musicxml", ".mid", ".mscz"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.feedback", "org.anamnesis.tool.ardour"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.ardour"),
            name: s("Ardour / LMMS Recording & Mixing"),
            tool_app: s("Ardour / LMMS"),
            udc_code: s("78"),
            license: s("GPL-2.0-or-later"),
            description: s("Full multi-track audio recording, mixing & synthesis (desktop window fallback in VR with unified project folder)."),
            capabilities: vec_s(&["multitrack-daw", "midi-synth", "audio-export"]),
            upstream_url: s("https://ardour.org/"),
            category: s("music"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".wav", ".flac", ".mid"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.feedback", "org.anamnesis.tool.musescore", "org.anamnesis.tool.kdenlive"]),
            ..ToolPluginManifest::default()
        },

        // --- Cartography & OpenStreetMap (OSM-first) ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.openstreetmap"),
            name: s("OpenStreetMap + JOSM Field Cartography"),
            tool_app: s("OpenStreetMap + JOSM"),
            udc_code: s("91"),
            license: s("GPL-2.0-or-later / ODbL"),
            description: s("Primary open cartography studio: contribute real OpenStreetMap surveys, explore 3D terrain elevation inside Loci VR, and hand off GeoJSON layers to QGIS & Blender."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["osm-mapping", "gpx-survey", "geojson", "3d-terrain-table-vr"]),
            upstream_url: s("https://www.openstreetmap.org/"),
            category: s("cartography"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".osm", ".geojson", ".gpx", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.qgis", "org.anamnesis.tool.blender"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.qgis"),
            name: s("QGIS Geospatial Analysis Studio"),
            tool_app: s("QGIS"),
            udc_code: s("91"),
            license: s("GPL-2.0-or-later"),
            description: s("Professional GIS & ecological/watershed mapping over OpenStreetMap data, exporting terrain meshes & maps into Loci and Blender."),
            capabilities: vec_s(&["gis-layers", "osm-basemaps", "elevation-dem"]),
            upstream_url: s("https://qgis.org/"),
            category: s("cartography"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".geojson", ".gpkg", ".osm", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.openstreetmap", "org.anamnesis.tool.blender"]),
            ..ToolPluginManifest::default()
        },

        // --- Sciences, Math, Astronomy & Open Anatomy ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.zanatomy"),
            name: s("Z-Anatomy Open 3D Human Atlas"),
            tool_app: s("Z-Anatomy (Blender / GLB)"),
            udc_code: s("611"),
            license: s("CC-BY-SA-4.0"),
            description: s("100% open-source 3D human anatomy atlas rendered natively in Loci VR with interactive organ/muscle layer peeling and spatial FSRS flashcards."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["3d-anatomy-vr", "layer-isolation", "spatial-flashcards"]),
            upstream_url: s("https://www.z-anatomy.com/"),
            category: s("science"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.blender"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.avogadro"),
            name: s("Avogadro 2 Molecular Lab"),
            tool_app: s("Avogadro 2"),
            udc_code: s("54"),
            license: s("BSD-3-Clause"),
            description: s("Grab, bond, and inspect 3D molecules and crystal lattices at room scale in VR or desktop with live geometry optimization."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["molecule-builder-vr", "pdb-mol", "glb-export"]),
            upstream_url: s("https://two.avogadro.cc/"),
            category: s("science"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".mol", ".pdb", ".glb"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.blender"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.stellarium"),
            name: s("Stellarium Sky & Planetarium"),
            tool_app: s("Stellarium"),
            udc_code: s("52"),
            license: s("GPL-2.0-or-later"),
            description: s("Interactive celestial sky & constellation navigation woven right into Loci's cosmic dome."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["sky-dome-vr", "ephemeris", "constellation-quiz"]),
            upstream_url: s("https://stellarium.org/"),
            category: s("science"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".json"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.manim"),
            name: s("Manim & Math Visualization Lab"),
            tool_app: s("Manim Community"),
            udc_code: s("51"),
            license: s("MIT"),
            description: s("Walk around 3D parametric surfaces, vectors, calculus proofs & geometry animations directly in VR."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["3d-math-surfaces-vr", "vector-fields", "symbolic-checks"]),
            upstream_url: s("https://www.manim.community/"),
            category: s("science"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".py", ".glb", ".mp4"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.kdenlive", "org.anamnesis.tool.blender"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.jupyter"),
            name: s("JupyterLite / Marimo Notebooks"),
            tool_app: s("JupyterLite / Marimo"),
            udc_code: s("004.8"),
            license: s("Apache-2.0"),
            description: s("Interactive Python/data-science notebooks paired with live lesson checks (floating desk panel in VR)."),
            capabilities: vec_s(&["notebooks", "python-wasm", "data-viz"]),
            upstream_url: s("https://marimo.io/"),
            category: s("science"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".ipynb", ".py", ".csv"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.vscodium", "org.anamnesis.tool.manim"]),
            ..ToolPluginManifest::default()
        },

        // --- Code, Vector, UI, Video, Typography & Languages ---
        ToolPluginManifest {
            id: s("org.anamnesis.tool.vscodium"),
            name: s("VSCodium / Open Code Studio"),
            tool_app: s("VSCodium"),
            udc_code: s("004.4"),
            license: s("MIT"),
            description: s("Telemetric open-source IDE logging test passes, Rust/Python/GDScript builds & exercises directly into your unified streak (desktop window fallback in VR)."),
            capabilities: vec_s(&["code-telemetry", "test-runner", "git-workflow"]),
            upstream_url: s("https://vscodium.com/"),
            category: s("code-media"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".rs", ".py", ".gd", ".svelte"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.godot", "org.anamnesis.tool.jupyter"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.inkscape"),
            name: s("Inkscape Vector & SVG Studio"),
            tool_app: s("Inkscape"),
            udc_code: s("74"),
            license: s("GPL-2.0-or-later"),
            description: s("Open vector illustration, laser-cutting DXF/SVG layouts, and pattern artwork flowing seamlessly into Seamly2D, FreeCAD & Blender."),
            capabilities: vec_s(&["svg-vectors", "laser-dxf", "bezier-paths"]),
            upstream_url: s("https://inkscape.org/"),
            category: s("code-media"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".svg", ".dxf", ".pdf"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.seamly2d", "org.anamnesis.tool.freecad", "org.anamnesis.tool.blender"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.penpot"),
            name: s("Penpot Open UI/UX Design"),
            tool_app: s("Penpot"),
            udc_code: s("74"),
            license: s("MPL-2.0"),
            description: s("Open-source Figma-class UI design & CSS design-token studio exporting directly to VSCodium & Godot interfaces."),
            capabilities: vec_s(&["ui-components", "svg-export", "design-tokens"]),
            upstream_url: s("https://penpot.app/"),
            category: s("code-media"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".svg", ".json"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.vscodium", "org.anamnesis.tool.godot"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.kdenlive"),
            name: s("Kdenlive Open Video Editor"),
            tool_app: s("Kdenlive"),
            udc_code: s("77"),
            license: s("GPL-3.0-or-later"),
            description: s("Non-linear video editing for Blender renders, Tahoma2D animation, and Ardour mixes."),
            capabilities: vec_s(&["video-timeline", "color-grade", "subtitles"]),
            upstream_url: s("https://kdenlive.org/"),
            category: s("code-media"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".kdenlive", ".mp4", ".vtt"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.blender", "org.anamnesis.tool.ardour"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.fontforge"),
            name: s("FontForge Open Typography"),
            tool_app: s("FontForge"),
            udc_code: s("74"),
            license: s("GPL-3.0-or-later"),
            description: s("Design open fonts for Loci signage, books, and graphic design courses."),
            capabilities: vec_s(&["glyph-editor", "otf-ttf-export"]),
            upstream_url: s("https://fontforge.org/"),
            category: s("code-media"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".ufo", ".ttf", ".otf"]),
            handoff_targets: vec_s(&["org.anamnesis.tool.inkscape", "org.anamnesis.tool.godot"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.tool.praat"),
            name: s("Praat Phonetics & Pronunciation Lab"),
            tool_app: s("Praat"),
            udc_code: s("81"),
            license: s("GPL-3.0-or-later"),
            description: s("Acoustic pitch & vowel-formant analysis helping language learners visualize pronunciation curves for German & world languages."),
            modes: vec_s(&["spatial-workbench", "companion-bridge"]),
            capabilities: vec_s(&["pitch-contour", "vowel-formants", "pronunciation-feedback"]),
            upstream_url: s("https://www.fon.hum.uva.nl/praat/"),
            category: s("code-media"),
            vr_strategy: s("spatial-window-fallback"),
            handoff_formats: vec_s(&[".wav", ".TextGrid"]),
            ..ToolPluginManifest::default()
        },
        // --- Indexing & Voice (Strictly On-Demand Runtimes) ---
        ToolPluginManifest {
            id: s("org.anamnesis.runtime.onnx"),
            name: s("ONNX Local Indexing, OCR & Voice Runtime"),
            tool_app: s("ONNX Runtime + Piper / RapidOCR / Whisper"),
            udc_code: s("004.8"),
            license: s("MIT / Apache-2.0"),
            description: s("One lightweight on-demand local runtime for multilingual embeddings, quiet PDF & video slide/whiteboard OCR, background .vtt transcripts, Silero VAD, Piper TTS read-aloud & consented character voices, and phoneme pronunciation scoring."),
            modes: vec_s(&["companion-bridge"]),
            capabilities: vec_s(&[
                "multilingual-embeddings",
                "background-pdf-video-ocr",
                "stt-vtt-transcripts",
                "piper-tts-read-aloud",
                "pronunciation-phonemes",
                "silero-vad",
            ]),
            upstream_url: s("https://onnxruntime.ai/"),
            category: s("indexing-voice"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".onnx", ".vtt", ".opus"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.runtime.llm"),
            name: s("Local Practice & Dialogue Sidecar"),
            tool_app: s("llama.cpp (llama-server) / Local Endpoint"),
            udc_code: s("004.8"),
            license: s("MIT"),
            description: s("Optional, disabled-by-default local sidecar (or pointer to your existing Ollama / homelab /v1/chat/completions endpoint) for quest dialogue bridging, lore-bounded open practice, diagnostic feedback, and Tier 3 library suggestions."),
            modes: vec_s(&["companion-bridge"]),
            capabilities: vec_s(&[
                "quest-dialogue-bridge",
                "open-practice",
                "diagnostic-feedback",
                "tier3-structure-suggestions",
            ]),
            upstream_url: s("https://github.com/ggml-org/llama.cpp"),
            category: s("indexing-voice"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".gguf", ".json"]),
            ..ToolPluginManifest::default()
        },
        ToolPluginManifest {
            id: s("org.anamnesis.network.freenet"),
            name: s("Freenet Community Backbone"),
            tool_app: s("freenet-core"),
            udc_code: s("004.7"),
            license: s("MIT / Apache-2.0"),
            description: s("Managed local Freenet node for decentralized feeds, Language & Bridge Packs, Loci World Packs, session rendezvous, and the Dynamic Smart Seed Bank. Falls back gracefully to a local contract mirror & direct P2P when offline."),
            modes: vec_s(&["companion-bridge"]),
            capabilities: vec_s(&[
                "freenet-node",
                "pack-sync",
                "feed-contracts",
                "session-rendezvous",
                "smart-seed-bank",
            ]),
            upstream_url: s("https://freenet.org/"),
            category: s("indexing-voice"),
            vr_strategy: s("native-vr-workbench"),
            handoff_formats: vec_s(&[".json", ".wasm"]),
            preferred: true,
            ..ToolPluginManifest::default()
        },
    ]
}

/// Evaluate whether a plugin's upstream solver runs natively on `host_os` (`std::env::consts::OS`)
/// and generate a plain-English compatibility/fallback message when hardware differs.
pub fn evaluate_host_compatibility(manifest: &ToolPluginManifest, host_os: &str) -> (bool, String) {
    let os_clean = host_os.trim().to_ascii_lowercase();
    if manifest.supported_os.is_empty()
        || manifest
            .supported_os
            .iter()
            .any(|s| s.eq_ignore_ascii_case(&os_clean))
    {
        let note = if manifest.hardware_requirement.trim().is_empty() {
            String::new()
        } else {
            format!("Requires {}.", manifest.hardware_requirement.trim())
        };
        return (true, note);
    }

    let req = if manifest.hardware_requirement.trim().is_empty() {
        manifest.supported_os.join(", ")
    } else {
        manifest.hardware_requirement.trim().to_string()
    };
    let note = if manifest.fallback_plugin_id.trim().is_empty() {
        format!(
            "Currently requires {} (host OS is '{}').",
            req, host_os
        )
    } else {
        format!(
            "Currently requires {} (your OS: {}). Use the cross-platform {} fallback to work with the exact same open .dxf/.glb pattern bundles.",
            req,
            host_os,
            manifest.fallback_plugin_id.trim()
        )
    };
    (false, note)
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
            let (compatible_with_host, compatibility_note) =
                evaluate_host_compatibility(&m, std::env::consts::OS);
            PluginCatalogItem {
                used_by_courses: used_by.get(&m.id).cloned().unwrap_or_default(),
                available_from_courses: bundled_in.get(&m.id).cloned().unwrap_or_default(),
                installed: inst.is_some(),
                install_dir: inst.map(|r| r.install_dir.clone()).unwrap_or_default(),
                companion_addon_path: inst.map(|r| r.companion_addon_path.clone()).unwrap_or_default(),
                compatible_with_host,
                compatibility_note,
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

    #[test]
    fn ac9_cloth_reports_host_compatibility_and_seamly2d_fallback() {
        let catalog = builtin_tool_catalog();
        let ac9 = catalog
            .iter()
            .find(|m| m.id == "org.anamnesis.tool.ac9-cloth")
            .unwrap();
        let seamly = catalog
            .iter()
            .find(|m| m.id == "org.anamnesis.tool.seamly2d")
            .unwrap();

        let (ok_mac, note_mac) = evaluate_host_compatibility(ac9, "macos");
        assert!(!ok_mac);
        assert!(note_mac.contains("org.anamnesis.tool.seamly2d"));

        let (ok_win, note_win) = evaluate_host_compatibility(ac9, "windows");
        assert!(ok_win);
        assert!(note_win.contains("CUDA"));

        let (ok_seamly_mac, _) = evaluate_host_compatibility(seamly, "macos");
        assert!(ok_seamly_mac);
    }

    #[test]
    fn expanded_open_ecosystem_catalog_includes_preferred_tools_and_handoffs() {
        let root = temp_archive_dir("ecosystem");
        let snap = load_plugin_registry_snapshot(&root);
        assert_eq!(snap.installed.len(), 0);

        for required_id in [
            "org.anamnesis.tool.feedback",
            "org.anamnesis.tool.openstreetmap",
            "org.anamnesis.tool.orcaslicer",
            "org.anamnesis.tool.prusaslicer",
            "org.anamnesis.tool.bonsai",
            "org.anamnesis.tool.kicad",
            "org.anamnesis.tool.zanatomy",
        ] {
            assert!(
                snap.catalog.iter().any(|c| c.manifest.id == required_id),
                "Missing expected plugin {}",
                required_id
            );
        }

        for preferred_vr_id in [
            "org.anamnesis.tool.feedback",
            "org.anamnesis.tool.openstreetmap",
            "org.anamnesis.tool.orcaslicer",
        ] {
            let item = snap
                .catalog
                .iter()
                .find(|c| c.manifest.id == preferred_vr_id)
                .unwrap();
            assert!(item.manifest.preferred);
            assert_eq!(item.manifest.vr_strategy, "native-vr-workbench");
        }

        let _ = fs::remove_dir_all(&root);
    }
}
