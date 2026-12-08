//! Headless UI flows: every frame is really drawn with egui (no window), actions are the
//! same the buttons record. Covers send/receive/cancel, parameter write locks and mode switch.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use deckellink_core::appdata::AppPaths;
use deckellink_core::parameters::sample_parameters;
use deckellink_core::transfer::{ReceiveState, SendState};
use deckellink_gui::app::{Action, DeckelApp, Dialog, Page};
use deckellink_gui::lib_app::LibAction;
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
        let mut app = DeckelApp::new(ctx.clone(), AppPaths::from_root(&root, None));
        // never a real port in tests: the built-in test CNC
        app.test_machine = Some("send_ok".into());
        Self { ctx, app, root }
    }

    /// Load the sample program as a file (like "Datei öffnen").
    fn load_sample(&mut self) {
        std::fs::create_dir_all(&self.root).unwrap();
        let path = self.root.join("BEISPIEL.nc");
        if !path.is_file() {
            std::fs::write(&path, deckellink_core::scenarios::SAMPLE_PROGRAM).unwrap();
        }
        self.act(Action::LoadFile(path));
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
fn all_pages_draw() {
    let mut h = Harness::new("pages");
    let fresh = DeckelApp::new(egui::Context::default(), AppPaths::from_root(&h.root, None));
    assert!(!fresh.simulation(), "the application itself always uses the real interface");
    assert_eq!(fresh.page, Page::Extern);
    for page in Page::ALL {
        h.act(Action::Navigate(page));
        h.frame();
        assert_eq!(h.app.page, page);
    }
}

#[test]
fn send_requires_confirmation_then_completes() {
    let mut h = Harness::new("send");
    h.load_sample();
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
    h.app.test_machine = Some("receive_ok".into());
    h.act(Action::Navigate(Page::Receive));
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
    h.app.test_machine = Some("user_cancel".into());
    h.load_sample();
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
    h.load_sample();
    h.act(Action::RequestSend { drip_feed: true });
    assert!(h.app.dialog.is_none(), "plain profile: no drip-feed");
    h.act(Action::SelectProfile("dialog11_lsv2_7e1".into()));
    h.app.test_machine = Some("lsv2_dripfeed".into());
    h.act(Action::RequestSend { drip_feed: true });
    assert!(matches!(h.app.dialog, Some(Dialog::ConfirmSend { drip_feed: true, .. })));
    h.frame();
    h.act(Action::ConfirmSend { suppress_safety_notice: false });
    h.wait_idle();
    assert_eq!(h.app.send_state, SendState::Completed, "{:?}", h.app.send_error);
}

#[test]
fn parameter_write_with_one_confirmation() {
    let mut h = Harness::new("params");
    std::fs::create_dir_all(&h.root).unwrap();
    // one value changed by hand, checksum left as it was: DeckelLink corrects it on the copy
    let sample = String::from_utf8(sample_parameters()).unwrap();
    let edited = sample.replace("M01001 37", "M01001 38");
    let candidate_file = h.root.join("NEU.par");
    std::fs::write(&candidate_file, &edited).unwrap();

    h.act(Action::Navigate(Page::Parameters));
    h.act(Action::ParamSelectFile(candidate_file.clone()));
    // without any backup writing is possible, with a warning
    let gate = h.app.parameter_gate();
    assert!(gate.allowed, "{:?}", gate.reasons);
    assert!(gate.warnings.iter().any(|r| r.contains("Keine Sicherung")), "{:?}", gate.warnings);
    h.act(Action::ParamRequestWrite);
    assert_eq!(h.app.dialog, Some(Dialog::ParamWrite));
    h.frame();
    h.act(Action::CloseDialog);
    let candidate = h.app.param.candidate.clone().unwrap();
    assert_eq!(candidate.mismatched, 1, "{:?}", candidate.notes);
    assert_eq!(std::fs::read_to_string(&candidate_file).unwrap(), edited, "original file unchanged");

    h.act(Action::ParamRead);
    h.wait_idle();
    assert!(h.app.param.backup.is_some(), "{:?}", h.app.param.status);
    assert!(h.app.param.diff.is_some(), "diff against the backup is shown");
    // the parameter list with names is drawn and filtered (display only)
    h.app.param.filter = "01001".into();
    h.frame();
    h.app.param.filter.clear();
    assert!(h.app.parameter_gate().allowed, "{:?}", h.app.parameter_gate().reasons);

    // one window, one click
    h.act(Action::ParamRequestWrite);
    assert_eq!(h.app.dialog, Some(Dialog::ParamWrite));
    h.frame();
    h.act(Action::CloseDialog);
    assert!(!h.app.busy() && h.app.param.last_written.is_none(), "cancel writes nothing");
    h.act(Action::ParamRequestWrite);
    h.act(Action::ParamConfirmWrite);
    assert!(h.app.busy());
    h.wait_idle();
    assert!(h.app.param.backup.is_none(), "backup of this session invalid after writing");
    assert!(h.app.param.last_written.is_some());

    // verification read (the simulator always returns the sample, so a deviation is reported)
    h.act(Action::ParamRead);
    h.wait_idle();
    let (identical, text) = h.app.param.verify.clone().unwrap();
    assert!(!identical && text.contains("ABWEICHUNG"), "{text}");
}

#[test]
fn external_file_of_any_type_without_backup() {
    let mut h = Harness::new("params-external");
    std::fs::create_dir_all(&h.root).unwrap();
    let file = h.root.join("MASCHINE.TAP");
    std::fs::write(&file, b"%MPG03 (SPINDEL)\r\nM03001 4000\r\nM03002 12\r\n").unwrap();
    h.act(Action::Navigate(Page::Parameters));
    h.act(Action::ParamSelectFile(file.clone()));
    assert!(h.app.parameter_gate().allowed, "{:?}", h.app.parameter_gate().reasons);
    h.act(Action::ParamRequestWrite);
    h.frame();
    h.act(Action::ParamConfirmWrite);
    assert!(h.app.busy());
    h.wait_idle();
    assert!(h.app.param.last_written.is_some(), "{:?}", h.app.param.status);
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"%MPG03 (SPINDEL)\r\nM03001 4000\r\nM03002 12\r\n",
        "original unchanged"
    );
    // an NC program is refused by the rough check
    let nc = h.root.join("teil.nc");
    std::fs::write(&nc, b"%10\r\nN10 G0 X1\r\n").unwrap();
    h.act(Action::ParamSelectFile(nc));
    assert!(!h.app.parameter_gate().allowed);
}

