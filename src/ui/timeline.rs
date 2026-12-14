use super::{App, Args, Slider, Ui, View, World, heading};
use anyhow::{Result, ensure};
use collider::sim::checkpoint;
use std::{
    collections::VecDeque,
    fs::File,
    path::{Path, PathBuf},
};

struct Frame {
    step: u64,
    time: f64,
    bytes: Vec<u8>,
}

pub(super) struct Timeline {
    frames: VecDeque<Frame>,
    bytes: usize,
    interval: u64,
    recording: bool,
    index: usize,
    uhd: bool,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            frames: VecDeque::new(),
            bytes: 0,
            interval: 10,
            recording: false,
            index: 0,
            uhd: false,
        }
    }
}

impl Timeline {
    fn capture(&mut self, w: &World) -> Result<()> {
        const LIMIT: usize = 128 << 20;
        let bytes = checkpoint::encode(w)?;
        ensure!(
            bytes.len() <= LIMIT,
            "One state exceeds the 128 MiB timeline budget"
        );
        while self.frames.back().is_some_and(|f| f.step >= w.steps) {
            self.bytes -= self.frames.pop_back().unwrap().bytes.capacity();
        }
        while !self.frames.is_empty()
            && (self.bytes + bytes.capacity() > LIMIT || self.frames.len() >= 600)
        {
            self.bytes -= self.frames.pop_front().unwrap().bytes.capacity();
        }
        self.bytes += bytes.capacity();
        self.frames.push_back(Frame {
            step: w.steps,
            time: w.time,
            bytes,
        });
        self.index = self.frames.len() - 1;
        Ok(())
    }

    fn export(&self, view: &mut View, dir: &Path) -> Result<()> {
        let mut out = Output::new(dir, self.uhd)?;
        for f in &self.frames {
            out.write(view, &checkpoint::decode(&f.bytes)?)?;
        }
        Ok(())
    }
}

impl App {
    pub(super) fn advance(&mut self) -> Result<()> {
        self.instruments.tick(&mut self.w);
        self.w.try_step()?;
        if self.timeline.recording
            && self
                .timeline
                .frames
                .back()
                .is_none_or(|f| self.w.steps.saturating_sub(f.step) >= self.timeline.interval)
        {
            self.record_frame();
        }
        Ok(())
    }

    fn record_frame(&mut self) {
        if let Err(e) = self.timeline.capture(&self.w) {
            self.timeline.recording = false;
            self.message = e.to_string();
        }
    }

    pub(super) fn timeline_controls(&mut self, ui: &mut Ui) {
        heading(ui, "SOLVER TIMELINE");
        ui.add(
            Slider::new(&mut self.timeline.interval, 1..=1000)
                .logarithmic(true)
                .text("Step interval"),
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .toggle_value(&mut self.timeline.recording, "Record")
                .changed()
                && self.timeline.recording
            {
                self.record_frame();
            }
            if ui.button("Mark frame").clicked() {
                self.record_frame();
            }
            if ui.button("Clear").clicked() {
                self.timeline = Timeline::default();
            }
        });
        let t = &mut self.timeline;
        ui.small(format!(
            "{} / 600 frames · {:.1} / 128 MiB",
            t.frames.len(),
            t.bytes as f64 / 1048576.
        ));
        if t.frames.is_empty() {
            return;
        }
        let last = t.frames.len() - 1;
        let mut index = t.index;
        let mut seek = ui
            .add(Slider::new(&mut index, 0..=last).text("Frame"))
            .changed();
        let frame = &t.frames[index];
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!("Step {} · t {:.6}", frame.step, frame.time));
            seek |= ui.button("Restore").clicked();
        });
        ui.small(
            "Seek pauses and clears queued pulses. Recording from here replaces later frames.",
        );
        if seek {
            match checkpoint::decode(&frame.bytes) {
                Ok(w) => {
                    t.index = index;
                    t.recording = false;
                    self.w = w;
                    self.count = self.w.len();
                    self.paused = true;
                    self.instruments = Default::default();
                    self.selected = None;
                    self.view.clear_trails();
                    self.history.clear();
                    self.measure();
                }
                Err(e) => self.message = e.to_string(),
            }
            return;
        }
        ui.checkbox(&mut t.uhd, "4K UHD (default: 1080p)");
        if ui.button("Export recorded PNGs…").clicked()
            && let Some(parent) = rfd::FileDialog::new().pick_folder()
        {
            self.paused = true;
            let dir = parent.join(format!("sequence-{}", super::stamp()));
            self.view.clear_trails();
            self.message = match t.export(&mut self.view, &dir) {
                Ok(()) => format!("Saved {}", dir.display()),
                Err(e) => format!("{e:#}"),
            };
            self.view.clear_trails();
        }
    }
}

struct Output {
    dir: PathBuf,
    rows: csv::Writer<File>,
    uhd: bool,
    count: usize,
}

impl Output {
    fn new(dir: &Path, uhd: bool) -> Result<Self> {
        std::fs::create_dir(dir)?;
        let mut rows = csv::Writer::from_writer(File::create_new(dir.join("frames.csv"))?);
        rows.write_record(["file", "step", "time", "particles"])?;
        Ok(Self {
            dir: dir.to_owned(),
            rows,
            uhd,
            count: 0,
        })
    }

    fn write(&mut self, view: &mut View, w: &World) -> Result<()> {
        let name = format!("{:06}.png", self.count);
        view.render_png(w, &self.dir.join(&name), self.uhd)?;
        self.rows.serialize((name, w.steps, w.time, w.len()))?;
        self.rows.flush()?;
        self.count += 1;
        Ok(())
    }
}

pub(crate) struct Sequence {
    view: View,
    out: Output,
}

impl Sequence {
    pub(crate) fn start(args: &Args, w: &World) -> Result<Option<Self>> {
        let Some(dir) = &args.sequence else {
            return Ok(None);
        };
        let mut view = View::offscreen()?;
        view.voxels = args.voxels;
        view.cinematic = !args.ortho && !args.voxels;
        view.resolution = args.bins;
        view.trails = w.len() <= 4096;
        let mut movie = Self {
            view,
            out: Output::new(dir, args.uhd)?,
        };
        movie.write(w)?;
        Ok(Some(movie))
    }
    pub(crate) fn write(&mut self, w: &World) -> Result<()> {
        self.out.write(&mut self.view, w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewind_replays_exactly_and_rerecording_branches() -> Result<()> {
        let mut w = collider::demo::Demo::Gas.build(29, Some(12));
        let mut t = Timeline::default();
        for _ in 0..4 {
            t.capture(&w)?;
            w.try_step()?;
        }
        let mut replay = checkpoint::decode(&t.frames[1].bytes)?;
        replay.try_step()?;
        assert_eq!(checkpoint::encode(&replay)?, t.frames[2].bytes);
        replay.cfg.drag = 0.3;
        t.capture(&replay)?;
        assert_eq!(t.frames.len(), 3);
        assert_eq!(checkpoint::decode(&t.frames[2].bytes)?.cfg.drag, 0.3);
        Ok(())
    }
}
