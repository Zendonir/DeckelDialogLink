//! Headless UI flows: every frame is really drawn with egui (no window), actions are the
//! same the buttons record. Covers send/receive/cancel, parameter write locks and mode switch.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use deckellink_core::appdata::AppPaths;
use deckellink_core::parameters::{sample_parameters, WRITE_CONFIRMATION_PHRASE};
use deckellink_core::profile::{builtin_profiles, profile_to_json};
use deckellink_core::transfer::{ReceiveState, SendState};
use deckellink_gui::app::{Action, DeckelApp, Dialog, Page};
use deckellink_gui::tool_app::ToolAction;
use deckellink_gui::ui;

struct Harness {
    ctx: egui::Context,
    app: DeckelApp,
    root: PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("deckellink-gui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ctx = egui::Context::default();
        let app = DeckelApp::new(ctx.clone(), AppPaths::from_root(&root, None));
        Self { ctx, app, root }
    }

    /// Draw one frame and process the recorded actions (like eframe does).
    fn frame(&mut self) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0))),
            ..egui::RawInput::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| ui::show(app, ui));
        // headless: no renderer applies the texture changes
        output.textures_delta.clear();
        self.app.update();
    }

    /// Press a key (like the F keys of the control) and draw a frame.
    fn press(&mut self, key: egui::Key) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 900.0))),
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            ..egui::RawInput::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| ui::show(app, ui));
        output.textures_delta.clear();
        self.app.update();
    }

    fn act(&mut self, action: Action) {
        self.app.push(action);
        self.frame();
    }

    fn wait_idle(&mut self) {
        let start = Instant::now();
        while self.app.busy() {
            assert!(start.elapsed() < Duration::from_secs(60), "task did not finish");
            std::thread::sleep(Duration::from_millis(20));
            self.frame();
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn all_pages_draw_and_start_in_simulation() {
    let mut h = Harness::new("pages");
    assert!(h.app.simulation(), "safe default: simulation mode");
    for page in Page::ALL {
        h.act(Action::Navigate(page));
        h.frame();
        assert_eq!(h.app.page, page);
    }
}

#[test]
fn send_requires_confirmation_then_completes() {
    let mut h = Harness::new("send");
    h.act(Action::LoadSample);
    assert!(h.app.program.is_some());
    assert!(h.app.send_gate().allowed, "{:?}", h.app.send_gate().reasons);
    h.act(Action::RequestSend { drip_feed: false });
    assert!(matches!(h.app.dialog, Some(Dialog::ConfirmSend { .. })));
    assert!(!h.app.busy(), "nothing is sent before the confirmation");
    h.frame();
    h.act(Action::CloseConfirm);
    assert!(h.app.dialog.is_none() && !h.app.busy());

    h.act(Action::RequestSend { drip_feed: false });
    h.act(Action::ConfirmSend { suppress_safety_notice: false });
    assert!(h.app.busy());
    h.wait_idle();
    assert_eq!(h.app.send_state, SendState::Completed, "{:?}", h.app.send_error);
    assert!(!h.app.traffic.is_empty(), "terminal shows the traffic");
    // the original file is never modified
    let program = h.app.program.clone().unwrap();
    assert_eq!(std::fs::read(&program.path).unwrap(), program.original);
}

#[test]
fn receive_stores_new_file() {
    let mut h = Harness::new("receive");
    h.app.config.simulation_scenario = "receive_ok".into();
    h.act(Action::StartReceive);
    assert_eq!(h.app.page, Page::Receive);
    h.wait_idle();
    assert_eq!(h.app.receive_state, ReceiveState::Completed);
    let summary = h.app.receive_summary.clone().unwrap();
    assert!(summary.complete, "{summary:?}");
    assert!(summary.stored_path.unwrap().is_file());
    assert_eq!(h.app.archive.len(), 1);
    h.act(Action::StartReceive);
    h.wait_idle();
    assert_eq!(h.app.archive.len(), 2, "never overwritten");
    h.act(Action::Navigate(Page::Programs));
}

#[test]
fn cancel_stops_transfer() {
    let mut h = Harness::new("cancel");
    h.app.config.simulation_scenario = "user_cancel".into();
    h.act(Action::LoadSample);
    h.act(Action::RequestSend { drip_feed: false });
    h.act(Action::ConfirmSend { suppress_safety_notice: false });
    std::thread::sleep(Duration::from_millis(100));
    h.act(Action::Cancel);
    h.wait_idle();
    assert_eq!(h.app.send_state, SendState::Cancelled);
}

#[test]
fn drip_feed_only_with_lsv2_and_acknowledgement() {
    let mut h = Harness::new("drip");
    h.act(Action::LoadSample);
    h.act(Action::RequestSend { drip_feed: true });
    assert!(h.app.dialog.is_none(), "plain profile: no drip-feed");
    h.act(Action::SelectProfile("dialog11_lsv2_7e1".into()));
    h.app.config.simulation_scenario = "lsv2_dripfeed".into();
    h.act(Action::RequestSend { drip_feed: true });
    assert!(matches!(h.app.dialog, Some(Dialog::ConfirmSend { drip_feed: true, drip_ack: false, .. })));
    h.frame();
    h.act(Action::ConfirmSend { suppress_safety_notice: false });
    h.wait_idle();
    assert_eq!(h.app.send_state, SendState::Completed, "{:?}", h.app.send_error);
}

#[test]
fn parameter_write_needs_every_lock() {
    let mut h = Harness::new("params");
    // profile allowing writes, imported as a user profile (built-in profiles stay locked)
    let mut profile = builtin_profiles().0.into_iter().find(|p| p.id == "dialog11_7n1_rtscts").unwrap();
    profile.id = "test_schreiben".into();
    profile.display_name = "Test mit Schreibfreigabe".into();
    profile.parameters.allow_write = true;
    let profile_file = h.root.join("import.json");
    std::fs::create_dir_all(&h.root).unwrap();
    std::fs::write(&profile_file, profile_to_json(&profile).to_string()).unwrap();
    let edited =
        String::from_utf8(sample_parameters()).unwrap().replace("M01001 37", "M01001 38").replace("C001", "C0F1");
    let candidate_file = h.root.join("NEU.par");
    std::fs::write(&candidate_file, edited).unwrap();

    h.act(Action::Navigate(Page::Parameters));
    h.act(Action::ParamSelectFile(candidate_file.clone()));
    let gate = h.app.parameter_gate();
    assert!(!gate.allowed);
    assert!(gate.reasons.iter().any(|r| r.contains("Profil erlaubt kein Schreiben")));

    h.act(Action::ImportProfile(profile_file));
    h.act(Action::SelectProfile("test_schreiben".into()));
    h.act(Action::ParamRead);
    h.wait_idle();
    assert!(h.app.param.backup.is_some(), "{:?}", h.app.param.status);
    assert!(h.app.param.diff.is_some(), "diff against the backup is shown");
    assert!(h.app.parameter_gate().reasons.iter().any(|r| r.contains("nicht freigeschaltet")));

    h.act(Action::ParamRequestUnlock);
    assert_eq!(h.app.dialog, Some(Dialog::ParamUnlock));
    h.frame();
    h.act(Action::ParamConfirmUnlock);
    assert!(h.app.parameter_gate().allowed, "{:?}", h.app.parameter_gate().reasons);

    // wrong phrase: nothing is written
    h.act(Action::ParamRequestWrite);
    h.app.dialog = Some(Dialog::ParamWrite { phrase: "parameter schreiben".into(), ack: true });
    h.frame();
    h.act(Action::ParamConfirmWrite);
    assert!(!h.app.busy() && h.app.param.last_written.is_none());

    h.act(Action::ParamRequestWrite);
    h.app.dialog = Some(Dialog::ParamWrite { phrase: WRITE_CONFIRMATION_PHRASE.into(), ack: true });
    h.act(Action::ParamConfirmWrite);
    assert!(h.app.busy());
    h.wait_idle();
    assert!(h.app.param.backup.is_none(), "backup invalid after writing");
    assert!(h.app.param.last_written.is_some());

    // verification read (the simulator always returns the sample, so a deviation is reported)
    h.act(Action::ParamRead);
    h.wait_idle();
    let (identical, text) = h.app.param.verify.clone().unwrap();
    assert!(!identical && text.contains("ABWEICHUNG"), "{text}");
}

#[test]
fn real_mode_needs_confirmation_and_target() {
    let mut h = Harness::new("real");
    h.act(Action::LoadSample);
    h.act(Action::RequestRealMode);
    assert_eq!(h.app.dialog, Some(Dialog::RealMode));
    h.frame();
    h.act(Action::ConfirmRealMode);
    assert!(!h.app.simulation());
    assert!(h.app.send_gate().reasons.iter().any(|r| r.contains("Kein COM-Port")));
    h.act(Action::RequestSend { drip_feed: false });
    assert!(h.app.dialog.is_none(), "blocked without a port");
    h.frame();
    // the setting is persisted
    let reloaded = DeckelApp::new(egui::Context::default(), AppPaths::from_root(&h.root, None));
    assert!(!reloaded.simulation());
    h.act(Action::SetSimulation);
    assert!(h.app.simulation());
}

#[test]
fn profile_editor_never_overwrites_builtin() {
    use deckellink_core::model::VerificationStatus;
    let mut h = Harness::new("editor");
    let builtin_id = h.app.profile.id.clone();
    h.act(Action::Navigate(Page::Settings));
    h.act(Action::EditProfile);
    let mut draft = h.app.extra.draft.clone().unwrap();
    draft.serial.baud_rate = 9600;
    draft.verification_status = VerificationStatus::Verified;
    h.app.extra.draft = Some(draft);
    h.frame();
    h.act(Action::SaveDraft);
    assert_ne!(h.app.profile.id, builtin_id, "a user copy is active");
    assert_eq!(h.app.profile.serial.baud_rate, 9600);
    assert_eq!(h.app.profile.verification_status, VerificationStatus::Unverified, "changed profile is unverified");
    assert_eq!(h.app.store.get(&builtin_id).unwrap().serial.baud_rate, 4800);
    assert!(h.app.store.path_for(&h.app.profile.id).unwrap().is_file());
    h.act(Action::RequestDeleteProfile);
    assert_eq!(h.app.dialog, Some(Dialog::DeleteProfile));
    h.frame();
    h.act(Action::ConfirmDeleteProfile);
    assert_eq!(h.app.profile.id, builtin_id);
    h.act(Action::RequestDeleteProfile);
    assert!(h.app.dialog.is_none(), "built-in profiles cannot be deleted");
}

#[test]
fn diagnostics_loopback_format_and_export() {
    let mut h = Harness::new("diag");
    h.act(Action::Navigate(Page::Diagnostics));
    h.act(Action::StartLoopback);
    h.wait_idle();
    let result = h.app.extra.loopback_result.clone().unwrap();
    assert_eq!(result.verdict, deckellink_core::diagnostics::LoopbackVerdict::Passed, "{}", result.summary());
    h.app.extra.format_duration_s = 5;
    h.act(Action::ClearTerminal);
    h.act(Action::StartFormatDetect);
    h.wait_idle();
    let (_, guess) = h.app.extra.format_result.clone().unwrap();
    assert_eq!(guess.frame(), "7E1");
    assert!(
        h.app.traffic.iter().all(|t| t.direction == deckellink_core::transfer::Direction::Rx),
        "format detection never sends"
    );
    h.act(Action::ExportDiagnostics);
    let zip = h.app.extra.last_export.clone().unwrap();
    assert!(zip.is_file() && zip.extension().unwrap() == "zip");
    h.frame();
}

#[test]
fn replay_and_dropped_files() {
    let mut h = Harness::new("replay");
    std::fs::create_dir_all(&h.root).unwrap();
    let recording = h.root.join("aufnahme.raw");
    std::fs::write(&recording, b"%AUFNAHME\r\nN10 G0 X1\r\nM30\r\n").unwrap();
    h.app.config.simulation_scenario = deckellink_core::scenarios::REPLAY_SCENARIO_ID.into();
    h.app.config.simulation_replay_file = recording.to_string_lossy().into_owned();
    h.act(Action::Navigate(Page::Settings));
    h.act(Action::StartReceive);
    h.wait_idle();
    let stored = h.app.receive_summary.clone().unwrap().stored_path.unwrap();
    assert_eq!(std::fs::read(stored).unwrap(), b"%AUFNAHME\r\nN10 G0 X1\r\nM30\r\n");
    // a dropped file is only loaded, never sent
    h.act(Action::DroppedFile(recording.clone()));
    h.frame();
    assert_eq!(h.app.page, Page::Transfer);
    assert_eq!(h.app.program.as_ref().unwrap().path, recording);
    assert!(!h.app.busy() && h.app.dialog.is_none());
}

#[test]
fn commissioning_marks_verified_copy() {
    use deckellink_core::commissioning::{StepStatus, STEPS};
    use deckellink_core::model::VerificationStatus;
    let mut h = Harness::new("commissioning");
    h.act(Action::Navigate(Page::Commissioning));
    h.act(Action::Navigate(Page::Help));
    h.act(Action::Navigate(Page::Commissioning));
    for step in STEPS.iter().filter(|s| s.required) {
        h.app.push(Action::CommSetStatus(step.id.to_string(), StepStatus::Done));
    }
    h.frame();
    h.act(Action::CommRequestVerify);
    assert!(h.app.dialog.is_none(), "tester missing");
    h.app.extra.commissioning.as_mut().unwrap().tester = "Prüfer".into();
    h.act(Action::CommSave);
    h.act(Action::CommExport);
    h.act(Action::CommRequestVerify);
    assert_eq!(h.app.dialog, Some(Dialog::MarkVerified));
    h.frame();
    let builtin_id = h.app.profile.id.clone();
    h.act(Action::CommConfirmVerify);
    assert_eq!(h.app.profile.verification_status, VerificationStatus::Verified);
    assert_ne!(h.app.profile.id, builtin_id, "built-in profile stays unverified");
    assert_eq!(h.app.store.get(&builtin_id).unwrap().verification_status, VerificationStatus::Unverified);
    assert!(h.app.profile.description.contains("Verifiziert am"));
    // reloaded record belongs to the verified copy
    assert_eq!(h.app.extra.commissioning.as_ref().unwrap().profile_id, h.app.profile.id);
}

#[test]
fn softkeys_via_function_keys() {
    let mut h = Harness::new("softkeys");
    // the program management is the start page
    assert_eq!(h.app.page, Page::Library);
    h.act(Action::Navigate(Page::Transfer));
    // F5 SENDEN is locked without a file: nothing happens
    h.press(egui::Key::F5);
    assert!(h.app.dialog.is_none());
    let keys = ui::softkeys(&h.app);
    assert!(!keys[4].as_ref().unwrap().enabled, "send key locked without a file");
    // F3 loads the sample in simulation, F5 opens the confirmation (never sends directly)
    h.press(egui::Key::F3);
    assert!(h.app.program.is_some());
    h.press(egui::Key::F5);
    assert!(matches!(h.app.dialog, Some(Dialog::ConfirmSend { drip_feed: false, .. })));
    assert!(!h.app.busy(), "F keys never start a transfer without confirmation");
    // softkeys are ignored while a dialog is open
    h.press(egui::Key::F1);
    h.act(Action::CloseConfirm);
    // Ctrl+number selects the page like the numbered keys
    let input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Num6,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..egui::RawInput::default()
    };
    let app = &mut h.app;
    let mut output = h.ctx.run_ui(input, |u| ui::show(app, u));
    output.textures_delta.clear();
    h.app.update();
    assert_eq!(h.app.page, Page::Troubleshoot);
    h.act(Action::Navigate(Page::Diagnostics));
    // Diagnostics F2 runs the loopback test in simulation
    h.press(egui::Key::F2);
    h.wait_idle();
    assert!(h.app.extra.loopback_result.is_some());
    // every page has eight softkey positions and draws without errors
    for page in Page::ALL {
        h.act(Action::Navigate(page));
        assert_eq!(ui::softkeys(&h.app).len(), 8);
    }
}

#[test]
fn simulator_page_modes_softkeys_and_playback() {
    let mut h = Harness::new("simulator");
    h.act(Action::Navigate(Page::Simulator));
    let start = Instant::now();
    while h.app.sim.playback.is_none() {
        assert!(start.elapsed() < Duration::from_secs(30), "simulation did not finish");
        std::thread::sleep(Duration::from_millis(10));
        h.frame();
    }
    assert!(h.app.sim.result().is_some_and(|r| r.end_reason.starts_with("M30")));
    // F1 opens 21 TESTLAUF, F1 again 211, F7 2117 START/STOP starts the test run
    h.press(egui::Key::F1);
    h.press(egui::Key::F1);
    assert_eq!(h.app.sim.mode_path(), "2 AUTOMATIK › 21 TESTLAUF › 211 TESTLAUF");
    h.press(egui::Key::F7);
    assert!(h.app.sim.running);
    h.act(Action::Sim(deckellink_gui::sim_app::SimAction::ToEnd));
    assert!(!h.app.sim.running);
    // every view, every tab and every mode draws
    for mode in deckellink_gui::sim_app::ViewMode::ALL {
        h.act(Action::Sim(deckellink_gui::sim_app::SimAction::View(mode)));
    }
    for tab in deckellink_gui::sim_app::SimTab::ALL {
        h.act(Action::Sim(deckellink_gui::sim_app::SimAction::Tab(tab)));
    }
    for mode in [1, 3, 2] {
        h.act(Action::Sim(deckellink_gui::sim_app::SimAction::SetMode(mode)));
    }
    // the simulator never touches the transfer state
    assert_eq!(h.app.send_state, SendState::Idle);
    assert!(!h.app.busy());
}

#[test]
fn library_import_versions_send_tools_and_trash() {
    use deckellink_gui::lib_app::{LibAction, LibTab};
    let mut h = Harness::new("library");
    let source = h.root.join("TEIL 7.nc");
    std::fs::create_dir_all(&h.root).unwrap();
    std::fs::write(&source, b"N10 T3 M6\r\nN20 G0 X10\r\nN30 M30\r\n").unwrap();
    h.act(Action::Navigate(Page::Library));
    let entry = h.app.library_import(&source).unwrap();
    assert_eq!(entry.id, "TEIL_7");
    assert_eq!(h.app.lib.selected.as_deref(), Some("TEIL_7"));
    // metadata
    h.app.lib.number = "17".into();
    h.act(Action::Lib(LibAction::SaveMeta));
    assert_eq!(h.app.library.get("TEIL_7").unwrap().number, "17");
    // new version keeps the previous content
    let newer = h.root.join("neu.nc");
    std::fs::write(&newer, b"N10 T4 M6\r\nN30 M30\r\n").unwrap();
    assert!(h.app.library_new_version(&entry, &newer));
    assert_eq!(h.app.lib.versions.len(), 1);
    assert_eq!(h.app.library.get("TEIL_7").unwrap().tools, ["T4"]);
    // tools: T4 missing -> add, save; template export creates a tool file entry
    h.act(Action::Lib(LibAction::Tab(LibTab::Tools)));
    h.act(Action::Lib(LibAction::Tool(ToolAction::Add)));
    h.app.lib.tools[0].number = 4;
    h.act(Action::Lib(LibAction::Tool(ToolAction::Save)));
    assert!(h.app.lib.tool_status.as_ref().is_some_and(|s| s.0), "{:?}", h.app.lib.tool_status);
    assert!(h.app.tool_db.path.is_file());
    h.app.lib.template.line = "T{T} R{R}".into();
    h.act(Action::Lib(LibAction::ToolExport));
    assert!(h.app.lib.entries.iter().any(|e| e.kind == deckellink_core::library::EntryKind::Tools));
    // the source file is never modified
    assert_eq!(std::fs::read(&source).unwrap(), b"N10 T3 M6\r\nN20 G0 X10\r\nN30 M30\r\n");
    // send: only loads on the transfer page, the transfer still needs the confirmation
    h.act(Action::Lib(LibAction::Select("TEIL_7".into())));
    h.act(Action::Lib(LibAction::Send { drip_feed: false }));
    assert_eq!(h.app.page, Page::Transfer);
    assert!(!h.app.busy());
    h.act(Action::RequestSend { drip_feed: false });
    h.act(Action::ConfirmSend { suppress_safety_notice: false });
    h.wait_idle();
    assert_eq!(h.app.library.get("TEIL_7").unwrap().last_sent_mode, "Simulator");
    // simulator edit and save as new version
    h.act(Action::Navigate(Page::Library));
    h.act(Action::Lib(LibAction::Select("TEIL_7".into())));
    h.act(Action::Lib(LibAction::Simulate { edit: true }));
    assert_eq!(h.app.page, Page::Simulator);
    assert_eq!(h.app.sim.mode, 3);
    h.app.sim.text.push_str("N40 G0 Z50\n");
    h.act(Action::Sim(deckellink_gui::sim_app::SimAction::SaveToLibrary));
    assert_eq!(h.app.library.versions(&h.app.library.get("TEIL_7").unwrap()).len(), 2);
    // trash needs the dialog
    h.act(Action::Navigate(Page::Library));
    h.act(Action::Lib(LibAction::Select("TEIL_7".into())));
    h.act(Action::Lib(LibAction::RequestDelete));
    assert!(matches!(h.app.dialog, Some(Dialog::DeleteLibraryEntry)));
    assert!(h.app.library.get("TEIL_7").is_some());
    h.act(Action::Lib(LibAction::ConfirmDelete));
    assert!(h.app.library.get("TEIL_7").is_none());
    assert!(h.app.library.deleted_dir.is_dir());
}

#[test]
fn simulator_follows_a_running_transfer() {
    let mut h = Harness::new("follow");
    h.act(Action::LoadSample);
    h.act(Action::SimulateProgram);
    assert_eq!(h.app.page, Page::Simulator);
    assert!(h.app.sim.follow_enabled && h.app.sim.follow_path.is_some());
    let start = Instant::now();
    while h.app.sim.playback.is_none() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(10));
        h.frame();
    }
    h.act(Action::RequestSend { drip_feed: false });
    h.act(Action::ConfirmSend { suppress_safety_notice: false });
    h.wait_idle();
    assert_eq!(h.app.send_state, SendState::Completed);
    let line = h.app.sim.follow_line.expect("transfer followed");
    assert!(line >= 1);
    assert!(h.app.sim.mode_flags().iter().any(|f| f.starts_with("ÜBERTRAGEN BIS ZEILE")));
    // following never starts the test run
    assert!(!h.app.sim.running);
}

