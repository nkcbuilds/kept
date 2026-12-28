//! Names, descriptions and tags written by a model the user picks: the Claude Code or Codex
//! CLI they already have (signed in with their own account), an API key (Anthropic, OpenAI or
//! Google Gemini), or a model running on this PC (Ollama, LM Studio). Nothing leaves the PC
//! until a provider is chosen in Settings › AI.
//!
//! One worker thread takes the queue: what the user asks for ("Describe and tag with AI"), and,
//! when "Tag new items automatically" is on, everything saved since it was turned on.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::Deserialize;

use crate::library::{Library, Store, clean_tags, now_ms};
use crate::model::{Item, Kind};
use crate::settings::AiSettings;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    ClaudeCode,
    Codex,
    Anthropic,
    OpenAi,
    Gemini,
    Local,
}

pub const PROVIDERS: [Provider; 6] = [Provider::ClaudeCode, Provider::Codex, Provider::Anthropic, Provider::OpenAi, Provider::Gemini, Provider::Local];

impl Provider {
    pub fn id(self) -> &'static str {
        match self {
            Provider::ClaudeCode => "claude-code",
            Provider::Codex => "codex",
            Provider::Anthropic => "anthropic",
            Provider::OpenAi => "openai",
            Provider::Gemini => "gemini",
            Provider::Local => "local",
        }
    }

    pub fn from_id(id: &str) -> Option<Provider> {
        PROVIDERS.into_iter().find(|p| p.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Provider::ClaudeCode => "Claude Code",
            Provider::Codex => "Codex",
            Provider::Anthropic => "Anthropic API",
            Provider::OpenAi => "OpenAI API",
            Provider::Gemini => "Google Gemini API",
            Provider::Local => "Local model",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Provider::ClaudeCode if crate::os::MAC => "The Claude Code app on this Mac, signed in with your Claude account. No key needed.",
            Provider::ClaudeCode => "The Claude Code app on this PC, signed in with your Claude account. No key needed.",
            Provider::Codex if crate::os::MAC => "The Codex CLI on this Mac, signed in with your ChatGPT account. No key needed.",
            Provider::Codex => "The Codex CLI on this PC, signed in with your ChatGPT account. No key needed.",
            Provider::Anthropic => "Claude through your own Anthropic API key. Billed to your Anthropic account.",
            Provider::OpenAi => "GPT through your own OpenAI API key. Billed to your OpenAI account.",
            Provider::Gemini => "Gemini through your own Google AI Studio key.",
            Provider::Local if crate::os::MAC => "A vision model running on this Mac in Ollama or LM Studio. Nothing leaves the Mac.",
            Provider::Local => "A vision model running on this PC in Ollama or LM Studio. Nothing leaves the PC.",
        }
    }

    pub fn uses_key(self) -> bool {
        matches!(self, Provider::Anthropic | Provider::OpenAi | Provider::Gemini)
    }

    /// What an empty model field means. The CLIs use whatever model they're set to.
    pub fn default_model(self) -> &'static str {
        match self {
            Provider::ClaudeCode | Provider::Codex | Provider::Local => "",
            Provider::Anthropic => "claude-opus-5-6",
            Provider::OpenAi => "gpt-5-mini",
            Provider::Gemini => "gemini-flash-latest",
        }
    }

    pub fn key_url(self) -> &'static str {
        match self {
            Provider::Anthropic => "https://platform.claude.com/settings/keys",
            Provider::OpenAi => "https://platform.openai.com/api-keys",
            Provider::Gemini => "https://aistudio.google.com/apikey",
            _ => "",
        }
    }

    fn base_url(self, local: &str) -> String {
        match self {
            Provider::OpenAi => "https://api.openai.com/v1".into(),
            Provider::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            _ => {
                let u = local.trim().trim_end_matches('/');
                if u.is_empty() { DEFAULT_LOCAL_URL.into() } else { u.to_string() }
            }
        }
    }
}

pub const DEFAULT_LOCAL_URL: &str = "http://localhost:11434/v1";

/// What the model returns for an item.
#[derive(Clone, Debug, Default, Deserialize, schemars::JsonSchema)]
pub struct Suggestion {
    /// A short, specific name for what the item shows.
    pub title: String,
    /// One or two sentences on what it is and what makes it worth keeping.
    pub description: String,
    /// Three to eight lowercase tags.
    pub tags: Vec<String>,
}

const SCHEMA: &str = r#"{"type":"object","properties":{"title":{"type":"string"},"description":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}}},"required":["title","description","tags"],"additionalProperties":false}"#;

const INSTRUCTIONS: &str = "You label items saved to a designer's visual-inspiration library, so they can find them again by searching. You get one item: its picture (for a video, a frame and a strip of frames across it) and what is known about it.

Return:
- title: a short, specific name for what it shows, 2 to 6 words, sentence case, no quotes, no file extension, no site name. Name the thing, not the picture (\"Banking app onboarding screens\", not \"Screenshot of an app\").
- description: one or two plain sentences, 45 words at most, on what it is and what makes it worth keeping as a reference: layout, style, technique, typography, colour or motion. No preamble like \"This image shows\", and don't mention what the picture doesn't show. For a video, describe the video itself, as someone watching it would: never mention frames, strips or stills.
- tags: 3 to 8 tags, lowercase, singular, one or two words each, words separated by spaces. Cover what it is (ui, poster, logo, photo, illustration, 3d, typography, packaging, motion…), its subject, and its style or notable techniques. When the library already has a tag for an idea, use that exact tag instead of a new near-duplicate. No colour tags unless colour is the point. No hashtags.

Use only the picture and the facts given. Don't guess brand names you can't read. Write in English.";

/// What the model is shown: JPEG pictures and a description of the item.
pub struct Input {
    pub images: Vec<Vec<u8>>,
    pub context: String,
}

#[derive(Debug)]
pub enum Error {
    /// The provider can't be used as set up (not installed, signed out, no key…): stop the queue.
    Setup(String),
    /// This item failed; the next may not.
    Item(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Setup(s) | Error::Item(s) => f.write_str(s),
        }
    }
}

/// A provider and how to reach it, as chosen in Settings.
#[derive(Clone, Debug)]
pub struct Config {
    pub provider: Provider,
    pub model: String,
    /// How hard the model thinks (low, medium, high…); empty to leave it to the provider.
    pub effort: String,
    pub local_url: String,
    pub rename: bool,
}

impl Config {
    pub fn from_settings(s: &AiSettings) -> Option<Config> {
        let provider = Provider::from_id(&s.provider)?;
        Some(Config { provider, model: s.model(provider), effort: s.effort(provider), local_url: s.local_url.clone(), rename: s.rename })
    }

    /// "Claude Code · sonnet", for the inspector's note of who wrote the labels.
    pub fn label(&self) -> String {
        let m = if self.model.is_empty() { self.provider.default_model() } else { &self.model };
        if m.is_empty() { self.provider.name().to_string() } else { format!("{} · {m}", self.provider.name()) }
    }
}

pub fn key_name(p: Provider) -> String {
    format!("{} API key", p.id())
}

pub fn saved_key(p: Provider) -> Option<String> {
    crate::secret::get(&key_name(p))
}

// Settings the worker reads, kept in step with the window's ------------------------------------

static SETTINGS: RwLock<Option<AiSettings>> = RwLock::new(None);

pub fn configure(s: &AiSettings) {
    *SETTINGS.write().unwrap_or_else(|e| e.into_inner()) = Some(s.clone());
}

