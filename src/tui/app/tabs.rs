//! Tabs: several documents open at once, one of them on screen.
//!
//! A tab not on screen is a snapshot, as back and forward keep one: where
//! its document is and where the reader was in it, with its own back and
//! forward. Switching to it reads the file again, so it shows what is on
//! disk. Only the tab on screen can hold unsaved edits: leaving it asks
//! first, as leaving a file does.

use super::*;
use std::path::Path;

/// A document open in a tab, and its own back and forward.
#[derive(Debug, Clone, Default)]
pub struct Tab {
    /// Where the tab was left. `None` for the tab on screen, whose state
    /// is the app's own.
    state: Option<FileState>,
    history: Vec<FileState>,
    future: Vec<FileState>,
}

/// Whether two paths name the same file, however they are written.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (a.canonicalize(), b.canonicalize()),
            (Ok(a), Ok(b)) if a == b
        )
}

impl App {
    /// How many tabs are open.
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// The index of the tab on screen.
    pub fn active_tab(&self) -> usize {
        self.active_tab
    }

    fn tab_path(&self, index: usize) -> &Path {
        match &self.tabs[index].state {
            Some(state) => &state.path,
            None => &self.current_file_path,
        }
    }

    fn tab_filename(&self, index: usize) -> &str {
        match &self.tabs[index].state {
            Some(state) => &state.filename,
            None => &self.filename,
        }
    }