#[test]
fn received_program_lands_in_program_management_and_guide_works() {
    use deckellink_gui::help_app::{HelpAction, HelpTab};
    let mut h = Harness::new("received-library");
    h.app.config.simulation_scenario = "receive_ok".into();
    h.act(Action::StartReceive);
    h.wait_idle();
    let summary = h.app.receive_summary.clone().unwrap();
    let id = summary.library_id.expect("received program in the program management");
    let entry = h.app.library.get(&id).unwrap();
    assert!(entry.source.starts_with("Empfangen"));
    assert_eq!(std::fs::read(&entry.path).unwrap(), std::fs::read(summary.stored_path.unwrap()).unwrap());
    // guided troubleshooting: answer path and jump to a page
    h.act(Action::Navigate(Page::Troubleshoot));
    h.act(Action::Help(HelpAction::Answer("send_hang")));
    h.act(Action::Help(HelpAction::Answer("sol_start_cnc")));
    assert_eq!(h.app.help.current(), "sol_start_cnc");
    h.act(Action::Help(HelpAction::Back));
    assert_eq!(h.app.help.current(), "send_hang");
    h.act(Action::Help(HelpAction::Restart));
    h.act(Action::Help(HelpAction::Jump(deckellink_core::troubleshoot::GuideAction::Diagnostics)));
    h.frame();
    assert_eq!(h.app.page, Page::Diagnostics);
    // own message table: add, save, reload
    h.act(Action::Navigate(Page::Troubleshoot));
    h.act(Action::Help(HelpAction::Tab(HelpTab::Messages)));
    h.act(Action::Help(HelpAction::MessageAdd));
    h.app.help.rows[0].number = "42".into();
    h.app.help.rows[0].text = "Testmeldung".into();
    h.act(Action::Help(HelpAction::MessageSave));
    assert!(h.app.help.status.as_ref().is_some_and(|s| s.0), "{:?}", h.app.help.status);
    h.app.load_machine_messages();
    assert_eq!(h.app.help.rows.len(), 1);
    h.app.help.query = "test".into();
    assert_eq!(h.app.help.visible_rows(), [0]);
}

