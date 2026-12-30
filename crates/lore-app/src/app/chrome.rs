use super::*;

impl LoreApp {
    pub(crate) fn set_ui_language(&mut self, language: lore_core::UiLanguage) {
        self.ui_language = language;
        let mut config = AppConfig::load();
        config.ui_language = language;
        if let Err(error) = config.save() {
            self.set_toast(error.to_string(), true);
        }
    }

    pub(super) fn render_top_bar(&mut self, ctx: &egui::Context) {
        let kb_id = egui::Id::new("lore-kb-focus");
        let (kb_key, ptr_down) = ctx.input(|i| {
            let key = i.key_pressed(egui::Key::Tab)
                || i.key_pressed(egui::Key::ArrowUp)
                || i.key_pressed(egui::Key::ArrowDown)
                || i.key_pressed(egui::Key::ArrowLeft)
                || i.key_pressed(egui::Key::ArrowRight);
            (key, i.pointer.any_pressed())
        });
        if ptr_down {
            ctx.data_mut(|d| d.insert_temp(kb_id, false));
        } else if kb_key {
            ctx.data_mut(|d| d.insert_temp(kb_id, true));
        }
        let lang = self.ui_language;
        let running_jobs = self
            .jobs
            .iter()
            .filter(|j| j.state == JobState::Running)
            .count();
        let failed_jobs = self
            .jobs
            .iter()
            .filter(|j| j.state == JobState::Failed)
            .count();

        let mut target_screen: Option<Screen> = None;
        let mut close_book = false;
        let mut open_add = false;

        egui::TopBottomPanel::top("lore_topbar")
            .exact_height(50.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::PANEL)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                let panel_rect = ui.clip_rect();
                ui.painter().hline(
                    panel_rect.x_range(),
                    panel_rect.bottom() - 0.5,
                    Stroke::new(1.0_f32, theme::BORDER),
                );
                let full = ui.max_rect();
                let width = full.width();
                let compact = width < 760.0;
                let ultra = width < 660.0;
                let min_slot_w = if ultra {
                    82.0
                } else if compact {
                    94.0
                } else {
                    104.0
                };

                let left_rect =
                    Rect::from_min_max(full.min, egui::pos2(full.left() + 140.0, full.max.y));
                let right_rect =
                    Rect::from_min_max(egui::pos2(full.right() - 280.0, full.min.y), full.max);

                // 1. LEFT: Brand icon + "Lore"
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(left_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let brand_resp = ui
                            .horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if let Some(tex) = &self.brand_icon {
                                    ui.add(
                                        egui::Image::new((tex.id(), Vec2::splat(26.0)))
                                            .corner_radius(CornerRadius::same(theme::RADIUS_SM)),
                                    );
                                }
                                ui.label(
                                    theme::semibold_text("Lore", theme::FONT_H2).color(theme::TEXT),
                                );
                            })
                            .response
                            .interact(egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if brand_resp.clicked() {
                            if self.screen == Screen::Library && self.selected.is_some() {
                                close_book = true;
                            } else {
                                target_screen = Some(Screen::Library);
                            }
                        }
                    },
                );

                // 2. CENTER: 3-pillar segmented control with icons, centered on the full bar.
                let l_lib = t(lang, "Bibliothek", "Library");
                let l_search = t(lang, "Suche", "Search");
                let l_review = t(lang, "Prüfung", "Review");

                let font_id = egui::FontId::new(theme::FONT_SMALL, theme::medium_family());
                let slot_w = [l_lib, l_search, l_review]
                    .iter()
                    .map(|s| {
                        ui.painter()
                            .layout_no_wrap((*s).to_string(), font_id.clone(), Color32::WHITE)
                            .size()
                            .x
                            + 19.0
                            + 24.0
                    })
                    .fold(min_slot_w, f32::max);
                // 3 equal slots + 2 gaps (2px) + 2 inner margins (4px) + 2 borders (1px)
                let pill_w = 3.0 * slot_w + 4.0 + 8.0 + 2.0;
                // 28 px pillar_tab + 4 px top/bottom inner margin + 1 px top/bottom border = 38 px pill height
                // (exact concentric 10px outer - 4px pad = 6px inner radius, matching FolioScan).
                let center_rect = Rect::from_center_size(full.center(), Vec2::new(pill_w, 38.0));

                let is_lib = matches!(
                    self.screen,
                    Screen::Library | Screen::Catalog | Screen::Jobs
                );
                let is_search = self.screen == Screen::Search;
                let is_review = matches!(self.screen, Screen::Review | Screen::Health);

                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(center_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        egui::Frame::NONE
                            .fill(theme::BG_APP)
                            .stroke(Stroke::new(1.0_f32, theme::BORDER))
                            .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                            .inner_margin(Margin::same(4))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                if widgets::pillar_tab_icon(
                                    ui,
                                    Icon::Library,
                                    l_lib,
                                    is_lib,
                                    slot_w,
                                )
                                .clicked()
                                {
                                    if self.screen == Screen::Library && self.selected.is_some() {
                                        close_book = true;
                                    } else {
                                        target_screen = Some(Screen::Library);
                                    }
                                }
                                if widgets::pillar_tab_icon(
                                    ui,
                                    Icon::Search,
                                    l_search,
                                    is_search,
                                    slot_w,
                                )
                                .clicked()
                                {
                                    target_screen = Some(Screen::Search);
                                }
                                if widgets::pillar_tab_icon(
                                    ui,
                                    Icon::Review,
                                    l_review,
                                    is_review,
                                    slot_w,
                                )
                                .clicked()
                                {
                                    target_screen = Some(Screen::Review);
                                }
                            });
                    },
                );

                // 3. RIGHT: [ + Material ] [ Running Jobs ] [ Settings ]
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(Layout::right_to_left(Align::Center)),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme::SPACE_SM;

                        let settings_active =
                            matches!(self.screen, Screen::Settings | Screen::Models);
                        let settings_tip = t(lang, "Einstellungen & Modelle", "Settings & Models");
                        if widgets::icon_tab(ui, Icon::Settings, settings_tip, settings_active)
                            .on_hover_text(settings_tip)
                            .clicked()
                        {
                            target_screen = Some(Screen::Settings);
                        }

                        if running_jobs > 0 {
                            let lbl = if ultra {
                                format!("{running_jobs}")
                            } else {
                                match lang {
                                    i18n::UiLanguage::De => format!("{running_jobs} aktiv"),
                                    i18n::UiLanguage::En => format!("{running_jobs} active"),
                                }
                            };
                            if widgets::jobs_chip(
                                ui,
                                self.screen == Screen::Jobs,
                                true,
                                false,
                                &lbl,
                            )
                            .on_hover_text(t(lang, "Laufende Aufträge öffnen", "Open running jobs"))
                            .clicked()
                            {
                                target_screen = Some(Screen::Jobs);
                            }
                        } else if failed_jobs > 0 {
                            let lbl = if ultra {
                                format!("!{failed_jobs}")
                            } else {
                                match lang {
                                    i18n::UiLanguage::De => format!("{failed_jobs} Fehler"),
                                    i18n::UiLanguage::En => format!("{failed_jobs} failed"),
                                }
                            };
                            if widgets::jobs_chip(
                                ui,
                                self.screen == Screen::Jobs,
                                false,
                                true,
                                &lbl,
                            )
                            .on_hover_text(t(
                                lang,
                                "Fehlgeschlagene Aufträge öffnen",
                                "Open failed jobs",
                            ))
                            .clicked()
                            {
                                target_screen = Some(Screen::Jobs);
                            }
                        } else if !self.jobs.is_empty()
                            && !ultra
                            && widgets::jobs_chip(
                                ui,
                                self.screen == Screen::Jobs,
                                false,
                                false,
                                t(lang, "Aufträge", "Jobs"),
                            )
                            .on_hover_text(t(lang, "Aufträge öffnen", "Open jobs"))
                            .clicked()
                        {
                            target_screen = Some(Screen::Jobs);
                        }

                        let add_label = if compact {
                            ""
                        } else {
                            t(lang, "Material", "Add")
                        };
                        if widgets::topbar_primary_button(ui, add_label)
                            .on_hover_text(format!(
                                "{} ({}O)",
                                t(lang, "Material hinzufügen", "Add material"),
                                mod_key()
                            ))
                            .clicked()
                        {
                            open_add = true;
                        }
                    },
                );
            });

        if close_book {
            self.selected = None;
            self.detail = None;
        } else if let Some(screen) = target_screen {
            self.navigate(screen);
        }
        if open_add {
            self.add_book_dialog();
        }
    }

    /// Shared secondary navigation band for every lens (Bibliothek tabs,
    /// Prüfung tabs). Uses the suite-parity recessed segmented well with zero
    /// dividing line so tabs and action buttons never perch on a rule.
    pub(crate) fn render_lens_header(
        &mut self,
        ui: &mut egui::Ui,
        tabs: &[(Screen, &str)],
        subtitle: Option<&str>,
        actions: impl FnOnce(&mut egui::Ui),
    ) {
        let mut target: Option<Screen> = None;
        let current = self.screen;
        widgets::content_wide(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                egui::Frame::NONE
                    .fill(theme::BG_APP)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(CornerRadius::same(theme::RADIUS_MD))
                    .inner_margin(Margin::same(4))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for &(screen, label) in tabs {
                            if widgets::tab(ui, label, current == screen).clicked()
                                && current != screen
                            {
                                target = Some(screen);
                            }
                        }
                    });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::SPACE_SM;
                    actions(ui);
                });
            });
            if let Some(sub) = subtitle {
                ui.add_space(theme::SPACE_SM);
                ui.label(
                    egui::RichText::new(sub)
                        .size(theme::FONT_CAPTION)
                        .color(theme::TEXT_MUTED),
                );
            }
            ui.add_space(theme::SPACE_MD);
        });

        if let Some(screen) = target {
            self.navigate(screen);
        }
    }

    pub(crate) fn navigate(&mut self, screen: Screen) {
        let changed = self.screen != screen;
        self.screen = screen;
        if screen == Screen::Catalog {
            self.refresh_catalog();
        }
        // Keep cached review/health views visible while refreshing in the
        // background so clicking tabs never flashes blank or flickers empty states.
        if screen == Screen::Review && changed {
            self.request_review();
        }
        if screen == Screen::Health && changed {
            self.request_health();
        }
        if screen == Screen::Search {
            self.focus_search = true;
        }
    }

    /// A single quiet line at the bottom. It earns its space only by reporting
    /// work in flight and the size of the library.
    pub(super) fn status_bar(&mut self, ctx: &egui::Context) {
        let lang = self.ui_language;
        let stats = self.stats.clone();

        let running = self
            .jobs
            .iter()
            .find(|job| job.state == JobState::Running)
            .map(|job| {
                if job.total > 0 {
                    match lang {
                        i18n::UiLanguage::De => {
                            format!("{} · {}/{} Seiten", job.title, job.page, job.total)
                        }
                        i18n::UiLanguage::En => {
                            format!("{} · {}/{} pages", job.title, job.page, job.total)
                        }
                    }
                } else {
                    job.title.clone()
                }
            });

        let interactive = if !self.deleting_models.is_empty() {
            Some(
                t(
                    lang,
                    "Modell wird gelöscht · warte auf Bereinigung aktiver Suchen",
                    "Deleting model · waiting for search cleanup if needed",
                )
                .to_string(),
            )
        } else if self.search.is_slow_pending() {
            Some(
                if self.search.pending_uses_models() {
                    t(
                        lang,
                        "Suche läuft · Modell wird bei Bedarf im Hintergrund geladen",
                        "Searching · model loading runs in the background",
                    )
                } else {
                    t(lang, "Suche läuft…", "Searching…")
                }
                .to_string(),
            )
        } else if self.catalog_work.is_slow() {
            Some(self.catalog_work.message.clone())
        } else if self.vault_work.is_slow() {
            Some(self.vault_work.message.clone())
        } else {
            None
        };
        let left = running.or(interactive).or_else(|| {
            if stats.failed > 0 {
                Some(match lang {
                    i18n::UiLanguage::De => format!(
                        "{} · {} mit Hinweisen/Fehlern",
                        i18n::count_materials(lang, stats.total),
                        stats.failed
                    ),
                    i18n::UiLanguage::En => {
                        format!(
                            "{} materials · {} need attention",
                            stats.total, stats.failed
                        )
                    }
                })
            } else {
                None
            }
        });

        let Some(left) = left else {
            return;
        };

        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(24.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::BG_APP)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                let panel_rect = ui.clip_rect();
                ui.painter().hline(
                    panel_rect.x_range(),
                    panel_rect.top() + 0.5,
                    Stroke::new(1.0_f32, theme::BORDER),
                );
                ui.horizontal_centered(|ui| {
                    let busy = self.search.pending.is_some()
                        || self.catalog_work.pending.is_some()
                        || !self.deleting_models.is_empty()
                        || self.jobs.iter().any(|job| job.state == JobState::Running);
                    ui.label(
                        RichText::new(&left)
                            .size(theme::FONT_CAPTION)
                            .color(if busy {
                                theme::ACCENT
                            } else {
                                theme::TEXT_MUTED
                            }),
                    );
                });
            });
    }
}
