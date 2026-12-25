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
            Provider::ClaudeCode => "The Claude Code app on this PC, signed in with your Claude account. No key needed.",
            Provider::Codex => "The Codex CLI on this PC, signed in with your ChatGPT account. No key needed.",
            Provider::Anthropic => "Claude through your own Anthropic API key. Billed to your Anthropic account.",
            Provider::OpenAi => "GPT through your own OpenAI API key. Billed to your OpenAI account.",
            Provider::Gemini => "Gemini through your own Google AI Studio key.",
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
    pub local_url: String,
    pub rename: bool,
}

impl Config {
    pub fn from_settings(s: &AiSettings) -> Option<Config> {
        let provider = Provider::from_id(&s.provider)?;
        Some(Config { provider, model: s.model(provider), local_url: s.local_url.clone(), rename: s.rename })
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
    let model = if cfg.model.trim().is_empty() { cfg.provider.default_model().to_string() } else { cfg.model.trim().to_string() };
    let s = match cfg.provider {
        Provider::ClaudeCode => claude_code(&model, input),
        Provider::Codex => codex(&model, input),
        Provider::Anthropic => anthropic_api(&model, input),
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
    let (name, spots): (&str, Vec<PathBuf>) = match p {
        Provider::ClaudeCode => {
            let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
            ("claude", vec![home.join(".local").join("bin").join("claude.exe")])
        }
        Provider::Codex => {
            let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default();
            ("codex", vec![local.join("Programs").join("OpenAI").join("Codex").join("bin").join("codex.exe")])
        }
        _ => return None,
    };
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
    crate::tools::find(name)
        .or_else(|| spots.into_iter().find(|p| p.is_file()))
        .or_else(|| Some(appdata.join("npm").join(format!("{name}.cmd"))).filter(|p| p.is_file()))
}

fn claude_code(model: &str, input: &Input) -> Result<Suggestion, Error> {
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

fn codex(model: &str, input: &Input) -> Result<Suggestion, Error> {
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
    if !model.is_empty() {
        c.args(["-m", model]);
    }
    let prompt = format!("{INSTRUCTIONS}\n\nAnswer from the attached pictures and these facts alone; don't run any commands.\n\n{}", input.context);
    let (ok, out, err) = run(c, prompt.as_bytes(), Duration::from_secs(240)).map_err(|e| Error::Item(format!("Codex: {e}")))?;
    let text = std::fs::read_to_string(&answer).unwrap_or_default();
    if !ok || text.trim().is_empty() {
        let msg = err.lines().chain(out.lines()).map(str::trim).rfind(|l| l.to_lowercase().contains("error")).map(str::to_string).or_else(|| first_line(&err)).unwrap_or_else(|| "no answer".into());
        let l = msg.to_lowercase();
        return Err(if l.contains("not logged in") || l.contains("codex login") || l.contains("401") {
            Error::Setup("Codex isn't signed in. Open a terminal, run codex login, then try again.".into())
        } else {
            Error::Item(format!("Codex: {}", msg.trim_start_matches("Error:").trim()))
        });
    }
    parse_json(&text).ok_or_else(|| Error::Item("Codex answered oddly".into()))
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

fn anthropic_api(model: &str, input: &Input) -> Result<Suggestion, Error> {
    use anthropic::types::beta::messages::{
        BetaBase64ImageSourceMediaType, BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam, BetaImageBlockParam, BetaMessageParam, BetaOutputConfig, BetaStopReason, MessageCreateParams,
    };
    let key = saved_key(Provider::Anthropic).ok_or_else(|| Error::Setup("Add your Anthropic API key in Settings › AI.".into()))?;
    let mut content: Vec<BetaContentBlockParam> = input.images.iter().map(|img| BetaImageBlockParam::from_bytes(img, BetaBase64ImageSourceMediaType::Jpeg).into()).collect();
    content.push(BetaContentBlockParam::text(input.context.clone()));
    let params = MessageCreateParams::new(model.to_string(), [BetaMessageParam::user(content)], 4096)
        .system(INSTRUCTIONS)
        // Labelling is a light task: low effort keeps it quick.
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Low))
        // If a safety classifier declines, the API retries on a fallback model by itself.
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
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

/// The models a provider offers, for the picker in Settings.
pub fn list_models(p: Provider, local: &str) -> Result<Vec<String>, String> {
    match p {
        Provider::ClaudeCode => Ok(vec!["opus".into(), "sonnet".into(), "haiku".into()]),
        Provider::Codex => Ok(Vec::new()),
        Provider::Anthropic => {
            let key = saved_key(p).ok_or("Add your API key first")?;
            let rt = runtime().map_err(|e| e.to_string())?;
            rt.block_on(async {
                let client = anthropic_client(&key).map_err(|e| e.to_string())?;
                let page = client.models().list(anthropic::types::models::ModelListParams::new().limit(1000)).await.map_err(|e| e.to_string())?;
                Ok(page.data.into_iter().map(|m| m.id).collect())
            })
        }
        _ => list_openai_models(p, local),
    }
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

/// A video's filmstrip (frames side by side) laid out as a grid of four across, so each frame
/// stays big enough to read.
fn strip_grid(path: &Path) -> Option<Vec<u8>> {
    let strip = image::open(path).ok()?.to_rgb8();
    let n = crate::model::STRIP_FRAMES;
    let fw = strip.width() / n;
    let fh = strip.height();
    if fw == 0 || fh == 0 {
        return None;
    }
    let cols = 4;
    let rows = n.div_ceil(cols);
    let mut grid = image::RgbImage::new(fw * cols, fh * rows);
    for i in 0..n {
        let frame = image::imageops::crop_imm(&strip, i * fw, 0, fw, fh).to_image();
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
    let strip = it.strip.as_deref().filter(|s| !s.is_empty()).map(|s| lib.abs(s));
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
    store.job_finish(job, err);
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
