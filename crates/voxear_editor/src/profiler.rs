//! The Profiler panel, the Profiling workspace's own, after Unity's: the
//! last few hundred frames as a chart of their CPU and GPU milliseconds,
//! and one frame broken down. Its **Hierarchy** is the frame's samples (see
//! `voxear_core::profiling`) as a tree: the editor's stages, the game's tick
//! in the engine's steps, each system, and each behaviour's callbacks by
//! class and method ("Hello.Spinner.Update()"), with what scripts sample
//! themselves (`Voxear.Profiler`). Each row has its share of the frame with
//! and without what is in it, how many times it ran, and its milliseconds,
//! the slowest first. Beside it are the GPU's passes, timed on the GPU, and
//! what the frame drew and culled and what is loaded.
//!
//! The **Timeline** shows the same frame as it ran: each run of each sample
//! as a bar from when it started to when it ended, under what it ran in,
//! with the one under the pointer named above. Scripts' samples have the
//! managed memory they allocated (GC Alloc), as Unity's do.
//!
//! Samples are taken only while the panel shows and Record is on, or while a
//! tool reads frames through the editor's link (`profiler.frames`), which
//! keeps them sampled a few seconds after each read. A click on
//! the chart picks a frame to break down, and dragging along it goes through
//! the frames; Live goes back to the newest. The Timeline scrolls when its
//! lanes are more than fit.
//! Render's time includes waiting for the GPU and the display ("Wait for
//! GPU", "Wait for Display"), so with vsync on it fills the frame; the CPU
//! figure and line leave those waits out, to show the work alone.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    time::Instant,
};

use voxear_core::profiling::{self, Samples, Span};
use voxear_engine::Game;
use voxear_render::{RenderStats, Renderer};
use voxear_ui::{Color, NodeId, Shape, Style, TreeItems, Ui};

/// How many frames the chart keeps.
const FRAMES: usize = 300;
/// The chart's top is never under this many milliseconds, so a quiet frame
/// rate does not fill it with noise.
const LEAST_SCALE: f32 = 20.0;
/// How often the live breakdown changes, in seconds, so its numbers can be
/// read.
const DETAIL_INTERVAL: f32 = 0.25;
/// The milliseconds of 60 and 30 frames a second, drawn across the chart.
const GUIDES: [(f32, &str); 2] = [(1000.0 / 60.0, "60 fps"), (1000.0 / 30.0, "30 fps")];
/// The Hierarchy's columns after the sample's name, as its header names them.
const COLUMNS: [&str; 6] = ["Total", "Self", "Calls", "GC Alloc", "Time ms", "Self ms"];
/// A timeline row's height, and the least width a bar has a name in.
const LANE: f32 = 18.0;
const NAMED: f32 = 56.0;
/// Bar colours: the engine's own work, scripts, rendering, and waiting.
const ENGINE: u32 = 0x4f63d2;
const SCRIPT: u32 = 0x8a5cf0;
const RENDER: u32 = 0x2f9a68;
const WAIT: u32 = 0x3b3e46;
/// Samples that are the renderer's, and those that are waiting on the GPU or display.
const RENDERING: [&str; 5] = ["Render", "Extract", "Record Passes", "Submit", "UI"];
const WAITING: [&str; 2] = voxear_engine::profile_frames::WAITS;
/// How long frames go on being sampled after a tool last read them.
const WATCHED: std::time::Duration = std::time::Duration::from_secs(3);
/// Samples opened by themselves the first time they show, as Unity opens the
/// player loop, so scripts' callbacks show at once.
const OPENED: [&str; 7] = ["Game", "Editor", "Render", "FixedUpdate", "Update", "LateUpdate", "Lifecycle"];
const ROW: f32 = 22.0;
const CPU: u32 = 0x7988ff;
const GPU: u32 = 0x4cb782;
const GUIDE: u32 = 0x2e3036;
const MARKER: u32 = 0xc8ccd1;

/// A frame as the Profiler took it.
#[derive(Clone, Debug)]
pub struct Sample {
    /// Counts up from the editor opening, so a picked frame stays picked as
    /// newer ones come.
    pub frame: u64,
    /// Milliseconds since the frame before, as the window saw it.
    pub frame_ms: f32,
    /// What ran on the main thread, as a tree of samples.
    pub cpu: Samples,
    /// Milliseconds per render pass, from the latest frame the GPU finished.
    pub gpu: Vec<(String, f32)>,
    /// That frame's milliseconds on the GPU, from its first pass's start to
    /// its last's end: less than its passes added up, which overlap.
    pub gpu_frame_ms: f32,
    pub stats: RenderStats,
    /// What [`cpu_ms`](Self::cpu_ms) and [`gpu_ms`](Self::gpu_ms) say,
    /// worked out once, as the chart reads every frame kept each frame.
    worked_ms: f32,
    passes_ms: f32,
}

impl Sample {
    pub fn new(
        frame: u64,
        frame_ms: f32,
        cpu: Samples,
        gpu: Vec<(String, f32)>,
        gpu_frame_ms: f32,
        stats: RenderStats,
    ) -> Self {
        let waits = WAITING.map(profiling::Marker::new);
        let waited: f32 = (0..cpu.nodes.len())
            .filter(|&node| waits.contains(&cpu.nodes[node].marker))
            .map(|node| cpu.total_ms(node))
            .sum();
        let worked_ms = (cpu.total_ms(Samples::FRAME) - waited).max(0.0);
        let passes_ms = gpu.iter().map(|(_, ms)| ms).sum();
        Self { frame, frame_ms, cpu, gpu, gpu_frame_ms, stats, worked_ms, passes_ms }
    }

