# Consumables Fields — What References Already Know

## 1. DYMO LabelManager tapes (labelle port)

| Field | Example value | Source | Verbatim quote |
|-------|--------------|--------|----------------|
| width_mm | 6, 9, 12, 19 | crates/label/src/dymo.rs:22 | `if ![19, 12, 9, 6].contains(&width_mm)` |
| dots (height_px) | 32, 48, 64, 96 | crates/engine/src/ports/labelle/dymo_labeler.rs:99-101 | `fn height_px(tape_size_mm: i64) -> i64 { Self::max_bytes_per_line(tape_size_mm) * 8 }` |
| supported_sizes | [19, 12, 9, 6] | crates/engine/src/ports/labelle/dymo_labeler.rs:245 | `pub const SUPPORTED_TAPE_SIZES_MM: [i64; 4] = [19, 12, 9, 6];` |
| colour | not found | — | Not present in reference — do NOT invent |
| tape_type | not found | — | Not present in reference — do NOT invent |

## 2. DYMO LabelWriter rolls (DYMO Connect 1.6.4.18 catalogue + PPD)

| Field | Example value | Source | Verbatim quote |
|-------|--------------|--------|----------------|
| sku | "30251" | crates/engine/src/ports/dymo_connect_lw450.rs:53 | `sku: "30251",` |
| name | "LW Address Labels 1 1/8\" x 3 1/2\"" | crates/engine/src/ports/dymo_connect_lw450.rs:54 | `name: Some("LW Address Labels 1 1/8\" x 3 1/2\""),` |
| paper | "30252 Address" | crates/engine/src/ports/dymo_connect_lw450.rs:55 | `paper: "30252 Address",` |
| page_size | "w79h252" | crates/engine/src/ports/dymo_connect_lw450.rs:56 | `page_size: "w79h252",` |
| search | "30252, 1-1/8in, 1-1/8in, 3-1/2in, 3-1/2in, 28mm, 89mm, White Address Labels, ..." | crates/engine/src/ports/dymo_connect_lw450.rs:57 | `search: "30252, 1-1/8in, 1-1/8in, 3-1/2in, 3-1/2in, 1.125in, 1.125in, 3.5in, 3.5in, 28mm, 89mm, White Address Labels, ...",` |
| label (die-cut id) | "Address" | crates/engine/src/ports/dymo_connect_lw450.rs:58 | `label: "Address",` |
| cells (twips) | [[0.0, 0.0, 1581.0, 5040.0]] | crates/engine/src/ports/dymo_connect_lw450.rs:59 | `cells: &[[0.0, 0.0, 1581.0, 5040.0]],` |
| orientation | "Landscape" | crates/engine/src/ports/dymo_connect_lw450.rs:60 | `orientation: "Landscape",` |
| colour/material | not found | — | Not present in reference — do NOT invent |

Roll count: 59 entries (crates/engine/src/ports/dymo_connect_lw450.rs:31-592)

## 3. Brother QL labels (brother_ql port)

| Field | Example value | Source | Verbatim quote |
|-------|--------------|--------|----------------|
| identifier | "62" | crates/engine/src/ports/brother_ql/labels.rs:109 | `..l("62", (62, 0), Endless, (732, 0), (696, 0), 12)` |
| tape_size (mm) | (62, 0) | crates/engine/src/ports/brother_ql/labels.rs:109 | `tape_size: (62, 0)` |
| form_factor | Endless | crates/engine/src/ports/brother_ql/labels.rs:109 | `form_factor: FormFactor::Endless` |
| dots_total | (732, 0) | crates/engine/src/ports/brother_ql/labels.rs:109 | `dots_total: (732, 0)` |
| dots_printable | (696, 0) | crates/engine/src/ports/brother_ql/labels.rs:109 | `dots_printable: (696, 0)` |
| offset_r | 12 | crates/engine/src/ports/brother_ql/labels.rs:109 | `offset_r: 12` |
| feed_margin | 35 | crates/engine/src/ports/brother_ql/labels.rs:108 | `feed_margin: 35,` |
| restricted_to_models | [] or ["QL-1050","QL-1060N",...] | crates/engine/src/ports/brother_ql/labels.rs:118 | `restricted_to_models: QL_10XX,` |
| color | BlackWhite / BlackRedWhite | crates/engine/src/ports/brother_ql/labels.rs:113 | `color: Color::BlackRedWhite,` |

