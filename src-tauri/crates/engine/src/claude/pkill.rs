//! A `pkill` with options after its pattern, turned down before Claude Code runs it.
//!
//! macOS's `pkill` is BSD's, which reads no options after its first pattern: in `pkill -f
//! "dist/main.js" -u me -n` the last three words are patterns too, and with `-f` they're in nearly
//! every command line on the Mac. Agents write it that way because Linux's takes options anywhere,
//! and one stopping its own test server ended hundreds of processes: other agents' sessions,
//! Docker, menu bar apps, Codealong's server.
//!
//! The plugin's `PreToolUse` hook (`codealong session hook pkill-options`, plugin/hooks/hooks.json)
//! denies the call with what to write instead (`refusal`), in every permission mode. An ordinary
//! command never gets this far: Claude Code starts the hook only for a command that may run a
//! `pkill` (its `if`), and the hook's own line starts `codealong` only when the word is in there
//! (.claude/rules/claude-asks.md has what both cost and what the `if` lets through).
//!
//! Only that mistake is denied, and only where this can tell: a script it can't read, or a `pkill`
//! whose arguments only the shell knows, runs. So the script is read as a shell reads it, as far
//! as finding the commands in it goes (`Reader`): into `$(…)`, a subshell and `bash -c`, and past
//! what's only text, a quoted word or a here-document (one handed to a shell to run too: which
//! command gets it isn't looked at). (codealong-sys's `util::only_looks`
//! splits a script into commands too, but gives up at just those, since a script with one isn't
//! only looking.)

use std::path::Path;

use serde_json::{json, Value};

/// The hook: `hook` is Claude Code's input for a call of its shell tool (or its Monitor, whose
/// commands run such a hook too). It prints a denial, or nothing, and then the call goes on as if
/// there were no hook.
pub(crate) fn run_hook(hook: &Value, _home: &Path) {
    if let Some(reason) = hook.pointer("/tool_input/command").and_then(Value::as_str).and_then(refusal) {
        println!("{}", json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason } }));
    }
}

/// Why `script` isn't run, in words for the agent that wrote it, or None to let it run. Linux's
/// `pkill` (procps-ng's, and BusyBox's) takes options after the pattern, so there it's no mistake.
fn refusal(script: &str) -> Option<String> {
    if !crate::os::is_macos() {
        return None;
    }
    let late = crate::util::clip(&mistake(script)?, 60);
    Some(format!(
        "Codealong didn't let this run: macOS's pkill reads no options after its first pattern, so `{late}` would be patterns too, \
         and with -f they match nearly every process on this Mac (other agents' sessions, apps, Codealong itself). \
         Put the options first: pkill -u \"$USER\" -f \"<pattern>\". \
         See what it would end before you run it: pgrep -u \"$USER\" -fl \"<pattern>\". \
         To stop a process you started, kill its pid instead, which can't hit anything else."
    ))
}

/// The options some `pkill` in `script` has after its first pattern, as they're written there.
fn mistake(script: &str) -> Option<String> {
    commands(script)?.iter().find_map(|words| mistake_in(words))
}

fn mistake_in(words: &[Word]) -> Option<String> {
    let words = &words[words.iter().take_while(|w| goes_before(&w.text)).count()..];
    let (program, args) = words.split_first()?;
    match program.text.rsplit('/').next()? {
        "pkill" => options_after_a_pattern(args),
        "sh" | "bash" | "zsh" | "dash" | "ksh" => mistake(&script_of(args)?.text),
        "eval" => mistake(&said(args)),
        "trap" => mistake(&args.first()?.text),
        name => {
            let (_, values, own) = WRAPPERS.iter().find(|(wrapper, ..)| *wrapper == name)?;
            mistake_in(past_options(args, values).get(*own..)?)
        }
    }
}

