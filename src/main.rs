//! Native GTK4/libadwaita window for mapping graphics tablets to monitors on Hyprland.

use adw::prelude::*;
use gtk::{cairo, gdk, gio, glib};
use hyprtablet::hyprland::{
    apply_mapping, get_current_mapping, is_hyprland_session, list_monitors, list_tablets,
    HyprlandError, Mapping, Monitor, SystemHyprctl,
};
use hyprtablet::layout::{
    bounding_box, effective_rect, fit_to_canvas, hit_test, mapping_for_selection,
    selection_for_mapping, Fit, Rect,
};
use hyprtablet::opentabletdriver::{apply_shortcuts, select_driver_tablet, SystemOtd};
use hyprtablet::settings::{
    load_settings, save_settings, settings_path, AppSettings, CLEAR_SHORTCUTS, DESKTOP_SHORTCUTS,
    DRAWING_SHORTCUTS,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const APP_ID: &str = "dev.hyprtablet.Hyprtablet";
const FULL_DESKTOP: &str = "full desktop / all monitors";
const CANVAS_PADDING: f64 = 16.0;
const HINT: &str = "Click monitors to select; select several to span them.";

struct Window {
    window: adw::ApplicationWindow,
    toast_overlay: adw::ToastOverlay,
    status: gtk::Label,
    tablet_group: adw::PreferencesGroup,
    canvas: gtk::DrawingArea,
    monitor_group: adw::PreferencesGroup,
    apply_button: gtk::Button,
    full_button: gtk::Button,
    monitors: RefCell<Vec<Monitor>>,
    /// Monitors currently chosen in the UI.
    selected: RefCell<Vec<bool>>,
    /// What the tablet is mapped to right now.
    current: RefCell<Mapping>,
    hover: Cell<Option<usize>>,
    tablet_rows: RefCell<Vec<adw::ActionRow>>,
    monitor_rows: RefCell<Vec<(adw::ActionRow, gtk::CheckButton)>>,
    /// Set while widgets are updated from state, so handlers do not echo back.
    updating: Cell<bool>,
    driver_row: adw::ActionRow,
    expresskey_rows: Vec<adw::EntryRow>,
    expresskeys_button: gtk::Button,
    /// The tablet OpenTabletDriver drives, when it is ready.
    driver_tablet: RefCell<Option<String>>,
}

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(APP_ID).build();
    let quit = gio::SimpleAction::new("quit", None);
    quit.connect_activate(glib::clone!(
        #[weak]
        app,
        move |_, _| app.quit()
    ));
    app.add_action(&quit);
    app.set_accels_for_action("app.quit", &["<primary>q"]);
    app.connect_activate(|app| {
        // The window state is kept alive by its own signal handlers.
        let window = app
            .active_window()
            .unwrap_or_else(|| Window::build(app).window.clone().upcast());
        window.present();
    });
    app.run()
}

fn rgba(c: &gdk::RGBA, alpha: f64) -> (f64, f64, f64, f64) {
    (
        c.red() as f64,
        c.green() as f64,
        c.blue() as f64,
        c.alpha() as f64 * alpha,
    )
}

fn rounded_rect(cr: &cairo::Context, r: Rect, radius: f64) {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0);
    let pi = std::f64::consts::PI;
    cr.new_sub_path();
    cr.arc(r.x + r.w - rad, r.y + rad, rad, -pi / 2.0, 0.0);
    cr.arc(r.x + r.w - rad, r.y + r.h - rad, rad, 0.0, pi / 2.0);
    cr.arc(r.x + rad, r.y + r.h - rad, rad, pi / 2.0, pi);
    cr.arc(r.x + rad, r.y + rad, rad, pi, 3.0 * pi / 2.0);
    cr.close_path();
}

fn centered_text(cr: &cairo::Context, text: &str, cx: f64, y: f64) {
    if let Ok(ext) = cr.text_extents(text) {
        cr.move_to(cx - ext.width() / 2.0 - ext.x_bearing(), y);
        let _ = cr.show_text(text);
    }
}

