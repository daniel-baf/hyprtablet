//! Native GTK4/libadwaita window for mapping graphics tablets to monitors on Hyprland.

use adw::prelude::*;
use gtk::{gio, glib};
use hyprtablet::hyprland::{
    apply_output, get_current_output, is_hyprland_session, list_monitors, list_tablets,
    HyprlandError, Monitor, SystemHyprctl,
};
use std::cell::RefCell;
use std::rc::Rc;

const APP_ID: &str = "dev.hyprtablet.Hyprtablet";
const FULL_DESKTOP: &str = "full desktop / all monitors";

struct Window {
    window: adw::ApplicationWindow,
    toast_overlay: adw::ToastOverlay,
    status: gtk::Label,
    tablet_group: adw::PreferencesGroup,
    monitor_dropdown: gtk::DropDown,
    apply_button: gtk::Button,
    monitors: RefCell<Vec<Monitor>>,
    tablet_rows: RefCell<Vec<adw::ActionRow>>,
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

impl Window {
    fn build(app: &adw::Application) -> Rc<Self> {
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Hyprtablet")
            .default_width(520)
            .default_height(460)
            .build();

        let toolbar = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        toolbar.add_top_bar(&header);

        let refresh_button = gtk::Button::from_icon_name("view-refresh-symbolic");
        refresh_button.set_tooltip_text(Some("Refresh devices"));
        header.pack_end(&refresh_button);

        let toast_overlay = adw::ToastOverlay::new();
        toolbar.set_content(Some(&toast_overlay));

        let main_box = gtk::Box::new(gtk::Orientation::Vertical, 16);
        main_box.set_margin_top(20);
        main_box.set_margin_bottom(20);
        main_box.set_margin_start(20);
        main_box.set_margin_end(20);
        toast_overlay.set_child(Some(&main_box));

        let title = gtk::Label::new(Some("Map your tablet to a monitor"));
        title.add_css_class("title-2");
        title.set_halign(gtk::Align::Start);
        main_box.append(&title);

        let status = gtk::Label::new(None);
        status.set_wrap(true);
        status.set_halign(gtk::Align::Start);
        main_box.append(&status);

        let tablet_group = adw::PreferencesGroup::builder()
            .title("Detected Tablets")
            .build();
        main_box.append(&tablet_group);

        let monitor_group = adw::PreferencesGroup::builder()
            .title("Mapping Target")
            .build();
        main_box.append(&monitor_group);

        let monitor_dropdown = gtk::DropDown::new(None::<gio::ListModel>, gtk::Expression::NONE);
        monitor_dropdown.set_hexpand(true);
        let monitor_row = adw::ActionRow::builder().title("Output").build();
        monitor_row.add_suffix(&monitor_dropdown);
        monitor_row.set_activatable_widget(Some(&monitor_dropdown));
        monitor_group.add(&monitor_row);

        let apply_button = gtk::Button::with_label("Apply Mapping");
        apply_button.add_css_class("suggested-action");
        apply_button.set_halign(gtk::Align::End);
        main_box.append(&apply_button);

        window.set_content(Some(&toolbar));

        let this = Rc::new(Window {
            window,
            toast_overlay,
            status,
            tablet_group,
            monitor_dropdown,
            apply_button: apply_button.clone(),
            monitors: RefCell::new(Vec::new()),
            tablet_rows: RefCell::new(Vec::new()),
        });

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

        this.refresh();
        this
    }

    fn toast(&self, message: &str) {
        self.toast_overlay
            .add_toast(adw::Toast::builder().title(message).build());
    }

    fn refresh(&self) {
        self.apply_button.set_sensitive(false);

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
                get_current_output(&ctl)?,
            ))
        })();
        let (tablets, monitors, current_output) = match loaded {
            Ok(v) => v,
            Err(e) => {
                self.clear_tablet_rows();
                self.monitors.borrow_mut().clear();
                self.status.set_text(&e.to_string());
                self.monitor_dropdown
                    .set_model(Some(&gtk::StringList::new(&[])));
                self.apply_button.set_sensitive(false);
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

        let mut labels = vec![String::from("Full desktop / all monitors")];
        labels.extend(monitors.iter().map(Monitor::label));
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        self.monitor_dropdown
            .set_model(Some(&gtk::StringList::new(&refs)));

        let selected = monitors
            .iter()
            .position(|m| !current_output.is_empty() && m.name == current_output)
            .map_or(0, |i| i + 1);
        self.monitor_dropdown.set_selected(selected as u32);

        let mapping = if current_output.is_empty() {
            FULL_DESKTOP
        } else {
            &current_output
        };
        self.status.set_text(&format!("Current mapping: {mapping}"));
        self.apply_button.set_sensitive(!monitors.is_empty());
        *self.monitors.borrow_mut() = monitors;
    }

    fn on_apply_clicked(&self) {
        let selected = self.monitor_dropdown.selected();
        let output = {
            let monitors = self.monitors.borrow();
            if monitors.is_empty()
                || selected == gtk::INVALID_LIST_POSITION
                || selected as usize > monitors.len()
            {
                drop(monitors);
                let message = "Select a valid output before applying.";
                self.status.set_text(message);
                self.toast(message);
                return;
            }
            (selected != 0).then(|| monitors[selected as usize - 1].name.clone())
        };

        if let Err(e) = apply_output(&SystemHyprctl, output.as_deref()) {
            self.status.set_text(&e.to_string());
            self.toast(&e.to_string());
            return;
        }

        let label = output.as_deref().unwrap_or(FULL_DESKTOP);
        self.toast(&format!("Mapped tablet to {label}"));
        self.refresh();
    }

    fn add_tablet_row(&self, title: &str, subtitle: &str) {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle(subtitle)
            .build();
        self.tablet_group.add(&row);
        self.tablet_rows.borrow_mut().push(row);
    }

    fn clear_tablet_rows(&self) {
        for row in self.tablet_rows.borrow_mut().drain(..) {
            self.tablet_group.remove(&row);
        }
    }
}