/// Programs that run the command they're given: the letters of their options that take a value,
/// and how many words of their own come before the command. Not `ssh` or `docker`, which run it
/// somewhere that may be Linux.
const WRAPPERS: [(&str, &str, usize); 15] = [
    ("sudo", "CDRTUghprtu", 0),
    ("doas", "Cu", 0),
    ("env", "CPSu", 0),
    ("xargs", "EIJLPRSadns", 0),
    ("timeout", "ks", 1),
    ("gtimeout", "ks", 1),
    ("nice", "n", 0),
    ("time", "fo", 0),
    ("exec", "a", 0),
    ("command", "", 0),
    ("builtin", "", 0),
    ("nohup", "", 0),
    ("setsid", "", 0),
    ("stdbuf", "eio", 0),
    ("caffeinate", "tw", 0),
];

/// Whether a word comes before the program a command runs: the shell's own (`if`, `do`, `!`…), or
/// a variable set for it (`FOO=1`).
fn goes_before(word: &str) -> bool {
    let sets = || word.split_once('=').is_some_and(|(name, _)| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    matches!(word, "if" | "then" | "elif" | "else" | "while" | "until" | "do" | "!" | "{") || sets()
}

/// The script a shell is given to run (`bash -c '…'`, `zsh -lc '…'`, `bash -eo pipefail -c '…'`).
fn script_of(args: &[Word]) -> Option<&Word> {
    let rest = past_options(args, "Oo");
    let given = args[..args.len() - rest.len()].iter().any(|w| w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains('c'));
    rest.first().filter(|_| given)
}

/// What a `pkill` with these arguments has after its first pattern, from the first word there that
/// starts with a dash, read as BSD's `pkill` reads them (adv_cmds 241 on macOS 27): a signal,
/// which only the very first word can be, then its options, then patterns to the end.
fn options_after_a_pattern(args: &[Word]) -> Option<String> {
    // An expansion outside quotes that comes first may be the signal, some options or nothing.
    let signal = args.first().is_some_and(|w| w.loose || is_signal(&w.text));
    let args = &args[signal as usize..];
    let patterns = past_options(args, "FGPUcdgtu");
    // After a `--` whoever wrote it means what follows as patterns. A long option (`--signal`) is
    // Linux's, and has this `pkill` say how it's used and signal nothing.
    if args[..args.len() - patterns.len()].iter().any(|w| w.text.starts_with("--")) {
        return None;
    }
    let late = patterns.iter().skip(1).position(|w| w.text.starts_with('-'))?;
    Some(said(&patterns[late + 1..]))
}

/// Whether a `pkill`'s first word is the signal to send: `-9`, `-TERM`, `-sigterm`, `-$SIGNAL`.
fn is_signal(word: &str) -> bool {
    const NAMES: [&str; 31] = [
        "HUP", "INT", "QUIT", "ILL", "TRAP", "ABRT", "EMT", "FPE", "KILL", "BUS", "SEGV", "SYS", "PIPE", "ALRM", "TERM", "URG", "STOP", "TSTP", "CONT", "CHLD", "TTIN", "TTOU", "IO", "XCPU",
        "XFSZ", "VTALRM", "PROF", "WINCH", "INFO", "USR1", "USR2",
    ];
    let Some(name) = word.strip_prefix('-').map(str::to_uppercase) else { return false };
    name.starts_with(['$', '`']) || name.chars().all(|c| c.is_ascii_digit()) || NAMES.contains(&name.strip_prefix("SIG").unwrap_or(&name))
}

/// A command's arguments past its options, as BSD's getopt goes through them: up to the first word
/// that isn't an option, or past a `--`. `values` has the letters of those that take a value, in
/// the same word or the next.
fn past_options<'a>(args: &'a [Word], values: &str) -> &'a [Word] {
    let mut at = 0;
    while let Some(letters) = args.get(at).and_then(|w| w.text.strip_prefix('-')).filter(|l| !l.is_empty()) {
        at += 1;
        if letters == "-" {
            break;
        }
        // The first that takes a value has the rest of the word for it, or else the next word.
        let takes = (!letters.starts_with('-')).then(|| letters.find(|c| values.contains(c))).flatten();
        at += takes.is_some_and(|i| i + 1 == letters.len()) as usize;
    }
    args.get(at..).unwrap_or(&[])
}