#[test]
fn drip_feed_runtime_live_view_and_learning() {
    use deckellink_core::runtime::RunMode;
    let mut h = Harness::new("runtime");
    h.act(Action::SelectProfile("dialog11_lsv2_7e1".into()));
    h.app.config.simulation_scenario = "lsv2_dripfeed".into();
    h.act(Action::LoadSample);
    h.act(Action::Navigate(Page::Transfer));
    for round in 0..2 {
        h.act(Action::RequestSend { drip_feed: true });
        h.frame();
        h.act(Action::ConfirmSend { suppress_safety_notice: false });
        let run = h.app.run.clone().expect("run tracked");
        assert_eq!(run.mode, RunMode::DripFeed);
        // the simulation of the program gives the estimate and the live view
        let start = Instant::now();
        while h.app.run.as_ref().is_some_and(|r| r.raw_estimate.is_none()) && h.app.busy() {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(10));
            h.frame();
        }
        h.wait_idle();
        assert_eq!(h.app.send_state, SendState::Completed, "{:?}", h.app.send_error);
        let run = h.app.run.clone().unwrap();
        let finish = run.finished.clone().expect("finished");
        // the end of a drip feed run is announced
        assert!(matches!(h.app.dialog, Some(Dialog::RunFinished { .. })), "{:?}", h.app.dialog);
        h.act(Action::CloseDialog);
        assert!(finish.completed && finish.actual_s > 0.0);
        assert!(run.raw_estimate.is_some_and(|e| e > 0.0), "simulation estimate");
        assert!(h.app.sim.follow_line.is_some(), "live view followed the transfer");
        // stored for learning (simulation runs only teach the simulation mode)
        assert_eq!(h.app.runtime_history.records.len(), round + 1);
        assert_eq!(finish.next_correction.runs, round + 1);
        if round == 1 {
            assert!(run.previous.is_some(), "last run of the same program is shown");
            assert_eq!(run.correction.runs, 1, "second run uses the learned factor");
        }
        // run time box and live view draw
        h.frame();
    }
}

