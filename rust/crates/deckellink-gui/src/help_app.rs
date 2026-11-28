//! State and actions of the page "Fehlerhilfe": guided troubleshooting and the own table
//! of control messages.

use deckellink_core::clock::{Clock, SystemClock};
use deckellink_core::machine_messages::MachineMessage;
use deckellink_core::troubleshoot::{self, GuideAction, START};

use crate::app::{DeckelApp, Page};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTab {
    Guide,
    Messages,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HelpAction {
    Tab(HelpTab),
    /// Follow an answer to the node with this id.
    Answer(&'static str),
    Back,
    Restart,
    Jump(GuideAction),
    MessageAdd,
    MessageRemove(usize),
    MessageSave,
    MessageReload,
}

#[derive(Debug, Clone)]
pub struct HelpState {
    pub tab: HelpTab,
    /// Visited nodes; the last one is shown.
    pub path: Vec<&'static str>,
    pub query: String,
    /// Editable copy of the message table.
    pub rows: Vec<MachineMessage>,
    pub dirty: bool,
    pub status: Option<(bool, String)>,
}

impl Default for HelpState {
    fn default() -> Self {
        Self {
            tab: HelpTab::Guide,
            path: vec![START],
            query: String::new(),
            rows: Vec::new(),
            dirty: false,
            status: None,
        }
    }
}

impl HelpState {
    pub fn current(&self) -> &'static str {
        self.path.last().copied().unwrap_or(START)
    }

    /// Indices of the rows matching the search text.
    pub fn visible_rows(&self) -> Vec<usize> {
        self.rows.iter().enumerate().filter(|(_, m)| m.matches(&self.query)).map(|(i, _)| i).collect()
    }
}

pub fn action_page(action: GuideAction) -> Page {
    match action {
        GuideAction::Settings => Page::Settings,
        GuideAction::Diagnostics => Page::Diagnostics,
        GuideAction::Terminal => Page::Terminal,
        GuideAction::Parameters => Page::Parameters,
        GuideAction::MachineMessages => Page::Troubleshoot,
        GuideAction::Log => Page::Log,
        GuideAction::Commissioning => Page::Commissioning,
    }
}

impl DeckelApp {
    pub fn load_machine_messages(&mut self) {
        self.machine_messages.load();
        self.help.rows = self.machine_messages.messages.clone();
        self.help.dirty = false;
        if !self.machine_messages.problems.is_empty() {
            self.help.status = Some((false, self.machine_messages.problems.join("; ")));
        }
    }

    pub(crate) fn handle_help(&mut self, action: HelpAction) {
        match action {
            HelpAction::Tab(tab) => self.help.tab = tab,
            HelpAction::Answer(next) => {
                if troubleshoot::node(next).is_some() {
                    self.help.path.push(next);
                }
            }
            HelpAction::Back => {
                if self.help.path.len() > 1 {
                    self.help.path.pop();
                }
            }
            HelpAction::Restart => self.help.path = vec![START],
            HelpAction::Jump(target) => {
                if target == GuideAction::MachineMessages {
                    self.help.tab = HelpTab::Messages;
                }
                self.push(crate::app::Action::Navigate(action_page(target)));
            }
            HelpAction::MessageAdd => {
                self.help.rows.push(MachineMessage::default());
                self.help.query.clear();
                self.help.dirty = true;
            }
            HelpAction::MessageRemove(index) => {
                if index < self.help.rows.len() {
                    self.help.rows.remove(index);
                    self.help.dirty = true;
                }
            }
            HelpAction::MessageSave => {
                let now = SystemClock::default().now();
                let rows = self.help.rows.clone();
                match self.machine_messages.save(&rows, &now) {
                    Ok(()) => {
                        self.help.rows = self.machine_messages.messages.clone();
                        self.help.dirty = false;
                        self.help.status = Some((
                            true,
                            format!(
                                "{} Meldung(en) gespeichert (Sicherung der vorherigen Fassung angelegt).",
                                self.help.rows.len()
                            ),
                        ));
                        self.log.info(format!("Steuerungsmeldungen gespeichert ({} Einträge)", self.help.rows.len()));
                    }
                    Err(err) => self.help.status = Some((false, format!("Nicht gespeichert: {err}"))),
                }
            }
            HelpAction::MessageReload => {
                self.load_machine_messages();
                self.help.status = Some((true, "Änderungen verworfen, Tabelle neu geladen.".into()));
            }
        }
    }
}
