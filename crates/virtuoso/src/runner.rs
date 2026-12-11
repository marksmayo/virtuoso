//! Runs a flow's commands on a device.

use crate::device::{Act, Device, Key, LaunchOptions, Lift, Orientation};
use crate::flow::{Cmd, Flow, Selector, Step, TapOn};
use crate::js::Js;
use crate::screen::{Rect, ScreenTree};
use crate::select::select;
use anyhow::{anyhow, bail, Result};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct RunOptions {
    /// How long a command waits for its element (Maestro: 17 s).
    pub lookup_timeout: Duration,
    /// The same for optional commands (Maestro: 7 s).
    pub optional_lookup_timeout: Duration,
    /// How long `when: visible:` waits before it is false.
    pub condition_timeout: Duration,
    pub settle_timeout: Duration,
    /// `-e` variables; a flow's own `env:` wins over them, as in Maestro.
    pub env: Vec<(String, String)>,
    /// Where takeScreenshot and recordings go.
    pub output_dir: Option<PathBuf>,
    /// Record each flow to `<flow name>.mp4` in the output folder.
    pub video: bool,
    /// Launches run UIKit's animations at a tenth of their length (iOS): what a run does unless
    /// `--keep-animations`, as it turns Android's animations off.
    pub fast_animations: bool,
    /// A text selector the tree has not shown by the end of its wait is looked for in the
    /// text drawn on the screen (`Device::recognize_text`). An absence check (assertNotVisible,
    /// a `notVisible` wait or condition) reads the tree only. On unless VIRTUOSO_TEXT_RECOGNITION
    /// is `0`, `off`, `false` or `no`.
    pub text_recognition: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions {
            lookup_timeout: Duration::from_secs(17),
            optional_lookup_timeout: Duration::from_secs(7),
            condition_timeout: Duration::from_secs(7),
            settle_timeout: Duration::from_secs(10),
            env: vec![],
            output_dir: None,
            video: false,
            fast_animations: false,
            text_recognition: crate::recognize::enabled(std::env::var("VIRTUOSO_TEXT_RECOGNITION").ok().as_deref()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowStatus {
    Passed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    Passed,
    Failed,
    /// An optional command that failed.
    Warned,
    /// A `when:` that did not hold.
    Skipped,
}

#[derive(Debug, Clone)]
pub struct StepResult {
    pub name: String,
    pub depth: usize,
    pub status: StepStatus,
    pub duration: Duration,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FlowResult {
    pub name: String,
    pub status: FlowStatus,
    pub steps: Vec<StepResult>,
    pub duration: Duration,
    pub error: Option<String>,
}

/// Why a step did not pass: a failure, or a condition that skipped it.
enum Outcome {
    Done,
    Skipped,
}

pub type StepCallback<'a> = Box<dyn FnMut(&StepResult) + 'a>;

pub struct Runner<'a> {
    dev: &'a mut dyn Device,
    opts: RunOptions,
    js: Js,
    app_id: Option<String>,
    flow_dir: PathBuf,
    steps: Vec<StepResult>,
    depth: usize,
    copied: Option<String>,
    /// Variables' values (with their names), kept out of step names and errors.
    secrets: Vec<(String, String)>,
    /// Flow files run by runFlow, parsed: the file is read each time, and parsed again only
    /// when its text changed (a subflow in a loop, a shared one run by each step or flow).
    parsed: Subflows,
    /// Called with each finished step, for live output.
    pub on_step: Option<StepCallback<'a>>,
    /// When the last command that may have changed the app ended: `when: visible:` waits
    /// until the condition timeout has passed since then, so checks for popups that never
    /// show share one wait (as in speedrun) instead of taking the whole timeout each.
    last_change: Instant,
    /// The step running is a link, and the one after it waits first for something to show
    /// (`checks_visible`).
    next_checks_visible: bool,
    /// The last command was a link the device says cannot prompt (`link_cannot_prompt`): a
    /// check for its "Open in" prompt next reads the screen once. Any command but a runFlow
    /// (which holds the check) ends it.
    prompt_ruled_out: bool,
    /// Each lone symbol as the device renders it (`None`: it cannot), asked once a run.
    glyphs: std::collections::HashMap<String, Option<Vec<crate::glyph::Gray>>>,
}

/// Subflows parsed, by path, with the text they were parsed from: one run's flows share them.
pub type Subflows = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<PathBuf, (String, std::rc::Rc<crate::flow::Flow>)>>>;

impl<'a> Runner<'a> {
    /// The subflows parsed by the run's other flows (a shared login.yaml), to take from.
    pub fn with_subflows(mut self, parsed: Subflows) -> Self {
        self.parsed = parsed;
        self
    }

    pub fn new(dev: &'a mut dyn Device, opts: RunOptions) -> Self {
        let js = Js::new(dev.platform());
        Runner { dev, opts, js, app_id: None, flow_dir: PathBuf::from("."), steps: vec![], depth: 0, copied: None, secrets: vec![], parsed: Default::default(), on_step: None, last_change: Instant::now(), next_checks_visible: false, prompt_ruled_out: false, glyphs: Default::default() }
    }

    pub fn run_flow(&mut self, flow: &Flow) -> FlowResult {
        let start = Instant::now();
        let name = flow_name(flow);
        self.app_id = flow.config.app_id.clone();
        if let Some(dir) = flow.path.as_ref().and_then(|p| p.parent()) {
            self.flow_dir = dir.to_path_buf();
        }
        self.js.set_module_dirs(vec![self.flow_dir.clone()]);
        let mut error = self.setup_env(flow).err().map(|e| e.to_string());
        let recording = error.is_none() && self.opts.video;
        if recording {
            let started = self.output_file(&name, "mp4").and_then(|p| self.dev.start_recording(&p));
            error = started.err().map(|e| format!("could not record a video: {e}"));
        }
        if error.is_none() {
            error = self.run_steps(&flow.config.on_flow_start).err().map(|e| e.to_string());
        }
        if error.is_none() {
            error = self.run_steps(&flow.commands).err().map(|e| e.to_string());
        }
        // onFlowComplete runs whatever happened before, as in Maestro.
        let after = self.run_steps(&flow.config.on_flow_complete).err().map(|e| e.to_string());
        if recording {
            // A video that cannot be saved does not fail a flow that passed.
            let _ = self.dev.stop_recording();
        }
        let error = error.or(after).map(|e| self.mask(e));
        FlowResult {
            name,
            status: if error.is_some() { FlowStatus::Failed } else { FlowStatus::Passed },
            steps: std::mem::take(&mut self.steps),
            duration: start.elapsed(),
            error,
        }
    }

    fn setup_env(&mut self, flow: &Flow) -> Result<()> {
        // Lent out and put back: not copied for each flow.
        let env = std::mem::take(&mut self.opts.env);
        for (k, v) in &env {
            self.js.set_var(k, v);
            self.keep_secret(k, v);
        }
        self.opts.env = env;
        if let Some(path) = &flow.path {
            self.js.set_var("MAESTRO_FILENAME", &path.file_stem().unwrap_or_default().to_string_lossy());
        }
        self.js.set_var("MAESTRO_DEVICE_UDID", &self.dev.id());
        for (k, v) in &flow.config.env {
            let v = self.js.expand(v)?;
            self.js.set_var(k, &v);
            self.keep_secret(k, &v);
        }
        Ok(())
    }

    /// A variable's value is masked wherever the run reports text. Very short values are
    /// left alone: masking "1" or "on" would garble every message.
    fn keep_secret(&mut self, name: &str, value: &str) {
        if value.chars().count() >= 4 && !self.secrets.iter().any(|(_, v)| v == value) {
            self.secrets.push((name.to_string(), value.to_string()));
            // Longest first, so a value inside another is not masked first.
            crate::sort::sort_small_by_key(&mut self.secrets, |(_, v)| std::cmp::Reverse(v.len()));
        }
    }

    /// `text` with every variable's value shown as its reference, `${NAME}`: the same String,
    /// not a copy, when no value occurs in it.
    fn mask(&self, text: String) -> String {
        self.secrets.iter().fold(text, |t, (k, v)| if t.contains(v.as_str()) { t.replace(v.as_str(), &format!("${{{k}}}")) } else { t })
    }

    /// Runs steps until one fails; that failure is returned.
    fn run_steps(&mut self, steps: &[Step]) -> Result<()> {
        for (n, step) in steps.iter().enumerate() {
            let start = Instant::now();
            let name = match &step.label {
                Some(l) => self.mask(l.clone()),
                None => self.mask(describe(&step.cmd)),
            };
            // Its slot goes before the nested steps recorded while it runs: filled in after,
            // rather than inserted, which would shift every one of them.
            let at = self.steps.len();
            self.steps.push(StepResult { name: String::new(), depth: 0, status: StepStatus::Passed, duration: Duration::ZERO, error: None });
            self.depth += 1;
            let depth = self.depth;
            let next = steps.get(n + 1).map(|next| &next.cmd);
            self.dev.next_step_reads(next.is_some_and(starts_with_a_lookup));
            self.dev.next_step_types(next.is_some_and(types));
            self.dev.next_step_expects(next.and_then(expected_text).as_deref());
            self.dev.next_step_expects_id(next.and_then(expected_id).as_deref());
            // Looked for only after a link (it may read a flow file).
            let checks = matches!(step.cmd, Cmd::OpenLink { .. }) && next.is_some_and(|next| self.checks_visible(next, &self.flow_dir, 0));
            self.next_checks_visible = checks;
            let outcome = self.exec(&step.cmd, step.optional);
            // As in Maestro, only a command that completes: one skipped by its condition, or
            // one that failed (optional or not), leaves the window where it was.
            if matches!(outcome, Ok(Outcome::Done)) && may_change_the_app(&step.cmd) {
                self.last_change = Instant::now();
            }
            self.depth -= 1;
            let (status, error) = match &outcome {
                Ok(Outcome::Done) => (StepStatus::Passed, None),
                Ok(Outcome::Skipped) => (StepStatus::Skipped, None),
                Err(e) if step.optional => (StepStatus::Warned, Some(self.mask(e.to_string()))),
                Err(e) => (StepStatus::Failed, Some(self.mask(e.to_string()))),
            };
            let result = StepResult { name, depth, status, duration: start.elapsed(), error };
            if let Some(cb) = self.on_step.as_mut() {
                cb(&result);
            }
            self.steps[at] = result;
            if status == StepStatus::Failed {
                return Err(outcome.err().unwrap());
            }
        }
        Ok(())
    }

    fn app(&self, given: &Option<String>) -> Result<String> {
        let app = given.as_deref().or(self.app_id.as_deref()).ok_or_else(|| anyhow!("no appId: give one in the flow header"))?;
        Ok(self.js.expand(app)?.into_owned())
    }

    fn exec(&mut self, cmd: &Cmd, optional: bool) -> Result<Outcome> {
        if !matches!(cmd, Cmd::RunFlow(_)) {
            self.prompt_ruled_out = false;
        }
        match cmd {
            Cmd::LaunchApp(l) => {
                let app = self.app(&l.app_id)?;
                let opts = LaunchOptions {
                    clear_state: l.clear_state,
                    stop_app: l.stop_app.unwrap_or(true),
                    permissions: l.permissions.clone(),
                    arguments: l
                        .arguments
                        .iter()
                        .map(|(k, v)| Ok((k.clone(), self.js.expand(&crate::flow::scalar(v).unwrap_or_default())?.into_owned())))
                        .collect::<Result<_>>()?,
                    clear_keychain: l.clear_keychain,
                    fast_animations: self.opts.fast_animations,
                };
                if !l.permissions.is_empty() && !self.dev.launch_sets_permissions() {
                    self.dev.set_permissions(&app, &l.permissions)?;
                }
                self.dev.launch_app(&app, &opts)?;
            }
            Cmd::TapOn(t) => self.tap(t, optional)?,
            Cmd::AssertVisible(sel) => {
                self.find(sel, optional)?;
            }
            Cmd::Back => {
                self.act(Act::Key(Key::Back))?;
            }
            Cmd::RunFlow(r) => {
                let take = match &r.when {
                    Some(when) => self.condition(when)?,
                    None => true,
                };
                let (file, commands) = if take { (&r.file, &r.commands) } else { (&r.else_file, &r.else_commands) };
                if !take && file.is_none() && commands.is_empty() {
                    return Ok(Outcome::Skipped);
                }
                self.with_env(&r.env)?;
                match file {
                    Some(file) => self.run_file(file)?,
                    None => self.run_steps(commands)?,
                }
            }
            Cmd::Repeat { times, while_, commands } => {
                let times: Option<u64> = match times {
                    Some(t) => Some(self.js.expand(t)?.trim().parse::<f64>().map_err(|_| anyhow!("times must be a number"))? as u64),
                    None => None,
                };
                if times.is_none() && while_.is_none() {
                    bail!("repeat needs `times` or `while`");
                }
                let mut n = 0;
                while times.is_none_or(|t| n < t) {
                    if let Some(cond) = while_ {
                        if !self.condition(cond)? {
                            break;
                        }
                    }
                    self.run_steps(commands)?;
                    n += 1;
                }
            }
            Cmd::Retry(r) => {
                let max: u32 = match &r.max_retries {
                    Some(m) => self.js.expand(m)?.trim().parse().map_err(|_| anyhow!("maxRetries must be a number"))?,
                    None => 1,
                };
                self.with_env(&r.env)?;
                let mut attempt = 0;
                loop {
                    let first = self.steps.len();
                    let result = match &r.file {
                        Some(file) => self.run_file(file),
                        None => self.run_steps(&r.commands),
                    };
                    match result {
                        Ok(()) => break,
                        Err(e) if attempt >= max.min(MAX_RETRIES) => return Err(e),
                        Err(_) => {
                            // This attempt's failures are not the flow's.
                            for s in &mut self.steps[first..] {
                                if s.status == StepStatus::Failed {
                                    s.status = StepStatus::Warned;
                                }
                            }
                            attempt += 1;
                        }
                    }
                }
            }
            Cmd::RunScript { file, env, when } => {
                if let Some(when) = when {
                    if !self.condition(when)? {
                        return Ok(Outcome::Skipped);
                    }
                }
                let file = self.js.expand(file)?;
                let path = self.flow_dir.join(&*file);
                let code = std::fs::read_to_string(&path).map_err(|e| anyhow!("runScript {}: {e}", path.display()))?;
                // A relative require() looks beside the script first, then in the flow's folder.
                let script_dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                self.js.set_module_dirs(vec![script_dir, self.flow_dir.clone()]);
                let result = self.js.run_script(&code, env);
                self.js.set_module_dirs(vec![self.flow_dir.clone()]);
                result?;
            }
            Cmd::SetOrientation { orientation } => {
                let o = self.js.expand(orientation)?;
                let o = Orientation::parse(&o).ok_or_else(|| anyhow!("`{o}` is not an orientation (PORTRAIT, LANDSCAPE_LEFT, LANDSCAPE_RIGHT, UPSIDE_DOWN)"))?;
                self.dev.set_orientation(o)?;
                self.settle()?;
            }
            Cmd::SetLocation { latitude, longitude } => {
                let lat = self.number(latitude)?;
                let lon = self.number(longitude)?;
                self.dev.set_location(lat, lon)?;
            }
            Cmd::Travel { points, speed } => self.travel(points, speed.unwrap_or(4.0))?,
            Cmd::SetAirplaneMode { enabled } => self.dev.set_airplane_mode(Some(*enabled))?,
            Cmd::ToggleAirplaneMode => self.dev.set_airplane_mode(None)?,
            Cmd::SetDarkMode { enabled } => self.dev.set_dark_mode(Some(*enabled))?,
            Cmd::ToggleDarkMode => self.dev.set_dark_mode(None)?,
            Cmd::AssertDarkMode { dark } => {
                let now = self.dev.dark_mode()?;
                if now != *dark {
                    let name = |d: bool| if d { "dark" } else { "light" };
                    bail!("expected {} mode, but the device is in {} mode", name(*dark), name(now));
                }
            }
            Cmd::SetPermissions { app_id, permissions } => {
                let app = self.app(app_id)?;
                self.dev.set_permissions(&app, permissions)?;
            }
            Cmd::AddMedia { files } => {
                let paths: Vec<PathBuf> = files.iter().map(|f| Ok(self.flow_dir.join(&*self.js.expand(f)?))).collect::<Result<_>>()?;
                if let Some(missing) = paths.iter().find(|p| !p.exists()) {
                    bail!("addMedia: {} does not exist", missing.display());
                }
                let refs: Vec<&std::path::Path> = paths.iter().map(|p| p.as_path()).collect();
                self.dev.add_media(&refs)?;
            }
            Cmd::TakeScreenshot { path, crop_on } => {
                let png = self.screenshot(crop_on.as_ref(), optional)?;
                let out = self.output_file(&self.js.expand(path)?, "png")?;
                std::fs::write(&out, png)?;
            }
            Cmd::AssertScreenshot { path, threshold, crop_on } => {
                let png = self.screenshot(crop_on.as_ref(), optional)?;
                let mut name = self.js.expand(path)?.into_owned();
                if !name.to_ascii_lowercase().ends_with(".png") {
                    name.push_str(".png");
                }
                let reference = self.flow_dir.join(&name);
                if !reference.exists() {
                    // The first run records what the screen looks like.
                    std::fs::write(&reference, &png)?;
                } else {
                    // Row by row: two screenshots decoded whole were the most memory a flow used.
                    let alike = crate::image_util::similarity_png(&std::fs::read(&reference)?, &png)?;
                    let needed = threshold.unwrap_or(95.0);
                    if alike < needed {
                        let diff = self.output_file(&format!("{}_actual", name.trim_end_matches(".png")), "png")?;
                        std::fs::write(&diff, &png)?;
                        bail!("the screen is {alike:.1}% like {name}, below {needed}% (it is saved as {})", diff.display());
                    }
                }
            }
            Cmd::StartRecording { path } => {
                let out = self.output_file(&self.js.expand(path)?, "mp4")?;
                self.dev.start_recording(&out)?;
            }
            Cmd::StopRecording => self.dev.stop_recording()?,
            Cmd::StopApp { app_id } => {
                let app = self.app(app_id)?;
                self.dev.stop_app(&app)?;
            }
            Cmd::KillApp { app_id } => {
                let app = self.app(app_id)?;
                self.dev.kill_app(&app)?;
            }
            Cmd::ClearState { app_id } => {
                let app = self.app(app_id)?;
                self.dev.clear_state(&app)?;
            }
            Cmd::ClearKeychain => self.dev.clear_keychain()?,
            Cmd::OpenLink { link, browser, .. } => {
                let link = self.js.expand(link)?;
                let app = if *browser { None } else { self.app(&None).ok() };
                // On Android, a `when: visible:` check next (or first in the runFlow next, as
                // speedrun's confirm-link.yaml) watches the screen for its whole window anyway:
                // the link's settle (0.35-0.6 s a link on the emulator) only moved it later. Not
                // on iOS, where the link and its settle go in one request.
                if self.next_checks_visible && self.dev.platform() == "android" {
                    self.dev.open_link(&link, app.as_deref(), *browser)?;
                } else {
                    self.dev.open_link_and_settle(&link, app.as_deref(), *browser, Duration::from_millis(300), self.opts.settle_timeout)?;
                }
                self.prompt_ruled_out = self.dev.link_cannot_prompt();
            }
            Cmd::PressKey { key } => {
                let name = self.js.expand(key)?;
                let key = Key::parse(&name).ok_or_else(|| anyhow!("`{name}` is not a key virtuoso knows"))?;
                // With a keyboard up, Backspace and Enter are its own keys, as a person presses
                // them: an app can count only the deletes the keyboard makes (React Native's
                // onKeyPress), and the keyboard corrects the word it composed from typed key
                // events on an Enter key event ("hello" became "Hello"), not on its own key.
                let on_keyboard = if matches!(key, Key::Backspace | Key::Enter) { self.keyboard_key(key)? } else { None };
                match on_keyboard {
                    Some((x, y)) => self.act(Act::Tap(x, y))?,
                    None => self.act(Act::Key(key))?,
                };
            }
            // The device returns once the keyboard has gone.
            Cmd::HideKeyboard => {
                self.dev.await_keyboard(KEYBOARD_WAIT, REST_POLL)?;
                self.dev.hide_keyboard_and_settle(Duration::from_millis(300), self.opts.settle_timeout)?
            }
            Cmd::Swipe(sw) => self.swipe(sw, optional)?,
            Cmd::Scroll => {
                let rect = self.dev.screen_rect()?;
                let (from, to) = self.direction_points("UP", &rect, None)?;
                self.act(Act::Swipe(from, to, 400, Lift::Fling))?;
            }
            Cmd::ScrollUntilVisible(s) => self.scroll_until_visible(s)?,
            Cmd::InputText { text } => {
                let text = self.js.expand(text)?;
                self.type_text(&text)?;
            }
            Cmd::EraseText { chars } => {
                let n = match chars {
                    Some(c) => self.js.expand(c)?.trim().parse().map_err(|_| anyhow!("charactersToErase must be a number"))?,
                    None => 50,
                };
                let n = self.erase_count(n)?;
                self.act_typed(Act::Erase(n))?;
            }
            Cmd::InputRandom { kind, length } => {
                let text = self.random_text(*kind, *length)?;
                self.type_text(&text)?;
            }
            Cmd::CopyTextFrom(sel) => {
                let (screen, i) = self.find(sel, optional)?;
                let text = screen.elements[i].label().to_string();
                self.js.set_copied_text(&text);
                self.copied = Some(text);
            }
            Cmd::SetClipboard { text } => {
                let text = self.js.expand(text)?.into_owned();
                self.dev.set_clipboard(&text)?;
                self.js.set_copied_text(&text);
                self.copied = Some(text);
            }
            Cmd::PasteText => {
                let text = self.copied.clone().ok_or_else(|| anyhow!("nothing to paste: copyTextFrom or setClipboard first"))?;
                self.type_text(&text)?;
            }
            Cmd::AssertNotVisible(sel) => {
                let timeout = self.lookup_timeout(optional);
                self.wait_gone(sel, timeout)?;
            }
            Cmd::ExtendedWaitUntil { visible, not_visible, timeout_ms } => {
                let timeout = match timeout_ms {
                    Some(t) => self.millis(t)?,
                    None => self.opts.lookup_timeout,
                };
                if let Some(sel) = visible {
                    self.find_within(sel, timeout)?;
                }
                if let Some(sel) = not_visible {
                    self.wait_gone(sel, timeout)?;
                }
            }
            Cmd::AssertTrue { condition } => {
                if !self.js.truthy(condition)? {
                    bail!("Assertion is false: {condition}");
                }
            }
            Cmd::EvalScript { script } => {
                self.js.expand(script)?;
            }
            Cmd::WaitForAnimationToEnd { timeout_ms } => {
                let timeout = match timeout_ms {
                    Some(t) => self.millis(t)?,
                    None => Duration::from_secs(15),
                };
                self.dev.mark()?;
                self.dev.settle(Duration::ZERO, timeout)?;
            }
            Cmd::DragAndDrop { from, to, hold_ms, move_ms } => {
                let hold = match hold_ms {
                    Some(v) => self.millis(v)?,
                    None => Duration::from_millis(1000),
                };
                let moving = match move_ms {
                    Some(v) => self.millis(v)?,
                    None => Duration::from_millis(1000),
                };
                let a = self.anchor(from, optional)?;
                let b = self.anchor(to, optional)?;
                self.dev.drag(a, b, hold.as_millis() as u64, moving.as_millis() as u64)?;
                self.settle()?;
            }
            Cmd::OpenNotifications => {
                self.dev.open_notifications()?;
                self.settle()?;
            }
            Cmd::Alert { accept } => {
                let labels = if *accept { ACCEPT_LABELS } else { DISMISS_LABELS };
                let deadline = std::time::Instant::now() + self.opts.condition_timeout;
                let mut first = true;
                let button = loop {
                    let screen = self.look(&mut first)?;
                    let found = labels.iter().find_map(|want| {
                        (0..screen.elements.len()).find(|&i| screen.matchable(i) && same_label(screen.elements[i].label(), want))
                    });
                    if let Some(i) = found {
                        break Some(screen.elements[i].bounds.center());
                    }
                    if std::time::Instant::now() >= deadline {
                        break None;
                    }
                    std::thread::sleep(POLL);
                };
                let Some((x, y)) = button else { return Ok(Outcome::Skipped) };
                self.act(Act::Tap(x, y))?;
            }
            Cmd::Wait { ms } => std::thread::sleep(self.millis(ms)?),
            Cmd::RunShell { command, output, env, timeout_ms } => {
                let timeout = match timeout_ms {
                    Some(t) => self.millis(t)?,
                    None => RUN_SHELL_TIMEOUT,
                };
                let command = self.js.expand(command)?;
                let mut vars = vec![("MAESTRO_PLATFORM".to_string(), self.dev.platform().to_string()), ("MAESTRO_DEVICE_UDID".into(), self.dev.id())];
                for (k, v) in env {
                    vars.push((k.clone(), self.js.expand(v)?.into_owned()));
                }
                let text = run_shell(&command, &vars, timeout)?;
                if let Some(name) = output {
                    self.js.set_var(name, &text);
                }
            }
            #[allow(unreachable_patterns)]
            other => bail!("{} is not supported yet", describe(other)),
        }
        Ok(Outcome::Done)
    }

    fn with_env(&mut self, env: &[(String, String)]) -> Result<()> {
        for (k, v) in env {
            let v = self.js.expand(v)?;
            self.js.set_var(k, &v);
            self.keep_secret(k, &v);
        }
        Ok(())
    }

    /// Runs another flow file's commands (path relative to the current flow) in this run.
    fn run_file(&mut self, file: &str) -> Result<()> {
        let file = self.js.expand(file)?;
        let path = self.flow_dir.join(&*file);
        let flow = self.subflow(&path)?;
        let saved_dir = std::mem::replace(&mut self.flow_dir, path.parent().map(|p| p.to_path_buf()).unwrap_or_default());
        self.js.set_module_dirs(vec![self.flow_dir.clone()]);
        let result = (|| {
            for (k, v) in &flow.config.env {
                let v = self.js.expand(v)?;
                self.js.set_var(k, &v);
            }
            self.run_steps(&flow.config.on_flow_start)?;
            let r = self.run_steps(&flow.commands);
            let after = self.run_steps(&flow.config.on_flow_complete);
            r.and(after)
        })();
        self.flow_dir = saved_dir;
        self.js.set_module_dirs(vec![self.flow_dir.clone()]);
        result
    }

    /// The flow file at `path`, parsed: again only when its text changed since the last parse.
    fn subflow(&self, path: &std::path::Path) -> Result<std::rc::Rc<Flow>> {
        let text = std::fs::read_to_string(path).map_err(|e| anyhow!("runFlow {}: {e}", path.display()))?;
        let known = self.parsed.borrow().get(path).filter(|(was, _)| *was == text).map(|(_, flow)| flow.clone());
        if let Some(flow) = known {
            return Ok(flow);
        }
        let flow = std::rc::Rc::new(crate::flow::parse_flow(&text, Some(path))?);
        self.parsed.borrow_mut().insert(path.to_path_buf(), (text, flow.clone()));
        Ok(flow)
    }

    /// Whether the command first waits for something to show: a `when:` that is a `visible:`
    /// check alone (no `notVisible:`, platform or truth, any of which may be false at once), or
    /// a runFlow with no `when:` whose first step does, inline or in its file (in `dir`). A file
    /// named by a variable (not expanded ahead of its step), one with steps of its own to run
    /// first, or one that cannot be read: no.
    fn checks_visible(&self, cmd: &Cmd, dir: &std::path::Path, depth: usize) -> bool {
        let when = match cmd {
            Cmd::RunFlow(r) => r.when.as_ref(),
            Cmd::RunScript { when, .. } => when.as_ref(),
            _ => None,
        };
        if let Some(c) = when {
            return c.visible.is_some() && c.not_visible.is_none() && c.platform.is_none() && c.true_.is_none();
        }
        let Cmd::RunFlow(r) = cmd else { return false };
        if depth >= 4 {
            return false;
        }
        match &r.file {
            None => r.commands.first().is_some_and(|s| self.checks_visible(&s.cmd, dir, depth + 1)),
            Some(file) if !file.contains("${") => {
                let path = dir.join(file);
                let Ok(flow) = self.subflow(&path) else { return false };
                let inner = path.parent().unwrap_or(dir);
                flow.config.on_flow_start.is_empty() && flow.commands.first().is_some_and(|s| self.checks_visible(&s.cmd, inner, depth + 1))
            }
            Some(_) => false,
        }
    }

    /// Every part of a `when:` or `while:` must hold.
    fn condition(&mut self, c: &crate::flow::Condition) -> Result<bool> {
        if let Some(p) = &c.platform {
            if !self.js.expand(p)?.eq_ignore_ascii_case(self.dev.platform()) {
                return Ok(false);
            }
        }
        if let Some(t) = &c.true_ {
            if !self.js.truthy(t)? {
                return Ok(false);
            }
        }
        // A zero timeout still reads the screen once. Only the tree is looked at: a condition
        // mostly waits for a popup that never shows, and a recognition for each would slow
        // every flow that has one.
        let mut timeout = self.opts.condition_timeout.saturating_sub(self.last_change.elapsed());
        if let Some(sel) = &c.visible {
            let sel = self.expand_selector(sel)?;
            // A link that cannot prompt: the prompt is not coming, and one read tells whether
            // the app shows the text itself.
            if self.prompt_ruled_out && is_link_prompt(&sel) {
                timeout = Duration::ZERO;
            }
            if self.find_expanded(&sel, timeout, false, false).is_err() {
                return Ok(false);
            }
        }
        if let Some(sel) = &c.not_visible {
            if self.wait_gone(sel, timeout).is_err() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn number(&self, v: &str) -> Result<f64> {
        let v = self.js.expand(v)?;
        v.trim().parse().map_err(|_| anyhow!("`{v}` is not a number"))
    }

    /// A file in the output folder (the working directory without one), with `ext` added
    /// when the name has none.
    fn output_file(&self, name: &str, ext: &str) -> Result<PathBuf> {
        let dir = self.opts.output_dir.clone().unwrap_or_else(|| PathBuf::from("."));
        let mut path = dir.join(name);
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(path)
    }

    fn screenshot(&mut self, crop_on: Option<&Selector>, optional: bool) -> Result<Vec<u8>> {
        let png = self.dev.screenshot()?;
        let Some(sel) = crop_on else { return Ok(png) };
        let (screen, i) = self.find(sel, optional)?;
        let b = screen.elements[i].bounds;
        Ok(crate::image_util::encode(&crate::image_util::crop_png(&png, b.left, b.top, b.right, b.bottom)?))
    }

    /// Walks the location through the points at `speed` m/s, one update a second.
    fn travel(&mut self, points: &[String], speed: f64) -> Result<()> {
        let pts: Vec<(f64, f64)> = points
            .iter()
            .map(|p| {
                let p = self.js.expand(p)?;
                let (a, b) = p.split_once(',').ok_or_else(|| anyhow!("`{p}` is not latitude,longitude"))?;
                Ok((a.trim().parse()?, b.trim().parse()?))
            })
            .collect::<Result<_>>()?;
        let Some(&first) = pts.first() else { bail!("travel needs points") };
        // Each update is due when the speed says, counted from the first: the time an update
        // takes to set (a simctl or adb call) comes out of the pause before the next.
        let mut due = std::time::Instant::now();
        self.dev.set_location(first.0, first.1)?;
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            let secs = haversine_m(a, b) / speed.max(0.001);
            let steps = (secs.ceil() as u64).max(1);
            for s in 1..=steps {
                due += Duration::from_secs_f64(secs / steps as f64);
                std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
                let t = s as f64 / steps as f64;
                self.dev.set_location(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)?;
            }
        }
        Ok(())
    }

    fn millis(&self, v: &str) -> Result<Duration> {
        let v = self.js.expand(v)?;
        let ms: f64 = v.trim().parse().map_err(|_| anyhow!("`{v}` is not a number of milliseconds"))?;
        Ok(Duration::from_millis(ms.max(0.0) as u64))
    }

    fn type_text(&mut self, text: &str) -> Result<()> {
        self.act_typed(Act::Type(text))?;
        Ok(())
    }

    /// After typing, the field echoes at once; a short no-change wait is enough.
    fn act_typed(&mut self, act: Act) -> Result<()> {
        self.dev.act_and_settle(act, Duration::from_millis(100), self.opts.settle_timeout)?;
        Ok(())
    }

    fn random_text(&self, kind: crate::flow::RandomKind, length: Option<i32>) -> Result<String> {
        use crate::flow::RandomKind::*;
        let expr = match kind {
            Email => "faker.internet().emailAddress()".to_string(),
            Number => format!("faker.digits({})", length.unwrap_or(8).clamp(1, 18)),
            PersonName => "faker.name().fullName()".into(),
            Text => format!("faker.text({})", length.unwrap_or(8).max(1)),
            CityName => "faker.address().city()".into(),
            CountryName => "faker.address().country()".into(),
            ColorName => "faker.color().name()".into(),
        };
        Ok(self.js.expand(&format!("${{{expr}}}"))?.into_owned())
    }

    /// How many deletes erase `n` characters: on iOS, each is a key event 10 ms apart, so no more
    /// than the focused field shows (its length bounds what is left of the cursor). A secure
    /// field hides its length, and an empty one may only not show its value: `n` then.
    fn erase_count(&mut self, n: usize) -> Result<usize> {
        use crate::screen::{EDITABLE, FOCUSED, PASSWORD};
        if self.dev.platform() != "ios" {
            return Ok(n);
        }
        let screen = self.dev.screen()?;
        let shown = screen.elements.iter().find(|e| e.has(FOCUSED) && e.has(EDITABLE)).filter(|e| !e.has(PASSWORD) && !e.text.is_empty());
        Ok(shown.map_or(n, |e| n.min(e.text.chars().count())))
    }

    /// Where a drag starts or ends: the element's centre, or the point on the screen.
    fn anchor(&mut self, a: &crate::flow::Anchor, optional: bool) -> Result<(i32, i32)> {
        if let Some(p) = &a.point {
            let p = self.js.expand(p)?;
            return parse_point(&p, &self.dev.screen_rect()?);
        }
        let sel = a.selector.as_ref().ok_or_else(|| anyhow!("dragAndDrop needs a selector or a point"))?;
        let (screen, i) = self.find(sel, optional)?;
        Ok(screen.elements[i].bounds.center())
    }

    fn settle(&mut self) -> Result<crate::device::Settled> {
        self.dev.settle(Duration::from_millis(300), self.opts.settle_timeout)
    }

    /// An action and the settle after it.
    fn act(&mut self, act: Act) -> Result<crate::device::Settled> {
        self.dev.act_and_settle(act, Duration::from_millis(300), self.opts.settle_timeout)
    }

    fn lookup_timeout(&self, optional: bool) -> Duration {
        if optional {
            self.opts.optional_lookup_timeout
        } else {
            self.opts.lookup_timeout
        }
    }

    /// `${...}` expanded in every text field of a selector.
    fn expand_selector<'s>(&self, s: &'s Selector) -> Result<std::borrow::Cow<'s, Selector>> {
        // Nothing to expand (most selectors): the selector itself, not a copy.
        if !has_expansion(s) {
            return Ok(std::borrow::Cow::Borrowed(s));
        }
        let ex = |o: &Option<String>| o.as_deref().map(|v| self.js.expand(v).map(std::borrow::Cow::into_owned)).transpose();
        let sub = |o: &Option<Box<Selector>>| -> Result<Option<Box<Selector>>> {
            o.as_ref().map(|b| self.expand_selector(b).map(|s| Box::new(s.into_owned()))).transpose()
        };
        Ok(std::borrow::Cow::Owned(Selector {
            text: ex(&s.text)?,
            id: ex(&s.id)?,
            index: ex(&s.index)?,
            below: sub(&s.below)?,
            above: sub(&s.above)?,
            left_of: sub(&s.left_of)?,
            right_of: sub(&s.right_of)?,
            child_of: sub(&s.child_of)?,
            contains_child: sub(&s.contains_child)?,
            contains_descendants: s.contains_descendants.iter().map(|d| self.expand_selector(d).map(std::borrow::Cow::into_owned)).collect::<Result<_>>()?,
            enabled: s.enabled,
            checked: s.checked,
            focused: s.focused,
            selected: s.selected,
            width: s.width,
            height: s.height,
            tolerance: s.tolerance,
            traits: s.traits.clone(),
        }))
    }

    /// A wait's read of the screen: the first look may be the last read (a device keeps it for
    /// the next command), each after it reads afresh.
    fn look(&mut self, first: &mut bool) -> Result<ScreenTree> {
        if std::mem::take(first) {
            self.dev.screen()
        } else {
            self.dev.fresh_screen()
        }
    }

    /// Waits for the selector's first match.
    fn find(&mut self, sel: &Selector, optional: bool) -> Result<(ScreenTree, usize)> {
        let timeout = self.lookup_timeout(optional);
        self.find_within(sel, timeout)
    }

    /// Waits until nothing matches the selector. Only the tree is looked at, never the text
    /// recognised in the pixels: an absence check reads the tree alone, as Maestro's does, and a
    /// recognition would cost every such check a screenshot.
    fn wait_gone(&mut self, sel: &Selector, timeout: Duration) -> Result<()> {
        let sel = self.expand_selector(sel)?;
        let deadline = Instant::now() + timeout;
        let mut fresh_at = state_fresh_at(&sel);
        let mut screen = self.dev.screen()?;
        loop {
            if select(&screen, &sel).map_err(|e| anyhow!(e))?.is_empty() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                bail!("{} is still visible", describe_selector(&sel));
            }
            screen = self.look_again(screen, deadline, &mut fresh_at)?;
        }
    }

    fn find_within(&mut self, sel: &Selector, timeout: Duration) -> Result<(ScreenTree, usize)> {
        let sel = self.expand_selector(sel)?;
        self.find_expanded(&sel, timeout, false, true)
    }

    /// `find_within` for a selector already expanded (a tapOn expands its own once). `act`: the
    /// first look is at a screen to act on (`Device::screen_to_act_on`). `recognize`: once the
    /// tree has had the whole wait, the text drawn on the screen is looked in, once; and early,
    /// once, when the tree shows the text as a whole part of a merged label and has held still
    /// for MERGED_QUIET (the text is drawn, only merged into its container's one element: no
    /// wait will split it out). A tree still changing may yet show the text on its own (iOS 26's
    /// Settings as it starts): the pixels are not paid for then.
    fn find_expanded(&mut self, sel: &Selector, timeout: Duration, act: bool, recognize: bool) -> Result<(ScreenTree, usize)> {
        let deadline = Instant::now() + timeout;
        let mut fresh_at = state_fresh_at(sel);
        let mut screen = if act { self.dev.screen_to_act_on()? } else { self.dev.screen()? };
        let mut merged_looked = false;
        // The tree that showed the text merged, and since when it has: the early look's quiet.
        let mut merged_since: Option<(std::sync::Arc<[crate::screen::Element]>, Instant)> = None;
        loop {
            if let Some(&i) = select(&screen, sel).map_err(|e| anyhow!(e))?.first() {
                return Ok((screen, i));
            }
            if recognize && !merged_looked && !crate::recognize::merged_frames(&screen, sel).is_empty() {
                match &merged_since {
                    Some((held, since)) if same_elements(held, &screen.elements) => {
                        if since.elapsed() >= MERGED_QUIET {
                            merged_looked = true;
                            if let Some(Ok(found)) = self.recognized(sel, &screen, recognize)? {
                                return Ok((found, 1));
                            }
                        }
                    }
                    _ => merged_since = Some((screen.elements.clone(), Instant::now())),
                }
            } else {
                merged_since = None;
            }
            let now = Instant::now();
            if now >= deadline {
                let drawn = match self.recognized(sel, &screen, recognize)? {
                    Some(Ok(found)) => return Ok((found, 1)),
                    Some(Err(seen)) => format!("\n    recognised on screen: {seen}"),
                    None => String::new(),
                };
                bail!("Element not found: {}
    on screen: {}{drawn}", describe_selector(sel), on_screen(&screen));
            }
            screen = self.look_again(screen, deadline, &mut fresh_at)?;
        }
    }

    /// The text selector `sel` looked for in the text drawn on the screen (recognised in one
    /// screenshot), when the tree (`screen`) has no match: `Ok` with a screen of that text alone
    /// (element 1, its frame the text's), else `Err` with what was recognised. `None` when it is
    /// not looked for: `recognize` false, recognition turned off, a selector that is not text
    /// alone, or a device that cannot recognise text. A lone symbol merged into a label is looked
    /// for first where the device's rendering of it is drawn (`drawn_glyph`): Vision returns no
    /// line for one ("→"), so its pass (~0.5 s or more) is paid only when that finds nothing.
    fn recognized(&mut self, sel: &Selector, screen: &ScreenTree, recognize: bool) -> Result<Option<std::result::Result<ScreenTree, String>>> {
        if !recognize || !self.opts.text_recognition || !crate::recognize::applies(sel) {
            return Ok(None);
        }
        if let Some(found) = self.drawn_glyph(sel, screen) {
            return Ok(Some(Ok(found)));
        }
        let Some(lines) = self.dev.recognize_text()? else { return Ok(None) };
        Ok(Some(crate::recognize::find(&lines, screen, sel).map_err(|e| anyhow!(e))?.ok_or_else(|| crate::recognize::describe(&lines))))
    }

    /// The lone symbol `sel` finds as a whole part of a merged label on `screen` (tam/
    /// broken_accessibility's "→", which Vision never reads), looked for inside that element's
    /// frame where the device's renderings of it are drawn (rendered once a run, then one
    /// screenshot a look): a screen of it alone (element 1), or None (another selector, a
    /// device that cannot render it, or no clear match: `crate::glyph`). With
    /// VIRTUOSO_IOS_TRACE, each part's time.
    fn drawn_glyph(&mut self, sel: &Selector, screen: &ScreenTree) -> Option<ScreenTree> {
        let (element, symbol) = crate::glyph::target(screen, sel)?;
        let start = Instant::now();
        if !self.glyphs.contains_key(&symbol) {
            let rendered = self.dev.render_glyph(&symbol, &crate::glyph::SIZES).ok().flatten();
            self.glyphs.insert(symbol.clone(), rendered);
        }
        let rendered = start.elapsed();
        let glyphs = self.glyphs[&symbol].clone()?;
        let png = self.dev.screenshot().ok()?;
        let shot_at = Instant::now();
        let shot = crate::image_util::decode(&png).ok()?;
        let decoded_at = Instant::now();
        let (bounds, work) = crate::glyph::locate_counted(&shot, screen, element, &glyphs);
        if crate::ios::tracing() {
            let ms = |d: Duration| d.as_millis();
            let shot_ms = ms(shot_at - start - rendered);
            println!(
                "    [glyph] {symbol}: renderings {} ms, screenshot {shot_ms} ms ({} KB), decode {} ms, locate {} ms ({work} products), {}",
                ms(rendered),
                png.len() / 1024,
                ms(decoded_at - shot_at),
                ms(decoded_at.elapsed()),
                if bounds.is_some() { "found" } else { "none" }
            );
        }
        Some(crate::recognize::lines_tree(&[crate::recognize::Line { text: symbol, bounds: bounds? }], screen.width, screen.height))
    }

    /// A wait's next read: once the screen changes (or CHANGE_WAIT passes). A wait on a state
    /// (`fresh_at` set) reads past the cache every STATE_FRESH_READ: a state can change without
    /// an event (a React Native button enabled once a field is valid), and reads that follow
    /// events would keep the old state to the timeout.
    fn look_again(&mut self, screen: ScreenTree, deadline: Instant, fresh_at: &mut Option<Instant>) -> Result<ScreenTree> {
        let now = Instant::now();
        let mut wait = (deadline - now).min(CHANGE_WAIT);
        if let Some(at) = *fresh_at {
            if now >= at {
                *fresh_at = Some(now + STATE_FRESH_READ);
                return self.dev.fresh_screen();
            }
            wait = wait.min(at - now);
        }
        self.dev.screen_after_change(screen, wait)
    }

    /// Waits (up to the lookup's time; then taps anyway) for a loading overlay over the element
    /// to go, and finds the element again where it rests: a tap would land on the overlay.
    fn wait_uncovered(&mut self, expanded: &Selector, mut screen: ScreenTree, optional: bool) -> Result<(ScreenTree, usize)> {
        let timeout = if optional { self.opts.optional_lookup_timeout } else { self.opts.lookup_timeout };
        let deadline = Instant::now() + timeout;
        loop {
            match select(&screen, expanded).map_err(|e| anyhow!(e))?.first() {
                Some(&i) if crate::select::loading_cover(&screen, i).is_none() => break,
                None => break,
                _ => {}
            }
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            screen = self.dev.screen_after_change(screen, (deadline - now).min(CHANGE_WAIT))?;
        }
        self.settle()?;
        let timeout = self.lookup_timeout(optional);
        self.find_expanded(expanded, timeout, true, true)
    }

    /// The element's frame once it rests: a layout moving under it (a banner growing in above
    /// it) would take the tap where the element was. One fresh read on a still screen (the
    /// element is where the lookup found it); on a moving one, read until it has stayed put
    /// for REST_MS, up to REST_WAIT.
    /// `read`: the first fresh read, when the caller has one.
    fn resting(&mut self, sel: &Selector, mut at: Rect, mut read: Option<ScreenTree>) -> Result<Rect> {
        let deadline = Instant::now() + REST_WAIT;
        let mut since = Instant::now();
        let mut first = true;
        loop {
            // Past the cache: an animation outside the app's layout pass moves views without an
            // event, and a cached read keeps their old bounds.
            let next = match read.take() {
                Some(s) => s,
                None => self.dev.fresh_screen()?,
            };
            let Some(&j) = select(&next, sel).map_err(|e| anyhow!(e))?.first() else { return Ok(at) };
            let b = next.elements[j].bounds;
            // A pixel either way is rounding (a phone's sub-pixel layout, read to read), not
            // movement.
            let moved = (b.left - at.left).abs() > 1 || (b.top - at.top).abs() > 1 || (b.right - at.right).abs() > 1 || (b.bottom - at.bottom).abs() > 1;
            if moved {
                (at, since) = (b, Instant::now());
            } else if first || since.elapsed() >= REST_MS {
                // Where the lookup found it: still there.
                return Ok(at);
            }
            if Instant::now() >= deadline {
                return Ok(at);
            }
            first = false;
            std::thread::sleep(REST_POLL);
        }
    }

    fn tap(&mut self, t: &TapOn, optional: bool) -> Result<()> {
        let point = t.point.as_deref().map(|p| self.js.expand(p)).transpose()?;
        let repeat: u32 = match &t.repeat {
            Some(r) => self.js.expand(r)?.trim().parse().map_err(|_| anyhow!("repeat must be a number"))?,
            None => 1,
        };
        let delay = match &t.delay_ms {
            Some(d) => self.millis(d)?,
            None => self.dev.repeat_tap_interval(),
        };
        let settle_timeout = match &t.wait_to_settle_ms {
            Some(ms) => self.millis(ms)?.min(Duration::from_secs(30)),
            None => self.opts.settle_timeout,
        };
        // Tapped and settled already, with the check that the element had not moved (one
        // request where the device can).
        let mut done: Option<crate::device::Settled> = None;
        let sel = self.expand_selector(&t.selector)?;
        // The screen the element was tapped on, the element's index in it and where it was
        // tapped (the tree is shared, not copied): to tell a tap that missed.
        let mut tapped: Option<(ScreenTree, usize, Rect)> = None;
        let (x, y) = if t.selector == Selector::default() {
            let p = point.ok_or_else(|| anyhow!("tapOn needs a selector or a point"))?;
            parse_point(&p, &self.dev.screen_rect()?)?
        } else {
            let timeout = self.lookup_timeout(optional);
            let (mut screen, mut i) = self.find_expanded(&sel, timeout, true, true)?;
            if crate::select::loading_cover(&screen, i).is_some() {
                (screen, i) = self.wait_uncovered(&sel, screen, optional)?;
            }
            if crate::select::bar_cover(&screen, i).is_some() {
                (screen, i) = self.drag_clear(&sel, screen, i, optional)?;
            }
            // Text recognised in the pixels, not an element of the tree: tapped where it was
            // drawn, with no check against the tree (which never had it).
            let drawn = &*screen.elements[i].class == crate::recognize::CLASS;
            if point.is_none() && self.dev.platform() == "ios" && !drawn {
                tapped = Some((screen.clone(), i, screen.elements[i].bounds));
            }
            let found = screen.elements[i].bounds;
            let at = |b: &Rect| match &point {
                Some(p) => parse_point(p, b),
                None => Ok(b.center()),
            };
            // A single tap on a screen that has not changed since the lookup goes in the same
            // request as the check; else the element is followed until it rests.
            let read = if !t.long_press && repeat == 1 && !drawn {
                let (px, py) = at(&found)?;
                let quiet = if matches!(self.dev.platform(), "android" | "ios") && caret_tap(&screen, i) { CARET_TAP_QUIET } else { Duration::from_millis(300) };
                match self.dev.tap_if_unchanged_and_settle(&screen, px, py, quiet, settle_timeout)? {
                    Ok(settled) => {
                        done = Some(settled);
                        None
                    }
                    Err(now) => Some(now),
                }
            } else {
                None
            };
            let b = if done.is_some() || drawn { found } else { self.resting(&sel, found, read)? };
            if let Some((_, _, bounds)) = tapped.as_mut() {
                *bounds = b;
            }
            at(&b)?
        };
        let settled = if let Some(settled) = done {
            settled
        } else if t.long_press || repeat > 1 {
            if t.long_press {
                self.dev.long_press(x, y, LONG_PRESS_MS)?;
            } else if repeat > 1 {
                self.dev.taps(x, y, repeat, delay)?;
            }
            self.dev.settle(Duration::from_millis(300), settle_timeout)?
        } else {
            self.dev.act_and_settle(Act::Tap(x, y), Duration::from_millis(300), settle_timeout)?
        };
        // The tap's own (a settle does not change it).
        let busy = self.dev.touched_while_busy();
        // iOS: the element moved between the lookup and the tap (a banner that came late pushed
        // it down), or the tap went in while the app was still animating (a popup presenting
        // takes no touch) and nothing changed. Still there, unchanged, with every text of the
        // screen still there (the app did not react), the tap missed it: it is tapped where it
        // is now, once.
        if let (Some((before, i, bounds)), false, 1) = (&tapped, t.long_press, repeat) {
            let el = &before.elements[*i];
            let screen = self.dev.screen()?;
            if let Some(&k) = select(&screen, &sel).map_err(|e| anyhow!(e))?.first() {
                let now = &screen.elements[k];
                let ((ax, ay), (bx, by)) = (bounds.center(), now.bounds.center());
                let moved = (ax - bx).abs() > 4 || (ay - by).abs() > 4;
                let same = now.text == el.text && now.desc == el.desc && now.flags == el.flags;
                // Every text of the screen before still there (the app did not react): asked only
                // of a tap whose element moved and is unchanged.
                let unreacted = || {
                    let after: std::collections::HashSet<&String> = screen.elements.iter().map(|e| &e.text).collect();
                    before.elements.iter().all(|e| after.contains(&e.text))
                };
                if (moved || busy && !settled.changed) && same && unreacted() {
                    self.act(Act::Tap(bx, by))?;
                }
            }
        }
        if t.retry_if_no_change == Some(true) && !settled.changed {
            self.act(Act::Tap(x, y))?;
        }
        if t.wait_until_visible == Some(true) && !settled.changed && t.selector != Selector::default() {
            self.tap_when_uncovered(&sel)?;
        }
        Ok(())
    }

    /// An element under a sticky header or footer (bar_cover), which would take the tap: as a
    /// user would, the list around it is dragged away from the bar until the element shows, a
    /// screen's tenth past it, up to MAX_COVER_CLEARS drags while the list moves.
    /// Where the keyboard's key for `key` is, read past the cache (a keyboard that has just
    /// come up may not be in it). A field just tapped has focus before its keyboard is back up
    /// (Gboard's Done closes it): while a field has focus and no keyboard shows, wait a little
    /// for the keyboard. One that shows without the key (iOS labels its own "delete" and
    /// "return") will not grow it: no wait.
    fn keyboard_key(&mut self, key: Key) -> Result<Option<(i32, i32)>> {
        use crate::screen::{EDITABLE, FOCUSED, KEYBOARD, VISIBLE};
        let deadline = Instant::now() + KEYBOARD_WAIT;
        // Android: a keyboard that is up is in the cached read (its window raises events), so
        // a key found there is on screen; only one just coming up needs the read past the cache.
        // (iOS labels its keys its own way: there the first look would only ever miss.)
        if self.dev.platform() == "android" {
            if let Some(at) = keyboard_key(&self.dev.screen_to_act_on()?, key) {
                return Ok(Some(at));
            }
        } else {
            // iOS: its keys are never found, so the read is only to wait for a keyboard coming up
            // for a focused field. The screen the last settle held still on says whether one is:
            // up already, or no field to type in, no read past it is needed.
            let s = self.dev.screen_to_act_on()?;
            let keyboard = s.elements.iter().any(|e| e.has(KEYBOARD) && e.has(VISIBLE));
            let typing = s.elements.iter().any(|e| e.has(FOCUSED) && e.has(EDITABLE));
            if keyboard_key(&s, key).is_none() && (keyboard || !typing) {
                return Ok(None);
            }
        }
        loop {
            let screen = self.dev.fresh_screen()?;
            if let Some(at) = keyboard_key(&screen, key) {
                return Ok(Some(at));
            }
            let keyboard = screen.elements.iter().any(|e| e.has(KEYBOARD) && e.has(VISIBLE));
            let typing = screen.elements.iter().any(|e| e.has(FOCUSED) && e.has(EDITABLE));
            if keyboard || !typing || Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(REST_POLL);
        }
    }

    fn drag_clear(&mut self, sel: &Selector, mut screen: ScreenTree, mut i: usize, optional: bool) -> Result<(ScreenTree, usize)> {
        for _ in 0..MAX_COVER_CLEARS {
            let (Some(c), Some(list)) = (crate::select::bar_cover(&screen, i), screen.vertical_list_around(i)) else { break };
            let rect = screen.screen_rect();
            let (e, c, l) = (screen.elements[i].bounds, screen.elements[c].bounds, screen.elements[list].bounds.intersect(&rect));
            let (x, mid) = l.center();
            let margin = rect.height() / 10;
            // A bar in the screen's top half is a header: the content goes down, out from under it.
            let dy = if c.center().1 < rect.height() / 2 { c.bottom - e.top + margin } else { -(e.bottom - c.top + margin) };
            let to = (mid + dy).clamp(l.top + 1, l.bottom - 1);
            self.act(Act::Swipe((x, mid), (x, to), 300, Lift::Cancel))?;
            let was = e;
            (screen, i) = {
                let timeout = self.lookup_timeout(optional);
                self.find_expanded(sel, timeout, true, true)?
            };
            if screen.elements[i].bounds == was {
                break; // the list moves no further
            }
        }
        Ok((screen, i))
    }

    /// After a tap that changed nothing: if something covers the element (a snackbar, a
    /// scrim), wait for it to go, then tap the element again.
    fn tap_when_uncovered(&mut self, sel: &Selector) -> Result<()> {
        let deadline = Instant::now() + self.opts.lookup_timeout.min(UNCOVER_TIMEOUT);
        let mut was_covered = false;
        let mut first = true;
        loop {
            let screen = self.look(&mut first)?;
            if let Some(&i) = select(&screen, sel).map_err(|e| anyhow!(e))?.first() {
                let (x, y) = screen.elements[i].bounds.center();
                let on_it = screen.element_at(x, y).is_none_or(|h| h == i || screen.is_ancestor(h, i) || screen.is_ancestor(i, h));
                if !on_it {
                    was_covered = true;
                } else if was_covered {
                    self.act(Act::Tap(x, y))?;
                    return Ok(());
                } else {
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
    }

    /// Start and end of a swipe in a direction. UP moves the content up (a finger going up).
    fn direction_points(&self, dir: &str, screen: &Rect, from: Option<(i32, i32)>) -> Result<((i32, i32), (i32, i32))> {
        let (w, h) = (screen.width(), screen.height());
        let pct = |x: i32, y: i32| (w * x / 100, h * y / 100);
        Ok(match (dir.to_ascii_uppercase().as_str(), from) {
            ("UP", None) => (pct(50, 50), pct(50, 10)),
            ("DOWN", None) => (pct(50, 20), pct(50, 90)),
            ("LEFT", None) => (pct(90, 50), pct(10, 50)),
            ("RIGHT", None) => (pct(10, 50), pct(90, 50)),
            ("UP", Some((x, y))) => ((x, y), (x, 0)),
            ("DOWN", Some((x, y))) => ((x, y), (x, h)),
            ("LEFT", Some((x, y))) => ((x, y), (0, y)),
            ("RIGHT", Some((x, y))) => ((x, y), (w, y)),
            (other, _) => bail!("`{other}` is not a direction (UP, DOWN, LEFT, RIGHT)"),
        })
    }

    fn swipe(&mut self, sw: &crate::flow::Swipe, optional: bool) -> Result<()> {
        let ms = match &sw.duration_ms {
            Some(d) => self.millis(d)?.as_millis() as u64,
            None => 400,
        };
        let (from, to) = if let (Some(start), Some(end)) = (&sw.start, &sw.end) {
            // Only a percent is of the screen: points in pixels need no size asked for (on the
            // web, a wait on Chrome of its own).
            let (start, end) = (self.js.expand(start)?, self.js.expand(end)?);
            let rect = if start.contains('%') || end.contains('%') { self.dev.screen_rect()? } else { Rect::default() };
            (parse_point(&start, &rect)?, parse_point(&end, &rect)?)
        } else {
            let rect = self.dev.screen_rect()?;
            let dir = sw.direction.as_deref().ok_or_else(|| anyhow!("swipe needs a direction, or start and end"))?;
            let frame = match &sw.from {
                Some(sel) => {
                    let (s, i) = self.find(sel, optional)?;
                    Some(s.elements[i].bounds)
                }
                None => None,
            };
            let points = self.direction_points(dir, &rect, frame.map(|f| f.center()))?;
            if crate::ios::tracing() {
                println!("    [swipe] {}", swipe_trace(dir, frame.as_ref(), &rect, points.0, points.1, ms));
            }
            points
        };
        self.act(Act::Swipe(from, to, ms, Lift::Fling))?;
        Ok(())
    }

    /// Flings the list on (`down`: its content up) and reads it as it goes until `sel` is mounted
    /// or the list has stopped (two reads the same). A list still moving with the row mounted is
    /// stopped with a touch that does not move (a tap on a list that has stopped would land on a
    /// row). Not settled: the fling is meant to keep going. Whether the fling moved the list at
    /// all (`before`: the screen it was flung from).
    fn fling_and_catch(&mut self, sel: &Selector, down: bool, rect: &Rect, deadline: Instant, before: &ScreenTree) -> Result<bool> {
        let (x, h) = (rect.width() / 2, rect.height());
        let (from, to) = if down { ((x, h * 80 / 100), (x, h * 20 / 100)) } else { ((x, h * 20 / 100), (x, h * 80 / 100)) };
        self.dev.swipe(from, to, FLING_MS, Lift::Fling)?;
        // Where things are, not what they say (a feed's counters change at every read), and
        // caught for a moment at most (what moves on its own must not hold the scroll).
        let look = |s: &ScreenTree| s.elements.iter().map(|e| e.bounds).collect::<Vec<_>>();
        let from = look(before);
        let deadline = deadline.min(Instant::now() + FLING_CATCH);
        let mut last = None;
        let mut moved = false;
        loop {
            let s = self.dev.fresh_screen()?;
            let now = look(&s);
            moved |= now != from;
            if !crate::select::select_mounted(&s, sel).map_err(|e| anyhow!(e))?.is_empty() {
                if look(&self.dev.fresh_screen()?) != now {
                    self.dev.swipe((x, h / 2), (x, h / 2), 50, Lift::Cancel)?;
                }
                return Ok(true);
            }
            if last.as_ref() == Some(&now) || Instant::now() >= deadline {
                return Ok(moved);
            }
            last = Some(now);
        }
    }

    fn scroll_until_visible(&mut self, s: &crate::flow::ScrollUntilVisible) -> Result<()> {
        let sel = self.expand_selector(&s.element)?;
        let timeout = match &s.timeout_ms {
            Some(t) => self.millis(t)?,
            None => Duration::from_secs(20),
        };
        let mut dir = s.direction.clone().unwrap_or_else(|| "DOWN".into()).to_ascii_uppercase();
        let pct = s.visibility_percentage.unwrap_or(100).clamp(1, 100) as i64;
        let deadline = Instant::now() + timeout;
        // Without a state asked for, the selector is its own stateless one: its matches answer
        // both, and it is not copied.
        let has_state = sel.enabled.is_some() || sel.checked.is_some() || sel.focused.is_some() || sel.selected.is_some();
        let stateless = if has_state { Selector { enabled: None, checked: None, focused: None, selected: None, ..(*sel).clone() } } else { Selector::default() };
        let shown_of = |screen: &ScreenTree, matches: &[usize]| -> Option<usize> {
            let rect = screen.screen_rect();
            matches.iter().copied().find(|&i| {
                let b = screen.elements[i].bounds;
                // Wholly in view means in its scrolling box too: one the box cuts off shows only
                // in part, and a tap at its middle can land outside the box.
                b.intersect(&rect).area() * 100 >= b.area() * pct && (pct < 100 || !screen.elements[i].has(crate::screen::CLIPPED))
            })
        };
        let shown = |screen: &ScreenTree| -> Result<Option<usize>> { Ok(shown_of(screen, &select(screen, &sel).map_err(|e| anyhow!(e))?)) };
        // With a wheel: the rows in the box's subtree at the last landing, and that step, to see
        // a step that went past rows no landing had (see `wheel_step`).
        let wheel = self.dev.scrolls_any_distance() && matches!(dir.as_str(), "UP" | "DOWN");
        let mut wheeling = WheelSteps::default();
        let mut flings = true;
        // The first look decides whether to scroll, and where: a look to act on, as a tap's.
        let mut first = true;
        // Whether this scroll has moved the page since it was last waited for still.
        let mut scrolled = false;
        loop {
            let mut screen = if std::mem::take(&mut first) { self.dev.screen_to_act_on()? } else { self.dev.screen()? };
            let matches = select(&screen, &sel).map_err(|e| anyhow!(e))?;
            let mut found = shown_of(&screen, &matches);
            let there = if found.is_some() {
                false
            } else if has_state {
                !select(&screen, &stateless).map_err(|e| anyhow!(e))?.is_empty()
            } else {
                !matches.is_empty()
            };
            if found.is_none() && there {
                // There, but not in the state wanted: past the cache before scrolling on. A state
                // that changed without an event (a button selected by a double tap) reads stale,
                // and the scroll would carry the element off. (Only then: a whole tree costs.)
                screen = self.dev.fresh_screen()?;
                found = shown(&screen)?;
            }
            let rect = screen.screen_rect();
            if found.is_some() && std::mem::take(&mut scrolled) && self.dev.scroll_still()? {
                // Seen passing (Chrome on a phone kept the page moving after the drag, and a tap
                // there only stopped it): looked for again where the page came to rest.
                continue;
            }
            if let Some(i) = found {
                if s.center_element {
                    let (_, cy) = screen.elements[i].bounds.center();
                    let mid = rect.height() / 2;
                    if (cy - mid).abs() > rect.height() / 10 {
                        let x = rect.width() / 2;
                        // In the element's list, as far as the element has to go: where the
                        // element is can be under a header (iOS reports a clipped element's
                        // whole frame), and a drag there would not move the list.
                        let (from, to) = match screen.vertical_list_around(i) {
                            Some(l) => {
                                let lb = screen.elements[l].bounds.intersect(&rect);
                                let start = lb.center().1;
                                (start, (start + mid - cy).clamp(lb.top + 1, lb.bottom - 1))
                            }
                            None => (cy, mid),
                        };
                        self.act(Act::Swipe((x, from), (x, to), 500, Lift::Cancel))?;
                    }
                }
                return Ok(());
            }
            if Instant::now() >= deadline {
                bail!("Element not found after scrolling: {}
    on screen: {}", describe_selector(&sel), on_screen(&screen));
            }
            if self.dev.platform() == "ios" && matches!(dir.as_str(), "UP" | "DOWN") {
                // A list that keeps rows mounted beyond the screen (React Native's) has them in
                // the tree with their place: a row not yet mounted is flung to, and once it is,
                // the list is dragged toward it (back, when the fling carried it past).
                let probe = if has_state { &stateless } else { &*sel };
                let ahead = crate::select::select_mounted(&screen, probe).map_err(|e| anyhow!(e))?;
                let mounted = there || !ahead.is_empty();
                if flings && !mounted && mounts_ahead(&screen, &rect, dir == "DOWN") {
                    // A list a fling does not move (a feed that took the flick as nothing) is
                    // dragged from then on.
                    flings = self.fling_and_catch(probe, dir == "DOWN", &rect, deadline, &screen)?;
                    continue;
                }
                if let Some(b) = ahead.first().map(|&i| screen.elements[i].bounds) {
                    if b.bottom <= rect.top {
                        dir = "UP".into();
                    } else if b.top >= rect.bottom {
                        dir = "DOWN".into();
                    }
                }
            }
            // The content scrolls DOWN when the finger drags up. A drag without a fling moves
            // the content by about the drag (55% of the screen), so nothing is skipped past;
            // it starts and ends clear of the status and navigation bars.
            // Sideways, across the list that scrolls sideways, else the screen's middle.
            let (w, h) = (rect.width(), rect.height());
            let side_y = || screen.sideways_list().map_or(h / 2, |k| screen.elements[k].bounds.center().1);
            let web = self.dev.platform() == "web";
            let ios = self.dev.platform() == "ios";
            // Up and down, in the box that scrolls under the screen's middle when the usual drag
            // would start outside it (a short feed on a phone): the same share of the box.
            let boxed = |down: bool| -> Option<((i32, i32), (i32, i32))> {
                let (cx, cy) = (w / 2, h / 2);
                let (start, end) = if down { (h * 75 / 100, h * 20 / 100) } else { (h * 20 / 100, h * 75 / 100) };
                let (k, b) = screen
                    .elements
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.has(crate::screen::SCROLLABLE) && e.bounds.contains(cx, cy))
                    .map(|(k, e)| (k, e.bounds.intersect(&rect)))
                    .filter(|(_, b)| b.height() > 0 && b.height() < h * 9 / 10)
                    .min_by_key(|(_, b)| b.area())?;
                // On iOS a box the usual drag fits in still gets its own: a drag without a fling
                // moves the list as far as the finger goes, and each step is a settle.
                if !ios && b.contains(cx, start) && b.contains(cx, end) {
                    return None;
                }
                if web || ios {
                    // On the web and iOS, all of the box but an overlap with the last screen: its tallest
                    // row and a little, so each row shows whole on one screen or the next; at
                    // least a tenth of the box, at most a fifth (80%, as a wheel step goes in
                    // Playwright and Puppeteer). Rows the box could never show whole (a spacer
                    // as tall as the list) are not rows.
                    let tallest = (k + 1..screen.elements.len())
                        .filter(|&j| screen.is_ancestor(k, j))
                        .map(|j| screen.elements[j].bounds.height())
                        .filter(|&r| r < b.height())
                        .max()
                        .unwrap_or(0);
                    let edge_of = |r: Rect| ((tallest + 4).clamp(r.height() / 10, r.height() / 5) + 1) / 2;
                    // On iOS, the whole box reaches what floats over its ends (Tester Army's
                    // sticky footer): a drag that starts or ends on it goes to it, and the list
                    // does not move. The drag keeps clear of it.
                    let b = if ios { free_of_overlays(&screen, k, b, cx, edge_of) } else { b };
                    let edge = edge_of(b);
                    return Some(if down { ((cx, b.bottom - edge), (cx, b.top + edge)) } else { ((cx, b.top + edge), (cx, b.bottom - edge)) });
                }
                // Elsewhere 70% of the box.
                let at = |pct: i32| b.top + b.height() * pct / 100;
                Some(if down { ((cx, at(85)), (cx, at(15))) } else { ((cx, at(15)), (cx, at(85))) })
            };
            let (from, to) = match dir.as_str() {
                "DOWN" => boxed(true).unwrap_or(((w / 2, h * 75 / 100), (w / 2, h * 20 / 100))),
                "UP" => boxed(false).unwrap_or(((w / 2, h * 20 / 100), (w / 2, h * 75 / 100))),
                "RIGHT" => {
                    let y = side_y();
                    ((w * 8 / 10, y), (w * 2 / 10, y))
                }
                "LEFT" => {
                    let y = side_y();
                    ((w * 2 / 10, y), (w * 8 / 10, y))
                }
                other => bail!("`{other}` is not a direction (UP, DOWN, LEFT, RIGHT)"),
            };
            // Up and down, cancelled: no list flings. Sideways, lifted: a pager snaps to a page.
            // Quick (SCROLL_DRAG_MS): without a fling, the drag's speed does not change how far
            // it goes, and the next cannot start until it has ended.
            let end = if matches!(dir.as_str(), "UP" | "DOWN") { Lift::Cancel } else { Lift::Still };
            let quiet = self.dev.scroll_quiet();
            if wheel {
                if let Some(step) = self.wheel_step(&screen, &sel, dir == "DOWN", &mut wheeling) {
                    // A wheel's delta is all that counts: from the box's middle, as far as the step.
                    let (x, y) = step.0;
                    self.dev.act_and_settle(Act::Swipe((x, y), (x, y - step.1), SCROLL_DRAG_MS, end), quiet, self.opts.settle_timeout)?;
                    scrolled = true;
                    continue;
                }
            }
            self.dev.act_and_settle(Act::Swipe(from, to, SCROLL_DRAG_MS, end), quiet, self.opts.settle_timeout)?;
            scrolled = true;
        }
    }

    /// A wheel's step through the box that scrolls under the screen's middle (None: no such box,
    /// the usual drag): where to wheel and by how much (down positive).
    ///
    /// A list keeps rows beyond its box's edges (virtualized ones a few, others all of them). A
    /// step of the box, the rows kept below it and those kept above it, less its tallest row,
    /// lands where every row passed was in the page at this landing or the next, whatever was
    /// drawn: as far as the page lets a scroll go and see everything. A target the page holds
    /// below or above the box is one exact step away. A landing with no row in common with the
    /// last one went past rows no landing had (a list that keeps fewer rows behind the scroll
    /// than it did): the scroll goes back half that step, and from then on steps no further than
    /// the longest step that landed with rows in common (the box alone, if none did, or if one
    /// that long went past rows too).
    fn wheel_step(&mut self, screen: &ScreenTree, sel: &Selector, down: bool, w: &mut WheelSteps) -> Option<((i32, i32), i32)> {
        let rect = screen.screen_rect();
        let (cx, cy) = (rect.width() / 2, rect.height() / 2);
        let (k, b) = screen
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.has(crate::screen::SCROLLABLE) && e.bounds.contains(cx, cy))
            .map(|(k, e)| (k, e.bounds.intersect(&rect)))
            .filter(|(_, b)| b.height() > 0 && b.height() < rect.height() * 9 / 10)
            .min_by_key(|(_, b)| b.area())?;
        // Its rows: what the box holds, but not a spacer as tall as the list.
        let rows: Vec<usize> = (k + 1..screen.elements.len())
            .filter(|&j| screen.is_ancestor(k, j) && screen.elements[j].bounds.height() > 0 && screen.elements[j].bounds.height() < b.height())
            .collect();
        let at = (b.center().0, b.center().1);
        let texts: std::collections::HashSet<String> = rows.iter().map(|&j| screen.elements[j].text.clone()).filter(|t| !t.is_empty()).collect();
        let tallest = rows.iter().map(|&j| screen.elements[j].bounds.height()).max().unwrap_or(0);
        let floor = (b.height() - tallest - 4).max(b.height() / 2);
        if let Some((seen, step, sized)) = w.last.take() {
            if !seen.is_empty() && !texts.is_empty() && seen.is_disjoint(&texts) {
                w.went_past(step.abs(), floor);
                let back = -step / 2;
                w.last = Some((texts, back, false));
                return Some((at, back));
            }
            if sized {
                w.landed(step.abs());
            }
        }
        // A target the page holds outside the box, either side (a step can land past it: it was
        // in the page, out of the box): as far as its middle is from the box's (by
        // name: one out of view is not one a lookup matches). Not for a selector with relations,
        // whose target a name alone does not tell.
        let plain = sel.below.is_none() && sel.above.is_none() && sel.left_of.is_none() && sel.right_of.is_none() && sel.child_of.is_none() && sel.contains_child.is_none() && sel.contains_descendants.is_empty() && sel.index.is_none();
        let named = rows.iter().find(|&&t| plain && crate::select::names_match(&screen.elements[t], sel)).map(|&t| screen.elements[t].bounds);
        let out_of_box = named.filter(|tb| tb.bottom > b.bottom || tb.top < b.top);
        if let Some(step) = out_of_box.map(|tb| tb.center().1 - b.center().1).filter(|&s| s != 0) {
            w.last = Some((texts, step, false));
            return Some((at, step));
        }
        let below = rows.iter().map(|&j| screen.elements[j].bounds.bottom).max().unwrap_or(b.bottom).max(b.bottom) - b.bottom;
        let above = b.top - rows.iter().map(|&j| screen.elements[j].bounds.top).min().unwrap_or(b.top).min(b.top);
        let step = w.step((b.height() + below + above - tallest - 4).max(b.height() / 2), floor);
        // On a device that drags its wheel steps (Chrome on a phone), a step whose last drag
        // would be a part of one goes as far as its whole drags, when that is still the box alone
        // or more: a drag fewer, and every row still passes through the box (see `floor`).
        let step = self.dev.wheel_drag_reach(at, down).map_or(step, |reach| whole_drags(step, reach, floor));
        let step = if down { step } else { -step };
        w.last = Some((texts, step, true));
        Some((at, step))
    }
}

/// A wheel step `step` long, taken as finger drags of `reach` at most: as far as its whole drags
/// when its last would be a part of one and they go `floor` (the box alone) or more, else as it
/// is. Only ever shorter.
fn whole_drags(step: i32, reach: i32, floor: i32) -> i32 {
    if reach <= 0 {
        return step;
    }
    let whole = step / reach * reach;
    if whole >= floor && whole < step { whole } else { step }
}

/// What a scroll's wheel steps learned: the last landing's rows and step (and whether that step
/// was sized by the rows kept, not a step back or to a named target), and how far a step may go.
#[derive(Default)]
pub struct WheelSteps {
    last: Option<(std::collections::HashSet<String>, i32, bool)>,
    /// The longest sized step that landed with rows in common with the one before.
    longest: i32,
    /// Since a step went past rows: no step longer (0: the box alone).
    cap: Option<i32>,
    /// Whether a sized step landed since the last that went past rows.
    landed_since: bool,
}

impl WheelSteps {
    /// A sized step `step` long landed with rows in common.
    pub fn landed(&mut self, step: i32) {
        self.longest = self.longest.max(step);
        self.landed_since = true;
    }

    /// A step `step` long went past rows no landing had (`floor`: the box alone). The first
    /// time, no step longer than the longest that landed, if shorter. After that, when steps
    /// landed in between, halfway from the cap to the box (a list that keeps a row or two fewer
    /// now and then). With none landed since the last (two in a row), or none ever: the box alone.
    pub fn went_past(&mut self, step: i32, floor: i32) {
        self.cap = Some(match self.cap {
            _ if !self.landed_since => 0,
            None if self.longest < step => self.longest,
            Some(cap) if cap > floor => (cap + floor) / 2,
            _ => 0,
        });
        self.landed_since = false;
    }

    /// The step to take: `full` (the box and the rows kept), no longer than the cap, and never
    /// shorter than `floor` (the box alone).
    pub fn step(&self, full: i32, floor: i32) -> i32 {
        match self.cap {
            None => full,
            Some(cap) => full.min(cap).max(floor),
        }
    }
}

const LONG_PRESS_MS: u64 = 1000;
/// Between reads while waiting on a condition: a read itself takes longer (~130 ms on iOS).
const POLL: Duration = Duration::from_millis(40);
/// scrollUntilVisible's drag (speedrun's too). At 300 ms, drags back to back waited ~380 ms each.
const SCROLL_DRAG_MS: u64 = 50;

/// How long a fling-and-catch fling takes: a quick flick, which a list carries on with.
const FLING_MS: u64 = 80;

/// The longest a fling is read as it goes (a list carried on longer goes on being read by the
/// scroll's next look).
const FLING_CATCH: Duration = Duration::from_millis(2500);

/// Whether a list keeps rows mounted beyond the screen in the direction it scrolls (`down`:
/// below it): React Native's FlatList does, with each such row in the tree at its place.
fn mounts_ahead(screen: &ScreenTree, rect: &Rect, down: bool) -> bool {
    screen.elements.iter().any(|e| if down { e.bounds.top >= rect.bottom } else { e.bounds.bottom <= rect.top })
}
const MAX_COVER_CLEARS: usize = 2;
/// How long a key press waits for the keyboard of a field that has focus.
const KEYBOARD_WAIT: Duration = Duration::from_millis(1500);

fn haversine_m(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let dla = la2 - la1;
    let dlo = (b.1 - a.1).to_radians();
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * 6_371_000.0 * h.sqrt().asin()
}
/// The texts a failed lookup saw, for its error: each once, in screen order, the first 40.
fn on_screen(screen: &ScreenTree) -> String {
    let mut seen = std::collections::HashSet::new();
    let texts: Vec<String> = (0..screen.elements.len())
        .filter(|&i| screen.matchable(i))
        .map(|i| screen.elements[i].label())
        .filter(|l| !l.is_empty() && seen.insert(*l))
        .take(40)
        .map(|l| format!("{l:?}"))
        .collect();
    if texts.is_empty() { "nothing with text".into() } else { texts.join(" | ") }
}

/// Maestro caps retry's maxRetries at 3.
const MAX_RETRIES: u32 = 3;

/// For VIRTUOSO_IOS_TRACE: a swipe in a direction, from the element's frame if it starts on one,
/// its start and end points, the screen and its length; and whether it ends on an edge of the
/// screen, where the system's own gestures start.
pub fn swipe_trace(dir: &str, frame: Option<&Rect>, screen: &Rect, from: (i32, i32), to: (i32, i32), ms: u64) -> String {
    let on = frame.map(|f| format!(" from {f}")).unwrap_or_default();
    let (w, h) = (screen.width(), screen.height());
    let edge = match to {
        (x, _) if x >= w => " (ends on the right edge)",
        (x, _) if x <= 0 => " (ends on the left edge)",
        (_, y) if y <= 0 => " (ends on the top edge)",
        (_, y) if y >= h => " (ends on the bottom edge)",
        _ => "",
    };
    format!("swipe {}{on} ({},{}) -> ({},{}) on {w}x{h}, {ms} ms{edge}", dir.to_ascii_uppercase(), from.0, from.1, to.0, to.1)
}

/// "x,y" in pixels or "x%,y%" of `within` (the screen, or an element when there is a selector).
pub fn parse_point(p: &str, within: &Rect) -> Result<(i32, i32)> {
    let (a, b) = p.split_once(',').ok_or_else(|| anyhow!("`{p}` is not a point (x,y or x%,y%)"))?;
    let coord = |v: &str, origin: i32, size: i32| -> Result<i32> {
        let v = v.trim();
        if let Some(pc) = v.strip_suffix('%') {
            let pc: f64 = pc.trim().parse().map_err(|_| anyhow!("`{p}` is not a point"))?;
            Ok(origin + (size as f64 * pc / 100.0).round() as i32)
        } else {
            let px: f64 = v.parse().map_err(|_| anyhow!("`{p}` is not a point"))?;
            Ok(origin + px as i32)
        }
    };
    Ok((coord(a, within.left, within.width())?, coord(b, within.top, within.height())?))
}

pub fn flow_name(flow: &Flow) -> String {
    flow.config.name.clone().unwrap_or_else(|| {
        flow.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "flow".into())
    })
}

pub fn describe_selector(s: &Selector) -> String {
    let mut parts = Vec::new();
    if let Some(t) = &s.text {
        parts.push(format!("\"{t}\""));
    }
    if let Some(id) = &s.id {
        parts.push(format!("id: {id}"));
    }
    if let Some(i) = &s.index {
        parts.push(format!("index: {i}"));
    }
    for (name, rel) in [("below", &s.below), ("above", &s.above), ("leftOf", &s.left_of), ("rightOf", &s.right_of), ("childOf", &s.child_of), ("containsChild", &s.contains_child)] {
        if let Some(r) = rel {
            parts.push(format!("{name} {}", describe_selector(r)));
        }
    }
    for (name, v) in [("enabled", s.enabled), ("checked", s.checked), ("focused", s.focused), ("selected", s.selected)] {
        if let Some(v) = v {
            parts.push(format!("{name}: {v}"));
        }
    }
    if parts.is_empty() {
        "any element".into()
    } else {
        parts.join(", ")
    }
}

/// System dialog buttons that accept, most specific first (Android's permission dialog offers
/// "While using the app" and "Only this time" before a plain "Allow").
const ACCEPT_LABELS: &[&str] = &["While using the app", "Allow only while using the app", "Allow all", "Allow", "Only this time", "OK", "Accept", "Continue", "Yes"];
const DISMISS_LABELS: &[&str] = &["Don't allow", "Deny", "Deny & don't ask again", "Don't allow & don't ask again", "Not now", "Cancel", "No", "Dismiss"];

/// The quiet a tap on the field that has the keyboard waits for: it moves only the caret (one
/// selection event, no layout), so the usual 300 ms would be all waiting.
const CARET_TAP_QUIET: Duration = Duration::from_millis(100);

/// Element `i` is the focused editable and a keyboard is up: a tap on it moves its caret.
fn caret_tap(screen: &ScreenTree, i: usize) -> bool {
    use crate::screen::{EDITABLE, FOCUSED, KEYBOARD};
    let e = &screen.elements[i];
    e.has(EDITABLE) && e.has(FOCUSED) && screen.elements.iter().any(|k| k.has(KEYBOARD))
}

/// Labels compare without case, and with typographic apostrophes as plain ones.
/// The centre of the on-screen keyboard's key for `key` (Backspace or Enter), when a keyboard
/// shows one. Gboard labels its Enter key by the field's action ("Done", "Search"...).
fn keyboard_key(screen: &ScreenTree, key: Key) -> Option<(i32, i32)> {
    use crate::screen::{CLICKABLE, KEYBOARD};
    let is_key = |e: &crate::screen::Element| match key {
        Key::Backspace => e.label() == "Delete",
        _ => e.id.ends_with("key_pos_ime_action") || matches!(e.label(), "Enter" | "Return"),
    };
    let rect = screen.screen_rect();
    screen
        .elements
        .iter()
        .find(|e| e.has(KEYBOARD) && e.has(CLICKABLE) && is_key(e) && e.bounds.intersect(&rect).area() > 0)
        .map(|e| e.bounds.center())
}

fn same_label(have: &str, want: &str) -> bool {
    // A typographic apostrophe read as a plain one; compared as it goes, no copy made.
    let mut a = have.trim().chars().map(|c| if c == '\u{2019}' { '\'' } else { c });
    let mut b = want.chars();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if x.eq_ignore_ascii_case(&y) => {}
            _ => return false,
        }
    }
}

/// The longest a command waiting for an element (or for one to go) waits for the screen to
/// change before it looks again; a change ends the wait at once.
const CHANGE_WAIT: Duration = Duration::from_millis(200);

/// How often a wait on an element's state (enabled, checked, selected, focused) reads past the
/// cache: a whole tree each, so not on every look.
const STATE_FRESH_READ: Duration = Duration::from_secs(1);

/// How long a tree showing a text only inside a merged label holds still before the text is
/// looked for in the pixels ahead of the wait's end: a settle's quiet (iOS 26's Settings adds
/// rows a moment after it starts, and holds still this long once they are in).
const MERGED_QUIET: Duration = Duration::from_millis(300);

/// Whether two reads have the same elements: the same shared tree (an iOS read of a screen that
/// did not change), or equal ones.
fn same_elements(a: &std::sync::Arc<[crate::screen::Element]>, b: &std::sync::Arc<[crate::screen::Element]>) -> bool {
    std::sync::Arc::ptr_eq(a, b) || a == b
}

/// When a wait on `sel` first reads past the cache: None when it asks no state.
fn state_fresh_at(sel: &Selector) -> Option<Instant> {
    asks_state(sel).then(|| Instant::now() + STATE_FRESH_READ)
}

/// Whether the selector, or one it is relative to, asks for a state.
fn asks_state(sel: &Selector) -> bool {
    let own = sel.enabled.is_some() || sel.checked.is_some() || sel.focused.is_some() || sel.selected.is_some();
    let related = [&sel.below, &sel.above, &sel.left_of, &sel.right_of, &sel.child_of, &sel.contains_child];
    own || related.iter().any(|r| r.as_deref().is_some_and(asks_state)) || sel.contains_descendants.iter().any(asks_state)
}

/// How long `waitUntilVisible` waits for whatever covers an element to go.
const UNCOVER_TIMEOUT: Duration = Duration::from_secs(10);

/// A host command that never returns must not hang the run.
const RUN_SHELL_TIMEOUT: Duration = Duration::from_secs(30);

/// Runs a command line in the host's shell; its trimmed stdout, or an error with its output.
fn run_shell(command: &str, env: &[(String, String)], timeout: Duration) -> Result<String> {
    use std::process::{Command, Stdio};
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(command);
        c
    } else {
        let mut c = Command::new("sh");
        c.arg("-c").arg(command);
        c
    };
    cmd.envs(env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| anyhow!("runShell: cannot start the shell: {e}"))?;
    // Read the pipes on their own threads so a chatty command cannot block on a full pipe.
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut out, &mut s);
        s
    });
    let err = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::Read::read_to_string(&mut err, &mut s);
        s
    });
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            bail!("runShell: `{command}` did not finish within {} ms", timeout.as_millis());
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() {
        bail!("runShell: `{command}` failed ({status}): {}", format!("{out}{err}").trim());
    }
    Ok(out.trim().to_string())
}