#[test]
fn tool_management_with_holders_and_3d_view() {
    use deckellink_core::toolmodel::ToolKind;
    use deckellink_gui::lib_app::LibAction;
    use deckellink_gui::tool_app::ToolsView;
    let mut h = Harness::new("tools3d");
    h.act(Action::Navigate(Page::Tools));
    // holder templates are shown until saved
    assert!(h.app.holder_table.templates && h.app.lib.holders.len() >= 10);
    h.act(Action::Lib(LibAction::Tool(ToolAction::View(ToolsView::Holders))));
    h.app.lib.holders[0].gauge_length = 72.0;
    h.act(Action::Lib(LibAction::Tool(ToolAction::HolderSave)));
    assert!(h.app.holder_table.path.is_file() && !h.app.holder_table.templates);
    // new tool gets the first holder; kind, geometry and length from A + stick-out
    h.act(Action::Lib(LibAction::Tool(ToolAction::View(ToolsView::Tools))));
    h.act(Action::Lib(LibAction::Tool(ToolAction::Add)));
    assert!(h.app.tools_dirty());
    {
        let tool = &mut h.app.lib.tools[0];
        assert_eq!(tool.holder_id, h.app.lib.holders[0].id);
        tool.kind = ToolKind::Drill.label().into();
        tool.stick_out = 90.0;
    }
    h.act(Action::Lib(LibAction::Tool(ToolAction::LengthFromHolder)));
    assert!((h.app.lib.tools[0].length - 162.0).abs() < 1e-9);
    h.act(Action::Lib(LibAction::Tool(ToolAction::Copy)));
    assert_eq!(h.app.lib.tools.len(), 2);
    assert_eq!(h.app.lib.tools[1].number, 2);
    h.act(Action::Lib(LibAction::Tool(ToolAction::Save)));
    assert!(h.app.lib.tool_status.as_ref().is_some_and(|s| s.0), "{:?}", h.app.lib.tool_status);
    assert!(!h.app.tools_dirty());
    // geometry survives reloading; all kinds draw without panicking
    h.act(Action::Lib(LibAction::Tool(ToolAction::Reload)));
    assert!((h.app.lib.tools[1].stick_out - 90.0).abs() < 1e-9);
    for kind in ToolKind::ALL {
        h.app.lib.tools[0].kind = kind.label().into();
        h.frame();
    }
    h.app.lib.view3d.tool_only = true;
    h.frame();
    h.act(Action::Lib(LibAction::Tool(ToolAction::Remove)));
    assert_eq!(h.app.lib.tools.len(), 1);
    // the simulator draws the tool from the tool management (shape and holder) in every view
    let number = h.app.lib.tools[0].number;
    h.act(Action::Lib(LibAction::Tool(ToolAction::Save)));
    h.app.sim.load_text(format!("N10 T{number} M6\nN20 G1 X50 Y20 Z-5 F500\nN30 M30\n"), "T.nc");
    h.act(Action::Navigate(Page::Simulator));
    let start = Instant::now();
    while h.app.sim.busy || h.app.sim.playback.is_none() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(20));
        h.frame();
    }
    for mode in deckellink_gui::sim_app::ViewMode::ALL {
        h.app.sim.view.mode = mode;
        h.frame();
    }
}