fn said(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// A word of a command, its quotes off. An expansion in it (`$USER`, `$(id -u)`) is as written.
#[derive(Default)]
struct Word {
    text: String,
    /// It begins with an expansion outside quotes, which may come to several words, or to none.
    loose: bool,
}

/// The commands a shell would run for `script`, each as its words without its redirections, the
/// ones inside others too. None when it isn't whole: a quote or a parenthesis nothing closes.
fn commands(script: &str) -> Option<Vec<Vec<Word>>> {
    let mut reader = Reader::of(script);
    reader.list(false)?;
    Some(reader.commands)
}

struct Reader<'a> {
    script: &'a str,
    at: usize,
    commands: Vec<Vec<Word>>,
    /// The here-documents whose bodies start on the next line.
    documents: Vec<Document>,
}

struct Document {
    /// The line that ends it.
    end: String,
    /// Tabs may come before that line (`<<-`).
    tabs: bool,
    /// Its end was written in quotes, so the shell takes all of the body for text.
    quoted: bool,
}

impl<'a> Reader<'a> {
    fn of(script: &'a str) -> Reader<'a> {
        Reader { script, at: 0, commands: Vec::new(), documents: Vec::new() }
    }

    fn rest(&self) -> &str {
        &self.script[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    /// Goes past `text` if it's what comes next.
    fn take(&mut self, text: &str) -> bool {
        let there = self.rest().starts_with(text);
        self.at += if there { text.len() } else { 0 };
        there
    }

    fn skip_while(&mut self, f: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&f) {
            self.next();
        }
    }

    /// Reads commands to the end of the script, or for what's in parentheses past the `)`.
    fn list(&mut self, inside: bool) -> Option<()> {
        let mut words = Vec::new();
        while let Some(c) = self.peek() {
            let starts = |s: &str| self.rest().starts_with(s);
            match c {
                ' ' | '\t' | '\r' => self.at += 1,
                '\\' if starts("\\\n") => self.at += 2,
                '#' => self.skip_while(|c| c != '\n'),
                '<' | '>' if !starts("<(") && !starts(">(") => self.redirection()?,
                '&' if starts("&>") => self.redirection()?,
                '\n' | ';' | '&' | '|' | '(' | ')' => {
                    self.at += 1;
                    self.commands.push(std::mem::take(&mut words));
                    match c {
                        '\n' => self.skip_documents(),
                        '(' if self.take("(") => self.arithmetic()?,
                        '(' => self.list(true)?,
                        // One that closes nothing here ends a `case`'s pattern.
                        ')' if inside => return Some(()),
                        _ => {}
                    }
                }
                _ => {
                    let from = self.at;
                    let word = self.word()?;
                    // The descriptor of a redirection (`2>`) isn't an argument.
                    let descriptor = self.script[from..self.at].chars().all(|c| c.is_ascii_digit()) && matches!(self.peek(), Some('<' | '>'));
                    if !descriptor {
                        words.push(word);
                    }
                }
            }
        }
        self.commands.push(words);
        (!inside).then_some(())
    }

    /// `> file`, `2>&1`, `&>> log`, `<<< text`, or a here-document's start.
    fn redirection(&mut self) -> Option<()> {
        let document = !self.rest().starts_with("<<<") && self.take("<<");
        let tabs = document && self.take("-");
        if !document {
            self.skip_while(|c| matches!(c, '<' | '>' | '&' | '|'));
        }
        self.skip_while(|c| matches!(c, ' ' | '\t'));
        let from = self.at;
        let end = self.word()?.text;
        if document {
            let quoted = self.script[from..self.at].contains(['\'', '"', '\\']);
            self.documents.push(Document { end, tabs, quoted });
        }
        Some(())
    }

    /// Past the bodies of the here-documents begun on the line that just ended, with the commands
    /// the shell runs as it reads them.
    fn skip_documents(&mut self) {
        for Document { end, tabs, quoted } in std::mem::take(&mut self.documents) {
            let from = self.at;
            let mut to = from;
            while !self.rest().is_empty() {
                let line = self.rest().split('\n').next().unwrap_or_default();
                let ends = if tabs { line.trim_start_matches('\t') } else { line } == end;
                self.at += line.len();
                self.take("\n");
                if ends {
                    break;
                }
                to = self.at;
            }
            let mut body = Reader::of(&self.script[from..to]);
            // A body it can't read stops nothing after it, as in a shell.
            if !quoted && body.expansions().is_some() {
                self.commands.append(&mut body.commands);
            }
        }
    }

    /// Reads a here-document's body, where quotes are text like the rest.
    fn expansions(&mut self) -> Option<()> {
        while let Some(c) = self.peek() {
            match c {
                '$' | '`' => self.expansion(&mut String::new())?,
                _ => {
                    self.next();
                    if c == '\\' {
                        self.next();
                    }
                }
            }
        }
        Some(())
    }

    fn word(&mut self) -> Option<Word> {
        let mut word = Word::default();
        while let Some(c) = self.peek() {
            let from = self.at;
            match c {
                ' ' | '\t' | '\r' | '\n' | ';' | '&' | '|' | '(' | ')' => break,
                '<' | '>' => {
                    // `<(…)`, whose commands run, is a word; a redirection ends one.
                    if !word.text.is_empty() || !(self.take("<(") || self.take(">(")) {
                        break;
                    }
                    self.list(true)?;
                    word.text.push_str(&self.script[from..self.at]);
                }
                '\'' => {
                    self.next();
                    self.skip_while(|c| c != '\'');
                    word.text.push_str(&self.script[from + 1..self.at]);
                    self.next()?;
                }
                '"' => {
                    self.next();
                    self.quoted(&mut word.text)?;
                }
                '\\' => {
                    self.next();
                    word.text.extend(self.next().filter(|&c| c != '\n'));
                }
                '$' if self.take("$'") => loop {
                    match self.next()? {
                        '\'' => break,
                        '\\' => word.text.extend(self.next()),
                        c => word.text.push(c),
                    }
                },
                '$' if self.rest().starts_with("$\"") => self.at += 1,
                '$' | '`' => {
                    word.loose |= word.text.is_empty();
                    self.expansion(&mut word.text)?;
                }
                c => {
                    self.next();
                    word.text.push(c);
                }
            }
        }
        Some(word)
    }

    /// The rest of a `"…"`, added to `text`.
    fn quoted(&mut self, text: &mut String) -> Option<()> {
        loop {
            match self.peek()? {
                '$' | '`' => self.expansion(text)?,
                '"' => {
                    self.next();
                    return Some(());
                }
                '\\' => {
                    self.next();
                    let c = self.next()?;
                    if !matches!(c, '$' | '`' | '"' | '\\' | '\n') {
                        text.push('\\');
                    }
                    text.extend(Some(c).filter(|&c| c != '\n'));
                }
                c => {
                    self.next();
                    text.push(c);
                }
            }
        }
    }

    /// An expansion, added to `text` as it's written: the commands of a `$(…)` or of backticks are
    /// read, and what's in a `${…}` is gone past. Of a `$NAME` it's only the `$`, the name being
    /// letters like any others.
    fn expansion(&mut self, text: &mut String) -> Option<()> {
        let from = self.at;
        if self.take("`") {
            let mut script = String::new();
            loop {
                match self.next()? {
                    '`' => break,
                    '\\' => {
                        let c = self.next()?;
                        if !matches!(c, '$' | '`' | '\\') {
                            script.push('\\');
                        }
                        script.push(c);
                    }
                    c => script.push(c),
                }
            }
            self.commands.extend(commands(&script)?);
        } else if self.take("$((") {
            self.arithmetic()?;
        } else if self.take("$(") {
            self.list(true)?;
        } else if self.take("${") {
            let mut inside = String::new();
            while !self.take("}") {
                match self.peek()? {
                    '$' | '`' => self.expansion(&mut inside)?,
                    '"' => {
                        self.next();
                        self.quoted(&mut inside)?;
                    }
                    c => {
                        self.next();
                        if c == '\\' {
                            self.next();
                        }
                    }
                }
            }
        } else {
            self.next();
        }
        text.push_str(&self.script[from..self.at]);
        Some(())
    }

    /// The rest of a `((…))`, in which `<<` and `#` mean other things and nothing is a command.
    fn arithmetic(&mut self) -> Option<()> {
        let mut open = 2;
        while open > 0 {
            match self.next()? {
                '(' => open += 1,
                ')' => open -= 1,
                _ => {}
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os::{as_if, Os};

    /// Each with what of it would be patterns. None of these is ever run.
    const DENIED: &[(&str, &str)] = &[
        // As agents wrote them, with other names.
        (r#"pkill -f "dist/main.js" -u $USER -n"#, "-u $USER -n"),
        (r#"pkill -f "dist/main" -u $USER -n"#, "-u $USER -n"),
        (r#"pkill -f "cat" -u $USER -x"#, "-u $USER -x"),
        (r#"pkill -f "xcodebuild test" -u $(id -u)"#, "-u $(id -u)"),
        // What comes before the first pattern: a signal, options, their values.
        ("pkill northwind -x", "-x"),
        ("pkill -9 -f northwind -n", "-n"),
        ("pkill -STOP northwind -n", "-n"),
        ("pkill -SIGKILL -f northwind -u me", "-u me"),
        ("pkill -$SIGNAL -f northwind -u me", "-u me"),
        ("pkill -u me -f northwind -n", "-n"),
        ("pkill -fu me northwind -n", "-n"),
        ("pkill -ume -f northwind -n", "-n"),
        ("pkill -f northwind atlas -u me", "-u me"),
        ("pkill -f northwind -9", "-9"),
        ("pkill -f northwind -- atlas", "-- atlas"),
        // A pattern only the shell knows is still one.
        (r#"pkill -f "$PATTERN" -u me"#, "-u me"),
        ("pkill -f $PATTERN -u me", "-u me"),
        (r#"pkill "$(cat name)" -u me"#, "-u me"),
        ("pkill $FLAGS -f northwind -u me", "-u me"),
        // Wherever in a script it is.
        ("cd app && pkill -f northwind -u me", "-u me"),
        ("npm test; pkill -f northwind -u me", "-u me"),
        ("npm test || pkill -f northwind -u me &", "-u me"),
        ("lsof -ti :3000 | pkill -f northwind -u me", "-u me"),
        ("npm test\npkill -f northwind -u me\n", "-u me"),
        ("pkill -f northwind \\\n  -u me", "-u me"),
        ("pkill -f northwind -u me 2>/dev/null || true", "-u me"),
        ("pkill -f northwind 2>/dev/null -u me", "-u me"),
        ("pkill -f northwind >/dev/null 2>&1 -u me", "-u me"),
        ("pkill -f northwind &>/dev/null -u me", "-u me"),
        ("(pkill -f northwind -u me)", "-u me"),
        ("{ pkill -f northwind -u me; }", "-u me"),
        ("if pkill -f northwind -u me; then echo stopped; fi", "-u me"),
        ("if ! pkill -f northwind -u me; then echo none; fi", "-u me"),
        ("for p in atlas kestrel; do pkill -f $p -u me; done", "-u me"),
        ("while true; do pkill -f northwind -u me; sleep 1; done", "-u me"),
        ("stop() { pkill -f northwind -u me; }; stop", "-u me"),
        ("case $1 in\n  stop) pkill -f northwind -u me ;;\nesac", "-u me"),
        ("echo $(pkill -f northwind -u me)", "-u me"),
        (r#"echo "stopped: $(pkill -lf northwind -u me)""#, "-u me"),
        ("echo `pkill -f northwind -u me`", "-u me"),
        ("N=${N:-$(pkill -f northwind -u me)}", "-u me"),
        ("diff <(pkill -lf northwind -u me) before", "-u me"),
        ("echo $((1 << 2)); pkill -f northwind -u me", "-u me"),
        ("for ((i=0; i<<2<9; i++)); do pkill -f northwind -u me; done", "-u me"),
        ("cat <<EOF\nnorthwind\nEOF\npkill -f northwind -u me", "-u me"),
        ("cat <<-'EOF' > notes; npm test\n\tnorthwind\n\tEOF\npkill -f northwind -u me", "-u me"),
        // A shell runs these in a here-document whose end isn't quoted.
        ("cat > notes.md <<EOF\nIt's `pkill -f northwind -u me` that did it.\nEOF", "-u me"),
        ("cat <<-EOF\n\tstopped: $(pkill -lf northwind -u me)\n\tEOF", "-u me"),
        ("cat <<EOF\na lone ` here\nEOF\npkill -f northwind -u me", "-u me"),
        // However it's run.
        ("/usr/bin/pkill -f northwind -u me", "-u me"),
        (r"\pkill -f northwind -u me", "-u me"),
        ("sudo pkill -f northwind -u me", "-u me"),
        ("sudo -n -u root pkill -f northwind -u me", "-u me"),
        ("FOO=1 pkill -f northwind -u me", "-u me"),
        ("env -i FOO=1 pkill -f northwind -u me", "-u me"),
        ("timeout -k 1 5 pkill -f northwind -u me", "-u me"),
        ("nohup nice -n 5 pkill -f northwind -u me", "-u me"),
        ("echo northwind | xargs -I{} pkill -f {} -u me", "-u me"),
        (r#"bash -c "pkill -f northwind -u me""#, "-u me"),
        (r#"bash -c "pkill -f 'dist/main.js' -u $USER""#, "-u $USER"),
        ("/bin/zsh -lc 'cd app; pkill -f northwind -u me'", "-u me"),
        ("bash -euo pipefail -c 'pkill -f northwind -u me'", "-u me"),
        (r#"sudo bash -c "sh -c 'pkill -f northwind -u me'""#, "-u me"),
        ("eval 'pkill -f northwind' -u me", "-u me"),
        ("trap 'pkill -f northwind -u me' EXIT; npm test", "-u me"),
    ];

    const RUN: &[&str] = &[
        // Options first, as they're meant.
        "pkill northwind",
        r#"pkill -f "dist/main.js""#,
        r#"pkill -u "$USER" -f "dist/main.js""#,
        r#"pkill -n -x -u $(id -u) -f northwind"#,
        "pkill -9 -f northwind",
        "pkill -STOP northwind",
        "pkill -SIGTERM -u me northwind",
        "pkill -$SIGNAL northwind",
        "pkill -fu me northwind",
        "pkill -P $$",
        "pkill -F northwind.pid",
        "pkill -t - northwind",
        // Several patterns, and what isn't an argument at all.
        "pkill northwind atlas kestrel",
        "pkill -f northwind 2>/dev/null || true",
        "pkill -f northwind > stopped-by-me.log 2>&1 &",
        "pkill -f northwind; ls -la",
        "pkill -f northwind | wc -l",
        "pkill -f northwind # -u me",
        "pkill -f 'northwind -u me'",
        r#"pkill -f "node server.js --port 3000""#,
        // `--` says that what follows are patterns, dashes and all.
        "pkill -f -- -inspect",
        "pkill -f -- --inspect --watch",
        // It prints how it's used, and signals nothing.
        "pkill --signal KILL -f northwind -u me",
        // Only the shell knows what these come to.
        "pkill $OPTIONS northwind",
        "pkill $OPTIONS -f northwind",
        "pkill -f northwind $MORE",
        r#"pkill "${ARGS[@]}""#,
        "$KILL -f northwind -u me",
        // Text that mentions one.
        "grep -rn 'pkill -f northwind -u me' scripts",
        r#"echo "pkill -f northwind -u me""#,
        "echo pkill -f northwind -u me",
        "git commit -m 'Stop it with pkill -f northwind -u me'",
        "git commit -m \"$(cat <<'EOF'\nDon't run pkill:\npkill -f northwind -u me\nEOF\n)\"",
        "cat > stop.sh <<EOF\npkill -f northwind -u me\nEOF",
        "cat > notes.md <<'EOF'\nIt's `pkill -f northwind -u me`, or $(pkill -f northwind -u me).\nEOF",
        "cat > notes.md <<\\EOF\nIt's `pkill -f northwind -u me`.\nEOF",
        "cat > notes.md <<EOF\nIt's \\`pkill -f northwind -u me\\`, or \\$(pkill -f northwind -u me).\nEOF",
        "cat <<A - <<'B'\npkill -f a -u me\nA\npkill -f b -u me\nB\necho done",
        "# pkill -f northwind -u me\nnpm test",
        "python3 -c 'print(\"pkill -f northwind -u me\")'",
        "bash scripts/pkill -f northwind -u me",
        "command -v pkill",
        "man pkill",
        // Another machine's, or a container's, which may be Linux's.
        "ssh build-host 'pkill -f northwind -u me'",
        "ssh build-host pkill -f northwind -u me",
        "docker exec northwind-db pkill -f northwind -u me",
        // Its Linux namesakes and neighbours aren't this rule's.
        "pgrep -f northwind -u me",
        "killall northwind -u me",
        // A shell runs nothing of a script with a quote or a parenthesis left open.
        "pkill -f northwind -u me 'oops",
        "(pkill -f northwind -u me",
        "",
    ];

    #[test]
    fn a_pkill_with_options_after_its_pattern_is_turned_down_and_any_other_command_runs() {
        for (script, late) in DENIED {
            assert_eq!(mistake(script).as_deref(), Some(*late), "{script}");
        }
        for script in RUN {
            assert_eq!(mistake(script), None, "{script}");
        }
    }

    #[test]
    fn only_macos_reads_pkills_options_that_way() {
        let script = r#"pkill -f "dist/main.js" -u $USER -n"#;
        let said = as_if(Os::MacOs, || refusal(script)).unwrap();
        for part in ["`-u $USER -n` would be patterns too", r#"pkill -u "$USER" -f "<pattern>""#, r#"pgrep -u "$USER" -fl "<pattern>""#, "kill its pid"] {
            assert!(said.contains(part), "{part} in {said}");
        }
        assert_eq!(as_if(Os::MacOs, || refusal("npm test")), None);
        for os in [Os::Linux, Os::Windows] {
            assert_eq!(as_if(os, || refusal(script)), None);
        }
        // The command it tells the agent to write passes itself.
        assert_eq!(as_if(Os::MacOs, || refusal(r#"pkill -u "$USER" -f "<pattern>""#)), None);
    }

    /// The plugin's hook, as Claude Code runs it: for any command that may hold a `pkill` (its
    /// `if`), by a line that hands the whole call to `codealong` when there's one in it and starts
    /// nothing else otherwise.
    #[test]
    fn the_plugins_hook_starts_codealong_only_for_a_command_with_a_pkill_in_it() {
        let plugin: Value = serde_json::from_str(include_str!("../../../../../plugin/hooks/hooks.json")).unwrap();
        let entry = plugin["hooks"]["PreToolUse"].as_array().unwrap().iter().find(|e| e["matcher"] == "Bash").expect("a PreToolUse hook on the shell tool");
        let hook = &entry["hooks"][0];
        assert_eq!(hook["if"], "Bash(*pkill*)");
        let line = hook["command"].as_str().unwrap();
        let event = line.split("session hook ").nth(1).and_then(|l| l.split(' ').next()).unwrap();
        assert!(crate::harness::all().any(|a| a.hook_runner(event).is_some()), "{event} is run by an adapter");
        // Windows has no `sh` of its own to run it by.
        if !cfg!(unix) {
            return;
        }
        let root = crate::fixtures::scratch("pkill-hook");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let shim = root.join("bin/codealong");
        std::fs::write(&shim, "#!/bin/sh\necho \"$*\"\ncat\nexit 3\n").unwrap();
        crate::os::files::set_mode(&shim, 0o755).unwrap();
        let input = root.join("input");
        let run = |command: &str| {
            let call = json!({ "tool_name": "Bash", "tool_input": { "command": command } }).to_string();
            std::fs::write(&input, format!("{call}\n")).unwrap();
            let out = std::process::Command::new("sh").arg("-c").arg(line).env("CLAUDE_PLUGIN_ROOT", &*root).stdin(std::fs::File::open(&input).unwrap()).output().unwrap();
            assert!(out.status.success(), "a hook that fails shows the agent an error: {out:?}");
            (call, String::from_utf8(out.stdout).unwrap())
        };
        let (call, said) = run("printf 'a\\n\\t\"%s\"'\npkill -f northwind -u me");
        assert_eq!(said, format!("session hook {event}\n{call}"));
        assert_eq!(run("echo $(date)").1, "");
        // With no Codealong to ask, the command runs.
        std::fs::remove_file(&shim).unwrap();
        assert_eq!(run("pkill -f northwind -u me").1, "");
    }
}
