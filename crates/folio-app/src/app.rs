use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use egui::{Align, Align2, Color32, Layout, RichText, Stroke, Vec2};
use folio_core::{
    AppConfig, Book, Hardware, Stage, StageStatus, Store, Vault, VaultConfig, default_vault_root,
};
use folio_extract::{ExtractEvent, IngestRequest, PipelineEvent, Sidecar, ingest};

use crate::theme;
use crate::widgets::{self, Icon, pill, section_label, status_colors, truncate};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Library,
    Jobs,
    Settings,
}

struct Detail {
    book_id: i64,
    preview: String,
    text_len: usize,
    stages: Vec<folio_core::StageRow>,
    title: String,
    subject: String,
    grade: String,
    language: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobState {
    Running,
    Done,
    Failed,
}

struct JobView {
    run: u64,
    book_id: Option<i64>,
    title: String,
    progress: f32,
    page: u32,
    total: u32,
    state: JobState,
    message: String,
}

enum UiEvent {
    StageStarted {
        run: u64,
    },
    Extract {
        run: u64,
        event: ExtractEvent,
    },
    Finished {
        run: u64,
        pages: u32,
        needs_ocr: u32,
    },
    Ingested {
        run: u64,
        book_id: i64,
    },
    Failed {
        run: u64,
        message: String,
    },
}

struct Toast {
    text: String,
    error: bool,
    expires_at: f64,
}

pub struct FolioApp {
    vault: Vault,
    store: Store,
    vault_config: VaultConfig,
    hardware: Hardware,
    sidecar: Sidecar,
    sidecar_probe: Option<String>,

    books: Vec<Book>,
    selected: Option<i64>,
    detail: Option<Detail>,
    screen: Screen,
    filter: String,
    jobs: Vec<JobView>,
    next_run: u64,