fn current() -> AiSettings {
    SETTINGS.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

// Running a provider -------------------------------------------------------------------------

/// Label one item with the configured provider.
pub fn suggest(cfg: &Config, input: &Input) -> Result<Suggestion, Error> {
    let mut model = if cfg.model.trim().is_empty() { cfg.provider.default_model().to_string() } else { cfg.model.trim().to_string() };
    if model.is_empty() && cfg.provider == Provider::Codex {
        // Not the model in Codex's own config: that one may be one a ChatGPT plan can't use.
        model = default_model_of(Provider::Codex).unwrap_or_default();
    }
    let effort = cfg.effort.trim();
    let s = match cfg.provider {
        Provider::ClaudeCode => claude_code(&model, effort, input),
        Provider::Codex => codex(&model, effort, input),
        Provider::Anthropic => anthropic_api(&model, effort, input),
        Provider::OpenAi | Provider::Gemini | Provider::Local => openai_compatible(cfg.provider, &cfg.local_url, &model, input),
    }?;
    Ok(tidy(s))
}

fn tidy(mut s: Suggestion) -> Suggestion {
    s.title = s.title.trim().trim_matches(['"', '\u{201c}', '\u{201d}', '.']).trim().chars().take(90).collect();
    s.description = s.description.trim().chars().take(600).collect();
    s.tags = clean_tags(s.tags.iter().map(|t| t.replace(['_', '-'], " ").split_whitespace().collect::<Vec<_>>().join(" ")))
        .into_iter()
        .filter(|t| t.chars().count() <= 32)
        .take(10)
        .collect();
    s
}

fn scratch_dir() -> PathBuf {
    let d = std::env::temp_dir().join("Kept-ai");
    let _ = std::fs::create_dir_all(&d);
    d
}

#[cfg(windows)]
fn hide(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn hide(_: &mut Command) {}

/// Run a CLI with `stdin`, give it `limit`, and return (success, stdout, stderr).
fn run(mut c: Command, stdin: &[u8], limit: Duration) -> Result<(bool, String, String), String> {
    hide(&mut c);
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    if let Some(mut w) = child.stdin.take() {
        let data = stdin.to_vec();
        std::thread::spawn(move || {
            let _ = w.write_all(&data);
        });
    }
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let o = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = out.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let e = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_string(&mut s);
        }
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("no answer in {} s", limit.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Ok((status.success(), o.join().unwrap_or_default(), e.join().unwrap_or_default()))
}

/// Where a CLI is: PATH (and Kept's tools folder), then where its installer puts it.
pub fn find_cli(p: Provider) -> Option<PathBuf> {
    let home = crate::os::home();
    let (name, spots): (&str, Vec<PathBuf>) = match p {
        Provider::ClaudeCode => ("claude", vec![home.join(".local").join("bin").join(crate::os::exe("claude")), home.join(".claude").join("local").join("claude")]),
        Provider::Codex if cfg!(windows) => {
            let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
            ("codex", vec![local.join("Programs").join("OpenAI").join("Codex").join("bin").join("codex.exe")])
        }
        // Homebrew and npm put it on PATH (os::fix_path adds their folders).
        Provider::Codex => ("codex", Vec::new()),
        _ => return None,
    };
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    crate::tools::find(name)
        .or_else(|| spots.into_iter().find(|p| p.is_file()))
        .or_else(|| Some(appdata.join("npm").join(format!("{name}.cmd"))).filter(|p| p.is_file()))
}

fn claude_code(model: &str, effort: &str, input: &Input) -> Result<Suggestion, Error> {
    let exe = find_cli(Provider::ClaudeCode).ok_or_else(|| Error::Setup("Claude Code isn't installed. Get it at claude.com/claude-code.".into()))?;
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut content: Vec<serde_json::Value> = input
        .images
        .iter()
        .map(|img| serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b64.encode(img)}}))
        .collect();
    content.push(serde_json::json!({"type": "text", "text": input.context}));
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": content}});
    // The instructions go in a file: an npm install runs claude.cmd, and a batch file can't
    // take an argument with line breaks in it.
    let instructions = scratch_dir().join("instructions.txt");
    if std::fs::read_to_string(&instructions).ok().as_deref() != Some(INSTRUCTIONS) {
        crate::library::write_atomic(&instructions, INSTRUCTIONS.as_bytes()).map_err(|e| Error::Item(format!("Claude Code: {e}")))?;
    }
    let mut c = Command::new(&exe);
    c.current_dir(scratch_dir()).args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--json-schema",
        SCHEMA,
        "--tools",
        "",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--disable-slash-commands",
        "--system-prompt-file",
    ])
    .arg(&instructions);
    if !model.is_empty() {
        c.args(["--model", model]);
    }
    if !effort.is_empty() {
        c.args(["--effort", effort]);
    }
    let (_, out, err) = run(c, format!("{line}\n").as_bytes(), Duration::from_secs(180)).map_err(|e| Error::Item(format!("Claude Code: {e}")))?;
    let result = out.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).find(|v| v["type"] == "result");
    let Some(r) = result else {
        let msg = first_line(&err).unwrap_or_else(|| first_line(&out).unwrap_or_else(|| "no answer".into()));
        return Err(classify_claude(&msg));
    };
    if r["is_error"] == true || r["structured_output"].is_null() {
        let msg = r["result"].as_str().map(str::to_string).or_else(|| r["errors"].get(0).and_then(|e| e.as_str()).map(str::to_string)).unwrap_or_else(|| r["subtype"].as_str().unwrap_or("failed").to_string());
        return Err(classify_claude(&msg));
    }
    serde_json::from_value(r["structured_output"].clone()).map_err(|e| Error::Item(format!("Claude Code answered oddly: {e}")))
}

fn classify_claude(msg: &str) -> Error {
    let l = msg.to_lowercase();
    if l.contains("not logged in") || l.contains("/login") || l.contains("invalid api key") || l.contains("authentication") {
        Error::Setup("Claude Code isn't signed in. Open a terminal, run claude and sign in, then try again.".into())
    } else if l.contains("model") && (l.contains("not found") || l.contains("invalid") || l.contains("not available")) {
        Error::Setup(format!("Claude Code can't use that model: {}", msg.trim()))
    } else {
        Error::Item(format!("Claude Code: {}", msg.trim()))
    }
}

fn first_line(s: &str) -> Option<String> {
    s.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(300).collect())
}