#[test]
fn saved_backup_is_used_in_a_new_session() {
    let mut h = Harness::new("params-saved");
    std::fs::create_dir_all(&h.root).unwrap();
    h.act(Action::Navigate(Page::Parameters));
    h.act(Action::ParamRead);
    h.wait_idle();
    assert!(h.app.param.backup.is_some());
    // a new session: nothing read yet, the saved backup counts
    h.app.param.backup = None;
    h.app.refresh_parameter_sets();
    assert!(h.app.param_backup().is_some());
    let edited = String::from_utf8(sample_parameters()).unwrap().replace("M02001 53", "M02001 54");
    let file = h.root.join("NEU2.par");
    std::fs::write(&file, edited).unwrap();
    h.act(Action::ParamSelectFile(file));
    assert!(h.app.parameter_gate().allowed, "{:?}", h.app.parameter_gate().reasons);

    // change one more value in the list: an edited copy becomes the file to write
    h.act(Action::ParamSetValue { line: 9, value: "99".into() });
    let candidate = h.app.param.candidate.clone().unwrap();
    assert!(candidate.name.starts_with("NEU2_geaendert"), "{}", candidate.name);
    let text = String::from_utf8_lossy(&candidate.data).into_owned();
    assert!(text.contains("M01001 99\r\n") && text.contains("M02001 54\r\n"), "{text}");
    assert!(deckellink_core::parameters::fileformat::check_checksums(&candidate.data).ok());
    assert!(h.root.join("parameters").join("bearbeitet").join("NEU2_geaendert.par").is_file());
    assert!(h.app.parameter_gate().allowed, "{:?}", h.app.parameter_gate().reasons);
    // a line that is no parameter is refused
    h.act(Action::ParamSetValue { line: 0, value: "1".into() });
    assert!(h.app.message.clone().unwrap_or_default().contains("keine Parameterzeile"));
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
    // the file manager (DNC extern) is the start page
    assert_eq!(h.app.page, Page::Extern);
    h.act(Action::Navigate(Page::Transfer));
    // F5 SENDEN is locked without a file: nothing happens
    h.press(egui::Key::F5);
    assert!(h.app.dialog.is_none());
    let keys = ui::softkeys(&h.app);
    assert!(!keys[4].as_ref().unwrap().enabled, "send key locked without a file");
    // with a file, F5 opens the confirmation (never sends directly)
    h.load_sample();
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
            key: egui::Key::Num7,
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
    assert_eq!(h.app.page, Page::Terminal);
    h.act(Action::Navigate(Page::Diagnostics));
    // Diagnostics F2 runs the loopback test (test CNC)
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
fn simulator_follows_a_running_transfer() {
    let mut h = Harness::new("follow");
    h.load_sample();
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
fn drip_feed_runtime_live_view_and_learning() {
    use deckellink_core::runtime::RunMode;
    let mut h = Harness::new("runtime");
    h.act(Action::SelectProfile("dialog11_lsv2_7e1".into()));
    h.app.test_machine = Some("lsv2_dripfeed".into());
    h.load_sample();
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
fn camcraft_import_measured_lengths_and_write_back() {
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
    h.act(Action::Lib(LibAction::Tool(ToolAction::Save)));
    assert!(h.app.lib.tool_status.as_ref().is_some_and(|s| s.0), "{:?}", h.app.lib.tool_status);
    // tool file for the control from the (user-defined) template
    h.app.lib.template.line = "TT{T} L{L} R{R}".into();
    h.act(Action::Lib(LibAction::ToolExport));
    assert_eq!(h.app.page, Page::Transfer, "the tool file is loaded for sending");
    let tool_file = h.app.program.as_ref().unwrap().path.clone();
    assert!(h.app.library_send_notes(&tool_file).iter().any(|n| n.contains("WERKZEUGDATEI")));
    assert!(!h.app.busy(), "nothing is sent without confirmation");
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

#[test]
fn without_interface_nothing_is_sent() {
    let mut h = Harness::new("nointerface");
    h.app.test_machine = None;
    h.load_sample();
    assert!(h.app.send_gate().reasons.iter().any(|r| r.contains("Kein COM-Port")), "{:?}", h.app.send_gate().reasons);
    h.act(Action::RequestSend { drip_feed: false });
    assert!(h.app.dialog.is_none(), "blocked without a port");
    assert!(!h.app.receive_gate().allowed);
}

#[test]
fn capture_writes_everything_received_and_dropped_files() {
    let mut h = Harness::new("capture");
    h.app.test_machine = Some("receive_ok".into());
    h.act(Action::Navigate(Page::Terminal));
    h.act(Action::StartCapture);
    assert!(h.app.busy());
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2500) {
        std::thread::sleep(Duration::from_millis(20));
        h.frame();
    }
    h.act(Action::Cancel);
    h.wait_idle();
    let file = h.app.capture_file.clone().unwrap();
    let data = std::fs::read(&file).unwrap();
    assert!(!data.is_empty() && data.windows(3).any(|w| w == b"M30"), "{} bytes", data.len());
    assert!(file.with_extension("hex.txt").is_file());
    assert!(!h.app.traffic.is_empty(), "shown in the terminal as well");
    // a dropped file is only loaded, never sent
    h.act(Action::DroppedFile(file.clone()));
    h.frame();
    assert_eq!(h.app.page, Page::Transfer);
    assert!(!h.app.busy() && h.app.dialog.is_none());
}

#[test]
fn dnc_receives_until_stopped() {
    let mut h = Harness::new("dnc");
    h.act(Action::Navigate(Page::Receive));
    h.act(Action::ToggleDnc);
    assert!(!h.app.dnc_active, "plain profile: DNC needs LSV2");
    h.act(Action::SelectProfile("dialog11_lsv2_7e1".into()));
    h.app.test_machine = Some("lsv2_ok".into());
    h.act(Action::ToggleDnc);
    assert!(h.app.dnc_active && h.app.busy());
    let start = Instant::now();
    while h.app.dnc_count < 2 && start.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(20));
        h.frame();
    }
    assert!(h.app.dnc_count >= 2, "receive restarts after each transmission");
    h.act(Action::ToggleDnc);
    h.wait_idle();
    assert!(!h.app.dnc_active);
    assert!(h.app.archive.len() >= 2, "every transmission is stored");
}

#[test]
fn observed_tool_file_layout() {
    let mut h = Harness::new("tooltemplate");
    h.act(Action::Navigate(Page::Tools));
    h.act(Action::Lib(LibAction::TemplateObserved));
    assert_eq!(h.app.lib.template.header, "%TT");
    h.act(Action::Lib(LibAction::Tool(ToolAction::Add)));
    h.app.lib.tools[0].diameter = 8.0;
    h.app.lib.tools[0].length = 160.0;
    h.app.lib.tools[0].name = "3D Taster".into();
    h.act(Action::Lib(LibAction::ToolExport));
    let path = h.app.program.as_ref().unwrap().path.clone();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)"), "{text:?}");
    assert!(text.ends_with("(3D Taster)\r\n?\r\n0819\r\n"), "{text:?}");
    assert!(h.app.library_send_notes(&path).iter().any(|n| n.contains("Prüfsumme")));
}

