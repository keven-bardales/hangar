//! Shell integration a terminal parser drops: OSC 7, the shell's current directory, and OSC
//! 133, the marks a shell writes around each prompt and command (`A` prompt start, `B` command
//! start, `C` output start, `D;<exit code>` command end). `alacritty_terminal` ignores both,
//! so [`scan`] finds them in the bytes before the parser sees them and the session records
//! them against the grid line the cursor was on.

/// A shell integration sequence found in output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sequence {
    /// OSC 7: the shell is now in this folder (the path of a `file://host/path` URI).
    Cwd(String),
    /// OSC 133 A: a prompt starts here.
    Prompt,
    /// OSC 133 C: the command's output starts here.
    Output,
    /// OSC 133 D: the command ended, with its exit code when the shell gave one.
    Done(Option<i32>),
}

/// Every complete sequence in `bytes`, with the index just past its terminator (BEL or
/// `ESC \`). A sequence cut by the end of `bytes` is not reported.
pub fn scan(bytes: &[u8]) -> Vec<(usize, Sequence)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(start) = find(&bytes[i..], b"\x1b]").map(|s| s + i) {
        let body = start + 2;
        let Some((len, end)) = terminator(&bytes[body..]) else { break };
        let text = String::from_utf8_lossy(&bytes[body..body + len]);
        if let Some(seq) = parse(&text) {
            out.push((body + end, seq));
        }
        i = body + end;
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The length of an OSC body and the index past its terminator.
fn terminator(rest: &[u8]) -> Option<(usize, usize)> {
    for (i, b) in rest.iter().enumerate() {
        match b {
            0x07 => return Some((i, i + 1)),
            0x1b if rest.get(i + 1) == Some(&b'\\') => return Some((i, i + 2)),
            // Another sequence started: this one was never finished.
            0x1b => return None,
            _ => {}
        }
    }
    None
}

fn parse(body: &str) -> Option<Sequence> {
    if let Some(uri) = body.strip_prefix("7;") {
        let path = uri.strip_prefix("file://")?;
        // `file://host/path`: the path starts at the first slash after the host.
        let path = &path[path.find('/')?..];
        return Some(Sequence::Cwd(percent_decode(path)));
    }
    let mark = body.strip_prefix("133;")?;
    let mut parts = mark.split(';');
    match parts.next()? {
        "A" => Some(Sequence::Prompt),
        "C" => Some(Sequence::Output),
        "D" => Some(Sequence::Done(parts.next().and_then(|c| c.trim().parse().ok()))),
        _ => None,
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(hi), Some(lo)) =
                (bytes.get(i + 1).and_then(|b| hex(*b)), bytes.get(i + 2).and_then(|b| hex(*b)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One command as the shell marked it: where its prompt started, counted in lines from the
/// oldest line ever written, and how it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub prompt: u64,
    pub output: Option<u64>,
    /// `None` while it runs or when the shell gave no exit code.
    pub exit: Option<i32>,
    pub done: bool,
}

/// What the shell said about itself: its folder and its commands, newest last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub cwd: Option<String>,
    pub commands: Vec<Command>,
}

/// The most commands kept; older ones have left the scrollback anyway.
pub const MAX_COMMANDS: usize = 2000;

impl Marks {
    /// Records a sequence the shell wrote with the cursor on absolute line `line`.
    pub fn record(&mut self, seq: Sequence, line: u64) {
        match seq {
            Sequence::Cwd(path) => self.cwd = Some(path),
            Sequence::Prompt => {
                if self.commands.len() >= MAX_COMMANDS {
                    self.commands.remove(0);
                }
                self.commands.push(Command { prompt: line, output: None, exit: None, done: false });
            }
            Sequence::Output => {
                if let Some(c) = self.commands.last_mut() {
                    c.output = Some(line);
                }
            }
            Sequence::Done(exit) => {
                if let Some(c) = self.commands.last_mut() {
                    c.exit = exit;
                    c.done = true;
                }
            }
        }
    }

    /// The first and last line of the output of the command whose prompt or output holds
    /// `line`, for "Seleccionar la salida". The newest command's output runs to `cursor`, the
    /// line the cursor is on. A shell that marks no output start (PowerShell) is taken to
    /// print on the line after its prompt. `None` off any command or when it printed nothing.
    pub fn output_at(&self, line: u64, cursor: u64) -> Option<(u64, u64)> {
        let i = self.commands.iter().rposition(|c| c.prompt <= line)?;
        let command = self.commands[i];
        let start = command.output.unwrap_or(command.prompt + 1);
        let end = match self.commands.get(i + 1) {
            Some(next) => next.prompt.checked_sub(1)?,
            None => cursor,
        };
        (start <= end && line <= end).then_some((start, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_marks_and_the_folder_are_found_with_either_terminator() {
        let bytes = b"\x1b]133;A\x07$ ls\x1b]133;C\x1b\\out\r\n\x1b]133;D;1\x07\x1b]7;file://pc/C:/a%20b\x07";
        let found: Vec<Sequence> = scan(bytes).into_iter().map(|(_, s)| s).collect();
        assert_eq!(
            found,
            [
                Sequence::Prompt,
                Sequence::Output,
                Sequence::Done(Some(1)),
                Sequence::Cwd("/C:/a b".into())
            ]
        );
        assert_eq!(scan(b"\x1b]133;A"), [], "a sequence the chunk cut is not reported");
        assert_eq!(scan(b"\x1b]0;title\x07\x1b]8;;https://a\x07"), [], "others are not ours");
    }

    #[test]
    fn commands_collect_their_output_and_exit_code() {
        let mut marks = Marks::default();
        marks.record(Sequence::Prompt, 3);
        marks.record(Sequence::Output, 3);
        marks.record(Sequence::Done(Some(0)), 5);
        marks.record(Sequence::Prompt, 6);
        marks.record(Sequence::Done(Some(2)), 9);
        let exits: Vec<_> = marks.commands.iter().map(|c| (c.prompt, c.exit)).collect();
        assert_eq!(exits, [(3, Some(0)), (6, Some(2))]);
    }

    #[test]
    fn the_output_under_a_line_runs_from_its_start_to_the_next_prompt() {
        let mut marks = Marks::default();
        // `ls` at line 0 prints lines 1-3; PowerShell-like `dir` at 4 prints 5-6; then an
        // empty prompt at 7, and a command at 8 still printing at line 10.
        marks.record(Sequence::Prompt, 0);
        marks.record(Sequence::Output, 1);
        marks.record(Sequence::Done(Some(0)), 4);
        marks.record(Sequence::Prompt, 4);
        marks.record(Sequence::Done(Some(1)), 7);
        marks.record(Sequence::Prompt, 7);
        marks.record(Sequence::Prompt, 8);
        marks.record(Sequence::Output, 9);
        assert_eq!(marks.output_at(0, 10), Some((1, 3)), "on the prompt line");
        assert_eq!(marks.output_at(3, 10), Some((1, 3)), "on its last line");
        assert_eq!(marks.output_at(5, 10), Some((5, 6)), "no output mark: the next line on");
        assert_eq!(marks.output_at(7, 10), None, "an empty prompt printed nothing");
        assert_eq!(marks.output_at(10, 10), Some((9, 10)), "the newest runs to the cursor");
        assert_eq!(Marks::default().output_at(3, 10), None, "a shell with no marks");
    }
}