fn codex(model: &str, effort: &str, input: &Input) -> Result<Suggestion, Error> {
    let exe = find_cli(Provider::Codex).ok_or_else(|| Error::Setup("Codex isn't installed. Get it at developers.openai.com/codex.".into()))?;
    // Codex takes pictures and the schema as files; each call gets its own folder.
    let dir = scratch_dir().join(format!("codex-{}-{}", std::process::id(), now_ms()));
    std::fs::create_dir_all(&dir).map_err(|e| Error::Item(e.to_string()))?;
    let _cleanup = RemoveOnDrop(dir.clone());
    let schema = dir.join("schema.json");
    let answer = dir.join("answer.json");
    std::fs::write(&schema, SCHEMA).map_err(|e| Error::Item(e.to_string()))?;
    let mut c = Command::new(&exe);
    c.current_dir(&dir).arg("exec");
    for (i, img) in input.images.iter().enumerate() {
        let p = dir.join(format!("picture-{i}.jpg"));
        std::fs::write(&p, img).map_err(|e| Error::Item(e.to_string()))?;
        c.arg("--image").arg(p);
    }
    c.arg("--output-schema").arg(&schema).arg("-o").arg(&answer);
    c.args(["--skip-git-repo-check", "--sandbox", "read-only", "--ephemeral", "--ignore-rules", "--no-read-memories", "--no-subagents", "--web-search", "disabled", "--color", "never"]);
    // Leave the user's config.toml out (the sign-in still comes from Codex's folder): its MCP
    // servers and plugins would start for every item, its notify hook would go off after each
    // one, and its model may be one the plan can't use. Kept names the model itself.
    if codex_exec_takes(&exe, "--ignore-user-config") {
        c.arg("--ignore-user-config");
    }
    if !model.is_empty() {
        c.args(["-m", model]);
    }
    if !effort.is_empty() {
        if codex_exec_takes(&exe, "--effort") {
            c.args(["--effort", effort]);
        } else {
            c.arg("-c").arg(format!("model_reasoning_effort={effort}"));
        }
    }
    let prompt = format!("{INSTRUCTIONS}\n\nAnswer from the attached pictures and these facts alone; don't run any commands.\n\n{}", input.context);
    let (ok, out, err) = run(c, prompt.as_bytes(), Duration::from_secs(240)).map_err(|e| Error::Item(format!("Codex: {e}")))?;
    let text = std::fs::read_to_string(&answer).unwrap_or_default();
    if !ok || text.trim().is_empty() {
        let msg = err.lines().chain(out.lines()).map(str::trim).rfind(|l| l.to_lowercase().contains("error")).map(str::to_string).or_else(|| first_line(&err)).unwrap_or_else(|| "no answer".into());
        return Err(if codex_signed_out(&format!("{err}\n{out}")) {
            Error::Setup(CODEX_SIGNED_OUT.into())
        } else {
            Error::Item(format!("Codex: {}", msg.trim_start_matches("ERROR:").trim_start_matches("Error:").trim()))
        });
    }
    parse_json(&text).ok_or_else(|| Error::Item("Codex answered oddly".into()))
}

const CODEX_SIGNED_OUT: &str = "Codex is signed out, so it can't describe anything until you sign in again.";

/// Whether what Codex said means its ChatGPT sign-in no longer works: never signed in, or
/// signed out on OpenAI's side (a revoked or expired refresh token), which every call after
/// would hit too.
fn codex_signed_out(said: &str) -> bool {
    let l = said.to_lowercase();
    ["not logged in", "codex login", "sign in again", "log out and sign in", "refresh token", "token_revoked", "token_expired", "401 unauthorized"].iter().any(|w| l.contains(w))
}

/// Codex's app server, started for one conversation: Kept's way to ask it about the account
/// and to sign in, as OpenAI's own apps do.
struct AppServer {
    child: std::process::Child,
    stdin: Option<std::process::ChildStdin>,
    rx: Receiver<serde_json::Value>,
}

impl AppServer {
    fn start(exe: &Path) -> Result<AppServer, String> {
        let mut c = Command::new(exe);
        c.current_dir(scratch_dir()).arg("app-server");
        hide(&mut c);
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().map_err(|e| e.to_string())?;
        let stdin = child.stdin.take();
        let out = child.stdout.take();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let Some(out) = out else { return };
            for line in std::io::BufRead::lines(std::io::BufReader::new(out)).map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line)
                    && tx.send(v).is_err()
                {
                    break;
                }
            }
        });
        let mut s = AppServer { child, stdin, rx };
        s.send(&serde_json::json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "kept", "title": "Kept", "version": env!("CARGO_PKG_VERSION")}}}));
        s.answer(1, Duration::from_secs(20))?;
        s.send(&serde_json::json!({"method": "initialized"}));
        Ok(s)
    }

    fn send(&mut self, v: &serde_json::Value) {
        if let Some(w) = self.stdin.as_mut() {
            let _ = writeln!(w, "{v}");
            let _ = w.flush();
        }
    }

    /// The next message `want` picks out, within `limit`.
    fn next(&self, want: impl Fn(&serde_json::Value) -> bool, limit: Duration) -> Result<serde_json::Value, String> {
        let deadline = Instant::now() + limit;
        loop {
            match self.rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(v) if want(&v) => return Ok(v),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Err(format!("no answer in {} s", limit.as_secs())),
                Err(RecvTimeoutError::Disconnected) => return Err("it stopped without answering".into()),
            }
        }
    }

    /// The reply to request `id`: its result, or the error's message.
    fn answer(&self, id: u64, limit: Duration) -> Result<serde_json::Value, String> {
        let v = self.next(|v| v["id"] == id && v.get("method").is_none(), limit)?;
        match v.get("error") {
            Some(e) if !e.is_null() => Err(e["message"].as_str().unwrap_or("it said no").to_string()),
            _ => Ok(v["result"].clone()),
        }
    }
}

impl Drop for AppServer {
    fn drop(&mut self) {
        // Closing its input ends it once it has written what it was writing (a refreshed
        // sign-in, say); stopping it mid-write could lose the newest token. Kill it only if it
        // hangs on.
        self.stdin = None;
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Codex's sign-in, as its app server sees it: (ready, what to say in Settings).
fn codex_account(exe: &Path) -> Result<(bool, String), String> {
    let mut app = AppServer::start(exe)?;
    app.send(&serde_json::json!({"id": 2, "method": "account/read", "params": {}}));
    match app.answer(2, Duration::from_secs(30)) {
        Ok(r) => Ok(match r["account"]["type"].as_str() {
            Some("chatgpt") => {
                let plan = r["account"]["planType"].as_str().filter(|p| !p.is_empty() && *p != "unknown").map(|p| {
                    let mut c = p.chars();
                    c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default()
                });
                (true, plan.map(|p| format!("Signed in · {p}")).unwrap_or_else(|| "Signed in".into()))
            }
            Some("apiKey") => (true, "Signed in with an API key".into()),
            Some(_) => (true, "Signed in".into()),
            None if r["requiresOpenaiAuth"] == false => (true, "Ready".into()),
            None => (false, "Not signed in".into()),
        }),
        Err(e) if codex_signed_out(&e) => Ok((false, "Signed out".into())),
        Err(e) => Err(e),
    }
}

/// A step in signing in to Codex from Kept.
pub enum LoginStep {
    /// Open this page; Codex hears back from the browser on its own.
    Browser(String),
    /// Open this page and type the code.
    Code { url: String, code: String },
    /// Signed in, or why not.
    Done(Result<(), String>),
}

/// The sign-in under way, so Cancel can end it.
static LOGIN: Mutex<Option<(u64, Sender<()>)>> = Mutex::new(None);

/// Sign in to Codex with ChatGPT through its app server, the way OpenAI's apps do it: in the
/// browser, or with a code typed on OpenAI's page (for when the browser way keeps failing).
/// Runs until it's done or cancelled; `tell` hears each step with this sign-in's number,
/// which it returns.
pub fn codex_login(with_code: bool, tell: impl Fn(u64, LoginStep) + Send + 'static) -> u64 {
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let me = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some((_, old)) = LOGIN.lock().unwrap_or_else(|e| e.into_inner()).replace((me, stop_tx)) {
        let _ = old.send(());
    }
    std::thread::spawn(move || {
        let r = (|| {
            let exe = find_cli(Provider::Codex).ok_or("Codex isn't installed")?;
            let mut app = AppServer::start(&exe)?;
            app.send(&serde_json::json!({"id": 2, "method": "account/login/start", "params": {"type": if with_code { "chatgptDeviceCode" } else { "chatgpt" }}}));
            let r = app.answer(2, Duration::from_secs(30))?;
            let login_id = r["loginId"].as_str().unwrap_or_default().to_string();
            match (r["authUrl"].as_str(), r["verificationUrl"].as_str(), r["userCode"].as_str()) {
                (Some(url), _, _) => tell(me, LoginStep::Browser(url.to_string())),
                (_, Some(url), Some(code)) => tell(me, LoginStep::Code { url: url.to_string(), code: code.to_string() }),
                _ => return Err("Codex didn't start signing in".to_string()),
            }
            // OpenAI's page waits up to about 15 minutes; so does Kept.
            let deadline = Instant::now() + Duration::from_secs(15 * 60);
            loop {
                if stop_rx.try_recv().is_ok() {
                    app.send(&serde_json::json!({"id": 3, "method": "account/login/cancel", "params": {"loginId": login_id}}));
                    let _ = app.answer(3, Duration::from_secs(5));
                    return Err(String::new());
                }
                if Instant::now() > deadline {
                    return Err("Signing in took too long. Try again.".into());
                }
                match app.next(|v| v["method"] == "account/login/completed", Duration::from_millis(250)) {
                    Ok(v) if v["params"]["success"] == true => return Ok(()),
                    Ok(v) => return Err(v["params"]["error"].as_str().unwrap_or("Signing in didn't finish").to_string()),
                    Err(e) if e.starts_with("no answer") => {}
                    Err(e) => return Err(e),
                }
            }
        })();
        let mut cur = LOGIN.lock().unwrap_or_else(|e| e.into_inner());
        if cur.as_ref().is_some_and(|(id, _)| *id == me) {
            *cur = None;
        }
        drop(cur);
        tell(me, LoginStep::Done(r));
    });
    me
}

/// Stop the sign-in under way, if any.
pub fn codex_login_cancel() {
    if let Some((_, stop)) = LOGIN.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = stop.send(());
    }
}

struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The JSON object in a reply, also when it's wrapped in a code fence or a sentence.
fn parse_json(text: &str) -> Option<Suggestion> {
    let t = text.trim();
    if let Ok(s) = serde_json::from_str::<Suggestion>(t) {
        return Some(s);
    }
    let (a, b) = (t.find('{')?, t.rfind('}')?);
    serde_json::from_str::<Suggestion>(t.get(a..=b)?).ok()
}

fn runtime() -> Result<tokio::runtime::Runtime, Error> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| Error::Item(e.to_string()))
}

