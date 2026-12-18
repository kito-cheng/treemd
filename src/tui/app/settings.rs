//! The settings panel: a few settings, each changed in place and saved to
//! the config file at once.

use super::*;

/// A row of the settings panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    OutlineSide,
    OutlineWidth,
    RememberWidth,
    HeadingMarkers,
    ConfirmQuit,
    Theme,
}

impl Setting {
    /// Every setting, in the order the panel lists them.
    pub const ALL: [Setting; 6] = [
        Setting::OutlineSide,
        Setting::OutlineWidth,
        Setting::RememberWidth,
        Setting::HeadingMarkers,
        Setting::ConfirmQuit,
        Setting::Theme,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Setting::OutlineSide => "Outline side",
            Setting::OutlineWidth => "Outline width",
            Setting::RememberWidth => "Remember width",
            Setting::HeadingMarkers => "Heading markers",
            Setting::ConfirmQuit => "Confirm quit",
            Setting::Theme => "Theme",
        }
    }

    /// What the setting does, shown under the list while it is selected.
    pub fn about(self) -> &'static str {
        match self {
            Setting::OutlineSide => "Which side of the content the outline is on",
            Setting::OutlineWidth => "Share of the screen, 10% to 80%",
            Setting::RememberWidth => "Save the width when a drag or [ / ] changes it",
            Setting::HeadingMarkers => "The # level markers in the outline",
            Setting::ConfirmQuit => "Ask before q quits",
            Setting::Theme => "Opens the theme picker",
        }
    }
}

/// `width` moved to the next multiple of 5 up or down, within what the
/// config takes.
fn step_width(width: u16, up: bool) -> u16 {
    let width = if up {
        (width / 5 + 1) * 5
    } else {
        width.saturating_sub(1) / 5 * 5
    };
    crate::config::clamp_outline_width(width)
}

impl App {
    /// Open the settings panel, or close it when it is open.
    pub fn toggle_settings(&mut self) {
        if self.overlay == Some(Overlay::Settings) {
            self.overlay = None;
        } else {
            self.settings_selected = 0;
            self.overlay = Some(Overlay::Settings);
        }
    }

    /// The setting the panel has selected.
    pub fn selected_setting(&self) -> Setting {
        Setting::ALL[self.settings_selected.min(Setting::ALL.len() - 1)]
    }

    /// Move the panel's selection by `step`, stopping at either end.
    pub fn step_settings(&mut self, step: isize) {
        self.settings_selected = self
            .settings_selected
            .saturating_add_signed(step)
            .min(Setting::ALL.len() - 1);
    }

    /// The value of `setting` as the panel shows it.
    pub fn setting_value(&self, setting: Setting) -> String {
        let on_off = |on: bool| if on { "on" } else { "off" }.to_string();
        match setting {
            Setting::OutlineSide => if self.outline_on_right {
                "right"
            } else {
                "left"
            }
            .to_string(),
            Setting::OutlineWidth => format!("{}%", self.outline_width),
            Setting::RememberWidth => on_off(self.config.ui.remember_outline_width),
            Setting::HeadingMarkers => on_off(self.show_heading_markers),
            Setting::ConfirmQuit => on_off(self.config.ui.confirm_quit),
            Setting::Theme => self.current_theme.display_name().to_string(),
        }
    }

    /// Change the selected setting one step, `forward` or back, and save
    /// it. Only the setting changed is written: nothing else in the config
    /// differs from what was last saved.
    pub fn change_setting(&mut self, forward: bool) -> ActionResult {
        let setting = self.selected_setting();
        match setting {
            Setting::OutlineSide => {
                self.outline_on_right = !self.outline_on_right;
                self.config.ui.outline_side = self.setting_value(setting);
            }
            Setting::OutlineWidth => {
                self.outline_width = step_width(self.outline_width, forward);
                self.save_outline_width();
                return ActionResult::Continue;
            }
            Setting::RememberWidth => {
                let ui = &mut self.config.ui;
                ui.remember_outline_width = !ui.remember_outline_width;
            }
            Setting::ConfirmQuit => {
                let ui = &mut self.config.ui;
                ui.confirm_quit = !ui.confirm_quit;
            }
            Setting::HeadingMarkers => {
                self.show_heading_markers = !self.show_heading_markers;
                self.config.ui.outline_heading_markers = self.show_heading_markers;
            }
            Setting::Theme => {
                self.toggle_theme_picker();
                self.theme_picker_from_settings = true;
                return ActionResult::Continue;
            }
        }
        match self.config.save() {
            Ok(()) => self.set_status_message(&format!(
                "\u{2713} {}: {}, saved to config",
                setting.label(),
                self.setting_value(setting)
            )),
            Err(e) => self.set_status_message(&format!("\u{2717} Failed to save: {}", e)),
        }
        // Pictures drawn straight to the terminal stay where they were
        // when the panes swap sides, until the screen is cleared.
        if setting == Setting::OutlineSide {
            ActionResult::Redraw
        } else {
            ActionResult::Continue
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::terminal_compat::ColorMode;

    fn app_with_config(path: &std::path::Path) -> App {
        App::new(
            crate::parser::parse_markdown("# A\n\ntext\n\n## B\n"),
            "t.md".into(),
            PathBuf::from("t.md"),
            Config::load_from_path(path),
            ColorMode::Rgb,
            false,
        )
    }

    fn select(app: &mut App, setting: Setting) {
        app.settings_selected = Setting::ALL.iter().position(|s| *s == setting).unwrap();
    }

    #[test]
    fn the_width_steps_by_five_within_the_config_range() {
        assert_eq!(step_width(30, true), 35);
        assert_eq!(step_width(33, true), 35);
        assert_eq!(step_width(33, false), 30);
        assert_eq!(step_width(30, false), 25);
        assert_eq!(step_width(80, true), 80);
        assert_eq!(step_width(10, false), 10);
        assert_eq!(step_width(95, false), 80);
    }

    /// `S` opens the panel, its keys move and change, and `S`, `q` or Esc
    /// close it.
    #[test]
    fn the_panel_opens_and_closes_with_its_keys() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_config(&dir.path().join("config.toml"));
        let key = |app: &mut App, code| {
            let action = app.get_action_for_key(code, KeyModifiers::NONE).unwrap();
            app.execute_action(action)
        };
        for close in [KeyCode::Char('S'), KeyCode::Char('q'), KeyCode::Esc] {
            key(&mut app, KeyCode::Char('S'));
            assert_eq!(app.overlay, Some(Overlay::Settings));
            assert_eq!(app.current_keybinding_mode(), KeybindingMode::Settings);
            key(&mut app, KeyCode::Char('j'));
            assert_eq!(app.selected_setting(), Setting::OutlineWidth);
            key(&mut app, close);
            assert_eq!(app.overlay, None, "{close:?}");
        }
    }

    /// Each change is made and saved at once, and only that setting is
    /// written. A width changed for the run alone is not saved with it.
    #[test]
    fn each_change_is_saved_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "# mine\n[ui]\noutline_width = 25\n").unwrap();
        let mut app = app_with_config(&path);
        // `]` over a custom width is for this run only.
        let _ = app.execute_action(Action::OutlineWidthIncrease);
        assert_eq!(app.outline_width, 40);