#[test]
fn debug_recording_with_lsv2_acknowledgements() {
    let mut h = Harness::new("debugtest");
    h.act(Action::Navigate(Page::Terminal));
    // "Auslesen über Gerät 6" answers with LSV2 acknowledgements: needs an LSV2 profile
    h.act(Action::SelectDebugTest(2));
    h.act(Action::StartCapture);
    assert!(!h.app.busy() && h.app.message.as_ref().is_some_and(|m| m.contains("LSV2-Profil")));
    h.act(Action::SelectProfile("dialog11_lsv2_7e1".into()));
    h.app.test_machine = Some("lsv2_ok".into());
    h.act(Action::StartCapture);
    assert!(h.app.busy());
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(3000) {
        std::thread::sleep(Duration::from_millis(20));
        h.frame();
    }
    h.act(Action::Cancel);
    h.wait_idle();
    let raw = h.app.capture_file.clone().unwrap();
    assert!(raw.file_name().unwrap().to_string_lossy().starts_with("Debug_auslesen_geraet6_"));
    let timeline = std::fs::read_to_string(raw.with_extension("log.txt")).unwrap();
    assert!(timeline.contains("Test: 1 · Auslesen über Gerät 6") && timeline.contains("TELEGRAMM"), "{timeline}");
    assert!(timeline.contains("TX        10 30"), "acknowledgements are logged");
    assert!(raw.with_extension("hex.txt").is_file());
    assert!(h.app.debug_summary.iter().any(|l| l.contains("LSV2-Telegramme erkannt")), "{:?}", h.app.debug_summary);
}