fn anthropic_client(key: &str) -> Result<anthropic::Client, Error> {
    anthropic::Client::builder().api_key(key).timeout(Duration::from_secs(120)).build().map_err(|e| Error::Setup(format!("Anthropic: {e}")))
}

fn anthropic_api(model: &str, effort: &str, input: &Input) -> Result<Suggestion, Error> {
    use anthropic::types::beta::messages::{
        BetaBase64ImageSourceMediaType, BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam, BetaImageBlockParam, BetaMessageParam, BetaOutputConfig, BetaStopReason, MessageCreateParams,
    };
    let key = saved_key(Provider::Anthropic).ok_or_else(|| Error::Setup("Add your Anthropic API key in Settings › AI.".into()))?;
    let mut content: Vec<BetaContentBlockParam> = input.images.iter().map(|img| BetaImageBlockParam::from_bytes(img, BetaBase64ImageSourceMediaType::Jpeg).into()).collect();
    content.push(BetaContentBlockParam::text(input.context.clone()));
    let mut params = MessageCreateParams::new(model.to_string(), [BetaMessageParam::user(content)], 4096)
        .system(INSTRUCTIONS)
        // If a safety classifier declines, the API retries on a fallback model by itself.
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    // Labelling is a light task: low effort (the default) keeps it quick.
    let level = match effort {
        "low" => Some(BetaEffortLevel::Low),
        "medium" => Some(BetaEffortLevel::Medium),
        "high" => Some(BetaEffortLevel::High),
        "xhigh" => Some(BetaEffortLevel::XHigh),
        "max" => Some(BetaEffortLevel::Max),
        _ => None,
    };
    if let Some(l) = level {
        params = params.output_config(BetaOutputConfig::new().effort(l));
    }
    let rt = runtime()?;
    rt.block_on(async {
        let client = anthropic_client(&key)?;
        let reply = client.beta().messages().parse::<Suggestion>(params).await.map_err(anthropic_error)?;
        if reply.message.stop_reason == Some(BetaStopReason::Refusal) {
            return Err(Error::Item("Claude declined to describe this one".into()));
        }
        reply.parsed_output.map_err(|e| Error::Item(format!("Claude answered oddly: {e}")))
    })
}

fn anthropic_error(e: anthropic::CallError) -> Error {
    use anthropic::{ApiErrorKind, CallError};
    match e {
        CallError::Api(e) if e.kind() == ApiErrorKind::Authentication || e.kind() == ApiErrorKind::PermissionDenied => Error::Setup("Anthropic didn't accept the API key.".into()),
        CallError::Api(e) if e.kind() == ApiErrorKind::NotFound || e.kind() == ApiErrorKind::BadRequest && e.to_string().contains("model") => Error::Setup(format!("Anthropic doesn't know that model: {e}")),
        CallError::Api(e) if e.kind() == ApiErrorKind::RateLimit => Error::Setup(format!("Anthropic says to slow down: {e}")),
        e => Error::Item(format!("Anthropic: {e}")),
    }
}

fn agent(read: Duration) -> ureq::Agent {
    crate::net::agent_with(read)
}

fn openai_compatible(p: Provider, local: &str, model: &str, input: &Input) -> Result<Suggestion, Error> {
    let base = p.base_url(local);
    let key = if p.uses_key() { Some(saved_key(p).ok_or_else(|| Error::Setup(format!("Add your {} key in Settings › AI.", p.name())))?) } else { None };
    let model = if model.is_empty() {
        // A local server: the first model it has.
        match list_openai_models(p, local) {
            Ok(m) => m.into_iter().next().ok_or_else(|| Error::Setup(format!("The server at {base} has no models yet. Pull a vision model first (ollama pull qwen2.5vl).")))?,
            Err(_) => return Err(Error::Setup(format!("Nothing answered at {base}. Is Ollama or LM Studio running?"))),
        }
    } else {
        model.to_string()
    };
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut content = vec![serde_json::json!({"type": "text", "text": input.context})];
    for img in &input.images {
        content.push(serde_json::json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{}", b64.encode(img))}}));
    }
    let mut body = serde_json::json!({
        "model": model,
        "messages": [{"role": "system", "content": INSTRUCTIONS}, {"role": "user", "content": content}],
        "response_format": {"type": "json_schema", "json_schema": {"name": "labels", "strict": true, "schema": serde_json::from_str::<serde_json::Value>(SCHEMA).unwrap_or_default()}},
    });
    let agent = agent(Duration::from_secs(if p == Provider::Local { 300 } else { 120 }));
    let post = |body: &serde_json::Value| {
        let mut r = agent.post(&format!("{base}/chat/completions")).set("Content-Type", "application/json");
        if let Some(k) = &key {
            r = r.set("Authorization", &format!("Bearer {k}"));
        }
        r.send_json(body)
    };
    let mut res = post(&body);
    // Some local servers don't do JSON schemas: ask again, relying on the instructions.
    if let Err(ureq::Error::Status(400, _)) = &res {
        body.as_object_mut().map(|o| o.remove("response_format"));
        if let Some(msgs) = body["messages"].as_array_mut() {
            msgs[0]["content"] = serde_json::Value::String(format!("{INSTRUCTIONS}\n\nReply with only a JSON object with the keys title, description and tags."));
        }
        res = post(&body);
    }
    let v: serde_json::Value = match res {
        Ok(r) => r.into_json().map_err(|e| Error::Item(format!("{}: {e}", p.name())))?,
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v["error"]["message"].as_str().or(v["error"].as_str()).map(str::to_string)).unwrap_or(text);
            let msg: String = msg.chars().take(300).collect();
            return Err(match code {
                401 | 403 => Error::Setup(format!("{} didn't accept the key: {msg}", p.name())),
                404 => Error::Setup(format!("{} doesn't know that model: {msg}", p.name())),
                429 => Error::Setup(format!("{} says to slow down: {msg}", p.name())),
                _ => Error::Item(format!("{}: {msg}", p.name())),
            });
        }
        Err(e) => {
            return Err(if p == Provider::Local {
                Error::Setup(format!("Nothing answered at {base}. Is Ollama or LM Studio running?"))
            } else {
                Error::Item(format!("{}: {e}", p.name()))
            });
        }
    };
    let text = v["choices"][0]["message"]["content"].as_str().unwrap_or_default();
    parse_json(text).ok_or_else(|| Error::Item(format!("{} answered oddly", p.name())))
}

