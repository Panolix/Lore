use std::collections::BTreeMap;

use egui::{Align, CornerRadius, Layout, RichText, ScrollArea, Stroke, StrokeKind, Vec2};
use lore_core::Book;

use crate::app::{JobState, LoreApp, Screen, SortBy};
use crate::i18n::{self, t};
use crate::theme;
use crate::widgets;

impl LoreApp {
    pub(crate) fn library_view(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::BG)
                    .inner_margin(egui::Margin::symmetric(
                        theme::SPACE_XL as i8,
                        theme::SPACE_XL as i8,
                    )),
            )
            .show(ctx, |ui| {
                if let Some(id) = self.selected {
                    widgets::content(ui, |ui| self.book_detail(ui, ctx, id));
                } else {
                    widgets::content(ui, |ui| self.library_home(ui));
                }
            });
    }

    fn library_home(&mut self, ui: &mut egui::Ui) {
        let lang = self.ui_language;
        let mut add = false;
        let mut export = false;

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

        self.render_lens_header(
            ui,
            &[
                (Screen::Library, t(lang, "Materialien", "Materials")),
                (Screen::Catalog, t(lang, "Katalog", "Catalog")),
            ],
            Some(&subtitle),
            |ui| {
                if widgets::secondary_button(ui, t(lang, "Für KI exportieren", "Export for AI"))
                    .clicked()
                {
                    export = true;
                }
            },
        );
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
        if export {
            self.open_export_dialog(None, self.library_subject.clone(), self.library_grade);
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
        let shown = running.len().min(2);
        let overflow = running.len().saturating_sub(shown);

        widgets::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} ({})",
                        t(lang, "Laufende Aufträge", "Running jobs"),
                        running.len()
                    ))
                    .size(theme::FONT_SMALL)
                    .strong()
                    .color(theme::ACCENT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let link_lbl = match lang {
                        i18n::UiLanguage::De if overflow > 0 => {
                            format!("+{overflow} weitere · Alle anzeigen →")
                        }
                        i18n::UiLanguage::De => "Alle Aufträge →".to_string(),
                        i18n::UiLanguage::En if overflow > 0 => {
                            format!("+{overflow} more · View all →")
                        }
                        i18n::UiLanguage::En => "All jobs →".to_string(),
                    };
                    if widgets::ghost_button(ui, &link_lbl).clicked() {
                        open_jobs = true;
                    }
                });
            });
            ui.add_space(theme::SPACE_XS);

            for job in running.iter().take(shown) {
                let can_cancel = self.cancel_jobs.contains_key(&job.run);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(widgets::truncate(&job.title, 48))
                            .size(theme::FONT_SMALL)
                            .color(theme::TEXT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if can_cancel
                            && widgets::ghost_button(ui, t(lang, "Abbrechen", "Cancel")).clicked()
                        {
                            cancel_run = Some(job.run);
                        }
                        let meta = if job.total > 0 {
                            format!(
                                "{:.0}% · {}/{}",
                                job.progress * 100.0,
                                job.page,
                                job.total
                            )
                        } else if !job.message.is_empty() {
                            widgets::truncate(&job.message, 32)
                        } else {
                            format!("{:.0}%", job.progress * 100.0)
                        };
                        ui.label(
                            egui::RichText::new(meta)
                                .size(theme::FONT_CAPTION)
                                .monospace()
                                .color(theme::TEXT_MUTED),
                        );
                    });
                });
                widgets::progress_bar(ui, job.progress, theme::ACCENT);
                ui.add_space(theme::SPACE_XS);
            }
        });
        ui.add_space(theme::SPACE_MD);

        if let Some(run) = cancel_run {
            if let Some(flag) = self.cancel_jobs.get(&run) {
                if !flag.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    self.set_toast(t(lang, "Wird abgebrochen…", "Canceling…"), false);
                }
            }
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
            format!("{} ({total})", t(lang, "Alle Materialien", "All materials")),
        )];
        for category in categories {
            let selected_subject = self.library_subject.as_deref() == Some(category.subject.as_str());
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
        // Reserve a fixed 220x28 slot with an explicit left-to-right layout so
        // the icon stays on the left even when the toolbar row is RTL.
        ui.allocate_ui_with_layout(
            Vec2::new(220.0, 28.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                let mut focused = false;
                let frame = egui::Frame::NONE
                    .fill(theme::PANEL)
                    .corner_radius(CornerRadius::same(theme::RADIUS_SM))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::SPACE_XS;
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(14.0), egui::Sense::hover());
                            widgets::paint_inline_icon(
                                ui.painter(),
                                icon_rect.center(),
                                widgets::Icon::Search,
                                theme::TEXT_MUTED,
                            );
                            let response = ui.add_sized(
                                [186.0, 20.0],
                                egui::TextEdit::singleline(&mut self.filter)
                                    .frame(false)
                                    .hint_text(t(
                                        lang,
                                        "In dieser Kategorie suchen",
                                        "Filter in category…",
                                    ))
                                    .margin(Vec2::new(0.0, 0.0))
                                    .vertical_align(Align::Center),
                            );
                            focused = response.has_focus();
                        });
                    });
                let border = if focused {
                    Stroke::new(1.5_f32, theme::ACCENT)
                } else {
                    Stroke::new(1.0_f32, theme::BORDER_SOFT)
                };
                ui.painter().rect_stroke(
                    frame.response.rect,
                    CornerRadius::same(theme::RADIUS_SM),
                    border,
                    StrokeKind::Inside,
                );
            },
        );
    }

    fn library_sort_controls(
        &mut self,
        ui: &mut egui::Ui,
        lang: i18n::UiLanguage,
        matching: usize,
        total: usize,
    ) {
        egui::ComboBox::from_id_salt("sort-books")
            .selected_text(RichText::new(self.sort_by.label_in(lang)).size(theme::FONT_SMALL))
            .show_ui(ui, |ui| {
                for sort in [SortBy::Recent, SortBy::Title, SortBy::Subject] {
                    ui.selectable_value(&mut self.sort_by, sort, sort.label_in(lang));
                }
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
        // Room for the 220 px search field, the sort dropdown, the match count,
        // and the spacing between the two clusters.
        let controls_width = 220.0 + 150.0 + 80.0 + theme::SPACE_SM * 3.0;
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
                let gap = theme::SPACE_MD;
                let min_card_w = 248.0_f32;
                let avail = ui.available_width();
                let cols = ((avail + gap) / (min_card_w + gap)).floor().max(1.0) as usize;
                let card_w = if visible.len() < cols {
                    280.0_f32.min(avail)
                } else {
                    ((avail - gap * (cols.saturating_sub(1) as f32)) / cols as f32).max(200.0)
                };

                for row in visible.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for book in row {
                            let response = ui
                                .allocate_ui_with_layout(
                                    Vec2::new(card_w, 148.0),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.set_width(card_w);
                                        widgets::book_card_localized(ui, book, false, lang)
                                    },
                                )
                                .inner;
                            if response.clicked() {
                                open = Some(book.id);
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });

        if let Some(id) = open {
            self.select(id);
        }
    }
    fn empty_library(&mut self, ui: &mut egui::Ui, add: &mut bool) {
        let lang = self.ui_language;
        ui.add_space(theme::SPACE_XXL);
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(t(
                    lang,
                    "Noch nichts in der Bibliothek",
                    "Nothing in the library yet",
                ))
                .size(theme::FONT_TITLE),
            );
            ui.add_space(theme::SPACE_SM);
            ui.label(
                RichText::new(t(
                    lang,
                    "Ziehe PDF-, Word-, PowerPoint- oder Bilddateien hierher – oder einen ganzen Ordner. Alles läuft lokal auf deinem Rechner.",
                    "Drop PDF, Word, PowerPoint or image files here — or a whole folder. Everything runs locally on your machine.",
                ))
                .size(theme::FONT_SMALL)
                .color(theme::TEXT_MUTED),
            );
            ui.add_space(theme::SPACE_LG);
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
