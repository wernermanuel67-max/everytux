use crate::index::{
    FileEntry, KindFilter, SearchOptions, build_index, format_bytes, search_index,
};
use eframe::egui;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

struct IndexFinished {
    entries: Vec<FileEntry>,
    elapsed: Duration,
}

pub struct EveryTuxApp {
    root_dir: PathBuf,
    entries: Vec<FileEntry>,
    query: String,
    last_query: String,
    options: SearchOptions,
    last_options_hash: (KindFilter, bool, bool),

    results: Vec<usize>,
    last_search_time: Duration,
    selected_row: Option<usize>,

    // Background indexing
    is_indexing: bool,
    index_counter: Arc<AtomicUsize>,
    index_cancel: Arc<AtomicBool>,
    index_rx: Option<Receiver<IndexFinished>>,
    index_elapsed: Duration,

    first_frame: bool,
    status_toast: Option<(String, Instant)>,
}

impl EveryTuxApp {
    pub fn new(cc: &eframe::CreationContext<'_>, root_dir: PathBuf) -> Self {
        let mut visuals = egui::Visuals::dark();
        visuals.window_corner_radius = egui::CornerRadius::same(8);
        cc.egui_ctx.set_visuals(visuals);

        let mut app = Self {
            root_dir,
            entries: Vec::new(),
            query: String::new(),
            last_query: String::new(),
            options: SearchOptions::default(),
            last_options_hash: (KindFilter::All, false, false),
            results: Vec::new(),
            last_search_time: Duration::ZERO,
            selected_row: None,
            is_indexing: false,
            index_counter: Arc::new(AtomicUsize::new(0)),
            index_cancel: Arc::new(AtomicBool::new(false)),
            index_rx: None,
            index_elapsed: Duration::ZERO,
            first_frame: true,
            status_toast: None,
        };
        app.start_indexing(&cc.egui_ctx);
        app
    }

    fn start_indexing(&mut self, ctx: &egui::Context) {
        self.index_cancel.store(true, Ordering::Relaxed);
        let cancel = Arc::new(AtomicBool::new(false));
        let counter = Arc::new(AtomicUsize::new(0));
        self.index_cancel = cancel.clone();
        self.index_counter = counter.clone();
        self.is_indexing = true;

        let root = self.root_dir.clone();
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.index_rx = Some(rx);

        thread::spawn(move || {
            let start = Instant::now();
            let entries = build_index(&root, Some(&cancel), Some(&counter));
            let elapsed = start.elapsed();
            let _ = tx.send(IndexFinished { entries, elapsed });
            ctx.request_repaint();
        });
    }

    fn run_search(&mut self) {
        let start = Instant::now();
        self.results = search_index(&self.entries, &self.query, &self.options);
        self.last_search_time = start.elapsed();
        self.last_query = self.query.clone();
        self.last_options_hash = (
            self.options.kind,
            self.options.case_sensitive,
            self.options.match_full_path,
        );
        self.selected_row = None;
    }

    fn open_with_xdg(&mut self, path: &PathBuf) {
        match Command::new("xdg-open").arg(path).spawn() {
            Ok(_) => self.set_toast(format!("Geöffnet: {}", path.display())),
            Err(e) => self.set_toast(format!("Fehler beim Öffnen: {e}")),
        }
    }

    fn set_toast(&mut self, msg: String) {
        self.status_toast = Some((msg, Instant::now()));
    }
}

impl eframe::App for EveryTuxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(rx) = &self.index_rx {
            if let Ok(done) = rx.try_recv() {
                self.entries = done.entries;
                self.index_elapsed = done.elapsed;
                self.is_indexing = false;
                self.index_rx = None;
                self.run_search();
            } else {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }

        let current_opts_hash = (
            self.options.kind,
            self.options.case_sensitive,
            self.options.match_full_path,
        );
        if self.query != self.last_query || current_opts_hash != self.last_options_hash {
            self.run_search();
        }