/// A model a provider offers, as Settings lists it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelInfo {
    /// What Kept passes on; empty means whatever the provider picks by itself.
    pub id: String,
    pub name: String,
    /// A line on what it's for ("Haiku 5.5 · Fastest for quick answers").
    pub detail: String,
    /// The effort levels it takes, lowest first; empty when there's no choice.
    pub efforts: Vec<String>,
    /// The one the provider uses when none is named.
    pub default: bool,
}

/// The lists fetched so far, so a run can find the provider's default without asking again.
static MODELS: Mutex<Vec<(Provider, Vec<ModelInfo>)>> = Mutex::new(Vec::new());

/// The models a provider offers, for the picker in Settings: from the provider itself (the
/// CLIs report what the signed-in plan can use; the APIs and local servers list theirs).
pub fn list_models(p: Provider, local: &str) -> Result<Vec<ModelInfo>, String> {
    let list = match p {
        Provider::ClaudeCode => claude_code_models(),
        Provider::Codex => codex_models(),
        Provider::Anthropic => anthropic_models(),
        _ => list_openai_models(p, local).map(|ids| ids.into_iter().map(|id| ModelInfo { name: id.clone(), id, ..Default::default() }).collect()),
    }?;
    let mut m = MODELS.lock().unwrap_or_else(|e| e.into_inner());
    m.retain(|(q, _)| *q != p);
    m.push((p, list.clone()));
    Ok(list)
}

/// The model a provider uses when none is named, from its list (fetched if need be).
fn default_model_of(p: Provider) -> Option<String> {
    let known = MODELS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(q, _)| *q == p).map(|(_, l)| l.clone());
    let list = match known {
        Some(l) => l,
        None => list_models(p, "").ok()?,
    };
    list.iter().find(|m| m.default).or(list.first()).map(|m| m.id.clone())
}

/// Start a CLI that talks in JSON lines, send it `lines`, and return the first message `want`
/// picks out, then stop it.
fn converse(mut c: Command, lines: &[serde_json::Value], want: impl Fn(&serde_json::Value) -> bool, limit: Duration) -> Result<serde_json::Value, String> {
    hide(&mut c);
    c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take();
    if let Some(w) = stdin.as_mut() {
        for l in lines {
            let _ = writeln!(w, "{l}");
        }
        let _ = w.flush();
    }
    let out = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Some(out) = out else { return };
        for line in std::io::BufRead::lines(std::io::BufReader::new(out)).map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line)
                && tx.send(v).is_err()
            {
                break;
            }
        }
    });
    let deadline = Instant::now() + limit;
    let found = loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(v) if want(&v) => break Ok(v),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => break Err(format!("no answer in {} s", limit.as_secs())),
            Err(RecvTimeoutError::Disconnected) => break Err("it stopped without answering".into()),
        }
    };
    // Closing its input ends it (even behind an npm .cmd launcher) once it has saved what it
    // was saving, such as a refreshed sign-in; kill only if it hangs on.
    drop(stdin);
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until && !matches!(child.try_wait(), Ok(Some(_))) {
        std::thread::sleep(Duration::from_millis(30));
    }
    let _ = child.kill();
    let _ = child.wait();
    found
}

/// "Opus 5.6 · For complex work · $4/$20 per Mtok" without the price: plans don't pay per token.
fn without_price(s: &str) -> String {
    s.split(['\u{b7}', '\u{2014}']).map(str::trim).filter(|p| !p.is_empty() && !p.contains('$')).collect::<Vec<_>>().join(" \u{b7} ")
}

fn strings(v: &serde_json::Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// Claude Code's own list (what the Agent SDK shows), from its start-up handshake.
fn claude_code_models() -> Result<Vec<ModelInfo>, String> {
    let exe = find_cli(Provider::ClaudeCode).ok_or("Claude Code isn't installed")?;
    let mut c = Command::new(&exe);
    c.current_dir(scratch_dir()).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--strict-mcp-config", "--no-session-persistence"]);
    let hello = serde_json::json!({"type": "control_request", "request_id": "kept-models", "request": {"subtype": "initialize"}});
    let v = converse(c, &[hello], |v| v["type"] == "control_response", Duration::from_secs(30)).map_err(|e| format!("Claude Code: {e}"))?;
    let models = v["response"]["response"]["models"].as_array().cloned().unwrap_or_default();
    let list: Vec<ModelInfo> = models
        .iter()
        .filter_map(|m| {
            let value = m["value"].as_str()?;
            let default = value == "default";
            Some(ModelInfo {
                id: if default { String::new() } else { value.to_string() },
                name: if default { "Default".into() } else { m["displayName"].as_str().unwrap_or(value).to_string() },
                detail: without_price(m["description"].as_str().unwrap_or_default()),
                efforts: if m["supportsEffort"] == true { strings(&m["supportedEffortLevels"]) } else { Vec::new() },
                default,
            })
        })
        .collect();
    if list.is_empty() {
        return Err("Claude Code didn't list its models".into());
    }
    Ok(list)
}

/// Codex's own list: what the signed-in ChatGPT plan can use, from its app server, else from
/// the list Codex keeps on disk.
fn codex_models() -> Result<Vec<ModelInfo>, String> {
    let exe = find_cli(Provider::Codex).ok_or("Codex isn't installed")?;
    let from_server = AppServer::start(&exe).and_then(|mut app| {
        app.send(&serde_json::json!({"id": 2, "method": "model/list", "params": {"limit": 100}}));
        let v = app.answer(2, Duration::from_secs(30))?;
        let data = v["data"].as_array().cloned().ok_or("no list")?;
        Ok(data
            .iter()
            .filter(|m| m["hidden"] != true && m["inputModalities"].as_array().is_none_or(|a| a.iter().any(|x| x == "image")))
            .filter_map(|m| {
                let id = m["model"].as_str().or(m["id"].as_str())?.to_string();
                Some(ModelInfo {
                    name: m["displayName"].as_str().unwrap_or(&id).to_string(),
                    detail: m["description"].as_str().unwrap_or_default().to_string(),
                    efforts: m["supportedReasoningEfforts"].as_array().map(|a| a.iter().filter_map(|e| e["reasoningEffort"].as_str().map(str::to_string)).collect()).unwrap_or_default(),
                    default: m["isDefault"] == true,
                    id,
                })
            })
            .collect::<Vec<_>>())
    });
    match from_server {
        Ok(l) if !l.is_empty() => Ok(l),
        other => codex_cached_models().ok_or_else(|| match other {
            Err(e) => format!("Codex: {e}"),
            Ok(_) => "Codex didn't list any models".into(),
        }),
    }
}

fn codex_cached_models() -> Option<Vec<ModelInfo>> {
    let home = std::env::var_os("CODEX_HOME").map(PathBuf::from).or_else(|| Some(crate::os::home().join(".codex")))?;
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(home.join("models_cache.json")).ok()?).ok()?;
    let mut models: Vec<&serde_json::Value> = v["models"].as_array()?.iter().filter(|m| m["visibility"] == "list").collect();
    models.sort_by_key(|m| m["priority"].as_i64().unwrap_or(i64::MAX));
    let list: Vec<ModelInfo> = models
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let id = m["slug"].as_str()?.to_string();
            Some(ModelInfo {
                name: m["display_name"].as_str().unwrap_or(&id).to_string(),
                detail: m["description"].as_str().unwrap_or_default().to_string(),
                efforts: m["supported_reasoning_levels"].as_array().map(|a| a.iter().filter_map(|e| e["effort"].as_str().map(str::to_string)).collect()).unwrap_or_default(),
                default: i == 0,
                id,
            })
        })
        .collect();
    (!list.is_empty()).then_some(list)
}