    /// Milliseconds the main thread worked: the frame's samples, less its
    /// waits for the GPU and the display, which fill the frame with vsync on.
    pub fn cpu_ms(&self) -> f32 {
        self.worked_ms
    }

    /// Milliseconds of the GPU's passes, added up.
    pub fn gpu_ms(&self) -> f32 {
        self.passes_ms
    }
}

pub struct Profiler {
    record: NodeId,
    /// Hierarchy or Timeline.
    view: NodeId,
    hierarchy: NodeId,
    timeline: NodeId,
    /// The Timeline's lanes, in a view that scrolls them.
    timeline_scroller: NodeId,
    timeline_canvas: NodeId,
    timeline_hovered: NodeId,
    /// Names on the timeline's bars, kept and reused.
    timeline_names: Vec<NodeId>,
    /// The run under the pointer, as its index in the frame's spans.
    hovered_span: Option<usize>,
    /// How wide the timeline was drawn, to draw it again when that changes,
    /// as when it first shows.
    timeline_width: f32,
    /// The part of the frame the timeline shows, as fractions of it: where
    /// its left edge is, and how much of the frame fits across. The wheel
    /// zooms it, a drag moves along it, and a double click shows it whole.
    timeline_view: TimelineView,
    /// Where the pointer was last frame while a drag moves the timeline.
    timeline_drag: Option<f32>,
    clear: NodeId,
    live: NodeId,
    summary: NodeId,
    chart: NodeId,
    guides: Vec<NodeId>,
    picked_label: NodeId,
    tree: NodeId,
    calls: Rc<RefCell<CallTree>>,
    /// The GPU's passes and the frame's counts, beside the Hierarchy, in
    /// the view that scrolls them, and their rows, kept and filled again.
    side: [NodeId; 2],
    side_view: NodeId,
    pass_rows: Vec<SideRow>,
    count_rows: Vec<SideRow>,
    /// The particle debugger: a row for each simulated Particle System, its
    /// particles alive against its room in the pool; and what the renderer
    /// last said of them.
    particle_rows: Vec<SideRow>,
    particles: Vec<voxear_render::ParticleSystemReport>,
    /// Where each guide's label was put last, to move it only when that changes.
    guide_tops: Vec<f32>,
    samples: VecDeque<Sample>,
    recording: bool,
    /// Whether samples were being taken this frame, so it is kept.
    sampling: bool,
    /// Until when a tool reading frames keeps them sampled.
    watched_until: Option<Instant>,
    frames: u64,
    /// The frame broken down, when not the newest.
    picked: Option<u64>,
    /// The frame the breakdown shows, and when it was last built.
    shown: Option<(u64, Instant)>,
    /// Rows already opened by themselves once, so one closed stays closed.
    opened: HashSet<u64>,
}

impl Profiler {
    pub fn new(ui: &mut Ui, root: NodeId) -> Self {
        let bar = ui.panel(root, Style::row());
        ui.add_class(bar, "console-toolbar");
        let button = |ui: &mut Ui, text: &str| {
            let button = ui.button(bar, text);
            ui.add_class(button, "console-button");
            button
        };
        let (record, clear, live) = (button(ui, "Record"), button(ui, "Clear"), button(ui, "Live"));
        ui.set_checked(record, true);
        ui.set_visible(live, false);
        let view = ui.segmented(bar);
        ui.add_class(view, "profiler-view");
        ui.add_segment(view, "Hierarchy", None);
        ui.add_segment(view, "Timeline", None);
        ui.set_segment(view, 0);
        let summary = ui.add_label(bar, "");
        ui.add_class(summary, "profiler-summary");
        divider(ui, root);

        let chart = ui.panel(root, Style::default());
        ui.add_class(chart, "profiler-chart");
        let guides = GUIDES
            .iter()
            .map(|(_, label)| {
                let guide = ui.add_label(chart, label);
                ui.add_class(guide, "profiler-guide");
                guide
            })
            .collect();
        let legend = ui.panel(root, Style::row());
        ui.add_class(legend, "profiler-legend");
        for (name, class) in [("CPU", "cpu"), ("GPU", "gpu")] {
            let swatch = ui.panel(legend, Style::default());
            ui.add_class(swatch, "profiler-swatch");
            ui.add_class(swatch, class);
            ui.add_label(legend, name);
        }
        let picked_label = ui.add_label(legend, "");
        ui.add_class(picked_label, "profiler-picked");
        divider(ui, root);

        let lower = ui.panel(root, Style::row());
        ui.add_class(lower, "fill");
        ui.add_class(lower, "profiler-lower");
        let hierarchy = ui.panel(lower, Style::default());
        ui.add_class(hierarchy, "profiler-hierarchy");
        let header = ui.panel(hierarchy, Style::row());
        ui.add_class(header, "profiler-header");
        let title = ui.add_label(header, "Hierarchy");
        ui.add_class(title, "profiler-cell-name");
        for column in COLUMNS {
            let cell = ui.add_label(header, column);
            ui.add_class(cell, "profiler-cell");
        }
        let calls: Rc<RefCell<CallTree>> = Rc::default();
        let tree = ui.tree_view(hierarchy, ROW, CallItems(calls.clone()));
        ui.add_class(tree, "fill");
        ui.add_class(tree, "profiler-tree");
        let timeline = ui.panel(lower, Style::default());
        ui.add_class(timeline, "profiler-hierarchy");
        ui.add_class(timeline, "profiler-timeline");
        let timeline_hovered = ui.add_label(timeline, HOVER_HINT);
        ui.add_class(timeline_hovered, "profiler-hovered");
        let timeline_scroller = ui.panel(timeline, Style::column().scroll());
        ui.add_class(timeline_scroller, "fill");
        let timeline_canvas = ui.panel(timeline_scroller, Style::default());
        ui.add_class(timeline_canvas, "profiler-canvas");
        ui.take_wheel(timeline_canvas, true);
        ui.set_visible(timeline, false);
        let side_view = ui.panel(lower, Style::default());
        ui.add_class(side_view, "profiler-side");
        let side = ["GPU", "Frame"].map(|title| {
            let column = ui.panel(side_view, Style::default());
            ui.add_class(column, "profiler-column");
            let heading = ui.add_label(column, title);
            ui.add_class(heading, "profiler-heading");
            column
        });
        Self {
            record,
            view,
            hierarchy,
            timeline,
            timeline_scroller,
            timeline_canvas,
            timeline_hovered,
            timeline_names: Vec::new(),
            hovered_span: None,
            timeline_width: 0.0,
            timeline_view: TimelineView::WHOLE,
            timeline_drag: None,
            clear,
            live,
            summary,
            chart,
            guides,
            picked_label,
            tree,
            calls,
            side,
            side_view,
            pass_rows: Vec::new(),
            count_rows: Vec::new(),
            particle_rows: Vec::new(),
            particles: Vec::new(),
            guide_tops: vec![f32::NAN; GUIDES.len()],
            samples: VecDeque::with_capacity(FRAMES),
            recording: true,
            sampling: false,
            watched_until: None,
            frames: 0,
            picked: None,
            shown: None,
            opened: HashSet::new(),
        }
    }

