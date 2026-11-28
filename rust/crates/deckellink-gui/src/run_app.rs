//! Run time of the current transfer or drip feed run: elapsed time, estimate (simulation
//! or transmission time, corrected by the learned factor), remaining time and, at the end,
//! the measured time. Finished runs are stored in the run time history (learning).
//!
//! The run time starts when the first block is transmitted (in drip feed: when the CNC
//! requests the first telegram) and ends when DeckelLink has delivered the last block.
//! Blocks still buffered in the CNC may run a little longer; the learned factor absorbs
//! this systematically.

use std::path::PathBuf;

use deckellink_core::clock::Clock;
use deckellink_core::runtime::{self, Correction, RunMode, RuntimeRecord};
use deckellink_core::transfer::{SendResult, SendState};

use crate::app::DeckelApp;

#[derive(Debug, Clone, PartialEq)]
pub struct RunFinish {
    pub actual_s: f64,
    pub completed: bool,
    pub predicted_s: Option<f64>,
    /// Factor learned after this run (for the next estimate).
    pub next_correction: Correction,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunTracker {
    pub mode: RunMode,
    pub program: String,
    pub sha256: String,
    pub path: PathBuf,
    pub simulated: bool,
    /// Monotonic seconds when the first block was transmitted.
    pub started: Option<f64>,
    /// Estimate before correction (simulation or transmission time).
    pub raw_estimate: Option<f64>,
    pub correction: Correction,
    pub bytes_done: usize,
    pub bytes_total: usize,
    pub current_line: usize,
    pub total_lines: usize,
    pub previous: Option<RuntimeRecord>,
    pub finished: Option<RunFinish>,
}

impl RunTracker {
    pub fn predicted_total(&self) -> Option<f64> {
        self.raw_estimate.map(|raw| self.correction.apply(raw))
    }

    pub fn elapsed(&self, now: f64) -> f64 {
        match (&self.finished, self.started) {
            (Some(finish), _) => finish.actual_s,
            (None, Some(start)) => (now - start).max(0.0),
            (None, None) => 0.0,
        }
    }

    pub fn estimate_basis(&self) -> &'static str {
        match self.mode {
            RunMode::DripFeed => "Simulation des Programms (Vorschübe, Eilgang-Annahme)",
            RunMode::Send => "Übertragungszeit aus Baudrate und Datenmenge",
        }
    }
}

/// Bits per character on the line (start + data + parity + stop).
fn bits_per_char(app: &DeckelApp) -> u32 {
    let serial = &app.profile.serial;
    let parity = u32::from(!matches!(serial.parity, deckellink_core::model::Parity::None));
    let stop = match serial.stop_bits {
        deckellink_core::model::StopBits::One => 1,
        _ => 2,
    };
    1 + u32::from(serial.data_bits) + parity + stop
}

impl DeckelApp {
    pub(crate) fn monotonic(&self) -> f64 {
        self.run_clock.monotonic()
    }

    /// Start tracking (called when a confirmed send or drip feed starts).
    pub(crate) fn start_run_tracking(&mut self, drip_feed: bool) {
        let Some(program) = self.program.clone() else { return };
        let mode = if drip_feed { RunMode::DripFeed } else { RunMode::Send };
        let simulated = self.simulation();
        let sha256 = program.analysis.sha256.clone();
        let raw_estimate = match (mode, &program.payload) {
            (RunMode::Send, Some(payload)) => {
                let bits = bits_per_char(self);
                Some(runtime::transmission_estimate_s(payload.data.len(), self.profile.serial.baud_rate, bits))
            }
            _ => None,
        };
        if mode == RunMode::DripFeed {
            // the simulation gives the estimate and the live view of the whole program
            let same = self.sim.follow_path.as_ref() == Some(&program.path) && self.sim.playback.is_some();
            if !same {
                let text = String::from_utf8_lossy(&program.original).replace('\u{4}', "");
                self.sim_tools_from_db();
                self.sim.load_text(text, &program.file_name());
            }
            self.sim.follow_path = Some(program.path.clone());
            self.sim.follow_enabled = true;
            self.sim.follow_line = None;
        }
        self.run = Some(RunTracker {
            mode,
            program: program.file_name(),
            sha256: sha256.clone(),
            path: program.path.clone(),
            simulated,
            started: None,
            raw_estimate,
            correction: self.runtime_history.correction(mode, simulated),
            bytes_done: 0,
            bytes_total: 0,
            current_line: 0,
            total_lines: 0,
            previous: self.runtime_history.last_run_of(&sha256, mode, simulated).cloned(),
            finished: None,
        });
    }

    /// Progress of the running transfer.
    pub(crate) fn run_progress(&mut self, progress: &deckellink_core::transfer::TransferProgress) {
        let now = self.monotonic();
        let Some(run) = self.run.as_mut() else { return };
        if run.finished.is_some() {
            return;
        }
        run.bytes_done = progress.bytes_done;
        run.bytes_total = progress.bytes_total;
        run.current_line = progress.current_line;
        run.total_lines = progress.total_lines;
        if run.started.is_none() && (progress.current_line >= 1 || progress.bytes_done > 0) {
            run.started = Some(now);
        }
    }

    /// Fill in the simulation estimate as soon as the simulation is ready (every frame).
    pub(crate) fn run_update(&mut self) {
        let ready = self.sim.playback.as_ref().map(|p| p.total).filter(|_| !self.sim.busy);
        let Some(run) = self.run.as_mut() else { return };
        if run.mode == RunMode::DripFeed
            && run.raw_estimate.is_none()
            && self.sim.follow_path.as_ref() == Some(&run.path)
        {
            if let Some(total) = ready {
                run.raw_estimate = Some(total);
            }
        }
    }