/// Whether this Codex's `exec` takes `flag` (newer ones take --effort and
/// --ignore-user-config; older ones read effort from -c).
fn codex_exec_takes(exe: &Path, flag: &str) -> bool {
    static HELP: OnceLock<String> = OnceLock::new();
    HELP.get_or_init(|| {
        let mut c = Command::new(exe);
        c.args(["exec", "--help"]).current_dir(scratch_dir());
        run(c, b"", Duration::from_secs(20)).map(|(_, out, _)| out).unwrap_or_default()
    })
    .split(|ch: char| ch.is_whitespace() || ch == ',')
    .any(|w| w == flag)
}

/// The Claude models the key can use that read pictures, newest first, with their effort levels.
fn anthropic_models() -> Result<Vec<ModelInfo>, String> {
    use anthropic::types::models::{ModelInfoLifecycle, ModelListParams};
    let key = saved_key(Provider::Anthropic).ok_or("Add your API key first")?;
    let rt = runtime().map_err(|e| e.to_string())?;
    rt.block_on(async {
        let client = anthropic_client(&key).map_err(|e| e.to_string())?;
        let page = client.models().list(ModelListParams::new().limit(1000)).await.map_err(|e| anthropic_error(e).to_string())?;
        Ok(page
            .data
            .into_iter()
            .filter(|m| !matches!(m.lifecycle, ModelInfoLifecycle::Retired))
            .filter(|m| m.capabilities.as_ref().is_none_or(|c| c.image_input.supported))
            .map(|m| {
                let efforts = m
                    .capabilities
                    .as_ref()
                    .filter(|c| c.effort.supported)
                    .map(|c| {
                        let e = &c.effort;
                        [("low", e.low.supported), ("medium", e.medium.supported), ("high", e.high.supported), ("xhigh", e.xhigh.as_ref().is_some_and(|x| x.supported)), ("max", e.max.supported)]
                            .into_iter()
                            .filter(|(_, ok)| *ok)
                            .map(|(n, _)| n.to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                ModelInfo { default: m.id == Provider::Anthropic.default_model(), detail: m.id.clone(), name: m.display_name, id: m.id, efforts }
            })
            .collect())
    })
}

fn list_openai_models(p: Provider, local: &str) -> Result<Vec<String>, String> {
    let base = p.base_url(local);
    let mut r = agent(Duration::from_secs(15)).get(&format!("{base}/models"));
    if p.uses_key() {
        let key = saved_key(p).ok_or("Add your API key first")?;
        r = r.set("Authorization", &format!("Bearer {key}"));
    }
    let v: serde_json::Value = r.call().map_err(|e| match e {
        ureq::Error::Status(401 | 403, _) => "The key wasn't accepted".to_string(),
        ureq::Error::Status(c, _) => format!("HTTP {c}"),
        _ if p == Provider::Local => format!("Nothing answered at {base}"),
        e => e.to_string(),
    })?
    .into_json()
    .map_err(|e| e.to_string())?;
    // Leave out what can't look at a picture and write text.
    const NOT_CHAT: [&str; 16] = ["embed", "tts", "whisper", "dall-e", "moderation", "audio", "realtime", "transcribe", "image", "search", "davinci", "babbage", "sora", "imagen", "veo", "aqa"];
    let mut ids: Vec<String> = v["data"]
        .as_array()
        .map(|a| a.iter().filter_map(|m| m["id"].as_str()).map(|id| id.trim_start_matches("models/").to_string()).collect())
        .unwrap_or_default();
    if p != Provider::Local {
        ids.retain(|id| !NOT_CHAT.iter().any(|w| id.contains(w)));
    }
    // A local server lists its models in its own order (Ollama: newest first); keep it.
    if p != Provider::Local {
        ids.sort();
    }
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(id.clone()));
    Ok(ids)
}

/// Whether a provider is ready, in a few words for Settings: (ready, what to say).
pub fn status(p: Provider, local: &str) -> (bool, String) {
    match p {
        Provider::ClaudeCode => {
            let Some(exe) = find_cli(p) else { return (false, "Not installed".into()) };
            let mut c = Command::new(exe);
            c.args(["auth", "status"]).current_dir(scratch_dir());
            match run(c, b"", Duration::from_secs(20)) {
                Ok((_, out, _)) => match serde_json::from_str::<serde_json::Value>(out.trim()) {
                    Ok(v) if v["loggedIn"] == true => (true, "Signed in".into()),
                    Ok(_) => (false, "Not signed in".into()),
                    Err(_) => (true, "Installed".into()),
                },
                Err(e) => (false, e),
            }
        }
        Provider::Codex => {
            let Some(exe) = find_cli(p) else { return (false, "Not installed".into()) };
            // `codex login status` only reads the file, so it says signed in after OpenAI has
            // ended the sign-in; the app server asks OpenAI.
            if let Ok(r) = codex_account(&exe) {
                return r;
            }
            let mut c = Command::new(exe);
            c.args(["login", "status"]).current_dir(scratch_dir());
            match run(c, b"", Duration::from_secs(20)) {
                Ok((ok, out, err)) => {
                    let all = format!("{out}\n{err}");
                    if ok && !all.to_lowercase().contains("not logged in") {
                        (true, "Signed in".into())
                    } else {
                        (false, "Not signed in".into())
                    }
                }
                Err(e) => (false, e),
            }
        }
        Provider::Anthropic | Provider::OpenAi | Provider::Gemini => match saved_key(p) {
            Some(_) => (true, "Key saved".into()),
            None => (false, "Needs a key".into()),
        },
        Provider::Local => match list_openai_models(p, local) {
            Ok(m) if m.is_empty() => (false, "No models yet".into()),
            Ok(m) => (true, format!("Running · {} model{}", m.len(), if m.len() == 1 { "" } else { "s" })),
            Err(_) => (false, "Not running".into()),
        },
    }
}

// What to show the model ---------------------------------------------------------------------

/// The longest side of a picture sent to a model; bigger costs more and reads no better.
const MAX_SIDE: u32 = 1280;

fn jpeg(img: &image::DynamicImage) -> Option<Vec<u8>> {
    let img = if img.width().max(img.height()) > MAX_SIDE { img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle) } else { img.clone() };
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&img.to_rgb8()).ok()?;
    Some(out)
}

/// Twelve evenly spaced frames of a video's filmstrip, laid out as a grid of four across, so
/// each frame stays big enough to read.
fn strip_grid(path: &Path) -> Option<Vec<u8>> {
    let strip = image::open(path).ok()?.to_rgb8();
    let (sc, sr) = crate::model::strip_grid(&path.to_string_lossy());
    let fw = strip.width() / sc;
    let fh = strip.height() / sr;
    if fw == 0 || fh == 0 {
        return None;
    }
    let total = sc * sr;
    let n = crate::model::STRIP_FRAMES.min(total);
    let cols = 4;
    let rows = n.div_ceil(cols);
    let mut grid = image::RgbImage::new(fw * cols, fh * rows);
    for i in 0..n {
        let k = (i * total + total / 2) / n; // evenly spread through the sheet
        let frame = image::imageops::crop_imm(&strip, (k % sc) * fw, (k / sc) * fh, fw, fh).to_image();
        image::imageops::replace(&mut grid, &frame, ((i % cols) * fw) as i64, ((i / cols) * fh) as i64);
    }
    jpeg(&image::DynamicImage::ImageRgb8(grid))
}