impl Window {
    fn build(app: &adw::Application) -> Rc<Self> {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Hyprtablet")
            .default_width(560)
            .default_height(720)
            .build();

        let toolbar = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        toolbar.add_top_bar(&header);

        let refresh_button = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh_button.set_tooltip_text(Some("Refresh devices"));
        header.pack_end(&refresh_button);

        let toast_overlay = adw::ToastOverlay::new();
        toolbar.set_content(Some(&toast_overlay));

        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        toast_overlay.set_child(Some(&scrolled));

        let main_box = gtk::Box::new(gtk::Orientation::Vertical, 16);
        main_box.set_margin_top(20);
        main_box.set_margin_bottom(20);
        main_box.set_margin_start(20);
        main_box.set_margin_end(20);
        scrolled.set_child(Some(&main_box));

        let title = gtk::Label::new(Some("Map your tablet to a monitor"));
        title.add_css_class("title-2");
        title.set_halign(gtk::Align::Start);
        main_box.append(&title);

        let status = gtk::Label::new(None);
        status.set_wrap(true);
        status.set_halign(gtk::Align::Start);
        main_box.append(&status);

        let hint = gtk::Label::new(Some(HINT));
        hint.add_css_class("dim-label");
        hint.set_wrap(true);
        hint.set_halign(gtk::Align::Start);
        main_box.append(&hint);

        let canvas = gtk::DrawingArea::new();
        canvas.set_content_height(240);
        canvas.set_hexpand(true);
        canvas.add_css_class("card");
        canvas.update_property(&[
            gtk::accessible::Property::Label("Monitor layout"),
            gtk::accessible::Property::Description(
                "Visual layout of connected monitors. Use the monitor list below to select them with the keyboard.",
            ),
        ]);
        main_box.append(&canvas);

        let monitor_group = adw::PreferencesGroup::builder()
            .title("Monitors")
            .description("Selected monitors become the tablet's mapping target")
            .build();
        main_box.append(&monitor_group);

        let tablet_group = adw::PreferencesGroup::builder()
            .title("Detected Tablets")
            .build();
        main_box.append(&tablet_group);

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        buttons.set_halign(gtk::Align::End);
        let full_button = gtk::Button::with_label("Full Desktop");
        full_button.set_tooltip_text(Some("Deselect all monitors; Apply then clears the mapping"));
        let apply_button = gtk::Button::with_label("Apply Mapping");
        apply_button.add_css_class("suggested-action");
        buttons.append(&full_button);
        buttons.append(&apply_button);
        main_box.append(&buttons);

        let expresskey_group = adw::PreferencesGroup::builder()
            .title("ExpressKeys")
            .description("Four buttons. Your shortcuts. Empty fields disable a button.")
            .build();
        main_box.append(&expresskey_group);

        let driver_row = adw::ActionRow::builder()
            .title("OpenTabletDriver")
            .subtitle_lines(3)
            .build();
        expresskey_group.add(&driver_row);

        let preset_row = adw::ActionRow::builder()
            .title("Load a preset")
            .subtitle("A starting point; every field stays editable.")
            .build();
        let preset_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        preset_box.set_valign(gtk::Align::Center);
        preset_row.add_suffix(&preset_box);
        expresskey_group.add(&preset_row);

        let saved = load_settings(&settings_path());
        let expresskey_rows: Vec<adw::EntryRow> = saved
            .expresskeys
            .iter()
            .enumerate()
            .map(|(i, shortcut)| {
                let row = adw::EntryRow::builder()
                    .title(format!("ExpressKey {:02}", i + 1))
                    .text(shortcut)
                    .tooltip_text("Examples: Control+Z, Control+Shift+Z, B, Super+1")
                    .build();
                row.set_max_length(128);
                expresskey_group.add(&row);
                row
            })
            .collect();

        let shortcut_help = gtk::Label::new(Some(
            "Use + between keys. Empty disables the button. Examples: Control+Z · Control+Shift+Z · Super+1",
        ));
        shortcut_help.add_css_class("dim-label");
        shortcut_help.set_wrap(true);
        shortcut_help.set_halign(gtk::Align::Start);
        main_box.append(&shortcut_help);

        let expresskeys_button = gtk::Button::with_label("Save & Apply ExpressKeys");
        expresskeys_button.add_css_class("suggested-action");
        expresskeys_button.set_halign(gtk::Align::End);
        main_box.append(&expresskeys_button);

        window.set_content(Some(&toolbar));

        let this = Rc::new(Window {
            window,
            toast_overlay,
            status,
            tablet_group,
            canvas: canvas.clone(),
            monitor_group,
            apply_button: apply_button.clone(),
            full_button: full_button.clone(),
            monitors: RefCell::new(Vec::new()),
            selected: RefCell::new(Vec::new()),
            current: RefCell::new(Mapping::Full),
            hover: Cell::new(None),
            tablet_rows: RefCell::new(Vec::new()),
            monitor_rows: RefCell::new(Vec::new()),
            updating: Cell::new(false),
            driver_row,
            expresskey_rows,
            expresskeys_button: expresskeys_button.clone(),
            driver_tablet: RefCell::new(None),
        });

        for (label, shortcuts) in [
            ("Drawing", DRAWING_SHORTCUTS),
            ("Desktop", DESKTOP_SHORTCUTS),
            ("Clear", CLEAR_SHORTCUTS),
        ] {
            let button = gtk::Button::with_label(label);
            button.connect_clicked(glib::clone!(
                #[strong]
                this,
                move |_| this.set_expresskeys(&shortcuts)
            ));
            preset_box.append(&button);
        }
        expresskeys_button.connect_clicked(glib::clone!(
            #[strong]
            this,
            move |_| this.on_apply_expresskeys_clicked()
        ));

        canvas.set_draw_func(glib::clone!(
            #[strong]
            this,
            move |area, cr, w, h| this.draw(area, cr, w as f64, h as f64)
        ));

        let click = gtk::GestureClick::new();
        click.connect_pressed(glib::clone!(
            #[strong]
            this,
            move |_, _, x, y| {
                if let Some(i) = this.hit(x, y) {
                    let now = !this.selected.borrow()[i];
                    this.set_selected(i, now);
                }
            }
        ));
        canvas.add_controller(click);

        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(
            #[strong]
            this,
            move |_, x, y| {
                let hit = this.hit(x, y);
                if hit != this.hover.get() {
                    this.hover.set(hit);
                    this.canvas
                        .set_cursor_from_name(hit.map(|_| "pointer").or(None));
                    this.canvas.queue_draw();
                }
            }
        ));
        motion.connect_leave(glib::clone!(
            #[strong]
            this,
            move |_| {
                this.hover.set(None);
                this.canvas.set_cursor_from_name(None);
                this.canvas.queue_draw();
            }
        ));
        canvas.add_controller(motion);