    tx: Sender<UiEvent>,
    rx: Receiver<UiEvent>,
    toast: Option<Toast>,
}

impl FolioApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);

        let mut config = AppConfig::load();
        let root = config.vault.clone().unwrap_or_else(default_vault_root);
        let vault = Vault::open(&root)
            .or_else(|_| Vault::open(default_vault_root()))
            .expect("a usable vault");
        config.remember_vault(vault.root());
        let _ = config.save();

        let store = Store::open(vault.db_path())
            .unwrap_or_else(|_| Store::open_in_memory().expect("in-memory store"));
        let _ = store.recover_interrupted_jobs();

        let vault_config = VaultConfig::load(&vault.config_path());
        let hardware = Hardware::detect();
        let sidecar = Sidecar::discover();
        let sidecar_probe = probe_summary(&sidecar);

        let (tx, rx) = mpsc::channel();
        let mut app = Self {
            vault,
            store,
            vault_config,
            hardware,
            sidecar,
            sidecar_probe,
            books: Vec::new(),
            selected: None,
            detail: None,
            screen: Screen::Library,
            filter: String::new(),
            jobs: Vec::new(),
            next_run: 1,
            tx,
            rx,
            toast: None,
        };
        app.reload();

        #[cfg(debug_assertions)]
        {
            if let Ok(screen) = std::env::var("FOLIO_DEBUG_SCREEN") {
                app.screen = match screen.as_str() {
                    "jobs" => Screen::Jobs,
                    "settings" => Screen::Settings,
                    _ => Screen::Library,
                };
            }
            if std::env::var("FOLIO_DEBUG_SELECT_FIRST").is_ok() {
                if let Some(book) = app.books.first().map(|b| b.id) {
                    app.select(book);
                }
            }
        }

        app
    }

    fn reload(&mut self) {
        match self.store.list_books() {
            Ok(books) => {
                self.books = books;
                if let Some(id) = self.selected {
                    if !self.books.iter().any(|b| b.id == id) {
                        self.selected = None;
                        self.detail = None;
                    }
                }
            }
            Err(error) => self.toast_error(error.to_string()),
        }
    }

    fn select(&mut self, id: i64) {
        let Some(book) = self.books.iter().find(|b| b.id == id).cloned() else {
            return;
        };

        let path = self.vault.book_markdown(&book.slug);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let text_len = text.chars().count();
        let preview: String = text.chars().take(8_000).collect();

        let stages = self.store.stages(id).unwrap_or_default();

        self.selected = Some(id);
        self.detail = Some(Detail {
            book_id: id,
            preview,
            text_len,
            stages,
            title: book.title.clone(),
            subject: book.subject.clone(),
            grade: book.grade.map(|g| g.to_string()).unwrap_or_default(),
            language: book.language.clone(),
        });
    }

    fn toast(&mut self, ctx: &egui::Context, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            error,
            expires_at: ctx.input(|i| i.time) + 4.5,
        });
    }

    fn toast_error(&mut self, text: impl Into<String>) {
        // No context available in some call paths; show at the next frame.
        self.toast = Some(Toast {
            text: text.into(),
            error: true,
            expires_at: f64::MAX,
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        let mut reload = false;

        while let Ok(event) = self.rx.try_recv() {
            match event {
                UiEvent::StageStarted { run } => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.run == run) {
                        job.message = "extracting".to_string();
                    }
                    ctx.request_repaint();
                }
                UiEvent::Extract { run, event } => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.run == run) {
                        match event {
                            ExtractEvent::Start { pages, .. } => job.total = pages,
                            ExtractEvent::Progress { page, total } => {
                                job.page = page;
                                job.total = total;
                                job.progress = if total > 0 {
                                    page as f32 / total as f32
                                } else {
                                    0.0
                                };
                            }
                            ExtractEvent::Warn { page, message, .. } => {
                                job.message = format!("page {}: {message}", page.unwrap_or(0));
                            }
                            _ => {}
                        }
                    }
                    ctx.request_repaint();
                }
                UiEvent::Finished {
                    run,
                    pages,
                    needs_ocr,
                } => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.run == run) {
                        job.state = JobState::Done;
                        job.progress = 1.0;
                        job.page = pages;
                        job.total = pages;
                        job.message = if needs_ocr > 0 {
                            format!("{pages} pages · {needs_ocr} need OCR")
                        } else {
                            format!("{pages} pages")
                        };
                    }
                    reload = true;
                    ctx.request_repaint();
                }
                UiEvent::Ingested { run, book_id } => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.run == run) {
                        job.book_id = Some(book_id);
                    }
                    reload = true;
                    self.selected = Some(book_id);
                    ctx.request_repaint();
                }
                UiEvent::Failed { run, message } => {
                    if let Some(job) = self.jobs.iter_mut().find(|j| j.run == run) {
                        job.state = JobState::Failed;
                        job.message = truncate(&message, 160);
                    }
                    self.toast(ctx, message, true);
                    reload = true;
                }
            }
        }

        if reload {
            self.reload();
            if let Some(id) = self.selected {
                self.select(id);
            }
        }
    }

    fn queue_ingest(&mut self, path: PathBuf) {
        if !self.sidecar.available() {
            self.toast_error(
                "No Python interpreter found. Set FOLIO_PYTHON or create sidecar/.venv.",
            );
            return;
        }

        let run = self.next_run;
        self.next_run += 1;

        let title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Untitled")
            .replace(['_', '-'], " ");

        self.jobs.insert(
            0,
            JobView {
                run,
                book_id: None,
                title: title.clone(),
                progress: 0.0,
                page: 0,
                total: 0,
                state: JobState::Running,
                message: "queued".to_string(),
            },
        );

        let mut request = IngestRequest::new(&path);
        request.language = self.vault_config.language.clone();
        request.dpi = self.vault_config.dpi;

        let vault = self.vault.clone();
        let sidecar = self.sidecar.clone();
        let tx = self.tx.clone();

        std::thread::spawn(move || {
            let store = match Store::open(vault.db_path()) {
                Ok(store) => store,
                Err(error) => {
                    let _ = tx.send(UiEvent::Failed {
                        run,
                        message: error.to_string(),
                    });
                    return;
                }
            };

            let result = {
                let mut emit = |event: PipelineEvent| {
                    let mapped = match event {
                        PipelineEvent::StageStarted { .. } => UiEvent::StageStarted { run },
                        PipelineEvent::Extract { event, .. } => UiEvent::Extract { run, event },
                        PipelineEvent::Finished {
                            pages, needs_ocr, ..
                        } => UiEvent::Finished {
                            run,
                            pages,
                            needs_ocr,
                        },
                        PipelineEvent::Failed { message, .. } => UiEvent::Failed { run, message },
                    };
                    let _ = tx.send(mapped);
                };

                ingest(&vault, &store, &sidecar, &request, &mut emit)
            };

            match result {
                Ok(book_id) => {
                    let _ = tx.send(UiEvent::Ingested { run, book_id });
                }
                Err(error) => {
                    let _ = tx.send(UiEvent::Failed {
                        run,
                        message: error.to_string(),
                    });
                }
            }
        });
    }

    fn add_book_dialog(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title("Add a book")
            .add_filter("PDF", &["pdf"])
            .pick_file();

        if let Some(path) = picked {
            self.queue_ingest(path);
        }
    }

    fn switch_vault(&mut self, root: PathBuf) {
        match Vault::open(&root) {
            Ok(vault) => match Store::open(vault.db_path()) {
                Ok(store) => {
                    self.vault = vault;
                    self.store = store;
                    self.vault_config = VaultConfig::load(&self.vault.config_path());
                    self.selected = None;
                    self.detail = None;
                    self.reload();

                    let mut config = AppConfig::load();
                    config.remember_vault(self.vault.root());
                    let _ = config.save();
                }
                Err(error) => self.toast_error(error.to_string()),
            },
            Err(error) => self.toast_error(error.to_string()),
        }
    }

    // ------------------------------------------------------------- chrome

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(46.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("Folio")
                            .size(15.0)
                            .strong()
                            .color(theme::TEXT),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        RichText::new("knowledge base")
                            .size(10.5)
                            .color(theme::TEXT_SOFT),
                    );
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new(truncate(&short_path(self.vault.root()), 52))
                            .size(10.5)
                            .color(theme::TEXT_SOFT),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let add = egui::Button::new(
                            RichText::new("Add book").size(12.5).color(Color32::WHITE),
                        )
                        .fill(theme::ACCENT);

                        if ui.add(add).clicked() {
                            self.add_book_dialog();
                        }

                        ui.add_space(6.0);
                        let (fg, bg) = (theme::TEXT_MUTED, theme::PANEL);
                        pill(ui, self.hardware.backend(), fg, bg);
                    });
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let running = self
            .jobs
            .iter()
            .find(|j| j.state == JobState::Running)
            .map(|j| format!("Extracting {} · {}/{} pages", j.title, j.page, j.total));

        let left = running.unwrap_or_else(|| {
            let stats = self.store.stats().unwrap_or_default();
            if stats.failed > 0 {
                format!("{} books · {} need attention", stats.total, stats.failed)
            } else {
                format!("{} books in vault", stats.total)
            }
        });

        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(26.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let color = if self.jobs.iter().any(|j| j.state == JobState::Running) {
                        theme::ACCENT
                    } else {
                        theme::TEXT_SOFT
                    };
                    ui.label(RichText::new(left).size(10.5).color(color));

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                                .size(10.5)
                                .color(theme::TEXT_SOFT),
                        );
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(truncate(&self.hardware.device_name(), 42))
                                .size(10.5)
                                .color(theme::TEXT_SOFT),
                        );
                    });
                });
            });
    }

    fn rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("rail")
            .exact_width(58.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::BG))
            .show(ctx, |ui| {
                ui.add_space(12.0);
                ui.vertical_centered(|ui| {
                    if widgets::rail_button(ui, Icon::Library, self.screen == Screen::Library)
                        .on_hover_text("Library")
                        .clicked()
                    {
                        self.screen = Screen::Library;
                    }
                    ui.add_space(4.0);
                    if widgets::rail_button(ui, Icon::Jobs, self.screen == Screen::Jobs)
                        .on_hover_text("Jobs")
                        .clicked()
                    {
                        self.screen = Screen::Jobs;
                    }
                });

                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    ui.add_space(12.0);
                    if widgets::rail_button(ui, Icon::Settings, self.screen == Screen::Settings)
                        .on_hover_text("Settings")
                        .clicked()
                    {
                        self.screen = Screen::Settings;
                    }
                });
            });
    }

    // ------------------------------------------------------------ screens

    fn library(&mut self, ctx: &egui::Context) {
        if self.selected.is_some() {
            self.detail_panel(ctx);
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Library").size(19.0).strong());
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("{}", self.books.len()))
                            .size(11.0)
                            .color(theme::TEXT_SOFT),
                    );
                });
                ui.add_space(10.0);

                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .hint_text("Filter by title, subject or slug…")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(10.0);

                if self.books.is_empty() {
                    self.empty_library(ui);
                    return;
                }

                let needle = self.filter.trim().to_lowercase();
                let visible: Vec<i64> = self
                    .books
                    .iter()
                    .filter(|book| {
                        needle.is_empty()
                            || book.title.to_lowercase().contains(&needle)
                            || book.subject.to_lowercase().contains(&needle)
                            || book.slug.contains(&needle)
                    })
                    .map(|book| book.id)
                    .collect();

                if visible.is_empty() {
                    ui.add_space(30.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Nothing matches that filter")
                                .size(12.0)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                    return;
                }

                let mut clicked = None;
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for id in visible {
                            let Some(book) = self.books.iter().find(|b| b.id == id) else {
                                continue;
                            };
                            let response = widgets::book_row(ui, book, self.selected == Some(id));
                            if response.clicked() {
                                clicked = Some(id);
                            }
                        }
                    });

                if let Some(id) = clicked {
                    self.select(id);
                }
            });
    }

    fn empty_library(&mut self, ui: &mut egui::Ui) {
        ui.add_space(50.0);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new("Your vault is empty")
                    .size(16.0)
                    .color(theme::TEXT),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Add PDF workbooks and textbooks. Folio extracts text and page images,\n\
                     then builds a searchable, citable layer for lesson planning.",
                )
                .size(12.0)
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(18.0);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new("Add your first book")
                            .size(13.0)
                            .color(Color32::WHITE),
                    )
                    .fill(theme::ACCENT),
                )
                .clicked()
            {
                self.add_book_dialog();
            }
            ui.add_space(12.0);
            ui.label(
                RichText::new("or drop PDFs anywhere in this window")
                    .size(10.5)
                    .color(theme::TEXT_SOFT),
            );
        });
    }

    fn detail_panel(&mut self, ctx: &egui::Context) {
        let Some(mut detail) = self.detail.take() else {
            return;
        };
        let Some(book) = self.books.iter().find(|b| b.id == detail.book_id).cloned() else {
            return;
        };

        let mut close = false;
        let mut reveal_folder = false;
        let mut save = false;

        egui::SidePanel::right("detail")
            .exact_width(410.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::BG_APP)
                    .inner_margin(egui::Margin::same(16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    section_label(ui, "Book");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            close = true;
                        }
                    });
                });

                ui.label(RichText::new(&book.title).size(17.0).strong());
                ui.add_space(2.0);
                ui.label(
                    RichText::new(book.meta_line())
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    let (fg, bg) = status_colors(book.status);
                    pill(ui, book.status.label(), fg, bg);
                    if ui.button("Open folder").clicked() {
                        reveal_folder = true;
                    }
                });

                ui.add_space(14.0);
                section_label(ui, "Pipeline");
                ui.add_space(2.0);

                for stage in Stage::ALL {
                    let run = detail.stages.iter().find(|s| s.stage == stage);
                    let status = run.map(|r| r.status).unwrap_or(StageStatus::Pending);
                    let (fg, bg) = widgets::stage_colors(status);

                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.0, fg);
                        ui.label(RichText::new(stage.label()).size(11.5).color(theme::TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            pill(ui, status.as_str(), fg, bg);
                        });
                    });

                    if let Some(message) = run.and_then(|r| r.message.as_deref()) {
                        ui.label(
                            RichText::new(truncate(message, 74))
                                .size(10.0)
                                .color(theme::TEXT_SOFT),
                        );
                    }
                }

                ui.add_space(14.0);
                section_label(ui, "Metadata");
                ui.add_space(4.0);

                egui::Grid::new("meta-grid")
                    .num_columns(2)
                    .spacing([10.0, 7.0])
                    .show(ui, |ui| {
                        ui.label(RichText::new("Title").size(11.0).color(theme::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut detail.title)
                                .desired_width(f32::INFINITY),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Subject").size(11.0).color(theme::TEXT_MUTED));
                        ui.add(
                            egui::TextEdit::singleline(&mut detail.subject)
                                .desired_width(f32::INFINITY),
                        );
                        ui.end_row();

                        ui.label(RichText::new("Grade").size(11.0).color(theme::TEXT_MUTED));
                        ui.add(egui::TextEdit::singleline(&mut detail.grade).desired_width(60.0));
                        ui.end_row();

                        ui.label(
                            RichText::new("Language")
                                .size(11.0)
                                .color(theme::TEXT_MUTED),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut detail.language).desired_width(60.0),
                        );
                        ui.end_row();
                    });

                ui.add_space(6.0);
                if ui.button("Save metadata").clicked() {
                    save = true;
                }

                ui.add_space(14.0);
                section_label(ui, "Extracted text");
                ui.label(
                    RichText::new(format!(
                        "{} characters · showing first {}",
                        detail.text_len,
                        detail.preview.chars().count()
                    ))
                    .size(10.0)
                    .color(theme::TEXT_SOFT),
                );
                ui.add_space(4.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if detail.preview.trim().is_empty() {
                            ui.label(
                                RichText::new("No extraction output yet.")
                                    .size(11.0)
                                    .color(theme::TEXT_SOFT),
                            );
                        } else {
                            ui.add(egui::Label::new(
                                RichText::new(&detail.preview)
                                    .monospace()
                                    .size(10.5)
                                    .color(theme::TEXT_MUTED),
                            ));
                        }
                    });
            });

        if reveal_folder {
            reveal(&self.vault.book_dir(&book.slug));
        }

        if save {
            let grade = detail.grade.trim().parse::<u8>().ok();
            match self.store.update_book_meta(
                book.id,
                detail.title.trim(),
                detail.subject.trim(),
                grade,
                detail.language.trim(),
            ) {
                Ok(()) => {
                    self.reload();
                    self.select(book.id);
                    let ctx = ctx.clone();
                    self.toast(&ctx, "Metadata saved", false);
                }
                Err(error) => self.toast_error(error.to_string()),
            }
        }

        if close {
            self.selected = None;
            self.detail = None;
            return;
        }

        self.detail = Some(detail);
    }

    fn jobs(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Jobs").size(19.0).strong());
                    let running = self
                        .jobs
                        .iter()
                        .filter(|j| j.state == JobState::Running)
                        .count();
                    if running > 0 {
                        ui.label(
                            RichText::new(format!("{running} running"))
                                .size(11.0)
                                .color(theme::ACCENT),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !self.jobs.is_empty() && ui.button("Clear finished").clicked() {
                            self.jobs.retain(|j| j.state == JobState::Running);
                        }
                    });
                });
                ui.add_space(12.0);

                if self.jobs.is_empty() {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("No jobs yet").size(15.0).color(theme::TEXT));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new("Add a book and extraction will run here.")
                                .size(11.5)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                    return;
                }

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for job in &self.jobs {
                            widgets::card(ui, |ui| {
                                ui.set_width(ui.available_width());

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&job.title).size(13.5).color(theme::TEXT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        let (label, fg, bg) = match job.state {
                                            JobState::Running => {
                                                ("RUNNING", theme::ACCENT, theme::ACCENT_SOFT)
                                            }
                                            JobState::Done => (
                                                "DONE",
                                                theme::GREEN,
                                                Color32::from_rgba_unmultiplied(
                                                    0x22, 0xc5, 0x5e, 0x1f,
                                                ),
                                            ),
                                            JobState::Failed => (
                                                "FAILED",
                                                theme::RED,
                                                Color32::from_rgba_unmultiplied(
                                                    0xef, 0x44, 0x44, 0x24,
                                                ),
                                            ),
                                        };
                                        pill(ui, label, fg, bg);
                                    });
                                });

                                ui.add_space(8.0);
                                let color = match job.state {
                                    JobState::Running => theme::ACCENT,
                                    JobState::Done => theme::GREEN,
                                    JobState::Failed => theme::RED,
                                };
                                widgets::progress_bar(ui, job.progress, color);
                                ui.add_space(6.0);

                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&job.message)
                                            .size(10.5)
                                            .color(theme::TEXT_MUTED),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if job.total > 0 {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{}/{} pages",
                                                    job.page, job.total
                                                ))
                                                .size(10.5)
                                                .color(theme::TEXT_SOFT),
                                            );
                                        }
                                    });
                                });
                            });
                            ui.add_space(8.0);
                        }
                    });
            });
    }

    fn settings(&mut self, ctx: &egui::Context) {
        let mut change_vault = false;
        let mut reveal_vault = false;
        let mut reprobe = false;
        let mut save_models = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                ui.label(RichText::new("Settings").size(19.0).strong());
                ui.add_space(12.0);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        widgets::card(ui, |ui| {
                            ui.set_width(ui.available_width());
                            section_label(ui, "Vault");
                            ui.label(
                                RichText::new(self.vault.root().display().to_string())
                                    .size(12.0)
                                    .monospace()
                                    .color(theme::TEXT),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "Plain folder. Markdown and JSON are the master copy; \
                                 .folio/ holds rebuildable caches.",
                                )
                                .size(10.5)
                                .color(theme::TEXT_MUTED),
                            );
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                if ui.button("Change vault…").clicked() {
                                    change_vault = true;
                                }
                                if ui.button("Open folder").clicked() {
                                    reveal_vault = true;
                                }
                            });
                        });

                        ui.add_space(10.0);

                        widgets::card(ui, |ui| {
                            ui.set_width(ui.available_width());
                            section_label(ui, "Hardware");
                            kv(ui, "GPU", &self.hardware.device_name());
                            kv(ui, "Backend", self.hardware.backend());
                            kv(ui, "CPU", &format!("{} cores", self.hardware.cpu_cores));
                            kv(
                                ui,
                                "Suggested caption model",
                                self.hardware.suggest_caption_model(),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    "CUDA on Windows, Metal on Apple Silicon. Both are selected at \
                                 compile time; the backend above reflects this build's target.",
                                )
                                .size(10.0)
                                .color(theme::TEXT_SOFT),
                            );
                        });

                        ui.add_space(10.0);

                        widgets::card(ui, |ui| {
                            ui.set_width(ui.available_width());
                            section_label(ui, "Extraction sidecar");
                            kv(ui, "Folder", &self.sidecar.dir().display().to_string());
                            kv(ui, "Python", &self.sidecar.python().display().to_string());
                            let (fg, bg) = if self.sidecar.available() {
                                (
                                    theme::GREEN,
                                    Color32::from_rgba_unmultiplied(0x22, 0xc5, 0x5e, 0x1f),
                                )
                            } else {
                                (
                                    theme::RED,
                                    Color32::from_rgba_unmultiplied(0xef, 0x44, 0x44, 0x24),
                                )
                            };
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Status").size(11.0).color(theme::TEXT_MUTED),
                                );
                                pill(
                                    ui,
                                    if self.sidecar.available() {
                                        "available"
                                    } else {
                                        "missing"
                                    },
                                    fg,
                                    bg,
                                );
                            });
                            if let Some(probe) = &self.sidecar_probe {
                                ui.label(RichText::new(probe).size(10.5).color(theme::TEXT_MUTED));
                            }
                            ui.add_space(8.0);
                            if ui.button("Check again").clicked() {
                                reprobe = true;
                            }
                        });

                        ui.add_space(10.0);

                        widgets::card(ui, |ui| {
                            ui.set_width(ui.available_width());
                            section_label(ui, "Models");
                            egui::Grid::new("model-grid")
                                .num_columns(2)
                                .spacing([10.0, 7.0])
                                .show(ui, |ui| {
                                    model_row(
                                        ui,
                                        "Captioning",
                                        &mut self.vault_config.caption_model,
                                    );
                                    model_row(
                                        ui,
                                        "Summaries",
                                        &mut self.vault_config.summarizer_model,
                                    );
                                    model_row(
                                        ui,
                                        "Embeddings",
                                        &mut self.vault_config.embedding_model,
                                    );
                                    model_row(
                                        ui,
                                        "Reranker",
                                        &mut self.vault_config.reranker_model,
                                    );
                                });
                            ui.add_space(8.0);
                            if ui.button("Save models").clicked() {
                                save_models = true;
                            }
                        });

                        ui.add_space(10.0);

                        widgets::card(ui, |ui| {
                            ui.set_width(ui.available_width());
                            section_label(ui, "About");
                            kv(ui, "Version", env!("CARGO_PKG_VERSION"));
                            kv(ui, "Extraction", "PyMuPDF (sidecar)");
                            kv(ui, "Store", "SQLite · rebuildable");
                        });
                    });
            });

        if change_vault {
            if let Some(root) = rfd::FileDialog::new()
                .set_title("Choose a vault folder")
                .pick_folder()
            {
                self.switch_vault(root);
            }
        }
        if reveal_vault {
            reveal(self.vault.root());
        }
        if reprobe {
            self.sidecar = Sidecar::discover();
            self.sidecar_probe = probe_summary(&self.sidecar);
        }
        if save_models {
            match self.vault_config.save(&self.vault.config_path()) {
                Ok(()) => {
                    let ctx = ctx.clone();
                    self.toast(&ctx, "Models saved", false);
                }
                Err(error) => self.toast_error(error.to_string()),
            }
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });

        for path in dropped {
            let is_pdf = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.eq_ignore_ascii_case("pdf"))
                .unwrap_or(false);
            if is_pdf {
                self.queue_ingest(path);
            }
        }
    }

    fn draw_toast(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);

        // Errors can be raised from paths without a context; give them a clock now.
        if let Some(toast) = &mut self.toast {
            if toast.expires_at == f64::MAX {
                toast.expires_at = now + 6.0;
            }
        }

        let Some(toast) = &self.toast else {
            return;
        };
        if now > toast.expires_at {
            self.toast = None;
            return;
        }

        let (fill, border, text) = if toast.error {
            (
                Color32::from_rgb(0x2a, 0x16, 0x16),
                Color32::from_rgb(0x7a, 0x2a, 0x2a),
                Color32::from_rgb(0xff, 0xd7, 0xd7),
            )
        } else {
            (theme::PANEL, theme::BORDER, theme::TEXT)
        };

        let message = toast.text.clone();

        egui::Area::new(egui::Id::new("folio-toast"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -42.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, border))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        ui.label(RichText::new(message).size(11.5).color(text));
                    });
            });

        ctx.request_repaint_after(Duration::from_millis(200));
    }
}