/// A one-line description of a command, as the live view and reports show it.
pub fn describe(cmd: &Cmd) -> String {
    match cmd {
        Cmd::LaunchApp(l) => format!("Launch app{}", l.app_id.as_ref().map(|a| format!(" {a}")).unwrap_or_default()),
        Cmd::TapOn(t) => {
            let verb = if t.long_press { "Long press on" } else if t.repeat.as_deref() == Some("2") { "Double tap on" } else { "Tap on" };
            match &t.point {
                Some(p) if t.selector == Selector::default() => format!("{verb} point {p}"),
                _ => format!("{verb} {}", describe_selector(&t.selector)),
            }
        }
        Cmd::AssertVisible(s) => format!("Assert that {} is visible", describe_selector(s)),
        Cmd::AssertNotVisible(s) => format!("Assert that {} is not visible", describe_selector(s)),
        Cmd::InputText { text } => format!("Input text {text}"),
        Cmd::RunFlow(r) => format!("Run flow {}", r.file.clone().unwrap_or_else(|| "(inline)".into())),
        other => name_of(other).to_string(),
    }
}

/// How long an element must stay at one place before a tap trusts its frame, and how long a
/// tap waits for that at most.
const REST_MS: Duration = Duration::from_millis(50);
const REST_WAIT: Duration = Duration::from_secs(2);
const REST_POLL: Duration = Duration::from_millis(15);