    /// Takes a frame: what was sampled on the main thread, and what the
    /// renderer says of the GPU's latest. Frames taken while samples were not
    /// are let go.
    pub fn record(&mut self, cpu: Samples, frame_ms: f32, renderer: &Renderer) {
        self.frames += 1;
        if !self.sampling {
            return;
        }
        if self.samples.len() == FRAMES {
            self.samples.pop_front();
        }
        self.particles.clear();
        self.particles.extend_from_slice(renderer.particle_report());
        let gpu = renderer.timings().to_vec();
        let (gpu_frame_ms, stats) = (renderer.gpu_frame_ms(), renderer.stats());
        self.samples.push_back(Sample::new(self.frames, frame_ms, cpu, gpu, gpu_frame_ms, stats));
    }

    pub fn samples(&self) -> &VecDeque<Sample> {
        &self.samples
    }

    /// The frames from `after` on, the latest `limit` of them, for a tool,
    /// as `profiler.frames` answers; frames go on being sampled a while,
    /// even with the panel hidden.
    pub fn read_frames(&mut self, after: Option<u64>, limit: usize) -> serde_json::Value {
        use voxear_engine::profile_frames::{frame_json, read_frames};
        self.watched_until = Some(Instant::now() + WATCHED);
        // Only the frames asked for are written out: the rest kept would take the editor's frame for nothing.
        let wanted: Vec<&Sample> =
            self.samples.iter().filter(|s| after.is_none_or(|after| s.frame >= after)).collect();
        let skip = wanted.len().saturating_sub(limit.max(1));
        let frames = wanted[skip..].iter().map(|s| {
            let mut frame = frame_json(s.frame, s.frame_ms, &s.cpu, &s.gpu);
            frame["gpu_frame_ms"] = serde_json::json!(s.gpu_frame_ms);
            let blocks = s.stats.blocks;
            frame["blocks"] = serde_json::json!({
                "draws": blocks.draws,
                "triangles": blocks.triangles + blocks.water_triangles,
                "shadow_draws": blocks.shadow_draws,
                "late_triangles": blocks.late_triangles,
                "hidden_draws": blocks.hidden_draws,
                "hidden_triangles": blocks.hidden_triangles,
            });
            frame["mesh_pool"] = serde_json::to_value(s.stats.mesh_pool).unwrap_or_default();
            frame["posed"] = serde_json::to_value(s.stats.posed).unwrap_or_default();
            frame["plants"] = serde_json::to_value(s.stats.plants).unwrap_or_default();
            frame
        });
        read_frames(frames, after, limit, self.frames + 1)
    }

    /// How much of the frame the Timeline shows across, from 1 for all of it
    /// down as it is zoomed in.
    pub fn timeline_zoom(&self) -> f32 {
        self.timeline_view.span
    }

    /// The frame broken down: the one picked, or the newest.
    pub fn shown_sample(&self) -> Option<&Sample> {
        match self.picked {
            Some(frame) => self.samples.iter().find(|s| s.frame == frame),
            None => self.samples.back(),
        }
    }