#[test]
fn received_tool_table_goes_into_the_tool_table() {
    use deckellink_gui::tool_cam::CamAction;
    let mut h = Harness::new("tt-import");
    std::fs::create_dir_all(&h.root).unwrap();
    // %TT exactly as output by the FP2A on 2026-12-03 (with the stray first line) plus one more tool
    let file = h.root.join("Werkzeugtabelle_20261203_145356.nc");
    std::fs::write(
        &file,
        b"4\r\n\r\n%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster) \r\nTT12 I/M:M R2.5 L98.25 S0 (Fraeser D5)\r\n?\r\n0819\r\n",
    )
    .unwrap();
    h.app.lib.template = deckellink_core::tooldb::ToolExportTemplate::default();
    h.app.offer_received_tools(&file);
    assert!(h.app.message.as_deref().is_some_and(|m| m.contains("2 Werkzeug(e), davon 2 neu")), "{:?}", h.app.message);
    assert!(h.app.lib.cam.add_unknown);
    h.act(Action::Lib(LibAction::Tool(ToolAction::Cam(CamAction::ApplyMeasured))));
    let tools: Vec<_> = h.app.lib.tools.iter().map(|t| (t.number, t.name.clone(), t.length, t.diameter)).collect();
    assert_eq!(tools, vec![(1, "3D Taster".into(), 160.0, 8.0), (12, "Fraeser D5".into(), 98.25, 5.0)]);
    assert!(h.app.tools_dirty(), "saved only with F4");
}