/// Whether the command's first request to the device is a read of the screen for a lookup.
/// The text the step waits to see, when it is a plain positive text lookup (no pattern, no
/// variable, nothing else to match): a settle before it may end once the screen shows that text.
/// A text whose every metacharacter is escaped (`Cart \(3\)`) matches one string only, so it
/// counts, unescaped.
fn expected_text(cmd: &Cmd) -> Option<std::borrow::Cow<'_, str>> {
    let sel = match cmd {
        Cmd::AssertVisible(sel) | Cmd::ExtendedWaitUntil { visible: Some(sel), .. } => sel,
        _ => return None,
    };
    let text = sel.text.as_deref()?;
    let plain = Selector { text: sel.text.clone(), ..Selector::default() } == *sel;
    if !plain || text.is_empty() || text.contains("${") {
        return None;
    }
    unescaped_literal(text)
}

/// The id the step waits to see, when it is a positive lookup naming a literal id (escaped as a
/// text may be), whatever else it asks for: a settle before it may end once an element with that
/// id shows. The step's own lookup still checks its text, its state and the rest.
fn expected_id(cmd: &Cmd) -> Option<std::borrow::Cow<'_, str>> {
    let sel = match cmd {
        Cmd::AssertVisible(sel) | Cmd::ExtendedWaitUntil { visible: Some(sel), .. } => sel,
        _ => return None,
    };
    let id = sel.id.as_deref().filter(|id| !id.is_empty() && !id.contains("${"))?;
    unescaped_literal(id)
}