    /// Remaining time (seconds) of the running run, if it can be estimated.
    pub fn run_remaining(&self) -> Option<f64> {
        let run = self.run.as_ref()?;
        if run.finished.is_some() {
            return Some(0.0);
        }
        let now = self.monotonic();
        match run.mode {
            RunMode::DripFeed => {
                let playback =
                    self.sim.playback.as_ref().filter(|_| self.sim.follow_path.as_ref() == Some(&run.path))?;
                let line = self.sim.follow_line.unwrap_or(0);
                let done = if line == 0 { 0.0 } else { playback.time_until_line(line) };
                Some(run.correction.apply((playback.total - done).max(0.0)))
            }
            RunMode::Send => {
                let elapsed = run.elapsed(now);
                if run.bytes_done > 0 && elapsed > 0.0 {
                    #[allow(clippy::cast_precision_loss)]
                    let rate = run.bytes_done as f64 / elapsed;
                    #[allow(clippy::cast_precision_loss)]
                    let left = run.bytes_total.saturating_sub(run.bytes_done) as f64;
                    Some(left / rate)
                } else {
                    run.predicted_total().map(|p| (p - elapsed).max(0.0))
                }
            }
        }
    }

    fn book_run_tool_times(&mut self, actual_s: f64) {
        let Some(run) = self.run.as_ref() else { return };
        let Some(playback) = self.sim.playback.as_ref().filter(|_| self.sim.follow_path.as_ref() == Some(&run.path))
        else {
            return;
        };
        let times = deckellink_core::toolusage::scale_times(
            &deckellink_core::toolusage::tool_times(&playback.result),
            actual_s,
        );
        let source = format!("Nachladebetrieb {}", run.program);
        let now = self.run_clock.now();
        match self.tool_usage.book(&times, &source, &now) {
            Ok(()) if !times.is_empty() => self.log.info(format!("Standzeit gebucht: {} Werkzeug(e)", times.len())),
            Ok(()) => {}
            Err(err) => self.log.warn(format!("Standzeit nicht gespeichert: {err}")),
        }
    }

    /// Finish tracking and store the run (learning).
    pub(crate) fn finish_run_tracking(&mut self, result: &SendResult) {
        let now = self.monotonic();
        let clock_now = self.run_clock.now();
        let Some(run) = self.run.as_mut() else { return };
        if run.finished.is_some() {
            return;
        }
        let completed = result.state == SendState::Completed;
        let actual_s = match run.started {
            Some(start) => (now - start).max(0.0),
            None => result.duration_s.max(0.0),
        };
        let predicted = run.predicted_total();
        let record = runtime::record(
            &clock_now,
            &run.program,
            &run.sha256,
            run.mode,
            run.simulated,
            run.raw_estimate.unwrap_or(0.0),
            predicted.unwrap_or(0.0),
            actual_s,
            completed,
            &result.profile_id,
        );
        let (mode, simulated) = (run.mode, run.simulated);
        let started = run.started.is_some();
        if started {
            if let Err(err) = self.runtime_history.append(record) {
                self.log.warn(format!("Laufzeit nicht gespeichert: {err}"));
            }
        }
        // tool life: real, complete drip feed runs book the measured time onto the tools,
        // split by the simulated cutting time of each tool
        if completed && started && !simulated && mode == RunMode::DripFeed {
            self.book_run_tool_times(actual_s);
        }
        let next_correction = self.runtime_history.correction(mode, simulated);
        if let Some(run) = self.run.as_mut() {
            run.finished = Some(RunFinish { actual_s, completed, predicted_s: predicted, next_correction });
        }
        if mode == RunMode::DripFeed || actual_s >= crate::backup_app::NOTIFY_MIN_SEND_S {
            let program = self.run.as_ref().map(|r| r.program.clone()).unwrap_or_default();
            let mut lines = vec![
                format!("Programm: {program}"),
                format!("Ergebnis: {}", if completed { "vollständig übertragen" } else { "abgebrochen" }),
                format!("Laufzeit: {}", crate::logic::format_duration(actual_s)),
            ];
            if let Some(p) = predicted {
                lines.push(format!("Vorher geschätzt: {}", crate::logic::format_duration(p)));
            }
            if mode == RunMode::DripFeed && completed {
                lines.push("Die CNC arbeitet die gepufferten Sätze noch ab – Maschine beobachten.".into());
            }
            let title = format!("{} {}", mode.label(), if completed { "beendet" } else { "abgebrochen" });
            self.notify_run_end(title, lines);
        }
        self.log.info(format!(
            "Laufzeit {}: {:.1} s (geschätzt {}), abgeschlossen: {completed}",
            mode.label(),
            actual_s,
            predicted.map_or_else(|| "-".to_string(), |p| format!("{p:.1} s"))
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predicted_total_uses_the_correction() {
        let run = RunTracker {
            mode: RunMode::DripFeed,
            program: "P".into(),
            sha256: "x".into(),
            path: PathBuf::from("P.nc"),
            simulated: true,
            started: Some(10.0),
            raw_estimate: Some(100.0),
            correction: Correction { factor: 1.5, runs: 3 },
            bytes_done: 0,
            bytes_total: 0,
            current_line: 0,
            total_lines: 0,
            previous: None,
            finished: None,
        };
        assert!((run.predicted_total().unwrap() - 150.0).abs() < 1e-9);
        assert!((run.elapsed(25.0) - 15.0).abs() < 1e-9);
    }
}