    /// The panel's buttons and chart, and, while `shown`, its drawing.
    /// Samples are taken only while it shows and records.
    pub fn update(&mut self, ui: &mut Ui, shown: bool, game: &Game) {
        if ui.clicked(self.record) {
            self.recording = !self.recording;
            ui.set_checked(self.record, self.recording);
        }
        let watched = self.watched_until.is_some_and(|until| Instant::now() < until);
        self.sampling = (shown && self.recording) || watched;
        profiling::set_enabled(self.sampling);
        let picked = self.picked;
        if ui.clicked(self.clear) {
            self.samples.clear();
            self.picked = None;
        }
        if ui.clicked(self.live) {
            self.picked = None;
        }
        // Held down on the chart, the frame under the pointer, so dragging goes through them.
        if ui.is_pressed(self.chart) || ui.clicked(self.chart) {
            self.picked = self.frame_at(ui).or(self.picked);
        }
        if self.picked.is_some() && self.shown_sample().is_none() {
            self.picked = None;
        }
        if self.picked != picked {
            self.shown = None;
        }
        ui.set_visible(self.live, self.picked.is_some());
        if !shown {
            return;
        }
        let timeline = ui.segment(self.view) == 1;
        if timeline != ui.is_visible(self.timeline) {
            ui.set_visible(self.hierarchy, !timeline);
            ui.set_visible(self.timeline, timeline);
            self.shown = None;
        }
        self.draw_chart(ui);
        if ui.is_visible(self.timeline) {
            self.move_timeline(ui);
            self.hover_timeline(ui);
        }
        let Some(sample) = self.shown_sample() else { return };
        let frame = sample.frame;
        let due = self.shown.is_none_or(|(at, built)| {
            at != frame && (self.picked.is_some() || built.elapsed().as_secs_f32() >= DETAIL_INTERVAL)
        });
        if due {
            self.shown = Some((frame, Instant::now()));
            self.show_details(ui, game);
        }
    }

    /// The frame under the pointer on the chart, or the oldest kept when
    /// the pointer is left of it.
    fn frame_at(&self, ui: &Ui) -> Option<u64> {
        let (px, _) = ui.pointer_position()?;
        let [x, _, width, _] = ui.rect(self.chart);
        let step = width / (FRAMES - 1) as f32;
        let from_right = ((x + width - px) / step).round().max(0.0) as usize;
        let index = self.samples.len().saturating_sub(1 + from_right);
        self.samples.get(index).map(|s| s.frame)
    }

    /// The newest frame at the right, the oldest kept at the left, each a
    /// point on a CPU line and a GPU line, under lines at 60 and 30 frames
    /// a second when they fit.
    fn draw_chart(&mut self, ui: &mut Ui) {
        let [_, _, width, height] = ui.rect(self.chart);
        let slowest = self.samples.iter().map(|s| s.cpu_ms().max(s.gpu_ms())).fold(0.0, f32::max);
        let scale = (slowest * 1.15).max(LEAST_SCALE);
        let y = |ms: f32| height - (ms / scale).min(1.0) * (height - 4.0);
        let step = width / (FRAMES - 1) as f32;
        let x = |i: usize| width - (self.samples.len() - 1 - i) as f32 * step;
        let mut shapes = Vec::new();
        for ((&(ms, _), &label), shown_top) in GUIDES.iter().zip(&self.guides).zip(&mut self.guide_tops) {
            let fits = ms < scale;
            ui.set_visible(label, fits);
            if fits {
                let at = y(ms);
                shapes.push(Shape::Line { from: [0.0, at], to: [width, at], width: 1.0, color: Color::hex(GUIDE) });
                // Moved only when it moves, as a style set again lays the panel out again.
                let top = (at - 14.0).max(0.0);
                if *shown_top != top {
                    *shown_top = top;
                    ui.set_inline_style(label, &format!("top: {top}px"));
                }
            }
        }
        let mut line = |value: fn(&Sample) -> f32, color: u32| {
            let points: Vec<[f32; 2]> = self.samples.iter().enumerate().map(|(i, s)| [x(i), y(value(s))]).collect();
            for pair in points.windows(2) {
                shapes.push(Shape::Line { from: pair[0], to: pair[1], width: 1.5, color: Color::hex(color) });
            }
        };
        line(Sample::cpu_ms, CPU);
        line(Sample::gpu_ms, GPU);
        if let Some(index) = self.picked.and_then(|frame| self.samples.iter().position(|s| s.frame == frame)) {
            let at = x(index);
            let color = Color::hex(MARKER).with_alpha(160);
            shapes.push(Shape::Line { from: [at, 0.0], to: [at, height], width: 1.0, color });
        }
        ui.set_shapes(self.chart, shapes);
    }

