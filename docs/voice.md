# Voice

Two features use the voice: dictation, which turns what you say into text, and reading turns
aloud, which says what an agent answered. They are set up apart.

## Dictation

The microphone in the conversation pane turns speech into text without anything leaving this
machine. The desktop has no recognition of its own to call, so
Hangar runs a local engine and only shows the button when that engine is really installed.

### What it is made of

| Piece | What it does |
| ----- | ------------- |
| `pw-record` | Records the microphone, already on the machine with PipeWire |
| `whisper.cpp` | Turns the recording into text, on the processor, offline |
| `ggml-small.bin` | The multilingual model it reads with, about 466 MB |
| `voice` in `config.json` | Where those two live, and what language to listen for |

The phone app uses the same engine when its browser cannot listen by itself: the recording
travels to this machine over the tailnet and comes back as text (`docs/phone.md`).

Nothing is uploaded and nothing is kept: the recording is a wav under the state folder and it is
deleted the moment it has been read.

### Installing it

No `sudo` anywhere. CMake is a user-local copy because the system has none, and everything lands
under the data folder, which is where Hangar looks when the config says nothing:

```bash
mkdir -p ~/.local/share/hangar/voz && cd ~/.local/share/hangar/voz
curl -sL -o cmake.tar.gz \
  https://github.com/Kitware/CMake/releases/download/v4.4.5/cmake-4.4.5-linux-x86_64.tar.gz
tar xzf cmake.tar.gz && rm cmake.tar.gz
git clone --depth 1 https://github.com/ggml-org/whisper.cpp
cd whisper.cpp
PATH=$HOME/.local/share/hangar/voz/cmake-4.4.5-linux-x86_64/bin:$PATH \
  cmake -B build -DCMAKE_BUILD_TYPE=Release && \
  PATH=$HOME/.local/share/hangar/voz/cmake-4.4.5-linux-x86_64/bin:$PATH \
  cmake --build build -j 6 --config Release
sh ./models/download-ggml-model.sh small
```

On Windows the recorder is the system's own (MCI, no install), and whisper.cpp ships a build, so
nothing is compiled. The engine's DLLs have to sit next to `whisper-cli.exe`:

```bash
V=~/.local/share/hangar/voz/whisper.cpp && mkdir -p "$V/build/bin" "$V/models"
D=$(mktemp -d) && curl -sSfL -o "$D/w.zip" \
  https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip
unzip -q "$D/w.zip" -d "$D" && cp "$D"/Release/*.dll "$D/Release/whisper-cli.exe" "$V/build/bin/"
curl -sSfL -o "$V/models/ggml-small.bin" \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin
```

Check it before expecting the button:

```bash
./build/bin/whisper-cli -m models/ggml-small.bin -l en -t 6 -nt -np -f samples/jfk.wav
```

### How it behaves

Click the microphone and it records; click it again and it stops, reads what it heard and puts
the words **in the box**, after whatever is already written. They are never typed into the
terminal: a word the engine got wrong is corrected before the agent ever sees it. A recording
nobody stops ends by itself after three minutes.

Holding Space in the conversation's box is the other way: it uses Claude Code's own `/voice`
(in hold mode) instead of whisper.cpp. Every key repeat goes to the terminal, so Claude Code
records while the key is down. The hold ends when the window sees Space go up, or loses the
keyboard; a pause in the repeat ends it only after 1.5 seconds, because a busy window delays
repeats and ending on the first late one used to cut the dictation off. Hangar then reads what
Claude Code wrote into its input line, moves it into the box and empties that line.

Measured on this machine, an Intel Core 7 240H with the `small` model on 6 threads: 11 seconds
of speech took 3.4 seconds to read. `base` is four times smaller and noticeably worse in
Spanish, which is why `small` is the default.

The recorder is stopped with `SIGINT`, not killed: `pw-record` writes the length into the wav
header as it closes, and a killed recorder leaves a file the engine hears nothing in.

### Changing it

`config.json` takes a `voice` block when the defaults are not what you want:

```json
"voice": {
  "binary": "/home/you/bin/whisper-cli",
  "model": "/home/you/models/ggml-medium.bin",
  "language": "es"
}
```

Leave a field out and it falls back to the install above. With no binary or no model on disk the
microphone is not drawn at all.

## Turns read aloud

When an agent finishes a turn, Hangar can say what it answered, so you can follow a session
without reading it. What is said is written by the agent itself: while the voice is on for a
session, every message you send it from the conversation box carries a note asking it to end
its reply with a spoken script (see "The agent's spoken script" below). Hangar says that script
word for word.