#[test]
fn program_search_release_setup_compare_and_tool_life() {
    use deckellink_core::proginfo::ReleaseStatus;
    use deckellink_core::toolusage::LifeState;
    use deckellink_gui::backup_app::BackupAction;
    use deckellink_gui::lib_app::LibAction;
    use deckellink_gui::prog_app::DetailTab;
    let mut h = Harness::new("progextras");
    std::fs::create_dir_all(&h.root).unwrap();
    let a = h.root.join("FLANSCH.nc");
    std::fs::write(&a, b"N10 T3 M6\r\nN20 G1 X100 F1000\r\nN30 M30\r\n").unwrap();
    let b = h.root.join("DECKEL.nc");
    std::fs::write(&b, b"N10 T4 M6\r\nN20 G83 Z-10\r\nN30 M30\r\n").unwrap();
    h.act(Action::Navigate(Page::Library));
    let flansch = h.app.library_import(&a).unwrap();
    h.app.library_import(&b).unwrap();
    // search fields, tags and release status
    h.act(Action::Lib(LibAction::Select(flansch.id.clone())));
    h.app.prog.info_edit.customer = "Müller GmbH".into();
    h.app.prog.tags_text = "Serie, Alu".into();
    h.app.prog.info_edit.status = ReleaseStatus::Released;
    h.app.prog.info_edit.setup.zero_point = "Mitte Bohrung".into();
    h.act(Action::Lib(LibAction::SaveMeta));
    assert!(h.app.lib.status.as_ref().is_some_and(|s| s.0), "{:?}", h.app.lib.status);
    let info = h.app.info_store.load(&flansch.id);
    assert_eq!((info.status, info.tags.len()), (ReleaseStatus::Released, 2));
    for (query, content, expected) in
        [("müller", false, 1), ("T4", false, 1), ("G83", false, 0), ("G83", true, 1), ("", false, 2)]
    {
        h.app.prog.query = query.into();
        h.app.prog.search_content = content;
        h.act(Action::Lib(LibAction::Search));
        assert_eq!(h.app.prog.visible.len(), expected, "{query}");
    }
    h.app.prog.query.clear();
    h.app.prog.status_filter = Some(ReleaseStatus::Released);
    h.act(Action::Lib(LibAction::Search));
    assert_eq!(h.app.prog.visible, vec![flansch.id.clone()]);
    // send notes: released program without notes about the release, unknown tool reported
    let notes = h.app.library_send_notes(&flansch.path);
    assert!(notes.iter().all(|n| !n.starts_with("Freigabe")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("T3: nicht in der Werkzeugtabelle")), "{notes:?}");
    // a new version makes it a draft again; comparison shows the change
    let newer = h.root.join("neu.nc");
    std::fs::write(&newer, b"N10 T3 M6\r\nN20 G1 X120 F1000\r\nN30 M30\r\n").unwrap();
    assert!(h.app.library_new_version(&flansch, &newer));
    assert_eq!(h.app.prog.info_edit.status, ReleaseStatus::Draft);
    assert!(h.app.library_send_notes(&flansch.path).iter().any(|n| n.contains("ENTWURF")));
    h.act(Action::Lib(LibAction::Detail(DetailTab::Versions)));
    let version = h.app.lib.versions[0].clone();
    h.act(Action::Lib(LibAction::Compare(Some(version))));
    let comparison = h.app.prog.compare.as_ref().unwrap().1.clone().unwrap();
    assert_eq!((comparison.added, comparison.removed), (1, 1));
    // setup sheet: photo and HTML export with the tool list
    let photo = h.root.join("Aufspannung.png");
    std::fs::write(&photo, b"\x89PNG\r\n").unwrap();
    h.act(Action::Lib(LibAction::AddPhoto(photo.clone())));
    assert_eq!(h.app.prog.info_edit.setup.photos.len(), 1);
    h.act(Action::Lib(LibAction::Detail(DetailTab::Setup)));
    h.act(Action::Lib(LibAction::ExportSetupSheet { open: false }));
    let sheet = std::fs::read_to_string(h.app.prog.last_export.clone().unwrap()).unwrap();
    assert!(sheet.contains("Mitte Bohrung") && sheet.contains("T3") && sheet.contains("Aufspannung.png"));
    // tool life: tool T3 with a limit, book 5 parts (7.2 s cutting time each: X0 -> X120 at F1000)
    h.act(Action::Navigate(Page::Tools));
    h.act(Action::Lib(LibAction::Tool(ToolAction::Add)));
    {
        let tool = &mut h.app.lib.tools[0];
        tool.number = 3;
        tool.life_min = 0.7;
    }
    h.act(Action::Lib(LibAction::Tool(ToolAction::Save)));
    h.act(Action::Navigate(Page::Library));
    h.act(Action::Lib(LibAction::Select(flansch.id.clone())));
    h.act(Action::Lib(LibAction::Book(5)));
    let start = Instant::now();
    while h.app.prog.booking.is_some() {
        assert!(start.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(20));
        h.frame();
    }
    let usage = h.app.tool_usage.get(3);
    assert!((usage.used_s - 36.0).abs() < 0.5, "{usage:?} {:?}", h.app.prog.status);
    assert_eq!(usage.life_state(0.7), LifeState::Warn);
    h.act(Action::Lib(LibAction::Book(2)));
    while h.app.prog.booking.is_some() {
        std::thread::sleep(Duration::from_millis(20));
        h.frame();
    }
    assert!(h.app.library_send_notes(&flansch.path).iter().any(|n| n.contains("Standzeit erreicht")));
    // regrind resets the time and takes the new diameter
    h.act(Action::Navigate(Page::Tools));
    h.app.lib.tool_extras.regrind_diameter = 9.8;
    h.act(Action::Lib(LibAction::Tool(ToolAction::Regrind)));
    assert!(h.app.tool_usage.get(3).used_s.abs() < 1e-9);
    assert!((h.app.lib.tools[0].diameter - 9.8).abs() < 1e-12);
    // cutting data calculator and table
    h.app.lib.tool_extras.material = "Baustahl".into();
    h.app.lib.tools[0].flutes = 4;
    h.act(Action::Lib(LibAction::Tool(ToolAction::ApplyCutting)));
    assert!(h.app.lib.tools[0].speed > 3000.0 && h.app.lib.tools[0].feed > 0.0, "{:?}", h.app.lib.tool_status);
    h.act(Action::Lib(LibAction::Tool(ToolAction::View(deckellink_gui::tool_app::ToolsView::Cutting))));
    h.frame();
    h.act(Action::Lib(LibAction::Tool(ToolAction::CuttingAdd)));
    h.act(Action::Lib(LibAction::Tool(ToolAction::CuttingSave)));
    assert!(h.app.cutting_table.path.is_file() && !h.app.cutting_table.templates);
    // data backup of the whole data folder
    let target = h.root.join("export").join("sicherung.zip");
    h.act(Action::Backup(BackupAction::Create(target.clone())));
    let info = deckellink_core::databackup::inspect(&target).unwrap();
    assert!(info.files.iter().any(|f| f.starts_with("library/info/")), "{:?}", info.files);
    assert!(info.files.iter().any(|f| f == "tool_usage.json"));
    h.act(Action::Backup(BackupAction::PickRestore(target.clone())));
    assert!(matches!(h.app.dialog, Some(Dialog::RestoreBackup { .. })));
    h.act(Action::Backup(BackupAction::ConfirmRestore(target)));
    assert!(h.app.restored && matches!(h.app.dialog, Some(Dialog::RunFinished { .. })));
    // every page draws
    for tab in [DetailTab::Info, DetailTab::Setup, DetailTab::Versions] {
        h.act(Action::Navigate(Page::Library));
        h.act(Action::Lib(LibAction::Detail(tab)));
        h.frame();
    }
}