    /// Breaks the frame shown down: its samples in the Hierarchy, its GPU
    /// passes, each with a bar for its share, and what it drew and culled.
    fn show_details(&mut self, ui: &mut Ui, game: &Game) {
        let Some(sample) = self.shown_sample().cloned() else { return };
        let (cpu_ms, gpu_ms) = (sample.cpu_ms(), sample.gpu_ms());
        let fps = if sample.frame_ms > 0.0 { 1000.0 / sample.frame_ms } else { 0.0 };
        let allocated = bytes(sample.cpu.alloc_bytes(Samples::FRAME));
        let summary = format!(
            "{fps:.0} fps   {:.2} ms frame   CPU {cpu_ms:.2} ms   GPU {gpu_ms:.2} ms   GC {allocated}",
            sample.frame_ms
        );
        ui.set_text(self.summary, &summary);
        let ago = self.frames.saturating_sub(sample.frame);
        let picked =
            if self.picked.is_some() { format!("Frame {} · {ago} frames ago", sample.frame) } else { "Live".into() };
        ui.set_text(self.picked_label, &picked);

        let items = self.calls.borrow_mut().set(sample.cpu.clone());
        for (item, name) in items {
            if self.opened.insert(item) && OPENED.contains(&name.as_str()) {
                ui.set_expanded(self.tree, item, true);
            }
        }
        ui.refresh_list(self.tree);
        if ui.is_visible(self.timeline) {
            self.draw_timeline(ui, &sample.cpu);
        }

        // The rows are kept and filled again, those scrolled out of sight left as they are until they come
        // into it: made anew each time, their styles and text took several milliseconds a time.
        let [_, top, _, height] = ui.rect(self.side_view);
        let in_sight = |ui: &Ui, row: &SideRow| {
            let [_, y, _, h] = ui.rect(row.row);
            row.fresh || (y + h >= top && y <= top + height)
        };
        for (index, (pass, ms)) in sample.gpu.iter().enumerate() {
            if index == self.pass_rows.len() {
                self.pass_rows.push(SideRow::new(ui, self.side[0], true));
            }
            let row = &mut self.pass_rows[index];
            // Shown again, it was laid out as nothing, and is filled whatever it shows.
            if !ui.is_visible(row.row) {
                ui.set_visible(row.row, true);
                row.fresh = true;
            }
            if in_sight(ui, row) {
                let share = if gpu_ms > 0.0 { (ms / gpu_ms).clamp(0.0, 1.0) } else { 0.0 };
                row.fill(ui, pass, &format!("{ms:.2} ms"), Some(share));
            }
        }
        for row in &self.pass_rows[sample.gpu.len()..] {
            ui.set_visible(row.row, false);
        }
        let stats = &sample.stats;
        let usage = game.content.usage();
        let memory = resident_megabytes().map_or_else(|| "-".to_string(), |mb| format!("{mb:.0} MB"));
        let lods: Vec<String> = stats.lods.iter().take_while(|&&n| n > 0).map(u32::to_string).collect();
        let pool = stats.mesh_pool;
        let millions = |count: u64| format!("{:.2}M", count as f64 / 1e6);
        let plants = stats.plants;
        let plant_lods: Vec<String> = plants.lods.iter().take_while(|&&n| n > 0).map(u32::to_string).collect();
        let counts = [
            ("Objs drawn", format!("{} of {}", stats.drawn_early + stats.drawn_late, stats.instances)),
            ("Frustum culled", stats.frustum_culled.to_string()),
            ("Occlusion culled", stats.occlusion_culled.to_string()),
            ("Shadow draws", stats.shadow_draws.to_string()),
            ("Block triangles", (stats.blocks.triangles + stats.blocks.water_triangles).to_string()),
            ("Block shadows", stats.blocks.shadow_triangles.to_string()),
            ("Blocks hidden", stats.blocks.hidden_triangles.to_string()),
            ("Block draws", (stats.blocks.draws + stats.blocks.shadow_draws).to_string()),
            ("Particles", format!("{} of {}", stats.particles.alive, stats.particles.budget)),
            ("Particle systems", format!("{} of {}", stats.particles.awake, stats.particles.systems)),
            ("By LOD", if lods.is_empty() { "-".into() } else { lods.join(" / ") }),
            ("LOD fades", stats.fade_draws.to_string()),
            ("Plants drawn", format!("{} of {} sent · {} kept", plants.drawn(), plants.sent, plants.plants)),
            ("Plants by LOD", if plant_lods.is_empty() { "-".into() } else { plant_lods.join(" / ") }),
            ("Plant impostors", plants.impostors.to_string()),
            ("Plant shadows", format!("{} draws · {} casting", plants.shadow_draws, plants.casting)),
            (
                "Plant chunks",
                format!(
                    "{} of {} · {} Foliages · made on the {}",
                    plants.chunks_sent,
                    plants.chunks,
                    plants.foliages,
                    if plants.on_gpu { "GPU" } else { "CPU" }
                ),
            ),
            ("Foliage CPU", format!("{:.2} ms", plants.gather_ms)),
            ("Voxel impostors", format!("{} · {} casting", stats.voxel_impostors, stats.voxel_impostor_casters)),
            ("Lights per cluster", stats.cluster_max_lights.to_string()),
            ("Posed parts", format!("{} skinned · {} by bones", stats.posed.skinned, stats.posed.by_bones)),
            (
                "Posed elsewise",
                format!(
                    "{} where drawn · {} unseen · {} shared · {} baked",
                    stats.posed.weighted, stats.posed.unseen, stats.posed.shared, stats.posed.baked
                ),
            ),
            ("Posed at rest", stats.posed.at_rest.to_string()),
            ("Model vertices", millions(pool.model_vertices)),
            ("Block light vertices", format!("{} · {} chunks", millions(pool.lighting_vertices), pool.lighting_meshes)),
            ("Free vertices", format!("{} of {}", millions(pool.free_vertices), millions(pool.vertex_capacity))),
            ("Block light reach", format!("{} m", pool.lighting_reach)),
            ("Memory", memory),
            ("Models", usage.models.to_string()),
            ("Prefabs", usage.prefabs.to_string()),
            ("Materials", usage.materials.to_string()),
        ];
        for (index, (label, value)) in counts.into_iter().enumerate() {
            if index == self.count_rows.len() {
                self.count_rows.push(SideRow::new(ui, self.side[1], false));
            }
            let row = &mut self.count_rows[index];
            if in_sight(ui, row) {
                row.fill(ui, label, &value, None);
            }
        }
        // Each simulated system, the most particles alive first.
        let mut systems: Vec<&voxear_render::ParticleSystemReport> = self.particles.iter().collect();
        systems.sort_by_key(|system| std::cmp::Reverse(system.alive));
        for (index, system) in systems.iter().enumerate() {
            if index == self.particle_rows.len() {
                self.particle_rows.push(SideRow::new(ui, self.side[1], true));
            }
            let row = &mut self.particle_rows[index];
            if !ui.is_visible(row.row) {
                ui.set_visible(row.row, true);
                row.fresh = true;
            }
            if in_sight(ui, row) {
                let (name, value) = particle_row(&game.engine.world, system);
                let share = system.alive as f32 / system.room.max(1) as f32;
                row.fill(ui, &name, &value, Some(share.min(1.0)));
            }
        }
        for row in &self.particle_rows[systems.len()..] {
            ui.set_visible(row.row, false);
        }
    }
}