A reply with no script falls back to Hangar's own retelling. A short answer, up to 200
characters, already in your language is read as written, with code blocks, tables and links
left out, a path said by its file name and a commit hash not said at all. A longer one, or one
in another language, is retold by the summarizer (see "Summaries"). With no summarizer the first
sentences are read instead.

It is off until you turn it on: Ajustes, Voz, or `hangar voice on`.

### When it speaks

- Only the session on screen is ever heard. A turn that ends there is said at once; when you
  move to another session or to no session, what was playing stops.
- A turn that ends in another session waits. Opening that session says its latest turn, once;
  older turns of it are skipped.
- Sending a new message in that session, opening another session, or silencing the session
  cuts what is being said.
- "Escuchar", under every answer in the conversation, says it again from the cache, with no new
  call to the provider; while it plays the button reads "Detener" and stops it.

A session is silenced alone from its card's menu ("Silenciar su voz") or with
`hangar voice off <id|query>`; `hangar voice on <id|query>` brings it back. With no session,
`hangar voice on|off` is the switch for every session.

Any agent works. Claude Code's turn ends when its `Stop` hook reports it done, and its text is
the last reply in its transcript, and nothing else: before its first reply there is no
transcript yet, and its welcome screen (folder, model, tips) is never read aloud. Any other agent's turn ends when its screen goes quiet, as
Hangar already decides it is ready for a message, and its text is what the screen shows below
the last line you typed.

The language is the one you speak to the session: read from the message the turn answered
(without the notes Hangar adds to it), or, in a spoken conversation, from what you last said.
Only when your words do not tell, it is read from the answer. Spanish, English, Portuguese,
French, German and Italian are told apart. An answer written in another language than yours is
retold in yours by the summarizer rather than read as written. `speech.language` forces one.

### The agent's spoken script

While the voice is on for a session (the switch on and the session not silenced) and it is not
a spoken conversation, each message sent from the conversation box goes with a note, on the
same line, that asks the agent to end its reply with a block like this:

````markdown
```hangar
{"type":"voice","say":"Te cuento: el total de la tarjeta sale en cero porque la API no lo manda..."}
```
````

The note asks for what a person would tell a colleague out loud: what the agent is doing, how
it is going, what it needs from you and which decisions are pending or were made, in the
language of your message, naming the concrete things (which problem, what breaks today, what the
change does, what it means for you) and explaining terms in plain words. It is not a reading or a
summary of the reply. Commands (a message starting with `/`) go without the note. Any agent can
answer it, since it is plain text in the message; the conversation shows your words without it,
and it never shows the block, which is for the ears.

The script can also show things while it talks. Instead of `say`, it lists segments, each with
its words and what to show meanwhile: any `hangar` block (callout, steps, diff, flow, kv,
chart, tree, image...) or the path of a picture such as a screenshot:

```json
{"type":"voice","segments":[
  {"say":"Mirá, este es el error que sale hoy.","show":"C:/Users/you/shot.png"},
  {"say":"El cambio agrega el campo y la pantalla ya lo muestra.",
   "show":{"type":"callout","tone":"ok","text":"El total ya llega"}}]}
```

While such a script plays, the session's conversation shows "Mostrando mientras te hablo" above
the box, with the current segment's visual, or its words when it shows nothing, and moves to the
next segment as its voice starts. It follows the same rules as the voice: it is only there while
the reply plays in the session on screen, a cut ends it, and "Escuchar" plays it again from the
start. A JSON block wrapped by a narrow terminal still reads, since agents read from the screen
show it that way.

### Voices

| `speech.provider` | What speaks | What it needs |
| --- | --- | --- |
| `system` | The voices the system has: SAPI on Windows, `say` on macOS, `espeak-ng` or `spd-say` on Linux | Nothing on Windows and macOS; `espeak-ng` or `speech-dispatcher` on Linux |
| `gemini` | Gemini's speech model through Google AI Studio | An API key |
| `vertex` | The same model through Vertex AI on Google Cloud | `gcloud auth login` and a project |
| `elevenlabs` | ElevenLabs' text to speech | An ElevenLabs API key |
| `command` | Any program you name | The program |

Gemini and Vertex default to the model `gemini-3.8-flash-tts` and the voice `Achird`;
`speech.model` and `speech.voice` change them. ElevenLabs defaults to the model
`eleven_flash_v2_5` and the voice `JBFqnCBsd6RMkjVDRZzb`; `speech.voice` takes a voice id from
your ElevenLabs library. On Linux and macOS `speech.voice` names a system voice; on Windows any
part of an installed voice's name picks it.

Vertex uses the project in `speech.vertex_project`, or the one `gcloud config get-value project`
prints, and the region in `speech.vertex_location`, `global` by default. The token comes from
`gcloud auth print-access-token` for every call, so nothing is stored.

### Summaries