/// What's known about an item, and the files to show, gathered under the library lock.
struct Gathered {
    pictures: Vec<PathBuf>,
    strip: Option<PathBuf>,
    context: String,
}

fn gather(lib: &Library, it: &Item, vocabulary: &[String]) -> Gathered {
    let mut pictures = Vec::new();
    let natively = |ext: &str| crate::library::draws_natively(ext) && ext != "svg";
    match it.kind {
        Kind::Image if natively(&it.ext) => pictures.extend(lib.file_path(it)),
        _ => {}
    }
    pictures.extend(it.preview.as_deref().map(|p| lib.abs(p)));
    pictures.extend(lib.thumb_path(it));
    let strip = it.strip.as_deref().filter(|s| s.ends_with(".jpg")).map(|s| lib.abs(s));
    let mut c = String::new();
    let kind = match it.kind {
        Kind::Image => "picture",
        Kind::Video => "video",
        Kind::Link => "web page (the picture is its preview)",
        Kind::Note => "text note",
        Kind::File => "document",
        Kind::Audio => "sound",
    };
    c.push_str(&format!("Kind: {kind}"));
    if !it.ext.is_empty() {
        c.push_str(&format!(" ({})", it.ext));
    }
    if it.width > 0 && it.height > 0 {
        c.push_str(&format!(", {}×{}", it.width, it.height));
    }
    if it.duration > 0.0 {
        c.push_str(&format!(", {:.0} s long", it.duration));
    }
    c.push('\n');
    if !it.name.trim().is_empty() {
        c.push_str(&format!("Current name: {}\n", it.name.trim()));
    }
    if !it.url.is_empty() {
        c.push_str(&format!("Saved from: {}\n", it.url));
    }
    if !it.description.trim().is_empty() {
        c.push_str(&format!("Description so far: {}\n", it.description.trim()));
    }
    if !it.note.trim().is_empty() {
        c.push_str(&format!("The owner's note: {}\n", clip(&it.note, 600)));
    }
    if !it.content.trim().is_empty() {
        c.push_str(&format!("Text of the note:\n{}\n", clip(&it.content, 3000)));
    }
    if let Some(t) = it.ocr.as_deref().filter(|t| !t.trim().is_empty()) {
        c.push_str(&format!("Text read from the picture:\n{}\n", clip(t, 1500)));
    }
    if !it.tags.is_empty() {
        c.push_str(&format!("Its tags so far: {}\n", it.tags.join(", ")));
    }
    if !vocabulary.is_empty() {
        c.push_str(&format!("Tags already in the library: {}\n", vocabulary.join(", ")));
    }
    Gathered { pictures, strip, context: c }
}

fn clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

fn build_input(g: Gathered) -> Input {
    let mut images = Vec::new();
    // The first picture that opens: the original, else the preview, else the thumbnail.
    if let Some(j) = g.pictures.iter().find_map(|p| image::open(p).ok()).and_then(|img| jpeg(&img)) {
        images.push(j);
    }
    if let Some(j) = g.strip.as_deref().and_then(strip_grid) {
        images.push(j);
    }
    Input { images, context: g.context }
}

/// The library's most used tags, for the model to reuse.
fn vocabulary(lib: &Library) -> Vec<String> {
    lib.tag_counts().into_iter().take(150).map(|(t, _)| t).collect()
}

/// The input for one item, or `None` if there's nothing to look at or read.
pub fn input_for(store: &Store, id: &str) -> Option<Input> {
    let g = {
        let lib = store.lock();
        let it = lib.get(id)?;
        gather(&lib, it, &vocabulary(&lib))
    };
    let input = build_input(g);
    (!input.images.is_empty() || input.context.contains("Text of the note")).then_some(input)
}

// Applying what came back --------------------------------------------------------------------