    /// The name each tab is shown by: its file's name, with its folder in
    /// front when another tab has a file of the same name.
    pub(crate) fn tab_labels(&self) -> Vec<String> {
        let names: Vec<&str> = (0..self.tabs.len())
            .map(|index| self.tab_filename(index))
            .collect();
        names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let shared = names.iter().filter(|other| *other == name).count() > 1;
                let folder = self
                    .tab_path(index)
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|folder| folder.to_str());
                match folder {
                    Some(folder) if shared => format!("{folder}/{name}"),
                    _ => name.to_string(),
                }
            })
            .collect()
    }

    /// The tab that has `path` open, if one has.
    pub(super) fn find_tab(&self, path: &Path) -> Option<usize> {
        (0..self.tabs.len()).find(|&index| same_file(self.tab_path(index), path))
    }

    /// Show tab `index`, asking first about unsaved edits.
    pub fn switch_tab(&mut self, index: usize) {
        if index == self.active_tab || index >= self.tabs.len() {
            return;
        }
        if self.has_unsaved_changes() {
            self.pending_navigation = Some(PendingNavigation::SwitchTab(index));
            self.ask(AppMode::ConfirmSaveBeforeNav);
            return;
        }
        if let Err(error) = self.switch_tab_now(index) {
            self.status_message = Some(format!("✗ {error}"));
        }
    }

    /// Show tab `index`, counted from 0, saying so when there is none.
    pub fn select_tab(&mut self, index: usize) {
        self.clear_count();
        if index >= self.tabs.len() {
            self.set_status_message(&format!("No tab {}", index + 1));
            return;
        }
        self.switch_tab(index);
    }

    /// Show the tab `step` tabs on, wrapping around at either end.
    pub fn step_tab(&mut self, step: isize) {
        let count = self.tabs.len() as isize;
        if count < 2 {
            self.set_status_message("Only one tab is open");
            return;
        }
        let index = (self.active_tab as isize + step).rem_euclid(count);
        self.switch_tab(index as usize);
    }

    /// Show tab `index`, leaving the one on screen as it is now.
    pub(super) fn switch_tab_now(&mut self, index: usize) -> Result<(), String> {
        if index == self.active_tab || index >= self.tabs.len() {
            return Ok(());
        }
        let Some(target) = self.tabs[index].state.clone() else {
            return Ok(());
        };
        self.leave_document_modes();
        let leaving = self.file_state();
        self.restore_file_state(target)?;

        let incoming = std::mem::take(&mut self.tabs[index]);
        self.tabs[self.active_tab] = Tab {
            state: Some(leaving),
            history: std::mem::replace(&mut self.file_history, incoming.history),
            future: std::mem::replace(&mut self.file_future, incoming.future),
        };
        self.active_tab = index;
        self.tab_follow = true;
        Ok(())
    }

    /// Close the tab on screen and show the one after it, or before it when
    /// it was the last. The last tab left is not closed: `q` quits.
    pub fn close_tab(&mut self) {
        if self.tabs.len() < 2 {
            self.set_status_message("This is the only tab · q quits");
            return;
        }
        if self.has_unsaved_changes() {
            self.pending_navigation = Some(PendingNavigation::CloseTab);
            self.ask(AppMode::ConfirmSaveBeforeNav);
            return;
        }
        if let Err(error) = self.close_tab_now() {
            self.status_message = Some(format!("✗ {error}"));
        }
    }

    pub(super) fn close_tab_now(&mut self) -> Result<(), String> {
        let closing = self.active_tab;
        if self.tabs.len() < 2 {
            return Ok(());
        }
        let next = if closing + 1 < self.tabs.len() {
            closing + 1
        } else {
            closing - 1
        };
        let Some(target) = self.tabs[next].state.clone() else {
            return Ok(());
        };
        let closed = self.filename.clone();
        self.leave_document_modes();
        self.restore_file_state(target)?;

        let incoming = std::mem::take(&mut self.tabs[next]);
        self.file_history = incoming.history;
        self.file_future = incoming.future;
        self.tabs.remove(closing);
        self.active_tab = if next > closing { next - 1 } else { next };
        self.tab_follow = true;
        self.set_status_message(&format!("Closed {closed}"));
        Ok(())
    }

    /// Open `path` in a tab of its own, or show the tab that has it open.
    pub(super) fn open_in_new_tab(&mut self, path: PathBuf) -> Result<(), String> {
        if let Some(index) = self.find_tab(&path) {
            self.close_file_picker();
            if index == self.active_tab {
                self.set_status_message("Already open in this tab");
            } else {
                self.switch_tab(index);
            }
            return Ok(());
        }
        if self.has_unsaved_changes() {
            self.pending_navigation = Some(PendingNavigation::NewTab(path));
            self.ask(AppMode::ConfirmSaveBeforeNav);
            return Ok(());
        }
        self.open_in_new_tab_now(path)
    }

    pub(super) fn open_in_new_tab_now(&mut self, path: PathBuf) -> Result<(), String> {
        // The placeholder of a picker started on a folder is no document
        // to keep a tab for.
        if self.startup_needs_file_picker
            && self.current_file_path == Path::new(crate::input::STDIN_PATH)
        {
            return self.open_picked_file(path);
        }
        // Read it first, so a file that fails to open leaves no tab.
        let content =
            crate::input::read_file(&path).map_err(|e| format!("Failed to read file: {e}"))?;
        self.add_tab(path, crate::parser::parse_owned(content));
        Ok(())
    }

    /// Open each of `files`, already read, in a tab of its own, unless it
    /// is open already, and show the first tab again. For the files named
    /// on the command line after the first.
    pub fn open_more_tabs(&mut self, files: Vec<(PathBuf, String)>) {
        if files.is_empty() {
            return;
        }
        for (path, content) in files {
            if self.find_tab(&path).is_none() {
                self.add_tab(path, crate::parser::parse_owned(content));
            }
        }
        if let Err(error) = self.switch_tab_now(0) {
            self.status_message = Some(format!("✗ {error}"));
        }
    }

    /// Show `document`, from `path`, in a new tab after the others.
    fn add_tab(&mut self, path: PathBuf, document: Document) {
        self.leave_document_modes();
        let leaving = self.file_state();
        self.tabs[self.active_tab] = Tab {
            state: Some(leaving),
            history: std::mem::take(&mut self.file_history),
            future: std::mem::take(&mut self.file_future),
        };
        self.tabs.push(Tab::default());
        self.active_tab = self.tabs.len() - 1;
        self.tab_follow = true;

        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown.md")
            .to_string();
        self.load_document(document, filename, path);
        self.resume_position();
        self.link_root = link_root_for(
            &self.current_file_path,
            self.config.security.trust_piped_documents,
        );
        self.close_file_picker();
    }

    /// Scroll the tabs in the title row by `step` tabs, without changing
    /// the one on screen. The frame keeps it within the tabs there are.
    pub(crate) fn scroll_tabs(&mut self, step: isize) {
        self.tab_scroll = self.tab_scroll.saturating_add_signed(step);
        self.tab_follow = false;
    }

    /// Open the file picker; the file chosen opens in a new tab.
    pub fn pick_into_new_tab(&mut self) {
        self.leave_document_modes();
        self.enter_file_picker();
        self.picker_new_tab = true;
    }

    /// Leave what belongs to the document on screen: a selection, an
    /// element, a link list, a search, the outline popup.
    fn leave_document_modes(&mut self) {
        if self.mode == AppMode::TextSelection || self.text_selection.is_some() {
            self.cancel_text_selection();
        }
        match self.mode {
            AppMode::Focused => self.exit_interactive_mode(),
            AppMode::LinkFollow => self.exit_link_follow_mode(),
            AppMode::DocSearch => {
                self.clear_doc_search();
                if self.mode == AppMode::Focused {
                    self.exit_interactive_mode();
                }
            }
            _ => {}
        }
        if self.is_outline_popup_open() {
            self.close_outline_popup(false);
            self.pending_popup_scroll = None;
        }
        self.clear_outline_search();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three files in a folder, and an app open on the first.
    fn three_files() -> (tempfile::TempDir, Vec<PathBuf>, App) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut paths = Vec::new();
        for name in ["a.md", "b.md", "c.md"] {
            let path = root.join(name);
            std::fs::write(
                &path,
                format!("# {name} one\n\ntext\n\n# {name} two\n\n## {name} three\n"),
            )
            .unwrap();
            paths.push(path);
        }
        let app = App::new(
            crate::parser::parse_file(&paths[0]).unwrap(),
            "a.md".into(),
            paths[0].clone(),
            Config::default(),
            ColorMode::Rgb,
            false,
        );
        (dir, paths, app)
    }

    #[test]
    fn each_tab_keeps_its_heading_scroll_and_folds() {
        let (_dir, paths, mut app) = three_files();
        app.select_outline_index(2);
        app.content_scroll = 0;
        app.open_in_new_tab(paths[1].clone()).unwrap();
        assert_eq!(app.tab_count(), 2);
        assert_eq!(app.active_tab(), 1);
        assert_eq!(app.current_file_path, paths[1]);
        app.select_outline_index(1);
        app.execute_action(Action::Collapse);
        let folded = app.outline_items.len();

        app.execute_action(Action::NextTab);
        assert_eq!(app.active_tab(), 0);
        assert_eq!(app.current_file_path, paths[0]);
        assert_eq!(app.outline_state.selected(), Some(2));

        app.execute_action(Action::PreviousTab);
        assert_eq!(app.current_file_path, paths[1]);
        assert_eq!(app.outline_state.selected(), Some(1));
        assert_eq!(app.outline_items.len(), folded, "still folded");
    }

    #[test]
    fn switching_restores_the_scroll() {
        let (_dir, paths, mut app) = three_files();
        app.open_in_new_tab(paths[1].clone()).unwrap();
        app.content_scroll = 2;
        app.switch_tab(0);
        app.content_scroll = 3;
        app.switch_tab(1);
        assert_eq!(app.pending_scroll_restore, Some(2));
        app.switch_tab(0);
        assert_eq!(app.pending_scroll_restore, Some(3));
    }

    #[test]
    fn back_and_forward_belong_to_their_tab() {
        let (_dir, paths, mut app) = three_files();
        // Tab 1: a, then c, so back goes to a.
        app.open_picked_file(paths[2].clone()).unwrap();
        assert_eq!(app.file_history.len(), 1);
        // Tab 2: b, with nothing to go back to.
        app.open_in_new_tab(paths[1].clone()).unwrap();
        assert!(app.file_history.is_empty());
        app.execute_action(Action::GoBack);
        assert_eq!(app.current_file_path, paths[1]);

        app.switch_tab(0);
        assert_eq!(app.current_file_path, paths[2]);
        app.execute_action(Action::GoBack);
        assert_eq!(app.current_file_path, paths[0]);
        assert_eq!(app.file_future.len(), 1);

        app.switch_tab(1);
        assert!(app.file_future.is_empty());
        app.switch_tab(0);
        app.execute_action(Action::GoForward);
        assert_eq!(app.current_file_path, paths[2]);
    }

    #[test]
    fn opening_an_open_file_shows_its_tab() {
        let (_dir, paths, mut app) = three_files();
        app.open_in_new_tab(paths[1].clone()).unwrap();
        app.open_in_new_tab(paths[0].clone()).unwrap();
        assert_eq!(app.tab_count(), 2);
        assert_eq!(app.active_tab(), 0);

        // `o` on a file open in another tab goes there too.
        app.enter_file_picker();
        let row = app
            .file_picker
            .filtered_file_indices
            .iter()
            .position(|&i| app.file_picker.files[i] == paths[1])
            .unwrap();
        app.file_picker.selected = Some(row);
        app.select_file_from_picker().unwrap();
        assert_eq!(app.tab_count(), 2);
        assert_eq!(app.active_tab(), 1);
        assert_eq!(app.mode, AppMode::Normal);
    }

    #[test]
    fn a_new_tab_from_the_picker_and_esc_leaves_none() {
        let (_dir, paths, mut app) = three_files();
        app.execute_action(Action::OpenInNewTab);
        assert_eq!(app.mode, AppMode::FilePicker);
        app.execute_action(Action::ExitMode);
        assert_eq!(app.mode, AppMode::Normal);
        assert_eq!(app.tab_count(), 1);

        app.execute_action(Action::OpenInNewTab);
        let row = app
            .file_picker
            .filtered_file_indices
            .iter()
            .position(|&i| app.file_picker.files[i] == paths[2])
            .unwrap();
        app.file_picker.selected = Some(row);
        app.execute_action(Action::FollowLink);
        assert_eq!(app.tab_count(), 2);
        assert_eq!(app.current_file_path, paths[2]);
        assert_eq!(app.mode, AppMode::Normal);

        // `o` afterwards replaces the tab on screen.
        app.execute_action(Action::OpenFilePicker);
        let row = app
            .file_picker
            .filtered_file_indices
            .iter()
            .position(|&i| app.file_picker.files[i] == paths[1])
            .unwrap();
        app.file_picker.selected = Some(row);
        app.execute_action(Action::FollowLink);
        assert_eq!(app.tab_count(), 2);
        assert_eq!(app.current_file_path, paths[1]);
    }

    #[test]
    fn closing_shows_the_next_tab_and_keeps_the_last() {
        let (_dir, paths, mut app) = three_files();
        app.open_in_new_tab(paths[1].clone()).unwrap();
        app.open_in_new_tab(paths[2].clone()).unwrap();
        app.execute_action(Action::SelectTab2);
        app.execute_action(Action::CloseTab);
        assert_eq!(app.tab_count(), 2);
        assert_eq!(app.current_file_path, paths[2], "the one after it");
        assert_eq!(app.active_tab(), 1);
        app.execute_action(Action::CloseTab);
        assert_eq!(app.current_file_path, paths[0], "the one before the last");
        app.execute_action(Action::CloseTab);
        assert_eq!(app.tab_count(), 1);
        assert!(app.status_message.as_deref().unwrap().contains("only tab"));
    }

    #[test]
    fn leaving_a_tab_with_unsaved_edits_asks_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let table = root.join("table.md");
        let other = root.join("other.md");
        std::fs::write(&table, "# T\n\n| a | b |\n|---|---|\n| 1 | 2 |\n").unwrap();
        std::fs::write(&other, "# Other\n").unwrap();
        let mut app = App::new(
            crate::parser::parse_file(&table).unwrap(),
            "table.md".into(),
            table.clone(),
            Config::default(),
            ColorMode::Rgb,
            false,
        );
        app.open_in_new_tab(other.clone()).unwrap();
        app.switch_tab(0);
        app.select_outline_index(0);
        app.enter_interactive_mode();
        let element = app
            .interactive_state
            .elements
            .iter()
            .position(|e| matches!(e.element_type, ElementType::Table { .. }))
            .unwrap();
        app.interactive_state.current_index = Some(element);
        app.activate_interactive_element().unwrap();
        app.execute_action(Action::InteractiveActivate);
        assert!(app.editing_explorer());
        app.cell_edit_value = "x".to_string();
        app.save_edited_cell().unwrap();
        app.finish_cell_edit(true);
        app.exit_interactive_mode();
        assert!(app.has_unsaved_changes());

        // Cancel stays.
        app.execute_action(Action::NextTab);
        assert_eq!(app.mode, AppMode::ConfirmSaveBeforeNav);
        app.execute_action(Action::CancelAction);
        assert_eq!(app.current_file_path, table);
        assert!(app.has_unsaved_changes());

        // Closing asks too; discard closes it.
        app.execute_action(Action::CloseTab);
        assert_eq!(app.mode, AppMode::ConfirmSaveBeforeNav);
        app.execute_action(Action::CancelAction);
        app.execute_action(Action::NextTab);
        app.execute_action(Action::DiscardAndContinue);
        assert_eq!(app.current_file_path, other);
        assert!(!app.has_unsaved_changes());
    }

    #[test]
    fn tabs_of_the_same_name_show_their_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("docs")).unwrap();
        let top = root.join("README.md");
        let docs = root.join("docs").join("README.md");
        let other = root.join("other.md");
        for path in [&top, &docs, &other] {
            std::fs::write(path, "# R\n").unwrap();
        }
        let mut app = App::new(
            crate::parser::parse_file(&top).unwrap(),
            "README.md".into(),
            top.clone(),
            Config::default(),
            ColorMode::Rgb,
            false,
        );
        app.open_in_new_tab(other).unwrap();
        app.open_in_new_tab(docs).unwrap();
        let folder = root.file_name().unwrap().to_str().unwrap();
        assert_eq!(
            app.tab_labels(),
            [
                format!("{folder}/README.md"),
                "other.md".to_string(),
                "docs/README.md".to_string()
            ]
        );
    }

    #[test]
    fn a_piped_document_keeps_its_text_in_a_tab() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().canonicalize().unwrap().join("other.md");
        std::fs::write(&other, "# Other\n").unwrap();
        let mut app = App::new(
            crate::parser::parse_markdown("# Piped\n"),
            "stdin".into(),
            PathBuf::from(crate::input::STDIN_PATH),
            Config::default(),
            ColorMode::Rgb,
            false,
        );
        app.open_in_new_tab(other).unwrap();
        app.switch_tab(0);
        assert_eq!(app.document.content, "# Piped\n");
    }

    #[test]
    fn the_pickers_placeholder_is_replaced_not_kept() {
        let (dir, paths, _) = three_files();
        let mut app = App::new(
            crate::parser::parse_markdown("# Select a file\n"),
            "stdin".into(),
            PathBuf::from(crate::input::STDIN_PATH),
            Config::default(),
            ColorMode::Rgb,
            false,
        );
        app.startup_needs_file_picker = true;
        app.file_picker_dir = Some(dir.path().to_path_buf());
        app.open_in_new_tab(paths[0].clone()).unwrap();
        assert_eq!(app.tab_count(), 1);
        assert_eq!(app.current_file_path, paths[0]);
    }

    #[test]
    fn the_tab_keys_are_free_in_normal_mode() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (_dir, _paths, mut app) = three_files();
        let key = |app: &mut App, code, modifiers| app.get_action_for_key(code, modifiers);
        assert_eq!(
            key(&mut app, KeyCode::Char('}'), KeyModifiers::NONE),
            Some(Action::NextTab)
        );
        assert_eq!(
            key(&mut app, KeyCode::Char('{'), KeyModifiers::NONE),
            Some(Action::PreviousTab)
        );
        assert_eq!(
            key(&mut app, KeyCode::Char('x'), KeyModifiers::NONE),
            Some(Action::CloseTab)
        );
        assert_eq!(
            key(&mut app, KeyCode::Char('O'), KeyModifiers::NONE),
            Some(Action::OpenInNewTab)
        );
        assert_eq!(
            key(&mut app, KeyCode::Char('3'), KeyModifiers::ALT),
            Some(Action::SelectTab3)
        );
    }

    #[test]
    fn files_named_together_open_in_tabs_and_the_first_shows() {
        let (_dir, paths, mut app) = three_files();
        let read = |path: &PathBuf| (path.clone(), std::fs::read_to_string(path).unwrap());
        app.select_outline_index(1);
        app.open_more_tabs(vec![read(&paths[1]), read(&paths[0]), read(&paths[2])]);
        assert_eq!(app.tab_count(), 3, "the first is not opened twice");
        assert_eq!(app.active_tab(), 0);
        assert_eq!(app.current_file_path, paths[0]);
        assert_eq!(app.outline_state.selected(), Some(1));
        assert_eq!(app.tab_labels(), ["a.md", "b.md", "c.md"]);
    }
}