#[test]
fn cnc_files_page_is_start_page_and_changes_need_confirmation() {
    use deckellink_gui::extern_app::{ExternAction, ExternDialog};
    let mut h = Harness::new("extern");
    assert_eq!(h.app.page, Page::Extern, "file manager is the start page");
    h.frame();
    let ext = |h: &mut Harness, a: ExternAction| h.act(Action::Extern(a));
    // machine parameters are never requested remotely
    ext(&mut h, ExternAction::Fetch("MPG".into()));
    assert!(h.app.ext.status.as_ref().is_some_and(|s| s.1.contains("Maschinenparameter")));
    assert!(!h.app.busy());
    // the tool table is never deleted on its own
    ext(&mut h, ExternAction::AskDelete("TT".into()));
    assert!(h.app.ext.dialog.is_none());
    // delete: typed number required, nothing runs without it
    h.app.ext.cnc = vec!["10".into(), "20".into()];
    ext(&mut h, ExternAction::AskDelete("10".into()));
    h.frame();
    if let Some(ExternDialog::Delete { typed, .. }) = h.app.ext.dialog.as_mut() {
        *typed = "11".into();
    }
    ext(&mut h, ExternAction::Confirm);
    assert!(h.app.ext.dialog.is_some() && !h.app.busy(), "wrong number typed");
    ext(&mut h, ExternAction::Discard);
    // rename: the new number must be free
    ext(&mut h, ExternAction::AskRename("10".into()));
    h.app.ext.dialog = Some(ExternDialog::Rename { from: "10".into(), to: "20".into() });
    ext(&mut h, ExternAction::Confirm);
    assert!(h.app.ext.status.as_ref().is_some_and(|s| s.1.contains("schon")), "{:?}", h.app.ext.status);
    assert!(!h.app.busy());
    ext(&mut h, ExternAction::Discard);
    // send: number suggested from the file head
    std::fs::create_dir_all(&h.root).unwrap();
    let file = h.root.join("teil.nc");
    std::fs::write(&file, b"%77   ( -D11- )\r\nN10 G54\r\n?\r\n0000\r\n").unwrap();
    ext(&mut h, ExternAction::AskSend(file.clone()));
    assert!(matches!(&h.app.ext.dialog, Some(ExternDialog::Send { to, .. }) if to == "77"));
    assert!(!h.app.busy(), "nothing is sent before the confirmation");
    h.frame();
    ext(&mut h, ExternAction::Discard);
    // the PC side lists the folder
    let root = h.root.clone();
    ext(&mut h, ExternAction::SetPcDir(root));
    assert!(h.app.ext.pc_files.iter().any(|f| f.name == "teil.nc" && f.program.as_deref() == Some("77")));
}

#[test]
fn tool_table_sync_with_the_control() {
    use deckellink_gui::extern_app::{ExternAction, ExternDialog};
    let mut h = Harness::new("tools-sync");
    let cnc = b"%TT\r\nTT1 I/M:M R4 L160 S0 (3D Taster)\r\nTT7 I/M:M R5 L90 S1 (Bohrer)\r\n?\r\n0000\r\n".to_vec();
    let rows = deckellink_core::toolsync::compare(&cnc, &h.app.lib.tools, &h.app.lib.template).unwrap();
    h.app.ext.tools = Some((cnc, rows));
    h.act(Action::Navigate(Page::Tools));
    h.frame();
    h.act(Action::Extern(ExternAction::ToolsTakeOver));
    let numbers: Vec<i64> = h.app.lib.tools.iter().map(|t| t.number).collect();
    assert!(numbers.contains(&1) && numbers.contains(&7), "{numbers:?}");
    assert!(h.app.tools_dirty(), "saved only with F4");
    let t1 = h.app.lib.tools.iter().find(|t| t.number == 1).unwrap().clone();
    assert_eq!((t1.name.as_str(), t1.length, t1.diameter), ("3D Taster", 160.0, 8.0));
    // writing: merged file keeps the fields of the control, one click starts it
    h.app.lib.tools.iter_mut().find(|t| t.number == 1).unwrap().length = 161.0;
    h.act(Action::Extern(ExternAction::ToolsAskWrite));
    let Some(ExternDialog::WriteTools { data, .. }) = h.app.ext.dialog.clone() else { panic!("no dialog") };
    let text = String::from_utf8_lossy(&data).into_owned();
    assert!(
        text.contains("TT1 I/M:M R4 L161 S0 (3D Taster)") && text.contains("TT7 I/M:M R5 L90 S1 (Bohrer)"),
        "{text}"
    );
    h.frame();
    h.act(Action::Extern(ExternAction::Confirm));
    // accepted without typing; here the job itself stops at the missing LSV2 profile
    assert!(h.app.ext.dialog.is_none(), "{:?}", h.app.ext.status);
    assert!(h.app.ext.status.as_ref().is_some_and(|s| s.1.contains("LSV2-Profil")), "{:?}", h.app.ext.status);
}

