# Dictation

The microphone in the conversation pane turns speech into text without anything leaving this
machine. The phone page gets dictation free from the browser; the desktop has no such thing, so
Hangar runs a local engine and only shows the button when that engine is really installed.

## What it is made of

| Piece | What it does |
| ----- | ------------- |
| `pw-record` | Records the microphone, already on the machine with PipeWire |
| `whisper.cpp` | Turns the recording into text, on the processor, offline |
| `ggml-small.bin` | The multilingual model it reads with, about 466 MB |
| `voice` in `config.json` | Where those two live, and what language to listen for |

Nothing is uploaded and nothing is kept: the recording is a wav under the state folder and it is
deleted the moment it has been read.

## Installing it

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

## How it behaves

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

## Changing it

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