/// Whether a name says nothing about the item: a camera or screenshot file name, a bare
/// number, or a page title it shares with other items.
pub fn generic_name(name: &str) -> bool {
    let n = name.trim();
    let stem = match n.rsplit_once('.') {
        Some((s, ext)) if (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) => s,
        _ => n,
    };
    let l = stem.trim().to_lowercase();
    if l.is_empty() {
        return true;
    }
    // A site's own page title: "Home / X", "… - YouTube", "… | Pinterest".
    const SITES: [&str; 9] = [" / x", " on x", " - youtube", " | pinterest", " • instagram", " on instagram", " | behance", " | dribbble", " | linkedin"];
    if l == "x" || SITES.iter().any(|t| l.ends_with(t) || n.to_lowercase().ends_with(t)) {
        return true;
    }
    const WORDS: [&str; 14] = ["image", "untitled", "video", "screenshot", "picture", "photo", "download", "unknown", "clipboard", "capture", "file", "pasted image", "media", "frame"];
    let bare: String = l.trim_end_matches(|c: char| c.is_ascii_digit() || " ()_-".contains(c)).to_string();
    if WORDS.contains(&bare.as_str()) {
        return true;
    }
    const PREFIXES: [&str; 14] = ["img_", "img-", "img ", "dsc", "pxl_", "mvimg", "screenshot", "screen shot", "capture", "snip", "pasted", "photo_", "vid_", "video_"];
    if PREFIXES.iter().any(|p| l.starts_with(p)) {
        return true;
    }
    // Mostly digits and separators, or one long token of letters and digits (a hash, an id).
    let digits = l.chars().filter(|c| c.is_ascii_digit() || "_-. ".contains(*c)).count();
    if digits * 2 >= l.chars().count() {
        return true;
    }
    !l.contains(' ') && l.len() >= 12 && l.chars().any(|c| c.is_ascii_digit()) && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Put a suggestion on an item: add its tags, fill an empty description, and rename it when
/// its name says nothing (and renaming is on).
pub fn apply(lib: &mut Library, id: &str, s: &Suggestion, by: &str, rename: bool) -> bool {
    let shared_name = lib.get(id).map(|it| {
        let n = it.name.trim();
        !n.is_empty() && lib.data.items.iter().filter(|o| o.is_live() && o.name.trim() == n).count() > 1
    });
    let Some(it) = lib.get_mut(id) else { return false };
    for t in &s.tags {
        if !it.has_tag(t) {
            it.tags.push(t.clone());
        }
    }
    if it.description.trim().is_empty() && !s.description.is_empty() {
        it.description = s.description.clone();
    }
    if rename && !s.title.is_empty() && (generic_name(&it.name) || shared_name == Some(true)) {
        it.name = s.title.clone();
    }
    it.ai_at = now_ms();
    it.ai_by = by.to_string();
    it.modified = now_ms();
    lib.touch();
    true
}

// The queue ----------------------------------------------------------------------------------

struct Task {
    store: Store,
    ids: Vec<String>,
}

static QUEUE: OnceLock<Mutex<Sender<Task>>> = OnceLock::new();
/// The library the worker watches for new items to tag.
static WATCH: Mutex<Option<Store>> = Mutex::new(None);

fn sender() -> Sender<Task> {
    QUEUE
        .get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::Builder::new().name("kept-ai".into()).spawn(move || worker(rx)).ok();
            Mutex::new(tx)
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Watch this library for new items to tag (when automatic tagging is on).
pub fn watch(store: &Store) {
    *WATCH.lock().unwrap_or_else(|e| e.into_inner()) = Some(store.clone());
    let _ = sender();
}

/// Describe and tag these items, in the background, with a progress pill in the window.
pub fn enqueue(store: &Store, ids: Vec<String>) {
    if !ids.is_empty() {
        let _ = sender().send(Task { store: store.clone(), ids });
    }
}

/// Set when the user has just signed in again, so automatic tagging picks up at once.
static RESUME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Let automatic tagging try again now, after a setup problem was fixed.
pub fn resume() {
    RESUME.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn worker(rx: Receiver<Task>) {
    // Items that failed this session, so automatic tagging doesn't keep trying them.
    let mut failed: HashSet<String> = HashSet::new();
    // After a setup problem (not signed in, a wrong key, the local server off), automatic
    // tagging waits, rather than trying again every few seconds, until the settings change,
    // a run the user asked for works, or ten minutes pass.
    let mut paused: Option<(AiSettings, Instant)> = None;
    loop {
        match rx.recv_timeout(Duration::from_secs(8)) {
            Ok(task) => {
                let mut ids = task.ids;
                // Requests that arrive while this one runs join it.
                while let Ok(more) = rx.try_recv() {
                    if more.store.generation() == task.store.generation() {
                        ids.extend(more.ids.into_iter().filter(|i| !ids.contains(i)).collect::<Vec<_>>());
                    }
                }
                if run_batch(&task.store, ids, true, &mut failed) {
                    paused = None;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                let s = current();
                if !s.auto || Config::from_settings(&s).is_none() {
                    continue;
                }
                if RESUME.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    paused = None;
                }
                if let Some((when, at)) = &paused {
                    if *when == s && at.elapsed() < Duration::from_secs(600) {
                        continue;
                    }
                    paused = None;
                }
                let Some(store) = WATCH.lock().unwrap_or_else(|e| e.into_inner()).clone() else { continue };
                let ids: Vec<String> = {
                    let lib = store.lock();
                    let mut v: Vec<&Item> = lib
                        .data
                        .items
                        .iter()
                        .filter(|it| it.is_live() && it.ai_at == 0 && it.added >= s.auto_since && !failed.contains(&it.id))
                        // Wait for the thumbnail (and the text in the picture) before looking.
                        .filter(|it| it.kind == Kind::Note || (it.thumb.is_some() && (it.kind != Kind::Image || it.ocr.is_some() || now_ms() - it.added > 60_000)))
                        .collect();
                    v.sort_by_key(|it| std::cmp::Reverse(it.added));
                    v.into_iter().take(50).map(|it| it.id.clone()).collect()
                };
                if !ids.is_empty() && !run_batch(&store, ids, false, &mut failed) {
                    paused = Some((s, Instant::now()));
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Describe and tag these items now, on this thread (for checks); the error, if any.
pub fn describe_now(store: &Store, ids: Vec<String>) -> Option<String> {
    let mut failed = HashSet::new();
    run_batch(store, ids, true, &mut failed);
    store.jobs().into_iter().rev().find_map(|j| j.error)
}

/// Run one batch; false if it stopped on a setup problem.
fn run_batch(store: &Store, ids: Vec<String>, asked: bool, failed: &mut HashSet<String>) -> bool {
    let settings = current();
    let Some(mut cfg) = Config::from_settings(&settings) else {
        let job = store.job_start("Describe and tag");
        store.job_finish(job, Some("Choose an AI provider in Settings › AI first".into()));
        return false;
    };
    // A local server with no model chosen: settle on its first one now, so every item in the
    // batch uses the same model and the note says which.
    if cfg.provider == Provider::Local
        && cfg.model.trim().is_empty()
        && let Some(m) = list_openai_models(cfg.provider, &cfg.local_url).ok().and_then(|m| m.into_iter().next())
    {
        cfg.model = m;
    }
    let by = cfg.label();
    let total = ids.len();
    let what = |i: usize| if total == 1 { format!("Describing with {}", cfg.provider.name()) } else { format!("Tagging {} of {total} with {}", i + 1, cfg.provider.name()) };
    let job = store.job_start(&what(0));
    let generation = store.generation();
    let mut done = 0;
    let mut empty = 0;
    let mut last_error = None;
    let mut setup = false;
    for (i, id) in ids.iter().enumerate() {
        if store.generation() != generation {
            break;
        }
        // Automatic runs stop as soon as the user turns them off.
        if !asked && !current().auto {
            break;
        }
        store.job_update(job, Some(&what(i)), i as f32 / total as f32);
        let Some(input) = input_for(store, id) else {
            failed.insert(id.clone());
            empty += 1;
            continue;
        };
        match suggest(&cfg, &input) {
            Ok(s) => {
                store.edit(|lib| apply(lib, id, &s, &by, cfg.rename));
                done += 1;
            }
            Err(Error::Setup(e)) => {
                last_error = Some(e);
                setup = true;
                break;
            }
            Err(Error::Item(e)) => {
                failed.insert(id.clone());
                last_error = Some(e);
            }
        }
    }
    // Asked about items with nothing to look at or read yet (a file with no preview).
    if last_error.is_none() && done == 0 && empty > 0 && asked {
        last_error = Some(if total == 1 { "There's nothing in it to look at or read yet".into() } else { "None of them has anything to look at or read yet".into() });
    }
    let err = match (&last_error, done) {
        (Some(e), 0) => Some(e.clone()),
        (Some(e), n) if asked => Some(format!("Tagged {n} of {total}; {e}")),
        _ => None,
    };
    match err {
        Some(e) if setup => store.job_fail_ai_setup(job, e),
        e => store.job_finish(job, e),
    }
    !setup
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_say_nothing() {
        for n in ["IMG_2041.JPG", "Screenshot 2026-12-01 101544.png", "image (3).png", "Image", "PXL_20260101_123.jpg", "8f3a9c0d1e2b4f5a.webp", "1700000000000.png", "Untitled-1.psd", "", "photo_2026-05-01.jpg", "History / X", "Lofi beats - YouTube"] {
            assert!(generic_name(n), "{n:?} should be generic");
        }
        for n in ["Banking onboarding", "Swiss poster grid.jpg", "Retro Hardware Advent Calendar", "siddu", "3D CD Case Layout Modes"] {
            assert!(!generic_name(n), "{n:?} should be kept");
        }
    }

    #[test]
    fn codex_signed_out_errors() {
        for said in [
            "ERROR: Your access token could not be refreshed because your refresh token was revoked. Please log out and sign in again.",
            "unexpected status 401 Unauthorized: Encountered invalidated oauth token for user, auth error code: token_revoked",
            "Not logged in. Run codex login.",
        ] {
            assert!(codex_signed_out(said), "{said:?}");
        }
        for said in ["ERROR: stream disconnected before completion", "You've hit your usage limit.", "model not found"] {
            assert!(!codex_signed_out(said), "{said:?}");
        }
    }

    #[test]
    fn reads_json_in_a_fence() {
        let s = parse_json("Here you go:\n```json\n{\"title\":\"A\",\"description\":\"B\",\"tags\":[\"ui\"]}\n```").unwrap();
        assert_eq!(s.title, "A");
        assert_eq!(s.tags, vec!["ui"]);
    }

    #[test]
    fn tidies_tags() {
        let s = tidy(Suggestion { title: "\"Dark dashboard.\"".into(), description: " x ".into(), tags: vec!["Dark-Mode".into(), "#UI".into(), "dark mode".into(), "glass_morphism".into()] });
        assert_eq!(s.title, "Dark dashboard");
        assert_eq!(s.tags, vec!["dark mode", "ui", "glass morphism"]);
    }
}