        // Repaint when the theme or accent colour changes.
        let style = adw::StyleManager::default();
        for prop in ["dark", "accent-color"] {
            style.connect_notify_local(
                Some(prop),
                glib::clone!(
                    #[weak]
                    canvas,
                    move |_, _| canvas.queue_draw()
                ),
            );
        }

        refresh_button.connect_clicked(glib::clone!(
            #[strong]
            this,
            move |_| this.refresh()
        ));
        apply_button.connect_clicked(glib::clone!(
            #[strong]
            this,
            move |_| this.on_apply_clicked()
        ));
        full_button.connect_clicked(glib::clone!(
            #[strong]
            this,
            move |_| {
                let n = this.selected.borrow().len();
                *this.selected.borrow_mut() = vec![false; n];
                this.sync_after_selection();
            }
        ));

        this.refresh();
        this
    }

    fn toast(&self, message: &str) {
        self.toast_overlay
            .add_toast(adw::Toast::builder().title(message).build());
    }

    fn canvas_fit(&self, w: f64, h: f64) -> Option<(Vec<Rect>, Fit)> {
        let rects: Vec<Rect> = self.monitors.borrow().iter().map(effective_rect).collect();
        let b = bounding_box(&rects)?;
        Some((rects, fit_to_canvas(b, w, h, CANVAS_PADDING)))
    }

    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let (rects, fit) =
            self.canvas_fit(self.canvas.width() as f64, self.canvas.height() as f64)?;
        hit_test(&rects, &fit, x, y)
    }

    fn draw(&self, area: &gtk::DrawingArea, cr: &cairo::Context, w: f64, h: f64) {
        let Some((rects, fit)) = self.canvas_fit(w, h) else {
            return;
        };
        let fg = area.color();
        let accent = adw::StyleManager::default().accent_color_rgba();
        let monitors = self.monitors.borrow();
        let selected = self.selected.borrow();
        let current = selection_for_mapping(&monitors, &self.current.borrow());

        cr.select_font_face(
            "sans-serif",
            cairo::FontSlant::Normal,
            cairo::FontWeight::Bold,
        );
        for (i, (m, r)) in monitors.iter().zip(&rects).enumerate() {
            let c = fit.to_canvas(*r);
            let c = Rect {
                x: c.x + 1.5,
                y: c.y + 1.5,
                w: (c.w - 3.0).max(1.0),
                h: (c.h - 3.0).max(1.0),
            };
            let sel = selected.get(i).copied().unwrap_or(false);
            let hov = self.hover.get() == Some(i);

            rounded_rect(cr, c, 6.0);
            let (fill, stroke, width) = if sel {
                (rgba(&accent, 0.35), rgba(&accent, 1.0), 2.5)
            } else if hov {
                (rgba(&fg, 0.16), rgba(&fg, 0.55), 1.5)
            } else {
                (rgba(&fg, 0.06), rgba(&fg, 0.35), 1.5)
            };
            cr.set_source_rgba(fill.0, fill.1, fill.2, fill.3);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(stroke.0, stroke.1, stroke.2, stroke.3);
            cr.set_line_width(width);
            let _ = cr.stroke();

            // Labels, clipped to the monitor so they never spill into neighbours.
            let _ = cr.save();
            rounded_rect(cr, c, 6.0);
            cr.clip();
            let size = (c.h / 5.0).clamp(8.0, 15.0);
            cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 1.0);
            cr.set_font_size(size);
            let cx = c.x + c.w / 2.0;
            let cy = c.y + c.h / 2.0;
            if c.h >= 34.0 && c.w >= 60.0 {
                centered_text(cr, &m.name, cx, cy - 1.0);
                cr.select_font_face(
                    "sans-serif",
                    cairo::FontSlant::Normal,
                    cairo::FontWeight::Normal,
                );
                cr.set_font_size((size - 2.0).max(8.0));
                cr.set_source_rgba(fg.red() as f64, fg.green() as f64, fg.blue() as f64, 0.75);
                let res = format!("{}x{}", m.width, m.height);
                centered_text(cr, &res, cx, cy + size + 1.0);
                cr.select_font_face(
                    "sans-serif",
                    cairo::FontSlant::Normal,
                    cairo::FontWeight::Bold,
                );
            } else {
                centered_text(cr, &m.name, cx, cy + size / 3.0);
            }
            let _ = cr.restore();

            // Badge on the monitor the tablet is mapped to now.
            if current.get(i).copied().unwrap_or(false) && c.w >= 40.0 && c.h >= 24.0 {
                let label = "Tablet";
                cr.set_font_size(10.0);
                let tw = cr.text_extents(label).map(|e| e.width()).unwrap_or(30.0);
                let badge = Rect {
                    x: c.x + c.w - tw - 18.0,
                    y: c.y + 5.0,
                    w: tw + 12.0,
                    h: 16.0,
                };
                rounded_rect(cr, badge, 8.0);
                cr.set_source_rgba(
                    accent.red() as f64,
                    accent.green() as f64,
                    accent.blue() as f64,
                    1.0,
                );
                let _ = cr.fill();
                cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
                centered_text(cr, label, badge.x + badge.w / 2.0, badge.y + 12.0);
            }
        }
    }

    fn set_selected(&self, index: usize, value: bool) {
        if let Some(s) = self.selected.borrow_mut().get_mut(index) {
            *s = value;
        }
        self.sync_after_selection();
    }

    /// Pushes the selection state to the check rows, the canvas and the buttons.
    fn sync_after_selection(&self) {
        self.updating.set(true);
        for ((_, check), sel) in self
            .monitor_rows
            .borrow()
            .iter()
            .zip(&*self.selected.borrow())
        {
            check.set_active(*sel);
        }
        self.updating.set(false);
        self.canvas.queue_draw();
        self.update_buttons();
    }

    fn target_mapping(&self) -> Mapping {
        mapping_for_selection(&self.monitors.borrow(), &self.selected.borrow())
    }

    fn update_buttons(&self) {
        let any = self.selected.borrow().iter().any(|s| *s);
        let has_monitors = !self.monitors.borrow().is_empty();
        self.apply_button
            .set_sensitive(has_monitors && self.target_mapping() != *self.current.borrow());
        self.full_button.set_sensitive(has_monitors && any);
    }

    fn describe(mapping: &Mapping) -> String {
        match mapping {
            Mapping::Full => FULL_DESKTOP.to_string(),
            Mapping::Output(name) => name.clone(),
            Mapping::Region(r) => format!("region {}x{} at {},{}", r.w, r.h, r.x, r.y),
        }
    }

    fn refresh(self: &Rc<Self>) {
        self.apply_button.set_sensitive(false);
        self.full_button.set_sensitive(false);
        self.refresh_driver();

        if !is_hyprland_session() {
            self.status.set_text(
                "This does not look like a Hyprland session. hyprctl may still work if \
                 HYPRLAND_INSTANCE_SIGNATURE is available elsewhere.",
            );
        }

        let ctl = SystemHyprctl;
        let loaded = (|| -> Result<_, HyprlandError> {
            Ok((
                list_tablets(&ctl)?,
                list_monitors(&ctl)?,
                get_current_mapping(&ctl)?,
            ))
        })();
        let (tablets, monitors, current) = match loaded {
            Ok(v) => v,
            Err(e) => {
                self.clear_tablet_rows();
                self.clear_monitor_rows();
                self.monitors.borrow_mut().clear();
                self.selected.borrow_mut().clear();
                self.status.set_text(&e.to_string());
                self.canvas.queue_draw();
                return;
            }
        };

        self.clear_tablet_rows();
        if tablets.is_empty() {
            self.add_tablet_row("No tablets detected", "Connect a tablet and refresh.");
        }
        for t in &tablets {
            self.add_tablet_row(&t.name, &t.kind);
        }

        *self.selected.borrow_mut() = selection_for_mapping(&monitors, &current);
        self.status
            .set_text(&format!("Current mapping: {}", Self::describe(&current)));
        *self.current.borrow_mut() = current;
        *self.monitors.borrow_mut() = monitors;
        self.hover.set(None);
        self.rebuild_monitor_rows();
        self.sync_after_selection();
    }

    fn rebuild_monitor_rows(self: &Rc<Self>) {
        self.clear_monitor_rows();
        let monitors = self.monitors.borrow().clone();
        for (i, m) in monitors.iter().enumerate() {
            let check = gtk::CheckButton::new();
            check.set_valign(gtk::Align::Center);
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&m.name))
                .subtitle(glib::markup_escape_text(&m.label()))
                .build();
            row.add_prefix(&check);
            row.set_activatable_widget(Some(&check));
            let me = Rc::downgrade(self);
            check.connect_toggled(move |c| {
                if let Some(w) = me.upgrade() {
                    if !w.updating.get() {
                        w.set_selected(i, c.is_active());
                    }
                }
            });
            self.monitor_group.add(&row);
            self.monitor_rows.borrow_mut().push((row, check));
        }
    }

    fn on_apply_clicked(self: &Rc<Self>) {
        let target = self.target_mapping();
        if let Err(e) = apply_mapping(&SystemHyprctl, &target) {
            self.status.set_text(&e.to_string());
            self.toast(&e.to_string());
            return;
        }
        self.toast(&format!("Mapped tablet to {}", Self::describe(&target)));
        self.refresh();
    }

    fn refresh_driver(&self) {
        *self.driver_tablet.borrow_mut() = None;
        self.expresskeys_button.set_sensitive(false);
        match select_driver_tablet(&SystemOtd) {
            Ok(tablet) => {
                self.driver_row.set_title("OpenTabletDriver ready");
                self.driver_row
                    .set_subtitle(&glib::markup_escape_text(&format!(
                        "{tablet} · Only the first four auxiliary bindings will be changed."
                    )));
                *self.driver_tablet.borrow_mut() = Some(tablet);
                self.expresskeys_button.set_sensitive(true);
            }
            Err(e) => {
                self.driver_row.set_title("OpenTabletDriver unavailable");
                self.driver_row
                    .set_subtitle(&glib::markup_escape_text(&e.to_string()));
            }
        }
    }

    fn set_expresskeys<S: AsRef<str>>(&self, shortcuts: &[S]) {
        for (row, shortcut) in self.expresskey_rows.iter().zip(shortcuts) {
            row.set_text(shortcut.as_ref());
        }
    }

    fn on_apply_expresskeys_clicked(&self) {
        let Some(tablet) = self.driver_tablet.borrow().clone() else {
            self.show_message("OpenTabletDriver is not ready.");
            return;
        };
        let typed: Vec<String> = self
            .expresskey_rows
            .iter()
            .map(|row| row.text().to_string())
            .collect();
        let applied = apply_shortcuts(&SystemOtd, &tablet, &typed).and_then(|_| {
            let settings = AppSettings {
                expresskeys: hyprtablet::opentabletdriver::normalize_shortcuts(&typed)?,
            };
            save_settings(&settings, &settings_path())?;
            Ok(settings)
        });
        match applied {
            Ok(settings) => {
                self.set_expresskeys(&settings.expresskeys);
                self.toast("ExpressKeys saved and applied");
            }
            Err(e) => self.show_message(&e.to_string()),
        }
    }

    fn show_message(&self, message: &str) {
        self.status.set_text(message);
        self.toast(message);
    }

    fn add_tablet_row(&self, title: &str, subtitle: &str) {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(title))
            .subtitle(glib::markup_escape_text(subtitle))
            .build();
        self.tablet_group.add(&row);
        self.tablet_rows.borrow_mut().push(row);
    }

    fn clear_tablet_rows(&self) {
        for row in self.tablet_rows.borrow_mut().drain(..) {
            self.tablet_group.remove(&row);
        }
    }

    fn clear_monitor_rows(&self) {
        for (row, _) in self.monitor_rows.borrow_mut().drain(..) {
            self.monitor_group.remove(&row);
        }
    }
}