/// The Hierarchy's samples, by item. An item's id is made from the names
/// on its way down from the frame, so a sample keeps its row, open or
/// closed, from one frame to the next.
#[derive(Default)]
struct CallTree {
    samples: Samples,
    nodes: HashMap<u64, usize>,
    children: HashMap<Option<u64>, Vec<u64>>,
}

impl CallTree {
    /// Shows a frame's samples, each sample's children slowest first.
    /// Returns every item with its name, for opening some by themselves.
    fn set(&mut self, samples: Samples) -> Vec<(u64, String)> {
        self.nodes.clear();
        self.children.clear();
        let mut items = Vec::new();
        let mut pending = vec![(Samples::FRAME, None)];
        while let Some((node, item)) = pending.pop() {
            let mut inside: Vec<usize> = samples.nodes[node].children.clone();
            inside.sort_by(|a, b| samples.total_ms(*b).total_cmp(&samples.total_ms(*a)));
            let mut ids = Vec::with_capacity(inside.len());
            for child in inside {
                let mut hasher = DefaultHasher::new();
                (item, samples.nodes[child].marker.id()).hash(&mut hasher);
                let id = hasher.finish();
                self.nodes.insert(id, child);
                items.push((id, samples.name(child)));
                pending.push((child, Some(id)));
                ids.push(id);
            }
            self.children.insert(item, ids);
        }
        self.samples = samples;
        items
    }
}

struct CallItems(Rc<RefCell<CallTree>>);

impl TreeItems for CallItems {
    fn children(&self, parent: Option<u64>) -> Vec<u64> {
        self.0.borrow().children.get(&parent).cloned().unwrap_or_default()
    }

    fn has_children(&self, item: u64) -> bool {
        self.0.borrow().children.get(&Some(item)).is_some_and(|c| !c.is_empty())
    }

    fn make(&mut self, ui: &mut Ui, row: NodeId) {
        let name = ui.add_label(row, "");
        ui.add_class(name, "profiler-cell-name");
        for _ in COLUMNS {
            let cell = ui.add_label(row, "");
            ui.add_class(cell, "profiler-cell");
        }
    }

    fn bind(&mut self, ui: &mut Ui, row: NodeId, item: u64) {
        let calls = self.0.borrow();
        let Some(&node) = calls.nodes.get(&item) else { return };
        let samples = &calls.samples;
        let frame = samples.total_ms(Samples::FRAME).max(1e-6);
        let (total, own) = (samples.total_ms(node), samples.self_ms(node));
        let texts = [
            samples.name(node),
            format!("{:.1}%", total / frame * 100.0),
            format!("{:.1}%", own / frame * 100.0),
            samples.nodes[node].calls.to_string(),
            bytes(samples.alloc_bytes(node)),
            format!("{total:.2}"),
            format!("{own:.2}"),
        ];
        for (part, text) in ui.children(row).into_iter().zip(texts) {
            ui.set_text(part, &text);
        }
    }
}

impl Profiler {
    /// The frame as it ran: each run a bar, along the frame's time and down
    /// by how deep it ran, named when it is wide enough, the one under the
    /// pointer lighter. Worker threads' runs follow in lanes of their own
    /// under the main thread's, each titled with its thread.
    fn draw_timeline(&mut self, ui: &mut Ui, samples: &Samples) {
        let [_, _, width, _] = ui.rect(self.timeline_canvas);
        self.timeline_width = width;
        let (bars, titles, length) = bars(samples);
        // As tall as its lanes, so the view around it scrolls to the last.
        let height = bars.iter().map(|bar| bar.top + LANE).fold(0.0, f32::max) + 4.0;
        ui.set_inline_style(self.timeline_canvas, &format!("height: {height}px"));
        let view = self.timeline_view;
        let x = |ns: u64| (ns as f32 / length - view.start) / view.span * width;
        let mut shapes = Vec::with_capacity(bars.len());
        let mut named: Vec<(String, [f32; 3])> = Vec::new();
        for (index, bar) in bars.iter().enumerate() {
            let (left, right) = (x(bar.span.start_ns), x(bar.span.end_ns));
            // Zoomed in, only what is in view, cut at its edges.
            if right < 0.0 || left > width {
                continue;
            }
            let (left, right) = (left.max(0.0), right.min(width));
            let name = bar.span.marker.name();
            let lit = self.hovered_span == Some(index);
            let fill = Color::hex(bar_color(&name)).with_alpha(if lit { 255 } else { 210 });
            let rect = [left, bar.top + 1.0, (right - left).max(1.0), LANE - 2.0];
            shapes.push(Shape::Rect { rect, radius: 3.0, fill });
            if right - left >= NAMED {
                // As much of the name as fits, with its time when that fits too.
                let room = ((right - left - 8.0) / 6.2) as usize;
                let full = format!("{name} {:.2} ms", (bar.span.end_ns - bar.span.start_ns) as f32 / 1e6);
                let text = if full.chars().count() <= room { full } else { name.chars().take(room).collect() };
                named.push((text, [left + 4.0, bar.top + 2.0, 0.0]));
            }
        }
        ui.set_shapes(self.timeline_canvas, shapes);
        named.extend(titles.into_iter().map(|(title, top)| (title, [0.0, top + 2.0, 1.0])));
        while self.timeline_names.len() < named.len() {
            let label = ui.add_label(self.timeline_canvas, "");
            ui.add_class(label, "profiler-bar-name");
            self.timeline_names.push(label);
        }
        for (index, &label) in self.timeline_names.iter().enumerate() {
            let Some((text, [left, top, title])) = named.get(index) else {
                ui.set_visible(label, false);
                continue;
            };
            ui.set_text(label, text);
            ui.set_class(label, "profiler-thread-title", *title > 0.0);
            ui.set_inline_style(label, &format!("left: {left}px; top: {top}px"));
            ui.set_visible(label, true);
        }
    }

