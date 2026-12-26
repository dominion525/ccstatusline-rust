//! Stand-ins for the machine in unit tests.

use std::collections::{HashMap, VecDeque};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, UNIX_EPOCH};

use crate::context::Context;
use crate::http::{Request, Response};
use crate::settings::{Settings, WidgetItem};
use crate::status::StatusJson;
use crate::system::{Invocation, RunError, System};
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

/// A repository without a config.
pub fn create_repository() -> TempDir {
    let root = TempDir::new();
    std::fs::create_dir(root.join(".git")).unwrap();
    std::fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(root.join(".git/index"), "").unwrap();
    root
}

pub fn set_mtime(path: &Path, since_epoch: Duration) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + since_epoch).unwrap();
}

pub struct Call {
    pub command: String,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    pub removed_env: Vec<String>,
}

/// Answers commands with prepared results, in order, and records them.
pub struct FakeSystem {
    results: Mutex<VecDeque<Result<String, RunError>>>,
    calls: Mutex<Vec<Call>>,
    responses: Mutex<VecDeque<Option<Response>>>,
    requests: Mutex<Vec<String>>,
    now_ms: Mutex<f64>,
    run_duration_ms: Mutex<f64>,
    env: HashMap<&'static str, String>,
    /// What programs that fail say.
    pub error_message: String,
    /// On macOS, where a test asks for it.
    username: Option<String>,
    home: TempDir,
}

impl FakeSystem {
    /// `None` stands for a command that fails.
    pub fn new<'a>(outputs: impl IntoIterator<Item = Option<&'a str>>) -> Self {
        let results = outputs.into_iter();
        Self::with_results(results.map(|output| output.ok_or(RunError::Failed)))
    }

    pub fn with_results<'a>(results: impl IntoIterator<Item = Result<&'a str, RunError>>) -> Self {
        let results = results.into_iter();
        FakeSystem {
            results: Mutex::new(results.map(|result| result.map(str::to_owned)).collect()),
            calls: Mutex::default(),
            responses: Mutex::default(),
            requests: Mutex::default(),
            now_ms: Mutex::new(1000.0),
            run_duration_ms: Mutex::new(0.0),
            env: HashMap::new(),
            error_message: String::new(),
            username: None,
            home: TempDir::new(),
        }
    }

    pub fn calls(&self) -> MutexGuard<'_, Vec<Call>> {
        self.calls.lock().unwrap()
    }

    pub fn commands(&self) -> Vec<String> {
        self.calls().iter().map(|c| c.command.clone()).collect()
    }

    /// Prepares the response to the next request without one.
    pub fn reply(&self, status: u16, retry_after: Option<&str>, body: &str) {
        self.responses.lock().unwrap().push_back(Some(Response {
            status,
            retry_after: retry_after.map(str::to_owned),
            body: body.to_owned(),
        }));
    }

    pub fn fail_request(&self) {
        self.responses.lock().unwrap().push_back(None);
    }

    pub fn requests(&self) -> MutexGuard<'_, Vec<String>> {
        self.requests.lock().unwrap()
    }

    pub fn set_now(&self, now_ms: f64) {
        *self.now_ms.lock().unwrap() = now_ms;
    }

    pub fn set_run_duration(&self, duration_ms: f64) {
        *self.run_duration_ms.lock().unwrap() = duration_ms;
    }

    pub fn set_env(&mut self, name: &'static str, value: &str) {
        self.env.insert(name, value.to_owned());
    }

    /// Without a username, it can't be found out.
    pub fn set_macos(&mut self, username: &str) {
        self.username = Some(username.to_owned());
    }
}

impl System for FakeSystem {
    fn run_bytes(&self, invocation: &Invocation) -> Result<Vec<u8>, RunError> {
        self.calls.lock().unwrap().push(Call {
            command: format!("{} {}", invocation.program, invocation.args.join(" ")),
            cwd: invocation.cwd.map(str::to_owned),
            env: invocation
                .env
                .iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            removed_env: (invocation.removed_env.iter())
                .map(|name| name.to_string())
                .collect(),
        });
        *self.now_ms.lock().unwrap() += *self.run_duration_ms.lock().unwrap();
        self.results
            .lock()
            .unwrap()
            .pop_front()
            .expect("a result for every command")
            .map(String::into_bytes)
    }

    fn run_explained(&self, invocation: &Invocation) -> Result<String, (RunError, String)> {
        self.run(invocation)
            .map_err(|error| (error, self.error_message.clone()))
    }

    fn start_self(&self, args: &[&str]) -> bool {
        self.calls.lock().unwrap().push(Call {
            command: format!("self {}", args.join(" ")),
            cwd: None,
            env: Vec::new(),
            removed_env: Vec::new(),
        });
        true
    }

    fn http_get(&self, request: &Request) -> Option<Response> {
        let headers = request.headers.iter();
        let headers: Vec<_> = headers.map(|(k, v)| format!("{k}: {v}")).collect();
        let proxy = request.proxy.map(|proxy| format!(" via {proxy}"));
        self.requests.lock().unwrap().push(format!(
            "{} {}{}",
            request.url,
            headers.join(", "),
            proxy.unwrap_or_default()
        ));
        self.responses
            .lock()
            .unwrap()
            .pop_front()
            .expect("a response for every request")
    }

    fn now_ms(&self) -> f64 {
        *self.now_ms.lock().unwrap()
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        Some(self.home.join("cache"))
    }

    fn home_dir(&self) -> Option<PathBuf> {
        Some(self.home.to_path_buf())
    }

    fn username(&self) -> Option<String> {
        self.username.clone().filter(|name| !name.is_empty())
    }

    fn is_macos(&self) -> bool {
        self.username.is_some()
    }

    fn env(&self, name: &str) -> Option<String> {
        self.env.get(name).cloned()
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

/// The same in a repository without a config, as that of these tests can have any.
pub fn render_git_widget(
    widget: &dyn Widget,
    item: &WidgetItem,
    system: &FakeSystem,
) -> Option<String> {
    let root = create_repository();
    let status = serde_json::json!({ "cwd": root.str() });
    render_widget(widget, item, &status.to_string(), system)
}