        // Top bar: Search input & filters
        egui::TopBottomPanel::top("top_search").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("🔍").size(18.0));
                let search_resp = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text("Sofort suchen… (z. B.  ext:rs main  |  *.iso  |  dir: musik)")
                        .desired_width(ui.available_width() - 95.0)
                        .font(egui::TextStyle::Heading),
                );
                if self.first_frame {
                    search_resp.request_focus();
                    self.first_frame = false;
                }
                if ui.button("✕ Leeren").clicked() {
                    self.query.clear();
                }
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.options.kind, KindFilter::All, "Alle");
                ui.selectable_value(&mut self.options.kind, KindFilter::FilesOnly, "Dateien");
                ui.selectable_value(&mut self.options.kind, KindFilter::DirsOnly, "Ordner");
                ui.separator();
                ui.checkbox(&mut self.options.case_sensitive, "Groß/Klein");
                ui.checkbox(&mut self.options.match_full_path, "Pfad");
                ui.separator();
                if ui.button("📂 Ordner…").clicked() {
                    if let Some(folder) = rfd::FileDialog::new()
                        .set_title("Stammordner für Index wählen")
                        .pick_folder()
                    {
                        self.root_dir = folder;
                        self.start_indexing(ctx);
                    }
                }
                if ui
                    .add_enabled(!self.is_indexing, egui::Button::new("↻ Re-Index"))
                    .clicked()
                {
                    self.start_indexing(ctx);
                }
            });
            ui.add_space(4.0);
        });

        // Bottom status bar
        egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.is_indexing {
                    let count = self.index_counter.load(Ordering::Relaxed);
                    ui.spinner();
                    ui.label(format!(
                        "Indiziere {} … ({count} Einträge)",
                        self.root_dir.display()
                    ));
                } else {
                    let ms = self.last_search_time.as_secs_f64() * 1000.0;
                    ui.label(format!(
                        "{} Treffer in {:.2} ms  •  Index: {} Einträge ({:.2}s)  •  Stamm: {}",
                        self.results.len(),
                        ms,
                        self.entries.len(),
                        self.index_elapsed.as_secs_f64(),
                        self.root_dir.display()
                    ));
                }

                if let Some((msg, when)) = &self.status_toast {
                    if when.elapsed() < Duration::from_secs(3) {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(egui::Color32::from_rgb(130, 225, 160), msg);
                        });
                    }
                }
            });
        });

        // Main virtualized results list
        egui::CentralPanel::default().show(ctx, |ui| {
            // Action bar for selected item
            if let Some(row_idx) = self.selected_row {
                if let Some(&entry_idx) = self.results.get(row_idx) {
                    if let Some(entry) = self.entries.get(entry_idx).cloned() {
                        let full = entry.full_path();
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(full.display().to_string())
                                    .small()
                                    .color(egui::Color32::from_rgb(160, 205, 255)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("📋 Pfad kopieren").clicked() {
                                        ctx.copy_text(full.display().to_string());
                                        self.set_toast("Pfad kopiert!".into());
                                    }
                                    if ui.small_button("📂 Ordner öffnen").clicked() {
                                        let folder = PathBuf::from(&entry.parent);
                                        self.open_with_xdg(&folder);
                                    }
                                    if ui.small_button("▶ Öffnen").clicked() {
                                        self.open_with_xdg(&full);
                                    }
                                },
                            );
                        });
                        ui.separator();
                    }
                }
            }

            // Header row
            ui.horizontal(|ui| {
                ui.add_sized([280.0, 18.0], egui::Label::new(egui::RichText::new("Name").strong()));
                ui.add_sized(
                    [(ui.available_width() - 95.0).max(120.0), 18.0],
                    egui::Label::new(egui::RichText::new("Pfad").strong()),
                );
                ui.label(egui::RichText::new("Größe").strong());
            });
            ui.separator();

            let row_height = 22.0;
            let total_rows = self.results.len();
            let mut double_clicked_path: Option<PathBuf> = None;

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, row_height, total_rows, |ui, row_range| {
                    for row_idx in row_range {
                        let entry_idx = self.results[row_idx];
                        let entry = &self.entries[entry_idx];
                        let is_selected = self.selected_row == Some(row_idx);

                        let icon = if entry.is_dir { "📁" } else { "📄" };
                        let size_str = if entry.is_dir {
                            "—".to_string()
                        } else {
                            format_bytes(entry.size)
                        };

                        let resp = ui.horizontal(|ui| {
                            let label_text = format!("{icon} {}", entry.name);
                            let r = ui.add_sized(
                                [280.0, row_height],
                                egui::Button::new(label_text)
                                    .selected(is_selected)
                                    .frame(is_selected)
                                    .truncate(),
                            );
                            ui.add_sized(
                                [(ui.available_width() - 95.0).max(120.0), row_height],
                                egui::Label::new(
                                    egui::RichText::new(&entry.parent)
                                        .small()
                                        .color(egui::Color32::from_rgb(155, 165, 180)),
                                )
                                .truncate(),
                            );
                            ui.label(
                                egui::RichText::new(size_str)
                                    .small()
                                    .monospace()
                                    .color(egui::Color32::from_rgb(175, 195, 215)),
                            );
                            r
                        });

                        if resp.inner.clicked() {
                            self.selected_row = Some(row_idx);
                        }
                        if resp.inner.double_clicked() {
                            double_clicked_path = Some(entry.full_path());
                        }
                    }
                });

            if let Some(path) = double_clicked_path {
                self.open_with_xdg(&path);
            }
        });
    }
}