Label count: 30 entries (crates/engine/src/ports/brother_ql/labels.rs:86-173)

## 4. LaserFoundry presets (laser/cutter materials)

| Field | Example value | Source | Verbatim quote |
|-------|--------------|--------|----------------|
| name | "Starter: light mark" | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `("Starter: light mark", LayerMode::Line, 3000.0, 15.0, 5.0, 1, 0.1),` |
| mode | Line / Fill / FillAndLine | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `LayerMode::Line` |
| speed_mm_min | 3000.0 | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `3000.0,` |
| max_power_pct | 15.0 | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `15.0,` |
| min_power_pct | 5.0 | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `5.0,` |
| passes | 1 | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `1,` |
| interval_mm | 0.1 | reference/laserfoundry/crates/engine/src/cmd/presets.rs:118 | `0.1)` |
| material_name | not found | — | "Generic starting points, named for what they do rather than for a material" (ref/laserfoundry/crates/engine/src/cmd/presets.rs:113-115) |
| thickness_mm | not found | — | Not present in reference — do NOT invent |
| kerf_offset_mm | 0.0 (Layer default) | reference/laserfoundry/crates/doc/src/lib.rs:285 | `pub kerf_offset: f64,` |
| tab_count | 0 (Layer default) | reference/laserfoundry/crates/doc/src/lib.rs:288 | `pub tab_count: u32,` |
| lead_in_mm | 0.0 (Layer default) | reference/laserfoundry/crates/doc/src/lib.rs:294 | `pub lead_in: f64,` |
| lead_out_mm | 0.0 (Layer default) | reference/laserfoundry/crates/doc/src/lib.rs:297 | `pub lead_out: f64,` |
| air_assist | false (Layer default) | reference/laserfoundry/crates/doc/src/lib.rs:325 | `pub air_assist: bool,` |

Layer fields (full preset schema): id, name, color, mode, speed, min_power, max_power, passes, interval, scan_angle, kerf_offset, tab_count, tab_width, lead_in, lead_out, perf_cut, perf_gap, crosshatch, overscan, ramp_length, z_offset, z_per_pass, bidirectional, dither, output, air_assist (reference/laserfoundry/crates/doc/src/lib.rs:266-326)
MAX_PRESETS = 200 (reference/laserfoundry/crates/doc/src/lib.rs:139)

## 5. Silhouette cutter media (inkscape-silhouette reference)

| Field | Example value | Source | Verbatim quote |
|-------|--------------|--------|----------------|
| media_id | 132 | reference/inkscape-silhouette/silhouette/Graphtec.py:111 | `( 132,    5,     10,   1,  "blue",   "Print Paper Light Weight"),` |
| pressure | 5 | reference/inkscape-silhouette/silhouette/Graphtec.py:111 | `5,` |
| speed | 10 | reference/inkscape-silhouette/silhouette/Graphtec.py:111 | `10,` |
| depth | 1 | reference/inkscape-silhouette/silhouette/Graphtec.py:111 | `1,` |
| cap_color | "blue" | reference/inkscape-silhouette/silhouette/Graphtec.py:111 | `"blue",` |
| name | "Print Paper Light Weight" | reference/inkscape-silhouette/silhouette/Graphtec.py:111 | `"Print Paper Light Weight"),` |
| mat_type | "cameo_12x12" | reference/inkscape-silhouette/silhouette/Graphtec.py:122 | `cameo_12x12=('1', 12, 12),` |
| mat_code | "1" | reference/inkscape-silhouette/silhouette/Graphtec.py:122 | `('1', 12, 12)` |
| mat_width_in | 12 | reference/inkscape-silhouette/silhouette/Graphtec.py:122 | `12,` |
| mat_height_in | 12 | reference/inkscape-silhouette/silhouette/Graphtec.py:122 | `12)` |

Media count: 19 entries (reference/inkscape-silhouette/silhouette/Graphtec.py:88-118)
Mat count: 7 entries (reference/inkscape-silhouette/silhouette/Graphtec.py:120-128)