#[test]
fn camcraft_import_measured_lengths_and_write_back() {
    use deckellink_gui::lib_app::LibAction;
    use deckellink_gui::tool_cam::CamAction;
    let mut h = Harness::new("camcraft");
    std::fs::create_dir_all(&h.root).unwrap();
    let source = h.root.join("tools.camtools");
    let original = r#"{
  "format": "camcraft-tools",
  "tools": [
    {
      "definition": {"diameter": 16.0, "flute_len": 63.0, "flutes": 4, "kind": "end_mill",
        "holder": {"entry": "SK40 Weldon 16 mm", "gauge_len": 63.0, "projection": 123.0},
        "rpm": 500.0, "feed": 70.0, "shank_d": 16.0, "shank_len": 60.0, "tool_material": "hss",
        "notes": "T11641 = TT11641"},
      "name": "11641 | Schruppfraeser D16 Z4"
    },
    {
      "definition": {"diameter": 6.0, "flute_len": 12.0, "flutes": 3, "kind": "taper", "tip_angle": 90.0},
      "name": "50631 | Fasenfraeser 90 Grad"
    }
  ],
  "units": "mm",
  "version": 4
}
"#;
    std::fs::write(&source, original).unwrap();
    let cam = |h: &mut Harness, action: CamAction| h.act(Action::Lib(LibAction::Tool(ToolAction::Cam(action))));
    h.act(Action::Navigate(Page::Tools));
    h.act(Action::Lib(LibAction::Tool(ToolAction::View(deckellink_gui::tool_app::ToolsView::CamCraft))));
    cam(&mut h, CamAction::Open(source.clone()));
    assert_eq!(h.app.lib.cam.preview.as_ref().unwrap().rows.len(), 2);
    h.frame();
    cam(&mut h, CamAction::Apply);
    assert_eq!(h.app.lib.tools.iter().map(|t| t.number).collect::<Vec<_>>(), vec![11641, 50631]);
    assert_eq!(h.app.lib.tools[0].holder_id, "SK40-WD16");
    h.act(Action::Lib(LibAction::Tool(ToolAction::Save)));
    assert!(h.app.lib.tool_status.as_ref().is_some_and(|s| s.0), "{:?}", h.app.lib.tool_status);
    // tool file for the control from the (user-defined) template
    h.app.lib.template.line = "TT{T} L{L} R{R}".into();
    h.act(Action::Lib(LibAction::ToolExport));
    assert!(h.app.lib.entries.iter().any(|e| e.kind == deckellink_core::library::EntryKind::Tools));
    // lengths measured at the control come back in a tool file of the control
    let measured = h.root.join("werkzeuge_von_cnc.nc");
    std::fs::write(&measured, b"TT11641 L180.5 R8\r\nTT50631 L0 R3\r\nTT77 L99 R1\r\n").unwrap();
    h.act(Action::Navigate(Page::Tools));
    cam(&mut h, CamAction::OpenMeasured(measured));
    let rows = h.app.lib.cam.measured.as_ref().unwrap().1.clone();
    assert_eq!(rows.len(), 3);
    assert!(!rows.iter().find(|r| r.measured.number == 77).unwrap().known);
    h.frame();
    cam(&mut h, CamAction::ApplyMeasured);
    assert!((h.app.lib.tools[0].length - 180.5).abs() < 1e-9);
    // write back: projection = L - gauge length; the original stays untouched
    cam(&mut h, CamAction::PreviewBack);
    h.frame();
    let target = h.root.join("zurueck.camtools");
    cam(&mut h, CamAction::Write(target.clone()));
    let written = deckellink_core::camcraft::parse(&std::fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(written.tools[0].definition["holder"]["projection"], serde_json::json!(117.5));
    assert_eq!(std::fs::read_to_string(&source).unwrap(), original);
    // an existing file is never overwritten
    cam(&mut h, CamAction::Write(target.clone()));
    assert!(h.root.join("zurueck_001.camtools").is_file(), "{:?}", h.app.lib.cam.status);
}