        app.toggle_settings();
        select(&mut app, Setting::OutlineSide);
        assert!(matches!(
            app.execute_action(Action::SettingsIncrease),
            ActionResult::Redraw
        ));
        assert!(app.outline_on_right);
        select(&mut app, Setting::RememberWidth);
        let _ = app.execute_action(Action::SettingsDecrease);
        select(&mut app, Setting::HeadingMarkers);
        let _ = app.execute_action(Action::SettingsIncrease);
        assert!(!app.show_heading_markers);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# mine\n[ui]\noutline_width = 25\noutline_side = \"right\"\n\
             remember_outline_width = true\noutline_heading_markers = false\n"
        );

        select(&mut app, Setting::OutlineWidth);
        let _ = app.execute_action(Action::SettingsDecrease);
        assert_eq!(app.outline_width, 35);
        let loaded = Config::load_from_path(&path);
        assert_eq!(loaded.ui.outline_width, 35);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        assert_eq!(app.overlay, Some(Overlay::Settings), "still open");
    }

    /// With `confirm_quit`, `q` asks first: `n` stays, a second `q` or `y`
    /// quits. The panel's row turns it on and saves it.
    #[test]
    fn confirm_quit_asks_before_q_quits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut app = app_with_config(&path);
        let key = |app: &mut App, code| {
            let action = app.get_action_for_key(code, KeyModifiers::NONE).unwrap();
            app.execute_action(action)
        };
        assert!(matches!(
            key(&mut app, KeyCode::Char('q')),
            ActionResult::Quit
        ));

        app.toggle_settings();
        select(&mut app, Setting::ConfirmQuit);
        let _ = app.execute_action(Action::SettingsIncrease);
        assert!(Config::load_from_path(&path).ui.confirm_quit);
        app.toggle_settings();

        assert!(matches!(
            key(&mut app, KeyCode::Char('q')),
            ActionResult::Continue
        ));
        assert_eq!(app.mode, AppMode::ConfirmQuit);
        let _ = key(&mut app, KeyCode::Char('n'));
        assert_eq!(app.mode, AppMode::Normal);
        for answer in [KeyCode::Char('q'), KeyCode::Char('y'), KeyCode::Enter] {
            let _ = key(&mut app, KeyCode::Char('q'));
            assert!(
                matches!(key(&mut app, answer), ActionResult::Quit),
                "{answer:?}"
            );
            app.mode = AppMode::Normal;
        }
    }

    /// The theme row opens the picker, which saves only on Enter and goes
    /// back to the panel when it closes.
    #[test]
    fn the_theme_row_opens_the_picker() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let mut app = app_with_config(&path);
        let before = app.current_theme;
        app.toggle_settings();
        select(&mut app, Setting::Theme);
        let _ = app.execute_action(Action::SettingsIncrease);
        assert_eq!(app.overlay, Some(Overlay::ThemePicker));

        // A preview, then Esc: nothing saved, back in the panel.
        let _ = app.execute_action(Action::ThemePickerNext);
        assert_ne!(app.current_theme, before);
        let _ = app.execute_action(Action::ToggleThemePicker);
        assert_eq!(app.current_theme, before);
        assert_eq!(app.overlay, Some(Overlay::Settings));
        assert!(!path.exists());

        // Then a change that is saved, which does not take the preview.
        select(&mut app, Setting::HeadingMarkers);
        let _ = app.execute_action(Action::SettingsIncrease);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("theme"));

        select(&mut app, Setting::Theme);
        let _ = app.execute_action(Action::SettingsIncrease);
        let _ = app.execute_action(Action::ThemePickerNext);
        let chosen = app.current_theme;
        let _ = app.execute_action(Action::ApplyTheme);
        assert_eq!(app.overlay, Some(Overlay::Settings));
        assert_eq!(Config::load_from_path(&path).theme_name(), chosen);
        assert_eq!(app.setting_value(Setting::Theme), chosen.display_name());

        // Opened on its own, the picker closes to the document.
        app.toggle_settings();
        app.toggle_theme_picker();
        app.toggle_theme_picker();
        assert_eq!(app.overlay, None);
    }
}