/// The one string a regex matches when it is a literal: every metacharacter in it escaped with
/// a backslash. None when it has a bare metacharacter or another escape (`\d`, `\n`).
fn unescaped_literal(text: &str) -> Option<std::borrow::Cow<'_, str>> {
    const META: &str = ".*+?()[]{}|^$\\";
    if !text.chars().any(|c| META.contains(c)) {
        return Some(std::borrow::Cow::Borrowed(text));
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next().filter(|e| META.contains(*e))?),
            c if META.contains(c) => return None,
            c => out.push(c),
        }
    }
    Some(std::borrow::Cow::Owned(out))
}

/// List box `b` (element `k`) cut so that a drag through its middle (`cx`), whose ends are
/// `edge_of` the box in from its top and bottom, neither starts nor ends on an element shown
/// outside the list (not in it, not around it): one under the lower end moves the box's bottom
/// to its top, one under the upper end its top to its bottom. Any such element, pressable or
/// not: a footer's note or a Pressable with no role takes the drag as well as a button. Only
/// what is under an end counts, so a list nothing covers there keeps its whole box; and not
/// what also covers the box's middle (a window or a backdrop behind the list, not over its end).
/// The whole box when what is left would be under half of it.
fn free_of_overlays(screen: &ScreenTree, k: usize, b: Rect, cx: i32, edge_of: impl Fn(Rect) -> i32) -> Rect {
    use crate::screen::VISIBLE;
    let middle = b.center().1;
    let outside: Vec<Rect> = (0..screen.elements.len())
        .filter(|&j| j != k && !screen.is_ancestor(k, j) && !screen.is_ancestor(j, k) && screen.elements[j].has(VISIBLE))
        .map(|j| screen.elements[j].bounds)
        .filter(|o| o.area() > 0 && !o.contains(cx, middle))
        .collect();
    let mut r = b;
    // A cut moves an end onto what may be another element (a footer's note above its button).
    for _ in 0..4 {
        let edge = edge_of(r);
        let (upper, lower) = (r.top + edge, r.bottom - edge);
        let bottom = outside.iter().filter(|o| o.contains(cx, lower)).map(|o| o.top).min().unwrap_or(r.bottom);
        let top = outside.iter().filter(|o| o.contains(cx, upper)).map(|o| o.bottom).max().unwrap_or(r.top);
        if (top, bottom) == (r.top, r.bottom) {
            break;
        }
        if bottom - top < b.height() / 2 {
            return b;
        }
        r = Rect { top, bottom, ..r };
    }
    r
}