#[test]
fn compare_history_and_send_many() {
    use deckellink_gui::extern_app::{compare_with_pc, CompareState, ExternAction, ExternDialog};
    let mut h = Harness::new("extern-more");
    let dir = h.root.join("pc");
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, text: &str| {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    };
    let a = file("teil10.nc", "%10   ( -D11- )\r\nN10 G0 X1\r\n");
    let b = file("teil30.nc", "%30   ( -D11- )\r\nN10 G0 X3\r\n");
    h.act(Action::Extern(ExternAction::SetPcDir(dir.clone())));
    // comparison: %10 same (frame of the control ignored), %20 only in the control, %30 only on the PC
    let cnc = vec![
        ("10".to_string(), b"\r\n\r\n%10   ( -D11- )\r\nN10 G0 X1\r\n\x04".to_vec()),
        ("20".to_string(), b"%20\r\n".to_vec()),
    ];
    let states = compare_with_pc(&cnc, &h.app.ext.pc_files);
    assert_eq!(states.get("10"), Some(&CompareState::Same));
    assert_eq!(states.get("20"), Some(&CompareState::OnlyCnc));
    assert_eq!(states.get("30"), Some(&CompareState::OnlyPc));
    let changed = vec![("10".to_string(), b"%10   ( -D11- )\r\nN10 G0 X9\r\n".to_vec())];
    assert_eq!(compare_with_pc(&changed, &h.app.ext.pc_files).get("10"), Some(&CompareState::Different));
    // history: a second, changed copy of %10
    std::thread::sleep(std::time::Duration::from_millis(20));
    file("teil10_neu.nc", "%10   ( -D11- )\r\nN10 G0 X2\r\n");
    h.act(Action::Extern(ExternAction::History("10".into())));
    let hist = h.app.ext.history.clone().expect("history shown");
    assert_eq!(hist.versions.len(), 2);
    assert!(hist.diff.contains(&"+N10 G0 X2".to_string()), "{:?}", hist.diff);
    h.frame();
    h.act(Action::Extern(ExternAction::HistoryPick { old: 0, new: 0 }));
    assert!(h.app.ext.history.as_ref().unwrap().diff.is_empty());
    h.act(Action::Extern(ExternAction::CloseHistory));
    assert!(h.app.ext.history.is_none());
    // several files: numbers from the heads, nothing sent before the confirmation
    h.act(Action::Extern(ExternAction::AskSendMany));
    assert!(h.app.ext.dialog.is_none(), "nothing marked");
    h.act(Action::Extern(ExternAction::ToggleMark(a.clone())));
    h.act(Action::Extern(ExternAction::ToggleMark(b.clone())));
    h.act(Action::Extern(ExternAction::AskSendMany));
    match &h.app.ext.dialog {
        Some(ExternDialog::SendMany { items }) => {
            assert_eq!(items.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(), vec!["10", "30"]);
        }
        other => panic!("{other:?}"),
    }
    assert!(!h.app.busy());
    h.frame();
    // the same number twice is refused
    h.app.ext.dialog = Some(ExternDialog::SendMany { items: vec![(a.clone(), "10".into()), (b, "10".into())] });
    h.act(Action::Extern(ExternAction::Confirm));
    assert!(h.app.ext.status.as_ref().is_some_and(|s| s.1.contains("mehrfach")), "{:?}", h.app.ext.status);
    assert!(!h.app.busy());
}