impl eframe::App for FolioApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        self.handle_dropped_files(ctx);

        self.top_bar(ctx);
        self.status_bar(ctx);
        self.rail(ctx);

        match self.screen {
            Screen::Library => self.library(ctx),
            Screen::Jobs => self.jobs(ctx),
            Screen::Settings => self.settings(ctx),
        }

        self.draw_toast(ctx);

        if self.jobs.iter().any(|j| j.state == JobState::Running) {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.07, 0.07, 0.07, 1.0]
    }
}

fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).size(10.5).color(theme::TEXT_SOFT));
        ui.label(RichText::new(value).size(11.0).color(theme::TEXT));
    });
}

fn model_row(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.label(RichText::new(label).size(11.0).color(theme::TEXT_MUTED));
    ui.add(egui::TextEdit::singleline(value).desired_width(f32::INFINITY));
    ui.end_row();
}

fn probe_summary(sidecar: &Sidecar) -> Option<String> {
    match sidecar.probe() {
        Ok(probe) => Some(format!(
            "Python {} · PyMuPDF {}",
            probe.python,
            probe.pymupdf.unwrap_or_else(|| "missing".to_string())
        )),
        Err(error) => Some(format!("probe failed: {error}")),
    }
}

fn short_path(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .rev()
        .take(2)
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect();

    let mut parts = parts;
    parts.reverse();
    parts.join("/")
}

fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}