`speech.summarizer` picks who retells an answer that came with no script: `gemini` or
`vertex` with a text model (`speech.summarizer_model`, `gemini-flash-latest` by default),
`command`, or `none`. It is asked to talk like the agent explaining its work to a colleague, in
your language, with the context needed to follow it and a length that fits the answer: a few
sentences for a small one, a short spoken paragraph or two for a big one.

### How soon it starts

What is said is cut into pieces of at most 240 characters at sentence ends, and the first piece
into at most 120, so the voice starts after the first sentence is made while the rest is made
as it plays. A script skips the summarizer entirely. With Vertex, the `gcloud` token is kept for
45 minutes and the project for 10 instead of running `gcloud` before every request: starting it
takes 1.5 to 2.5 seconds on Windows, and it used to run twice for each piece and for the
summary.

### API keys

A Gemini key is read from `GEMINI_API_KEY`, an ElevenLabs key from `ELEVENLABS_API_KEY`. Without
the variable, the key is read from a file Ajustes writes when you paste it into Voz:
`speech/gemini_key` or `speech/elevenlabs_key` beside `config.json`. The file is readable only by
your user (mode `0600` on Linux and macOS; on Windows an access list with your account alone and
nothing inherited). The key is never written to `config.json` or to a log, and the screen shows
only its last four characters. Saving the field empty deletes the file.

### The `command` contract

`speech.command` is a shell line, run with `sh -c` on Linux and macOS and with the shell Hangar's
sessions use on Windows. For each piece of speech:

- The text arrives on standard input.
- `HANGAR_SPEECH_LANG` holds the language code, `HANGAR_SPEECH_VOICE` the value of
  `speech.voice`, and `HANGAR_SPEECH_WAV` a path where the program may write its audio.
- The program either writes a WAV file and prints its path as the last line of its output, or
  writes the WAV at `HANGAR_SPEECH_WAV`, or plays the speech itself and prints nothing.
- Exiting with a code other than 0 is a failure; its error output is shown.

A WAV is kept in the cache and played by Hangar, so "Escuchar" plays it again without running
the program; speech the program played itself is not kept. Stopping kills the program and
everything it started.

```bash
# Piper, a local neural voice, as the command provider
piper --model ~/voices/es_ES-davefx-medium.onnx --output_file "$HANGAR_SPEECH_WAV"
```

`speech.summarizer_command` works the same way: it gets the whole instruction and the answer on
standard input, `HANGAR_SPEECH_LANG` in its environment, and prints the summary.

### Talking with an agent

"Conversar por voz", in a session's card menu, turns that session into a spoken conversation.
It works with the voice switch off and with any agent.

1. The microphone opens and listens. When you stop talking for 0.9 seconds, what you said is
   transcribed and sent to the session as a message, with a note at its end that asks the
   agent to answer as if speaking: one short step or idea, then one question, no lists, tables
   or code. The conversation view shows your words without the note.
2. The agent's messages are said as they arrive, while it works, one after the other; the
   finished turn is not said twice. When it works for 6 seconds with nothing to say, Hangar
   says a short line such as "Sigo trabajando en eso", and again every 30 seconds.
3. The microphone opens again for your next turn.

Speaking while Hangar talks cuts it, so you can interrupt; your voice has to be louder than
Hangar's own through the speakers, which the microphone also hears. Holding F8 is push to
talk: it cuts what Hangar says and listens until you let go, silences included. Opening
another session stops listening; choosing "Terminar la conversación por voz" ends it.

`speech.listen` picks who transcribes:

| `speech.listen` | What transcribes | What it needs |
| --- | --- | --- |
| `system` | The dictation engine above when it is installed, else the Windows recognizer | whisper.cpp, or Windows with a recognizer for your language |
| `gemini` | A Gemini text model through Google AI Studio | The Gemini API key |
| `vertex` | The same through Vertex AI | `gcloud auth login` and a project |
| `elevenlabs` | ElevenLabs' speech to text, `scribe_v1` by default | The ElevenLabs API key |
| `command` | Any program you name | The program |

`speech.listen_model` changes the model. The `command` listener (`speech.listen_command`) gets
the recording's path, a 16 kHz mono WAV, in `HANGAR_SPEECH_WAV` and the language in
`HANGAR_SPEECH_LANG`, and prints the words.

The microphone is read with `waveIn` on Windows. On Linux and macOS Hangar reads it through the
first of `pw-record`, `parec`, `arecord`, `rec` (SoX) and `ffmpeg` that opens it. A failing
microphone ends the conversation with a notice saying why.

### The cache

What was said for each answer, its text and its audio, is kept under the state folder in
`speech/`, up to 128 MB; past that the oldest files go first. Changing the provider, the voice,
the model or the language says it anew.
