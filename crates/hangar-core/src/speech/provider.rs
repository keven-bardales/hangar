//! Who speaks and who summarizes: the system's voices, Gemini, Vertex AI, ElevenLabs, or any
//! program through `command`. Each is a [`Voice`] or a [`Summarize`] built from the
//! `speech` settings by [`voice`] and [`summarizer`]; adding a provider is one more match arm.
//! Speech to text shares the same seam through [`Transcribe`].

use super::http::{self, Payload};
use super::key::Service;
use super::play::Stop;
use super::summary::{NoSummary, Summarize};
use super::{SpeechRecord, lang, wav};
use anyhow::{Context, Result, bail};
use base64::Engine as _;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a voice produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Audio {
    /// A WAV file's bytes, to play and keep.
    Wav(Vec<u8>),
    /// The provider said it itself; there is nothing to keep.
    Spoken,
}

/// Turns text into speech.
pub trait Voice: Send + Sync {
    fn say(&self, text: &str, language: &str, stop: &Stop) -> Result<Audio>;
}

/// Turns a recording into text: the other direction, built the same way.
pub trait Transcribe: Send + Sync {
    fn transcribe(&self, wav: &Path, language: &str, stop: &Stop) -> Result<String>;
}

/// Where providers find their keys and write their scratch files.
#[derive(Clone, Debug)]
pub struct Env {
    pub config_dir: PathBuf,
    pub scratch: PathBuf,
}

impl Env {
    fn key(&self, service: Service) -> Result<String> {
        service.read_in(&self.config_dir).with_context(|| {
            format!(
                "no {} API key: set {} or save one in Ajustes, Voz",
                service.slug(),
                service.env()
            )
        })
    }

    /// A fresh file name in the scratch folder.
    fn scratch_file(&self, extension: &str) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.scratch).context("could not make the scratch folder")?;
        let mut bytes = [0u8; 6];
        crate::platform::random(&mut bytes);
        let tag: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(self.scratch.join(format!("{}-{tag}.{extension}", crate::ids::now_ms())))
    }
}

/// The voice the settings name.
pub fn voice(record: &SpeechRecord, env: &Env) -> Box<dyn Voice> {
    let record = record.clone();
    let env = env.clone();
    match record.provider() {
        "gemini" => Box::new(Gemini { google: Google::Studio, record, env }),
        "vertex" => Box::new(Gemini { google: Google::Vertex, record, env }),
        "elevenlabs" => Box::new(ElevenLabs { record, env }),
        "command" => Box::new(CommandVoice { command: record.command.clone(), record, env }),
        _ => Box::new(System { voice: record.voice.clone(), env }),
    }
}

/// The summarizer the settings name.
pub fn summarizer(record: &SpeechRecord, env: &Env) -> Box<dyn Summarize> {
    let record = record.clone();
    let env = env.clone();
    match record.summarizer() {
        "gemini" => Box::new(GeminiText { google: Google::Studio, record, env }),
        "vertex" => Box::new(GeminiText { google: Google::Vertex, record, env }),
        "command" if !record.summarizer_command.trim().is_empty() => {
            Box::new(CommandText { command: record.summarizer_command.clone(), env })
        }
        _ => Box::new(NoSummary),
    }
}

/// A shell line as the system runs it: `sh -c` on Unix; on Windows Git Bash when Hangar's
/// sessions use it, else PowerShell.
pub fn shell_command(line: &str) -> Command {
    match crate::platform::Os::CURRENT {
        crate::platform::Os::Unix => {
            let mut command = crate::platform::command("sh");
            command.args(["-c", line]);
            command
        }
        crate::platform::Os::Windows => match crate::platform::shell() {
            crate::platform::Shell::Bash(bash) => {
                let mut command = crate::platform::command(bash);
                command.args(["-c", line]);
                command
            }
            crate::platform::Shell::PowerShell(ps) => {
                let mut command = crate::platform::command(ps);
                command.args(["-NoProfile", "-NonInteractive", "-Command", line]);
                command
            }
        },
    }
}

/// The environment a `command` provider gets.
pub const ENV_LANG: &str = "HANGAR_SPEECH_LANG";
pub const ENV_VOICE: &str = "HANGAR_SPEECH_VOICE";
pub const ENV_WAV: &str = "HANGAR_SPEECH_WAV";

/// `command`: any program. It reads the text on stdin and the language in
/// [`ENV_LANG`]; it either speaks it itself, or writes a WAV and prints its path (the path in
/// [`ENV_WAV`] is offered).
pub struct CommandVoice {
    pub command: String,
    pub record: SpeechRecord,
    pub env: Env,
}

