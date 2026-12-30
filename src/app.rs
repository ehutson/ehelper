//! The window: switches between the features and passes requests between them.

use std::process::Command;

use eframe::egui;

use crate::calculators::ui::{CalculatorsPage, SaveRequest};
use crate::identify::ui::IdentifyPage;
use crate::inventory::Stock;
use crate::inventory::ui::InventoryPage;
use crate::markdown;
use crate::notice::Notice;
use crate::parts::ui::PartsPage;
use crate::projects::ui::{Event, ProjectsPage};
use crate::projects::{Draft, Store, StoreError};
use crate::updates::own::PROGRAM;
use crate::updates::ui::UpdatesPage;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Projects,
    Calculators,
    Parts,
    Identify,
    Inventory,
    Updates,
}

pub struct App {
    store: Store,
    page: Page,
    projects: ProjectsPage,
    calculators: CalculatorsPage,
    parts: PartsPage,
    identify: IdentifyPage,
    inventory: InventoryPage,
    stock: Stock,
    updates: UpdatesPage,
    notice: Option<Notice>,
}

impl App {
    pub fn new(
        store: Store,
        updates: UpdatesPage,
        ctx: &egui::Context,
    ) -> Result<Self, StoreError> {
        egui_extras::install_image_loaders(ctx);
        ctx.set_fonts(markdown::theme::fonts());
        ctx.all_styles_mut(|style| {
            for font in style.text_styles.values_mut() {
                font.size *= 1.12;
            }
            style.spacing.button_padding = egui::vec2(8.0, 3.0);
        });
        // egui's own dark theme draws labels in a grey that is hard to read.
        ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.visuals.widgets.noninteractive.fg_stroke.color = egui::Color32::from_gray(205);
        });
        // The inventory is read with the help of the part lookup, so that comes first.
        let parts = PartsPage::new(store.part_changes()?);
        Ok(Self {
            projects: ProjectsPage::new(&store)?,
            stock: store.stock()?,
            store,
            page: Page::Projects,
            calculators: CalculatorsPage::default(),
            parts,
            identify: IdentifyPage::default(),
            inventory: InventoryPage::default(),
            updates,
            notice: None,
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.updates.update(ui.ctx());
        let updates = self.updates.title();
        egui::Panel::top("pages").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (page, name) in [
                    (Page::Projects, "Projects"),
                    (Page::Calculators, "Calculators"),
                    (Page::Parts, "Look up parts"),
                    (Page::Identify, "Identify parts"),
                    (Page::Inventory, "My parts"),
                    (Page::Updates, &updates),
                ] {
                    if ui.selectable_label(self.page == page, name).clicked() {
                        // The file's own page shows any problem, so stay on it.
                        if self.projects.flush() {
                            self.page = page;
                            self.inventory.left();
                        }
                    }
                }
            });
            ui.add_space(4.0);
        });
        self.show_notice(ui);

        match self.page {
            Page::Projects => {
                for event in self.projects.show(ui, &self.store, &mut self.stock) {
                    self.handle(event);
                }
            }
            Page::Calculators => {
                let projects: Vec<_> = self
                    .projects
                    .projects()
                    .iter()
                    .map(|p| (p.id, p.name.as_str()))
                    .collect();
                if let Some(request) = self.calculators.show(ui, &projects) {
                    self.save(&request);
                }
            }
            Page::Parts => self.parts.show(ui, &mut self.stock),
            Page::Identify => self.identify.show(ui, &mut self.stock),
            Page::Inventory => {
                if let Some(part) = self.inventory.show(ui, &mut self.stock) {
                    self.parts.open(part);
                    self.page = Page::Parts;
                    self.inventory.left();
                }
            }
            Page::Updates => self.updates.show(ui),
        }
        if let Some(problem) = self.stock.take_problem() {
            self.notice = Some(Notice::Problem(problem));
        }
    }

    /// Keeps the window open while a file can't be saved.
    fn guard_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.projects.flush() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.updates.cancel_restart();
            self.page = Page::Projects;
            self.notice = Some(Notice::Problem(
                "The open file isn't saved yet. Settle that before closing.".to_owned(),
            ));
        }
    }

    fn show_notice(&mut self, ui: &mut egui::Ui) {
        let Some(notice) = &self.notice else {
            return;
        };
        let dismissed = egui::Panel::bottom("notice")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    match notice {
                        Notice::Done(text) => ui.label(text),
                        Notice::Problem(text) => {
                            ui.colored_label(ui.visuals().error_fg_color, text)
                        }
                    };
                    ui.button("Dismiss").clicked()
                })
                .inner
            })
            .inner;
        if dismissed {
            self.notice = None;
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Notice(notice) => self.notice = Some(notice),
            Event::ProjectOpened(id) => self.calculators.save_to(id),
            Event::CalculationDeleted => self.calculators.forget_saved(),
            Event::OpenCalculation(saved) => {
                if let Some(calculator) = crate::calculators::find(&saved.calculator) {
                    self.calculators.open_saved(
                        calculator,
                        &saved.inputs,
                        saved.id,
                        &saved.title,
                        saved.project_id,
                    );
                    self.page = Page::Calculators;
                }
            }
        }
    }

    fn save(&mut self, request: &SaveRequest) {
        self.notice = Some(match self.store_calculation(request) {
            Ok(()) => Notice::Done(format!("Saved “{}”", request.title)),
            Err(error) => Notice::problem(error),
        });
    }

    fn store_calculation(&mut self, request: &SaveRequest) -> Result<(), StoreError> {
        let draft = Draft {
            calculator: request.calculator,
            title: &request.title,
            inputs: &request.inputs,
            results: &request.results,
        };
        let updated = match request.replace {
            Some(id) => self.store.update_calculation(id, &draft)?,
            None => false,
        };
        if !updated {
            let id = self.store.save_calculation(request.project_id, &draft)?;
            self.calculators.saved_as(id);
        }
        self.projects.refresh_calculations(&self.store)
    }
}

impl eframe::App for App {
    /// Unlike [`Self::ui`], this also runs while the window is minimized.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.guard_close(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.updates.wants_restart()
            && let Err(error) = Command::new(PROGRAM).spawn()
        {
            eprintln!("Can't start {PROGRAM}: {error}");
        }
    }
}