    /// Zooms the timeline with the wheel, around the pointer, moves along it
    /// while it is dragged, and shows the whole frame again on a double click.
    fn move_timeline(&mut self, ui: &mut Ui) {
        let [x, _, width, _] = ui.rect(self.timeline_canvas);
        if width <= 0.0 {
            return;
        }
        let pointer = ui.pointer_position().map(|(px, _)| ((px - x) / width).clamp(0.0, 1.0));
        let [_, turned] = ui.wheeled(self.timeline_canvas);
        if turned != 0.0
            && let Some(across) = pointer
        {
            // Turned towards you zooms out, away zooms in, keeping the time under the pointer where it is.
            let at = self.timeline_view.start + across * self.timeline_view.span;
            let span = (self.timeline_view.span * (turned * ZOOM_PER_PIXEL).exp()).clamp(NARROWEST, 1.0);
            self.timeline_view.set(at - across * span, span);
        }
        match (ui.is_pressed(self.timeline_canvas), ui.pointer_position()) {
            (true, Some((px, _))) => {
                if let Some(last) = self.timeline_drag {
                    let span = self.timeline_view.span;
                    self.timeline_view.set(self.timeline_view.start - (px - last) / width * span, span);
                }
                self.timeline_drag = Some(px);
            }
            _ => self.timeline_drag = None,
        }
        if ui.double_clicked(self.timeline_canvas) {
            self.timeline_view = TimelineView { moved: true, ..TimelineView::WHOLE };
        }
    }

    /// Names the run under the pointer, and lights its bar.
    fn hover_timeline(&mut self, ui: &mut Ui) {
        let Some(sample) = self.shown_sample().cloned() else { return };
        let [x, y, width, _] = ui.rect(self.timeline_canvas);
        // Only where the lanes show: the canvas runs on under the view when it scrolls.
        let [_, view_top, _, view_height] = ui.rect(self.timeline_scroller);
        let shows = |px: f32, py: f32| px >= x && px < x + width && py >= view_top && py < view_top + view_height;
        let hovered = ui.pointer_position().filter(|&(px, py)| shows(px, py));
        let (bars, _, length) = bars(&sample.cpu);
        let view = self.timeline_view;
        let found = hovered.and_then(|(px, py)| {
            let at = ((view.start + (px - x) / width * view.span) * length) as u64;
            let top = py - y;
            bars.iter().rposition(|bar| {
                bar.top <= top && top < bar.top + LANE && bar.span.start_ns <= at && at <= bar.span.end_ns
            })
        });
        if found == self.hovered_span && width == self.timeline_width && !self.timeline_view.moved {
            return;
        }
        self.timeline_view.moved = false;
        self.hovered_span = found;
        let text = found.map_or_else(
            || HOVER_HINT.to_string(),
            |index| {
                let bar = &bars[index];
                let span = bar.span;
                let (ms, at) = ((span.end_ns - span.start_ns) as f32 / 1e6, span.start_ns as f32 / 1e6);
                let thread = bar.thread.map_or_else(String::new, |name| format!(", on {name}"));
                format!("{}   {ms:.3} ms, from {at:.2} ms into the frame{thread}", span.marker.name())
            },
        );
        ui.set_text(self.timeline_hovered, &text);
        self.draw_timeline(ui, &sample.cpu);
    }
}

/// A run on the timeline: the run, how far down its bar is, and the worker
/// thread it ran on, if not the main thread.
struct Bar<'a> {
    span: Span,
    top: f32,
    thread: Option<&'a str>,
}