impl Voice for CommandVoice {
    fn say(&self, text: &str, language: &str, stop: &Stop) -> Result<Audio> {
        if self.command.trim().is_empty() {
            bail!("speech.command is empty");
        }
        let offered = self.env.scratch_file("wav")?;
        let mut command = shell_command(&self.command);
        command.env(ENV_LANG, language).env(ENV_VOICE, &self.record.voice).env(ENV_WAV, &offered);
        let out = stop.run(&mut command, text.as_bytes())?;
        if !out.ok {
            let _ = std::fs::remove_file(&offered);
            bail!("the speech command failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let printed = String::from_utf8_lossy(&out.stdout);
        let named = printed.lines().map(str::trim).rfind(|l| !l.is_empty()).map(PathBuf::from);
        let file =
            named.filter(|p| p.is_file()).or_else(|| offered.is_file().then(|| offered.clone()));
        let audio = match file {
            Some(file) => Audio::Wav(std::fs::read(&file).context("could not read its WAV")?),
            None => Audio::Spoken,
        };
        let _ = std::fs::remove_file(&offered);
        Ok(audio)
    }
}

/// `command` as a summarizer: the prompt on stdin, the summary on stdout.
pub struct CommandText {
    pub command: String,
    pub env: Env,
}

impl Summarize for CommandText {
    fn summarize(&self, prompt: &str, language: &str) -> Result<String> {
        let stop = Stop::default();
        let mut command = shell_command(&self.command);
        command.env(ENV_LANG, language);
        let out = stop.run(&mut command, prompt.as_bytes())?;
        if !out.ok {
            bail!("the summary command failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// The system's own voices, free and offline.
pub struct System {
    pub voice: String,
    pub env: Env,
}

impl Voice for System {
    fn say(&self, text: &str, language: &str, stop: &Stop) -> Result<Audio> {
        let out = self.env.scratch_file("wav")?;
        let result = self.say_into(text, language, &out, stop);
        let audio = match result {
            Ok(Audio::Wav(_)) => {
                std::fs::read(&out).map(Audio::Wav).context("no audio was written")
            }
            other => other,
        };
        let _ = std::fs::remove_file(&out);
        audio
    }
}

/// The PowerShell that writes a WAV with the desktop SAPI voices, picking one by name or by
/// language. Everything it reads comes from the environment, so nothing is quoted.
#[cfg(any(windows, test))]
const SAPI_SCRIPT: &str = r#"
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$voices = $s.GetInstalledVoices() | Where-Object { $_.Enabled } | ForEach-Object { $_.VoiceInfo }
$pick = $null
if ($env:HANGAR_SPEECH_VOICE) { $pick = $voices | Where-Object { $_.Name -like "*$($env:HANGAR_SPEECH_VOICE)*" } | Select-Object -First 1 }
if (-not $pick) { $pick = $voices | Where-Object { $_.Culture.Name -like "$($env:HANGAR_SPEECH_LANG)*" } | Select-Object -First 1 }
if ($pick) { $s.SelectVoice($pick.Name) }
$s.Rate = 1
$s.SetOutputToWaveFile($env:HANGAR_SPEECH_WAV)
$s.Speak([Console]::In.ReadToEnd())
$s.Dispose()
"#;

impl System {
    #[cfg(windows)]
    fn say_into(&self, text: &str, language: &str, out: &Path, stop: &Stop) -> Result<Audio> {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let ps = format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut command = crate::platform::command(ps);
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", SAPI_SCRIPT])
            .env(ENV_LANG, language)
            .env(ENV_VOICE, &self.voice)
            .env(ENV_WAV, out);
        let result = stop.run(&mut command, text.as_bytes())?;
        if !result.ok {
            bail!("the Windows voice failed: {}", String::from_utf8_lossy(&result.stderr).trim());
        }
        Ok(Audio::Wav(Vec::new()))
    }

    #[cfg(target_os = "macos")]
    fn say_into(&self, text: &str, language: &str, out: &Path, stop: &Stop) -> Result<Audio> {
        let mut voice = self.voice.clone();
        if voice.is_empty() {
            let mut list = crate::platform::command("say");
            list.args(["-v", "?"]);
            if let Ok(listed) = stop.run(&mut list, &[]) {
                voice = say_voice(&String::from_utf8_lossy(&listed.stdout), language)
                    .unwrap_or_default();
            }
        }
        let mut command = crate::platform::command("say");
        if !voice.is_empty() {
            command.args(["-v", &voice]);
        }
        command.arg("-o").arg(out).args([
            "--file-format=WAVE",
            "--data-format=LEI16@22050",
            "-f",
            "-",
        ]);
        let result = stop.run(&mut command, text.as_bytes())?;
        if !result.ok {
            bail!("say failed: {}", String::from_utf8_lossy(&result.stderr).trim());
        }
        Ok(Audio::Wav(Vec::new()))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    fn say_into(&self, text: &str, language: &str, out: &Path, stop: &Stop) -> Result<Audio> {
        let voice = if self.voice.is_empty() { language.to_string() } else { self.voice.clone() };
        for engine in ["espeak-ng", "espeak"] {
            let mut command = crate::platform::command(engine);
            command.args(["-v", &voice, "--stdin", "-w"]).arg(out);
            match stop.run(&mut command, text.as_bytes()) {
                Ok(result) if result.ok => return Ok(Audio::Wav(Vec::new())),
                Err(e) if stop.stopped() => return Err(e),
                _ => {}
            }
        }
        // speech-dispatcher plays on its own and writes no file, so it is said and not kept.
        let mut command = crate::platform::command("spd-say");
        command.args(["-w", "-l", language, "--", text]);
        match stop.run(&mut command, &[]) {
            Ok(result) if result.ok => Ok(Audio::Spoken),
            Ok(result) => bail!("spd-say failed: {}", String::from_utf8_lossy(&result.stderr)),
            Err(e) => {
                let _ = crate::platform::command("spd-say").arg("-C").status();
                Err(e).context("no system voice: install espeak-ng or speech-dispatcher")
            }
        }
    }
}

/// The first voice `say -v ?` lists for `language`: each line is the name, the locale
/// (`es_ES`) and `#` with a sample. Novelty voices have no sample in another language but are
/// listed under `en_US`, so English picks the first plain English one.
#[cfg(any(target_os = "macos", test))]
pub fn say_voice(listing: &str, language: &str) -> Option<String> {
    listing.lines().find_map(|line| {
        let head = line.split('#').next()?.trim_end();
        let (name, locale) = head.rsplit_once(char::is_whitespace)?;
        let wanted = locale.split(['_', '-']).next()? == language;
        (wanted && !name.trim().is_empty()).then(|| name.trim().to_string())
    })
}

/// Which Google endpoint a Gemini model is called through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Google {
    /// Google AI Studio, with an API key.
    Studio,
    /// Vertex AI on Google Cloud, with the `gcloud` login.
    Vertex,
}

/// The tone a Gemini voice is asked for.
fn style(language: &str) -> String {
    format!(
        "Speak in {}, warm and natural, like a teammate telling a colleague about their work. \
         Calm pace.",
        lang::english_name(language)
    )
}

/// The URL and headers of a Gemini call for `model`. The headers hold the key or the token.
fn google_call(
    google: Google,
    record: &SpeechRecord,
    env: &Env,
    model: &str,
    stop: &Stop,
) -> Result<(String, Vec<(String, String)>)> {
    match google {
        Google::Studio => Ok((
            format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            ),
            vec![("x-goog-api-key".into(), env.key(Service::Gemini)?)],
        )),
        Google::Vertex => {
            let token = remembered_gcloud(&["auth", "print-access-token"], TOKEN_KEEP, stop)
                .context("run `gcloud auth login` first")?;
            let project = match record.vertex_project.trim() {
                "" => remembered_gcloud(&["config", "get-value", "project"], PROJECT_KEEP, stop)
                    .context("set speech.vertex_project or `gcloud config set project <id>`")?,
                project => project.to_string(),
            };
            let location = match record.vertex_location.trim() {
                "" => super::DEFAULT_VERTEX_LOCATION.to_string(),
                location => location.to_string(),
            };
            Ok((
                vertex_url(&project, &location, model),
                vec![
                    ("Authorization".into(), format!("Bearer {token}")),
                    ("x-goog-user-project".into(), project),
                ],
            ))
        }
    }
}

/// The Vertex AI address of a Gemini model.
pub fn vertex_url(project: &str, location: &str, model: &str) -> String {
    let host = match location {
        "global" => "aiplatform.googleapis.com".to_string(),
        region => format!("{region}-aiplatform.googleapis.com"),
    };
    format!(
        "https://{host}/v1/projects/{project}/locations/{location}/publishers/google/models/\
         {model}:generateContent"
    )
}

/// How long a `gcloud` access token is reused. Google's last an hour; starting `gcloud` takes
/// 1.5 to 2.5 seconds on Windows, paid before every request when it is not kept.
const TOKEN_KEEP: Duration = Duration::from_secs(45 * 60);

/// How long the `gcloud` project is reused before it is asked again.
const PROJECT_KEEP: Duration = Duration::from_secs(10 * 60);

/// What `gcloud` printed lately, by its arguments, and when.
static GCLOUD_SAID: Mutex<Vec<(String, String, Instant)>> = Mutex::new(Vec::new());

/// [`gcloud`]'s line for `args`, reused for `keep` after it was read.
fn remembered_gcloud(args: &[&str], keep: Duration, stop: &Stop) -> Result<String> {
    remembered(&args.join(" "), keep, || gcloud(args, stop))
}

/// The value kept for `key` while younger than `keep`, else `read`'s, kept on success.
fn remembered(key: &str, keep: Duration, read: impl FnOnce() -> Result<String>) -> Result<String> {
    let kept = GCLOUD_SAID.lock().ok().and_then(|said| {
        said.iter().find(|(k, _, at)| k == key && at.elapsed() < keep).map(|(_, v, _)| v.clone())
    });
    if let Some(value) = kept {
        return Ok(value);
    }
    let value = read()?;
    if let Ok(mut said) = GCLOUD_SAID.lock() {
        said.retain(|(k, _, _)| k != key);
        said.push((key.to_string(), value.clone(), Instant::now()));
    }
    Ok(value)
}

/// Drops the kept `gcloud` lines, so a token Google refused is read again.
fn forget_gcloud() {
    if let Ok(mut said) = GCLOUD_SAID.lock() {
        said.clear();
    }
}

/// One line `gcloud` prints. On Windows it is a `.cmd`, which only `cmd` runs.
fn gcloud(args: &[&str], stop: &Stop) -> Result<String> {
    let mut command = match cfg!(windows) {
        true => {
            let mut c = crate::platform::command("cmd");
            c.args(["/D", "/C", "gcloud"]);
            c
        }
        false => crate::platform::command("gcloud"),
    };
    command.args(args);
    let out = stop.run(&mut command, &[])?;
    let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
    match out.ok && !line.is_empty() {
        true => Ok(line),
        false => bail!("gcloud {} failed", args.join(" ")),
    }
}

/// POSTs to Google, waiting and trying again on a per-minute limit; a daily cap fails.
fn google_post(
    url: &str,
    headers: &[(String, String)],
    body: &Value,
    env: &Env,
    stop: &Stop,
) -> Result<Value> {
    let headers: Vec<(&str, &str)> =
        headers.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let mut attempt = 0;
    loop {
        match http::post_json(url, &headers, &Payload::Json(body), &env.scratch, stop) {
            Err(e) => {
                let status = e.downcast_ref::<http::HttpError>().map(|h| h.status);
                if status == Some(401) {
                    forget_gcloud();
                }
                let limited = e.downcast_ref::<http::HttpError>().is_some_and(|h| {
                    h.status == 429 && !h.message.to_lowercase().contains("per_day")
                });
                attempt += 1;
                if !limited
                    || attempt >= 3
                    || !stop.sleep(std::time::Duration::from_secs(5 * attempt))
                {
                    return Err(e);
                }
            }
            ok => return ok,
        }
    }
}

/// Splits text into pieces under `max` characters at sentence ends, for APIs that take
/// limited input.
pub fn split(text: &str, max: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    for sentence in text.split_inclusive(['.', '!', '?']) {
        if !current.is_empty() && current.chars().count() + sentence.chars().count() > max {
            parts.push(current.trim().to_string());
            current.clear();
        }
        current.push_str(sentence);
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }
    parts
}

/// The request body of Gemini's speech models, as the user's `narrar` script sends it.
pub fn gemini_tts_body(text: &str, voice: &str, language: &str) -> Value {
    json!({
        "contents": [{"role": "user", "parts": [{
            "text": text,
            "speech_metadata": {"style": style(language)},
        }]}],
        "generationConfig": {
            "responseModalities": ["AUDIO"],
            "speechConfig": {"voiceConfig": {"voice": voice}},
            "responseFormat": {"audio": {"mimeType": "AUDIO_L16", "sampleRate": 24000}},
        },
    })
}

/// The 24 kHz PCM inside a Gemini speech answer.
pub fn gemini_audio(answer: &Value) -> Result<Vec<u8>> {
    let data = answer
        .pointer("/candidates/0/content/parts/0/inlineData/data")
        .and_then(Value::as_str)
        .context("the answer has no audio")?;
    let audio = base64::engine::general_purpose::STANDARD
        .decode(data)
        .context("the audio is not base64")?;
    Ok(wav::strip_header(&audio).to_vec())
}

/// Gemini's speech models, through AI Studio or Vertex AI.
pub struct Gemini {
    pub google: Google,
    pub record: SpeechRecord,
    pub env: Env,
}

impl Voice for Gemini {
    fn say(&self, text: &str, language: &str, stop: &Stop) -> Result<Audio> {
        let model = or_default(&self.record.model, super::DEFAULT_TTS_MODEL);
        let voice = or_default(&self.record.voice, super::DEFAULT_GEMINI_VOICE);
        let (url, headers) = google_call(self.google, &self.record, &self.env, model, stop)?;
        let mut pcm = Vec::new();
        for piece in split(text, 1_500) {
            let answer = google_post(
                &url,
                &headers,
                &gemini_tts_body(&piece, voice, language),
                &self.env,
                stop,
            )?;
            pcm.extend(gemini_audio(&answer)?);
        }
        Ok(Audio::Wav(wav::from_pcm16(&pcm, 24_000)))
    }
}

/// Gemini's text models, summarizing through AI Studio or Vertex AI.
pub struct GeminiText {
    pub google: Google,
    pub record: SpeechRecord,
    pub env: Env,
}

/// The text of a Gemini answer, every part joined.
pub fn gemini_text(answer: &Value) -> Result<String> {
    let parts = answer
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .context("the answer has no text")?;
    Ok(parts.iter().filter_map(|p| p.get("text").and_then(Value::as_str)).collect::<String>())
}

impl Summarize for GeminiText {
    fn summarize(&self, prompt: &str, _language: &str) -> Result<String> {
        let stop = Stop::default();
        let model = or_default(&self.record.summarizer_model, super::DEFAULT_SUMMARY_MODEL);
        let (url, headers) = google_call(self.google, &self.record, &self.env, model, &stop)?;
        let body = json!({
            "contents": [{"role": "user", "parts": [{"text": prompt}]}],
            "generationConfig": {"temperature": 0.3, "maxOutputTokens": 2048},
        });
        gemini_text(&google_post(&url, &headers, &body, &self.env, &stop)?)
    }
}

/// The ElevenLabs voice used when `speech.voice` is empty: "George", one of its default voices.
pub const DEFAULT_ELEVENLABS_VOICE: &str = "JBFqnCBsd6RMkjVDRZzb";

/// The ElevenLabs model used when `speech.model` is empty: its low latency multilingual one.
pub const DEFAULT_ELEVENLABS_MODEL: &str = "eleven_flash_v2_5";

/// ElevenLabs' text to speech, asked for raw 24 kHz PCM.
pub struct ElevenLabs {
    pub record: SpeechRecord,
    pub env: Env,
}

/// The address and body of one ElevenLabs speech request.
pub fn elevenlabs_request(voice: &str, model: &str, text: &str, language: &str) -> (String, Value) {
    let voice: String =
        voice.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
    (
        format!("https://api.elevenlabs.io/v1/text-to-speech/{voice}?output_format=pcm_24000"),
        json!({"text": text, "model_id": model, "language_code": language}),
    )
}

impl Voice for ElevenLabs {
    fn say(&self, text: &str, language: &str, stop: &Stop) -> Result<Audio> {
        let key = self.env.key(Service::ElevenLabs)?;
        let voice = or_default(&self.record.voice, DEFAULT_ELEVENLABS_VOICE);
        let model = or_default(&self.record.model, DEFAULT_ELEVENLABS_MODEL);
        let (url, body) = elevenlabs_request(voice, model, text, language);
        let pcm = http::post(
            &url,
            &[("xi-api-key", &key)],
            &Payload::Json(&body),
            &self.env.scratch,
            stop,
        )?;
        Ok(Audio::Wav(wav::from_pcm16(wav::strip_header(&pcm), 24_000)))
    }
}

/// The listener the settings name. `system` is the dictation engine of `voice` when it is
/// installed, else the Windows recognizer.
pub fn transcriber(
    record: &SpeechRecord,
    dictation: &crate::config::VoiceRecord,
    env: &Env,
) -> Box<dyn Transcribe> {
    let record = record.clone();
    let env = env.clone();
    match record.listener() {
        "gemini" => Box::new(GeminiListen { google: Google::Studio, record, env }),
        "vertex" => Box::new(GeminiListen { google: Google::Vertex, record, env }),
        "elevenlabs" => Box::new(ElevenLabsListen { record, env }),
        "command" => Box::new(CommandListen { command: record.listen_command.clone() }),
        _ if dictation.ready() => Box::new(Whisper { dictation: dictation.clone() }),
        _ => Box::new(SystemListen),
    }
}

/// `command` as a listener: the recording's path in [`ENV_WAV`], the language in [`ENV_LANG`],
/// and the words on its output.
pub struct CommandListen {
    pub command: String,
}

impl Transcribe for CommandListen {
    fn transcribe(&self, wav: &Path, language: &str, stop: &Stop) -> Result<String> {
        if self.command.trim().is_empty() {
            bail!("speech.listen_command is empty");
        }
        let mut command = shell_command(&self.command);
        command.env(ENV_LANG, language).env(ENV_WAV, wav);
        let out = stop.run(&mut command, &[])?;
        if !out.ok {
            bail!("the listen command failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// whisper.cpp, the engine the dictation button uses, offline.
pub struct Whisper {
    pub dictation: crate::config::VoiceRecord,
}

impl Transcribe for Whisper {
    fn transcribe(&self, wav: &Path, language: &str, stop: &Stop) -> Result<String> {
        let language = match language {
            "" => "auto".to_string(),
            language => language.to_string(),
        };
        let mut command = crate::platform::command(self.dictation.binary());
        command
            .arg("-m")
            .arg(self.dictation.model())
            .args(["-l", &language, "-t", "6", "-nt", "-np", "-f"])
            .arg(wav);
        let out = stop.run(&mut command, &[])?;
        if !out.ok {
            bail!("whisper failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" "))
    }
}

/// The PowerShell that reads a WAV with the desktop recognizer of the language asked, when one
/// is installed.
#[cfg(any(windows, test))]
const SAPI_LISTEN_SCRIPT: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Speech
$info = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers() | Where-Object { $env:HANGAR_SPEECH_LANG -and $_.Culture.Name -like "$($env:HANGAR_SPEECH_LANG)*" } | Select-Object -First 1
if ($info) { $e = New-Object System.Speech.Recognition.SpeechRecognitionEngine($info) } else { $e = New-Object System.Speech.Recognition.SpeechRecognitionEngine }
$e.LoadGrammar((New-Object System.Speech.Recognition.DictationGrammar))
$e.SetInputToWaveFile($env:HANGAR_SPEECH_WAV)
$words = @()
while ($true) { $r = $e.Recognize(); if (-not $r) { break }; $words += $r.Text }
$e.Dispose()
[Console]::Out.Write(($words -join ' '))
"#;

/// The system's recognizer: Windows' desktop one. macOS and Linux have none a program can call,
/// so there `system` needs the dictation engine of `voice`.
pub struct SystemListen;

impl Transcribe for SystemListen {
    #[cfg(windows)]
    fn transcribe(&self, wav: &Path, language: &str, stop: &Stop) -> Result<String> {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let ps = format!(r"{root}\System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut command = crate::platform::command(ps);
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", SAPI_LISTEN_SCRIPT])
            .env(ENV_LANG, language)
            .env(ENV_WAV, wav);
        let out = stop.run(&mut command, &[])?;
        if !out.ok {
            bail!("the Windows recognizer failed: {}", String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    #[cfg(not(windows))]
    fn transcribe(&self, _: &Path, _: &str, _: &Stop) -> Result<String> {
        bail!(
            "this system has no recognizer Hangar can call: install the dictation engine \
             (docs/voice.md) or pick another speech.listen"
        )
    }
}

/// The request of a Gemini transcription: the instruction and the recording inline.
pub fn gemini_listen_body(wav: &[u8], language: &str) -> Value {
    let said_in = match language {
        "" => String::new(),
        language => format!(" It is probably in {}.", lang::english_name(language)),
    };
    json!({
        "contents": [{"role": "user", "parts": [
            {"text": format!(
                "Transcribe exactly what is said in this recording, in the language it is \
                 spoken.{said_in} Reply with the words only, nothing else."
            )},
            {"inline_data": {
                "mime_type": "audio/wav",
                "data": base64::engine::general_purpose::STANDARD.encode(wav),
            }},
        ]}],
        "generationConfig": {"temperature": 0.0},
    })
}

/// Gemini's text models listening, through AI Studio or Vertex AI.
pub struct GeminiListen {
    pub google: Google,
    pub record: SpeechRecord,
    pub env: Env,
}

impl Transcribe for GeminiListen {
    fn transcribe(&self, wav: &Path, language: &str, stop: &Stop) -> Result<String> {
        let audio = std::fs::read(wav).context("could not read the recording")?;
        let model = or_default(&self.record.listen_model, super::DEFAULT_SUMMARY_MODEL);
        let (url, headers) = google_call(self.google, &self.record, &self.env, model, stop)?;
        let body = gemini_listen_body(&audio, language);
        Ok(gemini_text(&google_post(&url, &headers, &body, &self.env, stop)?)?.trim().to_string())
    }
}

/// The ElevenLabs model that transcribes when `speech.listen_model` is empty.
pub const DEFAULT_ELEVENLABS_LISTEN_MODEL: &str = "scribe_v1";

/// ElevenLabs' speech to text.
pub struct ElevenLabsListen {
    pub record: SpeechRecord,
    pub env: Env,
}

impl Transcribe for ElevenLabsListen {
    fn transcribe(&self, wav: &Path, language: &str, stop: &Stop) -> Result<String> {
        let key = self.env.key(Service::ElevenLabs)?;
        let model = or_default(&self.record.listen_model, DEFAULT_ELEVENLABS_LISTEN_MODEL);
        let mut fields = vec![("model_id", model)];
        if !language.is_empty() {
            fields.push(("language_code", language));
        }
        let form = Payload::Form { fields: &fields, file: ("file", wav) };
        let answer = http::post_json(
            "https://api.elevenlabs.io/v1/speech-to-text",
            &[("xi-api-key", &key)],
            &form,
            &self.env.scratch,
            stop,
        )?;
        let text = answer.get("text").and_then(Value::as_str).context("the answer has no text")?;
        Ok(text.trim().to_string())
    }
}

fn or_default<'a>(value: &'a str, default: &'a str) -> &'a str {
    match value.trim() {
        "" => default,
        value => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gcloud_line_is_read_once_while_it_is_fresh() {
        let reads = std::sync::atomic::AtomicUsize::new(0);
        let read = || {
            reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok("token-1".to_string())
        };
        let keep = Duration::from_secs(60);
        assert_eq!(remembered("test only: kept", keep, read).unwrap(), "token-1");
        assert_eq!(remembered("test only: kept", keep, read).unwrap(), "token-1");
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1, "gcloud ran once");
        assert_eq!(remembered("test only: stale", Duration::ZERO, read).unwrap(), "token-1");
        assert_eq!(remembered("test only: stale", Duration::ZERO, read).unwrap(), "token-1");
        assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 3, "an old one is read again");
        let failed = remembered("test only: failed", keep, || bail!("no login"));
        assert!(failed.is_err());
        assert_eq!(remembered("test only: failed", keep, read).unwrap(), "token-1", "not kept");
    }

    fn env(name: &str) -> Env {
        let base =
            std::env::temp_dir().join(format!("hangar-provider-{name}-{}", std::process::id()));
        Env { config_dir: base.join("config"), scratch: base.join("scratch") }
    }

    #[test]
    fn the_gemini_request_and_answer_have_the_narrar_shape() {
        let body = gemini_tts_body("Hola.", "Achird", "es");
        assert_eq!(
            body.pointer("/generationConfig/speechConfig/voiceConfig/voice"),
            Some(&json!("Achird"))
        );
        assert_eq!(
            body.pointer("/generationConfig/responseFormat/audio/sampleRate"),
            Some(&json!(24000))
        );
        assert!(
            body.pointer("/contents/0/parts/0/speech_metadata/style")
                .unwrap()
                .as_str()
                .unwrap()
                .contains("Spanish")
        );
        let pcm = vec![1u8, 2, 3, 4];
        let data = base64::engine::general_purpose::STANDARD.encode(wav::from_pcm16(&pcm, 24_000));
        let answer =
            json!({"candidates": [{"content": {"parts": [{"inlineData": {"data": data}}]}}]});
        assert_eq!(gemini_audio(&answer).unwrap(), pcm, "a WAV answer loses its header");
        assert!(gemini_audio(&json!({})).is_err());
        let text =
            json!({"candidates": [{"content": {"parts": [{"text": "Hice "}, {"text": "esto."}]}}]});
        assert_eq!(gemini_text(&text).unwrap(), "Hice esto.");
    }

    #[test]
    fn vertex_and_elevenlabs_addresses() {
        assert_eq!(
            vertex_url("p1", "global", "m"),
            "https://aiplatform.googleapis.com/v1/projects/p1/locations/global/publishers/google/models/m:generateContent"
        );
        assert!(vertex_url("p1", "us-central1", "m").starts_with("https://us-central1-aiplatform"));
        let (url, body) = elevenlabs_request("abc/../x", "eleven_flash_v2_5", "Hola", "es");
        assert_eq!(url, "https://api.elevenlabs.io/v1/text-to-speech/abcx?output_format=pcm_24000");
        assert_eq!(body["language_code"], "es");
    }

    #[test]
    fn a_gemini_transcription_sends_the_recording_inline() {
        let body = gemini_listen_body(b"RIFF", "es");
        let parts = body.pointer("/contents/0/parts").unwrap();
        assert!(parts[0]["text"].as_str().unwrap().contains("Spanish"));
        assert_eq!(parts[1]["inline_data"]["mime_type"], "audio/wav");
        assert_eq!(parts[1]["inline_data"]["data"], "UklGRg==");
        assert!(SAPI_LISTEN_SCRIPT.contains("$env:HANGAR_SPEECH_WAV"));
    }

    #[test]
    fn the_listener_is_picked_by_name() {
        let env = env("listen");
        let none = crate::config::VoiceRecord::default();
        let command = SpeechRecord { listen: "command".into(), ..SpeechRecord::default() };
        let error = transcriber(&command, &none, &env)
            .transcribe(Path::new("x.wav"), "es", &Stop::default())
            .unwrap_err();
        assert!(format!("{error:#}").contains("listen_command"));
        if std::env::var(Service::ElevenLabs.env()).is_err() {
            let eleven = SpeechRecord { listen: "elevenlabs".into(), ..SpeechRecord::default() };
            let error = transcriber(&eleven, &none, &env)
                .transcribe(Path::new("x.wav"), "es", &Stop::default())
                .unwrap_err();
            assert!(format!("{error:#}").contains("ELEVENLABS_API_KEY"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_command_listener_reads_the_recording_it_is_given() {
        let listener = CommandListen {
            command:
                r#"printf '%s en %s' "$(head -c 4 "$HANGAR_SPEECH_WAV")" "$HANGAR_SPEECH_LANG""#
                    .into(),
        };
        let dir = std::env::temp_dir().join(format!("hangar-listen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("t.wav");
        std::fs::write(&wav, b"RIFFdata").unwrap();
        assert_eq!(listener.transcribe(&wav, "es", &Stop::default()).unwrap(), "RIFF en es");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_text_splits_at_sentences() {
        assert_eq!(split("Uno. Dos. Tres.", 9), vec!["Uno. Dos.", "Tres."]);
        assert_eq!(split("Sin punto", 3), vec!["Sin punto"]);
    }

    #[test]
    fn the_providers_are_picked_by_name_and_a_missing_key_says_where_to_put_it() {
        let env = env("keys");
        let record = SpeechRecord { provider: "elevenlabs".into(), ..SpeechRecord::default() };
        if std::env::var(Service::ElevenLabs.env()).is_err() {
            let error = voice(&record, &env).say("hola", "es", &Stop::default()).unwrap_err();
            assert!(format!("{error:#}").contains("ELEVENLABS_API_KEY"));
        }
        let none = SpeechRecord { summarizer: "command".into(), ..SpeechRecord::default() };
        assert!(
            summarizer(&none, &env).summarize("x", "es").is_err(),
            "no command is no summarizer"
        );
    }

    #[test]
    fn say_lists_voices_by_locale() {
        let listing = "Albert              en_US    # Hello! My name is Albert.\n\
                       Eddy (Spanish (Spain)) es_ES    # ¡Hola! Me llamo Eddy.\n\
                       Mónica              es_ES    # ¡Hola! Me llamo Mónica.\n";
        assert_eq!(say_voice(listing, "es").as_deref(), Some("Eddy (Spanish (Spain))"));
        assert_eq!(say_voice(listing, "en").as_deref(), Some("Albert"));
        assert_eq!(say_voice(listing, "de"), None);
    }

    #[test]
    fn the_sapi_script_reads_everything_from_the_environment() {
        assert!(
            SAPI_SCRIPT.contains("$env:HANGAR_SPEECH_WAV") && SAPI_SCRIPT.contains("[Console]::In")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_command_voice_gets_the_text_and_language_and_its_wav_is_kept() {
        let env = env("command");
        let record = SpeechRecord::default();
        let speaker = CommandVoice {
            command: r#"cat > "$HANGAR_SPEECH_WAV.txt"; printf 'RIFF%s' "$HANGAR_SPEECH_LANG" > "$HANGAR_SPEECH_WAV"; cat "$HANGAR_SPEECH_WAV.txt" >&2"#.into(),
            record: record.clone(),
            env: env.clone(),
        };
        assert_eq!(
            speaker.say("hola", "es", &Stop::default()).unwrap(),
            Audio::Wav(b"RIFFes".to_vec())
        );
        let quiet = CommandVoice {
            command: "cat > /dev/null".into(),
            record: record.clone(),
            env: env.clone(),
        };
        assert_eq!(
            quiet.say("hola", "es", &Stop::default()).unwrap(),
            Audio::Spoken,
            "it spoke itself"
        );
        let failing =
            CommandVoice { command: "echo nope >&2; exit 3".into(), record, env: env.clone() };
        assert!(
            format!("{:#}", failing.say("x", "es", &Stop::default()).unwrap_err()).contains("nope")
        );
        let summary = CommandText {
            command: r#"echo "resumen en $HANGAR_SPEECH_LANG""#.into(),
            env: env.clone(),
        };
        assert_eq!(summary.summarize("prompt", "pt").unwrap(), "resumen en pt");
        let _ = std::fs::remove_dir_all(env.scratch.parent().unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn a_command_voice_prints_the_path_of_its_wav() {
        let env = env("command-win");
        std::fs::create_dir_all(&env.scratch).unwrap();
        let wav = env.scratch.join("given.wav");
        std::fs::write(&wav, b"RIFFfake").unwrap();
        let line = match crate::platform::shell() {
            crate::platform::Shell::Bash(_) => format!("cat > /dev/null; echo '{}'", wav.display()),
            crate::platform::Shell::PowerShell(_) => format!("$null = $input; '{}'", wav.display()),
        };
        let speaker =
            CommandVoice { command: line, record: SpeechRecord::default(), env: env.clone() };
        assert_eq!(
            speaker.say("hola", "es", &Stop::default()).unwrap(),
            Audio::Wav(b"RIFFfake".to_vec())
        );
        let _ = std::fs::remove_dir_all(env.scratch.parent().unwrap());
    }
}