fn starts_with_a_lookup(cmd: &Cmd) -> bool {
    match cmd {
        Cmd::TapOn(t) => t.selector != Selector::default(),
        Cmd::AssertVisible(..) | Cmd::AssertNotVisible(..) | Cmd::CopyTextFrom(..) | Cmd::ScrollUntilVisible(..) => true,
        Cmd::ExtendedWaitUntil { visible, not_visible, .. } => visible.is_some() || not_visible.is_some(),
        _ => false,
    }
}

/// Whether the command only types: a key, text or an erase.
fn types(cmd: &Cmd) -> bool {
    matches!(cmd, Cmd::PressKey { .. } | Cmd::InputText { .. } | Cmd::InputRandom { .. } | Cmd::EraseText { .. })
}

/// Whether a selector waits for the system's "Open in “App”?" prompt over a link: its text
/// matches the prompt's (speedrun's `Open in .*`), and it names nothing else.
fn is_link_prompt(sel: &Selector) -> bool {
    let only_text = Selector { text: None, ..sel.clone() } == Selector::default();
    only_text && sel.text.as_deref().is_some_and(|t| crate::select::Pattern::cached(t).matches("Open in “App”?"))
}

/// Whether a command restarts an optional lookup's window: the commands Maestro counts as
/// "mutating" (Orchestra.kt, `executeCommand`). Checks, `extendedWaitUntil`, screenshots,
/// recordings, the clipboard, permissions and the keychain do not; `waitForAnimationToEnd` and
/// `evalScript` do. A container's own commands count one by one.
fn may_change_the_app(cmd: &Cmd) -> bool {
    !matches!(
        cmd,
        Cmd::AssertVisible(..)
            | Cmd::AssertNotVisible(..)
            | Cmd::AssertTrue { .. }
            | Cmd::AssertScreenshot { .. }
            | Cmd::AssertDarkMode { .. }
            | Cmd::ExtendedWaitUntil { .. }
            | Cmd::CopyTextFrom(..)
            | Cmd::SetClipboard { .. }
            | Cmd::SetPermissions { .. }
            | Cmd::ClearKeychain
            | Cmd::TakeScreenshot { .. }
            | Cmd::StartRecording { .. }
            | Cmd::StopRecording
            | Cmd::RunFlow(..)
            | Cmd::Repeat { .. }
            | Cmd::Retry { .. }
    )
}

