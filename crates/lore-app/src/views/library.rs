use std::collections::BTreeMap;

use egui::{Align, CornerRadius, Layout, RichText, ScrollArea, Stroke, StrokeKind, Vec2};
use lore_core::Book;

use crate::app::{JobState, LoreApp, Screen, SortBy};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn library_view(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let mut export = false;
        let mut rescan = false;
        let vault_busy = self.vault_write_busy();
        let stats = self.stats.clone();
        let category =
            library_category_label(lang, self.library_subject.as_deref(), self.library_grade);
        let subtitle = match category {
            Some(category) => format!(
                "{category} · {} · {}",
                i18n::count_materials(lang, stats.total),
                i18n::count_passages(lang, stats.chunks),
            ),
            None => format!(
                "{} · {} · {}",
                i18n::count_materials(lang, stats.total),
                i18n::count_passages(lang, stats.chunks),
                i18n::count_figures(lang, stats.figures),
            ),
        };

        egui::CentralPanel::default()
            .frame(widgets::screen_frame())
            .show(ctx, |ui| {
                if self.selected.is_none() {
                    self.render_lens_header(
                        ui,
                        &[
                            (Screen::Library, t(lang, "Materialien", "Materials")),
                            (Screen::Catalog, t(lang, "Katalog", "Catalog")),
                        ],
                        Some(&subtitle),
                        |ui| {
                            if widgets::secondary_button(
                                ui,
                                t(lang, "Für KI exportieren", "Export for AI"),
                            )
                            .clicked()
                            {
                                export = true;
                            }
                            let rescan_btn = ui
                                .add_enabled_ui(!vault_busy, |ui| {
                                    widgets::secondary_button(
                                        ui,
                                        t(lang, "Tresor neu einlesen", "Rescan vault"),
                                    )
                                })
                                .inner
                                .on_hover_text(t(
                                    lang,
                                    "Synchronisierte Bücher aus dem Vault-Ordner in die lokale Datenbank einlesen",
                                    "Scan synced books from the vault folder into the local database",
                                ));
                            if rescan_btn.clicked() {
                                rescan = true;
                            }
                        },
                    );
                }
                widgets::content_wide(ui, |ui| {
                    if let Some(id) = self.selected {
                        self.book_detail(ui, ctx, id);
                    } else {
                        self.library_home(ui);
                    }
                });
            });

        if export {
            self.open_export_dialog(None, self.library_subject.clone(), self.library_grade);
        }
        if rescan {
            self.rescan_vault();
        }
    }

    fn library_home(&mut self, ui: &mut egui::Ui) {
        let mut add = false;

        self.render_running_jobs_banner(ui);

        if self.books.is_empty() {
            self.empty_library(ui, &mut add);
        } else {
            self.library_materials(ui);
        }

        if add {
            self.add_book_dialog();
            self.upload_subject = self.library_subject.clone().unwrap_or_default();
            self.upload_grade = self
                .library_grade
                .map(|grade| grade.to_string())
                .unwrap_or_default();
        }
    }

    fn render_running_jobs_banner(&mut self, ui: &mut egui::Ui) {
        let lang = self.ui_language;
        let running: Vec<_> = self
            .jobs
            .iter()
            .filter(|j| j.state == JobState::Running)
            .collect();
        if running.is_empty() {
            return;
        }

        let mut cancel_run: Option<u64> = None;
        let mut open_jobs = false;
        let primary_job = running[0];
        let avg_progress = primary_job.progress.clamp(0.0, 1.0);
        let summary = if running.len() == 1 {
            format!(
                "{}: {}",
                t(lang, "1 Auftrag aktiv", "1 job active"),
                widgets::truncate(&primary_job.title, 54)
            )
        } else {
            let names = running
                .iter()
                .take(2)
                .map(|j| widgets::truncate(&j.title, 34))
                .collect::<Vec<_>>()
                .join(" · ");
            match lang {
                i18n::UiLanguage::De => format!("{} Aufträge aktiv: {names}", running.len()),
                i18n::UiLanguage::En => format!("{} jobs active: {names}", running.len()),
            }
        };
        let can_cancel = self.cancel_jobs.contains_key(&primary_job.run);

        egui::Frame::new()
            .fill(theme::PANEL)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .corner_radius(theme::RADIUS_MD)
            .inner_margin(egui::Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(theme::medium_text(summary, theme::FONT_SMALL).color(theme::TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                        if widgets::ghost_button(ui, t(lang, "Alle Aufträge →", "All jobs →"))
                            .clicked()
                        {
                            open_jobs = true;
                        }
                        if can_cancel
                            && widgets::ghost_button(ui, t(lang, "Abbrechen", "Cancel")).clicked()
                        {
                            cancel_run = Some(primary_job.run);
                        }
                        ui.allocate_ui(Vec2::new(120.0, 12.0), |ui| {
                            ui.vertical_centered(|ui| {
                                widgets::progress_bar(ui, avg_progress, theme::ACCENT);
                            });
                        });
                        ui.label(
                            RichText::new(format!("{:.0}%", avg_progress * 100.0))
                                .size(theme::FONT_MICRO)
                                .color(theme::ACCENT),
                        );
                    });
                });
            });
        ui.add_space(theme::SPACE_MD);

        if let Some(run) = cancel_run
            && let Some(flag) = self.cancel_jobs.get(&run)
            && !flag.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            self.set_toast(t(lang, "Wird abgebrochen…", "Canceling…"), false);
        }
        if open_jobs {
            self.navigate(Screen::Jobs);
        }
    }

    fn library_chip_specs(
        &self,
        lang: i18n::UiLanguage,
        categories: &[LibraryCategory],
    ) -> Vec<(LibraryChip, bool, String)> {
        let total = self.books.len();
        let mut chips = vec![(
            LibraryChip::All,
            self.library_subject.is_none() && self.library_grade.is_none(),
            format!("{} ({total})", t(lang, "Alle", "All")),
        )];
        for category in categories {
            let selected_subject =
                self.library_subject.as_deref() == Some(category.subject.as_str());
            chips.push((
                LibraryChip::Subject(category.subject.clone()),
                selected_subject && self.library_grade.is_none(),
                format!("{} ({})", category.subject, category.count),
            ));
            if selected_subject {
                for (grade, count) in &category.grades {
                    chips.push((
                        LibraryChip::Grade(*grade),
                        self.library_grade == Some(*grade),
                        format!("{} ({})", i18n::grade_label(lang, *grade), count),
                    ));
                }
            }
        }
        chips
    }

    fn library_category_chips(&mut self, ui: &mut egui::Ui, chips: &[(LibraryChip, bool, String)]) {
        for (chip, selected, label) in chips {
            if widgets::chip(ui, *selected, label.clone()).clicked() {
                match chip {
                    LibraryChip::All => {
                        self.library_subject = None;
                        self.library_grade = None;
                    }
                    LibraryChip::Subject(subject) => {
                        self.library_subject = Some(subject.clone());
                        self.library_grade = None;
                    }
                    LibraryChip::Grade(grade) => {
                        self.library_grade = if *selected { None } else { Some(*grade) };
                    }
                }
            }
        }
    }

    fn library_search_input(&mut self, ui: &mut egui::Ui, lang: i18n::UiLanguage) {
        // Reserve a crisp 248x32 slot (suite Option A) with border-only hover and I-beam cursor.
        let (rect, box_resp) = ui.allocate_exact_size(Vec2::new(248.0, 32.0), egui::Sense::hover());
        let _ = box_resp.on_hover_cursor(egui::CursorIcon::Text);
        let mut focused = false;
        let hovered = ui.rect_contains_pointer(rect);
        // Border-only hover (no background fill flash) matching the suite input spec.
        ui.painter()
            .rect_filled(rect, CornerRadius::same(theme::RADIUS_SM), theme::BUTTON_BG);

        let icon_center = egui::pos2(rect.left() + 14.0, rect.center().y);
        widgets::paint_inline_icon(
            ui.painter(),
            icon_center,
            widgets::Icon::Search,
            theme::TEXT_MUTED,
        );

        let edit_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 28.0, rect.top() + 3.0),
            egui::pos2(rect.right() - 10.0, rect.bottom() - 3.0),
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(edit_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let response = ui.add_sized(
                    edit_rect.size(),
                    egui::TextEdit::singleline(&mut self.filter)
                        .frame(false)
                        .font(egui::FontId::proportional(theme::FONT_CAPTION))
                        .hint_text(t(
                            lang,
                            "In dieser Kategorie suchen…",
                            "Filter in category…",
                        ))
                        .margin(Vec2::ZERO)
                        .vertical_align(Align::Center),
                );
                focused = response.has_focus();
            },
        );

        let border = if focused {
            Stroke::new(1.0_f32, theme::ACCENT)
        } else if hovered {
            Stroke::new(1.0_f32, theme::INPUT_BORDER_HOVER)
        } else {
            Stroke::new(1.0_f32, theme::INPUT_BORDER)
        };
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_SM),
            border,
            StrokeKind::Inside,
        );
    }

    fn library_sort_controls(
        &mut self,
        ui: &mut egui::Ui,
        lang: i18n::UiLanguage,
        matching: usize,
        total: usize,
    ) {
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = 32.0;
            ui.spacing_mut().button_padding = Vec2::new(theme::BTN_PAD_X, 6.0);
            widgets::suite_combo("sort-books")
                .height(220.0)
                .selected_text(
                    theme::medium_text(self.sort_by.label_in(lang), theme::FONT_CAPTION)
                        .color(theme::TEXT),
                )
                .show_ui(ui, |ui| {
                    for sort in [SortBy::Recent, SortBy::Title, SortBy::Subject] {
                        if widgets::combo_option(ui, self.sort_by == sort, sort.label_in(lang))
                            .clicked()
                        {
                            self.sort_by = sort;
                        }
                    }
                });
        });
        if !self.filter.trim().is_empty()
            || self.library_subject.is_some()
            || self.library_grade.is_some()
        {
            ui.label(
                RichText::new(match lang {
                    i18n::UiLanguage::De => format!("{matching} von {total}"),
                    i18n::UiLanguage::En => format!("{matching} of {total}"),
                })
                .size(theme::FONT_CAPTION)
                .color(theme::TEXT_SOFT),
            );
        }
    }

    fn library_materials(&mut self, ui: &mut egui::Ui) {
        let lang = self.ui_language;
        let mut open = None;
        let mut card_action: Option<(Book, widgets::BookCardAction)> = None;
        let needle = self.filter.trim().to_lowercase();
        let total = self.books.len();
        let matching = self
            .books
            .iter()
            .filter(|book| {
                book_matches(
                    book,
                    &needle,
                    self.library_subject.as_deref(),
                    self.library_grade,
                )
            })
            .count();

        let categories = library_categories(&self.books);
        let chips = self.library_chip_specs(lang, &categories);
        let chip_font = egui::FontId::proportional(theme::FONT_CAPTION);
        let chips_width = chips
            .iter()
            .map(|(_, _, label)| {
                ui.painter()
                    .layout_no_wrap(label.clone(), chip_font.clone(), theme::TEXT)
                    .size()
                    .x
                    + 20.0
            })
            .sum::<f32>()
            + theme::SPACE_XS * chips.len().saturating_sub(1) as f32;
        // Room for the 248 px search field, the sort dropdown, the match count,
        // and the spacing between the two clusters.
        let controls_width = 248.0 + 150.0 + 80.0 + theme::SPACE_SM * 3.0;
        let wide = ui.available_width() >= chips_width + controls_width + theme::SPACE_MD;

        if wide {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                self.library_category_chips(ui, &chips);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                    self.library_sort_controls(ui, lang, matching, total);
                    self.library_search_input(ui, lang);
                });
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                self.library_category_chips(ui, &chips);
            });
            ui.add_space(theme::SPACE_SM);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                self.library_search_input(ui, lang);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.library_sort_controls(ui, lang, matching, total);
                });
            });
        }

        ui.add_space(theme::SPACE_MD);

        let needle = self.filter.trim().to_lowercase();
        let mut visible: Vec<_> = self
            .books
            .iter()
            .filter(|book| {
                book_matches(
                    book,
                    &needle,
                    self.library_subject.as_deref(),
                    self.library_grade,
                )
            })
            .cloned()
            .collect();
        match self.sort_by {
            SortBy::Recent => {}
            SortBy::Title => visible.sort_by_key(|book| book.title.to_lowercase()),
            SortBy::Subject => visible.sort_by(|a, b| {
                a.subject
                    .to_lowercase()
                    .cmp(&b.subject.to_lowercase())
                    .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            }),
        }

        if visible.is_empty() {
            ui.add_space(theme::SPACE_XL);
            ui.label(
                RichText::new(t(
                    lang,
                    "Keine Materialien entsprechen dieser Kategorie oder Suche.",
                    "No materials match this category/search.",
                ))
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
            );
            return;
        }

        ScrollArea::vertical()
            .max_height(ui.available_height())
            .id_salt((
                "library-grid",
                self.library_subject.clone(),
                self.library_grade,
                self.sort_by.label(),
                needle.clone(),
            ))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let gap = theme::SPACE_LG;
                let min_card_w = 308.0_f32;
                let avail = ui.available_width();
                let cols = ((avail + gap) / (min_card_w + gap)).floor().clamp(1.0, 3.0) as usize;
                let card_w =
                    ((avail - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(240.0);

                for row in visible.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for book in row {
                            let active_progress = self
                                .jobs
                                .iter()
                                .find(|job| {
                                    job.state == JobState::Running
                                        && (job.title == book.title
                                            || job.title.contains(&book.slug)
                                            || job.title.contains(&book.title))
                                })
                                .map(|job| job.progress);
                            let cover_path = self
                                .vault
                                .book_dir(&book.slug)
                                .join("pages")
                                .join("page-0001.png");
                            let cover = self.images.get(ui.ctx(), &cover_path, 160);
                            let (card_clicked, action) = ui
                                .allocate_ui_with_layout(
                                    Vec2::new(card_w, 160.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(card_w);
                                        widgets::book_card_with_menu(
                                            ui,
                                            book,
                                            false,
                                            lang,
                                            active_progress,
                                            cover.as_ref(),
                                        )
                                    },
                                )
                                .inner;
                            if action != widgets::BookCardAction::None {
                                card_action = Some((book.clone(), action));
                            } else if card_clicked {
                                open = Some(book.id);
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });

        if let Some((book, action)) = card_action {
            match action {
                widgets::BookCardAction::Open => self.select(book.id),
                widgets::BookCardAction::OpenFolder => {
                    crate::app::reveal(&self.vault.book_dir(&book.slug))
                }
                widgets::BookCardAction::Reextract => self.reingest_book(&book),
                widgets::BookCardAction::Export => {
                    self.open_export_dialog(Some(book.slug.clone()), None, None)
                }
                widgets::BookCardAction::Delete => self.confirm_delete = Some(book.id),
                widgets::BookCardAction::None => {}
            }
        } else if let Some(id) = open {
            self.select(id);
        }
    }
    fn empty_library(&mut self, ui: &mut egui::Ui, add: &mut bool) {
        let lang = self.ui_language;
        widgets::empty_state_icon(
            ui,
            widgets::Icon::Library,
            t(
                lang,
                "Noch nichts in der Bibliothek",
                "Nothing in the library yet",
            ),
            t(
                lang,
                "Ziehe PDF-, Word-, PowerPoint- oder Bilddateien hierher – oder einen ganzen Ordner. Alles läuft lokal auf deinem Rechner.",
                "Drop PDF, Word, PowerPoint or image files here — or a whole folder. Everything runs locally on your machine.",
            ),
        );
        ui.add_space(theme::SPACE_MD);
        ui.vertical_centered(|ui| {
            if widgets::primary_button(ui, t(lang, "Material hinzufügen", "Add material")).clicked()
            {
                *add = true;
            }
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LibraryChip {
    All,
    Subject(String),
    Grade(u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LibraryCategory {
    subject: String,
    count: usize,
    grades: Vec<(u8, usize)>,
}

fn library_category_label(
    lang: i18n::UiLanguage,
    subject: Option<&str>,
    grade: Option<u8>,
) -> Option<String> {
    match (subject, grade) {
        (Some(subject), Some(grade)) => {
            Some(format!("{subject} · {}", i18n::grade_label(lang, grade)))
        }
        (Some(subject), None) => Some(subject.to_string()),
        _ => None,
    }
}

fn library_categories(books: &[Book]) -> Vec<LibraryCategory> {
    let mut grouped: BTreeMap<String, BTreeMap<u8, usize>> = BTreeMap::new();
    for book in books {
        let subject = book.subject.trim();
        if subject.is_empty() {
            continue;
        }
        let grades = grouped.entry(subject.to_string()).or_default();
        for grade in book.effective_grades() {
            *grades.entry(grade).or_default() += 1;
        }
    }

    grouped
        .into_iter()
        .map(|(subject, grades)| LibraryCategory {
            count: books
                .iter()
                .filter(|book| book.subject.trim() == subject)
                .count(),
            subject,
            grades: grades.into_iter().collect(),
        })
        .collect()
}

fn book_matches(book: &Book, needle: &str, subject: Option<&str>, grade: Option<u8>) -> bool {
    if let Some(subject) = subject
        && book.subject != subject
    {
        return false;
    }
    if let Some(grade) = grade
        && !book.matches_grade(grade)
    {
        return false;
    }
    needle.is_empty()
        || book.title.to_lowercase().contains(needle)
        || book.subject.to_lowercase().contains(needle)
        || book.slug.contains(needle)
        || book.material_type.to_lowercase().contains(needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(subject: &str, grade: Option<u8>, title: &str) -> Book {
        Book::new(title, title, None, subject, grade, "en", "sha")
    }

    #[test]
    fn categories_group_subjects_and_grades_for_the_library_tree() {
        let books = vec![
            book("English", Some(7), "English 7"),
            book("English", Some(7), "Worksheets"),
            book("English", Some(8), "English 8"),
            book("History", Some(7), "History 7"),
        ];
        let categories = library_categories(&books);
        assert_eq!(categories.len(), 2);
        assert_eq!(categories[0].subject, "English");
        assert_eq!(categories[0].count, 3);
        assert_eq!(categories[0].grades, vec![(7, 2), (8, 1)]);
        assert_eq!(categories[1].subject, "History");
        assert_eq!(categories[1].grades, vec![(7, 1)]);
    }

    #[test]
    fn multi_grade_books_appear_under_every_grade() {
        let books = vec![
            book("History", Some(9), "Entdecken 9/10").with_grades(vec![9, 10]),
            book("History", Some(9), "History 9"),
        ];
        let categories = library_categories(&books);
        assert_eq!(categories[0].grades, vec![(9, 2), (10, 1)]);
        let multi = &books[0];
        assert!(book_matches(multi, "", Some("History"), Some(10)));
        assert!(book_matches(multi, "", Some("History"), Some(9)));
        assert!(!book_matches(&books[1], "", Some("History"), Some(10)));
    }

    #[test]
    fn category_and_search_filters_intersect() {
        let books = [
            book("English", Some(7), "Passive voice worksheet"),
            book("English", Some(8), "Passive voice review"),
            book("History", Some(7), "Post-war Europe"),
        ];
        assert_eq!(
            books
                .iter()
                .filter(|book| book_matches(book, "passive", Some("English"), Some(7)))
                .count(),
            1
        );
        assert_eq!(
            books
                .iter()
                .filter(|book| book_matches(book, "", Some("English"), None))
                .count(),
            2
        );
        assert_eq!(
            books
                .iter()
                .filter(|book| book_matches(book, "europe", None, Some(7)))
                .count(),
            1
        );
    }
}