/// Every run of a frame as a bar, the main thread's first and then each
/// worker thread's in a lane of its own under a title; the titles, each with
/// how far down it is; and the frame's length in nanoseconds.
fn bars(samples: &Samples) -> (Vec<Bar<'_>>, Vec<(String, f32)>, f32) {
    let rows = |spans: &[Span]| spans.iter().map(|span| span.depth + 1).max().unwrap_or(1) as f32;
    let mut bars: Vec<Bar> =
        samples.spans.iter().map(|&span| Bar { span, top: f32::from(span.depth) * LANE, thread: None }).collect();
    let mut titles = Vec::new();
    let mut below = rows(&samples.spans) * LANE;
    for thread in &samples.threads {
        titles.push((thread.name.clone(), below));
        let lane = below + LANE;
        let name = Some(thread.name.as_str());
        bars.extend(thread.spans.iter().map(|&span| Bar {
            span,
            top: lane + f32::from(span.depth) * LANE,
            thread: name,
        }));
        below = lane + rows(&thread.spans) * LANE;
    }
    let length = bars.iter().map(|bar| bar.span.end_ns).max().unwrap_or(0).max(1) as f32;
    (bars, titles, length)
}

/// A bar's colour by what ran: scripts' callbacks and systems, the
/// renderer's work, waiting on the GPU or display, or the engine's own.
fn bar_color(name: &str) -> u32 {
    if name.ends_with("()") {
        SCRIPT
    } else if WAITING.contains(&name) {
        WAIT
    } else if RENDERING.contains(&name) {
        RENDER
    } else {
        ENGINE
    }
}

/// What the Timeline says while the pointer is on no bar.
const HOVER_HINT: &str = "Point at a bar to see what it is. The wheel zooms in, a drag moves along, and a double click shows the whole frame.";

/// How much one pixel of the wheel zooms the timeline by, as a power of e.
const ZOOM_PER_PIXEL: f32 = 0.004;
/// The least of the frame the timeline zooms to: a thousandth of it.
const NARROWEST: f32 = 0.001;

/// The part of the frame the timeline shows, as fractions of the frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TimelineView {
    start: f32,
    span: f32,
    /// Changed since it was last drawn.
    moved: bool,
}

impl TimelineView {
    const WHOLE: Self = Self { start: 0.0, span: 1.0, moved: false };

    /// Shows `span` of the frame from `start`, kept within the frame.
    fn set(&mut self, start: f32, span: f32) {
        let start = start.clamp(0.0, 1.0 - span);
        self.moved |= start != self.start || span != self.span;
        (self.start, self.span) = (start, span);
    }
}

/// Bytes as people read them: 0 B, 512 B, 1.5 KB, 2.3 MB.
fn bytes(count: u64) -> String {
    match count {
        0..1024 => format!("{count} B"),
        1024..1_048_576 => format!("{:.1} KB", count as f64 / 1024.0),
        _ => format!("{:.1} MB", count as f64 / 1_048_576.0),
    }
}

fn divider(ui: &mut Ui, root: NodeId) {
    let line = ui.panel(root, Style::default());
    ui.add_class(line, "divider");
}

/// A row beside the Hierarchy: a name and a value, and for a GPU pass a bar
/// for its share of the frame between them. Kept from one breakdown to the
/// next and filled again, with what it shows now, to set again only what
/// changed.
struct SideRow {
    row: NodeId,
    name: NodeId,
    bar: Option<NodeId>,
    value: NodeId,
    /// The bar's width in tenths of a percent, as last set.
    share: Option<u32>,
    /// Made and not filled yet.
    fresh: bool,
}

impl SideRow {
    fn new(ui: &mut Ui, column: NodeId, with_bar: bool) -> Self {
        let row = ui.panel(column, Style::row());
        ui.add_class(row, "profiler-row");
        let name = ui.add_label(row, "");
        ui.add_class(name, "profiler-name");
        let bar = with_bar.then(|| {
            let track = ui.panel(row, Style::default());
            ui.add_class(track, "profiler-track");
            let fill = ui.panel(track, Style::default());
            ui.add_class(fill, "profiler-fill");
            fill
        });
        let value = ui.add_label(row, "");
        ui.add_class(value, "profiler-value");
        Self { row, name, bar, value, share: None, fresh: true }
    }

    /// Shows `name` and `value`, and the bar at `share` of its track.
    fn fill(&mut self, ui: &mut Ui, name: &str, value: &str, share: Option<f32>) {
        self.fresh = false;
        ui.set_text(self.name, name);
        ui.set_text(self.value, value);
        if let (Some(fill), Some(share)) = (self.bar, share) {
            let tenths = (share * 1000.0).round() as u32;
            if self.share != Some(tenths) {
                self.share = Some(tenths);
                ui.set_inline_style(fill, &format!("width: {:.1}%", tenths as f32 / 10.0));
            }
        }
    }
}

/// A simulated Particle System's row in the particle debugger: its Obj's
/// name, and its emitter's place in its effect where it has one; and its
/// particles alive against its room, how it stands and how far off it is.
pub(crate) fn particle_row(
    world: &voxear_ecs::World,
    system: &voxear_render::ParticleSystemReport,
) -> (String, String) {
    let named = world.get::<voxear_scene::Name>(system.entity).map_or("Particle System", |name| name.0.as_str());
    let played = world.get::<voxear_render::ParticleSystem>(system.entity).is_some_and(|own| own.effect.is_some());
    let name = if played { format!("{named} · {}", system.emitter + 1) } else { named.to_string() };
    let state = match system.state {
        voxear_render::ParticleSystemState::Thinned(share) => format!("Thinned to {:.0}%", share * 100.0),
        state => state.name().to_string(),
    };
    let value = format!("{} of {} · {state} · {:.0} m", system.alive, system.room, system.distance);
    (name, value)
}

/// How much memory the editor holds, from Linux's /proc.
pub(crate) fn resident_megabytes() -> Option<f32> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: f32 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096.0 / 1_048_576.0)
}