/// A command's name, for those without their own wording (no Debug formatting: its code for
/// every command type is ~30 KB of the binary).
fn name_of(cmd: &Cmd) -> &'static str {
    match cmd {
        Cmd::LaunchApp(..) => "LaunchApp",
        Cmd::TapOn(..) => "TapOn",
        Cmd::AssertVisible(..) => "AssertVisible",
        Cmd::AssertNotVisible(..) => "AssertNotVisible",
        Cmd::InputText { .. } => "InputText",
        Cmd::RunFlow(..) => "RunFlow",
        Cmd::Back => "Back",
        Cmd::HideKeyboard => "HideKeyboard",
        Cmd::WaitForAnimationToEnd { .. } => "WaitForAnimationToEnd",
        Cmd::StopApp { .. } => "StopApp",
        Cmd::KillApp { .. } => "KillApp",
        Cmd::ClearState { .. } => "ClearState",
        Cmd::ClearKeychain => "ClearKeychain",
        Cmd::PasteText => "PasteText",
        Cmd::Scroll => "Scroll",
        Cmd::EraseText { .. } => "EraseText",
        Cmd::InputRandom { .. } => "InputRandom",
        Cmd::AssertTrue { .. } => "AssertTrue",
        Cmd::ExtendedWaitUntil { .. } => "ExtendedWaitUntil",
        Cmd::Swipe(..) => "Swipe",
        Cmd::ScrollUntilVisible(..) => "ScrollUntilVisible",
        Cmd::PressKey { .. } => "PressKey",
        Cmd::CopyTextFrom(..) => "CopyTextFrom",
        Cmd::SetClipboard { .. } => "SetClipboard",
        Cmd::OpenLink { .. } => "OpenLink",
        Cmd::TakeScreenshot { .. } => "TakeScreenshot",
        Cmd::AssertScreenshot { .. } => "AssertScreenshot",
        Cmd::StartRecording { .. } => "StartRecording",
        Cmd::StopRecording => "StopRecording",
        Cmd::SetOrientation { .. } => "SetOrientation",
        Cmd::SetLocation { .. } => "SetLocation",
        Cmd::Travel { .. } => "Travel",
        Cmd::SetAirplaneMode { .. } => "SetAirplaneMode",
        Cmd::ToggleAirplaneMode => "ToggleAirplaneMode",
        Cmd::SetPermissions { .. } => "SetPermissions",
        Cmd::AddMedia { .. } => "AddMedia",
        Cmd::SetDarkMode { .. } => "SetDarkMode",
        Cmd::ToggleDarkMode => "ToggleDarkMode",
        Cmd::AssertDarkMode { .. } => "AssertDarkMode",
        Cmd::Repeat { .. } => "Repeat",
        Cmd::Retry(..) => "Retry",
        Cmd::RunScript { .. } => "RunScript",
        Cmd::EvalScript { .. } => "EvalScript",
        Cmd::Wait { .. } => "Wait",
        Cmd::RunShell { .. } => "RunShell",
        Cmd::OpenNotifications => "OpenNotifications",
        Cmd::DragAndDrop { .. } => "DragAndDrop",
        Cmd::Alert { .. } => "Alert",
    }
}

/// Whether any text of a selector, or of the selectors in it, has a `${...}` to expand.
fn has_expansion(s: &Selector) -> bool {
    let text = |o: &Option<String>| o.as_deref().is_some_and(|v| v.contains("${"));
    let nested = |o: &Option<Box<Selector>>| o.as_deref().is_some_and(has_expansion);
    text(&s.text)
        || text(&s.id)
        || text(&s.index)
        || [&s.below, &s.above, &s.left_of, &s.right_of, &s.child_of, &s.contains_child].into_iter().any(nested)
        || s.contains_descendants.iter().any(has_expansion)
}
