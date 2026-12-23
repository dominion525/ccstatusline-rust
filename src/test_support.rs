//! Stand-ins for the machine in unit tests.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::context::Context;
use crate::settings::{Settings, WidgetItem};
use crate::status::StatusJson;
use crate::system::{Invocation, System};
use crate::widgets::Widget;

/// A directory that is removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ccstatusline-rust-unit-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        );
        let path = std::env::temp_dir().join(name);
        std::fs::create_dir(&path).unwrap();
        TempDir(path)
    }

    pub fn str(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub struct Call {
    pub command: String,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
}

/// Answers commands with prepared outputs, in order, and records them.
pub struct FakeSystem {
    outputs: RefCell<VecDeque<Option<String>>>,
    calls: RefCell<Vec<Call>>,
    now_ms: Cell<f64>,
    run_duration_ms: Cell<f64>,
    env: Vec<&'static str>,
    home: TempDir,
}

impl FakeSystem {
    pub fn new<const N: usize>(outputs: [Option<&str>; N]) -> Self {
        FakeSystem {
            outputs: RefCell::new(outputs.iter().map(|o| o.map(str::to_owned)).collect()),
            calls: RefCell::default(),
            now_ms: Cell::new(1000.0),
            run_duration_ms: Cell::new(0.0),
            env: Vec::new(),
            home: TempDir::new(),
        }
    }

    pub fn calls(&self) -> std::cell::Ref<'_, Vec<Call>> {
        self.calls.borrow()
    }

    pub fn commands(&self) -> Vec<String> {
        self.calls().iter().map(|c| c.command.clone()).collect()
    }

    pub fn set_now(&self, now_ms: f64) {
        self.now_ms.set(now_ms);
    }

    pub fn set_run_duration(&self, duration_ms: f64) {
        self.run_duration_ms.set(duration_ms);
    }

    pub fn set_env(&mut self, name: &'static str) {
        self.env.push(name);
    }
}

impl System for FakeSystem {
    fn run(&self, invocation: &Invocation) -> Option<String> {
        self.calls.borrow_mut().push(Call {
            command: format!("{} {}", invocation.program, invocation.args.join(" ")),
            cwd: invocation.cwd.map(str::to_owned),
            env: invocation
                .env
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
        });
        self.now_ms
            .set(self.now_ms.get() + self.run_duration_ms.get());
        self.outputs
            .borrow_mut()
            .pop_front()
            .expect("an output for every command")
    }

    fn now_ms(&self) -> f64 {
        self.now_ms.get()
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        Some(self.home.join("cache"))
    }

    fn has_env(&self, name: &str) -> bool {
        self.env.contains(&name)
    }
}

/// Renders a widget for a status JSON.
pub fn render_widget(
    widget: &dyn Widget,
    item: &WidgetItem,
    status: &str,
    system: &FakeSystem,
) -> Option<String> {
    let status = StatusJson::parse(status).unwrap();
    let mut settings = Settings::parse(r#"{"version":4,"lines":[]}"#).unwrap();
    settings.lines.push(vec![item.clone()]);
    widget.render(item, &Context::new(&status, &settings, system).unwrap())
}
